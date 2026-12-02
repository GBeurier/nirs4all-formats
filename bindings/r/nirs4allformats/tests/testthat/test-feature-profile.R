test_that("the complete build decodes Parquet and OpenSpecy", {
  for (relative in c(
    "samples/parquet/synthetic_nirs.parquet",
    "samples/openspecy/synthetic_minilib.rds"
  )) {
    records <- nirs4allformats_open_records(sample_path(relative))
    expect_true(length(records) >= 1L, label = relative)
  }
})
