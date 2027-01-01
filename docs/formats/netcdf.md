# Generic NetCDF NIRS Datasets

> **Status:** Supported (scoped) · **Vendor:** Vendor-neutral · **Extensions:** `.nc`, `.cdf` · **Feature flag:** `fmt-hdf5`

NetCDF is a self-describing scientific container (classic and HDF5-backed)
widely used for spectral and atmospheric datasets. This reader maps the common
NIRS `spectra + wavelengths` schema plus a few schema-specific
atmospheric / sun-photometer products, and recognises ANDI/MS chromatography
containers so it can refuse them with a useful pointer.

## Instruments & software

Vendor-neutral. The generic path targets NetCDF written by NIRS pipelines and
research datasets. Additional schema-specific paths cover Microtops MAN aerosol
series and (local-only) DOE ARM MFRSR and SURFSPECALB atmospheric products.
Non-NIRS NetCDF such as weather datasets and the PyrNet pyranometer fixture are
refused.

## File structure

Detected by the `.nc` / `.cdf` extension; the schema is validated on read. The
classic path decodes through the pure-Rust `netcdf-reader` crate, while
HDF5-backed NetCDF4 containers are decoded through `hdf5-reader` (both gated
behind `fmt-hdf5`). The reader also exposes the sidecar resolver
(`read_bytes_with_sidecars`): the only true companion file is an optional ARM
MFRSR `<stem>.yaml` QC sidecar, which is served by the resolver in the
in-memory path and read from disk by `open_path`; its absence is silent.

The generic NIRS schema uses a 2-D `spectra` variable with distinct sample and
band dimensions, in that order. The 1-D axis must use the band dimension. Its
name can be `wavelengths`, `wavelength`, `wavelength_nm`, `wavenumbers`,
`wavenumber` or `x`. Equal dimension lengths alone do not establish alignment.
Plain HDF5 files without dimension scales cannot establish these NetCDF
dimensions. Use their HDF5 reader with the original `.h5` or `.hdf5` filename.

## Packed numbers and missing measurements

The generic reader masks declared `_FillValue`, `missing_value` (including
multiple codes) and values outside `valid_range` or `valid_min`/`valid_max`
before applying `stored * scale_factor + add_offset`. This applies to spectra,
coordinates, targets and numeric sample metadata. A missing band retains its
position as NaN (JSON `null`). A missing target retains its name with a null
value. Either case adds the record quality flag `missing_values`. Missing
spectral coordinates are refused. The reader also refuses stored 64-bit
measurements and targets that cannot be represented exactly as `f64`.
A declared integer missing code is matched before that conversion. A missing
code stored as a double also matches its rounded value in a float variable.

For signed 8-, 16- and 32-bit integers, `_Unsigned="true"` reinterprets the
stored bits as unsigned before masking and scaling. For example, a stored
short of `-25536` represents `40000` and becomes `4.0` with
`scale_factor=0.0001`. Fill codes, missing codes and validity bounds accept
either signed bit patterns or their unsigned integer values. The reader
refuses fractional or out-of-width codes, reversed bounds, and a
`valid_range` combined with `valid_min` or `valid_max`. The flag must be
a single `true` or `false` string, ignoring case. A false flag leaves the
storage type unchanged. True on other types, including 64-bit integers,
is unsupported. Native unsigned variables need no flag.

Microtops MAN `aot_*` measurements and their `*_std` uncertainty channels
use the same masking and scaling rules, including for double-precision
HDF5 storage. Each channel uses its own attributes. A masked integer
metadata value such as a missing observation count becomes `null`.
The corresponding measurement remains available.

ARM MFRSR b1 filter measurements and their QC vectors must use the
dimension of the `time` variable. The reader rejects vectors on an
unrelated dimension even if their lengths match. A complete companion QC
matrix preserves measurements outside the declared validity range. The
reader retains per-filter QC bits and flags records with nonzero QC.
Explicit missing codes still become NaN.

## Sample variables

The generic profile uses numeric 1-D vectors on the sample dimension.
A variable with `role="target"` or `role="response"` is a declared target.
Other explicit roles, including `role="metadata"`, go to
`metadata.sample_variables`. Without a role, the reader keeps dimension
coordinates, CF coordinates, ancillary variables, bounds and flag variables
in that metadata map. Other sample vectors retain the profile's inferred
target mapping. The warning `netcdf_inferred_sample_targets` lists those
names. Use explicit roles to distinguish an unlabelled auxiliary series
from a response. Variables on other dimensions are excluded.

For example, given `spectra(sample, band)`, `moisture(sample)` and
`gain(calibration)`, only `moisture` becomes an inferred target, even when
`sample` and `calibration` have equal lengths. A `gain(sample)` variable
listed in the `ancillary_variables` attribute is sample metadata.

## What nirs4all-formats extracts

- **Signals** — the `spectra` variable for the generic schema; for the
  atmospheric paths, discovered channel sets (e.g. Microtops `aot_<wavelength>`
  series, ARM MFRSR hemispheric/diffuse/direct irradiance plus voltage and
  ratio channels, ARM SURFSPECALB `surface_albedo`).
- **Signal type** — the first recognised generic `spectra` attribute among
  `signal_type`, `standard_name`, `long_name` and `units`. Mentions of samples
  or a Fourier transform do not identify a quantity. An unrecognised
  spectrum keeps the name `spectra` and type `Unknown`.
- **Axis** — the generic axis name and units identify wavelength, wavenumber
  (for example `cm-1`) or index. Microtops uses a wavelength axis assembled
  by sorting the `aot_<wavelength>` variable names.
- **Targets** — declared or inferred responses as described above.
- **Metadata** — global attributes under `metadata.global_attributes` when the
  pure-Rust stack can decode them; per-signal QC arrays for the ARM paths.
- **Provenance & warnings** — source file + SHA-256; the ARM QC YAML is added as
  a `qc_sidecar` source, mapping suspect/incorrect time ranges to per-record
  `arm_mfrsr_sidecar_*` quality flags. MFRSR compares absolute UTC times
  including midnight crossings. Date-only epochs and offsets such as
  `seconds since 2021-03-29 00:00:00 0:00` are supported. Invalid time units
  disable dated rules with `arm_mfrsr_qc_skipped_invalid_time_units`.
  If units are absent, the reader assumes seconds since midnight and warns
  that only times of day can be compared.

The reader emits one `SpectralRecord` per sample row, or per non-missing time
row for the derived time-series products.

## Variants & support status

| Variant | Status | Notes |
|---|---|---|
| Generic `spectra` + `wavelengths` schema | Supported | One record per sample row. |
| Microtops MAN AOT NetCDF4/HDF5 series | Supported (scoped) | `aot` typed as aerosol optical thickness; `aot_std` as uncertainty. |
| ARM MFRSR b1 7-channel time series | Experimental (local-only) | Irradiance/voltage/ratio channels + optional QC YAML sidecar. |
| ARM SURFSPECALB 6-filter surface albedo | Experimental (local-only) | Reflectance-like `surface_albedo`; all-missing rows dropped, partial gaps retained as NaN with a quality flag. |
| ANDI/MS chromatography NetCDF | Detected / refused | Recognised by ANDI variable markers; refused as non-NIRS. |
| Real generic NIRS NetCDF schemas | Planned | Broader real-world schemas and QC handling still wanted. |

## Limitations & known gaps

- Both strict NetCDF and HDF5 fallback paths check ANDI/MS variable markers
  and refuse recognised chromatography files with a pointer to `pyteomics`,
  PyMassSpec or `pyOpenMS`.
- For some NetCDF4 layouts, `hdf5-reader` 0.5 mis-decodes the shared attribute
  heap; the reader then falls back to a generic contiguous-layout decoder keyed
  on standard HDF5 metadata (scanning fractal-heap hard-link records, resolving
  each candidate dataset's contiguous layout, dataspace and datatype), emitting
  `microtops_man_netcdf_contiguous_layout_fallback`. That path recovers only
  fixed-length ASCII string attributes; variable-length and numeric scalar
  attributes are skipped, signalled by `microtops_man_netcdf_global_attributes_byte_scan`.
- The ARM MFRSR and SURFSPECALB paths are validated locally only (ARM Data Use
  Policy); a redistributable MFR-7/MFRSR `.OUT` dump and broader ARM mapping are
  still wanted.
- Generic NIRS NetCDF support needs real-world schemas with QC and multi-signal
  groups to harden it.

## Reference readers

`netcdf-reader`, `xarray`, the netCDF library and the ARM `act` toolkit read the
same files; ANDI/MS belongs to `pyteomics` / `pyOpenMS`. nirs4all-formats adds the
NIRS schema validation, signal typing and provenance.

## Samples & validation

Fixtures: `samples/netcdf/synthetic_nirs.nc` (50 records, `nm` axis,
`absorbance`/`protein`) and `samples/microtops/microtops_arc_msm114_2.nc`
(PANGAEA MSM114/2, CC-BY-4.0; 5 AOT channels + `*_std`), both golden-backed; the
PyrNet fixture (`samples/netcdf/pyrnet_to_l1a_output.nc`) is a locked non-NIRS
refusal. Local-only fixtures under `samples_local/` cover the ARM MFRSR b1 file
(4,320 observations x 7 filters, with QC YAML sidecar) and the ARM SURFSPECALB
product (986 useful rows x 6 filters); ARM AOSMET remains a refusal. Probe
reports `netcdf-container` at `Confidence::Likely`, or `andi-ms-netcdf` at
`Confidence::Definite` for refused chromatography containers.
