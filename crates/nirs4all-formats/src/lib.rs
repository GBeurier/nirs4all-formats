//! Public Rust facade for nirs4all-formats.
//!
//! The crate currently exposes the dispatch and probing contract. Full readers
//! are added format-by-format behind this stable surface.

mod multimodal;
#[cfg(feature = "fmt-matlab")]
mod ohpl;
#[cfg(feature = "fmt-raster")]
mod raster_cells;
mod readers;
mod registry;
mod sgspecdb;
mod sidecars;
mod timeseries;
mod walker;
mod writers;
mod xls_cells;
mod xlsx_cells;

/// Input buffer accepted by [parquet_batches].
#[cfg(feature = "fmt-parquet")]
pub use bytes::Bytes as ParquetBytes;
#[cfg(any(feature = "fmt-hdf5", feature = "mat-arrays"))]
pub use hdf5_reader::Hdf5File;
#[cfg(feature = "fmt-parquet")]
pub use parquet::arrow::arrow_reader::ParquetRecordBatchReader;
#[cfg(feature = "fmt-raster")]
pub use raster_cells::{read_cubert_tiff, read_gray8_raster, CubertTiff, Gray8Raster};
#[cfg(feature = "fmt-parquet")]
pub use readers::parquet_batches;
pub use readers::{read_unsb_matrix, UnsbMatrix};
pub use sgspecdb::{read_sgspecdb, SgSpectrum};

pub use multimodal::{
    decode_multimodal_bytes, multimodal_reader_catalog, DecodedMultimodal, MULTIMODAL_OPERATION,
};

pub use nirs4all_formats_core::xlsx_cells::{
    DecodedCell, DecodedSheet, DecodedWorkbook, XlsxCellOrigin, XlsxCellValue, XlsxDateKind,
    XlsxDecodeError, XlsxDecodeLimits, XlsxDecodeUsage, XlsxUsedExtent, XLSX_CELLS_OPERATION,
    XLSX_CELLS_VERSION,
};
pub use nirs4all_formats_core::{
    default_signal, default_signal_of, ArrayFile, ArrayFormat, ArrayNumbers, ArrayValues, AxisKind,
    AxisOrder, Confidence, Error, FileArray, FormatProbe, NumberKind, Provenance, RecordOutline,
    Result, SidecarResolver, SignalOutline, SignalType, SourceFile, SpectralArray, SpectralAxis,
    SpectralRecord, RECORD_SCHEMA_VERSION,
};
#[cfg(feature = "fmt-matlab")]
pub use ohpl::{read_ohpl_workspace, OhplBlock};
#[cfg(any(feature = "fmt-hdf5", feature = "mat-arrays"))]
pub use readers::open_hdf5_bytes;
#[cfg(feature = "mat-arrays")]
pub use readers::read_pinned_mat5;
pub use readers::{
    open_envi_scene, read_arrays, read_envi_calibration, EnviByteOrder, EnviCalibration,
    EnviInterleave, EnviLayoutExpectation, EnviScene, EnviSceneOptions,
};
#[cfg(feature = "fmt-matlab")]
pub use readers::{read_fertigation_dso, read_mat5_struct_fields, Mat5Field, Mat5StructFields};
pub use registry::{
    builtin_probes, open_bytes, open_bytes_with_options, open_path, open_path_with_options,
    open_with_sidecars, open_with_sidecars_and_options, probe_bytes, probe_path, reader_catalog,
    sidecar_requirements, CubeMask, CubeSelection, CubeWindow, ReadOptions, Reader,
    ReaderCatalogEntry, SidecarRequirement,
};
pub use sidecars::{FsSidecars, InMemorySidecars, NoSidecars};
pub use timeseries::{read_timeseries, TimeSeries, TimeSeriesObservation};
pub use walker::{walk_path, WalkEntry, WalkOptions, WalkOutcome, WalkStats};
pub use writers::{
    export_targets, plan_conversion, software_catalog, target_requirements, write_records,
    writer_catalog, writer_requirements, AppliedConversion, ConversionPlan, EvenAxis, Grid,
    OtherGrids, PlanChoice, PlanOptions, PlanQuestion, PlanRefusal, PlanStatus, PlanStep,
    PlannedSignal, SignalCandidate, SoftwareProfile, TargetRequirements, WriteError, WriteLoss,
    WriteOptions, WriteOutput, WriterCatalogEntry, WriterMaturity, WrittenFile, CONVERSIONS_KEY,
};
pub use xls_cells::{read_xls_sheets, XlsCell, XlsSheet};
pub use xlsx_cells::{decode_xlsx_cells, visit_xlsx_cells, visit_xlsx_cells_with_fill, XlsxFill};
