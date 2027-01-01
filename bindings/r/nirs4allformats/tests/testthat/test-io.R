test_that("records are loaded through the Rust backend", {
  records <- nirs4allformats_open_records(sample_path("samples/csv_tsv/synthetic_nirs.csv"))

  expect_length(records, 50)
  expect_equal(records[[1]]$provenance$format, "delimited-text")
})

test_that("records preserve a timestamp beyond the exact double range", {
  path <- tempfile(fileext = ".tvf")
  on.exit(unlink(path), add = TRUE)
  writeLines(c(
    '<XmlMain Type="TriVista-File"><Documents><Document>',
    '<xDim Length="2"><Calibration ValueArray="2|900|910" Unit="nm"/></xDim>',
    '<Data><Frame TimeStamp="9007199254740993">1;2</Frame></Data>',
    '</Document></Documents></XmlMain>'
  ), path)
  records <- nirs4allformats_open_records(path)
  expect_identical(records[[1]]$metadata$time_filetime_100ns, "9007199254740993")
  expect_equal(unlist(records[[1]]$signals[[1]]$values), c(1, 2))
  if (nirs4allformats_native_available()) {
    bytes <- read_bytes(path)
    from_bytes <- nirs4allformats_open_bytes(basename(path), bytes)
    from_sidecars <- nirs4allformats_open_with_sidecars(basename(path), bytes, list())
    from_walk <- nirs4allformats_walk_path(path)[[1]]$records
    for (decoded in list(from_bytes, from_sidecars, from_walk)) {
      expect_identical(decoded[[1]]$metadata$time_filetime_100ns, "9007199254740993")
    }
  }
})

test_that("dataset converts to matrix and data.frame", {
  dataset <- nirs4allformats_open_dataset(sample_path("samples/csv_tsv/synthetic_nirs.csv"))

  expect_s3_class(dataset, "nirs4allformats_dataset")
  expect_equal(dim(as.matrix(dataset)), c(50, 200))
  expect_equal(nrow(as.data.frame(dataset)), 50)
  expect_equal(dataset$sample_ids[[1]], "S000")
  expect_equal(names(dataset$targets), "protein")
  expect_equal(dataset$axis_kind, "wavelength")
  expect_equal(length(dataset$provenance), 50)
  expect_equal(dataset$provenance[[1]]$format, "delimited-text")
  expect_true(nzchar(dataset$provenance[[1]]$sources[[1]]$sha256))
})

test_that("flat dataset rejects mixed spectral identities", {
  records <- nirs4allformats_open_records(
    sample_path("samples/csv_tsv/synthetic_nirs.csv"))
  records <- records[1:2]
  dataset_from_records <- get(
    "nirs4allformats_dataset_from_records",
    envir = environment(nirs4allformats_open_records)
  )
  original <- dataset_from_records(records)
  expect_equal(dim(original$x), c(2, 200))
  signal <- names(records[[2]]$signals)[[1]]
  wrong_unit <- records
  wrong_unit[[2]]$signals[[signal]]$axis$unit <- "cm-1"
  expect_error(dataset_from_records(wrong_unit),
               "different axes or units")
  wrong_kind <- records
  wrong_kind[[2]]$signals[[signal]]$axis$kind <- "wavenumber"
  expect_error(dataset_from_records(wrong_kind),
               "different axes or units")
  wrong_type <- records
  wrong_type[[2]]$signals[[signal]]$signal_type <- "reflectance"
  expect_error(dataset_from_records(wrong_type),
               "different signal types")
})

test_that("the default of each sample file is the expected signal", {
  table <- jsonlite::fromJSON(sample_path("tests/fixtures/default_signals.json"))
  default_signal <- get(
    "nirs4allformats_default_signal",
    envir = environment(nirs4allformats_open_dataset)
  )
  defaults <- lapply(names(table), function(path) {
    default_signal(nirs4allformats_open_records(sample_path(path)))
  })
  expect_equal(stats::setNames(defaults, names(table)), table)
})

test_that("the default is the reflectance, not the reference of the instrument", {
  for (path in c("samples/bruker_opus/test_spectra.0",
                 "samples/spectral_evolution/serbinsh_cvars_grape_leaf.sed")) {
    dataset <- nirs4allformats_open_dataset(sample_path(path))
    expect_equal(dataset$signal_type, "reflectance")
  }
})

test_that("probe_path returns candidate readers", {
  probes <- nirs4allformats_probe_path(sample_path("samples/csv_tsv/synthetic_nirs.csv"))
  expect_true(length(probes) >= 1L)
  expect_equal(probes[[1]]$format, "delimited-text")
})

test_that("walk_path returns parsed entries", {
  entries <- nirs4allformats_walk_path(sample_path("samples/asd"))
  expect_true(length(entries) >= 5L)
  for (entry in entries) {
    expect_equal(entry$status, "parsed")
    expect_equal(entry$format, "asd-fieldspec")
  }
})

test_that("both builds decode HDF5 and MATLAB", {
  for (relative in c(
    "samples/hdf5/synthetic_nirs.h5",
    "samples/matlab/synthetic_nirs_v5.mat"
  )) {
    records <- nirs4allformats_open_records(sample_path(relative))
    expect_true(length(records) >= 1L, label = relative)
  }
})

test_that("spectra convert to exchange formats and read back", {
  skip_if_not(nirs4allformats_native_available())
  source <- tempfile(fileext = ".csv")
  writeLines(c("sample_id,protein,1000,1002,1004", "a,12.5,0.5,0.25,0.75"), source)
  out <- tempfile("export")
  dir.create(out)
  report <- nirs4allformats_convert(source, "opus", out, base_name = "set")
  expect_equal(basename(report$files), "set.dx")
  expect_equal(report$format, "jcamp-dx")
  expect_named(report, c("conversions", "files", "format", "losses"), ignore.order = TRUE)
  expect_true("targets_in_comments" %in% vapply(report$losses, `[[`, character(1), "code"))
  records <- nirs4allformats_open_records(report$files)
  expect_equal(unlist(records[[1]]$signals[[1]]$values), c(0.5, 0.25, 0.75))
  expect_error(nirs4allformats_convert(source, "opus", out, base_name = "set"), "already exists")
  expect_error(nirs4allformats_convert(source, "unknown", out), "unknown export target")
  targets <- nirs4allformats_export_targets()
  expect_named(targets, c("formats", "requirements", "software"), ignore.order = TRUE)
  expect_true(length(targets$requirements) > 0L)
  expect_true("galactic-spc" %in% vapply(targets$formats, `[[`, character(1), "format"))
})

test_that("raw reads validate cube options and accept an empty sidecar map", {
  skip_if_not(nirs4allformats_native_available())
  path <- sample_path("samples/csv_tsv/synthetic_nirs.csv")
  bytes <- read_bytes(path)
  name <- basename(path)
  expect_equal(nirs4allformats_open_with_sidecars(name, bytes),
               nirs4allformats_open_bytes(name, bytes))
  expect_error(nirs4allformats_open_records(path, rows = c(0.5, 2)), "rows must contain")
  expect_error(nirs4allformats_open_records(path, cols = c(0, Inf)), "cols must contain")
  expect_error(nirs4allformats_open_records(path, single_record = 1),
               "single_record must be TRUE or FALSE")
  expect_error(nirs4allformats_open_bytes(name, bytes, pixels = matrix(NA, 1, 2)),
               "non-empty two-column matrix")
  expect_error(nirs4allformats_open_bytes(name, bytes, rows = c(0, 1), pixels = matrix(0, 1, 2)),
               "rows/cols cannot be combined")
  expect_error(nirs4allformats_open_bytes(name, bytes, pixels = matrix(0, 1, 2),
                                       single_record = TRUE),
               "sparse pixel mask is incompatible")
  expect_error(nirs4allformats_open_records(path, rows = c(0, 1)),
               "does not support read options")
  expect_error(nirs4allformats_open_bytes(name, bytes, cols = c(0, 1)),
               "does not support read options")
  expect_error(nirs4allformats_open_with_sidecars(name, bytes, single_record = TRUE),
               "does not support read options")
})

test_that("a wide table names both points of a repeated wavelength", {
  ds <- structure(
    list(x = matrix(1:4, 1), wavelengths = c(1000, 1005, 1000, 1005),
         sample_ids = "a", targets = data.frame(row.names = 1)),
    class = "nirs4allformats_dataset"
  )
  df <- as.data.frame(ds)
  expect_equal(names(df)[-1], c("x_1000", "x_1005", "x_1000#1", "x_1005#1"))
  expect_equal(unlist(df[-1], use.names = FALSE), 1:4)
})
