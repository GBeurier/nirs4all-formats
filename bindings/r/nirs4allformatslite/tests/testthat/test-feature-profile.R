test_that("the lite build reports the complete package for Parquet", {
  path <- sample_path("samples/parquet/synthetic_nirs.parquet")
  expect_error(nirs4allformats_open_records(path), "not available in this build")
  expect_error(nirs4allformats_open_records(path), "nirs4allformats")
})

test_that("the lite build excludes OpenSpecy", {
  path <- sample_path("samples/openspecy/synthetic_minilib.rds")
  expect_error(nirs4allformats_open_records(path), "unsupported format")
})
