# Public operations

Package 0.8.x uses spectral record schema 0.2.0 and C ABI 0.3.0. Select a reader by probing the supplied content and logical name. Readers compiled into a build depend on its features. A read returns one or more records with native axes, units, quality and source identities. Persisting and materializing these records are separate operations.

| Host | Discovery and reading | Cubes | Exports and other operations |
| --- | --- | --- | --- |
| Rust | Compiled reader catalogue, probe, path, bytes, resolver, directory walk | ReadOptions selects pixels, rectangular windows or a dense record | Requirements, plans, in-memory writers, save; typed XLSX cells; explicitly declared PNG/VCF profiles |
| CLI | Probe, read-json from a path or named bytes with optional companions, scan | Window, ordered pixels or dense record | Targets, plan, convert to files |
| Python | Probe path, open records or object model, native bytes with optional companions, walk | Keyword arguments on the open functions, per-signal NumPy and xarray projections | Targets, plan, write, convert; tabular and ML projections |
| R full and lite | Probe path, open records from path/bytes/companions, walk | Raw open functions accept selection and layout options; dataset helper projects 1-D signals | Export targets and file conversion |
| JS/WASM | Compiled reader catalogue, byte probe, companion requirements, open named bytes with optional companion map | Optional options object on both open functions | Targets, plan, in-memory writer and explicitly declared PNG/VCF profiles |
| C | Catalogue, path/byte probes, path or named bytes; filesystem companions on path reads | JSON read options | Targets, plan, in-memory write and path conversion. Release owned JSON/error strings with n4fmt_string_free. |
| Java, C#, Julia | C-backed path and byte APIs with typed record/matrix helpers | C read options; use the raw record for an N-D signal | C-backed catalogue, planning, writing and conversion |

## Cube selection

The default is one record per selected pixel. ENVI Standard and the AVIRIS ERDAS profile also support one dense C-order record. Rectangular ranges are zero-based and half-open, and omitted ends extend to the scene edge. A sparse mask preserves order and duplicates and cannot form a dense cube. Selective reads retain the absolute spatial origin and the hashes of the source files. ENVI Standard encodes missing measurements as gaps in spectral values at the original positions. Source band-use flags and pixel selection remain independent. See the [data model](DATA_MODEL.md).

## Read and export failures

Native reads distinguish unsupported format, unsupported options, missing/unavailable companion, ambiguous format, invalid data and I/O. Python native read exceptions and JS read errors expose the Rust category through the exception's `code` attribute. The C and C-backed bindings expose numeric statuses or mapped enums. A plan may also successfully return questions or a scientific refusal for a specific conversion. Read these structured results before writing. The CLI reports a nonzero exit and a diagnostic on failure. R surfaces native or CLI diagnostics through its condition mechanism.

See the [C status table](bindings/capi.md), [export contracts](EXPORTS.md), [WASM options](bindings/wasm.md), [declared profiles](NON_SPECTRAL_PROFILES.md) and [versioning rules](VERSIONING.md).

## Rust operations for preparation recipes

The following operations accept explicitly selected data layouts. They are
separate from registry discovery and from the binding surface.

| Input | Rust entry point | Contract |
| --- | --- | --- |
| [MATLAB](formats/matlab.md) | `read_mat5_struct_fields`, `read_fertigation_dso` | Select named fields. Use `cell_at` and `number_at` for coordinate access. |
| Excel | `read_xls_sheets`, `decode_xlsx_cells`, `visit_xlsx_cells_with_fill` | XLS preserves worksheet coordinates. The XLSX visitor distinguishes explicit solid RGB, unresolved colours and absent or non-solid patterns. Conditional formatting is outside this profile. |
| HDF5 and Parquet | `open_hdf5_bytes`, `parquet_batches` | Use the exported `Hdf5File`, `ParquetBytes` and `ParquetRecordBatchReader` types with the corresponding feature enabled. |
| Raster | `read_cubert_tiff`, `read_gray8_raster` | Enable `fmt-raster` for these specific profiles. |
| R workspace | `read_ohpl_workspace` | Decode the OHPL block layout within the supplied limit. |
| SGSpecDB library | `read_sgspecdb` | Supply the paired SGDR and SGDD streams. The axis unit is not declared by the source. |
| TimeSeries `.ts` | `read_timeseries` | Read untimestamped, univariate, equal-length classification files. Values keep their decimal tokens. |
| [Unscrambler](formats/unscrambler.md) | `read_unsb_matrix` | Read the raw matrix without inferring a missing-value code. |
