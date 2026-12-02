# Coding agent instructions for nirs4all-formats

Use this guide to take a contribution from a fresh clone to a pull request.

## Locate the change

1. Check the branch, remotes and worktree status. Preserve existing edits.
   Work on a focused topic branch based on the requested upstream branch.
   Use `main` when the request names no other base.
2. Read [CONTRIBUTING.md](CONTRIBUTING.md), then reproduce the reported
   behavior through the closest public operation. For a reader, start with
   `nirs4all-formats probe` and `nirs4all-formats read-json` against a small
   redistributable or synthetic fixture. The workspace CLI package is
   `nirs4all-formats-cli`.
3. Trace the behavior to its owner. Normalized records, axes and errors
   are in [formats-core](crates/nirs4all-formats-core/src/). Rust decoder
   dispatch is in [the registry](crates/nirs4all-formats/src/registry.rs)
   and the reader list is in [readers/mod.rs](crates/nirs4all-formats/src/readers/mod.rs).
   Use the [API matrix](docs/API_MATRIX.md) to trace a binding call to its
   Rust owner. Dataset binding, joins and manifests belong to IO. Generic
   representations and projections belong to DMD.

## Implement and verify

- Share the Rust decoder across applicable path, byte and sidecar entry
  points. Keep binding code focused on adapting the owner API. Base
  detection on file content and test ambiguous candidates. Keep optional
  readers behind their existing feature boundaries.
- Preserve the [record model](docs/DATA_MODEL.md), including per-signal
  coordinates, axis order, units, shape, masks, quality flags and provenance.
  For companion files, follow the [sidecar contract](docs/dev/SIDECAR_RESOLVER.md)
  and test both a valid binding and a missing required file. For a cube,
  verify a known pixel spectrum or window and the matching axes and mask.
- Register a new reader with `register_readers!`, add a licensed fixture
  and a reader test, and update the [format catalogue](docs/SUPPORTED_FORMATS.md)
  and the format page. Regenerate the browser catalogue with
  `python demo/gen_formats.py` when catalogue entries change.
- Assert known values and metadata plus a truncation, malformed-input or
  unsupported-variant result through the public entry point. Use an
  independent reference when available. Follow [Conformance](docs/CONFORMANCE.md)
  for tolerance, reference isolation and reviewed golden changes.

Start with the affected reader test, for example:

```sh
cargo test --locked -p nirs4all-formats --test envi_range
```

For Rust changes, run the workspace checks from the repository root:

```sh
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
```

For a feature-gated reader, also check the build with that feature disabled.
For binding or documentation changes, use the matching commands in
[the verification guide](docs/maintenance/quality_gates.md). Workspace tests
exclude several bindings. Report the exact features, commands, results and
skips. Follow [Versioning](docs/VERSIONING.md) when a signature, decoded
result, wire format or ABI would change.

## Prepare and open the PR

Review the complete diff and run `git diff --check`. Make a focused English
commit. Keep private notes, agent settings, credentials, restricted fixtures
and generated builds out of the commit. Record the checks you ran, their
results and any skipped checks.

Use the [PR template](.github/pull_request_template.md). Describe the format
variant, observed and expected behavior, affected entry points, the reference
comparison and any compatibility impact. Include the checks you ran and
identify untested variants. State the origin and redistribution terms of every contributed fixture.

When asked to open a PR, verify the authenticated account and writable remote.
Push the topic branch to the authorized remote or fork. Set the base branch,
head branch and completed template explicitly:

```sh
gh pr create --repo GBeurier/nirs4all-formats --base "$base" --head "$head" --body-file "$body_file"
```

For a fork, use `owner:branch` as the head. Return the PR URL and verification
results. Releases and deployments have their own authorization.
