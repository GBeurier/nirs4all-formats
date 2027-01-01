"""Raw access to the Rust reader pipeline (native PyO3 with a CLI fallback).

These functions return the records exactly as the Rust core emits them, as
plain dicts/lists. The lossless object model and the lossy projections live in
:mod:`nirs4all_formats.records`.
"""

from __future__ import annotations

import json
import os
import shlex
import shutil
import subprocess
from collections.abc import Mapping, Sequence
from importlib import import_module
from pathlib import Path
from types import ModuleType
from typing import Any

_native: ModuleType | None
try:
    _native = import_module("._native", __package__)
except ImportError:  # pragma: no cover - fallback when the wheel was not built
    _native = None


def open_records(
    path: str | Path,
    *,
    rows: tuple[int, int | None] | None = None,
    cols: tuple[int, int | None] | None = None,
    pixels: Sequence[tuple[int, int]] | None = None,
    single_record: bool = False,
) -> list[dict[str, Any]]:
    """Read a file through the Rust backend and return normalized records.

    ``single_record=True`` asks cube readers (ENVI Standard, AVIRIS/ERDAS
    LAN) to emit a single N-dimensional record instead of one per pixel.
    """

    if _native is not None:
        records = _native.open_path(
            str(path), rows=rows, cols=cols, pixels=pixels, single_record=single_record
        )
        if not isinstance(records, list):
            raise TypeError("native reader returned a non-list payload")
        return [record for record in records if isinstance(record, dict)]

    args = ["read-json", str(path)]
    for flag, bounds in (("--rows", rows), ("--cols", cols)):
        if bounds is not None:
            start, end = bounds
            args.extend([flag, f"{start}:{'' if end is None else end}"])
    if pixels is not None:
        if len(pixels) == 0:
            raise ValueError("pixels must contain at least one coordinate")
        for row, col in pixels:
            args.extend(["--pixel", f"{row},{col}"])
    if single_record:
        args.append("--single-record")
    raw = _run_rust_reader_command(args)
    records = json.loads(raw)
    if not isinstance(records, list):
        raise TypeError("Rust reader returned a non-list JSON payload")
    return [record for record in records if isinstance(record, dict)]


def open_bytes(
    name: str | Path,
    payload: bytes,
    *,
    rows: tuple[int, int | None] | None = None,
    cols: tuple[int, int | None] | None = None,
    pixels: Sequence[tuple[int, int]] | None = None,
    single_record: bool = False,
) -> list[dict[str, Any]]:
    """Read raw bytes through the native Rust backend.

    `name` is the input file name (used for extension sniffing and
    provenance). Sidecar formats (ENVI Standard, AVIRIS LAN, FGI HDF5+XML,
    MATLAB Indian Pines, NetCDF MFRSR with QC sidecar) raise
    ``UnsupportedSidecar`` here; use :func:`open_with_sidecars` to decode
    them without touching the filesystem.
    """

    if _native is None:
        raise RuntimeError(
            "open_bytes requires the native PyO3 extension. Reinstall the wheel "
            "via `maturin develop` or `pip install nirs4all-formats`."
        )
    records = _native.open_bytes(
        str(name), payload, rows=rows, cols=cols, pixels=pixels, single_record=single_record
    )
    if not isinstance(records, list):
        raise TypeError("native open_bytes returned a non-list payload")
    return [record for record in records if isinstance(record, dict)]


def open_with_sidecars(
    name: str | Path,
    payload: bytes,
    sidecars: Mapping[str, bytes],
    *,
    rows: tuple[int, int | None] | None = None,
    cols: tuple[int, int | None] | None = None,
    pixels: Sequence[tuple[int, int]] | None = None,
    single_record: bool = False,
) -> list[dict[str, Any]]:
    """Read bytes plus a mapping of sidecar names to byte payloads.

    Keys in `sidecars` are interpreted as relative paths next to the
    primary file: ENVI Standard wants ``"<stem>.hdr"``, AVIRIS LAN wants
    ``"<stem>.spc"`` and optionally ``"92AV3GT.GIS"``, FGI XML wants the
    HDF5 path referenced in ``<DataReference>``.
    """

    if _native is None:
        raise RuntimeError(
            "open_with_sidecars requires the native PyO3 extension. Reinstall "
            "the wheel via `maturin develop` or `pip install nirs4all-formats`."
        )
    records = _native.open_with_sidecars(
        str(name),
        payload,
        dict(sidecars),
        rows=rows,
        cols=cols,
        pixels=pixels,
        single_record=single_record,
    )
    if not isinstance(records, list):
        raise TypeError("native open_with_sidecars returned a non-list payload")
    return [record for record in records if isinstance(record, dict)]


def probe_path(path: str | Path) -> list[dict[str, Any]]:
    """Return ordered candidate readers without parsing the full file."""

    if _native is not None:
        probes = _native.probe_path(str(path))
        if not isinstance(probes, list):
            raise TypeError("native probe_path returned a non-list payload")
        return [probe for probe in probes if isinstance(probe, dict)]

    raw = _run_rust_reader_command(["probe", str(path)])
    probes = json.loads(raw)
    if not isinstance(probes, list):
        raise TypeError("probe returned a non-list payload")
    return [probe for probe in probes if isinstance(probe, dict)]


def walk_path(
    path: str | Path,
    *,
    max_depth: int | None = None,
    include_hidden: bool = False,
    follow_symlinks: bool = False,
    include_unsupported: bool = False,
) -> list[dict[str, Any]]:
    """Recursively scan a tree and return per-file outcomes.

    Each entry is a dict with at least `path` and `status` ∈ {`parsed`,
    `error`, `unsupported`}. Recognized files are decoded. Parsed entries carry
    `format` and `records`, a record list on the native path or a count on the CLI path.
    """

    if _native is not None:
        entries = _native.walk_path(
            str(path),
            max_depth=max_depth,
            include_hidden=include_hidden,
            follow_symlinks=follow_symlinks,
            include_unsupported=include_unsupported,
        )
        if not isinstance(entries, list):
            raise TypeError("native walk_path returned a non-list payload")
        return [entry for entry in entries if isinstance(entry, dict)]

    args = ["scan", str(path)]
    if max_depth is not None:
        args.extend(["--max-depth", str(max_depth)])
    if include_hidden:
        args.append("--include-hidden")
    if follow_symlinks:
        args.append("--follow-symlinks")
    if include_unsupported:
        args.append("--include-unsupported")
    args.append("--json")
    raw = _run_rust_reader_command(args)
    payload = json.loads(raw)
    entries = payload.get("entries") if isinstance(payload, Mapping) else None
    if not isinstance(entries, list):
        raise TypeError("scan returned no entries array")
    return [entry for entry in entries if isinstance(entry, dict)]


def export_targets() -> dict[str, list[dict[str, Any]]]:
    """Return the export ``formats``, ``software`` presets and ``requirements``.

    A preset names a format the software documents as importable; its
    ``tested`` flag tells whether an import of our files was verified. Each
    requirement entry lists the signal types, axis units, grids and limits a
    format accepts.
    """

    targets = _require_writer().export_targets()
    if not isinstance(targets, dict):
        raise TypeError("native export_targets returned a non-dict payload")
    return targets


def default_signal(records: Sequence[Mapping[str, Any]]) -> str:
    """Return the signal to load from ``records`` when the user names none.

    Only ``signal_type`` and, for each of the ``signals``, ``signal_type`` and
    ``role`` are read.
    """

    if _native is not None:
        return str(_native.default_signal(list(records)))
    return _run_rust_reader_command(["default-signal"], json.dumps(list(records))).strip()


def write_records(
    records: Sequence[Mapping[str, Any]], target: str, **options: Any
) -> dict[str, Any]:
    """Write records to ``target``, an export format or a software preset.

    Args:
        records: Records as returned by :func:`open_records`.
        target: Identifier listed by :func:`export_targets`.
        **options: ``signal``, ``base_name``, ``extension``,
            ``axis_tolerance``, ``multi``, ``delimiter`` and ``zip``.

    Returns:
        A dict with ``format``, ``files`` (``name``, ``media_type`` and
        ``bytes``), ``losses``, the information the target does not carry,
        and ``conversions``, the steps listed under the record metadata key
        ``conversions`` for the exported signals.

    Raises:
        ValueError: If the target is unknown or cannot hold the records.
    """

    output = _require_writer().write_records(list(records), target, options)
    if not isinstance(output, dict):
        raise TypeError("native write_records returned a non-dict payload")
    return output


def plan_conversion(
    records: Sequence[Mapping[str, Any]], target: str | None = None, **options: Any
) -> dict[str, Any]:
    """Plan the conversions that make ``records`` writable for ``target``.

    Nothing is computed: each step names the nirs4all-methods method that
    computes it. Questions are answered by planning again with the option
    named by their ``id``.

    Args:
        records: Records as returned by :func:`open_records`.
        target: Identifier listed by :func:`export_targets`, or ``None`` to
            plan the options alone.
        **options: ``signal``, ``signal_type``, ``axis_unit``, ``grid``,
            ``grid_step``, ``grid_min``, ``grid_max``, ``interpolation``,
            ``source_scale``, ``assume_signal_type``, ``absorbance_origin``,
            ``axis_tolerance`` and ``splices`` (the first axis value of each
            following detector, for the splice correction of a ratio to
            references).

    Returns:
        The plan: ``status``, ``steps``, ``questions``, ``refusals``,
        ``candidates``, ``output`` and ``notes``.

    Raises:
        ValueError: If the target is unknown or an option is invalid.
    """

    plan = _require_writer().plan_conversion(list(records), target, options)
    if not isinstance(plan, dict):
        raise TypeError("native plan_conversion returned a non-dict payload")
    return plan


def convert_path(
    path: str | Path,
    target: str,
    out_dir: str | Path,
    *,
    overwrite: bool = False,
    **options: Any,
) -> dict[str, Any]:
    """Read ``path`` and save its spectra to ``target`` files in ``out_dir``.

    ``out_dir`` must already exist. ``options`` are those of :func:`write_records`.
    Nothing is written when a file exists and ``overwrite`` is false. Returns
    ``format``, the saved ``files`` as paths, and ``losses``.
    """

    output = write_records(open_records(path), target, **options)
    files = [(Path(out_dir) / file["name"], file["bytes"]) for file in output["files"]]
    if not overwrite:
        for destination, _ in files:
            if destination.exists():
                raise FileExistsError(str(destination))
    for destination, payload in files:
        destination.write_bytes(payload)
    return {
        "format": output["format"],
        "files": [destination for destination, _ in files],
        "losses": output["losses"],
    }


def _require_writer() -> ModuleType:
    if _native is None:
        raise RuntimeError(
            "exports require the native PyO3 extension. Reinstall the wheel "
            "via `maturin develop` or `pip install nirs4all-formats`."
        )
    return _native


def _run_rust_reader_command(args: Sequence[str], stdin: str | None = None) -> str:
    command = _reader_command()
    process = subprocess.run(
        [*command, *args],
        check=False,
        capture_output=True,
        text=True,
        input=stdin,
    )
    if process.returncode != 0:
        raise RuntimeError(
            process.stderr.strip() or f"Rust reader failed with {process.returncode}"
        )
    return process.stdout


def _reader_command() -> list[str]:
    explicit = os.environ.get("NIRS4ALL_FORMATS_CLI")
    if explicit:
        return shlex.split(explicit)

    binary = shutil.which("nirs4all-formats")
    if binary:
        return [binary]

    cargo = shutil.which("cargo")
    if not cargo:
        rustup_cargo = Path.home() / ".cargo" / "bin" / "cargo"
        cargo = str(rustup_cargo) if rustup_cargo.exists() else None
    repo_root = _repo_root()
    if cargo and repo_root:
        return [
            cargo,
            "run",
            "-q",
            "-p",
            "nirs4all-formats-cli",
            "--manifest-path",
            str(repo_root / "Cargo.toml"),
            "--",
        ]

    raise RuntimeError("Cannot find nirs4all-formats CLI binary or source workspace")


def _repo_root() -> Path | None:
    for parent in Path(__file__).resolve().parents:
        if (parent / "Cargo.toml").exists() and (
            parent / "crates" / "nirs4all-formats-cli"
        ).exists():
            return parent
    return None
