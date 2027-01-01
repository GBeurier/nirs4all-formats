use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

use hdf5_reader::group::Group;
use hdf5_reader::{Attribute, Dataset, Datatype, H5Type, Hdf5File};
use nirs4all_formats_core::{
    AxisKind, Confidence, Error, FormatProbe, Result, SidecarResolver, SignalType, SourceFile,
    SpectralArray, SpectralAxis, SpectralRecord,
};
use serde_json::{json, Value};

use crate::readers::hdf5_helpers::{hdf5_start, open_hdf5};
use crate::readers::util::{
    axis_kind_from_label, provenance, safe_signal_name, signal_type_from_label, IntoF64,
};
use crate::registry::ReadOptions;
use crate::sidecars::FsSidecars;
use crate::Reader;

const SPECTRA_DATASET_NAMES: &[&str] = &[
    "spectra",
    "spectrum",
    "X",
    "x",
    "absorbance",
    "absorbances",
    "reflectance",
    "reflectances",
    "transmittance",
    "transmission",
    "intensity",
    "intensities",
    "raw",
    "counts",
    "data",
];
const AXIS_DATASET_NAMES: &[&str] = &[
    "wavelengths",
    "wavelength",
    "wavelength_nm",
    "wavelengths_nm",
    "wl",
    "wl_nm",
    "lambda",
    "lambda_nm",
    "wavenumbers",
    "wavenumber",
    "wavenumber_cm-1",
    "wavenumber_cm_1",
    "wavenumbers_cm-1",
    "wavenumbers_cm_1",
    "wn",
    "wn_cm-1",
    "wn_cm_1",
    "x",
    "x_axis",
    "axis",
];

pub struct Hdf5Reader;

impl Reader for Hdf5Reader {
    fn name(&self) -> &'static str {
        "nirs4all_formats::readers::hdf5"
    }

    fn sniff(&self, head: &[u8], path: &Path) -> Option<FormatProbe> {
        let ext = path
            .extension()
            .and_then(|value| value.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if !matches!(ext.as_str(), "h5" | "hdf5") || hdf5_start(head).is_none() {
            return None;
        }
        Some(FormatProbe::new(
            "hdf5-nirs-container",
            self.name(),
            Confidence::Likely,
            "HDF5 container detected; NIRS schema will be validated on read",
        ))
    }

    fn read_path(&self, path: &Path) -> Result<Vec<SpectralRecord>> {
        let base = path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| std::path::PathBuf::from("."));
        let sidecars: Arc<dyn SidecarResolver> = Arc::new(FsSidecars::new(base));
        let bytes = std::fs::read(path).map_err(|source| Error::Io {
            path: path.to_path_buf(),
            source,
        })?;
        let source = SourceFile::from_bytes(path, &bytes, "primary");
        let file = open_hdf5(bytes, sidecars, "HDF5 open error")?;
        read_hdf5_records(&file, source, self.name())
    }

    fn read_bytes_with_sidecars(
        &self,
        name: &Path,
        bytes: &[u8],
        sidecars: &Arc<dyn SidecarResolver>,
        options: &ReadOptions,
    ) -> Result<Vec<SpectralRecord>> {
        options.require_default(self.name())?;
        let source = SourceFile::from_bytes(name, bytes, "primary");
        let file = open_hdf5(bytes, sidecars.clone(), "HDF5 open error")?;
        read_hdf5_records(&file, source, self.name())
    }
}

pub(crate) fn read_hdf5_records(
    file: &Hdf5File,
    source: SourceFile,
    reader: &str,
) -> Result<Vec<SpectralRecord>> {
    let root = file
        .root_group()
        .map_err(|error| Error::InvalidRecord(format!("HDF5 root error: {error}")))?;
    let root_attributes = attribute_map(
        root.attributes()
            .map_err(|error| Error::InvalidRecord(format!("HDF5 attribute error: {error}")))?,
    );
    let mut groups = CandidateGroups::default();
    groups.scan(&root, "/", 0)?;
    let candidate = groups.selected.ok_or_else(|| {
        Error::InvalidRecord(
            "HDF5 contains no spectra dataset with matching wavelength axis".to_string(),
        )
    })?;

    let layout = candidate.layout;
    let sample_count = layout.sample_count;
    let band_count = layout.band_count;

    let axis = read_numeric_vec(&candidate.axis, "wavelength axis")?;
    if axis.len() != band_count {
        return Err(Error::InvalidRecord(
            "HDF5 axis length does not match spectra bands".to_string(),
        ));
    }
    let signal_payloads = read_signal_payloads(&candidate)?;

    let spectra_names = candidate
        .signals
        .iter()
        .map(|signal| signal.spectra_name.clone())
        .collect::<Vec<_>>();
    let (target_columns, mut warnings) = target_columns(
        &candidate.group,
        sample_count,
        &candidate.axis_name,
        &spectra_names,
    )?;
    if !groups.omitted_paths.is_empty() {
        warnings.push(format!(
            "hdf5_omitted_spectral_groups: selected {}; omitted {}",
            candidate.group_path,
            groups.omitted_paths.join(", ")
        ));
    }
    warnings.extend(groups.warnings);
    let group_attributes =
        attribute_map(candidate.group.attributes().map_err(|error| {
            Error::InvalidRecord(format!("HDF5 group attribute error: {error}"))
        })?);
    let axis_unit = attr_string(&candidate.axis, "units");
    let axis_kind = axis_kind_from_label(&candidate.axis_name, axis_unit.as_deref());
    let axis_unit =
        axis_unit.unwrap_or_else(|| default_axis_unit(&candidate.axis_name, &axis_kind));

    let mut records = Vec::with_capacity(sample_count);
    for sample_index in 0..sample_count {
        let mut metadata = base_metadata(
            &candidate,
            &root_attributes,
            &group_attributes,
            &signal_payloads,
        );
        metadata.insert("sample_index".to_string(), json!(sample_index));
        let mut targets = BTreeMap::new();
        for (name, values) in &target_columns {
            targets.insert(name.clone(), json!(values[sample_index]));
        }

        let mut signals = BTreeMap::new();
        let mut dominant = SignalType::Unknown;
        for payload in &signal_payloads {
            if dominant == SignalType::Unknown {
                dominant = payload.signal_type.clone();
            }
            let signal = SpectralArray::new(
                SpectralAxis::new(axis.clone(), axis_unit.clone(), axis_kind.clone())?,
                sample_values(&payload.values, payload.layout, sample_index),
                vec!["x".to_string()],
                payload.signal_type.clone(),
                payload.signal_unit.clone(),
                payload.signal_name.clone(),
                "file",
            )?;
            signals.insert(payload.signal_name.clone(), signal);
        }
        let record = SpectralRecord {
            signals,
            signal_type: dominant,
            targets,
            metadata,
            provenance: provenance("hdf5-nirs", reader, source.clone(), warnings.clone()),
            quality_flags: Vec::new(),
        };
        record.validate_envelope()?;
        records.push(record);
    }
    Ok(records)
}

struct CandidateGroup {
    group_path: String,
    group: Group,
    signals: Vec<CandidateSignal>,
    axis_name: String,
    axis: Dataset,
    layout: SpectraLayout,
}

struct CandidateSignal {
    spectra_name: String,
    spectra: Dataset,
    layout: SpectraLayout,
}

#[derive(Default)]
struct CandidateGroups {
    selected: Option<CandidateGroup>,
    omitted_paths: Vec<String>,
    warnings: Vec<String>,
}

impl CandidateGroups {
    fn scan(&mut self, group: &Group, group_path: &str, depth: usize) -> Result<()> {
        match find_candidate_in_group(group, group_path) {
            Ok(Some(candidate)) if self.selected.is_none() => self.selected = Some(candidate),
            Ok(Some(candidate)) => self.omitted_paths.push(candidate.group_path),
            Ok(None) => {}
            Err(error) => self.report_scan_error(group_path, error)?,
        }

        if depth >= 4 {
            return Ok(());
        }
        let child_groups = match group.groups() {
            Ok(groups) => groups,
            Err(error) => {
                let error = Error::InvalidRecord(format!("HDF5 group traversal error: {error}"));
                return self.report_scan_error(group_path, error);
            }
        };
        for child in child_groups {
            let child_path = join_hdf5_path(group_path, child.name());
            self.scan(&child, &child_path, depth + 1)?;
        }
        Ok(())
    }

    fn report_scan_error(&mut self, group_path: &str, error: Error) -> Result<()> {
        if self.selected.is_none() {
            return Err(error);
        }
        self.warnings.push(format!(
            "hdf5_spectral_group_scan_incomplete: {group_path}: {error}"
        ));
        Ok(())
    }
}

fn find_candidate_in_group(group: &Group, group_path: &str) -> Result<Option<CandidateGroup>> {
    let mut axis_name = None;
    let mut axis = None;
    let mut layout = None;
    let mut signals = Vec::new();

    for spectra_name in SPECTRA_DATASET_NAMES {
        let Ok(spectra) = group.dataset(spectra_name) else {
            continue;
        };
        if spectra.ndim() != 2 {
            continue;
        }

        let Some((candidate_axis_name, candidate_axis, candidate_layout)) =
            find_axis_dataset(group, &spectra)?
        else {
            continue;
        };

        if let Some(selected_axis_name) = axis_name.as_deref() {
            if selected_axis_name != candidate_axis_name || layout != Some(candidate_layout) {
                continue;
            }
        } else {
            axis_name = Some(candidate_axis_name);
            axis = Some(candidate_axis);
            layout = Some(candidate_layout);
        }

        signals.push(CandidateSignal {
            spectra_name: (*spectra_name).to_string(),
            spectra,
            layout: candidate_layout,
        });
    }

    if signals.is_empty() {
        Ok(None)
    } else {
        Ok(Some(CandidateGroup {
            group_path: group_path.to_string(),
            group: group.clone(),
            signals,
            axis_name: axis_name.expect("set with non-empty signals"),
            axis: axis.expect("set with non-empty signals"),
            layout: layout.expect("set with non-empty signals"),
        }))
    }
}

struct SignalPayload {
    spectra_name: String,
    signal_name: String,
    signal_type: SignalType,
    signal_unit: Option<String>,
    layout: SpectraLayout,
    values: Vec<f64>,
}

fn read_signal_payloads(candidate: &CandidateGroup) -> Result<Vec<SignalPayload>> {
    let mut signal_names = BTreeSet::new();
    candidate
        .signals
        .iter()
        .map(|signal| {
            let values = read_numeric_vec(&signal.spectra, &signal.spectra_name)?;
            if values.len() != signal.layout.sample_count * signal.layout.band_count {
                return Err(Error::InvalidRecord(format!(
                    "HDF5 {} payload length does not match dimensions",
                    signal.spectra_name
                )));
            }
            let signal_unit = attr_string(&signal.spectra, "units");
            let default_label = default_signal_label(&signal.spectra_name);
            let mut signal_label = signal_unit.as_deref().unwrap_or(default_label);
            let mut signal_type = signal_type_from_label(signal_label);
            if signal_type == SignalType::Unknown {
                let dataset_type = signal_type_from_label(&signal.spectra_name);
                if dataset_type != SignalType::Unknown {
                    signal_label = default_label;
                    signal_type = dataset_type;
                }
            }
            let signal_name = unique_signal_name(
                safe_signal_name(signal_label, "absorbance"),
                &mut signal_names,
            );
            Ok(SignalPayload {
                spectra_name: signal.spectra_name.clone(),
                signal_name,
                signal_type,
                signal_unit,
                layout: signal.layout,
                values,
            })
        })
        .collect()
}

fn find_axis_dataset(
    group: &Group,
    spectra: &Dataset,
) -> Result<Option<(String, Dataset, SpectraLayout)>> {
    let shape = spectra.shape();
    if shape.len() != 2 {
        return Ok(None);
    }
    let rows = usize::try_from(shape[0])
        .map_err(|_| Error::InvalidRecord("HDF5 spectra row dimension is too large".to_string()))?;
    let cols = usize::try_from(shape[1]).map_err(|_| {
        Error::InvalidRecord("HDF5 spectra column dimension is too large".to_string())
    })?;

    for name in AXIS_DATASET_NAMES {
        let Ok(dataset) = group.dataset(name) else {
            continue;
        };
        if dataset.ndim() != 1 {
            continue;
        }
        let element_count = dataset
            .num_elements()
            .map_err(|error| Error::InvalidRecord(format!("HDF5 axis dimension error: {error}")))?;
        let axis_len = usize::try_from(element_count)
            .map_err(|_| Error::InvalidRecord("HDF5 axis dimension is too large".to_string()))?;
        if let Some(layout) = infer_spectra_layout(rows, cols, axis_len) {
            return Ok(Some(((*name).to_string(), dataset, layout)));
        }
    }
    Ok(None)
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct SpectraLayout {
    sample_count: usize,
    band_count: usize,
    storage: SpectraStorage,
    name: &'static str,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SpectraStorage {
    SamplesByBands,
    BandsBySamples,
}

fn infer_spectra_layout(rows: usize, cols: usize, axis_len: usize) -> Option<SpectraLayout> {
    if rows == 0 || cols == 0 || axis_len == 0 {
        return None;
    }
    match (cols == axis_len, rows == axis_len) {
        (true, false) => Some(SpectraLayout {
            sample_count: rows,
            band_count: cols,
            storage: SpectraStorage::SamplesByBands,
            name: "samples_by_bands",
        }),
        (false, true) => Some(SpectraLayout {
            sample_count: cols,
            band_count: rows,
            storage: SpectraStorage::BandsBySamples,
            name: "bands_by_samples",
        }),
        _ => None,
    }
}

fn sample_values(matrix: &[f64], layout: SpectraLayout, sample_index: usize) -> Vec<f64> {
    match layout.storage {
        SpectraStorage::SamplesByBands => {
            let start = sample_index * layout.band_count;
            matrix[start..start + layout.band_count].to_vec()
        }
        SpectraStorage::BandsBySamples => (0..layout.band_count)
            .map(|band_index| matrix[band_index * layout.sample_count + sample_index])
            .collect(),
    }
}

/// Name and values of each target column.
type TargetColumns = Vec<(String, Vec<f64>)>;

fn target_columns(
    group: &Group,
    sample_count: usize,
    axis_name: &str,
    spectra_names: &[String],
) -> Result<(TargetColumns, Vec<String>)> {
    let datasets = group
        .datasets()
        .map_err(|error| Error::InvalidRecord(format!("HDF5 dataset traversal error: {error}")))?;
    let mut targets = Vec::new();
    let mut warnings = Vec::new();
    for dataset in datasets {
        let name = dataset.name();
        let element_count = dataset.num_elements().map_err(|error| {
            Error::InvalidRecord(format!("HDF5 target dimension error: {error}"))
        })?;
        if spectra_names
            .iter()
            .any(|spectra_name| spectra_name == name)
            || name == axis_name
            || is_axis_dataset_name(name)
            || dataset.ndim() != 1
            || element_count != sample_count as u64
        {
            continue;
        }
        match read_numeric_vec(&dataset, name) {
            Ok(values) => targets.push((name.to_string(), values)),
            // An integer column that would be rounded, for example identifiers.
            Err(error) if matches!(dataset.dtype(), Datatype::FixedPoint { .. }) => {
                warnings.push(format!("column {name} is not read: {error}"));
            }
            Err(_) => {}
        }
    }
    Ok((targets, warnings))
}

fn base_metadata(
    candidate: &CandidateGroup,
    root_attributes: &BTreeMap<String, Value>,
    group_attributes: &BTreeMap<String, Value>,
    signals: &[SignalPayload],
) -> BTreeMap<String, Value> {
    let mut metadata = BTreeMap::new();
    metadata.insert("container".to_string(), json!("hdf5"));
    metadata.insert("group_path".to_string(), json!(candidate.group_path));
    if signals.len() == 1 {
        if signals[0].spectra_name != "spectra" {
            metadata.insert(
                "spectra_dataset".to_string(),
                json!(signals[0].spectra_name),
            );
        }
    } else {
        metadata.insert(
            "signal_datasets".to_string(),
            json!(signals
                .iter()
                .map(|signal| signal.spectra_name.as_str())
                .collect::<Vec<_>>()),
        );
    }
    if candidate.axis_name != "wavelengths" {
        metadata.insert("axis_dataset".to_string(), json!(candidate.axis_name));
    }
    if candidate.layout.name != "samples_by_bands" {
        metadata.insert(
            "matrix_orientation".to_string(),
            json!(candidate.layout.name),
        );
    }
    if !root_attributes.is_empty() {
        metadata.insert("root_attributes".to_string(), json!(root_attributes));
    }
    if !group_attributes.is_empty() && candidate.group_path != "/" {
        metadata.insert("group_attributes".to_string(), json!(group_attributes));
    }
    let signal_units = signals
        .iter()
        .filter_map(|signal| {
            signal
                .signal_unit
                .as_ref()
                .map(|unit| (signal.signal_name.clone(), unit.clone()))
        })
        .collect::<BTreeMap<_, _>>();
    if signals.len() == 1 {
        if let Some(unit) = signals[0].signal_unit.as_ref() {
            metadata.insert("spectra_units".to_string(), json!(unit));
        }
    } else if !signal_units.is_empty() {
        metadata.insert("signal_units".to_string(), json!(signal_units));
    }
    metadata
}

fn unique_signal_name(base: String, names: &mut BTreeSet<String>) -> String {
    if names.insert(base.clone()) {
        return base;
    }
    let mut suffix = 2;
    loop {
        let candidate = format!("{base}_{suffix}");
        if names.insert(candidate.clone()) {
            return candidate;
        }
        suffix += 1;
    }
}

pub(crate) fn read_numeric_vec(dataset: &Dataset, context: &str) -> Result<Vec<f64>> {
    match dataset.dtype() {
        Datatype::FloatingPoint { size: 4, .. } => read_array_as_f64::<f32>(dataset, context),
        Datatype::FloatingPoint { size: 8, .. } => read_array_as_f64::<f64>(dataset, context),
        Datatype::FixedPoint {
            size: 1,
            signed: true,
            ..
        } => read_array_as_f64::<i8>(dataset, context),
        Datatype::FixedPoint {
            size: 1,
            signed: false,
            ..
        } => read_array_as_f64::<u8>(dataset, context),
        Datatype::FixedPoint {
            size: 2,
            signed: true,
            ..
        } => read_array_as_f64::<i16>(dataset, context),
        Datatype::FixedPoint {
            size: 2,
            signed: false,
            ..
        } => read_array_as_f64::<u16>(dataset, context),
        Datatype::FixedPoint {
            size: 4,
            signed: true,
            ..
        } => read_array_as_f64::<i32>(dataset, context),
        Datatype::FixedPoint {
            size: 4,
            signed: false,
            ..
        } => read_array_as_f64::<u32>(dataset, context),
        Datatype::FixedPoint {
            size: 8,
            signed: true,
            ..
        } => read_array_as_f64::<i64>(dataset, context),
        Datatype::FixedPoint {
            size: 8,
            signed: false,
            ..
        } => read_array_as_f64::<u64>(dataset, context),
        other => Err(Error::InvalidRecord(format!(
            "HDF5 {context} dataset has unsupported numeric dtype {other:?}"
        ))),
    }
}

fn read_array_as_f64<T>(dataset: &Dataset, context: &str) -> Result<Vec<f64>>
where
    T: H5Type + IntoF64,
{
    let array = dataset
        .read_array::<T>()
        .map_err(|error| Error::InvalidRecord(format!("HDF5 read error for {context}: {error}")))?;
    let values = array
        .as_slice_memory_order()
        .ok_or_else(|| Error::InvalidRecord(format!("HDF5 {context} array is not contiguous")))?;
    values.iter().cloned().map(IntoF64::into_f64).collect()
}

fn default_axis_unit(axis_name: &str, axis_kind: &AxisKind) -> String {
    match axis_kind {
        AxisKind::Wavenumber => "cm-1".to_string(),
        AxisKind::Wavelength => "nm".to_string(),
        AxisKind::Index if axis_name == "x" => "nm".to_string(),
        _ => String::new(),
    }
}

fn default_signal_label(spectra_name: &str) -> &'static str {
    let name = spectra_name.to_ascii_lowercase();
    if name.contains("reflect") {
        "reflectance"
    } else if name.contains("trans") {
        "transmittance"
    } else if name.contains("raw") || name.contains("count") {
        "raw_counts"
    } else if name.contains("intens") {
        "intensity"
    } else {
        "absorbance"
    }
}

fn is_axis_dataset_name(name: &str) -> bool {
    AXIS_DATASET_NAMES.contains(&name)
}

fn attr_string(dataset: &Dataset, name: &str) -> Option<String> {
    dataset.attribute(name).ok()?.read_string().ok()
}

fn attribute_map(attributes: Vec<Attribute>) -> BTreeMap<String, Value> {
    let mut out = BTreeMap::new();
    for attribute in attributes {
        if let Some(value) = attribute_value(&attribute) {
            out.insert(attribute.name.clone(), value);
        }
    }
    out
}

fn attribute_value(attribute: &Attribute) -> Option<Value> {
    if let Ok(value) = attribute.read_string() {
        return Some(json!(value));
    }
    if let Ok(values) = attribute.read_strings() {
        if !values.is_empty() {
            return Some(json!(values));
        }
    }
    if attribute.num_elements().ok() == Some(1) {
        if let Ok(value) = attribute.read_as_f64() {
            return Some(json!(value));
        }
    }
    if let Ok(values) = attribute.read_1d::<f64>() {
        return Some(json!(values));
    }
    if let Ok(values) = attribute.read_1d::<f32>() {
        return Some(json!(values.into_iter().map(f64::from).collect::<Vec<_>>()));
    }
    None
}

fn join_hdf5_path(parent: &str, child: &str) -> String {
    if parent == "/" {
        format!("/{child}")
    } else {
        format!("{parent}/{child}")
    }
}
