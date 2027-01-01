//! Auto-discovery walker over directories of spectroscopy files.
//!
//! The walker probes each file with the registry's signature/extension sniffers
//! and reads any file with at least one positive candidate, returning a flat
//! list of per-path outcomes (`parsed`, `error`, or `unsupported`).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use nirs4all_formats_core::{Error, Result, SpectralRecord};

use crate::registry::{open_path_with_options, probe_path, ReadOptions};

/// Walk a single file or a directory tree and decode every supported file.
#[derive(Clone, Debug)]
pub struct WalkOptions {
    /// Maximum recursion depth. `None` = unlimited.
    pub max_depth: Option<usize>,
    /// Skip entries whose file name begins with a dot.
    pub skip_hidden: bool,
    /// Follow symlinks encountered below the root. Ancestor cycles are skipped.
    pub follow_symlinks: bool,
    /// Omit `Unsupported` outcomes from the output list.
    pub skip_unsupported: bool,
    /// Forwarded to per-file `open_path_with_options` for cube readers etc.
    pub read_options: ReadOptions,
}

impl Default for WalkOptions {
    fn default() -> Self {
        Self {
            max_depth: None,
            skip_hidden: true,
            follow_symlinks: false,
            skip_unsupported: true,
            read_options: ReadOptions::default(),
        }
    }
}

/// One walk outcome.
#[derive(Debug)]
pub struct WalkEntry {
    pub path: PathBuf,
    pub outcome: WalkOutcome,
}

/// What happened for one path.
#[derive(Debug)]
pub enum WalkOutcome {
    /// The format comes from the first record, or the top probe for an empty result.
    Parsed {
        format: String,
        records: Vec<SpectralRecord>,
    },
    /// A filesystem operation or decode failed.
    Error {
        candidate_format: Option<String>,
        message: String,
    },
    /// No reader claimed the file (head sniff produced no candidates).
    Unsupported,
}

impl WalkOutcome {
    pub fn is_parsed(&self) -> bool {
        matches!(self, Self::Parsed { .. })
    }

    pub fn is_error(&self) -> bool {
        matches!(self, Self::Error { .. })
    }

    pub fn is_unsupported(&self) -> bool {
        matches!(self, Self::Unsupported)
    }
}

/// Walk a path and return per-file outcomes and any directory access errors.
/// The explicit root is followed even when symlinks within the tree are skipped.
pub fn walk_path(root: impl AsRef<Path>, options: &WalkOptions) -> Result<Vec<WalkEntry>> {
    let root = root.as_ref();
    let mut entries = Vec::new();
    let root_error = |source| Error::Io {
        path: root.to_path_buf(),
        source,
    };
    let meta = fs::metadata(root).map_err(root_error)?;
    if meta.is_file() {
        visit_file(root, options, &mut entries);
    } else if meta.is_dir() {
        visit_dir(root, 0, options, &mut entries, &mut Vec::new()).map_err(root_error)?;
    }
    Ok(entries)
}

fn access_error(path: &Path, error: impl std::fmt::Display) -> WalkEntry {
    WalkEntry {
        path: path.to_path_buf(),
        outcome: WalkOutcome::Error {
            candidate_format: None,
            message: error.to_string(),
        },
    }
}

fn visit_dir(
    dir: &Path,
    depth: usize,
    options: &WalkOptions,
    entries: &mut Vec<WalkEntry>,
    ancestors: &mut Vec<PathBuf>,
) -> io::Result<()> {
    if options.max_depth.is_some_and(|max| depth > max) {
        return Ok(());
    }
    // Track the current branch only. A second path to the same directory
    // may be shallower and therefore have a different remaining depth.
    let read_dir = fs::read_dir(dir)?;
    if options.follow_symlinks {
        let canonical = fs::canonicalize(dir)?;
        if ancestors.contains(&canonical) {
            return Ok(());
        }
        ancestors.push(canonical);
    }
    let mut children = Vec::new();
    for entry in read_dir {
        match entry {
            Ok(entry) => children.push(entry.path()),
            Err(error) => entries.push(access_error(dir, error)),
        }
    }
    children.sort();

    for child in children {
        if options.skip_hidden && is_hidden(&child) {
            continue;
        }
        let metadata = if options.follow_symlinks {
            fs::metadata(&child)
        } else {
            fs::symlink_metadata(&child)
        };
        let meta = match metadata {
            Ok(meta) => meta,
            Err(error) => {
                entries.push(access_error(&child, error));
                continue;
            }
        };
        if meta.is_dir() {
            if let Err(error) = visit_dir(&child, depth + 1, options, entries, ancestors) {
                entries.push(access_error(&child, error));
            }
        } else if meta.is_file() {
            visit_file(&child, options, entries);
        }
    }
    if options.follow_symlinks {
        ancestors.pop();
    }
    Ok(())
}

fn visit_file(path: &Path, options: &WalkOptions, entries: &mut Vec<WalkEntry>) {
    let probes = match probe_path(path) {
        Ok(probes) => probes,
        Err(error) => {
            entries.push(access_error(path, error));
            return;
        }
    };
    let Some(best) = probes.into_iter().next() else {
        if !options.skip_unsupported {
            entries.push(WalkEntry {
                path: path.to_path_buf(),
                outcome: WalkOutcome::Unsupported,
            });
        }
        return;
    };
    let outcome = match open_path_with_options(path, &options.read_options) {
        Ok(records) => {
            let format = records
                .first()
                .map_or(best.format, |r| r.provenance.format.clone());
            WalkOutcome::Parsed { format, records }
        }
        Err(err) => WalkOutcome::Error {
            candidate_format: Some(best.format),
            message: err.to_string(),
        },
    };
    entries.push(WalkEntry {
        path: path.to_path_buf(),
        outcome,
    });
}

fn is_hidden(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.starts_with('.'))
}

/// Aggregate counters for human/JSON summaries.
#[derive(Clone, Copy, Debug, Default)]
pub struct WalkStats {
    pub parsed: usize,
    pub errored: usize,
    pub unsupported: usize,
}

impl WalkStats {
    pub fn collect(entries: &[WalkEntry]) -> Self {
        let mut stats = Self::default();
        for entry in entries {
            match &entry.outcome {
                WalkOutcome::Parsed { .. } => stats.parsed += 1,
                WalkOutcome::Error { .. } => stats.errored += 1,
                WalkOutcome::Unsupported => stats.unsupported += 1,
            }
        }
        stats
    }

    pub fn total(&self) -> usize {
        self.parsed + self.errored + self.unsupported
    }
}
