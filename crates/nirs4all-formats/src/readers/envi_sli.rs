use std::borrow::Cow;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use nirs4all_formats_core::{
    AxisKind, Confidence, Error, FormatProbe, Provenance, Result, SidecarResolver, SignalType,
    SourceFile, SpectralArray, SpectralAxis, SpectralRecord, RECORD_SCHEMA_VERSION,
};
use serde_json::json;

use crate::readers::util::normalize_key;
use crate::registry::{cube_pixels, cube_region, ReadOptions, SidecarRequirement};
use crate::sidecars::FsSidecars;
use crate::Reader;

pub struct EnviSliReader;

impl Reader for EnviSliReader {
    fn name(&self) -> &'static str {
        "nirs4all_formats::readers::envi_sli"
    }

    fn sniff(&self, head: &[u8], path: &Path) -> Option<FormatProbe> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        if ext == "hdr" {
            let text = String::from_utf8_lossy(head);
            return sniff_header(self.name(), &text);
        }
        if matches!(ext.as_str(), "sli" | "img" | "dat") {
            let header_path = path.with_extension("hdr");
            if let Ok(text) = std::fs::read_to_string(&header_path) {
                return sniff_header(self.name(), &text);
            }
            // Bytes-mode without filesystem fallback: defer to
            // `sniff_with_sidecars` for resolution.
            return None;
        }
        None
    }

    fn sidecar_requirements(&self, name: &Path, bytes: &[u8]) -> Vec<SidecarRequirement> {
        let ext = name
            .extension()
            .and_then(|value| value.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if matches!(ext.as_str(), "sli" | "img" | "dat") {
            let Some(header) = header_rel_for(name) else {
                return vec![];
            };
            return vec![SidecarRequirement::new(
                "envi",
                self.name(),
                "header",
                path_display(&header),
                true,
                "ENVI binary payloads need the same-stem .hdr header",
            )];
        }
        if ext != "hdr" {
            return vec![];
        }

        let text = String::from_utf8_lossy(bytes);
        let header = parse_envi_header(&text);
        let file_type = header_value(&header, "file type").unwrap_or_default();
        let fallback_exts = if file_type.eq_ignore_ascii_case("ENVI Standard") {
            vec!["img", "dat"]
        } else if file_type.eq_ignore_ascii_case("ENVI Spectral Library") {
            vec!["sli"]
        } else {
            return vec![];
        };
        if let Some(data_file) = header_value(&header, "data file") {
            return vec![SidecarRequirement::new(
                if file_type.eq_ignore_ascii_case("ENVI Standard") {
                    "envi-standard-cube"
                } else {
                    "envi-sli"
                },
                self.name(),
                "binary",
                data_file,
                true,
                "ENVI header declares its binary data file",
            )];
        }
        let Some(stem) = name.file_name().map(PathBuf::from) else {
            return vec![];
        };
        let alternatives = fallback_exts
            .iter()
            .map(|ext| path_display(&stem.with_extension(ext)))
            .collect::<Vec<_>>();
        let Some(path) = alternatives.first().cloned() else {
            return vec![];
        };
        vec![SidecarRequirement::new(
            if file_type.eq_ignore_ascii_case("ENVI Standard") {
                "envi-standard-cube"
            } else {
                "envi-sli"
            },
            self.name(),
            "binary",
            path,
            true,
            "ENVI header primary needs its binary payload next to it",
        )
        .with_alternatives(alternatives)]
    }

    fn sniff_with_sidecars(
        &self,
        head: &[u8],
        path: &Path,
        sidecars: &Arc<dyn SidecarResolver>,
    ) -> Option<FormatProbe> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        if ext == "hdr" {
            let text = String::from_utf8_lossy(head);
            return sniff_header(self.name(), &text);
        }
        if matches!(ext.as_str(), "sli" | "img" | "dat") {
            let rel = header_rel_for(path)?;
            let bytes = sidecars.read(&rel).ok()?;
            return sniff_header(self.name(), &String::from_utf8_lossy(&bytes));
        }
        None
    }

    fn read_path(&self, path: &Path) -> Result<Vec<SpectralRecord>> {
        self.read_path_with_options(path, &ReadOptions::default())
    }

    fn read_path_with_options(
        &self,
        path: &Path,
        options: &ReadOptions,
    ) -> Result<Vec<SpectralRecord>> {
        let base = path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        let sidecars: Arc<dyn SidecarResolver> = Arc::new(FsSidecars::new(base));
        let primary_bytes = std::fs::read(path).map_err(|source| Error::Io {
            path: path.to_path_buf(),
            source,
        })?;
        read_inner(self.name(), path, &primary_bytes, &sidecars, options)
    }

    fn read_bytes_with_sidecars(
        &self,
        name: &Path,
        bytes: &[u8],
        sidecars: &Arc<dyn SidecarResolver>,
        options: &ReadOptions,
    ) -> Result<Vec<SpectralRecord>> {
        read_inner(self.name(), name, bytes, sidecars, options)
    }
}

fn header_rel_for(name: &Path) -> Option<PathBuf> {
    Some(PathBuf::from(name.file_name()?).with_extension("hdr"))
}

fn path_display(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn read_inner(
    reader_name: &'static str,
    name: &Path,
    primary_bytes: &[u8],
    sidecars: &Arc<dyn SidecarResolver>,
    options: &ReadOptions,
) -> Result<Vec<SpectralRecord>> {
    let (header_rel, data_hint_rel) = paired_rel_paths(name)?;
    let header_is_primary = header_rel
        .file_name()
        .and_then(|n| n.to_str())
        .map(|hf| {
            name.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|nf| nf.eq_ignore_ascii_case(hf))
        })
        .unwrap_or(false);
    let header_bytes = if header_is_primary {
        primary_bytes.to_vec()
    } else {
        sidecars.read(&header_rel)?
    };
    let header_display_path = name
        .parent()
        .unwrap_or_else(|| Path::new(""))
        .join(&header_rel);
    let header_source = SourceFile::from_bytes(&header_display_path, &header_bytes, "header");
    let header_text = String::from_utf8_lossy(&header_bytes);
    let header = parse_envi_header(&header_text);

    let file_type = header_value(&header, "file type")
        .ok_or_else(|| Error::InvalidRecord("ENVI header missing file type".to_string()))?;
    if file_type.eq_ignore_ascii_case("ENVI Standard") {
        return read_standard_cube(
            reader_name,
            name,
            primary_bytes,
            header_is_primary,
            data_hint_rel,
            sidecars,
            header_source,
            &header,
            options,
        );
    }
    if options.has_reader_options() {
        return Err(Error::UnsupportedOptions {
            reader: "ENVI Spectral Library".to_string(),
        });
    }
    if !file_type.eq_ignore_ascii_case("ENVI Spectral Library") {
        return Err(Error::InvalidRecord(format!(
            "unsupported ENVI file type '{file_type}'; only ENVI Spectral Library or ENVI Standard are supported"
        )));
    }

    let samples = parse_usize(&header, "samples")?;
    let lines = parse_usize(&header, "lines")?;
    let bands = parse_usize(&header, "bands")?;
    if bands != 1 {
        return Err(Error::InvalidRecord(format!(
            "ENVI spectral library bands={bands}; only one-band SLI payloads are supported"
        )));
    }
    let interleave = header_value(&header, "interleave").unwrap_or("bsq");
    if !interleave.eq_ignore_ascii_case("bsq") {
        return Err(Error::InvalidRecord(format!(
            "ENVI SLI interleave '{interleave}' is not supported yet"
        )));
    }

    let data_type = parse_usize(&header, "data type")?;
    let byte_order = parse_usize(&header, "byte order")?;
    let header_offset = parse_header_offset(&header)?;
    let (data_bytes, data_display_path) = load_data_payload(
        name,
        primary_bytes,
        header_is_primary,
        data_hint_rel,
        sidecars,
        &header,
        &["sli", "SLI"],
    )?;
    let data_source = SourceFile::from_bytes(&data_display_path, &data_bytes, "binary");
    if data_bytes.len() < header_offset {
        return Err(Error::InvalidRecord(format!(
            "ENVI SLI header offset {header_offset} exceeds payload length {}",
            data_bytes.len()
        )));
    }

    let expected_values = samples
        .checked_mul(lines)
        .and_then(|value| value.checked_mul(bands))
        .ok_or_else(|| Error::InvalidRecord("ENVI SLI dimensions overflow".to_string()))?;
    let payload = &data_bytes[header_offset..];
    let (width, decode) = numeric_decoder(data_type, byte_order)?;
    let available_values = numeric_payload_len(payload, width)?;
    if available_values < expected_values {
        return Err(Error::InvalidRecord(format!(
            "ENVI SLI payload has {available_values} values; expected {expected_values}"
        )));
    }

    let mut warnings = Vec::new();
    if available_values > expected_values {
        warnings.push(format!(
            "envi_sli_payload_trailing_values:{}",
            available_values - expected_values
        ));
    }
    let declared_payload = &payload[..expected_values * width];
    let values = decode.collect(
        declared_payload.chunks_exact(width),
        expected_values,
        None,
        false,
    )?;

    let (axis_values, axis_unit, axis_kind) = axis_from_header(&header, samples, &mut warnings)?;
    let spectra_names = parse_list(header_value(&header, "spectra names").unwrap_or_default());
    let records = (0..lines)
        .map(|record_index| {
            let start = record_index * samples;
            let end = start + samples;
            let sample_id = spectra_names
                .get(record_index)
                .cloned()
                .unwrap_or_else(|| format!("spectrum_{record_index}"));
            make_record(
                reader_name,
                header_source.clone(),
                data_source.clone(),
                record_index,
                sample_id,
                &header,
                &axis_values,
                &axis_unit,
                axis_kind.clone(),
                values[start..end].to_vec(),
                warnings.clone(),
            )
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(records)
}

fn sniff_header(reader: &'static str, text: &str) -> Option<FormatProbe> {
    if !text.trim_start().starts_with("ENVI") {
        return None;
    }
    let header = parse_envi_header(text);
    let file_type = header_value(&header, "file type")?;
    if file_type.eq_ignore_ascii_case("ENVI Spectral Library") {
        Some(FormatProbe::new(
            "envi-sli",
            reader,
            Confidence::Definite,
            "ENVI Spectral Library header detected",
        ))
    } else if file_type.eq_ignore_ascii_case("ENVI Standard") {
        Some(FormatProbe::new(
            "envi-standard-cube",
            reader,
            Confidence::Definite,
            "ENVI Standard image cube header detected",
        ))
    } else {
        None
    }
}

fn paired_rel_paths(name: &Path) -> Result<(PathBuf, Option<PathBuf>)> {
    let ext = name
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let file_name = name
        .file_name()
        .ok_or_else(|| Error::InvalidRecord("ENVI primary has no file name".to_string()))?;
    let stem = PathBuf::from(file_name);
    match ext.as_str() {
        "hdr" => Ok((stem, None)),
        "sli" | "img" | "dat" => Ok((stem.with_extension("hdr"), Some(stem))),
        _ => Err(Error::UnsupportedFormat {
            path: name.to_path_buf(),
        }),
    }
}

fn load_data_payload<'a>(
    primary_name: &Path,
    primary_bytes: &'a [u8],
    header_is_primary: bool,
    data_hint_rel: Option<PathBuf>,
    sidecars: &Arc<dyn SidecarResolver>,
    header: &BTreeMap<String, String>,
    fallback_extensions: &[&str],
) -> Result<(Cow<'a, [u8]>, PathBuf)> {
    let base = primary_name
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from(""));
    let primary_rel = primary_name
        .file_name()
        .map(PathBuf::from)
        .unwrap_or_default();

    // If the primary file is the data file itself, use its bytes.
    if !header_is_primary {
        if let Some(hint) = &data_hint_rel {
            if hint == &primary_rel {
                return Ok((Cow::Borrowed(primary_bytes), base.join(hint)));
            }
        }
    }

    // Caller-provided hint.
    if let Some(hint) = data_hint_rel {
        let display = base.join(&hint);
        let bytes = sidecars.read(&hint)?;
        return Ok((Cow::Owned(bytes), display));
    }

    // Header may name a data file explicitly.
    if let Some(value) = header_value(header, "data file") {
        let rel = PathBuf::from(value);
        let display = if rel.is_absolute() {
            rel.clone()
        } else {
            base.join(&rel)
        };
        let bytes = sidecars.read(&rel)?;
        return Ok((Cow::Owned(bytes), display));
    }

    // Fallback: try common companion extensions next to the header.
    let stem = primary_rel.with_extension("");
    for extension in fallback_extensions {
        let candidate = stem.with_extension(extension);
        if sidecars.contains(&candidate) {
            let display = base.join(&candidate);
            let bytes = sidecars.read(&candidate)?;
            return Ok((Cow::Owned(bytes), display));
        }
    }
    Err(Error::UnsupportedSidecar {
        path: base.join(&primary_rel),
        reason: format!(
            "missing ENVI binary (expected one of: {})",
            fallback_extensions.join(", ")
        ),
    })
}

fn parse_envi_header(text: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let mut current_key: Option<String> = None;
    let mut current_value = String::new();

    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.eq_ignore_ascii_case("ENVI") {
            continue;
        }

        if let Some(key) = &current_key {
            if !current_value.is_empty() {
                current_value.push('\n');
            }
            current_value.push_str(line);
            if line.contains('}') {
                out.insert(key.clone(), strip_braces(&current_value));
                current_key = None;
                current_value.clear();
            }
            continue;
        }

        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = normalize_key(key);
        let value = value.trim();
        if value.starts_with('{') && !value.contains('}') {
            current_key = Some(key);
            current_value = value.to_string();
        } else {
            out.insert(key, strip_braces(value));
        }
    }

    if let Some(key) = current_key {
        out.insert(key, strip_braces(&current_value));
    }

    out
}

fn strip_braces(value: &str) -> String {
    let trimmed = value.trim();
    if trimmed.starts_with('{') && trimmed.ends_with('}') {
        trimmed[1..trimmed.len() - 1].trim().to_string()
    } else {
        trimmed.trim_matches('"').trim().to_string()
    }
}

fn header_value<'a>(header: &'a BTreeMap<String, String>, key: &str) -> Option<&'a str> {
    header.get(&normalize_key(key)).map(String::as_str)
}

fn parse_usize(header: &BTreeMap<String, String>, key: &str) -> Result<usize> {
    let value = header_value(header, key)
        .ok_or_else(|| Error::InvalidRecord(format!("ENVI header missing {key}")))?;
    value
        .trim()
        .parse::<usize>()
        .map_err(|_| Error::InvalidRecord(format!("invalid ENVI {key}: {value}")))
}

fn parse_header_offset(header: &BTreeMap<String, String>) -> Result<usize> {
    match header_value(header, "header offset") {
        Some(_) => parse_usize(header, "header offset"),
        None => Ok(0),
    }
}

// `resolve_data_path` was replaced by [`load_data_payload`] so the
// resolver can serve sidecars from disk or memory uniformly.

#[derive(Clone, Copy)]
enum EnviDecode {
    Plain(fn(&[u8]) -> f64),
    Wide(fn(&[u8]) -> i128),
}

impl EnviDecode {
    fn collect<'a>(
        self,
        chunks: impl Iterator<Item = &'a [u8]>,
        count: usize,
        ignore: Option<&IgnoreValue>,
        normalize_missing: bool,
    ) -> Result<Vec<f64>> {
        let mut values = Vec::with_capacity(count);
        // Select the precision policy once per output buffer.
        match self {
            Self::Plain(decode) if normalize_missing => values.extend(chunks.map(|bytes| {
                let value = decode(bytes);
                let ignored = ignore.is_some_and(|sentinel| match sentinel {
                    IgnoreValue::Decoded(sentinel) => value == *sentinel,
                    IgnoreValue::Encoded(sentinel) => bytes == &sentinel[..bytes.len()],
                });
                if value.is_finite() && !ignored {
                    value
                } else {
                    f64::NAN
                }
            })),
            Self::Plain(decode) => values.extend(chunks.map(decode)),
            Self::Wide(decode) => {
                let sentinel = match ignore {
                    Some(IgnoreValue::Encoded(sentinel)) => Some(sentinel),
                    _ => None,
                };
                for bytes in chunks {
                    if sentinel.is_some_and(|sentinel| bytes == sentinel) {
                        values.push(f64::NAN);
                        continue;
                    }
                    let integer = decode(bytes);
                    let value = integer as f64;
                    // Widen the comparison so rounding past i64::MAX/u64::MAX
                    // cannot saturate back to the original integer.
                    if value as i128 != integer {
                        return Err(Error::InvalidRecord(format!(
                            "ENVI 64-bit integer {integer} cannot be represented exactly as f64"
                        )));
                    }
                    values.push(value);
                }
            }
        }
        Ok(values)
    }
}

fn numeric_decoder(data_type: usize, byte_order: usize) -> Result<(usize, EnviDecode)> {
    macro_rules! decoder {
        ($type:ty, $representation:ident, $output:ty) => {{
            let decode = match byte_order {
                0 => EnviDecode::$representation(|bytes| {
                    <$type>::from_le_bytes(bytes.try_into().expect("chunk width")) as $output
                }),
                _ => EnviDecode::$representation(|bytes| {
                    <$type>::from_be_bytes(bytes.try_into().expect("chunk width")) as $output
                }),
            };
            (std::mem::size_of::<$type>(), decode)
        }};
    }
    let decoder = match data_type {
        1 => (1, EnviDecode::Plain(|bytes| f64::from(bytes[0]))),
        2 => decoder!(i16, Plain, f64),
        3 => decoder!(i32, Plain, f64),
        4 => decoder!(f32, Plain, f64),
        5 => decoder!(f64, Plain, f64),
        12 => decoder!(u16, Plain, f64),
        13 => decoder!(u32, Plain, f64),
        14 => decoder!(i64, Wide, i128),
        15 => decoder!(u64, Wide, i128),
        _ => {
            return Err(Error::InvalidRecord(format!(
                "ENVI data type {data_type} is not supported yet"
            )))
        }
    };
    if byte_order > 1 {
        return Err(Error::InvalidRecord(format!(
            "invalid ENVI byte order: {byte_order}"
        )));
    }
    Ok(decoder)
}

fn numeric_payload_len(payload: &[u8], width: usize) -> Result<usize> {
    if !payload.len().is_multiple_of(width) {
        return Err(Error::InvalidRecord(format!(
            "ENVI payload length {} is not aligned to {width}-byte values",
            payload.len()
        )));
    }
    Ok(payload.len() / width)
}

fn axis_from_header(
    header: &BTreeMap<String, String>,
    samples: usize,
    warnings: &mut Vec<String>,
) -> Result<(Vec<f64>, String, AxisKind)> {
    let (axis_unit, axis_kind) = axis_unit_kind(header_value(header, "wavelength units"));
    let Some(wavelengths) = header_value(header, "wavelength") else {
        warnings.push("envi_sli_missing_wavelength_axis_generated_index".to_string());
        return Ok((
            (0..samples).map(|value| value as f64).collect(),
            "index".to_string(),
            AxisKind::Index,
        ));
    };
    let axis_values = parse_list(wavelengths)
        .into_iter()
        .map(|value| {
            value
                .parse::<f64>()
                .map_err(|_| Error::InvalidRecord(format!("invalid ENVI wavelength: {value}")))
        })
        .collect::<Result<Vec<_>>>()?;
    if axis_values.len() != samples {
        return Err(Error::InvalidRecord(format!(
            "ENVI wavelength count {} does not match samples {samples}",
            axis_values.len()
        )));
    }
    Ok((axis_values, axis_unit, axis_kind))
}

fn axis_unit_kind(value: Option<&str>) -> (String, AxisKind) {
    let normalized = value.unwrap_or_default().trim().to_ascii_lowercase();
    if normalized.is_empty() {
        ("unknown".to_string(), AxisKind::Wavelength)
    } else if normalized.contains("nanometer") || normalized == "nm" {
        ("nm".to_string(), AxisKind::Wavelength)
    } else if normalized.contains("micrometer") || normalized.contains("um") {
        ("um".to_string(), AxisKind::Wavelength)
    } else if normalized.contains("wavenumber")
        || normalized.contains("cm-1")
        || normalized.contains("1/cm")
    {
        ("cm-1".to_string(), AxisKind::Wavenumber)
    } else {
        ("index".to_string(), AxisKind::Index)
    }
}

fn parse_list(value: &str) -> Vec<String> {
    value
        .lines()
        .flat_map(|line| line.split(','))
        .map(|item| item.trim().trim_matches('"').to_string())
        .filter(|item| !item.is_empty())
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn read_standard_cube(
    reader: &str,
    primary_name: &Path,
    primary_bytes: &[u8],
    header_is_primary: bool,
    data_hint_rel: Option<PathBuf>,
    sidecars: &Arc<dyn SidecarResolver>,
    header_source: SourceFile,
    header: &BTreeMap<String, String>,
    options: &ReadOptions,
) -> Result<Vec<SpectralRecord>> {
    let samples = parse_usize(header, "samples")?;
    let lines = parse_usize(header, "lines")?;
    let bands = parse_usize(header, "bands")?;
    let interleave = header_value(header, "interleave").unwrap_or("bsq");
    let interleave = interleave.trim().to_ascii_lowercase();
    if !matches!(interleave.as_str(), "bsq" | "bil" | "bip") {
        return Err(Error::InvalidRecord(format!(
            "ENVI Standard interleave '{interleave}' is not supported"
        )));
    }

    let data_type = parse_usize(header, "data type")?;
    let byte_order = parse_usize(header, "byte order")?;
    let header_offset = parse_header_offset(header)?;
    let (data_bytes, data_display_path) = load_data_payload(
        primary_name,
        primary_bytes,
        header_is_primary,
        data_hint_rel,
        sidecars,
        header,
        &["img", "IMG", "dat", "DAT"],
    )?;
    let data_source = SourceFile::from_bytes(&data_display_path, &data_bytes, "binary");
    if data_bytes.len() < header_offset {
        return Err(Error::InvalidRecord(format!(
            "ENVI Standard header offset {header_offset} exceeds payload length {}",
            data_bytes.len()
        )));
    }

    let expected_values = samples
        .checked_mul(lines)
        .and_then(|value| value.checked_mul(bands))
        .ok_or_else(|| Error::InvalidRecord("ENVI Standard dimensions overflow".to_string()))?;
    let payload = &data_bytes[header_offset..];
    let (width, decode) = numeric_decoder(data_type, byte_order)?;
    let available_values = numeric_payload_len(payload, width)?;
    if available_values < expected_values {
        return Err(Error::InvalidRecord(format!(
            "ENVI Standard payload has {available_values} values; expected {expected_values}"
        )));
    }

    let mut warnings = Vec::new();
    if available_values > expected_values {
        warnings.push(format!(
            "envi_standard_payload_trailing_values:{}",
            available_values - expected_values
        ));
    }
    let raw_ignore_value = header_value(header, "data ignore value");
    let ignore_value =
        raw_ignore_value.and_then(|raw| parse_ignore_value(raw, data_type, byte_order));
    let sentinel = ignore_value.as_ref().map(|(_, value)| value);
    let bytes_at = |row, col, band| {
        let index = cube_value_index(&interleave, samples, lines, bands, row, col, band) * width;
        &payload[index..index + width]
    };
    let (axis_values, axis_unit, axis_kind) = axis_from_header(header, bands, &mut warnings)?;
    let map_info = parse_map_info(header);
    if let Some(rotated) = map_info
        .as_ref()
        .filter(|info| info.has_unsupported_rotation)
    {
        let warning = if rotated.rotation.is_some() {
            "envi_standard_unsupported_map_rotation"
        } else {
            "envi_standard_invalid_map_rotation"
        };
        warnings.push(warning.to_string());
    }
    let raw_bad_band_list = header_value(header, "bbl");
    let bad_band_list = raw_bad_band_list.and_then(|value| {
        let flags = value
            .split(',')
            .map(parse_band_flag)
            .collect::<Option<Vec<u8>>>()?;
        (flags.len() == bands).then_some(flags)
    });
    if raw_bad_band_list.is_some() && bad_band_list.is_none() {
        warnings.push("envi_standard_invalid_bad_band_list".to_string());
    }
    if raw_ignore_value.is_some() && ignore_value.is_none() {
        warnings.push("envi_standard_invalid_data_ignore_value".to_string());
    }
    let mut envi = json!({
        "description": header_value(header, "description"),
        "file_type": header_value(header, "file type"),
        "samples": samples,
        "lines": lines,
        "bands": bands,
        "interleave": header_value(header, "interleave"),
        "data_type": data_type,
        "byte_order": byte_order,
        "wavelength_units": header_value(header, "wavelength units"),
        "sensor_type": header_value(header, "sensor type"),
        "map_info": header_value(header, "map info"),
        "map_info_parsed": map_info.as_ref().map(EnviMapInfo::as_json),
        "coordinate_system_string": header_value(header, "coordinate system string"),
    });
    if let Some(value) = raw_ignore_value {
        envi["data_ignore_value_raw"] = json!(value);
        envi["data_ignore_value"] = json!(ignore_value.as_ref().map(|(value, _)| value));
    }
    if let Some(raw) = raw_bad_band_list {
        envi["bbl_raw"] = json!(raw);
        envi["bbl"] = json!(bad_band_list);
    }

    if options.single_record_cube {
        let (row_range, col_range) = cube_region(options, lines, samples, "ENVI Standard cube")?;
        let n_rows = row_range.len();
        let n_cols = col_range.len();
        let voxels = row_range.clone().flat_map(|row| {
            col_range
                .clone()
                .flat_map(move |col| (0..bands).map(move |band| bytes_at(row, col, band)))
        });
        let cube = decode.collect(voxels, n_rows * n_cols * bands, sentinel, true)?;
        let axis = SpectralAxis::new(axis_values.clone(), axis_unit.clone(), axis_kind.clone())?;
        let row_coord = SpectralAxis::new(
            row_range.clone().map(|r| r as f64).collect(),
            "pixel",
            AxisKind::Index,
        )?;
        let col_coord = SpectralAxis::new(
            col_range.clone().map(|c| c as f64).collect(),
            "pixel",
            AxisKind::Index,
        )?;
        let mut coords = BTreeMap::new();
        coords.insert("row".to_string(), row_coord);
        coords.insert("col".to_string(), col_coord);
        let signal = SpectralArray::new_nd(
            vec![n_rows, n_cols, bands],
            vec!["row".to_string(), "col".to_string(), "x".to_string()],
            axis,
            coords,
            cube,
            SignalType::Unknown,
            None,
            "spectrum",
            "file",
        )?;
        let mut signals = BTreeMap::new();
        signals.insert("spectrum".to_string(), signal);
        let mut metadata = BTreeMap::new();
        metadata.insert("samples".to_string(), json!(samples));
        metadata.insert("lines".to_string(), json!(lines));
        metadata.insert("bands".to_string(), json!(bands));
        metadata.insert("interleave".to_string(), json!(interleave));
        metadata.insert("spatial_unit".to_string(), json!("pixel"));
        metadata.insert("envi".to_string(), envi);
        if let Some(map_info) = map_info.as_ref() {
            map_info.insert_metadata(&mut metadata);
        }
        let record = SpectralRecord {
            signals,
            signal_type: SignalType::Unknown,
            targets: BTreeMap::new(),
            metadata,
            provenance: Provenance {
                format: "envi-standard-cube".to_string(),
                reader: reader.to_string(),
                reader_version: env!("CARGO_PKG_VERSION").to_string(),
                sources: vec![header_source, data_source],
                parsed_at_utc: None,
                record_schema_version: RECORD_SCHEMA_VERSION.to_string(),
                warnings,
            },
            quality_flags: Vec::new(),
        };
        record.validate_envelope()?;
        return Ok(vec![record]);
    }

    let pixels = cube_pixels(options, lines, samples, "ENVI Standard cube")?;

    let mut records = Vec::with_capacity(pixels.len());
    for (row, col) in pixels {
        let voxels = (0..bands).map(|band| bytes_at(row, col, band));
        let spectrum = decode.collect(voxels, bands, sentinel, true)?;
        records.push(make_cube_record(
            reader,
            header_source.clone(),
            data_source.clone(),
            row * samples + col,
            row,
            col,
            &envi,
            map_info.as_ref(),
            &axis_values,
            &axis_unit,
            axis_kind.clone(),
            spectrum,
            warnings.clone(),
        )?);
    }
    Ok(records)
}

#[allow(clippy::too_many_arguments)]
fn cube_value_index(
    interleave: &str,
    samples: usize,
    lines: usize,
    bands: usize,
    row: usize,
    col: usize,
    band: usize,
) -> usize {
    match interleave {
        "bsq" => band * lines * samples + row * samples + col,
        "bil" => row * bands * samples + band * samples + col,
        "bip" => row * samples * bands + col * bands + band,
        _ => unreachable!("interleave checked above"),
    }
}

#[allow(clippy::too_many_arguments)]
fn make_cube_record(
    reader: &str,
    header_source: SourceFile,
    data_source: SourceFile,
    record_index: usize,
    row: usize,
    col: usize,
    envi: &serde_json::Value,
    map_info: Option<&EnviMapInfo>,
    axis_values: &[f64],
    axis_unit: &str,
    axis_kind: AxisKind,
    values: Vec<f64>,
    warnings: Vec<String>,
) -> Result<SpectralRecord> {
    let axis = SpectralAxis::new(axis_values.to_vec(), axis_unit, axis_kind)?;
    let signal = SpectralArray::new(
        axis,
        values,
        vec!["x".to_string()],
        SignalType::Unknown,
        None,
        "spectrum",
        "file",
    )?;
    let mut signals = BTreeMap::new();
    signals.insert("spectrum".to_string(), signal);

    let sample_id = format!("pixel_y{row}_x{col}");
    let mut metadata = BTreeMap::new();
    metadata.insert("sample_id".to_string(), json!(sample_id));
    metadata.insert("pixel_x".to_string(), json!(col));
    metadata.insert("pixel_y".to_string(), json!(row));
    if let Some(map_info) = map_info {
        map_info.insert_metadata(&mut metadata);
        if let Some((spatial_x, spatial_y)) = map_info.coordinates(col, row) {
            metadata.insert("spatial_x".to_string(), json!(spatial_x));
            metadata.insert("spatial_y".to_string(), json!(spatial_y));
            metadata.insert("spatial_unit".to_string(), json!(map_info.unit));
            metadata.insert("map_axis_order".to_string(), json!("row_slowest_x_fastest"));
        }
    }
    let mut envi = envi.clone();
    envi["record_index"] = json!(record_index);
    metadata.insert("envi".to_string(), envi);

    let record = SpectralRecord {
        signals,
        signal_type: SignalType::Unknown,
        targets: BTreeMap::new(),
        metadata,
        provenance: Provenance {
            format: "envi-standard-cube".to_string(),
            reader: reader.to_string(),
            reader_version: env!("CARGO_PKG_VERSION").to_string(),
            sources: vec![header_source, data_source],
            parsed_at_utc: None,
            record_schema_version: RECORD_SCHEMA_VERSION.to_string(),
            warnings,
        },
        quality_flags: Vec::new(),
    };
    record.validate_envelope()?;
    Ok(record)
}

enum IgnoreValue {
    Decoded(f64),
    Encoded([u8; 8]),
}

fn parse_ignore_value(
    raw: &str,
    data_type: usize,
    byte_order: usize,
) -> Option<(serde_json::Value, IgnoreValue)> {
    macro_rules! integer_sentinel {
        ($type:ty) => {{
            let value = <$type>::try_from(parse_exact_integer(raw)?).ok()?;
            let bytes = if byte_order == 0 {
                value.to_le_bytes()
            } else {
                value.to_be_bytes()
            };
            let mut sentinel = [0; 8];
            sentinel[..bytes.len()].copy_from_slice(&bytes);
            (json!(value), IgnoreValue::Encoded(sentinel))
        }};
    }

    Some(match data_type {
        1 => integer_sentinel!(u8),
        2 => integer_sentinel!(i16),
        3 => integer_sentinel!(i32),
        12 => integer_sentinel!(u16),
        13 => integer_sentinel!(u32),
        // Adjacent source integers may decode to the same f64 above 2^53.
        14 => integer_sentinel!(i64),
        15 => integer_sentinel!(u64),
        4 => {
            let value = f64::from(raw.parse::<f32>().ok()?);
            (json!(value), IgnoreValue::Decoded(value))
        }
        5 => {
            let value = raw.parse::<f64>().ok()?;
            (json!(value), IgnoreValue::Decoded(value))
        }
        _ => return None,
    })
}

fn parse_band_flag(raw: &str) -> Option<u8> {
    match parse_exact_integer(raw)? {
        0 => Some(0),
        1 => Some(1),
        _ => None,
    }
}

/// Parse decimal and scientific spellings of integer header fields exactly.
fn parse_exact_integer(raw: &str) -> Option<i128> {
    let raw = raw.trim();
    if let Ok(value) = raw.parse() {
        return Some(value);
    }
    let (mantissa, exponent) = match raw.split_once(['e', 'E']) {
        Some((mantissa, exponent)) => (mantissa, exponent.parse::<i32>().ok()?),
        None => (raw, 0),
    };
    let unsigned = mantissa.strip_prefix(['+', '-']).unwrap_or(mantissa);
    let (whole, fraction) = unsigned.split_once('.').unwrap_or((unsigned, ""));
    let digit_count = whole.len() + fraction.len();
    if digit_count == 0 {
        return None;
    }
    // Move the decimal point without scaling or rounding any fractional digit.
    let point = i64::try_from(whole.len())
        .ok()?
        .checked_add(i64::from(exponent))?;
    let integer_digits = usize::try_from(point.max(0)).ok()?;
    let mut magnitude = 0_i128;
    for (index, digit) in whole.bytes().chain(fraction.bytes()).enumerate() {
        let digit = i128::from(char::from(digit).to_digit(10)?);
        if index < integer_digits {
            magnitude = magnitude.checked_mul(10)?.checked_add(digit)?;
        } else if digit != 0 {
            return None;
        }
    }
    if magnitude != 0 && integer_digits > digit_count {
        let zeros = u32::try_from(integer_digits - digit_count).ok()?;
        magnitude = magnitude.checked_mul(10_i128.checked_pow(zeros)?)?;
    }
    Some(if mantissa.starts_with('-') {
        -magnitude
    } else {
        magnitude
    })
}

#[derive(Debug)]
struct EnviMapInfo {
    projection: String,
    ref_pixel_x: f64,
    ref_pixel_y: f64,
    ref_map_x: f64,
    ref_map_y: f64,
    pixel_size_x: f64,
    pixel_size_y: f64,
    zone: Option<String>,
    hemisphere: Option<String>,
    datum: Option<String>,
    unit: String,
    raw_unit: Option<String>,
    rotation: Option<f64>,
    has_unsupported_rotation: bool,
}

impl EnviMapInfo {
    fn coordinates(&self, col: usize, row: usize) -> Option<(f64, f64)> {
        if self.has_unsupported_rotation {
            return None;
        }
        let spatial_x = self.ref_map_x + (col as f64 + 1.0 - self.ref_pixel_x) * self.pixel_size_x;
        let spatial_y = self.ref_map_y - (row as f64 + 1.0 - self.ref_pixel_y) * self.pixel_size_y;
        (spatial_x.is_finite() && spatial_y.is_finite()).then_some((spatial_x, spatial_y))
    }

    fn insert_metadata(&self, metadata: &mut BTreeMap<String, serde_json::Value>) {
        metadata.insert("map_projection".to_string(), json!(self.projection));
        metadata.insert("map_ref_pixel_x".to_string(), json!(self.ref_pixel_x));
        metadata.insert("map_ref_pixel_y".to_string(), json!(self.ref_pixel_y));
        metadata.insert("map_ref_x".to_string(), json!(self.ref_map_x));
        metadata.insert("map_ref_y".to_string(), json!(self.ref_map_y));
        metadata.insert("map_pixel_size_x".to_string(), json!(self.pixel_size_x));
        metadata.insert("map_pixel_size_y".to_string(), json!(self.pixel_size_y));
        metadata.insert("map_unit".to_string(), json!(self.unit));
        if let Some(rotation) = self.rotation {
            metadata.insert("map_rotation_degrees".to_string(), json!(rotation));
        }
        for (key, value) in [
            ("map_zone", &self.zone),
            ("map_hemisphere", &self.hemisphere),
            ("map_datum", &self.datum),
        ] {
            if let Some(value) = value {
                metadata.insert(key.to_string(), json!(value));
            }
        }
    }

    fn as_json(&self) -> serde_json::Value {
        json!({
            "projection": &self.projection,
            "ref_pixel_x": self.ref_pixel_x,
            "ref_pixel_y": self.ref_pixel_y,
            "ref_map_x": self.ref_map_x,
            "ref_map_y": self.ref_map_y,
            "pixel_size_x": self.pixel_size_x,
            "pixel_size_y": self.pixel_size_y,
            "zone": &self.zone,
            "hemisphere": &self.hemisphere,
            "datum": &self.datum,
            "unit": &self.unit,
            "raw_unit": &self.raw_unit,
            "rotation_degrees": self.rotation,
        })
    }
}

fn parse_map_info(header: &BTreeMap<String, String>) -> Option<EnviMapInfo> {
    let values = parse_list(header_value(header, "map info")?);
    if values.len() < 7 {
        return None;
    }
    let option = |name| {
        values.iter().find_map(|value| {
            let (key, raw) = value.split_once('=')?;
            normalize_key(key).eq(name).then(|| raw.trim())
        })
    };
    let raw_unit = option("units").map(str::to_string);
    let raw_rotation = option("rotation");
    let rotation = raw_rotation
        .and_then(|value| value.parse::<f64>().ok())
        .filter(|value| value.is_finite());
    let unit = raw_unit
        .as_deref()
        .map(normalize_spatial_unit)
        .unwrap_or_else(|| "unknown".to_string());
    let projection = values.first()?.to_string();
    let positional = |index| {
        values
            .get(index)
            .filter(|value: &&String| !value.contains('='))
            .cloned()
    };
    let (zone, hemisphere, datum) = if projection.eq_ignore_ascii_case("UTM") {
        (positional(7), positional(8), positional(9))
    } else if projection.eq_ignore_ascii_case("Geographic Lat/Lon") {
        (None, None, positional(7))
    } else {
        (None, None, None)
    };
    Some(EnviMapInfo {
        projection,
        ref_pixel_x: values.get(1)?.parse::<f64>().ok()?,
        ref_pixel_y: values.get(2)?.parse::<f64>().ok()?,
        ref_map_x: values.get(3)?.parse::<f64>().ok()?,
        ref_map_y: values.get(4)?.parse::<f64>().ok()?,
        pixel_size_x: values.get(5)?.parse::<f64>().ok()?,
        pixel_size_y: values.get(6)?.parse::<f64>().ok()?,
        zone,
        hemisphere,
        datum,
        unit,
        raw_unit,
        rotation,
        has_unsupported_rotation: raw_rotation.is_some() && rotation != Some(0.0),
    })
}

fn normalize_spatial_unit(value: &str) -> String {
    match value.trim().to_ascii_lowercase().as_str() {
        "m" | "meter" | "meters" | "metre" | "metres" => "m".to_string(),
        "ft" | "foot" | "feet" => "ft".to_string(),
        "degree" | "degrees" => "degree".to_string(),
        _ => value.trim().to_string(),
    }
}

#[allow(clippy::too_many_arguments)]
fn make_record(
    reader: &str,
    header_source: SourceFile,
    data_source: SourceFile,
    record_index: usize,
    sample_id: String,
    header: &BTreeMap<String, String>,
    axis_values: &[f64],
    axis_unit: &str,
    axis_kind: AxisKind,
    values: Vec<f64>,
    warnings: Vec<String>,
) -> Result<SpectralRecord> {
    let axis = SpectralAxis::new(axis_values.to_vec(), axis_unit, axis_kind)?;
    let signal = SpectralArray::new(
        axis,
        values,
        vec!["x".to_string()],
        SignalType::Unknown,
        None,
        "spectrum",
        "file",
    )?;
    let mut signals = BTreeMap::new();
    signals.insert("spectrum".to_string(), signal);

    let mut metadata = BTreeMap::new();
    metadata.insert("sample_id".to_string(), json!(sample_id));
    metadata.insert(
        "envi".to_string(),
        json!({
            "record_index": record_index,
            "description": header_value(header, "description"),
            "file_type": header_value(header, "file type"),
            "samples": header_value(header, "samples").and_then(|value| value.parse::<usize>().ok()),
            "lines": header_value(header, "lines").and_then(|value| value.parse::<usize>().ok()),
            "bands": header_value(header, "bands").and_then(|value| value.parse::<usize>().ok()),
            "interleave": header_value(header, "interleave"),
            "data_type": header_value(header, "data type").and_then(|value| value.parse::<usize>().ok()),
            "byte_order": header_value(header, "byte order").and_then(|value| value.parse::<usize>().ok()),
            "wavelength_units": header_value(header, "wavelength units"),
            "sensor_type": header_value(header, "sensor type"),
        }),
    );

    let record = SpectralRecord {
        signals,
        signal_type: SignalType::Unknown,
        targets: BTreeMap::new(),
        metadata,
        provenance: Provenance {
            format: "envi-sli".to_string(),
            reader: reader.to_string(),
            reader_version: env!("CARGO_PKG_VERSION").to_string(),
            sources: vec![header_source, data_source],
            parsed_at_utc: None,
            record_schema_version: RECORD_SCHEMA_VERSION.to_string(),
            warnings,
        },
        quality_flags: Vec::new(),
    };
    record.validate_envelope()?;
    Ok(record)
}
