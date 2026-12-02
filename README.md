<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/brand/horizontal-dark.svg">
    <img alt="nirs4all-formats" src="assets/brand/horizontal.svg" width="440">
  </picture>
</p>

# nirs4all-formats

Rust-first, low-level readers for **NIRS and spectroscopy file formats**, with
stable Python / R / WebAssembly / C bindings and conformance checks against
reference loaders.

**[Request a format for reverse engineering](https://github.com/GBeurier/nirs4all-formats/issues/new?template=01-request-format.yml)** on GitHub. Attach a shareable vendor file, its companion files and, if available, an export of the same acquisition.

> **Status:** V1 RC security candidate (`0.2.9`). Over 40 native readers across ~58
> format families are implemented and tested on a committed fixture corpus;
> APIs are stable in shape but may still change before 1.0.

`nirs4all-formats` turns the messy zoo of vendor spectroscopy files into one clean,
provenance-tracked data model. It does **no** chemometrics or modelling — it
produces the records that a modelling library such as
[`nirs4all`](https://github.com/GBeurier/nirs4all) consumes.

Part of the [open-source NIRS tools](https://nirs4all.org/open-source-nirs-tools.html)
ecosystem: file readers, datasets, methods, browser modelling, reproducible pipelines,
papers, benchmarks, and release dashboards for near-infrared spectroscopy.

## Why

- **One API, any format.** `open_path` / `open_bytes` sniff each file by content
  (magic bytes, container schema, text shape) and route it to the right reader —
  you never pick one by hand.
- **Lossless, canonical records.** Every reader emits `SpectralRecord`s with
  per-signal axes, metadata, provenance (source SHA-256, reader version) and
  explicit quality flags. Nothing is resampled or silently merged.
- **The Rust core is the single source of truth.** Bindings decode through the
  same registry and only convert the result, so a file reads identically from
  Rust, Python, R, the CLI or the browser.

## Quick start

```bash
# Command line (binary: nirs4all-formats)
nirs4all-formats probe     samples/jcamp_dx/TESTSPEC.DX   # which reader, and why?
nirs4all-formats read-json samples/jcamp_dx/TESTSPEC.DX   # decode to JSON records
nirs4all-formats scan      samples/ --json                # walk a directory
nirs4all-formats convert   samples/jcamp_dx/TESTSPEC.DX --to galactic-spc
```

```python
import nirs4all_formats as nio

records = nio.open_recordset("spectrum.sed")     # lossless object model
X, axis = records.to_numpy(signal="reflectance") # modelling-ready matrix
```

See [Getting started](docs/getting_started.md), the
[usage guide](docs/usage.md) and [exports to other software](docs/EXPORTS.md) for more.

## Supported formats

Over 40 readers cover delimited/Excel tables, Bruker OPUS, Thermo SPC & Nicolet
OMNIC, JCAMP-DX, ASD FieldSpec, Spectral Evolution, SVC/GER, Avantes, Ocean
Optics, FOSS NIRSystems / WinISI & DS-series (DS2500, DS3 F), VIAVI MicroNIR,
PerkinElmer Spectrum, ENVI/AVIRIS hyperspectral cubes, HDF5/NetCDF/MATLAB,
Allotrope, AnIML, Raman formats (Renishaw, Horiba, WiTec, TriVista) and more.

Legacy [Rapitec / FOSS NSAS `.DA`](docs/formats/foss-nsas-da.md) support now
recovers four observed spectral geometries, optional CN reference targets and
acquisition metadata. Full-array references validate the Beer Analyzer spectra;
additional vendor examples qualify the new structural layouts.

- **[Supported-format catalogue](docs/SUPPORTED_FORMATS.md)** — the public list
  with per-format pages, vendors, extensions and support status.
- [`docs/FORMAT_MATRIX.md`](docs/FORMAT_MATRIX.md) /
  [`docs/IMPLEMENTATION_DASHBOARD.md`](docs/IMPLEMENTATION_DASHBOARD.md) — the
  internal, variant-by-variant tracking.

## Bindings

| Binding | Package | Notes |
|---|---|---|
| Python | `nirs4all-formats` (import `nirs4all_formats`) | numpy / pandas / polars / sklearn / torch / xarray / `SpectroDataset` projections. [Docs](docs/bindings/python.md) |
| R | `nirs4allformats` | matrix, `data.frame`, tibble; native extendr or CLI fallback. [Docs](docs/bindings/r.md) |
| WebAssembly / JS | `@nirs4all/formats-wasm` | in-browser sniffing + decoding (`fmt-hdf5` on). [Docs](docs/bindings/wasm.md) |
| C ABI | `nirs4all-formats-capi` | JSON read / probe / export / convert entry points + generated header, the base of the bindings below. [Docs](docs/bindings/capi.md) |
| Java | `org.nirs4all:nirs4all-formats` | JNA over the C ABI; typed records, signal matrix, export and convert. [Docs](docs/bindings/java.md) |
| C# / .NET | `Nirs4all.Formats` | .NET 8 P/Invoke over the C ABI; same surface. [Docs](docs/bindings/csharp.md) |
| Julia | `NIRS4ALLFormats` | `ccall` over the C ABI; `read_records`, `signal_matrix`, `write_records`. [Docs](docs/bindings/julia.md) |
| Docker | `ghcr.io/gbeurier/nirs4all-formats` | the command-line tool, non-root, `linux/amd64` + `linux/arm64`. [Docs](docs/DOCKER.md) |

## Installation

```bash
pip install nirs4all-formats            # Python 3.10+; NumPy included (extras: pandas,sklearn,torch)
cargo add nirs4all-formats              # Rust
install.packages("nirs4allformats", repos = c("https://gbeurier.r-universe.dev", getOption("repos")))  # R
```

> **R users — install the prebuilt binary from R-universe.** This package is
> distributed via R-universe and GitHub Release assets rather than CRAN. The
> R-universe binary can lag the latest tag until its rebuild catches up, so use
> the GitHub Release source tarball when an exact RC version is required:
>
> ```r
> install.packages("nirs4allformats", repos = c("https://gbeurier.r-universe.dev", getOption("repos")))
> ```

Full per-language instructions, feature flags and build-from-source steps are in
[docs/installation.md](docs/installation.md).

## Repository layout

```text
crates/
  nirs4all-formats-core/   # data model, errors, sniffing contracts
  nirs4all-formats/        # reader registry + 40+ native readers + directory walker
  nirs4all-formats-capi/   # C ABI (JSON in/out, cbindgen-generated header)
  nirs4all-formats-cli/    # probe / read-json / scan
bindings/
  python/  r/  wasm/  java/  csharp/  julia/  # thin language bindings (no parser logic)
docker/               # command-line image
tools/reverse-lab/    # clean-room reverse-engineering helpers
samples/              # redistributable fixture corpus + per-format provenance
docs/                 # this documentation (Sphinx / MyST)
tests/                # cross-crate conformance & adversarial tests
```

## Contributing

The fastest way to help is to **request a format**, **send reference files**,
**report a misread file**, or **request a binding** through the
[issue templates](https://github.com/GBeurier/nirs4all-formats/issues/new/choose).
Real sample files are the single biggest unblocker. See
[CONTRIBUTING.md](CONTRIBUTING.md) for the full guide and the rule that shapes
everything: **parsers live only in the Rust core**.

## Non-goals

- no chemometrics or modelling algorithms here;
- no GUI;
- no parser logic inside language bindings;
- no GPL reference reader linked into the runtime core (GPL readers are used
  only for conformance, isolated behind subprocesses).

## License

`nirs4all-formats` is dual-licensed open-source — **`CeCILL-2.1 OR AGPL-3.0-or-later`** (your
choice). See [`LICENSING.md`](LICENSING.md), the full texts under [`LICENSES/`](LICENSES/), and
third-party attributions in [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md). Fixture licenses are
documented per format under `samples/`.

The 0.2.13 security candidate requires Rust 1.88 for its Arrow/Parquet and
patched ZSTD dependency graph. Bundled reader backports keep their independently
qualified Rust 1.85 floor and original MIT/Apache-2.0 source provenance.
