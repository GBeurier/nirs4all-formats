# ENVI Spectral Library & Standard Cubes

> **Status:** Supported (scoped) · **Vendor:** L3Harris / ENVI (formerly Exelis / RSI) · **Extensions:** `.sli` + `.hdr` (spectral library); `.img` / `.dat` + `.hdr` (image cube)

ENVI is the de facto interchange format for hyperspectral remote sensing. A
plain-text `.hdr` header describes a binary payload, which is either a
one-band-per-row spectral library (`.sli`) or a multi-band image cube
(`.img` / `.dat`). nirs4all-formats reads both: spectral libraries become one record
per stored spectrum, and image cubes become one record per pixel (or a single
N-dimensional cube record on request).

## Instruments & software

Written by ENVI and compatible GIS/remote-sensing tools. ENVI spectral
libraries ship with reference collections such as the USGS spectral libraries
(splib06/splib07), while ENVI Standard cubes back airborne and lab hyperspectral
imagers. Committed fixtures include a synthetic little-endian float32 library, a
mini ENVI Standard cube, and the USGS AVIRIS-resampled splib06a / splib07
libraries.

## File structure

- **Header (`.hdr`)** — ASCII key/value lines beginning with `ENVI`, parsed into
  `samples`, `lines`, `bands`, `interleave`, `data type`, `byte order`, optional
  `header offset`, `wavelength = { ... }`, `wavelength units`, `spectra names`
  and (for cubes) `map info`. Brace-wrapped lists may span multiple lines.
- **Binary payload** — resolved from `data file = ...` when present, otherwise
  from the sibling file (`.sli` / `.SLI` for libraries; `.img` / `.IMG` /
  `.dat` / `.DAT` for cubes). Decoded through the shared numeric helper covering
  ENVI `data type` 1, 2, 3, 4, 5, 12, 13, 14, 15 (u8 / i16 / i32 / f32 / f64 /
  u16 / u32 / i64 / u64) in either byte order.
- **Layout constraints** — spectral libraries require `bands == 1` and BSQ
  interleave; ENVI Standard cubes support BSQ, BIL and BIP and resolve the
  interleave into C-order on read.

## What nirs4all-formats extracts

- **Signals** — one `spectrum` signal per record. The signal type is `Unknown`
  (ENVI headers carry no semantic unit field).
- **Axis** — values from `wavelength = { ... }`; the unit/kind follow
  `wavelength units` (`nm`, `um`, `cm-1`); a missing axis falls back to a
  generated index with the `envi_sli_missing_wavelength_axis_generated_index`
  warning.
- **Library records** — one record per `spectra names` entry, with
  `metadata.sample_id` and an `envi` object (dimensions, data type, interleave,
  byte order, wavelength units, sensor type).
- **Cube records** — one record per pixel, `sample_id = pixel_y{row}_x{col}`,
  `pixel_x` / `pixel_y`, and map metadata including reference pixel/map
  coordinates, pixel sizes, zone, hemisphere, datum and any finite declared
  rotation. Computed `spatial_x` / `spatial_y` apply to unrotated maps.
- **Pixel selection** — cubes accept a half-open `CubeWindow` ROI
  (`--rows START:END --cols START:END`) or an ordered sparse `CubeMask`
  (`--pixel ROW,COL` / `--pixels-file`); original pixel coordinates are
  preserved.
- **Single-record mode** — `ReadOptions::single_record()` / `--single-record`
  emits one N-dimensional record (`dims = ["row", "col", "x"]`) with `row`/`col`
  index coordinates and map-level georeferencing in metadata (rejects a sparse
  mask).
- **Provenance** — header sidecar (role `header`) and binary payload (role
  `binary`), each with SHA-256.

## Variants & support status

| Variant | Status | Notes |
|---|---|---|
| ENVI Spectral Library `.sli` + `.hdr` | Supported | One-band BSQ float/int payloads, either byte order; `spectra names` become records. |
| ENVI Standard cube `.img` / `.dat` + `.hdr` | Supported (scoped) | BSQ/BIL/BIP; per-pixel records, ROI window, sparse mask, or single N-D record. |
| USGS splib06 / splib07 (AVIRIS-resampled) | Supported | Read through both `.hdr` and direct `.sli` entry paths. |
| Legacy `.slb` spectral library | Planned | No fixture yet; low NIRS impact. |
| Specim / HySpex / Headwall / NEON cubes | Planned | Production-scale cube fixtures still wanted. |

## Limitations & known gaps

- The [hyperspectral record profile](../DATA_MODEL.md#hyperspectral-record-profile)
  defines missing voxels, retained sentinel metadata, band-use flags and
  map coordinates. Starting with package 0.4.0, ENVI Standard normalizes
  ignored voxels and nonfinite source values to missing measurements in
  the signal buffer.
- **Since 0.4.2:** Both profiles accept 64-bit integer values only when
  the value fits exactly in the binary64 signal buffer. Values above 2^53 still work when
  exactly representable. Any selected inexact value refuses the read with
  the original integer in the diagnostic. ENVI Standard compares the
  declared ignore value against the source word first and checks only
  requested voxels. ENVI Spectral Library checks the declared spectra
  under its raw-value policy.
- Both ENVI record profiles treat a missing header offset as zero. A declared
  offset must be a nonnegative integer byte count. Invalid declarations are
  refused before the binary is decoded.
- The synthetic ROI fixture exercises a nonzero header offset and a big-endian
  payload. Its test re-encodes the same scene in BSQ, BIL and BIP in both byte orders.
- The single-record cube mode rejects sparse masks; use the per-pixel layout for
  arbitrary pixel selection.

## Reference readers

The format is documented by ENVI and supported by Spectral Python (`spectral`),
R `RStoolbox::readSLI()`, `pysptools` and `rasterio`. The nirs4all-formats reader is
clean-room. Conformance output from Spectral Python is planned once the optional
dependency is present in the reverse-engineering environment.

## Samples & validation

Fixtures live under `samples/envi_sli/` (synthetic library `.hdr`/`.sli`, mini
cube `.hdr`/`.img`, synthetic ROI pair and USGS splib06a/splib07). The synthetic library
yields 50 records of 200 points over 1100–2500 nm, first record `y[0] = 0.0367427170`,
last record `y[199] = 0.0608757548`. The mini cube is 48×48 pixels × 32 bands
(first pixel first/last `100`/`3223`; last pixel `152`/`3275`), with UTM `map info`
normalized to `spatial_unit = "m"`. The USGS libraries expose 1365 (splib06a) and
3139 (splib07) records on a 224-point `um` axis (`0.38315..2.5082`). ENVI is a
sidecar-bearing format: `open_path` reads the pair from disk, `open_with_sidecars`
decodes using only the supplied `SidecarResolver`. With bytes alone, an
identified ENVI header missing its payload returns `Error::UnsupportedSidecar`.
An unidentifiable image payload alone returns `Error::UnsupportedFormat`.

## Reusable range reads and calibration

Use the Rust scene API for repeated windows from a seekable companion.

```rust
use std::path::Path;
use nirs4all_formats::{open_envi_scene, CubeWindow};

let mut scene = open_envi_scene(Path::new("camera.hdr"))?;
let calibration = scene.calibration()?.clone();
let roi = CubeWindow::new(4, Some(6), 15, Some(20));
let shape = scene.window_shape(&roi)?; // [2, 5, bands]
let record = scene.read_window(roi)?;
# Ok::<(), nirs4all_formats::Error>(())
```

The native path helper follows the native resolver, including absolute
companion references and paths outside the header directory. Use it with
trusted headers. Hosts with scoped file access can open the companion
themselves.

`EnviScene::new` accepts an explicitly paired header and an immutable
`Read + Seek` companion. On admission, it checks the layout and extent, and
computes the full binary SHA-256 using at most 1 MiB of scratch space. The
digest includes any header offset and trailing bytes. If the caller already
verified the complete digest of the same immutable source,
`EnviScene::with_verified_sha256` accepts that digest and skips the streaming
pass.

Once bound, a scene fetches only the stored voxels of each requested half-open
window in BSQ, BIL or BIP order. Window reads preserve the ordinary decoder's
C-order output, f64 values (including signed zero), missing voxels, original
coordinates, metadata and source hashes. The output needs space for the
selected voxel buffer and coordinates plus up to 1 MiB of scratch space,
independent of companion size. `window_shape` lets hosts check a memory budget
before decoding. Browser workers can use [the WASM range
source](../bindings/wasm.md#range-reads-for-envi-standard).

`read_envi_calibration` reads declared calibration directly from the header.
`EnviScene::calibration` exposes the same data after scene admission. The
descriptor carries wavelength, wavelength units, FWHM, data units, separate
radiance and reflectance gain/offset arrays, a reflectance scale factor and
the bad-band list. Arrays are in source band order and an absent field is
`None`. Known wavelength unit aliases are canonicalized. Data units preserve
their declared spelling. A malformed declared array, scale or band flag
returns an error naming the field. The reader preserves the encoded
measurements and leaves applying calibration to the caller. The ordinary
record schema and its ENVI metadata continue to use their existing fields.
See the [vendor's header field reference](https://www.nv5geospatialsoftware.com/docs/ENVIHeaderFiles.html).

## Path-read performance

Three warm-cache runs on Linux x86_64 (WSL2) used the release CLI built with
Rust 1.96.0. The baseline was 0.3.1 at `93f924a`, and the comparison was the
0.4.0 working tree with bounded path sniffing and direct voxel decoding. The
18,874,368-byte scene was 384 rows × 512 columns × 48 bands, unsigned 16-bit
little-endian BSQ with zero header offset. Each source plane stored
`(97 * band + (row * 512 + col) % 257) % 1024`. The batch comprised 64
copies of the 147,456-byte CubeScope sample and its header.

| CLI operation | Baseline wall time | Updated wall time | Baseline peak RSS | Updated peak RSS |
|---|---:|---:|---:|---:|
| `probe scene.img` | <0.01 s | <0.01 s | 25,476 KiB | 7,020 KiB |
| `read-json --single-record --rows 111:119 --cols 211:219 scene.img` | 0.06 s | 0.01 s | 136,436 KiB | 26,004 KiB |
| `read-json --single-record scene.img` | 0.76 s | 0.71 s | 253,588 KiB | 253,868 KiB |
| `probe` loop across 64 small files | 0.06 s | 0.05 s | 7,884 KiB | 7,748 KiB |

Values are medians from GNU `time -f '%e %M'`, with CLI output piped to
`sha256sum`. Probe outputs were byte-identical. Full and ROI records matched
after accounting for the package version and additive ENVI metadata, including
exact voxel values, axes and full-source provenance hashes.

The tested CLI path reads at most 8,192 primary bytes during probing and
reads and hashes the complete binary during decoding. The reusable range
API described above is a separate entry point with streaming admission and
exact window-sized I/O on each selection.
