# Developing nirs4all-formats with a coding agent

This guide is for contributors using a coding agent in a local checkout. Start
with [CONTRIBUTING.md](CONTRIBUTING.md) and give the agent one reader, binding or
documentation change at a time. Include the instrument or container variant,
a redistributable or synthetic input, a known output and any compatibility
requirements. Use fictional paths and small fixtures in prompts and logs.

## Give the agent the right context

- For decoding, point to the [format catalogue](docs/SUPPORTED_FORMATS.md),
  the [record model](docs/DATA_MODEL.md) and the existing registry in
  `crates/nirs4all-formats/src/readers/mod.rs`. Ask the agent to trace the
  path and memory entry points and use the same Rust decoder in both.
- For multi-file inputs, include the [sidecar contract](docs/dev/SIDECAR_RESOLVER.md)
  and all companion roles. Ask for explicit tests of a present and a missing
  companion. For images, include the expected geometry, spectral axis, mask
  and a known pixel spectrum or window.
- For a binding change, start from the [API matrix](docs/API_MATRIX.md). Have
  the agent trace the public binding into the owner reader and check each
  advertised operation with its actual build features.

A prompt for a reader contribution:

> Add a reader for the attached synthetic sample and document its variant.
> Start by tracing a comparable reader, the registry and its path and byte
> tests. Preserve the existing record contracts. Use the independent values
> I supplied to test dtype, axes, units, masks and provenance. Add a malformed
> input case. Report the exact commands run and any unsupported variants.

## Run and review the work

Start with the focused test under `crates/nirs4all-formats/tests/`. For a Rust
contribution, run the workspace checks from the repository root:

```sh
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
```

Use [Conformance](docs/CONFORMANCE.md) for reference comparisons, tolerances
and golden review. Use the binding's README for its test commands and the
[release checklist](docs/maintenance/quality_gates.md) for release candidates.
Ask the agent to show the expected values, describe any wire or feature
change and identify skipped checks. Review the diff, fixture licenses and
golden updates before opening the PR.

Keep personal agent instructions in ignored `AGENTS.md` or `CLAUDE.md`.
Keep restricted samples in the local `samples_local/` directory and share
only material you have permission to publish.
