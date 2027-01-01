# Installation

nirs4all-formats is one Rust core with thin bindings. Pick the surface you need —
they all decode through the same readers.

See the [release procedure](RELEASE.md) for wheel availability and
distribution channels, and [versioning](VERSIONING.md) for compatibility.

## Python

Requires Python 3.10+.

```bash
pip install nirs4all-formats
```

The wheel matrix includes Linux x86_64, Windows AMD64 and macOS arm64.
Platforms without a wheel build the source distribution and need Rust plus
the documented native prerequisites.
NumPy is a base dependency because the public lossless record model uses NumPy
arrays. Other optional projections pull their own dependencies via extras:

```bash
pip install "nirs4all-formats[pandas,sklearn,torch]"
```

`to_polars()` needs `polars`, `to_xarray()` needs `xarray`, and
`to_spectrodataset()` needs `nirs4all`; install those alongside as needed.

**From source** (for the latest `main` or local development):

```bash
pip install maturin
cd bindings/python && maturin develop --release
```

## Rust

Add the facade crate to your project.

```bash
cargo add nirs4all-formats
```

Default features bundle HDF5, MATLAB, Parquet, OpenSpecy and raster support.
Build a leaner core by turning them off:

```bash
cargo build -p nirs4all-formats --no-default-features                       # core readers only
cargo build -p nirs4all-formats --no-default-features \
  --features fmt-hdf5                                                   # add one back
```

| Feature | Default | Adds |
|---|---|---|
| `fmt-hdf5` | on | HDF5, NetCDF, Allotrope ADF, FGI XML+HDF5 (pure-Rust HDF5 stack) |
| `mat-arrays` | on | `read_arrays` on MATLAB files, without records of spectra (part of `fmt-matlab`) |
| `fmt-matlab` | on | MATLAB v5 / v7.3 and prospectr RData (**requires `fmt-hdf5`**) |
| `fmt-parquet` | on | Arrow / Parquet tables |
| `fmt-openspecy` | on | OpenSpecy RDS spectroscopy objects |
| `fmt-raster` | on | Explicit grayscale raster and Cubert TIFF profiles |

## Command-line tool

The CLI binary is `nirs4all-formats`:

```bash
cargo install --path crates/nirs4all-formats-cli
# or, without installing:
cargo run -p nirs4all-formats-cli -- probe path/to/file
```

See the [usage guide](usage.md) and [CLI contract](CLI.md) for commands.

## R

The complete package is `nirs4allformats`. The
`nirs4allformats.lite` package omits Parquet and raster support. See the [R binding guide](bindings/r.md)
for binary installation, native builds and the CLI transport.

```bash
R CMD INSTALL bindings/r/nirs4allformats
```

If you use the CLI fallback, point `NIRS4ALL_FORMATS_CLI` at a prebuilt binary, or
run from a source checkout where `cargo run -p nirs4all-formats-cli` is available.

## WebAssembly / JavaScript

Built with `wasm-pack`. The WASM build compiles `fmt-hdf5`, `fmt-matlab` and
`fmt-parquet` **on** — the core uses a pure-Rust HDF5 stack and
browser-compatible compression. Browser availability depends on the
compiled profile and whether the reader supports memory input. Check
`features()` and `readerCatalog()` at runtime.

```bash
# Browser (ES modules)
wasm-pack build bindings/wasm --target web --release
# Node.js / Bun
wasm-pack build bindings/wasm --target nodejs --release --out-dir pkg-node
```

This produces the local JS glue, `.wasm` binary and TypeScript typings under
`bindings/wasm/pkg*`. Tagged releases publish that surface as
`@nirs4all/formats-wasm`.

## C ABI

A small, additive C ABI for embedding or building further bindings:

```bash
cargo build -p nirs4all-formats-capi --release
```

`build.rs` regenerates `crates/nirs4all-formats-capi/include/nirs4all_formats.h` via
cbindgen. Tagged releases also ship per-OS archives bundling the static/shared
library, the header and the license. See the [C ABI page](bindings/capi.md).

## Java, C# and Julia

These bindings load the C ABI library. Build it, point
`NIRS4ALL_FORMATS_LIBRARY` at it and follow the binding page:
[Java](bindings/java.md) (Maven, JNA), [C#](bindings/csharp.md) (.NET 8) and
[Julia](bindings/julia.md). Published packages bundle the library.

## Docker

```bash
docker build -f docker/Dockerfile -t nirs4all-formats .
```

See [Docker](DOCKER.md) for usage and the published image.
