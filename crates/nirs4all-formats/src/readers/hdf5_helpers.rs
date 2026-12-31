//! HDF5/NetCDF in-memory open helpers that wire the [`SidecarResolver`] into
//! `hdf5-reader`'s `ExternalFileResolver` / `ExternalLinkResolver` slots.
//!
//! Gated by `feature = "fmt-hdf5"` or `"mat-arrays"`.

use std::borrow::Cow;
use std::path::PathBuf;
use std::sync::Arc;

use hdf5_reader::error::{Error as Hdf5Error, Result as Hdf5Result};
use hdf5_reader::io::Cursor;
use hdf5_reader::storage::DynStorage;
use hdf5_reader::superblock::Superblock;
use hdf5_reader::{
    BytesStorage, ExternalFileResolver, ExternalLinkResolver, Hdf5File, OpenOptions,
};
use nirs4all_formats_core::{Error, Result, SidecarResolver};

const HDF5_MAGIC: &[u8] = b"\x89HDF\r\n\x1a\n";

/// HDF5 allows a user block before its signature at powers of two from 512 onward.
pub(super) fn hdf5_start(bytes: &[u8]) -> Option<usize> {
    std::iter::once(0)
        .chain(std::iter::successors(Some(512_usize), |offset| {
            offset.checked_mul(2)
        }))
        .take_while(|&offset| offset < bytes.len())
        .find(|&offset| bytes[offset..].starts_with(HDF5_MAGIC))
}

fn into_invalid(format: &str, error: impl std::fmt::Display) -> Error {
    Error::InvalidRecord(format!("{format}: {error}"))
}

fn build_options(sidecars: Arc<dyn SidecarResolver>) -> OpenOptions {
    let adapter = Arc::new(SidecarBackedExternal {
        sidecars: sidecars.clone(),
    });
    OpenOptions {
        external_file_resolver: Some(adapter.clone() as Arc<dyn ExternalFileResolver>),
        external_link_resolver: Some(adapter as Arc<dyn ExternalLinkResolver>),
        ..OpenOptions::default()
    }
}

/// Open an HDF5 container from its complete original bytes, including any user block.
///
/// The returned file owns its backing storage. Object addresses in it are
/// relative to the HDF5 superblock. External files and links require a reader
/// entry point with a sidecar resolver.
pub fn open_hdf5_bytes(bytes: &[u8]) -> Result<Hdf5File> {
    open_container(Cow::Borrowed(bytes), OpenOptions::default())
        .map_err(|error| into_invalid("HDF5 open error", error))
}

/// Open a complete HDF5 container with external raw data and links resolved
/// through the supplied sidecars.
pub(super) fn open_hdf5<'a>(
    bytes: impl Into<Cow<'a, [u8]>>,
    sidecars: Arc<dyn SidecarResolver>,
    format_tag: &str,
) -> Result<Hdf5File> {
    open_container(bytes.into(), build_options(sidecars))
        .map_err(|error| into_invalid(format_tag, error))
}

fn open_container(bytes: Cow<'_, [u8]>, options: OpenOptions) -> Hdf5Result<Hdf5File> {
    let start = hdf5_start(&bytes).ok_or(Hdf5Error::InvalidMagic)?;
    let superblock = Superblock::parse(&mut Cursor::new(&bytes[start..]))?;
    if superblock.base_address != start as u64 {
        return Err(Hdf5Error::InvalidData(format!(
            "HDF5 superblock base address {} differs from its signature offset {start}",
            superblock.base_address,
        )));
    }

    // The pinned decoder indexes its storage directly with relative HDF5
    // addresses. Supply storage that starts at the validated address origin.
    match bytes {
        Cow::Owned(bytes) if start == 0 => Hdf5File::from_vec_with_options(bytes, options),
        bytes => Hdf5File::from_bytes_with_options(&bytes[start..], options),
    }
}

/// Adapter that lets `hdf5-reader` ask our [`SidecarResolver`] for external
/// files and external links.
///
/// Sidecar misses are mapped to `Ok(None)`; only real parse / I/O errors
/// propagate. This matches the convention used by
/// [`hdf5_reader::FilesystemExternalFileResolver`] when a file is absent.
struct SidecarBackedExternal {
    sidecars: Arc<dyn SidecarResolver>,
}

impl SidecarBackedExternal {
    fn load(&self, filename: &str) -> Option<Vec<u8>> {
        let rel = PathBuf::from(filename);
        if !self.sidecars.contains(&rel) {
            return None;
        }
        self.sidecars.read(&rel).ok()
    }
}

impl ExternalFileResolver for SidecarBackedExternal {
    fn resolve_external_file(
        &self,
        filename: &str,
    ) -> std::result::Result<Option<DynStorage>, hdf5_reader::error::Error> {
        match self.load(filename) {
            Some(bytes) => Ok(Some(Arc::new(BytesStorage::new(bytes)))),
            None => Ok(None),
        }
    }
}

impl ExternalLinkResolver for SidecarBackedExternal {
    fn resolve_external_link(
        &self,
        filename: &str,
    ) -> std::result::Result<Option<Hdf5File>, hdf5_reader::error::Error> {
        let Some(bytes) = self.load(filename) else {
            return Ok(None);
        };
        // Re-inject the same resolver so nested external links keep working.
        let options = build_options(self.sidecars.clone());
        let file = open_container(Cow::Owned(bytes), options)?;
        Ok(Some(file))
    }
}
