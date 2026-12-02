use std::cell::Cell;
use std::io::{self, Cursor, Read, Seek, SeekFrom};
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use nirs4all_formats::{
    open_envi_scene, open_path_with_options, open_with_sidecars_and_options, read_envi_calibration,
    CubeWindow, EnviScene, InMemorySidecars, ReadOptions,
};
use sha2::{Digest, Sha256};

const ROWS: usize = 103;
const COLS: usize = 91;
const BANDS: usize = 31;
const OFFSET: usize = 7;

const MAP_INFO: &str = "{UTM, 1, 1, 500000, 4100000, 30, 30, 50, North, WGS-84, units=Meters}";

type ReadCounts = Rc<Cell<(usize, usize, usize)>>;

struct MeasuredSource<'a> {
    bytes: Cursor<&'a [u8]>,
    counts: ReadCounts,
}

impl Read for MeasuredSource<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.bytes.read(buf)?;
        let (total, largest, calls) = self.counts.get();
        self.counts.set((total + n, largest.max(n), calls + 1));
        Ok(n)
    }
}

impl Seek for MeasuredSource<'_> {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.bytes.seek(pos)
    }
}

fn float_value(row: usize, col: usize, band: usize) -> f32 {
    match (row, col, band) {
        (4, 5, 0) => -0.0,
        (4, 6, 0) => -9999.0,
        (4, 7, 0) => f32::INFINITY,
        (4, 8, 0) => f32::NAN,
        _ => (row * 100_000 + col * 100 + band) as f32 * 0.125,
    }
}

fn fixture(interleave: &str, big_endian: bool) -> (String, Vec<u8>) {
    let wavelength = (0..BANDS)
        .map(|band| (900 + 5 * band).to_string())
        .collect::<Vec<_>>()
        .join(", ");
    let header = format!(
        "ENVI\nfile type = ENVI Standard\nlines = {ROWS}\nsamples = {COLS}\nbands = {BANDS}\n\
         data type = 4\nbyte order = {}\nheader offset = {OFFSET}\ninterleave = {interleave}\n\
         wavelength = {{{wavelength}}}\nwavelength units = Nanometers\ndata ignore value = -9999\n\
         map info = {MAP_INFO}\n",
        u8::from(big_endian)
    );
    let mut bytes = vec![0xA5; OFFSET];
    let mut put = |row, col, band| {
        let value = float_value(row, col, band);
        let encoded = if big_endian {
            value.to_be_bytes()
        } else {
            value.to_le_bytes()
        };
        bytes.extend(encoded);
    };
    match interleave {
        "bsq" => {
            for band in 0..BANDS {
                for row in 0..ROWS {
                    for col in 0..COLS {
                        put(row, col, band);
                    }
                }
            }
        }
        "bil" => {
            for row in 0..ROWS {
                for band in 0..BANDS {
                    for col in 0..COLS {
                        put(row, col, band);
                    }
                }
            }
        }
        "bip" => {
            for row in 0..ROWS {
                for col in 0..COLS {
                    for band in 0..BANDS {
                        put(row, col, band);
                    }
                }
            }
        }
        _ => unreachable!(),
    }
    bytes.extend([0x42; 4]);
    (header, bytes)
}

#[test]
fn repeated_range_reads_match_dense_records_in_every_layout_and_byte_order() {
    let header_path = Path::new("measurements/scene.hdr");
    let binary_path = Path::new("measurements/scene.img");
    for interleave in ["bsq", "bil", "bip"] {
        for big_endian in [false, true] {
            let (header, bytes) = fixture(interleave, big_endian);
            let counts = ReadCounts::default();
            let source = MeasuredSource {
                bytes: Cursor::new(&bytes),
                counts: counts.clone(),
            };
            let mut scene =
                EnviScene::new(header_path, header.as_bytes(), binary_path, source).unwrap();
            let (total, largest, calls) = counts.get();
            assert_eq!(total, bytes.len());
            assert!(largest < total && calls > 1);
            assert_eq!(scene.shape(), [ROWS, COLS, BANDS]);
            assert_eq!(
                scene.calibration().unwrap().wavelength_units.as_deref(),
                Some("nm")
            );
            assert!(scene
                .read_window(CubeWindow::new(0, Some(0), 0, None))
                .is_err());

            let sidecars = Arc::new(InMemorySidecars::new().with("scene.img", bytes.clone()));
            for (row_start, row_end, col_start, col_end) in [(4, 6, 5, 10), (77, 80, 31, 33)] {
                let window = CubeWindow::new(row_start, Some(row_end), col_start, Some(col_end));
                let options = ReadOptions::default()
                    .with_cube_window(window.clone())
                    .single_record();
                let expected = open_with_sidecars_and_options(
                    header_path,
                    header.as_bytes(),
                    sidecars.clone(),
                    &options,
                )
                .unwrap()
                .pop()
                .unwrap();

                counts.set((0, 0, 0));
                assert_eq!(
                    scene.window_shape(&window).unwrap(),
                    [row_end - row_start, col_end - col_start, BANDS]
                );
                assert_eq!(counts.get(), (0, 0, 0));
                let actual = scene.read_window(window.clone()).unwrap();
                assert_eq!(actual.provenance, expected.provenance);
                assert_eq!(actual.metadata, expected.metadata);
                assert_eq!(
                    serde_json::to_value(&actual).unwrap(),
                    serde_json::to_value(&expected).unwrap()
                );
                let signal = &actual.signals["spectrum"];
                assert_eq!(signal.coords["row"].values[0], row_start as f64);
                assert_eq!(signal.coords["col"].values[0], col_start as f64);
                assert_eq!(signal.axis.values[0], 900.0);
                assert_eq!(signal.axis.values[BANDS - 1], 1050.0);
                let mut values = signal.values.iter();
                for row in row_start..row_end {
                    for col in col_start..col_end {
                        for band in 0..BANDS {
                            let expected = float_value(row, col, band);
                            let actual = values.next().unwrap();
                            if !expected.is_finite() || expected == -9999.0 {
                                assert!(actual.is_nan());
                            } else {
                                assert_eq!(actual.to_bits(), f64::from(expected).to_bits());
                            }
                        }
                    }
                }
                assert_eq!(
                    counts.get().0,
                    (row_end - row_start) * (col_end - col_start) * BANDS * 4
                );
            }
        }
    }
}

#[test]
fn verified_source_reads_only_the_requested_voxels_across_scratch_boundaries() {
    let cols = 1024 * 1024 / 4 + 8;
    let header = format!(
        "ENVI\nfile type = ENVI Standard\nlines = 1\nsamples = {cols}\nbands = 1\n\
         data type = 4\nbyte order = 0\ninterleave = bip\n"
    );
    let mut bytes = Vec::with_capacity(cols * 4);
    for col in 0..cols {
        bytes.extend((col as f32).to_le_bytes());
    }
    let digest = Sha256::digest(&bytes);
    let mut verified_digest = [0; 32];
    verified_digest.copy_from_slice(&digest);
    let counts = ReadCounts::default();
    let source = MeasuredSource {
        bytes: Cursor::new(&bytes),
        counts: counts.clone(),
    };
    let mut scene = EnviScene::with_verified_sha256(
        Path::new("scene.hdr"),
        header.as_bytes(),
        Path::new("scene.img"),
        source,
        verified_digest,
    )
    .unwrap();
    assert_eq!(counts.get(), (0, 0, 0));
    let record = scene
        .read_window(CubeWindow::new(0, None, 1, Some(cols - 1)))
        .unwrap();
    assert_eq!(counts.get(), ((cols - 2) * 4, 1024 * 1024, 2));
    let values = &record.signals["spectrum"].values;
    for (index, value) in values.iter().copied().enumerate() {
        assert_eq!(value, (index + 1) as f64);
    }
    assert_eq!(
        record.provenance.sources[1].sha256,
        digest
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    );
}

#[test]
fn native_open_matches_header_and_binary_primary_pairing_and_provenance() {
    let dir = tempfile::tempdir().unwrap();
    let header_path = dir.path().join("scene.hdr");
    let source_path = dir.path().join("scene.DAT");
    let (header, bytes) = fixture("bil", true);
    std::fs::write(&header_path, &header).unwrap();
    std::fs::write(&source_path, &bytes).unwrap();
    let window = CubeWindow::new(3, Some(7), 12, Some(15));
    let options = ReadOptions::default()
        .with_cube_window(window.clone())
        .single_record();
    for path in [&header_path, &source_path] {
        let ranged = open_envi_scene(path)
            .unwrap()
            .read_window(window.clone())
            .unwrap();
        let plain = open_path_with_options(path, &options)
            .unwrap()
            .pop()
            .unwrap();
        assert_eq!(ranged, plain);
    }

    let explicit_path = dir.path().join("camera-raw");
    std::fs::rename(&source_path, &explicit_path).unwrap();
    let header = header + "data file = camera-raw\n";
    std::fs::write(&header_path, header).unwrap();
    let ranged = open_envi_scene(&header_path)
        .unwrap()
        .read_window(window)
        .unwrap();
    let plain = open_path_with_options(&header_path, &options)
        .unwrap()
        .pop()
        .unwrap();
    assert_eq!(ranged, plain);
}

#[test]
fn calibration_compares_typed_fields_across_independent_headers() {
    let layout = "ENVI\nfile type = ENVI Standard\nsamples = 1\nlines = 1\nbands = 2\n\
                  data type = 12\nbyte order = 0\n";
    let common = "wavelength = {900, 910}\ndata units = {W/(m^2 sr um)}\nbbl = {1, 0}\n\
                  fwhm = {4, 4.5}\ndata offset values = {-2, 0}\n\
                  data reflectance gain values = {0.00001, 0.00002}\n\
                  data reflectance offset values = {0.01, 0.02}\n";
    let first = format!(
        "{layout}{common}description = left camera\nwavelength units = Nanometers\n\
         data gain values = {{0.5, 0.25}}\nreflectance scale factor = 10000\n"
    );
    let second = format!(
        "{layout}description = right camera\nreflectance scale factor = 1e4\n\
         wavelength units = nm\ndata gain values = {{5e-1,\n.25}}\n{common}"
    );
    let metadata = read_envi_calibration(first.as_bytes()).unwrap();
    assert_eq!(metadata, read_envi_calibration(second.as_bytes()).unwrap());
    assert_eq!(
        metadata.wavelength.as_deref(),
        Some([900.0, 910.0].as_slice())
    );
    assert_eq!(metadata.bad_band_list.as_deref(), Some([1, 0].as_slice()));
    assert_eq!(metadata.fwhm.as_deref(), Some([4.0, 4.5].as_slice()));
    assert_eq!(
        metadata.data_gain_values.as_deref(),
        Some([0.5, 0.25].as_slice())
    );
    assert_eq!(
        metadata.data_offset_values.as_deref(),
        Some([-2.0, 0.0].as_slice())
    );
    assert_eq!(
        metadata.data_reflectance_gain_values.as_deref(),
        Some([0.00001, 0.00002].as_slice())
    );
    assert_eq!(
        metadata.data_reflectance_offset_values.as_deref(),
        Some([0.01, 0.02].as_slice())
    );
    assert_eq!(metadata.data_units.as_deref(), Some("W/(m^2 sr um)"));
    assert_eq!(metadata.reflectance_scale_factor, Some(10000.0));

    let conflicting = read_envi_calibration(second.replace("5e-1", "6e-1").as_bytes()).unwrap();
    assert_ne!(metadata.data_gain_values, conflicting.data_gain_values);
    for (original, malformed, field) in [
        ("{900, 910}", "{900, nan}", "wavelength"),
        ("{4, 4.5}", "{4}", "fwhm"),
        ("{5e-1,\n.25}", "{5e-1,, .25}", "data gain values"),
        ("{1, 0}", "{1, 2}", "bbl"),
        ("1e4", "0", "reflectance scale factor"),
    ] {
        let header = second.replace(original, malformed);
        let error = read_envi_calibration(header.as_bytes()).unwrap_err();
        assert!(error.to_string().contains(field), "{error}");
    }

    let bad_bbl = first.replace("{1, 0}", "{1, 2}");
    let mut scene = EnviScene::new(
        Path::new("x.hdr"),
        bad_bbl.as_bytes(),
        Path::new("x.img"),
        Cursor::new([1_u8, 0, 2, 0]),
    )
    .unwrap();
    assert!(scene.calibration().unwrap_err().to_string().contains("bbl"));
    let record = scene
        .read_window(CubeWindow::new(0, None, 0, None))
        .unwrap();
    assert_eq!(record.signals["spectrum"].values, [1.0, 2.0]);
    assert!(record
        .provenance
        .warnings
        .iter()
        .any(|w| w == "envi_standard_invalid_bad_band_list"));
}
