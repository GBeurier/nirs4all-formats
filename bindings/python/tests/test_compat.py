import json
import sys
from collections.abc import Sequence
from pathlib import Path
from types import ModuleType
from typing import Any

import numpy as np
import pytest
from nirs4all_formats import (
    SpectralRecordSet,
    _compat,
    open_bytes,
    open_records,
    open_recordset,
    open_with_sidecars,
    probe_path,
    walk_path,
)
from nirs4all_formats._compat import _native


def test_open_records_uses_rust_backend() -> None:
    records = open_records(sample("samples/csv_tsv/synthetic_nirs.csv"))

    assert len(records) == 50
    assert records[0]["provenance"]["format"] == "delimited-text"


def test_recordset_is_lossless_mirror() -> None:
    rs = open_recordset(sample("samples/csv_tsv/synthetic_nirs.csv"))

    assert isinstance(rs, SpectralRecordSet)
    assert len(rs) == 50
    record = rs.records[0]
    assert record.provenance.format == "delimited-text"
    signal = next(iter(record.signals.values()))
    # 1-D spectrum: shape == [n], dims == ["x"], coords empty, axis preserved.
    assert signal.dims == ("x",)
    assert signal.shape == (signal.axis.values.shape[0],)
    assert signal.coords == {}
    assert signal.values.shape == signal.axis.values.shape


def test_to_numpy_and_sklearn_shapes() -> None:
    rs = open_recordset(sample("samples/csv_tsv/synthetic_nirs.csv"))

    x, axis = rs.to_numpy()
    bunch = rs.to_sklearn()

    assert x.shape == (50, 200)
    assert axis.shape == (200,)
    assert bunch.data.shape == (50, 200)
    assert bunch.target.shape == (50,)
    assert bunch.target_name == "protein"


def test_to_pandas_carries_provenance_columns() -> None:
    pytest.importorskip("pandas")
    rs = open_recordset(sample("samples/csv_tsv/synthetic_nirs.csv"))

    frame = rs.to_pandas()
    assert frame.shape[0] == 50
    assert "nirs4all_formats.format" in frame.columns
    assert frame["nirs4all_formats.format"].iloc[0] == "delimited-text"
    assert "protein" in frame.columns


def test_heterogeneous_axes_raise_in_strict_projection() -> None:
    # Two records with different feature axes must refuse to project.
    payload = [
        _fake_record(axis=[1.0, 2.0, 3.0], values=[0.1, 0.2, 0.3]),
        _fake_record(axis=[1.0, 2.0, 3.0, 4.0], values=[0.1, 0.2, 0.3, 0.4]),
    ]
    rs = SpectralRecordSet.from_dicts(payload)
    with pytest.raises(ValueError, match="different feature axes"):
        rs.to_numpy(signal="absorbance")


@pytest.mark.parametrize(
    ("field", "replacement"),
    [("values", [400.0, 600.0, 700.0]), ("unit", "um"), ("kind", "wavenumber")],
)
def test_projection_checks_full_axis_identity(field: str, replacement: str | list[float]) -> None:
    a = _fake_record(axis=[400.0, 500.0, 700.0], values=[1.0, 2.0, 3.0])
    b = _fake_record(axis=[400.0, 500.0, 700.0], values=[4.0, 5.0, 6.0])
    b["signals"]["absorbance"]["axis"][field] = replacement
    rs = SpectralRecordSet.from_dicts([a, b])
    with pytest.raises(ValueError, match="different feature axes.*record indices 0 and 1"):
        rs.to_numpy(signal="absorbance")


def test_missing_signal_is_nan_filled() -> None:
    import numpy as np

    payload = [
        _fake_record(axis=[1.0, 2.0], values=[0.1, 0.2]),
        _fake_record(axis=[1.0, 2.0], values=[0.3, 0.4], signal="reflectance"),
    ]
    rs = SpectralRecordSet.from_dicts(payload)
    x, _axis = rs.to_numpy(signal="absorbance")
    assert x.shape == (2, 2)
    assert np.isnan(x[1]).all()  # second record lacks "absorbance"


def test_spectrodataset_refuses_an_incompatible_sdk(monkeypatch: pytest.MonkeyPatch) -> None:
    sdk = ModuleType("nirs4all")
    monkeypatch.setattr(sdk, "__version__", "0.9.1", raising=False)
    monkeypatch.setitem(sys.modules, "nirs4all", sdk)
    rs = open_recordset(sample("samples/csv_tsv/synthetic_nirs.csv"))
    with pytest.raises(ImportError, match=r"nirs4all 1\.11 API.*Detected nirs4all 0\.9\.1"):
        rs.to_spectrodataset()


def test_nirs4all_spectrodataset_keeps_values_and_positions() -> None:
    pytest.importorskip("nirs4all", minversion="1.11.0")
    rs = open_recordset(sample("samples/csv_tsv/synthetic_nirs.csv"))
    x, axis = rs.to_numpy()

    dataset = rs.to_spectrodataset(name="smoke")

    assert type(dataset).__name__ == "SpectroDataset"
    np.testing.assert_array_equal(dataset.x(None), x)
    assert [float(name) for name in dataset.headers(0)] == axis.tolist()


def test_nirs4all_spectrodataset_names_the_points_of_an_unknown_unit() -> None:
    pytest.importorskip("nirs4all", minversion="1.11.0")
    rs = open_recordset(sample("samples/envi_sli/aster_granite.spectrum.txt"))

    dataset = rs.to_spectrodataset()

    assert dataset.headers(0)[:2] == ["x_14.0112", "x_13.9734"]


def test_probe_path_returns_candidates() -> None:
    probes = probe_path(sample("samples/csv_tsv/synthetic_nirs.csv"))
    assert probes
    assert probes[0]["format"] == "delimited-text"


def test_walk_path_returns_outcomes() -> None:
    entries = walk_path(sample("samples/asd"))
    assert entries
    assert all(entry["status"] == "parsed" for entry in entries)
    assert {entry["format"] for entry in entries} == {"asd-fieldspec"}


def test_native_extension_is_built_for_this_wheel() -> None:
    assert _native is not None, "native PyO3 extension was not built"
    records = _native.open_path(
        str(sample("samples/hyperspectral_cubes/synthetic/synthetic_aviris.lan")),
        pixels=[(0, 0), (10, 10)],
    )
    assert len(records) == 2
    assert records[0]["metadata"]["sample_id"] == "pixel_y0_x0"


def test_single_record_cube_via_recordset() -> None:
    lan = sample("samples/hyperspectral_cubes/synthetic/synthetic_aviris.lan")
    rs = open_recordset(lan, single_record=True)
    assert len(rs) == 1
    signal = rs.records[0].signals["raw_counts"]
    assert signal.shape == (145, 145, 220)
    assert signal.dims == ("row", "col", "x")
    assert set(signal.coords) == {"row", "col"}
    # Projecting the N-D cube flattens the 145x145 grid into samples.
    x, axis = rs.to_numpy(signal="raw_counts")
    assert x.shape == (145 * 145, 220)
    assert axis.shape == (220,)


def test_cube_keywords_preserve_shape_coordinates_and_missingness() -> None:
    path = sample("samples/envi_sli/synthetic_roi.img")
    header = path.with_suffix(".hdr")
    records = open_records(path, rows=(1, 3), cols=(1, None), single_record=True)
    from_bytes = open_with_sidecars(
        path,
        path.read_bytes(),
        {header.name: header.read_bytes()},
        rows=(1, 3),
        cols=(1, None),
        single_record=True,
    )
    assert from_bytes == records
    assert len(records) == 1
    assert records[0]["signals"]["spectrum"]["shape"] == [2, 3, 2]
    assert records[0]["signals"]["spectrum"]["values"][2] is None
    assert "validity_mask" not in records[0]["metadata"]
    assert records[0]["metadata"]["envi"]["data_ignore_value_raw"] == "-9999"
    recordset = open_recordset(path, rows=(1, 3), cols=(1, None), single_record=True)
    signal = recordset.records[0].signals["spectrum"]
    assert signal.shape == (2, 3, 2)
    assert signal.dims == ("row", "col", "x")
    assert signal.coords["row"].values.tolist() == [1, 2]
    assert signal.coords["col"].values.tolist() == [1, 2, 3]
    assert np.isnan(signal.values[0, 1, 0])
    x, _axis = recordset.to_numpy()
    assert np.isnan(x[1, 0])
    assert x[1, 1] == 121

    sparse = open_records(path, pixels=((2, 3), (1, 2), (2, 3)))
    assert [record["metadata"]["sample_id"] for record in sparse] == [
        "pixel_y2_x3",
        "pixel_y1_x2",
        "pixel_y2_x3",
    ]
    with pytest.raises(OSError, match="sparse pixel mask is incompatible"):
        open_records(path, pixels=[(0, 0)], single_record=True)
    with pytest.raises(ValueError, match="cannot be combined"):
        open_bytes(header.name, header.read_bytes(), rows=(1, 3), pixels=[(1, 1)])
    with pytest.raises(OSError, match="sidecar") as exc:
        open_bytes(header.name, header.read_bytes(), cols=(1, None), single_record=True)
    assert vars(exc.value)["code"] == "unsupported_sidecar"


def test_cli_fallback_forwards_cube_keywords(monkeypatch: pytest.MonkeyPatch) -> None:
    path = sample("samples/envi_sli/synthetic_roi.img")
    dense = open_records(path, rows=(1, 3), cols=(1, None), single_record=True)
    sparse = open_records(path, pixels=[(2, 3), (1, 2), (2, 3)])
    calls: list[list[str]] = []

    def run_reader(args: Sequence[str]) -> str:
        calls.append(list(args))
        return json.dumps(dense if "--single-record" in args else sparse)

    monkeypatch.setattr(_compat, "_native", None)
    monkeypatch.setattr(_compat, "_run_rust_reader_command", run_reader)
    assert open_records(path, pixels=[(2, 3), (1, 2), (2, 3)]) == sparse
    recordset = open_recordset(path, rows=(1, 3), cols=(1, None), single_record=True)
    assert recordset.records[0].signals["spectrum"].shape == (2, 3, 2)
    assert calls == [
        ["read-json", str(path), "--pixel", "2,3", "--pixel", "1,2", "--pixel", "2,3"],
        ["read-json", str(path), "--rows", "1:3", "--cols", "1:", "--single-record"],
    ]


def test_open_bytes_matches_open_records_for_text_fixture() -> None:
    path = sample("samples/csv_tsv/synthetic_nirs.csv")
    payload = path.read_bytes()
    from_records = open_records(path)
    from_bytes = open_bytes(path.name, payload)
    assert len(from_bytes) == len(from_records) == 50
    signal_key = next(iter(from_records[0]["signals"]))
    assert (
        from_bytes[0]["signals"][signal_key]["values"]
        == from_records[0]["signals"][signal_key]["values"]
    )


def test_open_bytes_works_for_binary_jcamp_and_asd() -> None:
    for relative in (
        "samples/jcamp_dx/TESTSPEC.DX",
        "samples/asd/soil.asd",
    ):
        path = sample(relative)
        payload = path.read_bytes()
        records = open_bytes(path.name, payload)
        assert records, relative
        assert records[0]["signals"], relative


def _fake_record(
    *, axis: list[float], values: list[float], signal: str = "absorbance"
) -> dict[str, Any]:
    return {
        "signals": {
            signal: {
                "axis": {"values": axis, "unit": "nm", "kind": "wavelength", "order": "ascending"},
                "values": values,
                "shape": [len(values)],
                "dims": ["x"],
                "signal_type": signal,
                "unit": None,
                "role": signal,
                "source": "file",
            }
        },
        "signal_type": signal,
        "targets": {},
        "metadata": {},
        "provenance": {
            "format": "test",
            "reader": "test",
            "reader_version": "0",
            "sources": [{"path": "synthetic", "sha256": "", "role": "primary"}],
            "record_schema_version": "0.2.0",
            "warnings": [],
        },
        "quality_flags": [],
    }


def sample(relative: str) -> Path:
    return Path(__file__).resolve().parents[3] / relative
