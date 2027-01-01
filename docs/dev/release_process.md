---
orphan: true
---

# Development — Release Process

How each binding of `nirs4all-formats` is versioned, gated, and published. The
Python wheels + sdist, Rust crates, npm WASM package, R source tarballs, and
the source/provenance bundle publish from CI. R-universe registration and any
CRAN submission remain maintainer-managed registry steps and are documented
below.

The authoritative build workflow is [`.github/workflows/release.yml`](../../.github/workflows/release.yml);
per-surface publishers live in `release-crates.yml`, `release-npm.yml`,
`release-browser.yml`, `release-r.yml`, and `release-source.yml`.

## Single source of truth

The canonical version is the **`[workspace.package] version` in the root
`Cargo.toml`** (Cargo SemVer).
`scripts/bump_version.sh` propagates it to every binding manifest, translating
the spelling each ecosystem requires:

| Spelling | Example (`0.1.0-alpha.1`) | Manifests |
|---|---|---|
| Cargo SemVer (verbatim) | `0.1.0-alpha.1` | `bindings/python/Cargo.toml`, `bindings/wasm/Cargo.toml`, `bindings/r/nirs4allformats/src/rust/Cargo.toml`, `bindings/r/nirs4allformatslite/src/rust/Cargo.toml` |
| PEP 440 | `0.1.0a1` (`alpha.N→aN`, `beta.N→bN`, `rc.N→rcN`; plain `X.Y.Z`→itself) | `bindings/python/pyproject.toml`, `bindings/python/python/nirs4all_formats/_version.py` |
| R | `0.1.0.9000` (plain `X.Y.Z` for a final; `X.Y.Z.9000` "in development toward X.Y.Z" for ANY pre-release, since CRAN rejects SemVer pre-release suffixes) | `bindings/r/nirs4allformats/DESCRIPTION`, `bindings/r/nirs4allformatslite/DESCRIPTION` |

```bash
scripts/bump_version.sh --check          # exit 1 on any drift (CI gate)
scripts/bump_version.sh --bump X.Y.Z     # rewrite the SoT, then sync
scripts/bump_version.sh                   # sync every manifest to the SoT
```

The C ABI version (`N4FMT_ABI_VERSION` in
`crates/nirs4all-formats-capi/src/lib.rs`, runtime `n4fmt_abi_version()`)
bumps **independently** from the Rust semver — see
[`docs/VERSIONING.md`](../VERSIONING.md).

## Binding → registry → automation

| Binding | Package | Registry | Automation | Trigger |
|---------|---------|----------|------------|---------|
| Python | `nirs4all-formats` | PyPI | **Automated** — `release.yml` (`python-wheels` cibuildwheel matrix + `python-sdist` maturin) publishes via Trusted Publishing | push tag `v*` (non-pre-release) → PyPI |
| Rust crates | `nirs4all-formats-core`, `nirs4all-formats`, `nirs4all-formats-capi`, `nirs4all-formats-cli` | crates.io | **Automated** — `release-crates.yml` publishes leaf-first. | push tag `v*` (non-pre-release) + `CARGO_REGISTRY_TOKEN` |
| R | `nirs4allformats` / `nirs4allformats.lite` | R-universe / GitHub Release (CRAN deferred) | **Build CI-automated** — `release-r.yml` installs, smokes, builds and attaches source tarballs. R-universe builds from Git once registered; CRAN submission is a manual web form. | tag push attaches the tarballs |
| Java | `org.nirs4all:nirs4all-formats` | Maven Central | `release-bindings.yml` bundles the native library for five platforms and verifies, signs and publishes the JAR when Central credentials and signing keys are configured. | Matching release tag, or manual dispatch on that tag with `publish=true` |
| .NET | `Nirs4all.Formats` | NuGet.org | `release-bindings.yml` tests and packs the same five native libraries and publishes with trusted publishing or an API key. | Matching release tag, or manual dispatch on that tag with `publish=true` |
| JS / WASM | `@nirs4all/formats-wasm` | npm | **Automated** — `release-npm.yml` builds the nodejs package, smokes it and publishes with provenance. | push tag `v*` (non-pre-release) + `NPM_TOKEN` |
| Browser WASM | `nirs4all-formats-browser-web-*` + `nirs4all-formats-browser-web.provenance.json` | GitHub Release | **Automated** — `release-browser.yml` (pinned wasm-pack and Rust toolchain, source-path remapping, receipt of `scripts/stage_browser_release.py`, Node smoke, keyless provenance). A manual run on a tag gives the same files as a workflow artifact and writes no Release | push tag `v*` (non-pre-release) |
| Source + provenance | — | GitHub Release | **Automated** — `release-source.yml` (reproducible git-archive tar.gz + zip, CycloneDX SBOM, `SHA256SUMS`, keyless Sigstore provenance) | push tag `v*` (non-pre-release) |

## Exact release artifacts — what each binding ships, and where to upload it

Every artifact below is also attached to the **GitHub Release** for the tag, so
they are downloadable from one place.

Java and .NET packages are workflow artifacts in `release-bindings.yml` and
are published to their registries when configured. The native job links the
bundled liblzma statically, inspects shared dependencies on Linux and macOS,
and checks loading on both macOS architectures.

| Binding | Registry | Exact file(s) | Upload |
|---|---|---|---|
| Python `nirs4all-formats` | PyPI | `nirs4all_formats-<version>-*.whl` (cibuildwheel: Linux x86_64 manylinux2014, Windows AMD64 and macOS arm64, cp310–cp313) + `nirs4all_formats-<version>.tar.gz` (maturin sdist) | **Automated** — Trusted Publishing, *no manual upload* |
| Rust crates | crates.io | the four workspace crates (`nirs4all-formats-core` / `nirs4all-formats` / `nirs4all-formats-capi` / `nirs4all-formats-cli`) | **Automated** — `cargo publish`, leaf-first |

> **macOS wheels are arm64 only** (`macosx_11_0_arm64`, built on an Apple Silicon
> runner). They were first deferred because `liblzma-sys` (a transitive
> dependency of `rds2rust`) links a Homebrew `liblzma` whenever `pkg-config`
> finds one, and that dylib targets the runner's own macOS — so `delocate`
> rejects the wheel against the 11.0 deployment target. `LZMA_API_STATIC=1` in
> `[tool.cibuildwheel.macos]` compiles the bundled xz sources instead, which
> keeps the wheel free of external dylibs. macOS x86_64 installs build the
> sdist; the C-ABI macOS archives (`x86_64`/`aarch64-apple-darwin`) are
> published on the GitHub Release.
| R `nirs4allformats` / `nirs4allformats.lite` | R-universe / GitHub Release | **`nirs4allformats_<version>.tar.gz`** and **`nirs4allformats.lite_<version>.tar.gz`** | **Automated to the Release**; R-universe builds from Git once registered |
| JS / WASM `@nirs4all/formats-wasm` | npm | the staged `pkg-node/` package (via `npm publish`) | **Automated** — `release-npm.yml` (needs `NPM_TOKEN`) |
| Browser WASM | GitHub Release | the wasm-pack `web` target as `nirs4all-formats-browser-web-<file>` (`nirs4all_formats_wasm.js`, `.d.ts`, `_bg.wasm`, `_bg.wasm.d.ts`, `package.json`, `snippets/`; nested paths flattened with `__`) plus the `nirs4all.owner-browser-release.v1` receipt that nirs4all-web pins | **Automated** — `release-browser.yml` |
| Source + provenance | GitHub Release | `nirs4all-formats-<version>-src.tar.gz` · `…-src.zip` · `nirs4all-formats-<version>.cdx.json` (SBOM) · `SHA256SUMS` | **Automated** — `release-source.yml` |

Public source archives are built with `git archive`. `.gitattributes` excludes
the tracked legacy local/customer corpus blob, and
`scripts/check_release_archive.py` fails the workflow if an archive contains a
`samples_local` tree, encrypted payload, or key file, using case-insensitive
matching after normalizing POSIX and Windows path separators. This safeguard
also makes the SBOM scanner consume the audited extracted archive instead of
the checkout. It does not resolve the separate policy debt of the encrypted
blob remaining in Git history.

**For R/CRAN, upload the source `.tar.gz` only** — never a binary, the GitHub
repo zip, or the Python artifacts. The PyPI files publish from CI (no manual
upload); they are listed here only so the GitHub Release carries every artifact.

## Pre-release gates (release blockers)

Run these before tagging or publishing anything:

1. **Version sync** — `scripts/bump_version.sh --check`. The canonical version
   lives in the root `Cargo.toml` `[workspace.package] version`; the script
   syncs it into every binding manifest (the three Cargo manifests, the two
   PEP 440 Python files, and the R `DESCRIPTION`). **Bump with**
   `bump_version.sh --bump X.Y.Z[-pre]`. Enforced in CI by `version-sync.yml`.
2. **Green gate** — `cargo fmt --check`, `cargo clippy -D warnings`,
   `cargo test --workspace`, the conformance suite, and the Python/R/WASM
   binding smokes (see [release checks](../maintenance/quality_gates.md) and `CONTRIBUTING.md`).
3. **C ABI sanity** — the generated `crates/nirs4all-formats-capi/include/nirs4all_formats.h`
   matches the current surface; bump `N4FMT_ABI_VERSION` only on an ABI change
   and update `docs/VERSIONING.md`.

## Tag-to-release flow

1. `scripts/bump_version.sh --bump X.Y.Z` (rewrites the SoT + syncs every
   manifest), then run `scripts/bump_version.sh --check` to confirm.
2. Verify the [release checks](../maintenance/quality_gates.md) on the candidate commit.
3. Record executed checks, skips and inspected artifacts with the release evidence.
4. Commit, then tag: `git tag vX.Y.Z && git push --tags`.
5. CI builds wheels + sdist + C ABI archives + R tarball + source/SBOM bundle,
   then — **for a non-pre-release tag** — publishes to PyPI and cuts the GitHub
   Release.

**Pre-release tags** (anything containing `-`, e.g. `v0.1.0-alpha.1`) are
**excluded from publishing**: both the `publish-pypi` and `github-release` jobs
gate on `!contains(github.ref_name, '-')`, matching the nirs4all-methods
convention, so a pre-release never reaches PyPI or cuts a public Release. To
publish a prerelease to PyPI, tag it with the PEP 440 spelling
(`v0.1.0a1`) — the `publish-pypi` job validates that the tag minus `v` equals
the built wheel/sdist version (`X.Y.Z[aN|bN|rcN]`).

`workflow_dispatch` runs the build jobs only (dry run); both publish jobs are
also gated on `github.event_name != 'workflow_dispatch'`.

---

## Gated / maintainer one-time setup

### Python → PyPI (Trusted Publisher)

`release.yml`'s `publish-pypi` uses PyPI Trusted Publishing (OIDC,
`id-token: write`) — no API token. One-time maintainer setup at
<https://pypi.org/manage/account/publishing/>:

| Field | Value |
|---|---|
| PyPI Project Name | `nirs4all-formats` |
| Owner | `GBeurier` |
| Repository name | `nirs4all-formats` |
| Workflow filename | `release.yml` |
| Environment | **`pypi`** |

> The `publish-pypi` job runs in the GitHub `pypi` environment, so the OIDC
> token carries an `environment: pypi` claim — the Trusted Publisher MUST be
> created with **Environment = `pypi`** (same as nirs4all-methods'
> `release-wheels.yml`). A publisher whose Environment field differs (blank or
> anything else) fails with `invalid-publisher`. Existing project publishers
> must still use **Environment = `pypi`**.

### JS → npm (`@nirs4all/formats-wasm`)

The npm leg (`release-npm.yml`) builds and publishes the package on
non-prerelease `vX.Y.Z` tags. For local dry-runs or manual validation:

```bash
# 0. Gate: scripts/bump_version.sh --check (syncs bindings/wasm/Cargo.toml).
wasm-pack build bindings/wasm --release --scope nirs4all   # → bindings/wasm/pkg/
cd bindings/wasm/pkg
npm publish --access public      # scoped public package; needs npm login + 2FA
```

One-time: own the `@nirs4all` scope on [npmjs.com](https://www.npmjs.com) and
add a granular **Automation** token with read+write on
`@nirs4all/formats-wasm` as the GitHub Actions secret `NPM_TOKEN`.

### Complete (default) vs lite (no Parquet) — two packages, one core

The R binding ships as **two packages** built from the same Rust core and
exposing the **same `nirs4allformats_*` API**; only the compiled reader set and
the package name differ. CRAN's real guidance is that source tarballs should, if
possible, not exceed **10 MB** (a soft, exception-requestable cap — not a 5 MB
hard limit), so the complete package is the canonical default:

| Package | Dir | Readers | Channel | Tarball |
|---|---|---|---|---|
| **`nirs4allformats`** (complete, default) | `bindings/r/nirs4allformats` | **every** reader incl. HDF5/netCDF, Parquet/Arrow, MATLAB — facade default `formats-all` | **R-universe** + GitHub Release (CRAN needs a >10 MB size exception) | ~13.3 MB |
| **`nirs4allformats.lite`** (smaller) | `bindings/r/nirs4allformatslite` | HDF5/netCDF + MATLAB + core readers, excluding Parquet/Arrow and OpenSpecy RDS; facade built `default-features = false, features = ["fmt-hdf5", "fmt-matlab"]` | **R-universe** + GitHub Release | ~10.7 MB |

Both packages' `./configure` strips the test-only `[dev-dependencies]` from the
vendored facade manifest (a harmless ~4 MB saving). The lite build additionally
drops the Parquet/Arrow reader (the single biggest dependency) so `cargo vendor`
never collects the Arrow/Parquet/zstd closure. The facade carries a feature-gated
**graceful-degradation stub** for the excluded Parquet reader: feeding the lite
build a Parquet file returns a clean R error naming the complete package
`nirs4allformats`, not the generic "unsupported format". The complete build keeps
the default features and so vendors the full closure.

### R → R-universe (registration)

R-universe builds binaries (Windows/macOS/Linux) straight from Git — no review,
no submission. Users then
`install.packages("nirs4allformats", repos = "https://gbeurier.r-universe.dev")`.
The smaller no-Parquet `nirs4allformats.lite` is installable from there only once
it is registered (see below).

- **Registry repo**: public `GBeurier/GBeurier.r-universe.dev`. Its
  `packages.json` registers the complete package only, pinned to one commit
  through the `branch` field:
  ```json
  { "package": "nirs4allformats", "url": "https://github.com/GBeurier/nirs4all-formats", "branch": "<release commit SHA>", "subdir": "bindings/r/nirs4allformats" }
  ```
  R-universe does not follow `main`: it keeps serving the pinned commit until
  the pin moves. After each release, once `release-r.yml` is green on the tag,
  set `branch` to the tagged commit in the registry repository. As of
  2026-11-17 `nirs4allformats.lite` has no entry there, so it is not served by
  R-universe; its source tarball is on the GitHub Release.
- **GitHub App** (one manual browser step): install
  <https://github.com/apps/r-universe> on the `GBeurier` account.
- **Verify**: watch <https://gbeurier.r-universe.dev> (it *shows* the
  `R CMD check` result but, unlike CRAN, does not block on a NOTE/WARNING).
  The complete build's GNU-make-extensions WARNING (from the vendored
  lzma-sys/r-efi Makefiles) is expected and not gated by R-universe.

### R → CRAN (submission)

CRAN is the canonical R repo; submission is a **manual web form** with human
review. **CRAN submission uses the complete `nirs4allformats_<version>.tar.gz`**
(the `nirs4allformats.lite` tarball is the smaller R-universe / Release variant
and does not need to go to CRAN). Get the **self-contained** source tarball —
either:

- download **`nirs4allformats_<version>.tar.gz`** from the matching GitHub
  Release (built + `--as-cran`-checked by `release-r.yml`), **or**
- build it locally — the `./configure` vendor step is **required** so the
  tarball is self-contained (a plain `R CMD build` ships unresolved
  `../crates` path deps and is uninstallable off-tree):

  ```bash
  cd bindings/r/nirs4allformats && N4FMT_R_VENDOR=1 ./configure
  cd .. && R CMD build nirs4allformats        # → nirs4allformats_<version>.tar.gz
  ```

Upload **only `nirs4allformats_<version>.tar.gz`** at
<https://cran.r-project.org/submit.html>:

| Field | Value |
|---|---|
| Your name | `Gregory Beurier` |
| Your email | **`gregory.beurier@cirad.fr`** — must match the `Maintainer` (`cre`) in `DESCRIPTION` **exactly** |
| Upload | `nirs4allformats_<version>.tar.gz` (the R source tarball only — never a binary, the repo zip, or the Python sdist) |
| Optional comment to CRAN | **paste the block below** |

**Paste-ready CRAN submission comment** (kept in sync with
`bindings/r/nirs4allformats/cran-comments.md`):

```text
This is a new submission.

nirs4allformats is a thin R binding for the Rust-first nirs4all-formats NIRS /
spectroscopy file-loading engine. It compiles a small extendr-api static
library from src/rust/ at install time and dispatches probe / read / walk calls
through Rust; without Cargo it falls back to the nirs4all-formats CLI binary.
License: `CeCILL-2.1 OR AGPL-3.0-or-later`; the R package carries the bundled
license file declared by `DESCRIPTION`.

Self-contained source tarball: the package vendors everything it needs to build
offline. src/rust/vendored/ holds the two workspace core crates copied from the
project monorepo (relative path deps rewritten by ./configure), and
src/rust/vendor.tar.xz holds every crates.io transitive dependency produced by
`cargo vendor`, shipped compressed (xz) and extracted by src/Makevars(.win)
which build offline with the crates.io source replacement passed INLINE to cargo
(so the package ships no hidden .cargo/ directory). This mirrors the gifski and
prqlr CRAN packages. The Cargo / rustc toolchain is declared in
SystemRequirements; the install is fully offline. On Windows, src/Makevars.ucrt
points CARGO_LINKER at Rtools' mingw linker and src/Makevars.win adds the
canonical extendr libgcc_eh shim (Rtools' GCC ships no libgcc_eh.a, which the
x86_64-pc-windows-gnu link step references).

Test environments: local Ubuntu/WSL2 R 4.6.0 (offline standalone install from
outside the monorepo -> installs, loads, native path active); CI matrix
(release-r.yml) on Ubuntu 22.04 (R release + devel), macOS 14 (R release,
arm64), Windows Server 2022 (R release); win-builder + R-hub v2 run manually
before submission.

R CMD check --as-cran: 0 ERRORs, 0 WARNINGs, 3 NOTEs. The NOTEs are: "New
submission"; -march=nocona (from conda-forge R's Makeconf, not the package -
absent on vanilla R); and the compiled-code check (the static Rust library
references abort via std's panic / allocation-failure paths - inherent to
linking any Rust dependency tree with extendr 0.7.x; surfaces as a WARNING on
CRAN's Debian builder). The earlier GNU-make-extensions / CITATION / pragmas /
line-endings / "No rustc version" findings are all fixed (./configure strips
vendored CITATION files + patches the cargo checksums; src/Makevars(.win) prune
$(LIBDIR)/build + the extracted vendor/ tree after linking and echo `rustc
--version`; .Rbuildignore excludes src/rust/target/; inst/WORDLIST carries the
domain vocabulary). The package ships no hidden .cargo/ directory, sets no -O3 /
-march=native / -Werror, does no network access during install/examples/tests,
and imports only jsonlite.

Maintainer: Grégory Beurier (CIRAD), gregory.beurier@cirad.fr.
```

> The R development-version conversion is defined by the manifest sync
> script. CRAN submission is a separate maintainer action.

> **CRAN feasibility verdict — measured sizes are above the 10 MB guideline.**
> CRAN's real guidance is that source tarballs should, if possible, **not exceed
> 10 MB** (a soft, exception-requestable cap — there is no 5 MB hard auto-reject).
> The measured tarballs are: complete `nirs4allformats` **13.3 MB**
> (13,936,340 bytes); `nirs4allformats.lite` **10.7 MB** (11,197,025 bytes).
> Both are over the 10 MB soft cap, almost entirely `src/rust/vendor.tar.xz`.
> `./configure` strips the test-only `[dev-dependencies]` from the vendored
> manifest, but the dominant weight is **not** removable: the MATLAB/RData reader
> pulls `rds2rust → tempfile → getrandom 0.4 → the WASI wit-bindgen/wasmparser
> component-model toolchain` as a REAL runtime dependency (not a dev-dep), and
> `cargo vendor` collects the per-target closures (`windows-sys`, `linux-raw-sys`,
> `web-sys`, the WASI crates) for every platform regardless of the host build.
> Dropping Parquet (the lite build) saves ~2.7 MB; the remaining gap is the
> MATLAB + extendr R-glue closure. The only residual `R CMD check --as-cran`
> finding on either build is the inherent Rust-static-library `abort` WARNING
> (extendr 0.7.x + std) plus environment-specific NOTEs; both build offline, set
> no `-O3`/`-march=native`/`-Werror`, and import only jsonlite. **Ship both via
> R-universe** (`gbeurier.r-universe.dev` — builds binaries from Git, no size or
> WARNING gate) **and the GitHub Release**. A true <10 MB CRAN submission would
> need a download-at-install vendoring scheme or a per-target vendor prune; the
> complete `nirs4allformats` is the CRAN candidate (with a size exception).

After uploading, CRAN emails a confirmation link — click it to complete.

---

## Rollback / yank

PyPI wheels are immutable. Use `pip` / the PyPI web UI to **yank** a bad release
(`nirs4all-formats X.Y.Z`) so it is unavailable to new installs without breaking
existing pins. For the GitHub Release, `gh release delete vX.Y.Z` (and re-run
`release-source.yml` for a corrected tag).
