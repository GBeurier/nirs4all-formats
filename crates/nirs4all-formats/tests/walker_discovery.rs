use std::fs;

use nirs4all_formats::{probe_path, walk_path, WalkOptions, WalkOutcome};

#[test]
fn walk_uses_ranked_candidates_and_reports_the_decoded_format() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("export.txt");
    let header = "Wave;Sample;Dark;Reference\n[nm];[counts];[counts];[counts]\n";
    fs::write(&path, format!("{header}300;2;3;4\n301;5;6;7\n")).unwrap();
    let probes = probe_path(&path).unwrap();
    assert_eq!(probes[0].format, "avantes-ascii");
    assert!(probes.iter().any(|probe| probe.format == "delimited-text"));
    let entries = walk_path(&path, &WalkOptions::default()).unwrap();
    let WalkOutcome::Parsed { format, records } = &entries[0].outcome else {
        panic!("expected a decoded wave table");
    };
    assert_eq!(format, "avantes-ascii");
    assert_eq!(format, &records[0].provenance.format);

    fs::write(&path, header).unwrap();
    let entries = walk_path(&path, &WalkOptions::default()).unwrap();
    let WalkOutcome::Error {
        candidate_format, ..
    } = &entries[0].outcome
    else {
        panic!("expected an empty table refusal");
    };
    assert_eq!(candidate_format.as_deref(), Some("avantes-ascii"));
}

#[test]
fn walk_finds_hdf5_family_signatures_after_large_user_blocks() {
    let temp = tempfile::tempdir().unwrap();
    for (name, offset) in [("sample.h5", 8192), ("sample.nc", 16384)] {
        let path = temp.path().join(name);
        let mut bytes = vec![0; offset];
        bytes.extend_from_slice(b"\x89HDF\r\n\x1a\n");
        fs::write(&path, bytes).unwrap();
        let probes = probe_path(&path).unwrap();
        let entries = walk_path(&path, &WalkOptions::default()).unwrap();
        assert_eq!(entries.len(), 1);
        let WalkOutcome::Error {
            candidate_format, ..
        } = &entries[0].outcome
        else {
            panic!("a signature without a superblock must fail decoding");
        };
        assert_eq!(candidate_format.as_ref(), Some(&probes[0].format));
    }
}

#[cfg(feature = "fmt-hdf5")]
#[test]
fn walk_decodes_a_synthetic_container_with_a_large_user_block() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("sample.h5");
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../samples/hdf5/generic_aliases_data_group.h5");
    let mut hdf = fs::read(fixture).unwrap();
    // This CC0 fixture uses a version-zero superblock and 8-byte addresses.
    assert_eq!(hdf[8], 0);
    hdf[24..32].copy_from_slice(&8192_u64.to_le_bytes());
    fs::write(&path, [vec![0; 8192], hdf].concat()).unwrap();
    let entries = walk_path(temp.path(), &WalkOptions::default()).unwrap();
    assert_eq!(entries.len(), 1);
    let WalkOutcome::Parsed { format, records } = &entries[0].outcome else {
        panic!("expected a decoded HDF5 file");
    };
    assert_eq!(format, "hdf5-nirs");
    assert_eq!(format, &records[0].provenance.format);
    assert_eq!(records.len(), 3);
    assert!((records[0].signals["absorbance"].values[0] - 0.1).abs() < 1e-6);
}

#[cfg(unix)]
#[test]
fn walks_explicit_link_roots_and_follows_nested_links_only_on_request() {
    use std::os::unix::fs::symlink;

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("root");
    let linked = temp.path().join("linked");
    let alias = temp.path().join("alias");
    fs::create_dir(&root).unwrap();
    fs::create_dir(&linked).unwrap();
    fs::write(root.join("a.csv"), b"1000,1010,1020\n1,2,3\n").unwrap();
    fs::write(linked.join("b.csv"), b"1000,1010,1020\n4,5,6\n").unwrap();
    symlink(&root, &alias).unwrap();
    symlink(&linked, root.join("folder")).unwrap();
    symlink(&linked, root.join("other")).unwrap();
    symlink(&alias, linked.join("cycle")).unwrap();
    symlink(linked.join("b.csv"), root.join("file.csv")).unwrap();
    symlink("missing", root.join("broken")).unwrap();

    let defaults = WalkOptions::default();
    let entries = walk_path(&alias, &defaults).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].path, alias.join("a.csv"));
    let single = walk_path(root.join("file.csv"), &defaults).unwrap();
    assert_eq!(single.len(), 1);
    assert!(single[0].outcome.is_parsed());
    assert!(walk_path(root.join("broken"), &defaults).is_err());

    let options = WalkOptions {
        follow_symlinks: true,
        ..defaults
    };
    let entries = walk_path(&alias, &options).unwrap();
    assert_eq!(entries.len(), 5);
    assert_eq!(entries[1].path, alias.join("broken"));
    assert!(matches!(
        entries[1].outcome,
        WalkOutcome::Error {
            candidate_format: None,
            ..
        }
    ));
    assert_eq!(entries[2].path, alias.join("file.csv"));
    assert_eq!(entries[3].path, alias.join("folder/b.csv"));
    assert!(entries[2].outcome.is_parsed());
    assert!(entries[3].outcome.is_parsed());
    // Only ancestors are skipped, so a second link to the same folder is visited.
    assert_eq!(entries[4].path, alias.join("other/b.csv"));
    assert!(entries[4].outcome.is_parsed());
}

#[cfg(unix)]
#[test]
fn inaccessible_subdirectory_is_an_entry_but_an_inaccessible_root_is_an_error() {
    use std::os::unix::fs::PermissionsExt;

    let temp = tempfile::tempdir().unwrap();
    let blocked = temp.path().join("blocked");
    fs::create_dir(&blocked).unwrap();
    fs::write(temp.path().join("good.csv"), b"1000,1010,1020\n1,2,3\n").unwrap();
    fs::set_permissions(&blocked, fs::Permissions::from_mode(0o000)).unwrap();
    if fs::read_dir(&blocked).is_ok() {
        // Privileged processes can bypass directory mode bits.
        fs::set_permissions(&blocked, fs::Permissions::from_mode(0o700)).unwrap();
        eprintln!("skipping directory permission checks under privileged credentials");
        return;
    }
    let root_result = walk_path(&blocked, &WalkOptions::default());
    let scan = walk_path(temp.path(), &WalkOptions::default());
    fs::set_permissions(&blocked, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(root_result.is_err());
    let entries = scan.unwrap();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].path, blocked);
    assert!(matches!(
        entries[0].outcome,
        WalkOutcome::Error {
            candidate_format: None,
            ..
        }
    ));
    assert!(entries[1].outcome.is_parsed());
}
