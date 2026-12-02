# Synthetic hyperspectral cubes

`synthetic/synthetic_aviris.lan`, `synthetic/synthetic_aviris.spc` and
`synthetic/92AV3GT.GIS` are generated independently by
[`scripts/gen_synthetic_aviris_fixture.py`](../../scripts/gen_synthetic_aviris_fixture.py)
under the repository's [dual license](../../LICENSE). No measured scene, reference
wavelengths or ground-truth labels were used. The file names follow the reader's
companion conventions for the supported AVIRIS 92AV3C layout.

The 145 × 145 × 220 scene stores unsigned 16-bit little-endian BIL values
`181*row + 103*band + col`. Band centers are synthetic `400..619 nm`, with
`401` and `402` exchanged to test native non-monotonic order. The `HEAD74` GIS
raster holds labels `(7*row + 3*col) % 17`, including class `0`.

The originals formerly mirrored here came from
[`spectralpython/sample-data`](https://github.com/spectralpython/sample-data),
whose recorded provenance did not establish redistribution terms. The upstream
attribution cites D. Landgrebe, *Multispectral data analysis from a signal theory
perspective*, Purdue, 1998. Those originals and their upstream README are retained
locally under `samples_local/hyperspectral_cubes/indian_pines_erdas/`. The public
fixture replacement only changes the current tree. Git history retains the
previously tracked objects.

The small ENVI scene with CRS, a no-data sentinel and corrupt-band declarations
lives in [`samples/envi_sli/`](../envi_sli/README.md).
