use std::cmp::Ordering;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::Arc;

use nirs4all_formats_core::{
    Confidence, Error, FormatProbe, Result, SidecarResolver, SpectralRecord,
};
use serde::{Deserialize, Serialize};

use crate::readers::READERS;
use crate::sidecars::NoSidecars;

/// Contract implemented by every native reader.
pub trait Reader: Send + Sync {
    fn name(&self) -> &'static str;
    fn sniff(&self, head: &[u8], path: &Path) -> Option<FormatProbe>;

    /// Declare sidecar files a reader can use for this primary payload.
    ///
    /// The default is empty. Sidecar-bearing formats override this inside their
    /// own reader module so UI/tooling can ask the registry what is missing
    /// without duplicating format-specific naming rules.
    fn sidecar_requirements(&self, name: &Path, bytes: &[u8]) -> Vec<SidecarRequirement> {
        let _ = name;
        let _ = bytes;
        vec![]
    }

    /// Sniff a primary file with access to companion sidecars.
    ///
    /// Default implementation forwards to [`Reader::sniff`]. Readers
    /// whose detection depends on a companion file the primary alone
    /// cannot disambiguate override this — currently only ENVI SLI /
    /// ENVI Standard, because a `.sli`/`.img`/`.dat` primary needs the
    /// `.hdr` header to read the `file type` line. Other sidecar-bearing
    /// readers (FGI XML+HDF5, MATLAB Indian Pines, ARM MFRSR NetCDF)
    /// sniff from the primary's head bytes alone and inherit the
    /// default.
    fn sniff_with_sidecars(
        &self,
        head: &[u8],
        path: &Path,
        sidecars: &Arc<dyn SidecarResolver>,
    ) -> Option<FormatProbe> {
        let _ = sidecars;
        self.sniff(head, path)
    }

    fn read_path(&self, path: &Path) -> Result<Vec<SpectralRecord>>;

    fn read_path_with_options(
        &self,
        path: &Path,
        options: &ReadOptions,
    ) -> Result<Vec<SpectralRecord>> {
        options.require_default(self.name())?;
        self.read_path(path)
    }

    /// Decode an in-memory byte slice. `name` is the input file name and is
    /// used for sniffing and provenance. The default implementation declares
    /// the reader path-only; readers should override this whenever their
    /// decoder is filesystem-free, both for performance and to support
    /// no-fs targets like wasm32-unknown-unknown.
    fn read_bytes(&self, name: &Path, _bytes: &[u8]) -> Result<Vec<SpectralRecord>> {
        let _ = name;
        Err(Error::InvalidRecord(format!(
            "{} does not support in-memory reads (needs filesystem sidecars)",
            self.name()
        )))
    }

    /// Bytes-based counterpart of `read_path_with_options`.
    fn read_bytes_with_options(
        &self,
        name: &Path,
        bytes: &[u8],
        options: &ReadOptions,
    ) -> Result<Vec<SpectralRecord>> {
        options.require_default(self.name())?;
        self.read_bytes(name, bytes)
    }

    /// Decode an in-memory primary payload while resolving sidecar files
    /// through the supplied [`SidecarResolver`].
    ///
    /// The default implementation ignores the resolver and delegates to
    /// [`Reader::read_bytes_with_options`], which means single-file readers
    /// automatically work with any resolver. Sidecar-bearing readers
    /// override this method and must either apply or refuse the read options.
    fn read_bytes_with_sidecars(
        &self,
        name: &Path,
        bytes: &[u8],
        sidecars: &Arc<dyn SidecarResolver>,
        options: &ReadOptions,
    ) -> Result<Vec<SpectralRecord>> {
        let _ = sidecars;
        self.read_bytes_with_options(name, bytes, options)
    }
}

/// A format-owned companion-file declaration for browser/no-fs callers.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct SidecarRequirement {
    pub format: String,
    pub reader: String,
    pub role: String,
    pub path: String,
    pub required: bool,
    pub reason: String,
    pub alternatives: Vec<String>,
}

impl SidecarRequirement {
    pub fn new(
        format: impl Into<String>,
        reader: impl Into<String>,
        role: impl Into<String>,
        path: impl Into<String>,
        required: bool,
        reason: impl Into<String>,
    ) -> Self {
        Self {
            format: format.into(),
            reader: reader.into(),
            role: role.into(),
            path: path.into(),
            required,
            reason: reason.into(),
            alternatives: vec![],
        }
    }

    pub fn with_alternatives(mut self, alternatives: Vec<String>) -> Self {
        self.alternatives = alternatives;
        self
    }
}

/// A reader compiled into the current registry build.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ReaderCatalogEntry {
    pub reader: String,
}

/// Optional read controls for formats where loading every record is expensive.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq)]
#[serde(try_from = "ReadOptionsJson")]
pub struct ReadOptions {
    pub cube_selection: Option<CubeSelection>,
    /// Emit an image cube as a single N-dimensional record
    /// (`dims = ["row", "col", "x"]`) instead of one record per pixel.
    /// Preserves the spatial grid losslessly. Incompatible with a sparse
    /// [`CubeMask`] (a non-rectangular selection cannot be an N-D array).
    pub single_record_cube: bool,
}

/// Read options accepted as JSON, mirroring the Python keyword arguments.
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct ReadOptionsJson {
    single_record: bool,
    rows: Option<(usize, Option<usize>)>,
    cols: Option<(usize, Option<usize>)>,
    pixels: Option<Vec<(usize, usize)>>,
}

impl TryFrom<ReadOptionsJson> for ReadOptions {
    type Error = &'static str;

    fn try_from(parsed: ReadOptionsJson) -> std::result::Result<Self, Self::Error> {
        let has_window = parsed.rows.is_some() || parsed.cols.is_some();
        let mut options = match parsed.pixels {
            Some(_) if has_window => return Err("rows/cols cannot be combined with pixels"),
            Some(pixels) => ReadOptions::default().with_cube_mask(CubeMask::new(pixels)),
            None if has_window => {
                let (row_start, row_end) = parsed.rows.unwrap_or((0, None));
                let (col_start, col_end) = parsed.cols.unwrap_or((0, None));
                ReadOptions::default()
                    .with_cube_window(CubeWindow::new(row_start, row_end, col_start, col_end))
            }
            None => ReadOptions::default(),
        };
        if parsed.single_record {
            options = options.single_record();
        }
        Ok(options)
    }
}

impl ReadOptions {
    pub fn with_cube_window(mut self, window: CubeWindow) -> Self {
        self.cube_selection = Some(CubeSelection::Window(window));
        self
    }

    pub fn with_cube_mask(mut self, mask: CubeMask) -> Self {
        self.cube_selection = Some(CubeSelection::Mask(mask));
        self
    }

    /// Request a single N-dimensional cube record (see
    /// [`ReadOptions::single_record_cube`]).
    pub fn single_record(mut self) -> Self {
        self.single_record_cube = true;
        self
    }

    pub(crate) fn require_default(&self, reader_name: &str) -> Result<()> {
        if self.has_reader_options() {
            return Err(Error::UnsupportedOptions {
                reader: reader_name.to_string(),
            });
        }
        Ok(())
    }

    pub(crate) fn has_reader_options(&self) -> bool {
        self.cube_selection.is_some() || self.single_record_cube
    }
}

/// Pixel selection for image cubes.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CubeSelection {
    /// Rectangular half-open window.
    Window(CubeWindow),
    /// Arbitrary sparse list of `(row, col)` pixels.
    Mask(CubeMask),
}

/// Half-open pixel window for image cubes: rows `[start, end)` and columns
/// `[start, end)`. Missing ends default to the cube dimensions.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CubeWindow {
    pub row_start: usize,
    pub row_end: Option<usize>,
    pub col_start: usize,
    pub col_end: Option<usize>,
}

impl CubeWindow {
    pub fn new(
        row_start: usize,
        row_end: Option<usize>,
        col_start: usize,
        col_end: Option<usize>,
    ) -> Self {
        Self {
            row_start,
            row_end,
            col_start,
            col_end,
        }
    }
}

/// Sparse pixel mask for image cubes. Pixels are emitted in the order given.
///
/// Duplicates are preserved so callers can describe ordered sample paths.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CubeMask {
    pub pixels: Vec<(usize, usize)>,
}

impl CubeMask {
    pub fn new(pixels: Vec<(usize, usize)>) -> Self {
        Self { pixels }
    }
}

pub(crate) fn cube_pixels(
    options: &ReadOptions,
    rows: usize,
    cols: usize,
    context: &str,
) -> Result<Vec<(usize, usize)>> {
    let Some(selection) = &options.cube_selection else {
        return Ok(enumerate_window(0..rows, 0..cols));
    };
    match selection {
        CubeSelection::Window(window) => {
            let row_end = window.row_end.unwrap_or(rows);
            let col_end = window.col_end.unwrap_or(cols);
            if window.row_start >= row_end || row_end > rows {
                return Err(Error::InvalidRecord(format!(
                    "{context} row window {}..{} is outside 0..{rows}",
                    window.row_start, row_end
                )));
            }
            if window.col_start >= col_end || col_end > cols {
                return Err(Error::InvalidRecord(format!(
                    "{context} column window {}..{} is outside 0..{cols}",
                    window.col_start, col_end
                )));
            }
            Ok(enumerate_window(
                window.row_start..row_end,
                window.col_start..col_end,
            ))
        }
        CubeSelection::Mask(mask) => {
            if mask.pixels.is_empty() {
                return Err(Error::InvalidRecord(format!("{context} mask is empty")));
            }
            for &(row, col) in &mask.pixels {
                if row >= rows || col >= cols {
                    return Err(Error::InvalidRecord(format!(
                        "{context} mask pixel ({row}, {col}) is outside 0..{rows} x 0..{cols}"
                    )));
                }
            }
            Ok(mask.pixels.clone())
        }
    }
}

/// Rectangular region (row range, col range) selected for a single-record
/// cube read. Full cube by default, a [`CubeWindow`] when set; a sparse
/// [`CubeMask`] is rejected because it cannot form an N-D array.
pub(crate) fn cube_region(
    options: &ReadOptions,
    rows: usize,
    cols: usize,
    context: &str,
) -> Result<(std::ops::Range<usize>, std::ops::Range<usize>)> {
    match &options.cube_selection {
        None => Ok((0..rows, 0..cols)),
        Some(CubeSelection::Window(window)) => {
            let row_end = window.row_end.unwrap_or(rows);
            let col_end = window.col_end.unwrap_or(cols);
            if window.row_start >= row_end || row_end > rows {
                return Err(Error::InvalidRecord(format!(
                    "{context} row window {}..{} is outside 0..{rows}",
                    window.row_start, row_end
                )));
            }
            if window.col_start >= col_end || col_end > cols {
                return Err(Error::InvalidRecord(format!(
                    "{context} column window {}..{} is outside 0..{cols}",
                    window.col_start, col_end
                )));
            }
            Ok((window.row_start..row_end, window.col_start..col_end))
        }
        Some(CubeSelection::Mask(_)) => Err(Error::InvalidRecord(format!(
            "{context}: a sparse pixel mask is incompatible with single-record cube layout; use a window or the per-pixel layout"
        ))),
    }
}

fn enumerate_window(
    rows: std::ops::Range<usize>,
    cols: std::ops::Range<usize>,
) -> Vec<(usize, usize)> {
    let mut out = Vec::with_capacity(rows.len() * cols.len());
    for row in rows {
        for col in cols.clone() {
            out.push((row, col));
        }
    }
    out
}

/// Return the native readers compiled into this build.
pub fn reader_catalog() -> Vec<ReaderCatalogEntry> {
    READERS
        .iter()
        .map(|reader| ReaderCatalogEntry {
            reader: reader.name().to_string(),
        })
        .collect()
}

const PROBE_SIZE: usize = 8192;

const HDF5_MAGIC: &[u8; 8] = b"\x89HDF\r\n\x1a\n";

/// Valid user blocks start at 512 bytes and double at each step.
pub(crate) fn hdf5_start(bytes: &[u8]) -> Option<usize> {
    std::iter::once(0)
        .chain(std::iter::successors(Some(512_usize), |n| n.checked_mul(2)))
        .take_while(|&n| n < bytes.len())
        .find(|&n| bytes[n..].starts_with(HDF5_MAGIC))
}

fn container_path(path: &Path) -> bool {
    path.extension()
        .and_then(|s| s.to_str())
        .is_some_and(|ext| {
            ["h5", "hdf5", "adf", "nc", "cdf", "mat"]
                .iter()
                .any(|e| ext.eq_ignore_ascii_case(e))
        })
}

fn probe_head<'a>(name: &Path, bytes: &'a [u8]) -> &'a [u8] {
    if bytes.len() > PROBE_SIZE
        && container_path(name)
        && hdf5_start(bytes).is_some_and(|start| start >= PROBE_SIZE)
    {
        return HDF5_MAGIC;
    }
    &bytes[..bytes.len().min(PROBE_SIZE)]
}

fn read_probe_head(path: &Path) -> Result<Vec<u8>> {
    let io_error = |source| Error::Io {
        path: path.to_path_buf(),
        source,
    };
    let mut head = Vec::with_capacity(PROBE_SIZE);
    let mut file = File::open(path).map_err(io_error)?;
    file.by_ref()
        .take(PROBE_SIZE as u64)
        .read_to_end(&mut head)
        .map_err(io_error)?;
    // Probe only eight bytes per additional legal offset. Decoding still uses
    // the complete file and checks the declared superblock base address.
    if head.len() == PROBE_SIZE && container_path(path) && hdf5_start(&head).is_none() {
        let len = file.metadata().map_err(io_error)?.len();
        for offset in std::iter::successors(Some(PROBE_SIZE as u64), |n| n.checked_mul(2))
            .take_while(|&n| n <= len.saturating_sub(8))
        {
            file.seek(SeekFrom::Start(offset)).map_err(io_error)?;
            let mut signature = [0; 8];
            file.read_exact(&mut signature).map_err(io_error)?;
            if &signature == HDF5_MAGIC {
                return Ok(signature.to_vec());
            }
        }
    }
    Ok(head)
}

fn probe_order(a: &FormatProbe, b: &FormatProbe) -> Ordering {
    b.confidence
        .cmp(&a.confidence)
        .then(a.format.cmp(&b.format))
}

fn select_reader(
    name: &Path,
    sniff: impl Fn(&dyn Reader) -> Option<FormatProbe>,
) -> Result<&'static dyn Reader> {
    READERS
        .iter()
        .copied()
        .filter_map(|reader| sniff(reader).map(|probe| (probe, reader)))
        .min_by(|(a, _), (b, _)| probe_order(a, b))
        .map(|(_, reader)| reader)
        .ok_or_else(|| Error::UnsupportedFormat {
            path: name.to_path_buf(),
        })
}

/// Probe the first 8,192 bytes and possible HDF5 signatures after a user block.
/// Return candidates ordered by descending
/// confidence, then by ascending format name and registry order.
pub fn probe_path(path: impl AsRef<Path>) -> Result<Vec<FormatProbe>> {
    let path = path.as_ref();
    let mut probes = builtin_probes(&read_probe_head(path)?, path);
    probes.sort_by(probe_order);
    Ok(probes)
}

/// Probe the same offsets in memory without resolving companions.
/// The supplied name is used for format hints. Candidates have the same ordering
/// as in [`probe_path`].
pub fn probe_bytes(name: impl AsRef<Path>, bytes: &[u8]) -> Vec<FormatProbe> {
    let name = name.as_ref();
    let head = probe_head(name, bytes);
    let sidecars: Arc<dyn SidecarResolver> = Arc::new(NoSidecars);
    let mut probes = collect_probes(name, |reader| {
        reader.sniff_with_sidecars(head, name, &sidecars)
    });
    probes.sort_by(probe_order);
    probes
}

/// Open a file through the native registry.
pub fn open_path(path: impl AsRef<Path>) -> Result<Vec<SpectralRecord>> {
    open_path_with_options(path, &ReadOptions::default())
}

/// Open a file through the native registry with optional format-specific
/// read controls. Candidates have the same ordering as in [`probe_path`].
/// The selected reader's decode result is returned directly.
pub fn open_path_with_options(
    path: impl AsRef<Path>,
    options: &ReadOptions,
) -> Result<Vec<SpectralRecord>> {
    let path = path.as_ref();
    let head = read_probe_head(path)?;
    let reader = select_reader(path, |reader| reader.sniff(&head, path))?;
    reader.read_path_with_options(path, options)
}

/// Open an in-memory byte slice through the native registry. `name` is the
/// input file name, used for sniffing and provenance only.
///
/// A reader that needs a companion file will return
/// [`Error::UnsupportedSidecar`] when it tries to resolve it. Use
/// [`open_with_sidecars`] to supply companions.
pub fn open_bytes(name: impl AsRef<Path>, bytes: &[u8]) -> Result<Vec<SpectralRecord>> {
    open_bytes_with_options(name, bytes, &ReadOptions::default())
}

/// Open an in-memory byte slice with read options.
///
/// Use [`open_with_sidecars_and_options`] to supply companion files.
pub fn open_bytes_with_options(
    name: impl AsRef<Path>,
    bytes: &[u8],
    options: &ReadOptions,
) -> Result<Vec<SpectralRecord>> {
    let sidecars: Arc<dyn SidecarResolver> = Arc::new(NoSidecars);
    open_with_sidecars_and_options(name, bytes, sidecars, options)
}

/// Open an in-memory byte slice using `sidecars` for companion files.
pub fn open_with_sidecars(
    name: impl AsRef<Path>,
    bytes: &[u8],
    sidecars: Arc<dyn SidecarResolver>,
) -> Result<Vec<SpectralRecord>> {
    open_with_sidecars_and_options(name, bytes, sidecars, &ReadOptions::default())
}

/// Open an in-memory byte slice using `sidecars` and `options`.
/// Sniffers may inspect companions. The same candidate ordering as
/// [`probe_path`] applies, and the selected reader's result is returned
/// directly.
pub fn open_with_sidecars_and_options(
    name: impl AsRef<Path>,
    bytes: &[u8],
    sidecars: Arc<dyn SidecarResolver>,
    options: &ReadOptions,
) -> Result<Vec<SpectralRecord>> {
    let name = name.as_ref();
    let head = probe_head(name, bytes);
    let reader = select_reader(name, |reader| {
        reader.sniff_with_sidecars(head, name, &sidecars)
    })?;
    reader.read_bytes_with_sidecars(name, bytes, &sidecars, options)
}

/// Return format-owned sidecar declarations for a named in-memory payload.
pub fn sidecar_requirements(name: impl AsRef<Path>, bytes: &[u8]) -> Vec<SidecarRequirement> {
    let name_ref = name.as_ref();
    let head = probe_head(name_ref, bytes);
    let registry = READERS;
    let sidecars: Arc<dyn SidecarResolver> = Arc::new(NoSidecars);
    let definite_readers = registry
        .iter()
        .filter_map(|reader| {
            let probe = reader.sniff_with_sidecars(head, name_ref, &sidecars)?;
            (probe.confidence == Confidence::Definite).then_some(reader.name())
        })
        .collect::<Vec<_>>();
    let mut out: Vec<SidecarRequirement> = if definite_readers.is_empty() {
        registry
            .iter()
            .flat_map(|reader| reader.sidecar_requirements(name_ref, bytes))
            .collect()
    } else {
        registry
            .iter()
            .filter(|reader| definite_readers.iter().any(|name| *name == reader.name()))
            .flat_map(|reader| reader.sidecar_requirements(name_ref, bytes))
            .collect()
    };
    out.sort_by(|a, b| {
        b.required
            .cmp(&a.required)
            .then(a.format.cmp(&b.format))
            .then(a.role.cmp(&b.role))
            .then(a.path.cmp(&b.path))
    });
    out
}

/// Built-in path sniffers backed by the native readers. Companions may be
/// inspected on disk. Use [`probe_bytes`] for in-memory probing.
pub fn builtin_probes(head: &[u8], path: &Path) -> Vec<FormatProbe> {
    collect_probes(path, |reader| reader.sniff(head, path))
}

fn collect_probes(
    path: &Path,
    sniff: impl Fn(&dyn Reader) -> Option<FormatProbe>,
) -> Vec<FormatProbe> {
    let mut out: Vec<FormatProbe> = READERS.iter().copied().filter_map(sniff).collect();
    let ext = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();

    if matches!(
        ext.as_str(),
        "asd" | "hdr" | "spc" | "spa" | "spg" | "srs" | "srsx"
    ) && out.is_empty()
    {
        out.push(FormatProbe::new(
            format!("candidate-{ext}"),
            "nirs4all_formats::registry",
            Confidence::Possible,
            "extension known but no definite magic matched yet",
        ));
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_checks_large_hdf5_user_blocks_on_disk_and_in_memory() {
        for ext in ["h5", "nc"] {
            for offset in [512, 8192, 16384, 16385] {
                let file = tempfile::Builder::new()
                    .suffix(&format!(".{ext}"))
                    .tempfile()
                    .unwrap();
                let mut bytes = vec![0; offset];
                bytes.extend_from_slice(HDF5_MAGIC);
                std::fs::write(file.path(), &bytes).unwrap();
                let is_hdf = |p: &FormatProbe| {
                    matches!(
                        p.format.as_str(),
                        "hdf5-nirs-container" | "netcdf-container" | "HDF5/netCDF"
                    )
                };
                for probes in [
                    probe_path(file.path()).unwrap(),
                    probe_bytes(file.path(), &bytes),
                ] {
                    assert_eq!(
                        probes.iter().any(is_hdf),
                        offset.is_power_of_two(),
                        "{ext} at {offset}"
                    );
                }
            }
        }
    }

    #[test]
    fn path_probe_reads_only_the_first_8192_bytes() {
        let file = tempfile::NamedTempFile::new().expect("create probe input");
        let mut bytes = vec![b' '; PROBE_SIZE];
        bytes.extend_from_slice(b"##TITLE=Water\n##JCAMP-DX=5.01\n");
        std::fs::write(file.path(), &bytes).expect("write probe input");

        assert_eq!(read_probe_head(file.path()).unwrap(), bytes[..PROBE_SIZE]);
        assert!(probe_path(file.path()).unwrap().is_empty());
    }

    #[test]
    fn candidate_order_prefers_confidence_then_format_then_registration() {
        let path = Path::new("example.bin");
        let selected = select_reader(path, |reader| {
            let (format, confidence) = match reader.name() {
                "nirs4all_formats::readers::rod" => ("format-a", Confidence::Likely),
                "nirs4all_formats::readers::jcamp" => ("format-c", Confidence::Definite),
                "nirs4all_formats::readers::bruker_opus"
                | "nirs4all_formats::readers::nicolet_omnic" => ("format-b", Confidence::Definite),
                _ => return None,
            };
            Some(FormatProbe::new(format, reader.name(), confidence, "test"))
        })
        .unwrap();

        assert_eq!(selected.name(), "nirs4all_formats::readers::bruker_opus");
    }

    #[test]
    fn probes_jcamp_before_extension() {
        let probes = builtin_probes(b"##TITLE=Water\n##JCAMP-DX=5.01\n", Path::new("x.txt"));
        assert_eq!(probes[0].format, "jcamp-dx");
        assert_eq!(probes[0].confidence, Confidence::Definite);
    }

    #[test]
    fn marks_known_collision_extension_as_possible() {
        let probes = builtin_probes(b"not enough bytes", Path::new("sample.spc"));
        assert_eq!(probes[0].confidence, Confidence::Possible);
    }

    #[test]
    fn marks_srsx_extension_as_possible_without_magic() {
        let probes = builtin_probes(b"not enough bytes", Path::new("sample.srsx"));
        assert_eq!(probes[0].format, "candidate-srsx");
        assert_eq!(probes[0].confidence, Confidence::Possible);
    }
}
