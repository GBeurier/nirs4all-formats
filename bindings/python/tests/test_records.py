"""Tests for the lossless record mirror and its N-dimensional projections."""

from __future__ import annotations

import json
from dataclasses import replace
from pathlib import Path
from typing import Any

import numpy as np
import pytest
from nirs4all_formats import (
    SpectralRecord,
    SpectralRecordSet,
    _compat,
    open_recordset,
    plan_conversion,
    write_records,
)


def _record_2d() -> dict[str, Any]:
    # A 2x3 image slice: dims ["y", "x"], spectral axis "x" (3 points),
    # a "y" coordinate of length 2. Flat values are C-order.
    return {
        "signals": {
            "intensity": {
                "axis": {
                    "values": [900.0, 1000.0, 1100.0],
                    "unit": "nm",
                    "kind": "wavelength",
                    "order": "ascending",
                },
                "values": [0.0, 1.0, 2.0, 3.0, 4.0, 5.0],
                "shape": [2, 3],
                "dims": ["y", "x"],
                "coords": {
                    "y": {
                        "values": [10.0, 20.0],
                        "unit": "us",
                        "kind": "time",
                        "order": "ascending",
                    }
                },
                "signal_type": "raw_counts",
                "unit": "counts",
                "role": "intensity",
                "source": "file",
            }
        },
        "signal_type": "raw_counts",
        "targets": {},
        "metadata": {"sample_id": "frame_0"},
        "provenance": {
            "format": "test-2d",
            "reader": "test",
            "reader_version": "0",
            "sources": [{"path": "synthetic", "sha256": "", "role": "primary"}],
            "record_schema_version": "0.2.0",
            "warnings": [],
        },
        "quality_flags": [],
    }


def test_nd_array_is_reshaped_losslessly() -> None:
    rs = SpectralRecordSet.from_dicts([_record_2d()])
    array = rs.records[0].signals["intensity"]

    assert array.shape == (2, 3)
    assert array.dims == ("y", "x")
    assert array.ndim == 2
    assert array.x_dim_index == 1
    # C-order reshape: row 0 is the first three values.
    assert array.values.tolist() == [[0.0, 1.0, 2.0], [3.0, 4.0, 5.0]]
    assert array.coords["y"].values.tolist() == [10.0, 20.0]


def test_nd_projection_flattens_non_x_dims_into_samples() -> None:
    rs = SpectralRecordSet.from_dicts([_record_2d()])

    x, axis = rs.to_numpy(signal="intensity")
    # 2 rows (the "y" dimension) x 3 features (the "x" dimension).
    assert x.shape == (2, 3)
    assert axis.tolist() == [900.0, 1000.0, 1100.0]
    assert x[0].tolist() == [0.0, 1.0, 2.0]
    assert x[1].tolist() == [3.0, 4.0, 5.0]


def test_nd_projection_records_sample_coordinates() -> None:
    pytest.importorskip("pandas")  # optional dep — skip (not fail) when absent

    rs = SpectralRecordSet.from_dicts([_record_2d()])
    frame = rs.to_pandas(signal="intensity")

    assert frame.shape[0] == 2
    assert "coord_y" in frame.columns
    assert frame["coord_y"].tolist() == [10.0, 20.0]


def test_to_pandas_long_lists_every_point() -> None:
    pytest.importorskip("pandas")
    rs = SpectralRecordSet.from_dicts([_record_2d()])
    long = rs.to_pandas_long()

    # 2 samples x 3 points = 6 rows for the single signal.
    assert len(long) == 6
    assert set(long["signal"]) == {"intensity"}
    assert long["value"].tolist() == [0.0, 1.0, 2.0, 3.0, 4.0, 5.0]


def test_to_polars_matches_pandas_columns() -> None:
    pl = pytest.importorskip("polars")
    pytest.importorskip("pandas")
    rs = SpectralRecordSet.from_dicts([_record_2d()])

    pdf = rs.to_pandas(signal="intensity")
    pldf = rs.to_polars(signal="intensity")

    assert isinstance(pldf, pl.DataFrame)
    assert pldf.height == pdf.shape[0] == 2
    assert list(pldf.columns) == list(pdf.columns)
    assert pldf["coord_y"].to_list() == [10.0, 20.0]


@pytest.mark.parametrize("backend", ["pandas", "polars"])
def test_wide_table_preserves_sparse_csv_metadata_and_target(tmp_path: Path, backend: str) -> None:
    library = pytest.importorskip(backend)
    source = tmp_path / "samples.csv"
    source.write_text(
        "sample_id,site,protein,1000,1002\n"
        "a,,0.4,0.1,0.2\n"
        "b,field,<0.5,0.3,0.4\n",
        encoding="utf-8",
    )
    records = open_recordset(source)
    frame = getattr(records, f"to_{backend}")()

    assert list(frame.columns)[-2:] == ["x_1000", "x_1002"]
    assert frame["sample_id"].to_list() == ["a", "b"]
    assert frame["site"].to_list()[1] == "field"
    assert frame["metadata.protein"].to_list()[1] == "<0.5"
    assert frame["protein"].to_list()[0] == 0.4
    assert frame["x_1000"].to_list() == [0.1, 0.3]
    if backend == "pandas":
        assert library.isna(frame["site"].iloc[0])
        assert library.isna(frame["metadata.protein"].iloc[0])
        assert library.isna(frame["protein"].iloc[1])
    else:
        assert frame["site"].to_list()[0] is None
        assert frame["metadata.protein"].to_list()[0] is None
        assert frame["protein"].to_list()[1] is None


@pytest.mark.parametrize("backend", ["pandas", "polars"])
def test_wide_table_keeps_identity_and_spectra_when_names_collide(backend: str) -> None:
    pytest.importorskip(backend)
    record = _record_2d()
    record["metadata"].update(
        {"x_1000": "note", "protein": "<1", "metadata.protein": "kept"},
    )
    record["targets"] = {"sample_id": 7.0, "x_900": 3.0, "protein": 0.4}
    frame = getattr(SpectralRecordSet.from_dicts([record]), f"to_{backend}")()

    # The target is broadcast to both samples of the record.
    for column, expected in {
        "sample_id": ["frame_0"] * 2,
        "target.sample_id": [7.0] * 2,
        "metadata.x_1000": ["note"] * 2,
        "target.x_900": [3.0] * 2,
        "protein": [0.4] * 2,
        "metadata.protein": ["kept"] * 2,
        "metadata.protein#1": ["<1"] * 2,
        "x_900": [0.0, 3.0],
        "x_1000": [1.0, 4.0],
    }.items():
        assert frame[column].to_list() == expected
    assert list(frame.columns)[-3:] == ["x_900", "x_1000", "x_1100"]


def test_wide_tables_keep_every_point_of_a_repeated_wavelength() -> None:
    pytest.importorskip("pandas")
    pytest.importorskip("polars")
    record = _record_2d()
    signal = record["signals"]["intensity"]
    signal.update(shape=[6], dims=["x"], coords={})

    def names(axis: list[float]) -> list[str]:
        signal["axis"]["values"] = axis
        rs = SpectralRecordSet.from_dicts([record])
        frame = rs.to_pandas()
        assert frame.iloc[0, -6:].tolist() == rs.to_numpy()[0][0].tolist() == signal["values"]
        assert list(rs.to_polars().columns) == list(frame.columns)
        assert rs.to_sklearn().feature_names == list(frame.columns[-6:])
        return list(frame.columns[-6:])

    # Two detectors measure at 975.6 and 1000; six digits do not separate 1234.561 and 1234.562.
    signal["axis"]["order"] = "non_monotonic"
    assert names([975.6, 1000, 975.6, 1000, 1234.561, 1234.562]) == [
        "x_975.6",
        "x_1000",
        "x_975.6#1",
        "x_1000#1",
        "x_1234.561",
        "x_1234.562",
    ]
    # Names that were distinct do not change.
    signal["axis"]["order"] = "ascending"
    assert names([900, 975.6, 1000, 1234.567, 1300, 1400])[3] == "x_1234.57"


def test_to_xarray_when_available() -> None:
    xr = pytest.importorskip("xarray")
    rs = SpectralRecordSet.from_dicts([_record_2d()])
    da = rs.records[0].signals["intensity"].to_xarray()

    assert isinstance(da, xr.DataArray)
    assert da.dims == ("y", "x")
    assert da.shape == (2, 3)


def test_to_torch_when_available() -> None:
    torch = pytest.importorskip("torch")
    payload = [
        {
            "signals": {
                "absorbance": {
                    "axis": {
                        "values": [1.0, 2.0],
                        "unit": "nm",
                        "kind": "wavelength",
                        "order": "ascending",
                    },
                    "values": [0.1, 0.2],
                    "shape": [2],
                    "dims": ["x"],
                    "signal_type": "absorbance",
                    "unit": None,
                    "role": "absorbance",
                    "source": "file",
                }
            },
            "signal_type": "absorbance",
            "targets": {"y": 1.0},
            "metadata": {},
            "provenance": {
                "format": "t",
                "reader": "t",
                "reader_version": "0",
                "sources": [{"path": "synthetic", "sha256": "", "role": "primary"}],
                "record_schema_version": "0.2.0",
                "warnings": [],
            },
            "quality_flags": [],
        }
    ]
    rs = SpectralRecordSet.from_dicts(payload)
    dataset = rs.to_torch(signal="absorbance", target="y")
    assert len(dataset) == 1
    item = dataset[0]
    assert item[0].dtype == torch.float32


def test_missing_numeric_targets_become_nan() -> None:
    payload = [_record_2d() for _ in range(3)]
    for record, value in zip(payload, [1.5, None, 2.0]):
        record["signals"]["intensity"].update(
            {"values": [0.0, 1.0, 2.0], "shape": [3], "dims": ["x"], "coords": {}}
        )
        record["targets"] = {"protein": value, "fat": None, "class": value and "a"}
    records = SpectralRecordSet.from_dicts(payload)

    protein = records.to_sklearn(target="protein").target
    assert protein.dtype == float
    np.testing.assert_array_equal(protein, [1.5, np.nan, 2.0])
    assert np.isnan(records.to_sklearn(target="fat").target).all()
    assert records.to_sklearn(target="class").target.tolist() == ["a", None, "a"]


def test_supplied_records_require_valid_shape_and_schema() -> None:
    record = _record_2d()
    record["signals"]["intensity"]["shape"] = [1, 3]
    for import_records in (
        lambda: SpectralRecord.from_dict(record),
        lambda: SpectralRecordSet.from_dicts([record]),
        lambda: plan_conversion([record], "records-json"),
        lambda: write_records([record], "records-json"),
    ):
        with pytest.raises(ValueError, match=r"record 1: signal 'intensity'.*shape product") as exc:
            import_records()
        assert vars(exc.value)["code"] == "invalid_data"

    record = _record_2d()
    record["provenance"]["record_schema_version"] = "9.0.0"
    with pytest.raises(ValueError, match="unsupported record schema version '9.0.0'"):
        SpectralRecordSet.from_dicts([record])


def test_default_signal_of_each_sample_is_the_expected_one() -> None:
    root = Path(__file__).resolve().parents[3]
    table = json.loads((root / "tests/fixtures/default_signals.json").read_text())
    assert {path: open_recordset(root / path).default_signal() for path in table} == table


def test_default_signal_through_the_command_line(monkeypatch: pytest.MonkeyPatch) -> None:
    recordset = SpectralRecordSet.from_dicts([_record_2d()])
    calls: list[tuple[list[str], str]] = []

    def run_reader(args: list[str], stdin: str) -> str:
        calls.append((args, stdin))
        return "intensity\n"

    monkeypatch.setattr(_compat, "_native", None)
    monkeypatch.setattr(_compat, "_run_rust_reader_command", run_reader)
    assert recordset.default_signal() == "intensity"
    signals = {"intensity": {"signal_type": "raw_counts", "role": "intensity"}}
    assert calls[0][0] == ["default-signal"]
    assert json.loads(calls[0][1]) == [{"signal_type": "raw_counts", "signals": signals}]


@pytest.mark.parametrize("kind", ["fluorescence", "Absorbance"])
def test_default_signal_accepts_a_type_that_is_not_in_the_list(kind: str) -> None:
    # The import of dictionaries refuses such a type. A record that is changed or built by hand may have it.
    record = SpectralRecordSet.from_dicts([_record_2d()]).records[0]
    signals = {name: replace(signal, signal_type=kind) for name, signal in record.signals.items()}
    recordset = SpectralRecordSet(records=(replace(record, signals=signals, signal_type=kind),))
    assert recordset.default_signal() == next(iter(signals))


def test_default_signal_needs_a_signal() -> None:
    with pytest.raises(ValueError, match="no signals"):
        SpectralRecordSet(records=()).default_signal()


@pytest.mark.parametrize("backend", ["pandas", "polars"])
def test_non_spectral_features_preserve_the_spectral_coordinate(backend: str) -> None:
    pytest.importorskip(backend)
    rs = SpectralRecordSet.from_dicts([_record_2d()])
    frame = getattr(rs, f"to_{backend}")(feature_dim="y")
    assert frame["coord_x"].to_list() == [900.0, 1000.0, 1100.0]


@pytest.mark.parametrize("difference", ["row_counts", "coordinates", "units", "aligned"])
def test_multisource_projection_checks_each_records_sample_axes(difference: str) -> None:
    pytest.importorskip("nirs4all", minversion="1.11.0")
    payload = []
    for i in range(2):
        record = _record_2d()
        record["metadata"]["sample_id"] = f"s{i}"
        record["targets"]["dose"] = 10 + i
        record["signals"]["other"] = _record_2d()["signals"]["intensity"]
        for j, signal in enumerate(record["signals"].values()):
            signal["signal_type"] = "absorbance"
            if difference == "row_counts" and i != j:
                signal["shape"][0] = 1
                signal["coords"]["y"]["values"] = [10.0]
                signal["values"] = signal["values"][:3]
        other = record["signals"]["other"]
        other["axis"]["values"] = [901., 1001., 1101.]
        if difference == "coordinates":
            other["coords"]["y"]["values"] = [10., 21.]
        if difference == "units":
            other["coords"]["y"]["unit"] = "ms"
        payload.append(record)
    rs = SpectralRecordSet.from_dicts(payload)
    if difference == "aligned":
        assert rs.to_spectrodataset().y().shape[0] == 4
    else:
        with pytest.raises(ValueError, match="different sample axes at record index 0"):
            rs.to_spectrodataset()
