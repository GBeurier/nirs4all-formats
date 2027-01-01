//! The reusable range source and calibration metadata for ENVI Standard scenes.

use super::{
    binary_relative_path, header_value, paired_rel_paths, parse_bad_band_list, parse_envi_header,
    parse_exact_integer, parse_usize, CubeAddressSpace, CubeLayout, EnviInterleave, StandardCube,
    CUBE_CONTEXT, CUBE_EXTENSIONS, READER,
};
use crate::readers::util::label_has_micrometer_unit;
use crate::registry::cube_region;
use crate::{
    CubeWindow, Error, FsSidecars, ReadOptions, Result, SidecarResolver, SourceFile, SpectralRecord,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::ops::Range;
use std::path::Path;

const CHUNK_BYTES: usize = 1024 * 1024;

/// Byte order of the stored ENVI measurements.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EnviByteOrder {
    Little,
    Big,
}

impl EnviByteOrder {
    fn code(self) -> usize {
        match self {
            Self::Little => 0,
            Self::Big => 1,
        }
    }
}

/// Required characteristics of an explicitly paired raster.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EnviLayoutExpectation {
    pub interleave: EnviInterleave,
    /// Numeric ENVI data type code, for example 12 for unsigned 16-bit integers.
    pub data_type: usize,
    pub byte_order: EnviByteOrder,
    pub header_offset: u64,
    /// Require the declared offset plus exactly the number of bytes occupied by the raster.
    pub exact_length: bool,
}

/// Admission and decoding options for explicitly paired ENVI raster inputs.
///
/// The default matches [`EnviScene::new`]. Variants require explicit opt-in.
/// Configuration does not affect the ENVI reader registry or file detection.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct EnviSceneOptions {
    /// Require matching layout, including an explicit interleave and header offset.
    pub expected_layout: Option<EnviLayoutExpectation>,
    /// Accept `file type = ENVI` for band-interleaved-by-line rasters.
    pub allow_bil_envi_alias: bool,
    /// Use little endian when a BIL unsigned 16-bit raster omits its byte-order field.
    /// A declared order remains authoritative and must match any expected layout.
    pub allow_bil_u16_missing_byte_order: bool,
    /// Keep a declared zero sentinel as a raw count in a BSQ unsigned 16-bit raster.
    /// This mode refuses other layouts or conflicting sentinel declarations.
    pub preserve_bsq_u16_zero: bool,
}

/// Declared ENVI Standard measurement metadata in source band order.
///
/// A missing field is `None`. Values are descriptors for the stored
/// measurements. They are never applied to decoded voxels.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct EnviCalibration {
    pub data_gain_values: Option<Vec<f64>>,
    pub data_offset_values: Option<Vec<f64>>,
    pub data_reflectance_gain_values: Option<Vec<f64>>,
    pub data_reflectance_offset_values: Option<Vec<f64>>,
    pub reflectance_scale_factor: Option<f64>,
    pub fwhm: Option<Vec<f64>>,
    pub wavelength: Option<Vec<f64>>,
    pub wavelength_units: Option<String>,
    pub data_units: Option<String>,
    /// Band-use flags. Zero means bad and one means good.
    pub bad_band_list: Option<Vec<u8>>,
}

/// Read declared calibration from ENVI Standard header bytes without a companion.
///
/// Declared numeric vectors require one finite value per band. A reflectance
/// scale factor must be finite and positive. Malformed declarations identify the
/// offending field. No values are inferred for absent fields.
pub fn read_envi_calibration(header_bytes: &[u8]) -> Result<EnviCalibration> {
    let header = standard_header(header_bytes, false)?;
    let bands = parse_usize(&header, "bands")?;
    EnviCalibration::from_header(&header, bands).map_err(Error::InvalidRecord)
}

impl EnviCalibration {
    fn from_header(
        header: &BTreeMap<String, String>,
        bands: usize,
    ) -> std::result::Result<Self, String> {
        let optional = |key| header_value(header, key);
        let finite = |value: &str| value.trim().parse::<f64>().ok().filter(|v| v.is_finite());
        let vector = |key| {
            optional(key)
                .map(|raw| {
                    let values = raw
                        .split(',')
                        .map(|value| finite(value.trim().trim_matches('"')))
                        .collect::<Option<Vec<_>>>()
                        .filter(|values| values.len() == bands);
                    values.ok_or_else(|| {
                        format!("invalid ENVI {key}: expected {bands} finite band values")
                    })
                })
                .transpose()
        };
        Ok(Self {
            data_gain_values: vector("data gain values")?,
            data_offset_values: vector("data offset values")?,
            data_reflectance_gain_values: vector("data reflectance gain values")?,
            data_reflectance_offset_values: vector("data reflectance offset values")?,
            reflectance_scale_factor: optional("reflectance scale factor")
                .map(|raw| {
                    finite(raw).filter(|v| *v > 0.0).ok_or_else(|| {
                        "invalid ENVI reflectance scale factor: expected a finite positive value"
                            .to_string()
                    })
                })
                .transpose()?,
            fwhm: vector("fwhm")?,
            wavelength: vector("wavelength")?,
            wavelength_units: optional("wavelength units").map(wavelength_unit),
            data_units: optional("data units").map(str::to_owned),
            bad_band_list: optional("bbl")
                .map(|raw| {
                    parse_bad_band_list(raw, bands).ok_or_else(|| {
                        format!("invalid ENVI bbl: expected {bands} band flags of 0 or 1")
                    })
                })
                .transpose()?,
        })
    }
}

fn wavelength_unit(raw: &str) -> String {
    let lower = raw.to_ascii_lowercase();
    let canonical = match lower.as_str() {
        "nanometer" | "nanometers" | "nm" => "nm",
        "wavenumber" | "wavenumbers" | "cm-1" | "1/cm" => "cm-1",
        unit if label_has_micrometer_unit(unit) => "um",
        _ => raw,
    };
    canonical.to_owned()
}

fn standard_header(bytes: &[u8], allow_bil_envi_alias: bool) -> Result<BTreeMap<String, String>> {
    let text = String::from_utf8_lossy(bytes);
    let header = parse_envi_header(&text);
    let accepted = header_value(&header, "file type").is_some_and(|kind| {
        kind.eq_ignore_ascii_case("ENVI Standard")
            || (allow_bil_envi_alias
                && kind.eq_ignore_ascii_case("ENVI")
                && header_value(&header, "interleave")
                    .is_some_and(|value| value.eq_ignore_ascii_case("bil")))
    });
    if text.trim_start().starts_with("ENVI") && accepted {
        Ok(header)
    } else {
        Err(Error::InvalidRecord(
            "range access and calibration metadata require an ENVI Standard header".to_string(),
        ))
    }
}

/// A bound ENVI Standard cube that reads rectangular windows from a seekable source.
///
/// The header, byte layout and full-source provenance are admitted once. The
/// source must expose the same immutable bytes for the lifetime of the scene.
/// The scene reads only the stored voxels of each requested window after admission.
pub struct EnviScene<S> {
    source: S,
    cube: StandardCube,
    calibration: std::result::Result<EnviCalibration, String>,
    header_source: SourceFile,
    binary_source: SourceFile,
}

impl<S: Read + Seek> EnviScene<S> {
    /// Bind an explicitly paired header and companion.
    ///
    /// The paths label provenance for inputs already paired by the caller.
    /// The companion is hashed once in bounded chunks to retain the same full
    /// binary SHA-256 as the ordinary reader.
    pub fn new(
        header_path: &Path,
        header_bytes: &[u8],
        binary_path: &Path,
        source: S,
    ) -> Result<Self> {
        Self::new_with_options(
            header_path,
            header_bytes,
            binary_path,
            source,
            &EnviSceneOptions::default(),
        )
    }

    /// Bind an explicitly paired raster with caller-supplied admission options.
    ///
    /// The original header and full companion are fingerprinted for provenance.
    pub fn new_with_options(
        header_path: &Path,
        header_bytes: &[u8],
        binary_path: &Path,
        source: S,
        options: &EnviSceneOptions,
    ) -> Result<Self> {
        let header = standard_header(header_bytes, options.allow_bil_envi_alias)?;
        Self::bind(
            header_path,
            header_bytes,
            binary_path,
            source,
            &header,
            None,
            options,
        )
    }

    /// Bind the same immutable companion using a SHA-256 previously verified by the caller.
    ///
    /// The caller attests that the digest covers the entire source, including
    /// header offset and trailing bytes. Layout and extent are checked here.
    /// This operation reads no companion bytes before the first window request.
    pub fn with_verified_sha256(
        header_path: &Path,
        header_bytes: &[u8],
        binary_path: &Path,
        source: S,
        sha256: [u8; 32],
    ) -> Result<Self> {
        Self::with_verified_sha256_and_options(
            header_path,
            header_bytes,
            binary_path,
            source,
            sha256,
            &EnviSceneOptions::default(),
        )
    }

    /// Bind an explicitly paired raster and attest a verified companion digest.
    ///
    /// The digest must cover all companion bytes. Admission reads only the length
    /// of the companion, and applies the same checks as [`Self::new_with_options`].
    pub fn with_verified_sha256_and_options(
        header_path: &Path,
        header_bytes: &[u8],
        binary_path: &Path,
        source: S,
        sha256: [u8; 32],
        options: &EnviSceneOptions,
    ) -> Result<Self> {
        let header = standard_header(header_bytes, options.allow_bil_envi_alias)?;
        Self::bind(
            header_path,
            header_bytes,
            binary_path,
            source,
            &header,
            Some(sha256),
            options,
        )
    }

    fn bind(
        header_path: &Path,
        header_bytes: &[u8],
        binary_path: &Path,
        mut source: S,
        header: &BTreeMap<String, String>,
        verified_sha256: Option<[u8; 32]>,
        options: &EnviSceneOptions,
    ) -> Result<Self> {
        let io_error = |source| Error::Io {
            path: binary_path.to_path_buf(),
            source,
        };
        let layout = CubeLayout::from_header(
            header,
            CubeAddressSpace::Seekable,
            options.allow_bil_u16_missing_byte_order,
        )?;
        if let Some(expected) = &options.expected_layout {
            expect_layout(header, &layout, expected)?;
        }
        let binary_len = source.seek(SeekFrom::End(0)).map_err(io_error)?;
        let mut cube = StandardCube::new(
            header,
            layout,
            binary_len,
            options
                .expected_layout
                .is_some_and(|layout| layout.exact_length),
        )?;
        if header_value(header, "file type").is_some_and(|kind| kind.eq_ignore_ascii_case("ENVI")) {
            cube.warnings.push("envi_bil_file_type_alias".into());
        }
        if header_value(header, "byte order").is_none() {
            cube.warnings
                .push("envi_bil_u16_defaulted_little_endian".into());
        }
        if options.preserve_bsq_u16_zero {
            preserve_zero(header, &mut cube)?;
        }
        let calibration = EnviCalibration::from_header(header, cube.layout.bands);
        let digest = match verified_sha256 {
            Some(digest) => digest,
            None => hash_source(&mut source, binary_len).map_err(io_error)?,
        };
        let binary_source = SourceFile {
            path: binary_path.to_string_lossy().into_owned(),
            archive: None,
            sha256: digest.iter().map(|byte| format!("{byte:02x}")).collect(),
            role: "binary".to_string(),
        };
        Ok(Self {
            source,
            cube,
            calibration,
            header_source: SourceFile::from_bytes(header_path, header_bytes, "header"),
            binary_source,
        })
    }

    /// Return the original extent as `[rows, columns, bands]`.
    pub fn shape(&self) -> [usize; 3] {
        let layout = &self.cube.layout;
        [layout.lines, layout.samples, layout.bands]
    }

    /// Return the requested extent as `[rows, columns, bands]` without reading voxels.
    pub fn window_shape(&self, window: &CubeWindow) -> Result<[usize; 3]> {
        let (rows, cols) = self.region(window)?;
        Ok([rows.len(), cols.len(), self.cube.layout.bands])
    }

    /// Return typed calibration, reporting malformed declarations independently of voxel reads.
    pub fn calibration(&self) -> Result<&EnviCalibration> {
        self.calibration
            .as_ref()
            .map_err(|error| Error::InvalidRecord(error.clone()))
    }

    /// Read one window as a dense record with original pixel coordinates and band order.
    ///
    /// By default, voxels use the same values and missingness as the ordinary ENVI
    /// decoder. Output is C-order, with bands contiguous for each pixel.
    pub fn read_window(&mut self, window: CubeWindow) -> Result<SpectralRecord> {
        let (rows, cols) = self.region(&window)?;
        let bands = self.cube.layout.bands;
        let row_values = cols.len().checked_mul(bands).ok_or_else(window_too_large)?;
        let voxel_count = rows
            .len()
            .checked_mul(row_values)
            .ok_or_else(window_too_large)?;
        let mut voxels = Vec::new();
        voxels
            .try_reserve_exact(voxel_count)
            .map_err(|_| window_too_large())?;
        voxels.resize(voxel_count, 0.0);

        let interleave = self.cube.layout.interleave;
        let width = self.cube.width;
        let span_values = match interleave {
            EnviInterleave::Bip => row_values,
            EnviInterleave::Bsq | EnviInterleave::Bil => cols.len(),
        };
        let mut scratch = vec![0; span_values.min(CHUNK_BYTES / width) * width];
        let mut read_band_row = |scene: &mut Self, row: usize, band: usize| {
            let start = (row - rows.start) * row_values;
            let destinations = voxels[start + band..start + row_values]
                .iter_mut()
                .step_by(bands);
            scene.read_span(&mut scratch, row, cols.start, band, destinations)
        };
        match interleave {
            EnviInterleave::Bsq => {
                for band in 0..bands {
                    for row in rows.clone() {
                        read_band_row(self, row, band)?;
                    }
                }
            }
            EnviInterleave::Bil => {
                for row in rows.clone() {
                    for band in 0..bands {
                        read_band_row(self, row, band)?;
                    }
                }
            }
            EnviInterleave::Bip => {
                for (row, destinations) in rows.clone().zip(voxels.chunks_exact_mut(row_values)) {
                    self.read_span(&mut scratch, row, cols.start, 0, destinations.iter_mut())?;
                }
            }
        }
        self.cube.make_dense_record(
            READER,
            self.header_source.clone(),
            self.binary_source.clone(),
            rows,
            cols,
            voxels,
        )
    }

    fn region(&self, window: &CubeWindow) -> Result<(Range<usize>, Range<usize>)> {
        let [lines, samples, bands] = self.shape();
        if bands == 0 {
            return Err(Error::InvalidRecord(
                "ENVI Standard cube has no bands".to_string(),
            ));
        }
        let options = ReadOptions::default().with_cube_window(window.clone());
        cube_region(&options, lines, samples, CUBE_CONTEXT)
    }

    fn read_span<'a>(
        &mut self,
        scratch: &mut [u8],
        row: usize,
        col: usize,
        band: usize,
        mut values: impl ExactSizeIterator<Item = &'a mut f64>,
    ) -> Result<()> {
        let io_error = |source| Error::Io {
            path: self.binary_source.path.clone().into(),
            source,
        };
        let offset = self.cube.byte_index(row, col, band);
        let width = self.cube.width;
        self.source
            .seek(SeekFrom::Start(offset))
            .map_err(io_error)?;
        while values.len() > 0 {
            let byte_len = values.len().min(scratch.len() / width) * width;
            let chunk = &mut scratch[..byte_len];
            self.source.read_exact(chunk).map_err(io_error)?;
            for (bytes, value) in chunk.chunks_exact(width).zip(values.by_ref()) {
                *value = self.cube.decode_value(bytes)?;
            }
        }
        Ok(())
    }
}

fn expect_layout(
    header: &BTreeMap<String, String>,
    layout: &CubeLayout,
    expected: &EnviLayoutExpectation,
) -> Result<()> {
    if header_value(header, "interleave").is_none() || layout.interleave != expected.interleave {
        return Err(Error::InvalidRecord(format!(
            "expected ENVI interleave declaration {}",
            expected.interleave.as_str()
        )));
    }
    if layout.data_type != expected.data_type {
        return Err(Error::InvalidRecord(format!(
            "expected ENVI data type {}",
            expected.data_type
        )));
    }
    if layout.byte_order != expected.byte_order.code() {
        return Err(Error::InvalidRecord(format!(
            "expected ENVI byte order {}",
            expected.byte_order.code()
        )));
    }
    if header_value(header, "header offset").is_none()
        || layout.header_offset != expected.header_offset
    {
        return Err(Error::InvalidRecord(format!(
            "expected ENVI header offset declaration {}",
            expected.header_offset
        )));
    }
    Ok(())
}

fn preserve_zero(header: &BTreeMap<String, String>, cube: &mut StandardCube) -> Result<()> {
    if cube.layout.interleave != EnviInterleave::Bsq || cube.layout.data_type != 12 {
        return Err(Error::InvalidRecord(
            "ENVI zero preservation requires a BSQ unsigned 16-bit raster".into(),
        ));
    }
    if header_value(header, "data ignore value")
        .is_some_and(|raw| parse_exact_integer(raw) != Some(0))
    {
        return Err(Error::InvalidRecord(
            "ENVI zero preservation requires an absent or zero data ignore value".into(),
        ));
    }
    if cube.ignore_value.take().is_some() {
        cube.warnings
            .push("envi_bsq_u16_preserved_zero_ignore_value".into());
    }
    Ok(())
}

fn window_too_large() -> Error {
    Error::InvalidRecord("ENVI window does not fit in host memory".to_string())
}

fn hash_source(source: &mut (impl Read + Seek), len: u64) -> io::Result<[u8; 32]> {
    source.seek(SeekFrom::Start(0))?;
    let mut hasher = Sha256::new();
    let mut scratch = vec![0; len.min(CHUNK_BYTES as u64) as usize];
    let mut remaining = len;
    while remaining > 0 {
        let bytes = remaining.min(scratch.len() as u64) as usize;
        let chunk = &mut scratch[..bytes];
        source.read_exact(chunk)?;
        hasher.update(chunk);
        remaining -= bytes as u64;
    }
    let mut digest = [0; 32];
    digest.copy_from_slice(&hasher.finalize());
    Ok(digest)
}

/// Open an ENVI Standard .hdr or paired binary on disk with bounded-memory admission.
///
/// A header primary resolves its declared binary or the usual same-stem
/// companion. A binary primary uses the given file and its same-stem .hdr.
/// This helper follows the native resolver, including absolute paths and
/// paths outside the header directory. Use it with trusted headers and keep
/// the files immutable. Hosts with scoped file access can open the companion
/// themselves and pass the handle to [`EnviScene::new`].
pub fn open_envi_scene(path: &Path) -> Result<EnviScene<File>> {
    let (header_rel, data_hint_rel) = paired_rel_paths(path)?;
    let base = path.parent().unwrap_or_else(|| Path::new(""));
    let sidecars = FsSidecars::new(base);
    let header_path = sidecars.resolve(&header_rel);
    let header_bytes = sidecars.read(&header_rel)?;
    let options = EnviSceneOptions::default();
    let header = standard_header(&header_bytes, options.allow_bil_envi_alias)?;
    let binary_rel =
        binary_relative_path(path, data_hint_rel, &header, CUBE_EXTENSIONS, |candidate| {
            sidecars.contains(candidate)
        })?;
    let binary_path = sidecars.resolve(&binary_rel);
    let io_error = |source| Error::Io {
        path: binary_path.clone(),
        source,
    };
    let source = File::open(&binary_path).map_err(io_error)?;
    if source.metadata().map_err(io_error)?.is_dir() {
        return Err(io_error(io::Error::from(io::ErrorKind::IsADirectory)));
    }
    EnviScene::bind(
        &header_path,
        &header_bytes,
        &binary_path,
        source,
        &header,
        None,
        &options,
    )
}
