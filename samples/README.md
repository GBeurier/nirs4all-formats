# Sample fixtures for nirs4all-formats

The public test corpus is organized by format. See the [format catalogue](../docs/SUPPORTED_FORMATS.md)
for reader scope and known gaps.

## Provenance and licensing

Every sample is either:

1. **Downloaded from an open-source repository** — provenance and license are
   documented in each subdirectory's `README.md`. The dominant upstream
   sources are:
   - [`ropensci/lightr`](https://github.com/ropensci/lightr) — Avantes, Ocean
     Optics, Bruker DPT, Jaz (**GPL-2**).
   - [`spectrolab`](https://github.com/meireles/spectrolab) — Spectral
     Evolution `.sed`, SVC/GER `.sig` (**GPL-3**).
   - [`spectral-cockpit/opusreader2`](https://github.com/spectral-cockpit/opusreader2) —
     Bruker OPUS native (GPL-3 R package).
   - [`spectrochempy/spectrochempy_data`](https://github.com/spectrochempy/spectrochempy_data) —
     Nicolet OMNIC `.SPA`/`.SPG`, Galactic `.SPC`, OPUS, MATLAB datasets (**CeCILL-B**).
   - [`pierreroudier/asdreader`](https://github.com/pierreroudier/asdreader) —
     ASD `.asd` (GPL-3).
   - [`KaiTastic/pyASDReader`](https://github.com/KaiTastic/pyASDReader) —
     ASD v6/v7/v8 (**MIT**).
   - [`l-ramirez-lopez/prospectr`](https://github.com/l-ramirez-lopez/prospectr) —
     BUCHI NIRCal `.nir`, prospectr `NIRsoil` (MIT).
   - [`nzhagen/jcamp`](https://github.com/nzhagen/jcamp) — IUPAC JCAMP-DX
     official test suite + IR/UV-Vis spectra library (**MIT**).
   - [`cheminfo/spc-parser`](https://github.com/cheminfo/spc-parser) — Galactic
     `.spc` variants (**MIT**).
   - [`paris-saclay-cds/specio`](https://github.com/paris-saclay-cds/specio) —
     Perkin Elmer `.sp` (**BSD-3-Clause**).
   - [`odoluca/jasco_jws_reader`](https://github.com/odoluca/jasco_jws_reader),
     [`gnezd/Jasco_jws`](https://github.com/gnezd/Jasco_jws) — JASCO `.jws`.
   - [`ns-bak/splib06.library`](https://github.com/ns-bak/splib06.library) —
     USGS SPECPR ASCII export (USGS public domain).
   - [Eigenvector](https://eigenvector.com/data/) — Corn, NIR shootout 2002
     benchmark `.mat` files (non-commercial research redistribution).
   - [NIST WebBook](https://webbook.nist.gov/) — IR JCAMP-DX (U.S. Government
     public domain).
   - [`apache/parquet-testing`](https://github.com/apache/parquet-testing),
     [`h5py/h5py`](https://github.com/h5py/h5py),
     [`Unidata/netcdf-c`](https://github.com/Unidata/netcdf-c) — generic format
     fixtures (Apache-2.0 / BSD-3).
   - [`hyperspy/rosettasciio`](https://github.com/hyperspy/rosettasciio) —
     Renishaw `.wdf`, JobinYvon/Horiba XML, Princeton TriVista `.tvf`, DigitalSurf
     `.sur`/`.pro`, Hamamatsu streak `.img`, EMSA/MAS ISO 22029 `.msa` (**GPL-3**).
   - [`pymzml/pymzML`](https://github.com/pymzml/pymzML) — mzML (**MIT**).
   - [`PyMassSpec/PyMassSpec`](https://github.com/PyMassSpec/PyMassSpec) —
     ANDI MS `.cdf` (**GPLv2** — data only, no reader code vendored).
   - [`Benchling-Open-Source/allotropy`](https://github.com/Benchling-Open-Source/allotropy) —
     Allotrope **ASM** JSON instances (**MIT**).
   - [`FAIRmat-NFDI/pynxtools-raman`](https://github.com/FAIRmat-NFDI/pynxtools-raman) —
     WiTec WIP ASCII export (**Apache-2.0**).
   - [`ccoverstreet/horiba-raman`](https://github.com/ccoverstreet/horiba-raman) —
     LabSpec 6 mapping ASCII export **and** native `.l6m` binary (**MIT**).
   - [Zenodo `7907659`](https://zenodo.org/records/7907659) — five WITec Project FIVE
     `.wip` Raman files (ZrO₂ phase analysis; **ODbL v1.0**).
   - [Zenodo `13122321`](https://zenodo.org/records/13122321) — Open Soil Spectral
     Library / Woodwell Climate **NeoSpectra** Handheld NIR Analyzer database
     (**CC-BY-4.0**).
   - [Zenodo `16759587`](https://zenodo.org/records/16759587) (sensAIfood / CRA-W /
     Univ. Cordoba) — real Foss **NIRSYSTEM 5000 / 6500 / XDS** cereal CSV exports
     (**CC-BY-4.0**).
   - [Zenodo `15838272`](https://zenodo.org/records/15838272) (sensAIfood / CRA-W /
     Grainit) — real **AuroraNIR** miniaturised-handheld cereal CSVs
     (**CC-BY-4.0**).
   - [Figshare `21252300`](https://doi.org/10.21942/uva.21252300) (Kranenburg et al.,
     UvA 2022) — illicit-drug forensic NIR dataset across **5 portable spectrometers**
     (ASD LabSpec 4, VIAVI MicroNIR 1700, Si-Ware NeoSpectra, Consumer Physics SCiO,
     Spectral Engines NIRone 2.0) as `.xlsx` (**CC-BY-4.0**).
   - [`capstone-coal/pycoal`](https://github.com/capstone-coal/pycoal) — Real
     **USGS Digital Spectral Library splib06a & splib07** convolved to the
     AVIRIS-1995 sensor (ENVI `.sli/.hdr`, GPL-2 wrapper / USGS data is U.S.
     Government public domain).
   - [`serbinsh/R-FieldSpectra`](https://github.com/serbinsh/R-FieldSpectra) —
     Additional Spectral Evolution PSR + SVC / GER `.sig` fixtures from BNL
     and Barrow Environmental Observatory field campaigns (**GPL-3**).
   - [`joshduran/brukeropus`](https://github.com/joshduran/brukeropus) — extra
     Bruker OPUS `.0` fixture (**MIT**).
   - [`pierreroudier/opusreader`](https://github.com/pierreroudier/opusreader) —
     additional Bruker OPUS test spectrum (**GPL-3**).
   - [`cran/soil.spec`](https://github.com/cran/soil.spec) — Two **Bruker MPA**
     OPUS files from the AfSIS African soils project (CRAN R package, GPL-2/3).
   - [PANGAEA `966645`](https://doi.pangaea.de/10.1594/PANGAEA.966645) — Real
     **Microtops II** AOD measurements from the MSM114/2 (ARC) cruise of *RV
     Maria S. Merian*, republished from AERONET MAN (**CC-BY-4.0**).
   - [`hdeneke/PyrNet`](https://github.com/hdeneke/PyrNet) — Sample TROPOS
     PyrNet pyranometer NetCDF (academic share; used as non-NIRS NetCDF
     refusal-path fixture).
   - [`kebasaa/SCIO-read`](https://github.com/kebasaa/SCIO-read) — Real
     **Consumer Physics SCiO** developer-app CSV exports (**GPL-3**).
2. **Generated locally** with [`scripts/gen_synthetic.py`](#) (CC-0) for the
   handful of formats where no permissively-licensed open fixture could be
   located. After the 2026-05-20 sample sweep, this list has shrunk: real
   fixtures now ship for **Foss WinISI text export**, **Si-Ware NeoSpectra**,
   **VIAVI MicroNIR** and the **Horiba LabSpec `.l6m`** / **WiTec `.wip`**
   binaries. The remaining synthetic-only gaps are specific export paths:
   legacy Microtops `.TXT`, PP Systems raw `.SPT/.SPU`, MODTRAN albedo,
   Metrohm Vision Air CSV/native, AnIML, FGI HDF5+XML, Shimadzu text/native,
   JASCO Raman text, legacy MFR `.OUT`, and Perten DA native/spectral export
   — all closed-vendor or licensed formats with no public fixture available at
   sweep time. The Microtops directory itself now includes a real MAN NetCDF
   AOD fixture.
   Synthetic files contain a documented 50-sample × 200-band realistic NIRS
   shape (1100–2500 nm absorbance with three Gaussian peaks at typical NIR
   bands).

Per-format `README.md` files document each file individually.

## Inventory

Legend: ✅ real open-source sample(s) · 🟡 partial (synthetic + reference
ASCII / lacking native binary) · ⚪ generated synthetic only.

| Subdirectory | Format | Status | Files | Open sample sources |
|---|---|---|---|---|
| `asd/` | ASD `.asd` (multiple revisions) | ✅ | 6 | asdreader, prospectr, pyASDReader (v6/v7/v8 + v7 field) |
| `avantes/` | Avantes AvaSoft 6/7 binaries, AvaSoft 8 binaries, ASCII exports | ✅ | 12 | lightr |
| `bruker_dpt/` | Bruker OPUS `.dpt` text export | ✅ | 2 | lightr + synthetic |
| `bruker_opus/` | Bruker OPUS native | ✅ | 11 | opusreader2, brukeropus, pierreroudier/opusreader, cran/soil.spec (AfSIS Bruker MPA), spectrochempy_data |
| `buchi_nircal/` | BUCHI NIRCal `.nir` | ✅ | 1 | prospectr |
| `csv_tsv/` | CSV / TSV / IDL-ENVI text + real handheld CSV | 🟡 | 6 | synthetic + AuroraNIR handheld (sensAIfood) |
| `envi_sli/` | ENVI Spectral Library + cube + USGS/ECOSTRESS/ASTER ASCII | ✅ | 13 | synthetic SLI + CubeScope-demo cube + spectralpython USGS/ECOSTRESS + ASTER-Spectral-Library + **real USGS splib06a/07 ENVI libraries (pycoal)** |
| `excel/` | Excel `.xlsx` / `.xlsm` | 🟡 | 5 | synthetic `.xlsx/.xlsm` + real SCiO / NIRone Excel exports (forensic NIR Figshare) |
| `fgi/` | FGI HDF5 + XML | ⚪ | 2 | synthetic |
| `foss_winisi/` | Foss WinISI text export / DS3 CSV report | ✅ | 5 | synthetic + real Foss XDS / NIRSYSTEM-5000 CSV exports (sensAIfood Cordoba) |
| `galactic_spc/` | Thermo / Galactic GRAMS `.spc` | ✅ | 25 + spec PDF | cheminfo/spc-parser, spectrochempy_data |
| `hdf5/` | Generic HDF5 | ✅ | 2 | h5py + synthetic |
| `jasco/` | JASCO `.jws` + text export | ✅ | 4 | jasco_jws_reader, gnezd/Jasco_jws + synthetic |
| `jcamp_dx/` | JCAMP-DX (all encodings) | ✅ | 21 | nzhagen/jcamp (IUPAC official suite + IR library) + NIST WebBook |
| `matlab/` | MATLAB `.mat` / `.RData` | ✅ | 7 | Eigenvector Corn + NIR Shootout 2002, spectrochempy_data, prospectr + synthetic |
| `metrohm/` | Metrohm Vision Air CSV export | ⚪ | 1 | synthetic |
| `microtops/` | Microtops sun photometer `.TXT` / MAN NetCDF | ✅ | 3 | synthetic + real PANGAEA AERONET MAN cruise NetCDF (MSM114/2) |
| `modtran/` | MODTRAN5 albedo `.dat` | ⚪ | 1 | synthetic |
| `netcdf/` | NetCDF (ANDI-adjacent) | ✅ | 4 | netcdf-c, xarray-data, hdeneke/PyrNet (pyranometer net) + synthetic |
| `nicolet_omnic/` | Thermo Nicolet OMNIC `.spa` / `.spg` / `.srs` | ✅ | 8 | spectrochempy, spectrochempy_data |
| `mfr/` | MFR Sun Photometer `.OUT` | ⚪ | 1 | synthetic |
| `perten/` | Perten DA / Inframatic CSV report | ⚪ | 1 | synthetic |
| `siware_api/` | Spectro Inc. SiWare API JSON / CSV | ⚪ | 2 | synthetic, both golden-backed |
| `numpy/` | NumPy `.npy` / `.npz` | ⚪ | 2 | synthetic |
| `ocean_optics/` | Ocean Optics SpectraSuite / OceanView / ProcSpec / Jaz | ✅ | 12 | lightr |
| `parquet/` | Parquet | ✅ | 2 | apache/parquet-testing + synthetic |
| `perkin_elmer/` | Perkin Elmer `.sp` | ✅ | 1 | specio |
| `pp_systems/` | PP Systems UniSpec SC `.SPT` / DC `.SPU` | ⚪ | 2 | synthetic |
| `shimadzu/` | Shimadzu UVProbe text export | ⚪ | 1 | synthetic |
| `siware_neospectra/` | Si-Ware NeoSpectra CSV / XLSX | ✅ | 4 | synthetic + Open Soil Spectral Library (OSSL Woodwell+KSSL) + UvA forensic NeoSpectra |
| `specpr/` | USGS SPECPR | ✅ | 1 | ns-bak/splib06.library (USGS public domain) |
| `spectral_evolution/` | Spectral Evolution PSR `.sed` | ✅ | 3 | spectrolab + serbinsh/R-FieldSpectra (PSR-3500 grape leaf) |
| `svc_ger/` | SVC HR-1024 / GER 3700 `.sig` | ✅ | 15 | spectrolab + serbinsh/R-FieldSpectra (raw GER 3700 PDA + BEO HR-1024i field) |
| `viavi_micronir/` | VIAVI MicroNIR CSV / XLSX | ✅ | 3 | synthetic + real UvA forensic MicroNIR 1700 Excel exports |
| `scio/` | Consumer Physics SCiO handheld CSV | ✅ | 3 | kebasaa/SCIO-read developer-app exports (GPL-3) |
| `animl/` | AnIML XML | ✅ | 2 | KE-UniLiv/animl-ontology Example3 + synthetic |
| `allotrope_asm/` | Allotrope ASM JSON | ✅ | 4 | Benchling-Open-Source/allotropy |
| `allotrope_adf/` | Allotrope ADF binary | 🟡 | 0 committed | Local-only `adfsee` sample in `samples_local/allotrope_adf/`; not redistributable in `samples/` |
| `hyperspectral_cubes/` | AVIRIS / generic hyperspectral cubes | ✅ | 4 | spectralpython/sample-data (academic use) |
| `raman_renishaw/` | Renishaw `.wdf` (Raman) | ✅ | 17 | rosettasciio + spectrochempy_data |
| `raman_horiba/` | Horiba LabSpec / JobinYvon (XML + text + `.l6m` binary) | ✅ | 14 | rosettasciio + spectrochempy_data + ccoverstreet/horiba-raman (including `.l6m`) |
| `raman_trivista/` | Princeton TriVista `.tvf` (Raman) | ✅ | 9 | rosettasciio |
| `raman_witec/` | WiTec ASCII export + real `.wip` binary | ✅ | 2 | FAIRmat-NFDI/pynxtools-raman (ASCII) + Zenodo 7907659 ZrO₂ dataset (`.wip`) |
| `digitalsurf/` | DigitalSurf `.sur` / `.pro` (AFM-Raman) | ✅ | 5 | rosettasciio |
| `hamamatsu/` | Hamamatsu streak `.img` | ✅ | 5 | rosettasciio |
| `msa_iso22029/` | EMSA / MAS `.msa` (ISO 22029) | ✅ | 11 | rosettasciio |
| `mzml/` | mzML / mzMLb (MS) | ✅ | 3 | pymzml |
| `andi_ms/` | ANDI MS `.cdf` (chromatography) | ✅ | 1 | PyMassSpec |

**Totals (2026-05-20 sweep, second pass)**: 48 directories · ~305 fixture
files · **43 directories** with at least one real open-source sample ·
**4 directories** synthetic-only (`fgi/`, `mfr/`, `modtran/`, `pp_systems/`)
· 1 directory with only a local non-redistributable sample (`allotrope_adf/`).

A `samples_local/` directory (gitignored via `/samples_local/` in
`.gitignore`) holds non-redistributable fixtures the developer fetched
locally — see `samples_local/INDEX.md` on a working tree for the entries. The
current local validation set includes the EHU Indian Pines MATLAB v5 cube and
ground-truth sidecar, which are exercised by a Rust test that skips when the
local files are absent.

## Maintenance

Before adding a fixture, verify redistribution rights and place it in the
matching subdirectory. Document the source URL or generation script, license
or written permission, SHA-256, expected format and parser or reference-reader
notes. Record any redaction and confirm the fixture is appropriate to publish.
Keep private, restricted and large originals in the local corpus outside public
release assets. Keep small synthetic fixtures alongside real examples when
they exercise different cases. Update the inventory and the format catalogue
when the new evidence changes coverage.

For deterministic synthetic files, use the matching `scripts/gen_*.py` recipe.
The scripts are fixture provenance and development tools.

## Disambiguation reminders

Several extensions are shared across vendors and **must not** be dispatched
by extension alone. The parser should sniff the magic bytes / header first:

- `.spc` — Galactic (`galactic_spc/`) vs. OceanView (`ocean_optics/OceanOptics.spc`) vs. Shimadzu vs. Renishaw.
- `.nir` — BUCHI NIRCal (`buchi_nircal/`) vs. Foss NIRSystems (`foss_winisi/`, no open binary sample).
- `.sig` — SVC PDA vs. SVC laptop vs. GER 3700 (all in `svc_ger/`; same family but different header conventions).
- `.dat` — ENVI cube (`envi_sli/`) vs. MODTRAN albedo (`modtran/`).
- `.spa` — Thermo Nicolet (`nicolet_omnic/`) vs. occasional namespace collisions.
- `.nc` / `.cdf` — NIRS NetCDF export vs. ANDI MS vs. climate data (`netcdf/`).
- `.0`, `.0000`, `.001` — Bruker OPUS naming (`bruker_opus/`), but some ASD files also use sequential `.NNN` extensions (see `asd/3L9257.000`).

The [API matrix](../docs/API_MATRIX.md) describes how the registry ranks content and filename evidence.
