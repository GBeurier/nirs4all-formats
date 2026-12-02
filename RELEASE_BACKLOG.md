# 0.4 release checklist

The [December audit](https://github.com/GBeurier/nirs4all-formats/blob/93f924a/RELEASE_BACKLOG.md) records the original counterexamples and thirteen work items. The 0.4 release candidate closes the owner-side development items. The remaining work is qualification and delivery of a tagged build.

| Audit items | Implemented behavior |
| --- | --- |
| R1–R2 | Path and memory routes apply or refuse selections consistently. ENVI and the scoped ERDAS profile preserve dense and sparse ROI identity. ENVI uses canonical missing measurements, preserves bad-band declarations and keeps georeferencing in both layouts. |
| R3–R5 | Public plan, write and record import boundaries validate the record schema and array geometry. SIG/SED preserve field positions and reject malformed rows. Hosts document options, diagnostics and ownership in the [API matrix](docs/API_MATRIX.md). |
| R6 | Redistributable synthetic scenes replace the Indian Pines vendor files in release inputs. The archive gate checks the former paths. Changing prior Git history remains a separate maintainer decision. |
| R7–R9 | One Rust registration declares the module, reader and feature gate. R full/lite have a tested shared surface. The demo derives companion grouping from the owner and separates ingestion, conversion, export and signal views. |
| R10–R11 | One [catalogue](docs/SUPPORTED_FORMATS.md) feeds the docs and demo. The [GitHub request form](https://github.com/GBeurier/nirs4all-formats/issues/new?template=01-request-format.yml) accepts public examples. The [local reader guide](CONTRIBUTING.md) covers implementation, reference evidence and focused checks. |
| R12 | Probing reads a bounded prefix of the primary file. ENVI decodes selected voxels directly; path reads still load and hash the full source. Measurements and supported limits are in the [data model](docs/DATA_MODEL.md). |

## R13 · Release decision

- Run the [release checks](docs/maintenance/quality_gates.md) and review the exact candidate SHA and per-platform artifacts before tagging.
- Qualify each distribution channel that will be advertised. Verify the packages from clean environments and the served demo against published dependencies. Julia JLL availability follows its own registration and upstream build.
- Release notes must distinguish Formats cube decoding from dataset assembly. The current IO integration has a tested refusal for dense cube materialization. Qualify an actual consumer before widening its package range.
