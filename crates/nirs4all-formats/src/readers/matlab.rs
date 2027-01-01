use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use flate2::read::ZlibDecoder;
use hdf5_reader::{Dataset, Hdf5File};
use matfile::{Array, MatFile, NumericData};
use nirs4all_formats_core::{
    AxisKind, Confidence, Error, FormatProbe, Result, SidecarResolver, SignalType, SourceFile,
    SpectralArray, SpectralAxis, SpectralRecord,
};
use rds2rust::{DataFrameData, ParseConfig, RObject, VectorData};
use serde_json::{json, Value};

use crate::readers::hdf5_helpers::{hdf5_start, open_hdf5};
use crate::readers::mat5::{
    dims_product, each_mat5_matrix, mat5_ascii, mat5_char_rows, mat5_chars, mat5_content, mat5_i32,
    mat5_numeric_values, read_mat5_dims, read_mat5_flags, read_mat5_name, read_mat5_subelement,
    Mat5DataType, Mat5Endian, MAT5_COMPLEX,
};
use crate::readers::matlab_arrays::read_hdf5_numeric_vec;
use crate::readers::util::{provenance, single_signal_record, IntoF64, SingleSignalSpec};
use crate::registry::{ReadOptions, SidecarRequirement};
use crate::sidecars::FsSidecars;
use crate::Reader;

const XZ_MAGIC: &[u8] = b"\xfd7zXZ\0";
const RDATA_XDR_MAGIC: &[u8] = b"RDX3\n";

pub struct MatlabReader;

impl Reader for MatlabReader {
    fn name(&self) -> &'static str {
        "nirs4all_formats::readers::matlab"
    }

    fn sniff(&self, head: &[u8], path: &Path) -> Option<FormatProbe> {
        let ext = path
            .extension()
            .and_then(|value| value.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if matches!(ext.as_str(), "rdata" | "rda") {
            if head.starts_with(XZ_MAGIC) {
                return Some(FormatProbe::new(
                    "rdata-rdx3-xz",
                    self.name(),
                    Confidence::Likely,
                    "R workspace extension with XZ compression detected; supported datasets will be validated on read",
                ));
            }
            if head.starts_with(RDATA_XDR_MAGIC) {
                return Some(FormatProbe::new(
                    "rdata-rdx3",
                    self.name(),
                    Confidence::Definite,
                    "R workspace RDX3 stream detected; supported datasets will be validated on read",
                ));
            }
            return None;
        }
        if ext != "mat" {
            return None;
        }
        if hdf5_start(head).is_some() || head.starts_with(b"MATLAB 7.3 MAT-file") {
            return Some(FormatProbe::new(
                "matlab-v73-hdf5",
                self.name(),
                Confidence::Likely,
                "MATLAB v7.3 HDF5 container detected; NIRS schema will be validated on read",
            ));
        }
        if head.starts_with(b"MATLAB 5.0 MAT-file") {
            return Some(FormatProbe::new(
                "matlab-v5",
                self.name(),
                Confidence::Definite,
                "MATLAB v5 MAT-file detected; NIRS schema will be validated on read",
            ));
        }
        None
    }

    fn sidecar_requirements(&self, name: &Path, bytes: &[u8]) -> Vec<SidecarRequirement> {
        let ext = name
            .extension()
            .and_then(|value| value.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if ext != "mat" || hdf5_start(bytes).is_some() {
            return vec![];
        }
        let Ok(mat) = Mat5Document::parse(bytes) else {
            return vec![];
        };
        let Some(cube) = mat
            .values
            .get("indian_pines_corrected")
            .and_then(Mat5Value::as_numeric)
        else {
            return vec![];
        };
        if cube.dims.as_slice() != [145, 145, 200] {
            return vec![];
        }
        vec![SidecarRequirement::new(
            "matlab-indian-pines-cube",
            self.name(),
            "target_sidecar",
            "indian_pines_gt.mat",
            false,
            "Indian Pines corrected cube can use its ground-truth MAT sidecar",
        )]
    }

    fn read_path(&self, path: &Path) -> Result<Vec<SpectralRecord>> {
        let base = path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        let sidecars: Arc<dyn SidecarResolver> = Arc::new(FsSidecars::new(base));
        let bytes = std::fs::read(path).map_err(|source| Error::Io {
            path: path.to_path_buf(),
            source,
        })?;
        read_inner(self.name(), path, &bytes, &sidecars)
    }

    fn read_bytes_with_sidecars(
        &self,
        name: &Path,
        bytes: &[u8],
        sidecars: &Arc<dyn SidecarResolver>,
        options: &ReadOptions,
    ) -> Result<Vec<SpectralRecord>> {
        options.require_default(self.name())?;
        read_inner(self.name(), name, bytes, sidecars)
    }
}

fn read_inner(
    reader_name: &'static str,
    name: &Path,
    bytes: &[u8],
    sidecars: &Arc<dyn SidecarResolver>,
) -> Result<Vec<SpectralRecord>> {
    let source = SourceFile::from_bytes(name, bytes, "primary");
    let ext = name
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if matches!(ext.as_str(), "rdata" | "rda") {
        read_rdata(bytes, source, reader_name)
    } else if hdf5_start(bytes).is_some() {
        read_matlab_v73(bytes, source, reader_name, sidecars)
    } else {
        read_matlab_v5(name, bytes, source, reader_name, sidecars)
    }
}

fn read_rdata(bytes: &[u8], source: SourceFile, reader: &str) -> Result<Vec<SpectralRecord>> {
    let (decompressed, container) = if bytes.starts_with(XZ_MAGIC) {
        // Pure-Rust XZ decode (lzma-rs) so the MATLAB/RData reader works in the
        // wasm32 build, where the C liblzma binding (`xz2`) cannot compile.
        let mut out = Vec::new();
        lzma_rs::xz_decompress(&mut std::io::Cursor::new(bytes), &mut out)
            .map_err(|error| Error::InvalidRecord(format!("RData XZ decode error: {error}")))?;
        (out, "rdata_rdx3_xz")
    } else {
        (bytes.to_vec(), "rdata_rdx3")
    };

    let payload = if decompressed.starts_with(RDATA_XDR_MAGIC) {
        &decompressed[RDATA_XDR_MAGIC.len()..]
    } else if decompressed.starts_with(b"X\n") {
        decompressed.as_slice()
    } else {
        return Err(Error::InvalidRecord(
            "RData file is not an RDX3/XDR workspace stream".to_string(),
        ));
    };
    let object = rds2rust::read_rds_with_config(payload, ParseConfig::large_data())
        .map_err(|error| Error::InvalidRecord(format!("RData parse error: {error}")))?
        .object
        .into_concrete_deep();

    if let Some(records) = records_from_prospectr_nirsoil(&object, reader, source, container)? {
        return Ok(records);
    }

    Err(Error::InvalidRecord(
        "RData file contains no supported NIRS dataset".to_string(),
    ))
}

fn records_from_prospectr_nirsoil(
    object: &RObject,
    reader: &str,
    source: SourceFile,
    container: &str,
) -> Result<Option<Vec<SpectralRecord>>> {
    let Some(nirsoil) = rdata_binding(object, "NIRsoil") else {
        return Ok(None);
    };
    let RObject::DataFrame(df) = nirsoil else {
        return Err(Error::InvalidRecord(
            "prospectr NIRsoil binding is not an R data.frame".to_string(),
        ));
    };

    let nt = rdata_real_column(df, "Nt")?;
    let ciso = rdata_real_column(df, "Ciso")?;
    let cec = rdata_real_column(df, "CEC")?;
    let train = rdata_real_column(df, "train")?;
    let (spc, sample_count, band_count, axis) = rdata_real_matrix_column(df, "spc")?;

    if sample_count != 825 || band_count != 700 {
        return Err(Error::InvalidRecord(
            "prospectr NIRsoil spc matrix has unexpected dimensions".to_string(),
        ));
    }
    for (name, column) in [("Nt", nt), ("Ciso", ciso), ("CEC", cec), ("train", train)] {
        if column.len() != sample_count {
            return Err(Error::InvalidRecord(format!(
                "prospectr NIRsoil {name} length does not match spc rows"
            )));
        }
    }

    let mut records = Vec::with_capacity(sample_count);
    for sample_index in 0..sample_count {
        let mut targets = BTreeMap::new();
        targets.insert("Nt".to_string(), finite_json_or_null(nt[sample_index]));
        targets.insert("Ciso".to_string(), finite_json_or_null(ciso[sample_index]));
        targets.insert("CEC".to_string(), finite_json_or_null(cec[sample_index]));

        let is_train = train[sample_index].is_finite() && train[sample_index] != 0.0;
        let mut metadata = BTreeMap::new();
        metadata.insert("container".to_string(), json!(container));
        metadata.insert("dataset".to_string(), json!("prospectr_NIRsoil"));
        metadata.insert("sample_index".to_string(), json!(sample_index));
        metadata.insert("train".to_string(), json!(is_train));
        metadata.insert(
            "split".to_string(),
            json!(if is_train { "train" } else { "test" }),
        );

        records.push(single_signal_record(
            "rdata-prospectr-nirsoil",
            reader,
            source.clone(),
            SingleSignalSpec {
                axis_values: axis.clone(),
                axis_unit: "nm".to_string(),
                axis_kind: AxisKind::Wavelength,
                values: rdata_matrix_row(spc, sample_count, band_count, sample_index),
                signal_name: "absorbance".to_string(),
                signal_type: SignalType::Absorbance,
                signal_unit: None,
                role: "absorbance".to_string(),
            },
            targets,
            metadata,
            Vec::new(),
        )?);
    }

    Ok(Some(records))
}

fn rdata_binding<'a>(object: &'a RObject, name: &str) -> Option<&'a RObject> {
    match object {
        RObject::Pairlist(elements) => elements
            .iter()
            .find(|element| element.tag.as_deref() == Some(name))
            .map(|element| &element.value),
        _ => None,
    }
}

fn rdata_real_column<'a>(df: &'a DataFrameData, name: &str) -> Result<&'a [f64]> {
    let column = df.columns.get(name).ok_or_else(|| {
        Error::InvalidRecord(format!("prospectr NIRsoil data.frame has no {name} column"))
    })?;
    match column {
        RObject::Real(VectorData::Owned(values)) => Ok(values),
        other => Err(Error::InvalidRecord(format!(
            "prospectr NIRsoil {name} column is {}, not a numeric vector",
            other.variant_name()
        ))),
    }
}

fn rdata_real_matrix_column<'a>(
    df: &'a DataFrameData,
    name: &str,
) -> Result<(&'a [f64], usize, usize, Vec<f64>)> {
    let column = df.columns.get(name).ok_or_else(|| {
        Error::InvalidRecord(format!("prospectr NIRsoil data.frame has no {name} matrix"))
    })?;
    let RObject::WithAttributes { object, attributes } = column else {
        return Err(Error::InvalidRecord(format!(
            "prospectr NIRsoil {name} column is not an attributed matrix"
        )));
    };
    let values = match object.as_ref() {
        RObject::Real(VectorData::Owned(values)) => values.as_slice(),
        other => {
            return Err(Error::InvalidRecord(format!(
                "prospectr NIRsoil {name} matrix payload is {}, not numeric",
                other.variant_name()
            )))
        }
    };
    let dim = match attributes.get("dim") {
        Some(RObject::Integer(VectorData::Owned(dim))) if dim.len() == 2 => dim,
        _ => {
            return Err(Error::InvalidRecord(format!(
                "prospectr NIRsoil {name} matrix has no 2-D dim attribute"
            )))
        }
    };
    let rows = usize::try_from(dim[0]).map_err(|_| {
        Error::InvalidRecord(format!("prospectr NIRsoil {name} row count is negative"))
    })?;
    let cols = usize::try_from(dim[1]).map_err(|_| {
        Error::InvalidRecord(format!("prospectr NIRsoil {name} column count is negative"))
    })?;
    if values.len() != rows * cols {
        return Err(Error::InvalidRecord(format!(
            "prospectr NIRsoil {name} matrix payload length does not match dimensions"
        )));
    }
    let axis = rdata_matrix_axis(attributes.get("dimnames"), cols, name)?;
    Ok((values, rows, cols, axis))
}

fn rdata_matrix_axis(
    dimnames: Option<&RObject>,
    expected_len: usize,
    context: &str,
) -> Result<Vec<f64>> {
    let Some(RObject::List(dimnames)) = dimnames else {
        return Err(Error::InvalidRecord(format!(
            "prospectr NIRsoil {context} matrix has no dimnames axis"
        )));
    };
    let Some(RObject::Character(VectorData::Owned(columns))) = dimnames.get(1) else {
        return Err(Error::InvalidRecord(format!(
            "prospectr NIRsoil {context} matrix has no column dimnames axis"
        )));
    };
    if columns.len() != expected_len {
        return Err(Error::InvalidRecord(format!(
            "prospectr NIRsoil {context} column dimnames length does not match dimensions"
        )));
    }
    columns
        .iter()
        .map(|value| {
            let value = value.as_ref().ok_or_else(|| {
                Error::InvalidRecord(format!(
                    "prospectr NIRsoil {context} wavelength label is missing"
                ))
            })?;
            value.parse::<f64>().map_err(|error| {
                Error::InvalidRecord(format!(
                    "prospectr NIRsoil wavelength label {value:?} is not numeric: {error}"
                ))
            })
        })
        .collect()
}

fn rdata_matrix_row(values: &[f64], rows: usize, cols: usize, row: usize) -> Vec<f64> {
    (0..cols).map(|col| values[row + col * rows]).collect()
}

fn finite_json_or_null(value: f64) -> Value {
    if value.is_finite() {
        json!(value)
    } else {
        Value::Null
    }
}

fn read_matlab_v5(
    path: &Path,
    bytes: &[u8],
    source: SourceFile,
    reader: &str,
    sidecars: &Arc<dyn SidecarResolver>,
) -> Result<Vec<SpectralRecord>> {
    match read_matlab_v5_simple(bytes, source.clone(), reader) {
        Ok(records) => Ok(records),
        Err(_) => read_matlab_v5_structured(path, bytes, source, reader, sidecars),
    }
}

fn read_matlab_v5_simple(
    bytes: &[u8],
    source: SourceFile,
    reader: &str,
) -> Result<Vec<SpectralRecord>> {
    let mat = MatFile::parse(bytes)
        .map_err(|error| Error::InvalidRecord(format!("MATLAB v5 parse error: {error}")))?;
    let x = mat
        .find_by_name("X")
        .ok_or_else(|| Error::InvalidRecord("MATLAB MAT file contains no X matrix".to_string()))?;
    let axis = find_v5_array(&mat, &["wavelengths", "wavelength", "wavelength_nm", "x"])
        .ok_or_else(|| {
            Error::InvalidRecord("MATLAB MAT file contains no wavelength axis".to_string())
        })?;
    let target = mat.find_by_name("y");

    let shape = matrix_shape(x, "X")?;
    let axis_values = real_values(axis, axis.name())?;
    let target_values = target
        .map(|array| real_values(array, array.name()))
        .transpose()?;
    let layout = infer_layout(
        shape,
        axis_values.len(),
        target_values.as_ref().map(Vec::len),
    )?;
    let matrix = real_values(x, "X")?;
    validate_matrix_len(&matrix, layout)?;

    records_from_matrix(
        "matlab-mat-v5",
        reader,
        source,
        MatrixRecords {
            matrix,
            layout,
            axis_values,
            target_name: target.map(|array| array.name().to_string()),
            target_values,
            metadata: base_metadata("matlab_v5", "X", axis.name()),
        },
    )
}

fn read_matlab_v73(
    bytes: &[u8],
    source: SourceFile,
    reader: &str,
    sidecars: &Arc<dyn SidecarResolver>,
) -> Result<Vec<SpectralRecord>> {
    let file = open_hdf5(bytes, sidecars.clone(), "MATLAB v7.3 HDF5 open error")?;
    let x = file
        .dataset("/X")
        .map_err(|_| Error::InvalidRecord("MATLAB v7.3 file contains no /X dataset".to_string()))?;
    let axis = find_hdf5_axis(&file)?;
    let target = file.dataset("/y").ok();

    let shape = hdf5_matrix_shape(&x, "X")?;
    let axis_values = read_hdf5_numeric_vec(&axis, axis.name())?;
    let target_values = target
        .as_ref()
        .map(|dataset| read_hdf5_numeric_vec(dataset, dataset.name()))
        .transpose()?;
    let layout = infer_layout(
        shape,
        axis_values.len(),
        target_values.as_ref().map(Vec::len),
    )?;
    let matrix = read_hdf5_numeric_vec(&x, "X")?;
    validate_matrix_len(&matrix, layout)?;

    records_from_matrix(
        "matlab-mat-v73",
        reader,
        source,
        MatrixRecords {
            matrix,
            layout,
            axis_values,
            target_name: target.map(|dataset| dataset.name().trim_start_matches('/').to_string()),
            target_values,
            metadata: base_metadata("matlab_v73_hdf5", "X", axis.name()),
        },
    )
}

fn read_matlab_v5_structured(
    path: &Path,
    bytes: &[u8],
    source: SourceFile,
    reader: &str,
    sidecars: &Arc<dyn SidecarResolver>,
) -> Result<Vec<SpectralRecord>> {
    let mat = Mat5Document::parse(bytes)?;
    records_from_structured(&mat, path, source, reader, sidecars).map_err(|error| {
        let inexact = mat.values.values().find_map(|value| match value {
            Mat5Value::Inexact { name, error, .. } => Some((name, error)),
            _ => None,
        });
        match inexact {
            Some((name, reason)) => {
                Error::InvalidRecord(format!("{error}; variable {name} is not read: {reason}"))
            }
            None => error,
        }
    })
}

fn records_from_structured(
    mat: &Mat5Document,
    path: &Path,
    source: SourceFile,
    reader: &str,
    sidecars: &Arc<dyn SidecarResolver>,
) -> Result<Vec<SpectralRecord>> {
    if let Some(records) = records_from_unscrambler_export(mat, reader, source.clone())? {
        return Ok(records);
    }

    if let Some(records) = records_from_eigenvector_corn(mat, reader, source.clone())? {
        return Ok(records);
    }
    if let Some(records) = records_from_nir_shootout(mat, reader, source.clone())? {
        return Ok(records);
    }
    if let Some(records) = records_from_eigenvector_cgl(mat, reader, source.clone())? {
        return Ok(records);
    }
    if let Some(records) = records_from_spectrochempy_dso(mat, reader, source.clone())? {
        return Ok(records);
    }
    if let Some(records) = records_from_als2004(mat, reader, source.clone())? {
        return Ok(records);
    }
    if let Some(records) = records_from_indian_pines(mat, reader, source, path, sidecars)? {
        return Ok(records);
    }

    Err(Error::InvalidRecord(
        "MATLAB MAT file contains no supported structured NIRS dataset".to_string(),
    ))
}

fn records_from_unscrambler_export(
    mat: &Mat5Document,
    reader: &str,
    source: SourceFile,
) -> Result<Option<Vec<SpectralRecord>>> {
    use super::labelled_matrix::{self, LabelledMatrix};
    let Some(labels) = mat.values.get("VarLabels0") else {
        return Ok(None);
    };
    let char_rows = |value: &Mat5Value| -> Result<Vec<String>> {
        match value {
            // Alignment spaces are no part of an export label: " *" marks a signal column.
            Mat5Value::Char { rows, .. } => Ok(rows
                .iter()
                .map(|row| row.trim_matches(['\0', ' ']).to_string())
                .collect()),
            _ => Err(Error::InvalidRecord(
                "Unscrambler MAT labels must be character matrices".into(),
            )),
        }
    };
    let labels = char_rows(labels)?;
    let objects = char_rows(mat.require("ObjLabels")?)?;
    let candidates: Vec<_> = mat
        .values
        .values()
        .filter_map(Mat5Value::as_numeric)
        .filter(|m| m.dims.len() == 2 && m.rows() == objects.len() && m.cols() == labels.len())
        .collect();
    let inexact = mat.values.values().any(|value| {
        matches!(value, Mat5Value::Inexact { dims, .. } if dims[..] == [objects.len(), labels.len()])
    });
    if candidates.len() != 1 || inexact {
        return Err(Error::InvalidRecord(
            "Unscrambler MAT export must contain exactly one matrix matching ObjLabels/VarLabels0"
                .into(),
        ));
    }
    let matrix = candidates[0];
    let metadata = BTreeMap::from([
        ("container".into(), json!("matlab_v5")),
        ("schema".into(), json!("unscrambler_labelled_export")),
    ]);
    labelled_matrix::records(
        LabelledMatrix {
            name: matrix.name.clone(),
            rows: matrix.rows(),
            labels,
            objects,
            values: matrix.values.clone(),
            groups: vec![],
            metadata,
        },
        "matlab-unscrambler-export",
        reader,
        source,
    )
    .map(Some)
}

fn records_from_eigenvector_corn(
    mat: &Mat5Document,
    reader: &str,
    source: SourceFile,
) -> Result<Option<Vec<SpectralRecord>>> {
    if !["m5spec", "mp5spec", "mp6spec", "propvals"]
        .iter()
        .all(|name| mat.values.contains_key(*name))
    {
        return Ok(None);
    }

    let spectra = ["m5spec", "mp5spec", "mp6spec"]
        .into_iter()
        .map(|name| {
            let value = mat.require(name)?;
            let data = require_numeric_field(value, "data", name)?;
            let axis = axis_from_dso(value, data.cols(), name)?;
            Ok((name.to_string(), data, axis))
        })
        .collect::<Result<Vec<_>>>()?;
    let target = require_numeric_field(mat.require("propvals")?, "data", "propvals")?;
    let sample_count = spectra[0].1.rows();
    if target.rows() != sample_count || target.cols() != 4 {
        return Err(Error::InvalidRecord(
            "Eigenvector Corn property matrix has unexpected dimensions".to_string(),
        ));
    }
    for (name, data, axis) in &spectra {
        if data.rows() != sample_count || data.cols() != axis.len() {
            return Err(Error::InvalidRecord(format!(
                "Eigenvector Corn {name} data dimensions do not match axis"
            )));
        }
    }

    let target_names = ["moisture", "oil", "protein", "starch"];
    let mut records = Vec::with_capacity(sample_count);
    for sample_index in 0..sample_count {
        let mut signals = BTreeMap::new();
        for (name, data, axis_values) in &spectra {
            signals.insert(
                name.clone(),
                spectral_array(
                    axis_values.clone(),
                    "nm",
                    AxisKind::Wavelength,
                    mat5_row(data, sample_index),
                    SignalType::Absorbance,
                    name,
                )?,
            );
        }
        let targets = targets_from_mat5_row(target, sample_index, &target_names);
        let mut metadata = BTreeMap::new();
        metadata.insert("container".to_string(), json!("matlab_v5_dso"));
        metadata.insert("dataset".to_string(), json!("eigenvector_corn"));
        metadata.insert("sample_index".to_string(), json!(sample_index));
        records.push(record_from_parts(
            "matlab-eigenvector-corn",
            reader,
            source.clone(),
            signals,
            SignalType::Absorbance,
            targets,
            metadata,
        )?);
    }
    Ok(Some(records))
}

fn records_from_nir_shootout(
    mat: &Mat5Document,
    reader: &str,
    source: SourceFile,
) -> Result<Option<Vec<SpectralRecord>>> {
    if !["calibrate_1", "calibrate_2", "calibrate_Y"]
        .iter()
        .all(|name| mat.values.contains_key(*name))
    {
        return Ok(None);
    }

    let target_names = ["weight", "hardness", "assay"];
    let mut records = Vec::new();
    for split in ["calibrate", "test", "validate"] {
        let first_name = format!("{split}_1");
        let second_name = format!("{split}_2");
        let target_name = format!("{split}_Y");
        let first = mat.require(&first_name)?;
        let second = mat.require(&second_name)?;
        let first_data = require_numeric_field(first, "data", &first_name)?;
        let second_data = require_numeric_field(second, "data", &second_name)?;
        let targets = require_numeric_field(mat.require(&target_name)?, "data", &target_name)?;
        let first_axis = axis_from_dso(first, first_data.cols(), &first_name)?;
        let second_axis = axis_from_dso(second, second_data.cols(), &second_name)?;
        let sample_count = first_data.rows();
        if second_data.rows() != sample_count
            || second_data.cols() != first_data.cols()
            || targets.rows() != sample_count
            || targets.cols() != target_names.len()
        {
            return Err(Error::InvalidRecord(format!(
                "Eigenvector NIR Shootout split {split} dimensions are inconsistent"
            )));
        }

        for sample_index in 0..sample_count {
            let mut signals = BTreeMap::new();
            signals.insert(
                "instrument_1".to_string(),
                spectral_array(
                    first_axis.clone(),
                    "nm",
                    AxisKind::Wavelength,
                    mat5_row(first_data, sample_index),
                    SignalType::Absorbance,
                    "instrument_1",
                )?,
            );
            signals.insert(
                "instrument_2".to_string(),
                spectral_array(
                    second_axis.clone(),
                    "nm",
                    AxisKind::Wavelength,
                    mat5_row(second_data, sample_index),
                    SignalType::Absorbance,
                    "instrument_2",
                )?,
            );
            let mut metadata = BTreeMap::new();
            metadata.insert("container".to_string(), json!("matlab_v5_dso"));
            metadata.insert(
                "dataset".to_string(),
                json!("eigenvector_nir_shootout_2002"),
            );
            metadata.insert("split".to_string(), json!(split));
            metadata.insert("sample_index".to_string(), json!(sample_index));
            records.push(record_from_parts(
                "matlab-eigenvector-nir-shootout",
                reader,
                source.clone(),
                signals,
                SignalType::Absorbance,
                targets_from_mat5_row(targets, sample_index, &target_names),
                metadata,
            )?);
        }
    }
    Ok(Some(records))
}

fn records_from_eigenvector_cgl(
    mat: &Mat5Document,
    reader: &str,
    source: SourceFile,
) -> Result<Option<Vec<SpectralRecord>>> {
    let names = ["Spectra", "PropVals", "Xcal", "Xtest", "Ycal", "Ytest"];
    if !names.iter().all(|name| mat.values.contains_key(*name)) {
        return Ok(None);
    }

    let invalid = |message: &str| Error::InvalidRecord(format!("Eigenvector CGL: {message}"));
    let spectra = mat.require("Spectra")?;
    let properties = mat.require("PropVals")?;
    let x = require_numeric_field(spectra, "data", "Spectra")?;
    let y = require_numeric_field(properties, "data", "PropVals")?;
    let targets = [
        "Casein_wt_pct",
        "Glucose_wt_pct",
        "Lactate_wt_pct",
        "Moisture_wt_pct",
    ];
    if x.dims.len() != 2 || y.dims.len() != 2 || x.rows() != y.rows() || y.cols() != targets.len() {
        return Err(invalid(
            "spectra and properties have inconsistent dimensions",
        ));
    }
    let axis = axis_from_dso(spectra, x.cols(), "Spectra")?;
    let sample_numbers = axis_from_dso(properties, x.rows(), "PropVals")?;
    let sample_rows: BTreeMap<_, _> = sample_numbers
        .iter()
        .enumerate()
        .map(|(row, &number)| (number.to_bits(), row))
        .collect();
    if sample_rows.len() != x.rows()
        || sample_numbers.iter().any(|&number| {
            !number.is_finite() || number < 1.0 || number.fract() != 0.0 || number > u32::MAX as f64
        })
    {
        return Err(invalid("PropVals has invalid or duplicate sample numbers"));
    }

    let mut splits = vec![None; x.rows()];
    for (x_name, y_name, split) in [("Xcal", "Ycal", "calibration"), ("Xtest", "Ytest", "test")] {
        let x_block = mat.require(x_name)?;
        let y_block = mat.require(y_name)?;
        let split_x = require_numeric_field(x_block, "data", x_name)?;
        let split_y = require_numeric_field(y_block, "data", y_name)?;
        if split_x.dims.len() != 2
            || split_y.dims.len() != 2
            || split_x.rows() != split_y.rows()
            || split_y.cols() != targets.len()
            || axis_from_dso(x_block, split_x.cols(), x_name)? != axis
        {
            return Err(invalid(
                "split matrices have inconsistent dimensions or wavelength axes",
            ));
        }
        for (split_row, number) in axis_from_dso(y_block, split_y.rows(), y_name)?
            .into_iter()
            .enumerate()
        {
            let &row = sample_rows
                .get(&number.to_bits())
                .ok_or_else(|| invalid("an original split refers to an unknown sample number"))?;
            if splits[row].replace(split).is_some() {
                return Err(invalid("a sample is repeated in the declared splits"));
            }
            if !same_mat5_row(x, row, split_x, split_row)
                || !same_mat5_row(y, row, split_y, split_row)
            {
                return Err(invalid("split values disagree with the complete matrices"));
            }
        }
    }

    sample_numbers
        .into_iter()
        .zip(splits)
        .enumerate()
        .map(|(row, (number, split))| {
            let split =
                split.ok_or_else(|| invalid("a sample is absent from both declared splits"))?;
            let signal = spectral_array(
                axis.clone(),
                "nm",
                AxisKind::Wavelength,
                mat5_row(x, row),
                SignalType::Unknown,
                "spectra",
            )?;
            record_from_parts(
                "matlab-eigenvector-cgl",
                reader,
                source.clone(),
                BTreeMap::from([("spectra".to_string(), signal)]),
                SignalType::Unknown,
                targets_from_mat5_row(y, row, &targets),
                BTreeMap::from([
                    ("container".to_string(), json!("matlab_v5_dso")),
                    ("dataset".to_string(), json!("eigenvector_cgl")),
                    ("sample_id".to_string(), json!(number as u32)),
                    ("source_split".to_string(), json!(split)),
                ]),
            )
        })
        .collect::<Result<Vec<_>>>()
        .map(Some)
}

fn same_mat5_row(
    left: &Mat5Numeric,
    left_row: usize,
    right: &Mat5Numeric,
    right_row: usize,
) -> bool {
    (0..left.cols()).all(|column| {
        let a = left.values[left_row + column * left.rows()];
        let b = right.values[right_row + column * right.rows()];
        a == b || (a.is_nan() && b.is_nan())
    })
}

fn records_from_spectrochempy_dso(
    mat: &Mat5Document,
    reader: &str,
    source: SourceFile,
) -> Result<Option<Vec<SpectralRecord>>> {
    let Some(value) = mat.values.get("X") else {
        return Ok(None);
    };
    let data = match numeric_field(value, "data") {
        Some(data) if data.rows() == 20 && data.cols() == 426 => data,
        _ => return Ok(None),
    };
    let axis = axis_from_dso(value, data.cols(), "X")?;
    let pressure = axis_from_dso(value, data.rows(), "X").ok();
    let dso_name = text_field(value, "name");

    let mut records = Vec::with_capacity(data.rows());
    for sample_index in 0..data.rows() {
        let mut metadata = BTreeMap::new();
        metadata.insert("container".to_string(), json!("matlab_v5_dso"));
        metadata.insert("dataset".to_string(), json!("spectrochempy_dso"));
        metadata.insert("sample_index".to_string(), json!(sample_index));
        if let Some(name) = &dso_name {
            metadata.insert("dso_name".to_string(), json!(name));
        }
        if let Some(values) = &pressure {
            metadata.insert("pressure_bar".to_string(), json!(values[sample_index]));
        }
        records.push(single_signal_record(
            "matlab-spectrochempy-dso",
            reader,
            source.clone(),
            SingleSignalSpec {
                axis_values: axis.clone(),
                axis_unit: "cm-1".to_string(),
                axis_kind: AxisKind::Wavenumber,
                values: mat5_row(data, sample_index),
                signal_name: "absorbance".to_string(),
                signal_type: SignalType::Absorbance,
                signal_unit: None,
                role: "absorbance".to_string(),
            },
            BTreeMap::new(),
            metadata,
            Vec::new(),
        )?);
    }
    Ok(Some(records))
}

fn records_from_als2004(
    mat: &Mat5Document,
    reader: &str,
    source: SourceFile,
) -> Result<Option<Vec<SpectralRecord>>> {
    let (Some(matrix), Some(targets)) = (
        mat.values.get("MATRIX").and_then(Mat5Value::as_numeric),
        mat.values.get("cpure").and_then(Mat5Value::as_numeric),
    ) else {
        return Ok(None);
    };
    if matrix.rows() != 204 || matrix.cols() != 96 || targets.rows() != 204 || targets.cols() != 4 {
        return Ok(None);
    }

    let axis = (1..=matrix.cols())
        .map(|value| value as f64)
        .collect::<Vec<_>>();
    let target_names = ["component_1", "component_2", "component_3", "component_4"];
    let mut records = Vec::with_capacity(matrix.rows());
    for sample_index in 0..matrix.rows() {
        let mut metadata = BTreeMap::new();
        metadata.insert("container".to_string(), json!("matlab_v5_matrix"));
        metadata.insert("dataset".to_string(), json!("spectrochempy_als2004"));
        metadata.insert("sample_index".to_string(), json!(sample_index));
        records.push(single_signal_record(
            "matlab-als2004",
            reader,
            source.clone(),
            SingleSignalSpec {
                axis_values: axis.clone(),
                axis_unit: "index".to_string(),
                axis_kind: AxisKind::Index,
                values: mat5_row(matrix, sample_index),
                signal_name: "signal".to_string(),
                signal_type: SignalType::Unknown,
                signal_unit: None,
                role: "signal".to_string(),
            },
            targets_from_mat5_row(targets, sample_index, &target_names),
            metadata,
            Vec::new(),
        )?);
    }
    Ok(Some(records))
}

fn records_from_indian_pines(
    mat: &Mat5Document,
    reader: &str,
    source: SourceFile,
    path: &Path,
    sidecars: &Arc<dyn SidecarResolver>,
) -> Result<Option<Vec<SpectralRecord>>> {
    let Some(cube) = mat
        .values
        .get("indian_pines_corrected")
        .and_then(Mat5Value::as_numeric)
    else {
        return Ok(None);
    };
    if cube.dims.as_slice() != [145, 145, 200] {
        return Err(Error::InvalidRecord(
            "Indian Pines corrected cube has unexpected dimensions".to_string(),
        ));
    }
    let (rows, cols, bands) = (cube.dims[0], cube.dims[1], cube.dims[2]);
    if cube.values.len() != rows * cols * bands {
        return Err(Error::InvalidRecord(
            "Indian Pines corrected cube payload length does not match dimensions".to_string(),
        ));
    }

    let gt = read_indian_pines_gt(path, rows, cols, sidecars)?;
    let axis = (0..bands).map(|value| value as f64).collect::<Vec<_>>();
    let mut records = Vec::with_capacity(rows * cols);
    for y in 0..rows {
        for x in 0..cols {
            let sample_index = y * cols + x;
            let mut targets = BTreeMap::new();
            if let Some((gt_values, _gt_source)) = &gt {
                targets.insert(
                    "land_cover_class".to_string(),
                    json!(gt_values[y + x * rows] as u64),
                );
            }

            let mut metadata = BTreeMap::new();
            metadata.insert(
                "container".to_string(),
                json!("matlab_v5_hyperspectral_cube"),
            );
            metadata.insert("dataset".to_string(), json!("indian_pines_corrected"));
            metadata.insert("sample_index".to_string(), json!(sample_index));
            metadata.insert("pixel_x".to_string(), json!(x));
            metadata.insert("pixel_y".to_string(), json!(y));
            metadata.insert("cube_rows".to_string(), json!(rows));
            metadata.insert("cube_cols".to_string(), json!(cols));
            metadata.insert("cube_bands".to_string(), json!(bands));

            let mut record = single_signal_record(
                "matlab-indian-pines-cube",
                reader,
                source.clone(),
                SingleSignalSpec {
                    axis_values: axis.clone(),
                    axis_unit: "index".to_string(),
                    axis_kind: AxisKind::Index,
                    values: indian_pines_pixel_values(cube, rows, cols, bands, y, x),
                    signal_name: "raw_counts".to_string(),
                    signal_type: SignalType::RawCounts,
                    signal_unit: Some("counts".to_string()),
                    role: "raw_counts".to_string(),
                },
                targets,
                metadata,
                vec!["matlab_hyperspectral_cube_axis_generated_index".to_string()],
            )?;
            if let Some((_gt_values, gt_source)) = &gt {
                record.provenance.sources.push(gt_source.clone());
            }
            records.push(record);
        }
    }
    Ok(Some(records))
}

fn read_indian_pines_gt(
    cube_path: &Path,
    rows: usize,
    cols: usize,
    sidecars: &Arc<dyn SidecarResolver>,
) -> Result<Option<(Vec<u16>, SourceFile)>> {
    let gt_rel = PathBuf::from("indian_pines_gt.mat");
    if !sidecars.contains(&gt_rel) {
        return Ok(None);
    }
    let bytes = sidecars.read(&gt_rel)?;
    let gt_display = cube_path
        .parent()
        .map(|p| p.join(&gt_rel))
        .unwrap_or_else(|| gt_rel.clone());
    let source = SourceFile::from_bytes(&gt_display, &bytes, "target_sidecar");
    let gt_mat = Mat5Document::parse(&bytes)?;
    let Some(gt) = gt_mat
        .values
        .get("indian_pines_gt")
        .and_then(Mat5Value::as_numeric)
    else {
        return Err(Error::InvalidRecord(
            "Indian Pines ground-truth sidecar has no indian_pines_gt matrix".to_string(),
        ));
    };
    if gt.dims.as_slice() != [rows, cols] || gt.values.len() != rows * cols {
        return Err(Error::InvalidRecord(
            "Indian Pines ground-truth dimensions do not match cube".to_string(),
        ));
    }
    let values = gt
        .values
        .iter()
        .map(|value| {
            if !value.is_finite()
                || *value < 0.0
                || *value > u16::MAX as f64
                || value.fract() != 0.0
            {
                return Err(Error::InvalidRecord(
                    "Indian Pines ground-truth class is out of range".to_string(),
                ));
            }
            Ok(*value as u16)
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(Some((values, source)))
}

fn indian_pines_pixel_values(
    cube: &Mat5Numeric,
    rows: usize,
    cols: usize,
    bands: usize,
    y: usize,
    x: usize,
) -> Vec<f64> {
    (0..bands)
        .map(|band| cube.values[y + x * rows + band * rows * cols])
        .collect()
}

fn spectral_array(
    axis_values: Vec<f64>,
    axis_unit: &str,
    axis_kind: AxisKind,
    values: Vec<f64>,
    signal_type: SignalType,
    role: &str,
) -> Result<SpectralArray> {
    SpectralArray::new(
        SpectralAxis::new(axis_values, axis_unit, axis_kind)?,
        values,
        vec!["x".to_string()],
        signal_type,
        None,
        role,
        "file",
    )
}

fn record_from_parts(
    format: &str,
    reader: &str,
    source: SourceFile,
    signals: BTreeMap<String, SpectralArray>,
    signal_type: SignalType,
    targets: BTreeMap<String, Value>,
    metadata: BTreeMap<String, Value>,
) -> Result<SpectralRecord> {
    let record = SpectralRecord {
        signals,
        signal_type,
        targets,
        metadata,
        provenance: provenance(format, reader, source, Vec::new()),
        quality_flags: Vec::new(),
    };
    record.validate_envelope()?;
    Ok(record)
}

fn require_numeric_field<'a>(
    value: &'a Mat5Value,
    field: &str,
    context: &str,
) -> Result<&'a Mat5Numeric> {
    numeric_field(value, field).ok_or_else(|| {
        Error::InvalidRecord(format!(
            "MATLAB structured dataset {context} has no numeric {field} field"
        ))
    })
}

fn numeric_field<'a>(value: &'a Mat5Value, field: &str) -> Option<&'a Mat5Numeric> {
    value.field(field).and_then(Mat5Value::as_numeric)
}

fn text_field(value: &Mat5Value, field: &str) -> Option<String> {
    value
        .field(field)
        .and_then(Mat5Value::as_text)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)
}

fn axis_from_dso(value: &Mat5Value, len: usize, context: &str) -> Result<Vec<f64>> {
    let cell = value
        .field("axisscale")
        .and_then(Mat5Value::as_cell)
        .ok_or_else(|| Error::InvalidRecord(format!("MATLAB {context} has no axisscale cell")))?;
    cell.elements
        .iter()
        .filter_map(Mat5Value::as_numeric)
        .find(|numeric| numeric.values.len() == len)
        .map(|numeric| numeric.values.clone())
        .ok_or_else(|| {
            Error::InvalidRecord(format!("MATLAB {context} has no axis of length {len}"))
        })
}

fn mat5_row(matrix: &Mat5Numeric, row: usize) -> Vec<f64> {
    let rows = matrix.rows();
    (0..matrix.cols())
        .map(|col| matrix.values[row + col * rows])
        .collect()
}

fn targets_from_mat5_row(
    matrix: &Mat5Numeric,
    row: usize,
    names: &[&str],
) -> BTreeMap<String, Value> {
    let rows = matrix.rows();
    names
        .iter()
        .enumerate()
        .map(|(col, name)| ((*name).to_string(), json!(matrix.values[row + col * rows])))
        .collect()
}

struct MatrixRecords {
    matrix: Vec<f64>,
    layout: MatrixLayout,
    axis_values: Vec<f64>,
    target_name: Option<String>,
    target_values: Option<Vec<f64>>,
    metadata: BTreeMap<String, Value>,
}

fn records_from_matrix(
    format: &str,
    reader: &str,
    source: SourceFile,
    input: MatrixRecords,
) -> Result<Vec<SpectralRecord>> {
    if let Some(values) = &input.target_values {
        if values.len() != input.layout.sample_count {
            return Err(Error::InvalidRecord(
                "MATLAB target length does not match sample count".to_string(),
            ));
        }
    }

    let mut records = Vec::with_capacity(input.layout.sample_count);
    for sample_index in 0..input.layout.sample_count {
        let mut metadata = input.metadata.clone();
        metadata.insert("sample_index".to_string(), json!(sample_index));
        metadata.insert("matrix_orientation".to_string(), json!(input.layout.name));

        let mut targets = BTreeMap::new();
        if let Some(values) = &input.target_values {
            targets.insert(
                input.target_name.clone().unwrap_or_else(|| "y".to_string()),
                json!(values[sample_index]),
            );
        }

        records.push(single_signal_record(
            format,
            reader,
            source.clone(),
            SingleSignalSpec {
                axis_values: input.axis_values.clone(),
                axis_unit: "nm".to_string(),
                axis_kind: AxisKind::Wavelength,
                values: sample_values(&input.matrix, input.layout, sample_index),
                signal_name: "absorbance".to_string(),
                signal_type: SignalType::Absorbance,
                signal_unit: None,
                role: "absorbance".to_string(),
            },
            targets,
            metadata,
            Vec::new(),
        )?);
    }
    Ok(records)
}

#[derive(Clone, Copy)]
struct MatrixLayout {
    sample_count: usize,
    band_count: usize,
    storage: MatrixStorage,
    name: &'static str,
}

#[derive(Clone, Copy)]
enum MatrixStorage {
    MatlabSamplesByBands,
    MatlabBandsBySamples,
    Hdf5SamplesByBands,
    Hdf5BandsBySamples,
}

fn infer_layout(
    shape: MatrixShape,
    axis_len: usize,
    target_len: Option<usize>,
) -> Result<MatrixLayout> {
    match (
        shape.storage,
        shape.rows == axis_len,
        shape.cols == axis_len,
    ) {
        (MatrixFileStorage::MatlabColumnMajor, false, true) => Ok(MatrixLayout {
            sample_count: shape.rows,
            band_count: shape.cols,
            storage: MatrixStorage::MatlabSamplesByBands,
            name: "samples_by_bands",
        }),
        (MatrixFileStorage::MatlabColumnMajor, true, false)
            if target_len.is_none_or(|count| count == shape.cols) =>
        {
            Ok(MatrixLayout {
                sample_count: shape.cols,
                band_count: shape.rows,
                storage: MatrixStorage::MatlabBandsBySamples,
                name: "bands_by_samples",
            })
        }
        (MatrixFileStorage::Hdf5RowMajor, false, true) => Ok(MatrixLayout {
            sample_count: shape.rows,
            band_count: shape.cols,
            storage: MatrixStorage::Hdf5SamplesByBands,
            name: "samples_by_bands",
        }),
        (MatrixFileStorage::Hdf5RowMajor, true, false)
            if target_len.is_none_or(|count| count == shape.cols) =>
        {
            Ok(MatrixLayout {
                sample_count: shape.cols,
                band_count: shape.rows,
                storage: MatrixStorage::Hdf5BandsBySamples,
                name: "bands_by_samples",
            })
        }
        _ => Err(Error::InvalidRecord(
            "MATLAB X dimensions do not match wavelength axis".to_string(),
        )),
    }
}

fn validate_matrix_len(matrix: &[f64], layout: MatrixLayout) -> Result<()> {
    let expected = layout
        .sample_count
        .checked_mul(layout.band_count)
        .ok_or_else(|| Error::InvalidRecord("MATLAB matrix dimensions overflow".to_string()))?;
    if matrix.len() != expected {
        return Err(Error::InvalidRecord(
            "MATLAB X payload length does not match dimensions".to_string(),
        ));
    }
    Ok(())
}

fn sample_values(matrix: &[f64], layout: MatrixLayout, sample_index: usize) -> Vec<f64> {
    match layout.storage {
        MatrixStorage::MatlabSamplesByBands => (0..layout.band_count)
            .map(|band_index| matrix[sample_index + band_index * layout.sample_count])
            .collect(),
        MatrixStorage::MatlabBandsBySamples => {
            let start = sample_index * layout.band_count;
            matrix[start..start + layout.band_count].to_vec()
        }
        MatrixStorage::Hdf5SamplesByBands => {
            let start = sample_index * layout.band_count;
            matrix[start..start + layout.band_count].to_vec()
        }
        MatrixStorage::Hdf5BandsBySamples => (0..layout.band_count)
            .map(|band_index| matrix[band_index * layout.sample_count + sample_index])
            .collect(),
    }
}

#[derive(Clone, Copy)]
struct MatrixShape {
    rows: usize,
    cols: usize,
    storage: MatrixFileStorage,
}

#[derive(Clone, Copy)]
enum MatrixFileStorage {
    MatlabColumnMajor,
    Hdf5RowMajor,
}

fn matrix_shape(array: &Array, name: &str) -> Result<MatrixShape> {
    let size = array.size();
    if size.len() != 2 {
        return Err(Error::InvalidRecord(format!(
            "MATLAB {name} matrix is not 2-D"
        )));
    }
    Ok(MatrixShape {
        rows: size[0],
        cols: size[1],
        storage: MatrixFileStorage::MatlabColumnMajor,
    })
}

fn hdf5_matrix_shape(dataset: &Dataset, name: &str) -> Result<MatrixShape> {
    let shape = dataset.shape();
    if shape.len() != 2 {
        return Err(Error::InvalidRecord(format!(
            "MATLAB {name} dataset is not 2-D"
        )));
    }
    Ok(MatrixShape {
        rows: usize::try_from(shape[0])
            .map_err(|_| Error::InvalidRecord(format!("MATLAB {name} rows exceed usize")))?,
        cols: usize::try_from(shape[1])
            .map_err(|_| Error::InvalidRecord(format!("MATLAB {name} columns exceed usize")))?,
        storage: MatrixFileStorage::Hdf5RowMajor,
    })
}

fn find_v5_array<'a>(mat: &'a MatFile, names: &[&str]) -> Option<&'a Array> {
    names.iter().find_map(|name| mat.find_by_name(name))
}

fn find_hdf5_axis(file: &Hdf5File) -> Result<Dataset> {
    for name in ["/wavelengths", "/wavelength", "/wavelength_nm", "/x"] {
        if let Ok(dataset) = file.dataset(name) {
            return Ok(dataset);
        }
    }
    Err(Error::InvalidRecord(
        "MATLAB v7.3 file contains no wavelength axis".to_string(),
    ))
}

fn real_values(array: &Array, name: &str) -> Result<Vec<f64>> {
    match array.data() {
        NumericData::Double { real, imag: None } => Ok(real.clone()),
        NumericData::Single { real, imag: None } => {
            Ok(real.iter().map(|value| f64::from(*value)).collect())
        }
        NumericData::Int8 { real, imag: None } => values_to_f64(real),
        NumericData::UInt8 { real, imag: None } => values_to_f64(real),
        NumericData::Int16 { real, imag: None } => values_to_f64(real),
        NumericData::UInt16 { real, imag: None } => values_to_f64(real),
        NumericData::Int32 { real, imag: None } => values_to_f64(real),
        NumericData::UInt32 { real, imag: None } => values_to_f64(real),
        NumericData::Int64 { real, imag: None } => values_to_f64(real),
        NumericData::UInt64 { real, imag: None } => values_to_f64(real),
        _ => Err(Error::InvalidRecord(format!(
            "MATLAB {name} array is complex or unsupported"
        ))),
    }
}

fn values_to_f64<T>(values: &[T]) -> Result<Vec<f64>>
where
    T: Copy + IntoF64,
{
    values.iter().copied().map(IntoF64::into_f64).collect()
}

fn base_metadata(
    container: &str,
    matrix_dataset: &str,
    axis_dataset: &str,
) -> BTreeMap<String, Value> {
    let mut metadata = BTreeMap::new();
    metadata.insert("container".to_string(), json!(container));
    metadata.insert("matrix_dataset".to_string(), json!(matrix_dataset));
    metadata.insert(
        "axis_dataset".to_string(),
        json!(axis_dataset.trim_start_matches('/')),
    );
    metadata
}

struct Mat5Document {
    values: BTreeMap<String, Mat5Value>,
}

impl Mat5Document {
    fn parse(bytes: &[u8]) -> Result<Self> {
        Self::parse_selected(bytes, None)
    }

    fn parse_selected(bytes: &[u8], selection: Option<(&str, &[&str])>) -> Result<Self> {
        let (endian, content) = mat5_content(bytes)?;
        let mut values = BTreeMap::new();
        for value in parse_mat5_elements(content, endian, selection)? {
            if let Some(name) = value.name() {
                values.insert(name.to_string(), value);
            }
        }
        Ok(Self { values })
    }

    fn require(&self, name: &str) -> Result<&Mat5Value> {
        self.values.get(name).ok_or_else(|| {
            Error::InvalidRecord(format!("MATLAB structured dataset is missing {name}"))
        })
    }
}

struct Mat5Numeric {
    name: String,
    dims: Vec<usize>,
    values: Vec<f64>,
}

impl Mat5Numeric {
    fn rows(&self) -> usize {
        self.dims.first().copied().unwrap_or(0)
    }

    fn cols(&self) -> usize {
        self.dims.get(1).copied().unwrap_or(1)
    }
}

struct Mat5Cell {
    shape: Vec<usize>,
    name: String,
    elements: Vec<Mat5Value>,
}

enum Mat5Value {
    Numeric(Mat5Numeric),
    Char {
        name: String,
        value: String,
        rows: Vec<String>,
    },
    Cell(Mat5Cell),
    Struct {
        shape: Vec<usize>,
        name: String,
        fields: BTreeMap<String, Vec<Mat5Value>>,
    },
    /// 64-bit integers that double precision would round. The file is refused
    /// only when its spectra need them.
    Inexact {
        name: String,
        dims: Vec<usize>,
        error: String,
    },
    McosString {
        name: String,
        object_index: usize,
    },
    Empty,
}

impl Mat5Value {
    fn name(&self) -> Option<&str> {
        match self {
            Self::Numeric(value) => Some(&value.name),
            Self::Char { name, .. } => Some(name),
            Self::Cell(value) => Some(&value.name),
            Self::Struct { name, .. } | Self::Inexact { name, .. } => Some(name),
            Self::McosString { name, .. } => Some(name),
            Self::Empty => None,
        }
    }

    fn as_numeric(&self) -> Option<&Mat5Numeric> {
        match self {
            Self::Numeric(value) => Some(value),
            _ => None,
        }
    }

    fn as_text(&self) -> Option<&str> {
        match self {
            Self::Char { value, .. } => Some(value),
            _ => None,
        }
    }

    fn as_cell(&self) -> Option<&Mat5Cell> {
        match self {
            Self::Cell(value) => Some(value),
            _ => None,
        }
    }

    fn field(&self, name: &str) -> Option<&Mat5Value> {
        match self {
            Self::Struct { fields, .. } => fields.get(name).and_then(|values| values.first()),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Mat5ArrayClass {
    Cell,
    Struct,
    Object,
    Char,
    Sparse,
    Double,
    Single,
    Int8,
    UInt8,
    Int16,
    UInt16,
    Int32,
    UInt32,
    Int64,
    UInt64,
}

impl Mat5ArrayClass {
    fn from_u32(value: u32) -> Result<Self> {
        match value {
            1 => Ok(Self::Cell),
            2 => Ok(Self::Struct),
            3 => Ok(Self::Object),
            4 => Ok(Self::Char),
            5 => Ok(Self::Sparse),
            6 => Ok(Self::Double),
            7 => Ok(Self::Single),
            8 => Ok(Self::Int8),
            9 => Ok(Self::UInt8),
            10 => Ok(Self::Int16),
            11 => Ok(Self::UInt16),
            12 => Ok(Self::Int32),
            13 => Ok(Self::UInt32),
            14 => Ok(Self::Int64),
            15 => Ok(Self::UInt64),
            other => Err(Error::InvalidRecord(format!(
                "unsupported MATLAB v5 array class {other}"
            ))),
        }
    }
}

fn parse_mat5_elements(
    bytes: &[u8],
    endian: Mat5Endian,
    selection: Option<(&str, &[&str])>,
) -> Result<Vec<Mat5Value>> {
    let mut values = Vec::new();
    let inflate = |data: &[u8]| {
        let mut decoded = Vec::new();
        ZlibDecoder::new(data)
            .read_to_end(&mut decoded)
            .map_err(|error| {
                Error::InvalidRecord(format!("MATLAB v5 zlib decode error: {error}"))
            })?;
        Ok(decoded)
    };
    each_mat5_matrix(bytes, endian, &inflate, &mut |data| {
        values.push(parse_mat5_matrix_selected(data, endian, selection)?);
        Ok(())
    })?;
    Ok(values)
}

fn parse_mat5_matrix(bytes: &[u8], endian: Mat5Endian) -> Result<Mat5Value> {
    parse_mat5_matrix_selected(bytes, endian, None)
}

fn parse_mat5_matrix_selected(
    bytes: &[u8],
    endian: Mat5Endian,
    selection: Option<(&str, &[&str])>,
) -> Result<Mat5Value> {
    let mut cursor = 0_usize;
    let flag_word = read_mat5_flags(bytes, &mut cursor, endian)?;
    // A selected top-level struct only needs its own matrix and a possible
    // unnamed uint8 workspace. Opaque variables have no dimensions header.
    if selection.is_some() && !matches!(flag_word & 0xff, 2 | 3 | 9) {
        return Ok(Mat5Value::Empty);
    }
    if flag_word & 0xff == 17 {
        return parse_mcos_string_reference(bytes, &mut cursor, endian);
    }
    let class = Mat5ArrayClass::from_u32(flag_word & 0xff)?;
    let dims = read_mat5_dims(bytes, &mut cursor, endian)?;
    let name = read_mat5_name(bytes, &mut cursor, endian)?;
    if let Some((variable, _)) = selection {
        if name != variable && !(name.is_empty() && class == Mat5ArrayClass::UInt8) {
            return Ok(Mat5Value::Empty);
        }
    }
    if flag_word & MAT5_COMPLEX != 0 {
        return Err(Error::InvalidRecord(
            "MATLAB structured mapper does not support complex arrays".into(),
        ));
    }
    match class {
        Mat5ArrayClass::Cell => parse_mat5_cell(name, dims, bytes, &mut cursor, endian),
        Mat5ArrayClass::Struct | Mat5ArrayClass::Object => {
            if class == Mat5ArrayClass::Object {
                read_mat5_named_text(bytes, &mut cursor, endian)?;
            }
            parse_mat5_struct_like(
                name,
                dims,
                bytes,
                &mut cursor,
                endian,
                selection.map(|(_, names)| names),
            )
        }
        Mat5ArrayClass::Char => parse_mat5_char(name, dims, bytes, &mut cursor, endian),
        Mat5ArrayClass::Sparse => Err(Error::InvalidRecord(
            "MATLAB v5 sparse arrays are not supported in structured NIRS mapper".to_string(),
        )),
        _ => parse_mat5_numeric(name, dims, bytes, &mut cursor, endian),
    }
}

fn parse_mat5_struct_like(
    name: String,
    dims: Vec<usize>,
    bytes: &[u8],
    cursor: &mut usize,
    endian: Mat5Endian,
    selected: Option<&[&str]>,
) -> Result<Mat5Value> {
    let (_, field_len_bytes) = read_mat5_subelement(bytes, cursor, endian)?;
    if field_len_bytes.len() < 4 {
        return Err(Error::InvalidRecord(
            "MATLAB v5 struct field-name length is invalid".to_string(),
        ));
    }
    let field_len = mat5_i32(&field_len_bytes[0..4], endian);
    if field_len <= 0 {
        return Err(Error::InvalidRecord(
            "MATLAB v5 struct field-name length is zero".to_string(),
        ));
    }
    let field_len = field_len as usize;
    let (_, field_bytes) = read_mat5_subelement(bytes, cursor, endian)?;
    if !field_bytes.len().is_multiple_of(field_len) {
        return Err(Error::InvalidRecord(
            "MATLAB v5 struct field-name block is misaligned".to_string(),
        ));
    }
    let field_names = field_bytes
        .chunks_exact(field_len)
        .map(mat5_ascii)
        .collect::<Result<Vec<_>>>()?;
    let element_count = dims_product(&dims)?;
    let mut fields = field_names
        .iter()
        .filter(|field| selected.is_none_or(|names| names.contains(&field.as_str())))
        .cloned()
        .map(|field_name| (field_name, Vec::with_capacity(element_count)))
        .collect::<BTreeMap<_, _>>();

    for _ in 0..element_count {
        for field_name in &field_names {
            let (tag, data) = read_mat5_subelement(bytes, cursor, endian)?;
            let Some(values) = fields.get_mut(field_name) else {
                continue;
            };
            if tag.data_type == Mat5DataType::Matrix && tag.data_size > 0 {
                values.push(parse_mat5_matrix(data, endian)?);
            } else {
                values.push(Mat5Value::Empty);
            }
        }
    }

    Ok(Mat5Value::Struct {
        name,
        shape: dims,
        fields,
    })
}

fn parse_mat5_cell(
    name: String,
    dims: Vec<usize>,
    bytes: &[u8],
    cursor: &mut usize,
    endian: Mat5Endian,
) -> Result<Mat5Value> {
    let element_count = dims_product(&dims)?;
    let mut elements = Vec::with_capacity(element_count);
    for _ in 0..element_count {
        let (tag, data) = read_mat5_subelement(bytes, cursor, endian)?;
        if tag.data_type == Mat5DataType::Matrix && tag.data_size > 0 {
            elements.push(parse_mat5_matrix(data, endian)?);
        } else {
            elements.push(Mat5Value::Empty);
        }
    }
    Ok(Mat5Value::Cell(Mat5Cell {
        name,
        shape: dims,
        elements,
    }))
}

fn parse_mat5_char(
    name: String,
    dims: Vec<usize>,
    bytes: &[u8],
    cursor: &mut usize,
    endian: Mat5Endian,
) -> Result<Mat5Value> {
    let (tag, data) = read_mat5_subelement(bytes, cursor, endian)?;
    if dims.len() != 2 {
        return Err(Error::InvalidRecord(
            "MATLAB character dimensions do not match payload".into(),
        ));
    }
    let filled = mat5_char_rows(tag.data_type, data, endian, &dims)?;
    let rows: Vec<String> = filled
        .iter()
        .map(|row| row.trim_end_matches(['\0', ' ']).to_string())
        .collect();
    let value = match tag.data_type {
        Mat5DataType::UInt16 | Mat5DataType::Utf16 => rows.join("\n"),
        _ => filled.join("\n").trim_end_matches(['\0', ' ']).to_string(),
    };
    Ok(Mat5Value::Char { name, value, rows })
}

fn parse_mat5_numeric(
    name: String,
    dims: Vec<usize>,
    bytes: &[u8],
    cursor: &mut usize,
    endian: Mat5Endian,
) -> Result<Mat5Value> {
    let (tag, data) = read_mat5_subelement(bytes, cursor, endian)?;
    match mat5_numeric_values(tag.data_type, data, endian) {
        Ok(values) => Ok(Mat5Value::Numeric(Mat5Numeric { name, dims, values })),
        Err(error)
            if matches!(tag.data_type, Mat5DataType::Int64 | Mat5DataType::UInt64)
                && data.len().is_multiple_of(8) =>
        {
            Ok(Mat5Value::Inexact {
                name,
                dims,
                error: error.to_string(),
            })
        }
        Err(error) => Err(error),
    }
}

fn read_mat5_named_text(bytes: &[u8], cursor: &mut usize, endian: Mat5Endian) -> Result<String> {
    let (tag, data) = read_mat5_subelement(bytes, cursor, endian)?;
    match tag.data_type {
        Mat5DataType::Int8 | Mat5DataType::UInt8 => mat5_ascii(data),
        Mat5DataType::Utf8 | Mat5DataType::Utf16 | Mat5DataType::UInt16 => {
            Ok(mat5_chars(tag.data_type, data, endian)?
                .into_iter()
                .collect())
        }
        _ => Err(Error::InvalidRecord(
            "MATLAB v5 object class name is invalid".to_string(),
        )),
    }
}

/// Selected fields from a named MATLAB v5 structure array.
///
/// Each field vector follows the structure elements in MATLAB linear order
/// (first dimension varies fastest). See [`Mat5Field`] for nested arrays.
#[derive(Debug)]
pub struct Mat5StructFields {
    pub shape: Vec<usize>,
    pub fields: BTreeMap<String, Vec<Mat5Field>>,
}

/// A numeric array, character array, or absent cell in a MATLAB structure.
#[derive(Debug, PartialEq)]
pub enum Mat5Field {
    /// Row-major numbers, as in `read_arrays`. See [`Self::number_at`].
    Numbers {
        shape: Vec<usize>,
        values: Vec<f64>,
    },
    /// Character rows retain leading spaces and omit trailing padding.
    TextRows(Vec<String>),
    /// MATLAB linear order (column-major), including nested cells. See [`Self::cell_at`].
    Cells {
        shape: Vec<usize>,
        values: Vec<Mat5Field>,
    },
    Empty,
}

impl Mat5Field {
    /// Look up a cell by zero-based coordinates, independent of storage order.
    pub fn cell_at(&self, indices: &[usize]) -> Option<&Self> {
        let Self::Cells { shape, values } = self else {
            return None;
        };
        if shape.len() != indices.len() {
            return None;
        }
        let offset = shape
            .iter()
            .zip(indices)
            .rev()
            .try_fold(0usize, linear_index)?;
        values.get(offset)
    }

    /// Look up a numeric value by zero-based coordinates, independent of storage order.
    pub fn number_at(&self, indices: &[usize]) -> Option<f64> {
        let Self::Numbers { shape, values } = self else {
            return None;
        };
        if shape.len() != indices.len() {
            return None;
        }
        let offset = shape.iter().zip(indices).try_fold(0usize, linear_index)?;
        values.get(offset).copied()
    }
}

fn linear_index(offset: usize, (&extent, &index): (&usize, &usize)) -> Option<usize> {
    if index >= extent {
        return None;
    }
    offset.checked_mul(extent)?.checked_add(index)
}

/// Decode selected numeric, text, and cell fields of a named MATLAB v5 structure.
/// Positional MCOS string references are accepted only from the four pinned
/// tomato leaf stress originals in Zenodo record 12800065.
pub fn read_mat5_struct_fields(
    bytes: &[u8],
    variable: &str,
    names: &[&str],
) -> Result<Mat5StructFields> {
    let mut document = Mat5Document::parse_selected(bytes, Some((variable, names)))?;
    let Some(Mat5Value::Struct {
        shape, mut fields, ..
    }) = document.values.remove(variable)
    else {
        return Err(Error::InvalidRecord(format!(
            "Expected MATLAB structure {variable:?}"
        )));
    };
    let count = dims_product(&shape)?;
    let mut selected = BTreeMap::new();
    let mut mcos_strings = None;
    for &name in names {
        let values = fields.remove(name).ok_or_else(|| {
            Error::InvalidRecord(format!(
                "Missing or repeated MATLAB field {variable}.{name}"
            ))
        })?;
        if values.len() != count {
            return Err(Error::InvalidRecord(format!(
                "Invalid size of MATLAB field {variable}.{name}"
            )));
        }
        let values = values
            .into_iter()
            .map(|value| {
                let Mat5Value::McosString { object_index, .. } = value else {
                    return convert_field(value, name);
                };
                if mcos_strings.is_none() {
                    mcos_strings = Some(mcos_string_workspace(bytes, &mut document)?);
                }
                mcos_strings
                    .as_ref()
                    .and_then(|arrays| arrays.get(object_index - 1))
                    .cloned()
                    .map(Mat5Field::TextRows)
                    .ok_or_else(|| Error::InvalidRecord("Missing MATLAB MCOS string array".into()))
            })
            .collect::<Result<_>>()?;
        selected.insert(name.to_string(), values);
    }
    Ok(Mat5StructFields {
        shape,
        fields: selected,
    })
}

fn convert_field(value: Mat5Value, name: &str) -> Result<Mat5Field> {
    match value {
        Mat5Value::Numeric(Mat5Numeric { dims, values, .. }) => {
            if values.len() != dims_product(&dims)? {
                return Err(Error::InvalidRecord(format!(
                    "Invalid dimensions in MATLAB field {name}"
                )));
            }
            Ok(Mat5Field::Numbers {
                values: super::arrays::row_by_row(values, &dims),
                shape: dims,
            })
        }
        Mat5Value::Char { rows, .. } => Ok(Mat5Field::TextRows(rows)),
        Mat5Value::Cell(Mat5Cell {
            shape, elements, ..
        }) => {
            let values = elements
                .into_iter()
                .map(|value| convert_field(value, name))
                .collect::<Result<_>>()?;
            Ok(Mat5Field::Cells { shape, values })
        }
        Mat5Value::Empty => Ok(Mat5Field::Empty),
        Mat5Value::Inexact { error, .. } => Err(Error::InvalidRecord(error)),
        _ => Err(Error::InvalidRecord(format!(
            "Unsupported MATLAB field {name}"
        ))),
    }
}

/// Open the data-only FileWrapper layout of the Wastewater Fertigation 2026 DSO.
/// This named profile exposes the same data fields as classical MATLAB DSO files.
pub fn read_fertigation_dso(bytes: &[u8]) -> Result<BTreeMap<String, Mat5Field>> {
    let invalid =
        || Error::InvalidRecord("Unexpected MATLAB fertigation FileWrapper layout".into());
    let (endian, content) = mat5_content(bytes)?;
    if !matches!(endian, Mat5Endian::Little) {
        return Err(invalid());
    }
    let mut declared_dataset = false;
    let mut fields = None;
    let inflate = |data: &[u8]| {
        let mut decoded = Vec::new();
        ZlibDecoder::new(data)
            .read_to_end(&mut decoded)
            .map_err(|error| {
                Error::InvalidRecord(format!("MATLAB v5 zlib decode error: {error}"))
            })?;
        Ok(decoded)
    };
    each_mat5_matrix(content, endian, &inflate, &mut |data| {
        let mut cursor = 0;
        match read_mat5_flags(data, &mut cursor, endian)? & 0xff {
            17 => {
                let name = read_mat5_name(data, &mut cursor, endian)?;
                let technology = read_mat5_name(data, &mut cursor, endian)?;
                let class = read_mat5_name(data, &mut cursor, endian)?;
                if declared_dataset
                    || name != "Wastewater_fertigation_2026"
                    || technology != "MCOS"
                    || class != "dataset"
                {
                    return Err(invalid());
                }
                declared_dataset = true;
            }
            9 => {
                let shape = read_mat5_dims(data, &mut cursor, endian)?;
                let name = read_mat5_name(data, &mut cursor, endian)?;
                let (tag, workspace) = read_mat5_subelement(data, &mut cursor, endian)?;
                if fields.is_some()
                    || !name.is_empty()
                    || tag.data_type != Mat5DataType::UInt8
                    || shape != [1, workspace.len()]
                    || !workspace.starts_with(b"\0\x01IM\0\0\0\0")
                {
                    return Err(invalid());
                }
                fields = Some(fertigation_workspace(&workspace[8..], endian)?);
            }
            _ => return Err(invalid()),
        }
        Ok(())
    })?;
    if !declared_dataset {
        return Err(invalid());
    }
    fields.ok_or_else(invalid)
}

fn fertigation_workspace(
    workspace: &[u8],
    endian: Mat5Endian,
) -> Result<BTreeMap<String, Mat5Field>> {
    let invalid = || Error::InvalidRecord("Invalid fertigation dataset workspace".into());
    let object = mcos_file_wrapper(workspace, endian)?;
    let mut cursor = 0;
    if read_mat5_flags(object, &mut cursor, endian)? & 0xff != 1
        || dims_product(&read_mat5_dims(object, &mut cursor, endian)?)? != 20
        || !read_mat5_name(object, &mut cursor, endian)?.is_empty()
    {
        return Err(invalid());
    }
    let mut fields = BTreeMap::new();
    for index in 0..20 {
        let data = matrix(object, &mut cursor, endian)?;
        let name = match index {
            4 => "data",
            5 => "label",
            6 => "axisscale",
            7 => "class",
            11 => "classlookup",
            _ => continue,
        };
        let value = parse_mat5_matrix(data, endian)?;
        fields.insert(name.to_string(), convert_field(value, name)?);
    }
    Ok(fields)
}

fn matrix<'a>(data: &'a [u8], cursor: &mut usize, endian: Mat5Endian) -> Result<&'a [u8]> {
    let (tag, payload) = read_mat5_subelement(data, cursor, endian)?;
    if tag.data_type != Mat5DataType::Matrix {
        return Err(Error::InvalidRecord(
            "Expected a MATLAB matrix in the MCOS workspace".into(),
        ));
    }
    Ok(payload)
}

fn mcos_file_wrapper(workspace: &[u8], endian: Mat5Endian) -> Result<&[u8]> {
    let invalid = || Error::InvalidRecord("Invalid MATLAB MCOS FileWrapper workspace".into());
    let wrapper = matrix(workspace, &mut 0, endian)?;
    let mut cursor = 0;
    let class = read_mat5_flags(wrapper, &mut cursor, endian)? & 0xff;
    let shape = read_mat5_dims(wrapper, &mut cursor, endian)?;
    let name = read_mat5_name(wrapper, &mut cursor, endian)?;
    let (_, width) = read_mat5_subelement(wrapper, &mut cursor, endian)?;
    let (_, fields) = read_mat5_subelement(wrapper, &mut cursor, endian)?;
    if class != 2
        || shape != [1, 1]
        || !name.is_empty()
        || width != [5, 0, 0, 0]
        || fields != b"MCOS\0"
    {
        return Err(invalid());
    }
    let opaque = matrix(wrapper, &mut cursor, endian)?;
    let mut cursor = 0;
    if read_mat5_flags(opaque, &mut cursor, endian)? & 0xff != 17
        || !read_mat5_name(opaque, &mut cursor, endian)?.is_empty()
        || read_mat5_name(opaque, &mut cursor, endian)? != "MCOS"
        || read_mat5_name(opaque, &mut cursor, endian)? != "FileWrapper__"
    {
        return Err(invalid());
    }
    matrix(opaque, &mut cursor, endian)
}

fn parse_mcos_string_reference(
    bytes: &[u8],
    cursor: &mut usize,
    endian: Mat5Endian,
) -> Result<Mat5Value> {
    let invalid = || Error::InvalidRecord("Unsupported MATLAB MCOS object reference".into());
    let name = read_mat5_name(bytes, cursor, endian)?;
    if read_mat5_name(bytes, cursor, endian)? != "MCOS"
        || read_mat5_name(bytes, cursor, endian)? != "string"
    {
        return Err(invalid());
    }
    let payload = matrix(bytes, cursor, endian)?;
    let Mat5Value::Numeric(reference) = parse_mat5_matrix(payload, endian)? else {
        return Err(invalid());
    };
    let &[magic, layout, rows, cols, index, class] = reference.values.as_slice() else {
        return Err(invalid());
    };
    if magic != f64::from(0xDD00_0000u32)
        || layout != 2.0
        || rows != 1.0
        || cols != 1.0
        || class != 1.0
        || !(1.0..=6.0).contains(&index)
        || index.fract() != 0.0
    {
        return Err(invalid());
    }
    Ok(Mat5Value::McosString {
        name,
        object_index: index as usize,
    })
}

fn mcos_string_workspace(original: &[u8], document: &mut Mat5Document) -> Result<Vec<Vec<String>>> {
    use sha2::{Digest, Sha256};
    // Only the four reviewed files in Zenodo record 12800065 (days 0, 2,
    // 4 and 7) establish this positional mapping of six string objects.
    let digest: String = Sha256::digest(original)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    if !matches!(
        digest.as_str(),
        "f996e8d1ac816fc4b2876e9eb2db96eb5ae4459c2fddd599fc2f7da221884a9d"
            | "696a6c64345b373b2b282c9da1ca3ab01b165938b6f335a49682080d222ea744"
            | "6ae26917dfd75dca6143145ecc736c28fbd24f5a2f4f0074dddeceec7009cad2"
            | "4ab86318ffcb360477a95b73dcfb587cae0acf85385e1577bff8a217f4198d3f"
    ) {
        return Err(Error::InvalidRecord(
            "MATLAB MCOS string references require a pinned tomato leaf stress original".into(),
        ));
    }
    let invalid = || Error::InvalidRecord("Unsupported MATLAB MCOS string workspace".into());
    let Some(Mat5Value::Numeric(workspace)) = document.values.remove("") else {
        return Err(invalid());
    };
    // These workspaces store opaque references and their backing arrays separately.
    let bytes = workspace
        .values
        .into_iter()
        .map(|value| {
            let byte = value as u8;
            if f64::from(byte) == value {
                Ok(byte)
            } else {
                Err(invalid())
            }
        })
        .collect::<Result<Vec<_>>>()?;
    let payload = bytes
        .strip_prefix(b"\0\x01IM\0\0\0\0")
        .ok_or_else(invalid)?;
    let endian = Mat5Endian::Little;
    let envelope = mcos_file_wrapper(payload, endian)?;
    let mut cursor = 0;
    if read_mat5_flags(envelope, &mut cursor, endian)? & 0xff != 1
        || read_mat5_dims(envelope, &mut cursor, endian)? != [11, 1]
        || !read_mat5_name(envelope, &mut cursor, endian)?.is_empty()
    {
        return Err(invalid());
    }
    let metadata = matrix(envelope, &mut cursor, endian)?;
    // The class names identify this data-only string layout.
    if !metadata
        .windows(b"string\0".len())
        .any(|bytes| bytes == b"string\0")
        || !metadata
            .windows(b"any\0".len())
            .any(|bytes| bytes == b"any\0")
        || !matrix(envelope, &mut cursor, endian)?.is_empty()
    {
        return Err(invalid());
    }
    let mut strings = Vec::new();
    for _ in 0..6 {
        let array = matrix(envelope, &mut cursor, endian)?;
        let mut cursor = 0;
        if read_mat5_flags(array, &mut cursor, endian)? & 0xff != 15 {
            return Err(invalid());
        }
        let shape = read_mat5_dims(array, &mut cursor, endian)?;
        if !read_mat5_name(array, &mut cursor, endian)?.is_empty() {
            return Err(invalid());
        }
        let (tag, data) = read_mat5_subelement(array, &mut cursor, endian)?;
        if tag.data_type != Mat5DataType::UInt64
            || dims_product(&shape)?.checked_mul(8) != Some(data.len())
        {
            return Err(invalid());
        }
        strings.push(decode_mcos_string_data(data)?);
    }
    Ok(strings)
}

fn decode_mcos_string_data(bytes: &[u8]) -> Result<Vec<String>> {
    let invalid = || Error::InvalidRecord("Invalid MATLAB MCOS string payload".into());
    let (header, bytes) = bytes.split_at_checked(32).ok_or_else(invalid)?;
    let &[version, rank, rows, columns] = header.as_chunks::<8>().0 else {
        return Err(invalid());
    };
    let [version, rank, rows, columns] = [version, rank, rows, columns].map(u64::from_le_bytes);
    if version != 1 || rank != 2 || columns != 1 {
        return Err(invalid());
    }
    let count = usize::try_from(rows).map_err(|_| invalid())?;
    let length_table = count.checked_mul(8).ok_or_else(invalid)?;
    let (lengths, mut text) = bytes.split_at_checked(length_table).ok_or_else(invalid)?;
    let mut strings = Vec::with_capacity(count);
    for &length in lengths.as_chunks::<8>().0 {
        let length = usize::try_from(u64::from_le_bytes(length)).map_err(|_| invalid())?;
        let size = length.checked_mul(2).ok_or_else(invalid)?;
        let (value, tail) = text.split_at_checked(size).ok_or_else(invalid)?;
        let units: Vec<_> = value
            .as_chunks::<2>()
            .0
            .iter()
            .copied()
            .map(u16::from_le_bytes)
            .collect();
        strings.push(String::from_utf16(&units).map_err(|_| invalid())?);
        text = tail;
    }
    if text.len() >= 8 || text.iter().any(|&byte| byte != 0) {
        return Err(invalid());
    }
    Ok(strings)
}

#[cfg(test)]
mod mcos_string_tests {
    use super::decode_mcos_string_data;

    #[test]
    fn decodes_utf16_strings_with_u64_lengths_and_padding() {
        let mut payload: Vec<u8> = [1u64, 2, 3, 1, 1, 0, 2]
            .into_iter()
            .flat_map(u64::to_le_bytes)
            .collect();
        payload.extend(
            [0x00e9u16, 0xd83c, 0xdf45]
                .into_iter()
                .flat_map(u16::to_le_bytes),
        );
        payload.extend([0, 0]);
        assert_eq!(decode_mcos_string_data(&payload).unwrap(), ["é", "", "🍅"]);
        payload.truncate(payload.len() - 3);
        assert!(decode_mcos_string_data(&payload).is_err());
    }
}
