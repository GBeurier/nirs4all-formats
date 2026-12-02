# Contributing to nirs4all-formats

For an agent-assisted contribution, ask the agent to read the [coding agent instructions](AGENT_OPERATIONS.md).

## Submit a format for reverse engineering

**[Open the format request and attach files on GitHub](https://github.com/GBeurier/nirs4all-formats/issues/new?template=01-request-format.yml).** We use the request to identify the format and develop its reader locally. You can submit a request without writing code.

Attach a shareable original file with any companions, preferably as one ZIP that preserves names and directories. A vendor export of the same acquisition, the instrument and software version, units and a few known values help us verify the result. For hyperspectral images, include the header and, if available, the dimensions, a known pixel spectrum and any spatial reference or labels. GitHub issues are public. Describe confidential files without posting them. State the source and redistribution terms of public samples.

Use the [other issue forms](https://github.com/GBeurier/nirs4all-formats/issues/new/choose) for an existing reader defect, extra reference samples or a binding request.

## Add a reader in a local checkout

1. Reproduce the input with the CLI from the repository root. Start with a working example, then substitute your file.

   ```bash
   cargo run -p nirs4all-formats-cli -- probe samples/jcamp_dx/TESTSPEC.DX
   cargo run -p nirs4all-formats-cli -- read-json samples/jcamp_dx/TESTSPEC.DX
   ```

2. Choose a small fixture and a reference. Store a redistributable original or synthetic example in `samples/<format>/` with its source and license. Use `samples_local/` for restricted originals. Capture expected arrays, axes, units, metadata and source identities from the same acquisition.
3. Implement `Reader` under `crates/nirs4all-formats/src/readers/`. Inspect `svc_sig.rs` for a single-file text reader or `foss_nsas_da.rs` for a reader with an optional companion. Use content evidence for sniffing. Share the decoder between path and memory, declare companions in the owner, and preserve each signal's native axis, quality and provenance. Return an explicit error for unsupported inputs and options.
4. Add `module_name => ReaderType,` to `register_readers!` in `readers/mod.rs` with the same feature gate as its dependencies. The CLI and bindings use the compiled registry. A heavy optional reader must also build cleanly when its feature is disabled.
5. Add a focused integration test under `crates/nirs4all-formats/tests/`. Exercise discovery, path/bytes/companion behavior, a malformed or truncated input, and the expected decoded values. Use an independent reference when available. Describe unverified variants in the format page. See [Conformance](docs/CONFORMANCE.md) for tolerances, subprocess references and golden review.
6. Write the format page under `docs/formats/`, link it in `docs/index.md`, and update the [format catalogue](docs/SUPPORTED_FORMATS.md). Record the validated variant, required companions and known refusals. Regenerate the browser catalogue with `python demo/gen_formats.py`.

For example, the NSAS reader's focused test and the reduced-feature build run with:

```bash
cargo test -p nirs4all-formats --test foss_nsas_da
cargo build -p nirs4all-formats --no-default-features
cargo fmt --all --check
```

Substitute your test target in the first command. Before submitting, run the affected tests with their actual features. A reader PR describes the instrument/variant, reference comparison, fixture rights, and any change to existing records or API. The maintainer runs the wider [release checks](docs/maintenance/quality_gates.md) for the frozen batch.

## License

Contributions use the project license, `CECILL-2.1 OR AGPL-3.0-or-later`. Document third-party fixture licenses separately. External reference readers with incompatible licenses run in isolated conformance processes.
