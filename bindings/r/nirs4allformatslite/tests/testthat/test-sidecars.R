test_that("ENVI Standard cube decodes from in-memory sidecars", {
  skip_if_not(
    nirs4allformats_native_available(),
    "nirs4allformats_open_with_sidecars requires the extendr static library."
  )
  primary <- sample_path("samples/envi_sli/cubescope-mini-cube.img")
  hdr <- sample_path("samples/envi_sli/cubescope-mini-cube.hdr")

  bytes <- read_bytes(primary)
  sidecars <- list("cubescope-mini-cube.hdr" = read_bytes(hdr))
  records <- nirs4allformats_open_with_sidecars(
    "cubescope-mini-cube.img",
    bytes,
    sidecars
  )
  expect_true(length(records) > 0)
  expect_equal(records[[1]]$provenance$format, "envi-standard-cube")
})

test_that("cube windows and sparse selection agree across path and sidecars", {
  skip_if_not(nirs4allformats_native_available())
  primary <- sample_path("samples/envi_sli/cubescope-mini-cube.img")
  hdr <- sample_path("samples/envi_sli/cubescope-mini-cube.hdr")
  bytes <- read_bytes(primary)
  sidecars <- list("cubescope-mini-cube.hdr" = read_bytes(hdr))

  from_path <- nirs4allformats_open_records(
    primary, c(2, 3), c(4, 6), single_record = TRUE
  )
  from_bytes <- nirs4allformats_open_with_sidecars(
    basename(primary), bytes, sidecars, c(2, 3), c(4, 6), single_record = TRUE
  )
  expect_length(from_path, 1)
  expect_length(from_bytes, 1)
  signal <- from_path[[1]]$signals[[1]]
  expect_equal(unlist(signal$shape), c(1, 2, 32))
  expect_equal(unlist(signal$dims), c("row", "col", "x"))
  expect_equal(from_path[[1]]$signals, from_bytes[[1]]$signals)
  pixels <- rbind(c(2, 5), c(2, 4), c(2, 5))
  sparse <- nirs4allformats_open_with_sidecars(basename(primary), bytes, sidecars,
                                             pixels = pixels)
  expect_length(sparse, 3)
  expect_equal(sparse[[1]]$signals, sparse[[3]]$signals)
  expect_equal(unlist(sparse[[1]]$signals[[1]]$values), unlist(signal$values)[33:64])
  expect_equal(unlist(sparse[[2]]$signals[[1]]$values), unlist(signal$values)[1:32])

  from_end <- nirs4allformats_open_records(primary, rows = c(47, NA),
                                          cols = c(46, NA), single_record = TRUE)
  expect_equal(unlist(from_end[[1]]$signals[[1]]$shape), c(1, 2, 32))
})

test_that("ERDAS LAN decodes from in-memory sidecars", {
  skip_if_not(
    nirs4allformats_native_available(),
    "nirs4allformats_open_with_sidecars requires the extendr static library."
  )
  primary <- sample_path("samples/hyperspectral_cubes/synthetic/synthetic_aviris.lan")
  spc <- sample_path("samples/hyperspectral_cubes/synthetic/synthetic_aviris.spc")
  gis <- sample_path("samples/hyperspectral_cubes/synthetic/92AV3GT.GIS")

  bytes <- read_bytes(primary)
  sidecars <- list(
    "synthetic_aviris.spc" = read_bytes(spc),
    "92AV3GT.GIS" = read_bytes(gis)
  )
  records <- nirs4allformats_open_with_sidecars("synthetic_aviris.lan", bytes, sidecars)
  expect_equal(length(records), 145L * 145L)
})

test_that("NSAS CN references survive native in-memory decoding", {
  skip_if_not(nirs4allformats_native_available(), "requires the extendr native library")
  primary <- sample_path("samples/foss_nsas_da/references700.da")
  companion <- sample_path("samples/foss_nsas_da/references700.cn")
  records <- nirs4allformats_open_with_sidecars(
    "references700.da", read_bytes(primary),
    list("references700.cn" = read_bytes(companion))
  )
  expect_length(records, 3L)
  expect_equal(records[[1]]$targets$water, 1.25)
  expect_equal(records[[1]]$targets$oil, 0)
  expect_equal(records[[2]]$targets$water, 0)
  expect_equal(records[[2]]$targets$oil, 3.25)
  expect_equal(records[[3]]$targets$water, 2.5)
  expect_equal(records[[1]]$metadata$da_constituent_count, 2)
  expect_equal(records[[1]]$provenance$sources[[2]]$role, "constituent_reference")
})
