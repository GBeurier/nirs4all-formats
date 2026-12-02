# Formats operations and contracts

## Commands

Always source the Rust env first: `. "$HOME/.cargo/env"`.

```bash
# Core Rust workspace
cargo test --workspace                                    # all Rust tests
cargo test -p nirs4all-formats --test goldens                  # one integration test binary
cargo test -p nirs4all-formats <substring>                     # filter by test name
cargo fmt --all --check                                   # format gate
cargo clippy --workspace --all-targets -- -D warnings     # lint gate (warnings are errors)

# Feature-flag builds (readers gate on these)
cargo build -p nirs4all-formats --no-default-features                                   # core readers only
cargo build -p nirs4all-formats --no-default-features --target wasm32-unknown-unknown   # no-fs target

# CLI (binary name: nirs4all-formats)
cargo run -p nirs4all-formats-cli -- probe samples/jcamp_dx/TESTSPEC.DX
cargo run -p nirs4all-formats-cli -- read-json PATH [--rows 10:20 --cols 30:40 | --pixel R,C | --pixels-file f]
cargo run -p nirs4all-formats-cli -- read-json PATH --sidecar cube.hdr=PATH/cube.hdr   # sidecar formats
cargo run -p nirs4all-formats-cli -- scan DIR [--max-depth N --include-unsupported --json]

# Conformance vs external reference readers (pytest marker; weekly CI job)
pytest -m conformance tests/conformance/
NIRS4ALL_FORMATS_ACCEPT_GOLDENS=1 cargo test -p nirs4all-formats --test goldens   # re-bless goldens after a reviewed change
```

### Bindings

```bash
# Python (PyO3 + maturin; mixed python/ + src/ layout)
(cd bindings/python && maturin develop --release) && python -m pytest bindings/python/tests/
ruff check bindings/python && ruff format --check bindings/python
uv run --no-project --python 3.10 --with mypy --with 'numpy>=1.24,<2.5' \
  --with pandas-stubs --with polars --with pytest \
  mypy --config-file bindings/python/pyproject.toml bindings/python/python bindings/python/tests
# or for the pure-Python compat helpers + reverse-lab:
pip install -e tools/reverse-lab -e "bindings/python[numpy,pandas]" && pytest tools/reverse-lab/tests bindings/python/tests

# R (extendr; native lib built at install time when Cargo is present, else CLI fallback)
R CMD INSTALL bindings/r/nirs4allformats

# WASM (wasm-pack; default fmt-hdf5, fmt-matlab and fmt-parquet)
(cd bindings/wasm && wasm-pack build --target nodejs --release --out-dir pkg-node) && node bindings/wasm/tests/smoke.js

# Browser demo (rebuilds bindings/wasm for the web + no-modules targets, regenerates formats.json)
./demo/build.sh            # → demo/pkg/ (Pages bundle) + demo/nirs4all-formats-demo.html (single-file, file://)

# Docs (Sphinx; -W treats warnings as errors)
sphinx-build -W -b html docs docs/_build/html
```

### Verification

Run the focused checks described in [CONTRIBUTING.md](CONTRIBUTING.md).
Use the [release checks](docs/maintenance/quality_gates.md) for a frozen release
candidate and retain executed evidence with its release record.

## Architecture

Cargo workspace (`Cargo.toml`). The `bindings/*` crates are **excluded** from the workspace and
built independently.

| Crate | Role |
|---|---|
| `crates/nirs4all-formats-core` | Canonical data model, errors, signal types, `FormatProbe`/`Confidence` sniff contract, `SidecarResolver` trait. No vendor/binding deps. |
| `crates/nirs4all-formats` | Reader registry + 40+ native readers + directory walker. The public facade. |
| `crates/nirs4all-formats-capi` | Additive C ABI; `build.rs` regenerates `include/nirs4all_formats.h` via cbindgen (`cbindgen.toml`). |
| `crates/nirs4all-formats-cli` | `probe` / `read-json` / `scan` (also the current transport for bindings before native paths fill in). |

### Data model (`nirs4all-formats-core/src/model.rs`)

Every reader emits `Vec<SpectralRecord>`. Canonical shape — bindings mirror it, never replace it:

- `SpectralRecord { signals: BTreeMap<String, SpectralArray>, signal_type, targets, metadata, provenance, quality_flags }`
- `SpectralArray { axis, values, shape, dims, coords, signal_type, unit, role, source }` — **each signal owns its
  own `SpectralAxis`**; never assume channels share an x-axis. `dims` must contain exactly one `"x"`.
- `SpectralAxis { values, unit, kind (Wavelength/Wavenumber/Frequency/Energy/Time/Index), order }`;
  order is auto-detected (ascending/descending/non-monotonic).
- `SignalType` (`signal.rs`): Absorbance, Reflectance, Transmittance, Radiance, Irradiance, RawCounts,
  SingleBeam, Interferogram, KubelkaMunk, Derivative, Preprocessed, AerosolOpticalThickness, Uncertainty, Unknown.
- `Provenance` carries reader name/version, per-source SHA-256 (`SourceFile`), and `warnings`.
  Preserving provenance through to `nirs4all` is a project goal — see `docs/INTEGRATION_NIRS4ALL.md`.

### Reader registry & dispatch (`nirs4all-formats/src/registry.rs`)

Every reader implements the `Reader` trait: `name()`, `sniff(head, path) -> Option<FormatProbe>`,
`read_path()`. Optional overrides:
- `read_bytes()` — filesystem-free decode; **override it whenever the decoder can be**, both for
  perf and to work on `wasm32-unknown-unknown`. Default returns "does not support in-memory reads".
- `sniff_with_sidecars()` / `read_bytes_with_sidecars()` — for formats needing companion files.

Dispatch: `open_path` reads up to the first 8,192 bytes from disk and calls `sniff` on every registered
reader. The memory routes sniff the same prefix through `sniff_with_sidecars`. Confidence sorts in
descending order, then format name in ascending order, with registration order breaking an exact
tie. The winning reader's result is returned directly, including any decode error. `probe_path`
returns all positive candidates, including a known-extension hint if no reader matched.
`walk_path`/`scan` recurse a directory and mark each file parsed/error/unsupported.

Facade entry points (re-exported from `lib.rs`): `open_path`, `open_path_with_options`, `open_bytes`,
`open_with_sidecars[_and_options]`, `probe_path`, `walk_path`.

### Feature flags (`nirs4all-formats/Cargo.toml`)

- `default = formats-all = fmt-hdf5 + fmt-matlab + fmt-parquet + fmt-openspecy`.
- `fmt-hdf5` — pure-Rust `hdf5-reader`/`netcdf-reader` (HDF5, NetCDF, Allotrope ADF, FGI XML+HDF5).
- `fmt-matlab` — **requires `fmt-hdf5`** (MATLAB v7.3 is an HDF5 container); also MAT v5 + prospectr RData.
- `fmt-parquet` — Arrow/Parquet tables.
- In `readers/mod.rs`, the same `#[cfg(feature = "...")]` on a `register_readers!` entry controls its
  module declaration and registry entry. The compiled registry also supplies the reader catalogue.
  Reduced-feature builds retain actionable diagnostic readers for certain excluded formats.

### Sidecar formats

Memory callers supply required companions through `open_with_sidecars` and a `SidecarResolver`.
`open_bytes` supplies `NoSidecars`. A detected reader that must resolve a required companion then
returns `Error::UnsupportedSidecar`. Optional companions enrich the result when present. See
`docs/dev/SIDECAR_RESOLVER.md`.

### Image cubes

`ReadOptions` selects pixels for cube readers (ENVI Standard, AVIRIS/ERDAS LAN): `CubeWindow`
(half-open rectangular ROI) or `CubeMask` (ordered sparse `(row, col)` list). CLI exposes these as
`--rows/--cols` vs `--pixel/--pixels-file` (mutually exclusive).

## Adding or Validating a Format

A reader is **not** accepted because it parses one file. Acceptance requires the sniffer, normalized
output, metadata, provenance, warnings, adversarial behavior (truncation/corruption) **and** a
reference-loader comparison where available. See [Conformance](docs/CONFORMANCE.md).

To add a reader, create `crates/nirs4all-formats/src/readers/<fmt>.rs` and add a
`fmt => FormatReader,` entry to `register_readers!` in `readers/mod.rs`, with a feature attribute on
the entry when needed. Place the sample, document its source/license, add a `docs/formats/<fmt>.md`
page, update the [supported-format catalogue](docs/SUPPORTED_FORMATS.md),
regenerate `demo/formats.json` with `python demo/gen_formats.py` and run the affected tests.

### Two-tier conformance

1. **Golden summaries** — `crates/nirs4all-formats/tests/goldens/*.summary.json`, checked by
   `cargo test --workspace`. Strict-compare format/reader, axis unit+kind+order, signal
   names/roles/units/types, dims, typed metadata subset, provenance hashes, warnings, quality flags.
   Arrays are *summarized* (length/first/last + 6-decimal rounded sum), not stored whole. Re-bless a
   reviewed change with `NIRS4ALL_FORMATS_ACCEPT_GOLDENS=1`.
2. **Reference readers** — `tests/conformance/` (`pytest -m conformance`, weekly +
   `workflow_dispatch` via `.github/workflows/conformance.yml`). Compares full arrays against
   `brukeropus` (OPUS), `spc-spectra` (SPC), `jcamp` (JCAMP), `spectrolab` (SED/SIG, R subprocess —
   GPL, isolated), canonical ASM JSON, `h5py` (HDF5). Per-format tolerances in `tolerances.toml`;
   structural reference-reader limits documented in `known_skips.toml`.

## Samples & Docs Map

- `samples/` — redistributable fixtures by format family (each with provenance/license notes);
  `samples_local/` — private/local-only fixtures (a local-only sweep runs outside CI).
- `demo/` — static in-browser demo: drop a file, the WASM-compiled registry sniffs/decodes/renders it
  client-side (no backend). `build.sh` rebuilds it; deployed to GitHub Pages via
  `.github/workflows/demo-pages.yml` (live at formats.nirs4all.org). Samples shipped
  here must be GPL-free since they go to a public site.
- `tools/reverse-lab/` — Python clean-room reverse-engineering helpers (bitdiff CLI, etc.).
- Key references are the [format catalogue](docs/SUPPORTED_FORMATS.md),
  [record model](docs/DATA_MODEL.md), [API matrix](docs/API_MATRIX.md),
  [sidecar resolver](docs/dev/SIDECAR_RESOLVER.md) and the format-specific
  documentation under `docs/formats/`.

## Release

Follow `docs/RELEASE.md` and the current release workflows/manifests for wheel/SDist/platform support rather than copying historical cohort/version claims. The tag-triggered release workflow has a workflow_dispatch dry-run; it builds Python wheels/SDist and per-OS C ABI archives with the generated header. Tagged PyPI publication uses OIDC trusted publishing. R source archives use the separate release-r workflow. Listing these workflows grants no release/deployment authority.
