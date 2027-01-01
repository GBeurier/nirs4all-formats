# Supported formats

The Rust registry identifies formats from file content, names and declared
companions. This catalogue describes qualified profiles and tracked gaps.
Follow each format page for the exact layout, units, companions, fixture
provenance and refusals. Use the
[API matrix](API_MATRIX.md) to check which entry points a host exposes.

The same table supplies the [browser demo](https://formats.nirs4all.org/).
Counts describe tracked variants, layouts or modes. A validated variant has
test and fixture evidence for its documented behavior, including a deliberate
refusal where stated. Partial variants have limited evidence or incomplete
decoding. Planned variants have an identified implementation path. Blocked
variants need a usable sample, specification or redistribution permission.

| Maturity | Meaning |
|---|---|
| Supported | Main documented profiles are qualified. |
| Scoped | Selected layouts are qualified within the stated scope. |
| Partial | Available evidence covers part of the family or a restricted fixture corpus. |
| Adjacent | A neighboring format is decoded within the stated scope or detected for a deliberate refusal. |
| Sourcing | Useful extensions of coverage need samples or specifications. |
| Out of scope | Coverage is outside the spectroscopy reader remit. |

Format availability depends on build features. The default Rust package
enables HDF5, MATLAB, Parquet, OpenSpecy and the explicit Rust raster API (`fmt-raster`). The default WASM package enables
HDF5, MATLAB and Parquet. See [installation](installation.md) for package and
feature selection, and [non-spectral profiles](NON_SPECTRAL_PROFILES.md) for
the separate declared PNG and VCF operations.

## Catalogue

| Name | Vendor | Extensions | Variants | Validated | Partial | Planned | Blocked | NIRS coverage | Profile and evidence |
|---|---|---|---:|---:|---:|---:|---:|---|---|
| Foss NIRSystems / WinISI native | Foss | `.NIR`, `.DA`, `.cal`, `.eqa` | 4 | 3 | 0 | 0 | 1 | Supported | Native NIR and CAL, including DS2500 and DS3F. NSAS DA/CN has its own profile. Equation files remain unsupported. [Format reference](formats/foss-winisi.md) |
| Rapitec / FOSS NSAS DA | Perstorp / FOSS NIRSystems | `.DA`, `.CN` | 2 | 2 | 0 | 0 | 0 | Scoped | Four observed DA geometries, optional CN targets and opaque source bytes. CA, OPR and RAM remain unsupported. [Format reference](formats/foss-nsas-da.md) |
| Perten DA / Inframatic | Perten / PerkinElmer | vendor binary, `.csv` | 2 | 0 | 0 | 0 | 2 | Sourcing | Native binary and spectral exports need a shareable fixture. Target-only reports do not contain spectra. |
| ASD calibration | ASD / Malvern Panalytical | `.ILL`, `.REF`, `.RAW` | 3 | 0 | 0 | 0 | 3 | Sourcing | Calibration companions need fixtures and a verified association with the primary spectrum. [Format reference](formats/asd.md) |
| PP Systems UniSpec DC | PP Systems | `.SPU` | 1 | 0 | 1 | 0 | 0 | Sourcing | Synthetic evidence for DC raw spectra. Derived-index reports are refused. [Format reference](formats/pp-systems-unispec.md) |
| PP Systems UniSpec SC | PP Systems | `.SPT` | 1 | 0 | 1 | 0 | 0 | Sourcing | Synthetic evidence for SC raw spectra. A shareable raw acquisition is needed. [Format reference](formats/pp-systems-unispec.md) |
| Avantes AvaSoft 8 binary | Avantes | `.Raw8`, `.IRR8`, `.RWD8`, `.ABS8`, `.TRM8`, `.RFL8`, `.RIR8`, `.RMN8`, `.RMD8` | 9 | 1 | 1 | 0 | 7 | Scoped | Raw8 and IRR8 payloads are qualified. IRR8 calibration factors are exposed and require more evidence. [Format reference](formats/avantes.md) |
| Metrohm Vision / Vision Air | Metrohm | `.csv`, `.xlsx`, native project base | 3 | 1 | 0 | 1 | 1 | Scoped | Spectral CSV profiles are qualified. Native project bases and more paired vendor exports are needed. [Format reference](formats/metrohm-vision.md) |
| Spectro Inc. SiWare API | Spectro Inc. | `.json`, `.csv` | 3 | 2 | 0 | 0 | 1 | Partial | Synthetic single-measurement JSON and stream CSV are exercised. A vendor API response is needed. [Format reference](formats/siware-api.md) |
| ASD FieldSpec | ASD / Malvern Panalytical | `.asd` | 8 | 4 | 0 | 3 | 1 | Supported | ASD revisions 1, 6, 7 and 8 have fixtures. Early revisions and calibration block interpretation need evidence. [Format reference](formats/asd.md) |
| Avantes AvaSoft 6/7 binary | Avantes | `.TRM`, `.ABS`, `.ROH`, `.DRK`, `.REF` | 5 | 4 | 0 | 0 | 1 | Scoped | Binary TRM, ROH, DRK and REF fixtures are covered. An ABS binary fixture is needed. [Format reference](formats/avantes.md) |
| BUCHI NIRCal | BUCHI / Buhler | `.nir`, export JCAMP-DX | 4 | 1 | 1 | 1 | 1 | Scoped | Reads spectra, targets and replicate metadata from the qualified NIR layouts. More target-rich and NIRMaster fixtures are needed. [Format reference](formats/buchi-nircal.md) |
| JCAMP-DX | Vendor-neutral / IUPAC | `.jdx`, `.dx`, `.jcm`, `.jcamp` | 6 | 5 | 0 | 0 | 1 | Supported | XYDATA, ASDF, NTUPLES, scoped LINK and sparse peak tables. Broader LINK and peak-table examples need evidence. [Format reference](formats/jcamp-dx.md) |
| HDF5 NIRS generic | Vendor-neutral | `.h5`, `.hdf5` | 4 | 3 | 0 | 0 | 1 | Scoped | Canonical and aliased/transposed spectral datasets. Requires `fmt-hdf5`. [Format reference](formats/hdf5.md) |
| Si-Ware NeoSpectra | Si-Ware | `.csv`, `.xlsx` | 3 | 2 | 0 | 0 | 1 | Supported | Open Soil Spectral Library tabular spectra and XLSX profiles. Single-measurement scanner exports need a fixture. [Format reference](formats/siware-neospectra.md) |
| Spectral Evolution / PSR | Spectral Evolution | `.sed` | 4 | 3 | 1 | 0 | 0 | Supported | PSR DN and reflectance exports, including files with DN channels only. SR firmware needs more samples. [Format reference](formats/spectral-evolution-sed.md) |
| SVC / GER SIG | Spectra Vista / GER | `.sig` | 6 | 5 | 1 | 0 | 0 | Supported | Acer, laptop, GER and resampled field exports. More calibrated radiance and firmware examples are needed. [Format reference](formats/svc-ger-sig.md) |
| VIAVI MicroNIR | VIAVI / JDSU | `.csv`, `.xlsx`, `.sam`, `.pri` | 4 | 3 | 0 | 0 | 1 | Supported | CSV/XLSX spectral tables and scoped SAM, with real SAM samples held locally. PRI projects remain unsupported. [Format reference](formats/viavi-micronir.md) |
| Allotrope ADF | Allotrope Foundation | `.adf` | 4 | 0 | 2 | 0 | 2 | Sourcing | Experimental local RDF/data-cube profiles and public synthetic checks. Requires `fmt-hdf5`. [Format reference](formats/allotrope-adf.md) |
| Horiba LabSpec / JobinYvon | Horiba | `.xml`, `.txt`, `.l6s`, `.l6m` | 5 | 2 | 1 | 0 | 2 | Adjacent | XML, text and one LabSpec 6 binary map profile. Other binary layouts need fixtures. [Format reference](formats/horiba-labspec.md) |
| WiTec WIP/WID | WiTec | `.wip`, `.wid`, `.txt` | 5 | 1 | 1 | 0 | 3 | Adjacent | Scoped WIT_PR06 maps. Other project layouts need fixtures and paired exports. [Format reference](formats/witec-wip.md) |
| AnIML | IUPAC / ASTM | `.animl` | 5 | 2 | 0 | 2 | 1 | Partial | Scoped spectral XML profile with limited vendor and schema coverage. [Format reference](formats/animl.md) |
| FGI HDF5 + XML | FGI | `.h5`, `.hdf5`, `.xml` | 2 | 1 | 0 | 0 | 1 | Scoped | Synthetic FGI HDF5/XML pairs. Requires `fmt-hdf5`. [Format reference](formats/fgi-hdf5-xml.md) |
| Bruker OPUS native | Bruker | `.0`, `.1`, `.001`, `.0000`, without fixed extension | 5 | 2 | 1 | 0 | 2 | Supported | Native OPUS 7/8 and MPA evidence. Legacy and imaging variants need fixtures. [Format reference](formats/bruker-opus.md) |
| Ocean Optics SpectraSuite / OceanView / Jaz / CRAIC | Ocean Optics / Ocean Insight | `.txt`, `.csv`, `.jaz`, `.JazIrrad`, `.Master.Transmission`, `.ProcSpec`, `.jdx`, `.spc` | 11 | 8 | 0 | 3 | 0 | Supported | SpectraSuite, OceanView, Jaz and CRAIC exports with scoped binary and archive profiles. [Format reference](formats/ocean-optics.md) |
| Thermo / Galactic GRAMS SPC | Thermo / Galactic | `.spc`, `.SPC` | 6 | 3 | 1 | 1 | 1 | Supported | Multiple GALACTIC SPC layouts with existing little-endian fixture/reference evidence. [Format reference](formats/galactic-spc.md) |
| Thermo Nicolet OMNIC | Thermo Nicolet | `.spa`, `.spg`, `.srs`, `.srsx` | 5 | 3 | 1 | 0 | 1 | Supported | Qualified SPA, SPG and scoped SRS, with broader SRSX evidence still needed. [Format reference](formats/nicolet-omnic.md) |
| Bruker Tango / MPA / Matrix | Bruker | native OPUS | 3 | 1 | 0 | 2 | 0 | Scoped | MPA examples are covered. Dedicated Tango and Matrix fixtures are needed. [Format reference](formats/bruker-opus.md) |
| ENVI / hyperspectral cubes | ENVI / Specim / HySpex / Headwall / NEON / AVIRIS | `.dat`, `.img` + `.hdr`, HDF5, `.lan`, `.mat` | 7 | 3 | 1 | 1 | 2 | Scoped | ENVI Standard ROI, sparse selection and dense cubes. [AVIRIS ERDAS LAN](formats/erdas-lan.md) is qualified against the synthetic 92AV3 layout. Other scene families need evidence. [Format reference](formats/envi-sli.md) |
| JASCO JWS | JASCO | `.jws`, `.txt` | 7 | 4 | 0 | 0 | 3 | Supported | Qualified public FT/IR and UV-Vis layouts. Additional NIR and Raman files are needed. [Format reference](formats/jasco-jws.md) |
| MATLAB MAT/RData | MATLAB/R ecosystem | `.mat`, `.MAT`, `.RData` | 7 | 6 | 1 | 0 | 0 | Supported | MAT v5, scoped MAT v7.3 and prospectr RData. Requires `fmt-matlab`; arbitrary workspace structures are outside the profile. [Format reference](formats/matlab.md) |
| WinSpec SPE | Princeton Instruments | `.spe` | 1 | 1 | 0 | 0 | 0 | Scoped | LF-785 SPE 2.2 single-row counts. [Format reference](formats/raman-and-afm.md) |
| Anasys AXZ | Anasys Instruments | `.axz` | 1 | 1 | 0 | 0 | 0 | Scoped | Tap IR amplitude spectra. [Format reference](formats/raman-and-afm.md) |
| Unscrambler project matrix | CAMO / The Unscrambler | `.unsb` | 1 | 1 | 0 | 0 | 0 | Scoped | Rust only. Named float32 matrix by project dataset ID. [Format reference](formats/unscrambler.md) |
| Unscrambler non-design data | CAMO / The Unscrambler | `.00D` | 1 | 1 | 0 | 0 | 0 | Partial | Unicode 00D revision 35. Paired MATLAB evidence is local. Designs, models and other revisions remain unsupported. [Format reference](formats/unscrambler.md) |
| OpenSpecy Raman/(FT)IR | OpenSpecy (R) | `.rds` | 3 | 3 | 0 | 0 | 0 | Supported | Canonical and legacy OpenSpecy spectral R objects. Requires `fmt-openspecy`. [Format reference](formats/openspecy.md) |
| Perkin Elmer Spectrum / IR | PerkinElmer | `.sp`, `.fsm` | 2 | 1 | 0 | 0 | 1 | Scoped | Scoped SP, including Spectrum 10 FT-MIR. FSM imaging remains unsupported. [Format reference](formats/perkin-elmer.md) |
| Renishaw WDF | Renishaw | `.wdf` | 12 | 9 | 1 | 0 | 2 | Adjacent | Single spectra, series and scoped maps. Other map layouts need reference evidence. [Format reference](formats/renishaw-wdf.md) |
| Shimadzu UVProbe | Shimadzu | `.spc`, `.txt` | 2 | 1 | 0 | 0 | 1 | Scoped | Qualified text exports. Native spectrum binaries need evidence. [Format reference](formats/shimadzu-uvprobe.md) |
| Felix Instruments F-750 | Felix Instruments / CID Bio-Science | `.csv` (DataViewer) | 4 | 1 | 0 | 2 | 1 | Scoped | DataViewer absorbance CSV evidence. Reflectance, derivative and native files need fixtures. [Format reference](formats/felix-f750.md) |
| ASM allotrope | Allotrope / Benchling | `.json` | 3 | 2 | 0 | 1 | 0 | Scoped | Scoped native JSON spectra and endpoints. More vendor exports are needed. [Format reference](formats/allotrope-asm.md) |
| Generic NetCDF NIRS | Vendor-neutral | `.nc`, `.cdf` | 5 | 3 | 1 | 1 | 0 | Scoped | Canonical spectral datasets plus scoped reader profiles. Requires `fmt-hdf5`. [Format reference](formats/netcdf.md) |
| MFR Sun Photometer | Solar Light / YES Inc. | `.OUT`, `.nc` local | 3 | 2 | 0 | 0 | 1 | Scoped | Scoped MFR/MFRSR output and local ARM reference data. Some NetCDF profiles require `fmt-hdf5`. [Format reference](formats/sun-photometers.md) |
| Microtops Sun Photometer | Solar Light | `.TXT`, `.nc`, `.lev10/.lev15/.lev20` | 4 | 2 | 1 | 0 | 1 | Scoped | Scoped Microtops and MAN NetCDF/ASCII. Some NetCDF profiles require `fmt-hdf5`. [Format reference](formats/sun-photometers.md) |
| Excel spectral | Generic / lab | `.xlsx`, `.xlsm`, `.xls` | 3 | 2 | 0 | 0 | 1 | Supported | Modern XLSX/XLSM evidence. The legacy XLS workbook profile remains outside this scope. [Format reference](formats/excel.md) |
| USGS SPECPR / PRISM / ECOSTRESS text | USGS / JHU / ECOSTRESS | `SPECPR`, `.asc`, `.txt`, `.spectrum.txt` | 4 | 3 | 0 | 0 | 1 | Supported | Qualified text spectra. Binary SPECPR is outside the profile. [Format reference](formats/usgs-speclib.md) |
| ENVI Spectral Library | L3Harris / ENVI | `.sli` + `.hdr` | 3 | 2 | 0 | 0 | 1 | Supported | ENVI SLI payload with its HDR companion. Other library binaries need fixtures. [Format reference](formats/envi-sli.md) |
| DigitalSurf MountainsMap | DigitalSurf | `.sur`, `.pro` | 5 | 5 | 0 | 0 | 0 | Adjacent | Scoped SUR/PRO profiles with Raman and surface measurements. [Format reference](formats/digitalsurf.md) |
| Princeton TriVista TVF | Princeton Instruments | `.tvf` | 8 | 8 | 0 | 0 | 0 | Adjacent | Observed TVF acquisition modes with native axis and signal values. [Format reference](formats/trivista-tvf.md) |
| Foss / WinISI / DS exports | Foss | `.txt`, `.csv` | 2 | 2 | 0 | 0 | 0 | Supported | Qualified ISIscan/WinISI spectral text exports. [Format reference](formats/foss-winisi.md) |
| Axis-first tables | Generic / instrument exports | `.csv`, `.tsv`, `.txt`, `.dat`, `.asc`, `.SPT`, `.SPU` | 8 | 8 | 0 | 0 | 0 | Supported | Wavelength-first row tables and scoped multi-channel table layouts. [Format reference](formats/row-spectral-table.md) |
| Delimited spectral tables | Generic | `.csv`, `.tsv`, `.txt` | 3 | 3 | 0 | 0 | 0 | Supported | Delimited spectral rows with metadata and targets. [Format reference](formats/text-readers-001.md) |
| Avantes ASCII | Avantes | `.ttt`, `.trt`, `.tit`, `.tat`, `.IRR`, `.txt` | 6 | 6 | 0 | 0 | 0 | Supported | Qualified AvaSoft ASCII wave tables and irradiance exports. [Format reference](formats/avantes.md) |
| Bruker OPUS DPT | Bruker | `.dpt` | 1 | 1 | 0 | 0 | 0 | Supported | Axis/value text exports from OPUS. [Format reference](formats/bruker-opus.md) |
| Consumer Physics SCiO | Consumer Physics | `.csv` (developer app) | 3 | 3 | 0 | 0 | 0 | Supported | Mobile/developer app and grouped spectral channels. [Format reference](formats/scio-csv.md) |
| Spectral matrices | Generic / Foss / Metrohm / VIAVI | `.csv`, `.txt` | 3 | 3 | 0 | 0 | 0 | Supported | Qualified generic and vendor matrix/side-table layouts. [Format reference](formats/spectral-matrix.md) |
| NumPy | Python/NumPy | `.npy`, `.npz` | 2 | 2 | 0 | 0 | 0 | Supported | Numeric NPY and canonical NPZ datasets. [Format reference](formats/numpy.md) |
| Parquet | Apache / generic | `.parquet` | 1 | 1 | 0 | 0 | 0 | Supported | Spectral matrix profiles. Requires `fmt-parquet`. [Format reference](formats/parquet.md) |
| IDL / ENVI text | IDL / ENVI | `.txt` | 1 | 1 | 0 | 0 | 0 | Supported | IDL/ENVI text spectral tables. [Format reference](formats/row-spectral-table.md) |
| EMSA/MAS MSA | ISO / EMSA | `.msa` | 3 | 3 | 0 | 0 | 0 | Adjacent | Scoped EMSA/MAS spectral layouts and storage modes. [Format reference](formats/msa-iso22029.md) |
| Hamamatsu HPD-TA IMG | Hamamatsu | `.img` | 2 | 2 | 0 | 0 | 0 | Adjacent | Experimental streak-camera layouts with spatial and temporal coordinates. [Format reference](formats/hamamatsu-img.md) |
| MODTRAN albedo | Spectral Sciences / AFRL | `.dat` | 1 | 0 | 1 | 0 | 0 | Sourcing | MODTRAN albedo needs a redistributable reference fixture. |
| ANDI / NetCDF MS | ASTM / vendor-neutral | `.cdf`, `.nc` | 1 | 1 | 0 | 0 | 0 | Adjacent | ANDI chromatography is detected and refused as mass spectrometry. [Format reference](formats/andi-ms.md) |
| mzML / mzMLb | HUPO PSI / MS vendors | `.mzML`, `.mzMLb` | 2 | 1 | 0 | 0 | 1 | Adjacent | Mass-spectrometry XML is detected and refused. Binary mzMLb remains outside scope. [Format reference](formats/mzml.md) |
| fNIRS neuroscience | NIRx / SNIRF ecosystem | `.snirf`, `.nirs`, `.wl1`, `.wl2`, `.hdr` | 5 | 0 | 0 | 0 | 5 | Out of scope | Functional near-infrared neuroimaging is outside the spectroscopy-reader scope. |
| Raman Open Database | Raman Open Database | `.rod` | 1 | 1 | 0 | 0 | 0 | Adjacent | Single-spectrum Raman shift/intensity CIF profile. [Format reference](formats/raman-open-database.md) |

## Request a format

[Request a format for reverse engineering](https://github.com/GBeurier/nirs4all-formats/issues/new?template=01-request-format.yml)
with a shareable original and its companions. A paired vendor export and known
values help qualify the reader. Report a misread file through the
[issue forms](https://github.com/GBeurier/nirs4all-formats/issues/new/choose)
with the result of `nirs4all-formats probe <file>`. The
[contributor guide](https://github.com/GBeurier/nirs4all-formats/blob/main/CONTRIBUTING.md)
describes fixture requirements.
