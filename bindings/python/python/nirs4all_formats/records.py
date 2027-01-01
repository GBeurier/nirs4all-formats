"""Lossless Python mirror of the Rust ``SpectralRecord`` model plus explicit
lossy projections to the formats users actually consume.

The mirror (``SpectralRecordSet`` and friends) reproduces exactly what the Rust
core emits: every signal, its N-dimensional ``shape``/``dims``, the spectral
``axis`` and the per-dimension ``coords``, full ``metadata`` and ``provenance``.
Nothing is reshaped, aligned, dropped or inferred when loading.

Projections (``to_numpy``/``to_pandas``/``to_sklearn``/``to_torch``/
``to_spectrodataset``) are explicit and *may* be lossy. They flatten the chosen
feature dimension into columns and every other dimension into samples, and they
fail with a clear report when records disagree on the feature axis.
"""

from __future__ import annotations

import json
from collections import Counter
from collections.abc import Iterator, Mapping, Sequence
from dataclasses import dataclass
from importlib import import_module
from pathlib import Path
from typing import Any

import numpy as np
from numpy.typing import NDArray

from ._compat import _native, default_signal, open_records

# Reserved metadata column prefix used to carry provenance / quality flags into
# nirs4all SpectroDataset without colliding with sample metadata.
_RESERVED = "nirs4all_formats."


def _axis_labels(axis: NDArray[np.float64]) -> list[str]:
    """One distinct name per point: ``x_975.6``, then ``x_975.6#1`` for the next point at 975.6."""

    values = axis.tolist()
    labels = [f"x_{value:g}" for value in values]
    shared = Counter(labels)
    seen: Counter[str] = Counter()
    for index, value in enumerate(values):
        if shared[labels[index]] > 1:
            # Six digits may not separate two coordinates.
            label = f"x_{np.format_float_positional(value, trim='-')}"
            labels[index] = f"{label}#{seen[label]}" if seen[label] else label
            seen[label] += 1
    return labels


def _validate_record_dicts(payload: Sequence[Mapping[str, Any]]) -> None:
    if not payload:
        return
    if _native is None:
        raise RuntimeError("record dictionary import requires the native PyO3 extension")
    _native._validate_records([dict(record) for record in payload])


@dataclass(frozen=True)
class SpectralAxis:
    values: NDArray[np.float64]
    unit: str
    kind: str
    order: str

    @classmethod
    def from_dict(cls, payload: Mapping[str, Any]) -> SpectralAxis:
        return cls(
            values=np.asarray(payload.get("values", []), dtype=float),
            unit=str(payload.get("unit", "index")),
            kind=str(payload.get("kind", "index")),
            order=str(payload.get("order", "ascending")),
        )


@dataclass(frozen=True)
class SpectralArray:
    """One named signal channel, N-dimensional and lossless.

    ``values`` is reshaped to ``shape`` (C-order). The spectral dimension is
    ``"x"`` with coordinate ``axis``; other dimensions keep their coordinate in
    ``coords``.
    """

    axis: SpectralAxis
    values: NDArray[np.float64]
    shape: tuple[int, ...]
    dims: tuple[str, ...]
    coords: dict[str, SpectralAxis]
    signal_type: str
    unit: str | None
    role: str
    source: str

    @classmethod
    def from_dict(cls, payload: Mapping[str, Any]) -> SpectralArray:
        shape = tuple(int(extent) for extent in payload.get("shape", []))
        flat = np.asarray(payload.get("values", []), dtype=float)
        values = flat.reshape(shape) if shape else flat
        coords = {
            str(dim): SpectralAxis.from_dict(coord)
            for dim, coord in (payload.get("coords") or {}).items()
        }
        return cls(
            axis=SpectralAxis.from_dict(payload.get("axis", {})),
            values=values,
            shape=shape,
            dims=tuple(str(dim) for dim in payload.get("dims", [])),
            coords=coords,
            signal_type=str(payload.get("signal_type", "unknown")),
            unit=payload.get("unit"),
            role=str(payload.get("role", "")),
            source=str(payload.get("source", "file")),
        )

    @property
    def ndim(self) -> int:
        return len(self.shape)

    @property
    def x_dim_index(self) -> int:
        return self.dims.index("x")

    def coordinate(self, dim: str) -> SpectralAxis:
        """Coordinate for ``dim`` (the spectral ``axis`` for ``"x"``)."""

        return self.axis if dim == "x" else self.coords[dim]

    def to_xarray(self) -> Any:
        """Return an ``xarray.DataArray`` (dims + coords). Requires xarray."""

        xr = import_module("xarray")

        coords = {dim: self.coordinate(dim).values for dim in self.dims}
        return xr.DataArray(self.values, dims=list(self.dims), coords=coords, name=self.role)


@dataclass(frozen=True)
class SourceFile:
    path: str
    archive: str | None
    sha256: str
    role: str

    @classmethod
    def from_dict(cls, payload: Mapping[str, Any]) -> SourceFile:
        return cls(
            path=str(payload.get("path", "")),
            archive=payload.get("archive"),
            sha256=str(payload.get("sha256", "")),
            role=str(payload.get("role", "")),
        )


@dataclass(frozen=True)
class Provenance:
    format: str
    reader: str
    reader_version: str
    sources: tuple[SourceFile, ...]
    parsed_at_utc: str | None
    record_schema_version: str
    warnings: tuple[str, ...]

    @classmethod
    def from_dict(cls, payload: Mapping[str, Any]) -> Provenance:
        return cls(
            format=str(payload.get("format", "unknown")),
            reader=str(payload.get("reader", "")),
            reader_version=str(payload.get("reader_version", "")),
            sources=tuple(SourceFile.from_dict(s) for s in payload.get("sources", [])),
            parsed_at_utc=payload.get("parsed_at_utc"),
            record_schema_version=str(payload.get("record_schema_version", "")),
            warnings=tuple(str(w) for w in payload.get("warnings", [])),
        )


@dataclass(frozen=True)
class SpectralRecord:
    signals: dict[str, SpectralArray]
    signal_type: str
    targets: dict[str, Any]
    metadata: dict[str, Any]
    provenance: Provenance
    quality_flags: tuple[str, ...]

    @classmethod
    def from_dict(cls, payload: Mapping[str, Any]) -> SpectralRecord:
        """Import a dictionary validated against the Rust record schema."""

        _validate_record_dicts([payload])
        return cls._from_decoded_dict(payload)

    @classmethod
    def _from_decoded_dict(cls, payload: Mapping[str, Any]) -> SpectralRecord:
        signals = {
            str(name): SpectralArray.from_dict(arr)
            for name, arr in (payload.get("signals") or {}).items()
        }
        return cls(
            signals=signals,
            signal_type=str(payload.get("signal_type", "unknown")),
            targets=dict(payload.get("targets") or {}),
            metadata=dict(payload.get("metadata") or {}),
            provenance=Provenance.from_dict(payload.get("provenance", {})),
            quality_flags=tuple(str(f) for f in payload.get("quality_flags", [])),
        )


@dataclass(frozen=True)
class SpectralRecordSet:
    """Lossless, ordered collection of records — the canonical Python object."""

    records: tuple[SpectralRecord, ...]
    schema_version: str = ""

    # ----- builders -------------------------------------------------------
    @classmethod
    def from_dicts(cls, payload: Sequence[Mapping[str, Any]]) -> SpectralRecordSet:
        """Import dictionaries validated against the Rust record schema."""

        _validate_record_dicts(payload)
        return cls._from_decoded_dicts(payload)

    @classmethod
    def _from_decoded_dicts(cls, payload: Sequence[Mapping[str, Any]]) -> SpectralRecordSet:
        records = tuple(SpectralRecord._from_decoded_dict(record) for record in payload)
        schema = records[0].provenance.record_schema_version if records else ""
        return cls(records=records, schema_version=schema)

    def __len__(self) -> int:
        return len(self.records)

    def __iter__(self) -> Iterator[SpectralRecord]:
        return iter(self.records)

    def signal_names(self) -> list[str]:
        """Sorted union of signal names across all records."""

        names: set[str] = set()
        for record in self.records:
            names.update(record.signals)
        return sorted(names)

    def default_signal(self) -> str:
        """Name of the signal that projections load when none is given.

        A spectrum of the sample goes before its raw counts. A reference is the
        answer only for a file that holds nothing else, such as a background
        file. The rule is the one of the Rust core, for the whole record set.
        """

        outlines = {
            (record.signal_type, name, array.signal_type, array.role)
            for record in self.records
            for name, array in record.signals.items()
        }
        if not outlines:
            raise ValueError("record set has no signals")
        return default_signal(
            [
                {"signal_type": main, "signals": {name: {"signal_type": kind, "role": role}}}
                for main, name, kind, role in outlines
            ]
        )

    # ----- projection core ------------------------------------------------
    def _project(
        self, signal: str | None, feature_dim: str
    ) -> tuple[NDArray[np.float64], NDArray[np.float64], str, list[dict[str, Any]]]:
        """Flatten one signal into ``(X, feature_axis_values, unit, sample_meta)``.

        The feature dimension becomes columns; every other dimension becomes
        rows. Records that disagree on the feature axis raise a strict error.
        Records missing the signal contribute a single NaN row (NaN-fill).
        """

        name = signal or self.default_signal()
        feature_axis: SpectralAxis | None = None
        reference_index = 0
        # First pass: establish and validate the feature axis.
        for index, record in enumerate(self.records):
            array = record.signals.get(name)
            if array is None:
                continue
            axis = array.coordinate(feature_dim)
            if feature_axis is None:
                feature_axis = axis
                reference_index = index
            elif (
                axis.unit != feature_axis.unit
                or axis.kind != feature_axis.kind
                or not np.array_equal(axis.values, feature_axis.values)
            ):
                raise ValueError(
                    "cannot project records with different feature axes (strict mode). "
                    f"signal {name!r} dim {feature_dim!r} has different values, units or "
                    f"kinds at record indices {reference_index} and {index}. Convert or "
                    "resample before projecting, or select a homogeneous subset."
                )
        if feature_axis is None:
            raise ValueError(f"no record carries signal {name!r}")
        n_features = feature_axis.values.shape[0]

        rows: list[NDArray[np.float64]] = []
        sample_meta: list[dict[str, Any]] = []
        for index, record in enumerate(self.records):
            array = record.signals.get(name)
            if array is None:
                rows.append(np.full(n_features, np.nan))
                sample_meta.append(self._base_meta(record, index, {}))
                continue
            fidx = array.dims.index(feature_dim)
            moved = np.moveaxis(array.values, fidx, -1)
            sample_shape = moved.shape[:-1]
            flat = moved.reshape(-1, n_features)
            sample_dims = [d for i, d in enumerate(array.dims) if i != fidx]
            for sample_index in range(flat.shape[0]):
                rows.append(flat[sample_index])
                coord_values: dict[str, Any] = {}
                if sample_shape:
                    multi = np.unravel_index(sample_index, sample_shape)
                    for dim, position in zip(sample_dims, multi):
                        coord_values[f"coord_{dim}"] = float(array.coordinate(dim).values[position])
                sample_meta.append(self._base_meta(record, index, coord_values))
        return np.asarray(rows, dtype=float), feature_axis.values, feature_axis.unit, sample_meta

    @staticmethod
    def _base_meta(record: SpectralRecord, index: int, extra: Mapping[str, Any]) -> dict[str, Any]:
        prov = record.provenance
        meta: dict[str, Any] = {}
        sample_id = record.metadata.get("sample_id")
        meta["sample_id"] = sample_id if sample_id is not None else f"record_{index}"
        for key, value in record.metadata.items():
            if key == "sample_id" or isinstance(value, (dict, list)):
                continue
            meta[key] = value
        meta.update(extra)
        meta[f"{_RESERVED}record_index"] = index
        meta[f"{_RESERVED}format"] = prov.format
        meta[f"{_RESERVED}reader"] = prov.reader
        meta[f"{_RESERVED}reader_version"] = prov.reader_version
        meta[f"{_RESERVED}source_sha256"] = prov.sources[0].sha256 if prov.sources else None
        meta[f"{_RESERVED}provenance_json"] = json.dumps(
            {
                "format": prov.format,
                "reader": prov.reader,
                "reader_version": prov.reader_version,
                "sources": [s.__dict__ for s in prov.sources],
                "warnings": list(prov.warnings),
            }
        )
        meta[f"{_RESERVED}quality_flags_json"] = json.dumps(list(record.quality_flags))
        return meta

    def _targets(self) -> dict[str, list[Any]]:
        """Per-record targets, aligned to record order (None where absent)."""

        names: list[str] = []
        for record in self.records:
            for key in record.targets:
                if key not in names:
                    names.append(key)
        return {name: [record.targets.get(name) for record in self.records] for name in names}

    # ----- projections ----------------------------------------------------
    def to_numpy(
        self, *, signal: str | None = None, feature_dim: str = "x"
    ) -> tuple[NDArray[np.float64], NDArray[np.float64]]:
        """Return ``(X[n_samples, n_features], feature_axis_values)``."""

        x, axis, _unit, _meta = self._project(signal, feature_dim)
        return x, axis

    def to_pandas_long(self) -> Any:
        """Loss-minimising long frame: one row per (record, signal, point)."""

        import pandas as pd

        rows: list[dict[str, Any]] = []
        for index, record in enumerate(self.records):
            sample_id = record.metadata.get("sample_id", f"record_{index}")
            for name, array in record.signals.items():
                # Multi-dimensional arrays are flattened along the "x" axis;
                # each non-x position becomes a separate sample_in_record.
                axis_values = array.axis.values
                flat = np.moveaxis(array.values, array.x_dim_index, -1).reshape(
                    -1, len(axis_values)
                )
                for sample_index in range(flat.shape[0]):
                    for point, (coord, value) in enumerate(zip(axis_values, flat[sample_index])):
                        rows.append(
                            {
                                "record_index": index,
                                "sample_id": sample_id,
                                "signal": name,
                                "sample_in_record": sample_index,
                                "point": point,
                                "axis": float(coord),
                                "value": float(value),
                            }
                        )
        return pd.DataFrame(rows)

    def _wide_table(self, signal: str | None, feature_dim: str) -> dict[str, list[Any]]:
        """Ordered column dict shared by ``to_pandas`` and ``to_polars``:
        metadata + reserved provenance columns, per-record targets broadcast
        onto sample rows, then one ``x_<axis>`` column per feature."""

        x, axis, _unit, meta = self._project(signal, feature_dim)
        record_index = [int(m[f"{_RESERVED}record_index"]) for m in meta]
        metadata_names = dict.fromkeys(key for row in meta for key in row)
        targets = self._targets()
        labels = _axis_labels(axis)
        spectral_names = set(labels)
        identity_names = {
            key for key in metadata_names if key == "sample_id" or key.startswith(_RESERVED)
        }
        occupied = set(metadata_names) | targets.keys() | spectral_names

        def prefixed_name(prefix: str, name: str) -> str:
            base = f"{prefix}.{name}"
            candidate = base
            suffix = 1
            while candidate in occupied:
                candidate = f"{base}#{suffix}"
                suffix += 1
            occupied.add(candidate)
            return candidate

        table: dict[str, list[Any]] = {}
        for key in metadata_names:
            collision = key in spectral_names or (key in targets and key not in identity_names)
            column = prefixed_name("metadata", key) if collision else key
            table[column] = [row.get(key) for row in meta]
        for name, values in targets.items():
            collision = name in spectral_names or name in identity_names
            column = prefixed_name("target", name) if collision else name
            table[column] = [values[i] for i in record_index]
        for col, label in enumerate(labels):
            table[label] = x[:, col].tolist()
        return table

    def to_pandas(self, *, signal: str | None = None, feature_dim: str = "x") -> Any:
        """Wide pandas frame: metadata + provenance columns followed by
        ``x_<axis>``."""

        import pandas as pd

        return pd.DataFrame(self._wide_table(signal, feature_dim))

    def to_polars(self, *, signal: str | None = None, feature_dim: str = "x") -> Any:
        """Lower-level wide polars frame (same columns as :meth:`to_pandas`).

        polars is the backend nirs4all's own ``SpectroDataset.metadata()``
        uses, so this is the natural zero-copy-ish hand-off for that side."""

        import polars as pl

        return pl.DataFrame(self._wide_table(signal, feature_dim))

    def to_sklearn(self, *, signal: str | None = None, target: str | None = None) -> Any:
        """Return a scikit-learn ``Bunch`` with data/target/feature_names."""

        try:
            bunch_class = import_module("sklearn.utils").Bunch
        except ImportError:

            class Bunch(dict[str, Any]):
                def __getattr__(self, key: str) -> Any:
                    try:
                        return self[key]
                    except KeyError as exc:
                        raise AttributeError(key) from exc

            bunch_class = Bunch

        x, axis, _unit, meta = self._project(signal, "x")
        targets = self._targets()
        target_name = target or (next(iter(targets)) if len(targets) == 1 else None)
        y = None
        if target_name is not None:
            record_index = [int(m[f"{_RESERVED}record_index"]) for m in meta]
            y = _target_array([targets[target_name][i] for i in record_index])
        return bunch_class(
            data=x,
            target=y,
            target_name=target_name,
            feature_names=_axis_labels(axis),
            wavelengths=axis,
            sample_ids=[m["sample_id"] for m in meta],
        )

    def to_torch(self, *, signal: str | None = None, target: str | None = None) -> Any:
        """Return a torch ``TensorDataset``-like object (float32)."""

        torch = import_module("torch")

        bunch = self.to_sklearn(signal=signal, target=target)
        x = torch.as_tensor(np.asarray(bunch.data), dtype=torch.float32)
        if bunch.target is None:
            return torch.utils.data.TensorDataset(x)
        y = torch.as_tensor(np.asarray(bunch.target, dtype=float), dtype=torch.float32)
        return torch.utils.data.TensorDataset(x, y)

    def _check_sample_alignment(self, signals: Sequence[str]) -> None:
        """Check the ordered row axes before flattening each source independently."""
        def sample_axes(array: SpectralArray | None) -> list[tuple[str, SpectralAxis]]:
            # A missing signal contributes one placeholder row, as does a 1-D signal.
            if array is None:
                return []
            return [(d, array.coordinate(d)) for d in array.dims if d != "x"]

        for index, record in enumerate(self.records):
            reference = sample_axes(record.signals.get(signals[0]))
            for name in signals[1:]:
                axes = sample_axes(record.signals.get(name))
                if len(axes) == len(reference) and all(
                    dim == other_dim and axis.unit == other.unit and axis.kind == other.kind
                    and np.array_equal(axis.values, other.values)
                    for (dim, axis), (other_dim, other) in zip(reference, axes)
                ):
                    continue
                raise ValueError(
                    f"signals {signals[0]!r} and {name!r} have different sample axes "
                    f"at record index {index}; align their sample coordinates before projection"
                )

    def to_spectrodataset(
        self,
        *,
        name: str = "nirs4all_formats",
        signals: Sequence[str] | None = None,
        target: str | None = None,
    ) -> Any:
        """Build a nirs4all ``SpectroDataset``: each signal becomes a source.

        Provenance and quality flags travel as reserved ``nirs4all_formats.*``
        metadata columns (including JSON blobs) so model reports can trace file
        origin. Selected signals must share the same ordered sample axes in
        each record. Their spectral axes may differ.
        """

        requirement = (
            "to_spectrodataset requires the nirs4all 1.11 API. "
            "Install nirs4all-formats[nirs4all] to enable it."
        )
        try:
            sdk = import_module("nirs4all")
            version = getattr(sdk, "__version__", "unknown")
            if not str(version).startswith("1.11."):
                raise ImportError(f"{requirement} Detected nirs4all {version}.")
            spectro_dataset_class = import_module("nirs4all.data").SpectroDataset
        except (ModuleNotFoundError, AttributeError) as error:
            raise ImportError(requirement) from error

        chosen = list(signals) if signals is not None else self.signal_names()
        if not chosen:
            raise ValueError("record set has no signals to project")
        if len(chosen) > 1:
            self._check_sample_alignment(chosen)

        blocks: list[NDArray[np.float64]] = []
        columns: list[Any] = []
        units: list[str | None] = []
        signal_types: list[str] = []
        reference_meta: list[dict[str, Any]] | None = None
        for sig in chosen:
            x, axis, unit, meta = self._project(sig, "x")
            if reference_meta is None:
                reference_meta = meta
            blocks.append(x)
            # Positions in a unit that nirs4all knows, else one name for each point.
            in_unit = unit in ("nm", "cm-1")
            columns.append(axis.tolist() if in_unit else _axis_labels(axis))
            units.append(unit if in_unit else None)
            present = next(
                (r.signals[sig].signal_type for r in self.records if sig in r.signals),
                "unknown",
            )
            signal_types.append(present)

        dataset = spectro_dataset_class(name=name)
        dataset.add_samples(blocks, wavelengths=columns, unit=units)
        for src, signal_type in enumerate(signal_types):
            if signal_type and signal_type != "unknown":
                dataset.set_signal_type(signal_type, src=src)

        targets = self._targets()
        target_name = target or (next(iter(targets)) if len(targets) == 1 else None)
        if target_name is not None and reference_meta is not None:
            record_index = [int(m[f"{_RESERVED}record_index"]) for m in reference_meta]
            dataset.add_targets(_target_array([targets[target_name][i] for i in record_index]))

        if reference_meta is not None:
            import pandas as pd

            frame = pd.DataFrame(reference_meta)
            for key, values in targets.items():
                record_index = [int(m[f"{_RESERVED}record_index"]) for m in reference_meta]
                frame[f"target_{key}"] = [values[i] for i in record_index]
            dataset.add_metadata(frame)
        return dataset


def _target_array(values: list[Any]) -> NDArray[Any]:
    """Target values as an array, with NaN for missing numbers."""

    numeric = all(
        value is None or (isinstance(value, (int, float)) and not isinstance(value, bool))
        for value in values
    )
    if numeric and None in values:
        return np.asarray(values, dtype=float)
    return np.asarray(values)


def open_recordset(
    path: str | Path,
    *,
    rows: tuple[int, int | None] | None = None,
    cols: tuple[int, int | None] | None = None,
    pixels: Sequence[tuple[int, int]] | None = None,
    single_record: bool = False,
) -> SpectralRecordSet:
    """Read a file losslessly into a :class:`SpectralRecordSet`.

    ``single_record=True`` asks cube readers to emit one N-dimensional record
    (``dims = ["row", "col", "x"]``) instead of one record per pixel.
    """

    records = open_records(path, rows=rows, cols=cols, pixels=pixels, single_record=single_record)
    return SpectralRecordSet._from_decoded_dicts(records)
