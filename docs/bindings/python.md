# Python Binding

Python bindings are thin wrappers over the Rust core. Parser logic must stay in
Rust. There are two layers: raw access and the lossless object model.

## Raw access

Records exactly as the Rust core emits them, as plain dicts:

- `open_records(path)`: normalized records as Python dictionaries;
- `open_bytes(name, payload)`: decode in-memory bytes. An identified input
  missing a required companion raises an `OSError` with `code="unsupported_sidecar"`.
- `open_with_sidecars(name, payload, sidecars)`: decode bytes plus a
  `{name: bytes}` map of companion files;
- `probe_path(path)`: ordered candidate readers without a full parse;
- `walk_path(path, ...)`: recursive per-file outcomes;
- `export_targets()`, `write_records(records, target, **options)` and
  `convert_path(path, target, out_dir, **options)`: [exports](../EXPORTS.md).

`convert_path` writes into an existing directory and returns `format`, `files`
and `losses`. The in-memory `write_records` call also reports `conversions`.

## Lossless object model

`open_recordset(path)` returns a `SpectralRecordSet`, a
faithful mirror of the
Rust `SpectralRecord`: every signal, its N-dimensional `shape`/`dims`, the
spectral `axis`, per-dimension `coords`, full `metadata` and `provenance`.
Nothing is reshaped, aligned or dropped. The dataclasses are `SpectralRecordSet`,
`SpectralRecord`, `SpectralArray`, `SpectralAxis`, `SourceFile`, `Provenance`.
`SpectralArray.values` is reshaped to `shape` (C-order); `SpectralArray.to_xarray()`
returns a labelled `xarray.DataArray` when xarray is installed.

`open_records`, `open_recordset`, `open_bytes` and `open_with_sidecars` accept
the keyword options `rows=(start, end)`, `cols=(start, end)`, `pixels` and
`single_record`. Window bounds are half-open and an end of `None` reaches the
edge of the scene. The sparse `pixels` option accepts an ordered sequence of
absolute `(row, col)` pairs and retains duplicates. Windows and sparse pixels
are mutually exclusive. The [hyperspectral profile](../DATA_MODEL.md#hyperspectral-record-profile)
specifies the selection and alignment contract.

`single_record=True` asks the cube readers (ENVI Standard, AVIRIS/ERDAS LAN)
to emit one N-dimensional record (`dims = ["row", "col", "x"]`, with `row`/`col`
coordinates) instead of one record per pixel. Dense records require a full
scene or a rectangular window.
Projecting such a record (`to_numpy`, `to_sklearn`, …) flattens `row`/`col`
back into samples, so you still get `X[n_pixels, n_bands]` for modelling.

## Projections (explicit, possibly lossy)

Methods on `SpectralRecordSet` flatten the chosen feature dimension into columns
and every other dimension into samples. Without `signal` they load
`default_signal()`, see [default signal](../DATA_MODEL.md#default-signal):

- `to_numpy(signal=None, feature_dim="x")`: `(X[n_samples, n_features], axis)`;
- `to_pandas(signal=None)`: wide DataFrame with scalar metadata, reserved
  `nirs4all_formats.*` provenance columns, targets and `x_<axis>` columns.
  Metadata columns appear in first-seen order and absent values are missing.
  Colliding names use a `metadata.` or `target.` prefix, with `#1`, `#2`,
  and so on if needed. A second point at the same coordinate, from another
  detector, is `x_<axis>#1`;
- `to_polars(signal=None)`: same wide table as `to_pandas`, as a polars
  DataFrame (the backend nirs4all's `SpectroDataset.metadata()` uses);
- `to_pandas_long()`: loss-minimising long frame, one row per
  `(record, signal, point)`;
- `to_sklearn(signal=None, target=None)`: scikit-learn `Bunch`;
- `to_torch(signal=None, target=None)`: a `torch.utils.data.TensorDataset`
  (float32);
- `to_spectrodataset(name=..., signals=None, target=None)`: a nirs4all
  `SpectroDataset` where each signal becomes a source; provenance and quality
  flags travel as reserved `nirs4all_formats.*` metadata columns (including JSON
  blobs) so model reports can trace file origin.

Projection contract: records that disagree on the feature axis raise a strict
error with a projection report (resample with nirs4all before projecting). A
record missing a selected signal contributes a NaN-filled row.

## Transport

- native PyO3 extension (`_native`) built by maturin is used when present;
- for path reads, the bridge otherwise calls `nirs4all-formats read-json` with
  the cube options. `NIRS4ALL_FORMATS_CLI` can
  point to a prebuilt binary, and in a source checkout it falls back to
  `cargo run -p nirs4all-formats-cli`;
- bytes and bytes-plus-companions reads require the native extension.

`walk_path()` decodes recognized files on both paths. A parsed entry's `records`
field holds the list of records with the native extension and the record count
with the CLI fallback.

## Examples

Load, inspect, then project to a modelling matrix:

```python
import nirs4all_formats as nio

rs = nio.open_recordset("spectrum.asd")
print(rs.signal_names(), len(rs))   # the names differ by file, here ['reflectance']

X, axis = rs.to_numpy(signal="reflectance")   # (X[n_samples, n_features], axis)
df      = rs.to_pandas()                        # wide frame for inspection/export
```

Select part of an ENVI Standard cube:

```python
# Rectangular ROI window (half-open) or an ordered sparse pixel list
roi    = nio.open_records("cube.hdr", rows=(10, 20), cols=(30, 40))
sparse = nio.open_records("cube.hdr", pixels=[(10, 20), (11, 21)])

# Keep the spatial grid as one N-dimensional record, then project
grid   = nio.open_recordset("cube.hdr", rows=(10, 20), cols=(30, 40), single_record=True)
arr    = grid.records[0].signals["spectrum"]
cube   = arr.to_xarray()                        # dims ("row", "col", "x")
X, ax  = grid.to_numpy(signal="spectrum")       # row/col flattened into samples
```

Decode in memory (e.g. an upload), routing sidecar formats explicitly:

```python
records = nio.open_bytes("spectrum.jdx", payload)               # bytes
cube    = nio.open_with_sidecars("cube.img", img_bytes,
                                 {"cube.hdr": hdr_bytes})
```
