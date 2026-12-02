# Verification before release

Use the focused checks in the [contributor guide](https://github.com/GBeurier/nirs4all-formats/blob/main/CONTRIBUTING.md)
during development. Run the broader checks below on the frozen release candidate
and record the commit, feature profile, executed checks and skips in the release
evidence. The [release procedure](../RELEASE.md) describes artifact inspection and
publication.

## Rust and record contracts

```bash
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
cargo build --locked -p nirs4all-formats --no-default-features
cargo build --locked -p nirs4all-formats --no-default-features --target wasm32-unknown-unknown
scripts/bump_version.sh --check
git diff --check
```

Check affected reader goldens and reference tolerances. Use the
[conformance procedure](../CONFORMANCE.md) for external reference readers,
which can require extra dependencies or a local fixture corpus. Keep skips
and deliberate refusals visible. Review fixture provenance and archive
exclusions before building release artifacts.

## Distributions and documentation

- Rebuild the Python binding in the project virtual environment with
  `maturin develop --release --locked` under `bindings/python/`.
  Run `python -m pytest bindings/python/tests tools/reverse-lab/tests tests/release`
  from the repository root.
- Build and test both standalone R distributions. Follow the
  [R binding guide](../bindings/r.md) and the R package jobs in the release
  workflow for vendoring and target details.
- Build the default browser and Node.js WASM distributions as described in the
  [WASM guide](../bindings/wasm.md). Run Node smoke, sidecar and fixture-matrix
  tests under `bindings/wasm/tests/`. Build and smoke the served and standalone
  demo with the tools under `demo/`.
- Compile the C smoke against the generated header and run Java, C# and Julia
  binding tests against the same candidate C ABI library on supported targets.
- Install `docs/requirements.txt` in the documentation environment and run:

  ```bash
  python demo/gen_formats.py --check
  sphinx-build -E -W -b html docs docs/_build/html
  ```

## CI triggers

| Workflow | Trigger | Evidence |
|---|---|---|
| `ci.yml` | Pull requests, pushes to `main` or `rc/**`, manual | Rust, Python, both R profiles, C, Java, C#, Julia, Docker and docs. |
| `conformance.yml` | Weekly and manual | Independent reference-reader comparisons. |
| `demo-pages.yml` | Relevant pushes to `main` and manual | WASM-powered Pages build with served and standalone assets. |
| `version-guard.yml`, `version-sync.yml` | Branch and pull request events | Tag consistency and cross-manifest versions. |
| Release workflows | Version tag or workflow-specific manual dispatch | Artifact builds and channel-specific checks and publishing. |

The workflow definitions are the source for platform matrices, feature
profiles and individual publishing conditions.
[Workflow definitions](https://github.com/GBeurier/nirs4all-formats/tree/main/.github/workflows)
