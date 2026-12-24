<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/brand/horizontal-dark.svg">
    <img alt="nirs4all-formats" src="assets/brand/horizontal.svg" width="440">
  </picture>
</p>

# nirs4all-formats

Read spectroscopy files through one Rust registry. Each record preserves its
per-signal axes, acquisition metadata, source hashes and quality flags. Use the
records from Rust, Python, R, the command line, C or the browser.

**[Request a format for reverse engineering](https://github.com/GBeurier/nirs4all-formats/issues/new?template=01-request-format.yml)** on GitHub. Attach a shareable vendor file, its companion files and, if available, an export of the same acquisition.

## Quick start

```bash
pip install nirs4all-formats
```

```python
import nirs4all_formats as formats

records = formats.open_recordset("spectrum.asd")
records.signal_names()  # the names differ by file, here ['reflectance']
X, wavelengths = records.to_numpy(signal="reflectance")
```

Or inspect a file with the CLI.

```bash
cargo install --locked nirs4all-formats-cli
nirs4all-formats probe samples/jcamp_dx/TESTSPEC.DX
nirs4all-formats read-json samples/jcamp_dx/TESTSPEC.DX
```

See [installation](docs/installation.md) for per-platform packages and feature
flags, and the [browser demo](https://formats.nirs4all.org/) for client-side
decoding.

## Documentation

- [Supported-format catalogue](docs/SUPPORTED_FORMATS.md) and per-format evidence
- [Record contract](docs/DATA_MODEL.md), [API and error matrix](docs/API_MATRIX.md) and [exports](docs/EXPORTS.md)
- [Python](docs/bindings/python.md), [R](docs/bindings/r.md), [WebAssembly](docs/bindings/wasm.md), [C](docs/bindings/capi.md), [Java](docs/bindings/java.md), [C#](docs/bindings/csharp.md), [Julia](docs/bindings/julia.md) and [Docker](docs/DOCKER.md)
- [Contributor guide](CONTRIBUTING.md), [Coding agent instructions](AGENT_OPERATIONS.md), [conformance](docs/CONFORMANCE.md) and [release procedure](docs/RELEASE.md)

## License

The runtime is dual-licensed under `CeCILL-2.1 OR AGPL-3.0-or-later`.
Fixture rights vary by format. GPL reference readers run in isolated
conformance subprocesses. See the [license terms](LICENSING.md),
[third-party notices](THIRD_PARTY_NOTICES.md) and [fixture provenance](samples/README.md).
