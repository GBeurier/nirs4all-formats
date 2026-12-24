# Data Model

The Rust core emits `SpectralRecord` values. Bindings may expose equivalent
language-native shapes, but the Rust model is canonical.

## SpectralAxis

One axis belongs to one dimension of one signal. This avoids assuming that
every channel in a file shares the same x-axis.

Fields:

- `values`: native axis values as `f64` (must be finite);
- `unit`: `nm`, `cm-1`, `um`, `thz`, `index`, etc.;
- `kind`: wavelength, wavenumber, frequency, energy, time or index;
- `order`: ascending, descending or non-monotonic.

`SpectralAxis::index(n)` builds a 0-based ascending `index`-kind axis for an
uncalibrated dimension (e.g. a spatial pixel row).

## SpectralArray

One named signal channel. The canonical layout is N-dimensional and lossless:
`values` is a flat, **C-order (row-major)** buffer of `product(shape)`
elements. Exactly one dimension is the spectral axis (named `x`); its
coordinate is exposed directly as `axis` so a plain 1-D spectrum stays
ergonomic, while non-spectral dimensions keep their coordinate in `coords`.

Fields:

- `axis`: coordinate of the spectral (`x`) dimension;
- `values`: flat C-order buffer, `values.len() == product(shape)`;
- `shape`: per-dimension extent, `shape.len() == dims.len()`, all `> 0`;
- `dims`: dimension names — unique, non-empty, **exactly one is `x`**;
- `coords`: one `SpectralAxis` per non-`x` dimension, keyed by dim name
  (omitted from JSON when empty);
- `signal_type`;
- optional physical `unit`;
- `role`, such as `raw_dn`, `white_ref`, `absorbance`, `reflectance`;
- `source`, usually `file` or `derived`.

Construction:

- `SpectralArray::new(axis, values, dims, …)` — the **1-D** constructor;
  requires `dims == ["x"]` and `values.len() == axis.values.len()`.
- `SpectralArray::new_nd(shape, dims, axis, coords, values, …)` — the only
  path for multi-dimensional signals (e.g. an image cube slice
  `dims = ["y","x"]`, or a `[row, col, x]` hyperspectral cube). Enforces the
  invariants above plus `coords[d].values.len() == shape[index_of(d)]`.

A 1-D spectrum is just the trivial case: `shape == [n]`, `dims == ["x"]`,
`coords` empty.

### Missing values by transport

| Transport | Signal values |
|---|---|
| Rust records and native WASM objects | IEEE `NaN` and signed infinities are preserved. |
| Record JSON, CLI, C and C-backed bindings | `NaN` and both infinities serialize as `null`. Record JSON deserializes `null` as `NaN`. The `records-json` writer reports `nonfinite_as_null` when a written signal contains any of these values. |
| Python raw reads | The PyO3 and CLI paths use the JSON representation. Python receives `None` and the NumPy record projection represents it as `NaN`. Direct Python floats provided to plan/write can carry `NaN` and infinities before export. |
| R raw reads | The native and CLI paths use the JSON representation. The raw R lists carry `NULL` for JSON `null`. |

Axis coordinates are finite on every transport. Their declared order reflects
the stored coordinate order. Monotonic coordinates may repeat and a constant
axis has ascending order.

## SpectralRecord

One normalized sample or acquisition unit.

Fields:

- `signals`: named signal channels;
- `signal_type`: dominant signal type for convenience;
- `targets`: lab reference values for modelling;
- `metadata`: JSON-serializable acquisition/instrument/sample metadata;
- `provenance`: reader, format, source hashes and warnings;
- `quality_flags`: explicit caveats.

Rust planning and writing validate every supplied record. The same check applies
through the C, Python and WASM adapters. A record must contain at least one
signal and one provenance source and declare `record_schema_version = "0.2.0"`.
Each array must have a checked shape product matching its buffer length and
exactly one coordinate per dimension, using `axis` for `x` and `coords` for
all other dimensions. Diagnostics include the one-based record index and the
affected signal where applicable. Python and WASM expose the category
`invalid_data` on the exception's `code` property, and C returns
`N4FMT_STATUS_INVALID_DATA`.

Python dictionary imports through `SpectralRecord.from_dict` and
`SpectralRecordSet.from_dicts` use the Rust check and require the native
extension. Rust callers deserializing into the public struct directly can use
`SpectralRecord::validate` before using its fields. The writer emits normalized
JSON for interchange; the vendor reader registry reads instrument formats.

## Hyperspectral record profile

ENVI Standard and the AVIRIS 92AV3C ERDAS LAN profile emit one record per
pixel by default, using absolute zero-based row and column indices in the
original scene. Pixel ids are `pixel_y{row}_x{col}`. Rectangular ROI bounds are
half-open with omitted ends spanning to the scene edge. Full and windowed pixel
records follow row-major order. Sparse pixel reads use caller order and retain
duplicates. A sparse selection cannot be emitted as a single dense record.

With `single_record`, the signal has `dims = ["row", "col", "x"]` and shape
`[selected_rows, selected_cols, bands]`. Values are in C-order with bands
contiguous. `coords.row` and `coords.col` are absolute pixel indices with unit
`pixel`. ROI starts are the first values of those coordinates. `axis` is the
signal's spectral coordinate, retaining native values, unit and order. The
coordinate unit for the grid remains `pixel` even when map units are available.

ENVI preserves `metadata.envi.map_info` and `coordinate_system_string` in both
layouts, along with the parsed map metadata when available. UTM records may
carry zone, hemisphere and datum. Geographic Lat/Lon records expose their
datum without a UTM zone or hemisphere. `metadata.map_unit` is the normalized
map unit. ENVI map reference pixels are one-based. With an
unrotated map, the map coordinate for absolute `(row, col)` is
`x = map_ref_x + (col + 1 - map_ref_pixel_x) * map_pixel_size_x` and
`y = map_ref_y - (row + 1 - map_ref_pixel_y) * map_pixel_size_y`. Pixel records
also expose these as `spatial_x` and `spatial_y`. A declared finite rotation
is exposed as `metadata.map_rotation_degrees`. The reader retains the original
map header and omits computed map coordinates for nonzero or invalid rotation,
with `envi_standard_unsupported_map_rotation` or
`envi_standard_invalid_map_rotation` in provenance. The scoped ERDAS profile
presents pixel coordinates and does not interpret other legacy header fields
as a CRS.

ENVI Standard writes ignored or nonfinite voxels as `NaN` at their original
positions in `spectrum.values` for both pixel and dense records. JSON transports
expose these gaps as `null`. Derive validity from finite signal values in the
signal's own shape and order. The record carries no separate voxel mask. The
header sentinel remains in `metadata.envi.data_ignore_value_raw`; its parsed
numeric value is available in `metadata.envi.data_ignore_value` when representable.
For integer storage, the sentinel must be an exact in-range integer. Decimal
and exponent spellings are parsed without floating-point rounding. Comparison
uses the stored bytes, and the numeric metadata retains the exact signed or
unsigned integer even above 2^53. The raw string preserves the original
spelling even in clients whose JSON numbers have limited precision.

Starting with Formats 0.4.2, the decoder emits selected 64-bit integer measurements from both
ENVI profiles only when they are exactly representable in binary64. ENVI
Standard matches the source ignore value first and emits the corresponding
missing value. ENVI Spectral Library keeps its raw-value policy.

The source band-use flags in `metadata.envi.bbl` are ordered along the spectral
axis. Each flag is an exact numeric `1` (usable) or `0` (bad). A bad-band flag
remains independent of voxel missingness. It does not erase a finite sample
or remove a band from the axis. The caller chooses how to use flagged bands.
Malformed declarations retain their raw fields and add a provenance warning.

This ENVI Standard decoded-value change begins with package 0.4.0. Geometry,
source hashes and record schema 0.2.0 stay compatible.

ERDAS retains all class codes, including `0`, under `targets.land_cover_class`
for pixel records, or `metadata.land_cover_class_grid` for dense records. The
nested grid is indexed by the ROI-local row and column corresponding to the
absolute signal coordinates. With no GIS companion, the field is absent. Class
codes do not imply voxel validity. Provenance SHA-256 covers whole source files,
including byte prefixes, data outside the ROI and every used companion.

### IO mapping and current support

A dense Formats signal maps to a single observation in IO's `NdTensor`
(`cube_hwb`, shape `[1, row, col, band]`), adding the observation dimension
without transposing the payload. This requires an explicit observation id from
IO. A class grid maps to an aligned label `MaskBlock` (`segmentation_mask`),
sharing the observation id and spatial origin. If an IO adapter materializes voxel validity, it derives it from finite
values with the signal's full shape and band order. Voxel validity stays
distinct from the label mask and source band-use flags. Pixel records instead give spectra and optional
scalar classes aligned by scene identity plus absolute pixel coordinates.
The IO owner must choose observation identity, retain axes and CRS as aligned
metadata, and apply any target or grouping policy.

The current Rust IO facade uses the Formats 0.2.15 typed XLSX API only. Its
`NdTensor` and `MaskBlock` are URI-backed descriptors, and its tabular loader
has no Formats cube entry point. In a source-checkout probe, the Python oracle
refused both dense Formats `SpectralRecordSet` inputs to `load(..., target="package")`
with `SpecError: cannot build a DatasetSpec from SpectralRecordSet`. On the
explicit tabular source path, the oracle now rejects recognized ENVI Standard
cubes before CSV fallback, which previously gave a spurious one-row table for
the test scene. IO delegates identification to the optional Formats probe.
With that dependency absent, `.hdr` and same-stem `.hdr`-paired `.img` or `.dat`
inputs require it to resolve the ambiguity. Unpaired `.dat` tables retain the
ordinary CSV fallback. The ERDAS file path produced a 21,025-row `FeatureMatrix`
through the per-pixel projection, without the dense dimensions or aligned
annotations. Direct ENVI and ERDAS cube materialization into IO is unsupported.
This mapping specifies the handoff contract for a future IO adapter.

## Default signal

A file can hold several signals: the reflectance, the counts of the sample and
its white and dark references. When the user names none, Rust
(`default_signal`), Python, R and JavaScript (`defaultSignal`) choose one name
for the whole file, the first of:

1. a signal named `absorbance`, `reflectance` or `transmittance`, in this order;
2. a signal of the type absorbance, reflectance or transmittance;
3. a signal of the type of its record, except raw counts;
4. any other signal of the sample, such as `processed` or `irradiance`;
5. the raw counts or the single beam of the sample, then its interferogram.

Signals of the same rank go by name, `signal` first. A reference, a dark, a
calibration or an uncertainty is chosen only when the file holds nothing else, in
the same order of types. A background file therefore opens on its reference
spectrum, without an error. Name the signal, for example
`signal="white_reference"`, to load another one.

## Binding Exports

Python exports should include:

- raw record access;
- numpy matrix and axis helpers;
- pandas DataFrame conversion;
- sklearn dataset/provider classes;
- torch dataset adapters.

R exports should include:

- raw record access;
- matrix plus wavelength vector;
- data.frame/tibble conversion;
- target extraction helpers.
