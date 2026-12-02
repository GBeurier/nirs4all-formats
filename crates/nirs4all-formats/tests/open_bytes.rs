//! Verify that `open_bytes` and `read_bytes` produce the same records as the
//! filesystem-backed entry points for representative format families.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use nirs4all_formats::{
    open_bytes, open_bytes_with_options, open_path, open_path_with_options,
    open_with_sidecars_and_options, CubeMask, CubeWindow, Error, InMemorySidecars, ReadOptions,
};

fn workspace_file(relative: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(relative)
}

fn assert_bytes_match(relative: &str) {
    let path = workspace_file(relative);
    let bytes = std::fs::read(&path).expect("read");
    let from_path = open_path(&path).expect("open_path");
    let from_bytes = open_bytes(&path, &bytes).expect("open_bytes");
    assert_eq!(
        from_bytes.len(),
        from_path.len(),
        "{relative}: record count mismatch"
    );
    for (a, b) in from_bytes.iter().zip(from_path.iter()) {
        assert_eq!(a.signal_type, b.signal_type, "{relative}: signal_type");
        assert_eq!(
            a.signals.keys().collect::<Vec<_>>(),
            b.signals.keys().collect::<Vec<_>>(),
            "{relative}: signal keys"
        );
        for (key, signal_bytes) in &a.signals {
            let signal_path = &b.signals[key];
            assert_eq!(
                signal_bytes.values, signal_path.values,
                "{relative}: signal '{key}' values"
            );
            assert_eq!(
                signal_bytes.axis.values, signal_path.axis.values,
                "{relative}: signal '{key}' axis"
            );
        }
        assert_eq!(a.metadata, b.metadata, "{relative}: metadata");
        assert_eq!(a.targets, b.targets, "{relative}: targets");
    }
}

#[test]
fn open_bytes_matches_open_path_for_text_formats() {
    for relative in [
        "samples/csv_tsv/synthetic_nirs.csv",
        "samples/jcamp_dx/TESTSPEC.DX",
        "samples/spectral_evolution/1566060_15025_not_working.sed",
        "samples/svc_ger/ACPL_D2_P1_B_1_001.sig",
        "samples/bruker_dpt/RS-1.dpt",
        "samples/avantes/avantes_export2.trt",
        "samples/scio/sample_scio_bands.csv",
        "samples/usgs_spectral_library/coal-bituminous-tx-cm12_aref.spectrum.txt",
    ] {
        if workspace_file(relative).exists() {
            assert_bytes_match(relative);
        }
    }
}

#[test]
fn open_bytes_matches_open_path_for_binary_formats() {
    for relative in [
        "samples/asd/soil.asd",
        "samples/asd/v7sample00000.asd",
        "samples/galactic_spc/RAMAN.SPC",
        "samples/bruker_opus/icr_087266_B2.0",
        "samples/nicolet_omnic/11-Z25-CP_0.SPA",
        "samples/perkin_elmer/synthetic_pesample.sp",
        "samples/avantes/1305084U1.REF",
    ] {
        if workspace_file(relative).exists() {
            assert_bytes_match(relative);
        }
    }
}

#[test]
fn open_bytes_matches_open_path_for_compound_documents() {
    let relative = "samples/jasco/synthetic_jasco_jws.jws";
    if workspace_file(relative).exists() {
        assert_bytes_match(relative);
    }
}

#[test]
fn open_bytes_matches_open_path_for_zip_archives() {
    let relative = "samples/ocean_optics/OceanOptics_Linux.ProcSpec";
    if workspace_file(relative).exists() {
        assert_bytes_match(relative);
    }
}

#[test]
fn open_bytes_matches_open_path_for_excel_workbooks() {
    let relative = "samples/excel/synthetic_lab_template.xlsx";
    if workspace_file(relative).exists() {
        assert_bytes_match(relative);
    }
}

#[cfg(feature = "fmt-parquet")]
#[test]
fn open_bytes_matches_open_path_for_parquet() {
    // ParquetReader gained a bytes-mode entry point in the M4 follow-up
    // (commit P1), so the committed NIRS parquet table now decodes from
    // RAM as well as from disk.
    let relative = "samples/parquet/synthetic_nirs.parquet";
    if workspace_file(relative).exists() {
        assert_bytes_match(relative);
    }
}

#[test]
fn open_bytes_refuses_envi_standard_cube_without_sidecar() {
    let path = workspace_file("samples/envi_sli/cubescope-mini-cube.img");
    let bytes = std::fs::read(&path).expect("read image");
    let err = open_bytes(&path, &bytes).expect_err("raw image bytes cannot establish ENVI");
    assert!(matches!(
        err,
        nirs4all_formats::Error::UnsupportedFormat { .. }
    ));

    let header = path.with_extension("hdr");
    let bytes = std::fs::read(&header).expect("read header");
    let err = open_bytes(&header, &bytes).expect_err("ENVI header needs its image companion");
    assert!(matches!(
        err,
        nirs4all_formats::Error::UnsupportedSidecar { .. }
    ));
}

#[test]
fn open_bytes_refuses_erdas_lan_without_sidecar() {
    let path = workspace_file("samples/hyperspectral_cubes/synthetic/synthetic_aviris.lan");
    if !path.exists() {
        return;
    }
    let bytes = std::fs::read(&path).expect("read");
    let err = open_bytes(&path, &bytes).expect_err("ERDAS LAN must require sidecar");
    let message = err.to_string();
    assert!(
        message.contains("sidecar") && message.contains("no sidecar resolver was supplied"),
        "unexpected error: {message}"
    );
}

#[cfg(feature = "fmt-hdf5")]
#[test]
fn open_bytes_refuses_fgi_xml_without_hdf5_sidecar() {
    // The FGI XML+HDF5 reader points at its HDF5 payload through
    // `<DataReference path="...">`. Without a resolver, the lookup goes
    // through NoSidecars and surfaces UnsupportedSidecar instead of a
    // generic "missing companion file" message.
    let path = workspace_file("samples/fgi/synthetic_fgi.xml");
    if !path.exists() {
        return;
    }
    let bytes = std::fs::read(&path).expect("read");
    let err = open_bytes(&path, &bytes).expect_err("FGI XML must require HDF5 sidecar");
    let message = err.to_string();
    assert!(
        message.contains("sidecar") && message.contains("no sidecar resolver was supplied"),
        "unexpected error: {message}"
    );
}

fn assert_read_options_refused(relative: &str, sidecars: InMemorySidecars) {
    assert_read_options_refused_for_path(&workspace_file(relative), sidecars);
}

fn assert_read_options_refused_for_path(path: &Path, sidecars: InMemorySidecars) {
    let bytes = std::fs::read(path).expect("read fixture");
    let name = path.file_name().unwrap();
    let sidecars = Arc::new(sidecars);
    for options in [
        ReadOptions::default().with_cube_window(CubeWindow::new(0, Some(1), 0, None)),
        ReadOptions::default().with_cube_mask(CubeMask::new(vec![(0, 0)])),
        ReadOptions::default().single_record(),
    ] {
        let path_error = open_path_with_options(path, &options).unwrap_err();
        assert!(
            matches!(&path_error, Error::UnsupportedOptions { .. }),
            "{path:?}: {path_error}"
        );
        let bytes_error = open_bytes_with_options(name, &bytes, &options).unwrap_err();
        let sidecars_error =
            open_with_sidecars_and_options(name, &bytes, sidecars.clone(), &options).unwrap_err();
        assert_eq!(bytes_error.to_string(), path_error.to_string(), "{path:?}");
        assert_eq!(
            sidecars_error.to_string(),
            path_error.to_string(),
            "{path:?}"
        );
    }
}

#[test]
fn single_file_reader_refuses_cube_read_options_on_all_routes() {
    assert_read_options_refused("samples/jcamp_dx/TESTSPEC.DX", InMemorySidecars::new());
}

#[test]
fn nsas_refuses_cube_read_options_on_all_routes() {
    let cn = std::fs::read(workspace_file("samples/foss_nsas_da/references700.cn")).unwrap();
    assert_read_options_refused(
        "samples/foss_nsas_da/references700.da",
        InMemorySidecars::new().with("references700.cn", cn),
    );
}

#[cfg(feature = "fmt-matlab")]
#[test]
fn matlab_refuses_cube_read_options_on_all_routes() {
    assert_read_options_refused(
        "samples/matlab/synthetic_nirs_v5.mat",
        InMemorySidecars::new(),
    );
    assert_read_options_refused(
        "samples/matlab/synthetic_nirs_v73.mat",
        InMemorySidecars::new(),
    );
}

#[cfg(feature = "fmt-hdf5")]
#[test]
fn hdf5_netcdf_and_fgi_refuse_cube_read_options_on_all_routes() {
    assert_read_options_refused("samples/hdf5/synthetic_nirs.h5", InMemorySidecars::new());
    assert_read_options_refused("samples/netcdf/synthetic_nirs.nc", InMemorySidecars::new());
    let hdf5 = std::fs::read(workspace_file("samples/fgi/synthetic_fgi.h5")).unwrap();
    assert_read_options_refused(
        "samples/fgi/synthetic_fgi.xml",
        InMemorySidecars::new().with("synthetic_fgi.h5", hdf5),
    );
}

#[cfg(feature = "fmt-hdf5")]
#[test]
fn adf_refuses_cube_read_options_on_all_routes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("header_only.adf");
    std::fs::write(&path, b"\x89HDF\r\n\x1a\n").unwrap();
    assert_read_options_refused_for_path(&path, InMemorySidecars::new());
}
