use std::path::Path;
use std::sync::Arc;

use nirs4all_formats::{
    open_envi_scene, open_path_with_options, open_with_sidecars_and_options, write_records,
    AxisOrder, CubeMask, CubeWindow, Error, InMemorySidecars, ReadOptions, WriteOptions,
};
use serde_json::json;
use sha2::{Digest, Sha256};

const HEADER: &[u8] = include_bytes!("../../../samples/envi_sli/synthetic_roi.hdr");
const PAYLOAD: &[u8] = include_bytes!("../../../samples/envi_sli/synthetic_roi.img");

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn voxel(row: usize, col: usize, band: usize) -> i16 {
    if (row, col, band) == (1, 2, 0) {
        -9999
    } else {
        (row * 100 + col * 10 + band) as i16
    }
}

fn encode(interleave: &str, big_endian: bool) -> Vec<u8> {
    let mut bytes = b"offset!".to_vec();
    let mut push = |row, col, band| {
        let value = voxel(row, col, band);
        let word = if big_endian {
            value.to_be_bytes()
        } else {
            value.to_le_bytes()
        };
        bytes.extend(word);
    };
    let rows = 0..3;
    let cols = 0..4;
    let bands = 0..2;
    match interleave {
        "bsq" => {
            for b in bands {
                for r in rows.clone() {
                    for c in cols.clone() {
                        push(r, c, b);
                    }
                }
            }
        }
        "bil" => {
            for r in rows {
                for b in bands.clone() {
                    for c in cols.clone() {
                        push(r, c, b);
                    }
                }
            }
        }
        "bip" => {
            for r in rows {
                for c in cols.clone() {
                    for b in bands.clone() {
                        push(r, c, b);
                    }
                }
            }
        }
        _ => unreachable!(),
    }
    bytes
}

#[test]
fn envi_non_square_profile_all_interleaves_and_byte_orders() {
    assert_eq!(PAYLOAD, encode("bip", true));
    let options = ReadOptions::default().with_cube_window(CubeWindow::new(1, Some(3), 1, Some(4)));
    let cube_options = options.clone().single_record();
    let dir = tempfile::tempdir().unwrap();
    let name = dir.path().join("synthetic_roi.img");
    let header_path = name.with_extension("hdr");
    for interleave in ["bsq", "bil", "bip"] {
        for big_endian in [false, true] {
            let header = std::str::from_utf8(HEADER)
                .unwrap()
                .replace("interleave = bip", &format!("interleave = {interleave}"))
                .replace(
                    "byte order = 1",
                    &format!("byte order = {}", usize::from(big_endian)),
                )
                .into_bytes();
            let bytes = encode(interleave, big_endian);
            let sidecars =
                Arc::new(InMemorySidecars::new().with("synthetic_roi.hdr", header.clone()));
            std::fs::write(&name, &bytes).unwrap();
            std::fs::write(&header_path, &header).unwrap();
            let pixels = open_path_with_options(&name, &options).unwrap();
            let memory =
                open_with_sidecars_and_options(&name, &bytes, sidecars, &cube_options).unwrap();
            let disk = open_path_with_options(&header_path, &cube_options).unwrap();
            assert_eq!(
                serde_json::to_value(&memory).unwrap(),
                serde_json::to_value(disk).unwrap()
            );
            let record = &memory[0];
            let signal = &record.signals["spectrum"];
            assert_eq!(signal.dims, ["row", "col", "x"]);
            assert_eq!(signal.shape, [2, 3, 2]);
            assert_eq!(signal.coords["row"].values, [1.0, 2.0]);
            assert_eq!(signal.coords["col"].values, [1.0, 2.0, 3.0]);
            assert_eq!(signal.coords["row"].unit, "pixel");
            assert_eq!(signal.axis.values, [710.0, 530.0]);
            assert_eq!(signal.axis.unit, "nm");
            assert_eq!(signal.axis.order, AxisOrder::Descending);
            assert_eq!(&signal.values[..2], &[110., 111.]);
            assert!(signal.values[2].is_nan());
            assert_eq!(
                &signal.values[3..],
                &[121., 130., 131., 210., 211., 220., 221., 230., 231.]
            );
            assert!(!record.metadata.contains_key("validity_mask"));
            assert_eq!(record.metadata["envi"]["bbl"], json!([1, 0]));
            assert_eq!(record.metadata["envi"]["data_ignore_value"], -9999.0);
            assert_eq!(record.metadata["map_unit"], "m");
            assert_eq!(record.metadata["map_zone"], "50");
            assert_eq!(record.metadata["map_hemisphere"], "North");
            assert_eq!(record.metadata["map_datum"], "WGS-84");
            assert!(record.metadata["envi"]["coordinate_system_string"]
                .as_str()
                .unwrap()
                .starts_with("PROJCS"));
            assert_eq!(pixels.len(), 6);
            for (index, pixel) in pixels.iter().enumerate() {
                let row = index / 3 + 1;
                let col = index % 3 + 1;
                assert_eq!(pixel.metadata["pixel_y"], row);
                assert_eq!(pixel.metadata["pixel_x"], col);
                assert_eq!(
                    pixel.metadata["spatial_x"],
                    500_000.0 + ((col - 1) * 30) as f64
                );
                assert_eq!(
                    pixel.metadata["spatial_y"],
                    4_100_000.0 - ((row - 1) * 20) as f64
                );
                assert_eq!(pixel.metadata["spatial_unit"], "m");
                assert_eq!(
                    pixel.metadata["envi"]["coordinate_system_string"],
                    record.metadata["envi"]["coordinate_system_string"]
                );
                for (value, dense) in pixel.signals["spectrum"]
                    .values
                    .iter()
                    .zip(&signal.values[index * 2..index * 2 + 2])
                {
                    assert!(value == dense || value.is_nan() && dense.is_nan());
                }
                assert!(!pixel.metadata.contains_key("validity_mask"));
                assert_eq!(pixel.provenance.sources, record.provenance.sources);
            }
            assert_eq!(record.provenance.sources[0].sha256, sha256(&header));
            assert_eq!(record.provenance.sources[1].sha256, sha256(&bytes));
        }
    }
}

#[test]
fn envi_sparse_selection_keeps_duplicates_and_uses_only_supplied_header() {
    let dir = tempfile::tempdir().unwrap();
    let primary = dir.path().join("synthetic_roi.img");
    // An unrecognized local header used to hide a valid in-memory header.
    std::fs::write(primary.with_extension("hdr"), "not an ENVI header").unwrap();
    let sidecars = Arc::new(InMemorySidecars::new().with("synthetic_roi.hdr", HEADER.to_vec()));
    let options =
        ReadOptions::default().with_cube_mask(CubeMask::new(vec![(2, 3), (1, 2), (2, 3)]));
    let records =
        open_with_sidecars_and_options(&primary, PAYLOAD, sidecars.clone(), &options).unwrap();
    let ids: Vec<_> = records
        .iter()
        .map(|record| &record.metadata["sample_id"])
        .collect();
    assert_eq!(
        ids,
        [
            &json!("pixel_y2_x3"),
            &json!("pixel_y1_x2"),
            &json!("pixel_y2_x3")
        ]
    );
    let error =
        open_with_sidecars_and_options(&primary, PAYLOAD, sidecars, &options.single_record())
            .unwrap_err();
    assert!(
        matches!(error, Error::InvalidRecord(message) if message.contains("sparse pixel mask is incompatible"))
    );
}

#[test]
fn envi_spectral_library_refuses_cube_options_on_both_routes() {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/envi_sli/synthetic_lib.sli");
    let header = std::fs::read(path.with_extension("hdr")).unwrap();
    let payload = std::fs::read(&path).unwrap();
    let resolver = Arc::new(InMemorySidecars::new().with("synthetic_lib.hdr", header));
    let options = ReadOptions::default().single_record();
    let path_error = open_path_with_options(&path, &options).unwrap_err();
    let bytes_error =
        open_with_sidecars_and_options(path, &payload, resolver, &options).unwrap_err();
    assert!(matches!(path_error, Error::UnsupportedOptions { .. }));
    assert_eq!(path_error.to_string(), bytes_error.to_string());
}

#[test]
fn erdas_gis_annotations_follow_absolute_roi_in_both_layouts() {
    const BANDS: usize = 220;
    let lan = include_bytes!("../../../samples/hyperspectral_cubes/synthetic/synthetic_aviris.lan");
    let spc = include_bytes!("../../../samples/hyperspectral_cubes/synthetic/synthetic_aviris.spc");
    let mut gis =
        include_bytes!("../../../samples/hyperspectral_cubes/synthetic/92AV3GT.GIS").to_vec();
    let sidecars = Arc::new(
        InMemorySidecars::new()
            .with("synthetic.spc", spc.to_vec())
            .with("92AV3GT.GIS", gis.clone()),
    );
    let options = ReadOptions::default().with_cube_window(CubeWindow::new(1, Some(3), 2, Some(5)));
    let pixels =
        open_with_sidecars_and_options("synthetic.lan", lan, sidecars.clone(), &options).unwrap();
    let cube_options = options.single_record();
    let cube =
        open_with_sidecars_and_options("synthetic.lan", lan, sidecars, &cube_options).unwrap();
    let cube = &cube[0];
    let signal = &cube.signals["raw_counts"];
    assert_eq!(signal.shape, [2, 3, BANDS]);
    assert_eq!(signal.coords["row"].values, [1.0, 2.0]);
    assert_eq!(signal.coords["col"].values, [2.0, 3.0, 4.0]);
    assert_eq!(signal.unit.as_deref(), Some("dn"));
    assert_eq!(signal.axis.unit, "nm");
    assert_eq!(&signal.values[..3], &[183., 286., 389.]);
    assert_eq!(
        cube.metadata["land_cover_class_grid"],
        json!([[13, 16, 2], [3, 6, 9]])
    );
    assert!(cube.targets.is_empty());
    for (index, record) in pixels.iter().enumerate() {
        assert_eq!(
            record.targets["land_cover_class"],
            cube.metadata["land_cover_class_grid"][index / 3][index % 3]
        );
        assert_eq!(
            record.signals["raw_counts"].values,
            signal.values[index * BANDS..(index + 1) * BANDS]
        );
        assert_eq!(record.provenance.sources, cube.provenance.sources);
    }
    for (source, bytes) in
        cube.provenance
            .sources
            .iter()
            .zip([lan.as_slice(), spc.as_slice(), &gis])
    {
        assert_eq!(source.sha256, sha256(bytes));
    }
    // Same byte count and magic with an incompatible spatial descriptor.
    gis[16..20].copy_from_slice(&1_u32.to_le_bytes());
    let misaligned = Arc::new(
        InMemorySidecars::new()
            .with("synthetic.spc", spc.to_vec())
            .with("92AV3GT.GIS", gis),
    );
    let error = open_with_sidecars_and_options("synthetic.lan", lan, misaligned, &cube_options)
        .unwrap_err();
    assert!(
        matches!(error, Error::InvalidRecord(message) if message.contains("does not match the cube dimensions"))
    );
}

#[test]
fn envi_int64_ignore_distinguishes_source_values_that_round_to_same_f64() {
    let signed = -(1_i64 << 53);
    let unsigned = 1_u64 << 53;
    for (data_type, observed, missing, exact_missing) in [
        (14, signed as u64, (signed - 1) as u64, json!(signed - 1)),
        (15, unsigned, unsigned + 1, json!(unsigned + 1)),
    ] {
        for byte_order in [0, 1] {
            let encode = |value: u64| {
                if byte_order == 0 {
                    value.to_le_bytes()
                } else {
                    value.to_be_bytes()
                }
            };
            let payload = [encode(observed), encode(missing)].concat();
            let scientific = if data_type == 14 {
                "-9.007199254740993e15"
            } else {
                "9.007199254740993e15"
            };
            for raw in [
                exact_missing.to_string(),
                format!("{exact_missing}.0"),
                scientific.to_string(),
            ] {
                let header = format!(
                    "ENVI\nfile type = ENVI Standard\nsamples = 1\nlines = 1\nbands = 2\n\
                    data type = {data_type}\nbyte order = {byte_order}\ndata ignore value = {raw}\n"
                );
                let sidecars =
                    Arc::new(InMemorySidecars::new().with("int64.hdr", header.into_bytes()));
                for options in [
                    ReadOptions::default(),
                    ReadOptions::default().single_record(),
                ] {
                    let records = open_with_sidecars_and_options(
                        "int64.img",
                        &payload,
                        sidecars.clone(),
                        &options,
                    )
                    .unwrap();
                    let values = &records[0].signals["spectrum"].values;
                    assert_eq!(
                        values[0],
                        if data_type == 14 {
                            signed as f64
                        } else {
                            unsigned as f64
                        }
                    );
                    assert!(values[1].is_nan());
                    let envi = &records[0].metadata["envi"];
                    assert_eq!(envi["data_ignore_value"], exact_missing);
                    assert_eq!(envi["data_ignore_value_raw"], raw);
                }
            }
        }
    }
}

fn envi_wide_payload(values: &[i128], byte_order: usize) -> Vec<u8> {
    values
        .iter()
        .flat_map(|&value| {
            let bits = value as u64; // Both unsigned and two's-complement signed words.
            if byte_order == 0 {
                bits.to_le_bytes()
            } else {
                bits.to_be_bytes()
            }
        })
        .collect()
}

#[test]
fn envi_wide_standard_preserves_exact_values_and_checks_only_selected_voxels() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("wide.img");
    for (data_type, exact, inexact) in [
        (
            14,
            [
                i128::from(i64::MIN),
                -(1 << 60) - 256,
                (1 << 53) + 2,
                (1 << 63) - 1024,
            ],
            [
                i128::from(i64::MAX),
                i128::from(i64::MIN) + 1,
                (1 << 53) + 1,
            ],
        ),
        (
            15,
            [
                (1 << 53) - 1,
                (1 << 53) + 2,
                (1 << 63) + 2048,
                (1 << 64) - 2048,
            ],
            [i128::from(u64::MAX), (1 << 63) + 1, (1 << 53) + 1],
        ),
    ] {
        for byte_order in [0, 1] {
            let header = format!(
                "ENVI\nfile type = ENVI Standard\nsamples = 5\nlines = 1\nbands = 1\n\
                data type = {data_type}\nbyte order = {byte_order}\n"
            );
            std::fs::write(path.with_extension("hdr"), &header).unwrap();
            let sidecars = Arc::new(InMemorySidecars::new().with("wide.hdr", header.into_bytes()));
            for unrepresentable in inexact {
                let mut words = exact.to_vec();
                words.push(unrepresentable);
                let payload = envi_wide_payload(&words, byte_order);
                std::fs::write(&path, &payload).unwrap();
                let window = CubeWindow::new(0, Some(1), 0, Some(4));
                let mut scene = open_envi_scene(&path).unwrap();
                let range = scene.read_window(window.clone()).unwrap();
                let decoded: Vec<_> = range.signals["spectrum"]
                    .values
                    .iter()
                    .map(|&value| value as i128)
                    .collect();
                assert_eq!(decoded, exact);
                let range_error = scene
                    .read_window(CubeWindow::new(0, Some(1), 4, Some(5)))
                    .unwrap_err();
                let options = ReadOptions::default().with_cube_window(window);
                for options in [options.clone(), options.single_record()] {
                    let disk = open_path_with_options(&path, &options).unwrap();
                    let memory = open_with_sidecars_and_options(
                        "wide.img",
                        &payload,
                        sidecars.clone(),
                        &options,
                    )
                    .unwrap();
                    for records in [disk, memory] {
                        let decoded: Vec<_> = records
                            .iter()
                            .flat_map(|record| &record.signals["spectrum"].values)
                            .map(|&value| value as i128)
                            .collect();
                        assert_eq!(decoded, exact);
                    }
                }
                let sparse = ReadOptions::default().with_cube_mask(CubeMask::new(vec![
                    (0, 2),
                    (0, 0),
                    (0, 2),
                ]));
                let spectra = open_path_with_options(&path, &sparse).unwrap();
                assert_eq!(
                    spectra
                        .iter()
                        .map(|record| record.signals["spectrum"].values[0] as i128)
                        .collect::<Vec<_>>(),
                    [exact[2], exact[0], exact[2]]
                );
                for options in [
                    ReadOptions::default(),
                    ReadOptions::default().single_record(),
                ] {
                    let path_error = open_path_with_options(&path, &options).unwrap_err();
                    let bytes_error = open_with_sidecars_and_options(
                        "wide.img",
                        &payload,
                        sidecars.clone(),
                        &options,
                    )
                    .unwrap_err();
                    for error in [path_error, bytes_error] {
                        assert!(matches!(error, Error::InvalidRecord(message)
                            if message == format!("ENVI 64-bit integer {unrepresentable} cannot be represented exactly as f64")));
                    }
                }
                assert!(matches!(range_error, Error::InvalidRecord(message)
                    if message == format!("ENVI 64-bit integer {unrepresentable} cannot be represented exactly as f64")));
            }
        }
    }
}

#[test]
fn envi_wide_sli_checks_declared_measurements_in_both_entry_points() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("wide.sli");
    let header_path = path.with_extension("hdr");
    for (data_type, byte_order, exact, unrepresentable) in [
        (
            14,
            1,
            [i128::from(i64::MIN), (1 << 63) - 1024],
            i128::from(i64::MAX),
        ),
        (
            15,
            0,
            [(1_i128 << 53) + 2, (1_i128 << 64) - 2048],
            i128::from(u64::MAX),
        ),
    ] {
        let header = format!(
            "ENVI\nfile type = ENVI Spectral Library\nsamples = 2\nlines = 1\nbands = 1\n\
            data type = {data_type}\nbyte order = {byte_order}\n"
        );
        // SLI keeps its raw-value contract even with a declared ignore value.
        let header = format!("{header}data ignore value = {unrepresentable}\n");
        std::fs::write(&header_path, &header).unwrap();
        let sidecars = Arc::new(InMemorySidecars::new().with("wide.hdr", header.into_bytes()));
        // The extra inexact word lies beyond the declared spectra.
        let payload = envi_wide_payload(&[exact[0], exact[1], unrepresentable], byte_order);
        std::fs::write(&path, &payload).unwrap();
        let options = ReadOptions::default();
        for records in [
            open_path_with_options(&path, &options).unwrap(),
            open_with_sidecars_and_options("wide.sli", &payload, sidecars.clone(), &options)
                .unwrap(),
        ] {
            let record = &records[0];
            let values = &record.signals["spectrum"].values;
            assert_eq!(
                values
                    .iter()
                    .map(|&value| value as i128)
                    .collect::<Vec<_>>(),
                exact
            );
            assert!(record
                .provenance
                .warnings
                .iter()
                .any(|warning| warning == "envi_sli_payload_trailing_values:1"));
        }
        let payload = envi_wide_payload(&[exact[0], unrepresentable], byte_order);
        std::fs::write(&path, &payload).unwrap();
        for error in [
            open_path_with_options(&path, &options).unwrap_err(),
            open_with_sidecars_and_options("wide.sli", &payload, sidecars, &options).unwrap_err(),
        ] {
            assert!(matches!(error, Error::InvalidRecord(message)
                if message == format!("ENVI 64-bit integer {unrepresentable} cannot be represented exactly as f64")));
        }
    }
}

#[test]
fn envi_rejects_fractional_and_out_of_range_integer_sentinels() {
    for sentinel in [
        "9007199254740990.9",
        "9.0071992547409909e15",
        "1e2147483647",
    ] {
        let payload = [
            9_007_199_254_740_991_i64.to_le_bytes(),
            23_i64.to_le_bytes(),
        ]
        .concat();
        let header = format!(
            "ENVI\nfile type = ENVI Standard\nsamples = 1\nlines = 1\nbands = 2\n\
            data type = 14\nbyte order = 0\ndata ignore value = {sentinel}\n"
        );
        let sidecars = Arc::new(InMemorySidecars::new().with("int64.hdr", header.into_bytes()));
        let records = open_with_sidecars_and_options(
            "int64.img",
            &payload,
            sidecars,
            &ReadOptions::default(),
        )
        .unwrap();
        let record = &records[0];
        assert_eq!(
            record.signals["spectrum"].values,
            [9_007_199_254_740_991., 23.]
        );
        assert_eq!(record.metadata["envi"]["data_ignore_value_raw"], sentinel);
        assert!(record.metadata["envi"]["data_ignore_value"].is_null());
        assert!(record
            .provenance
            .warnings
            .iter()
            .any(|warning| warning == "envi_standard_invalid_data_ignore_value"));
    }
}

#[test]
fn envi_float_missing_voxels_survive_record_and_csv_exports() {
    let payload: Vec<_> = [
        0.1_f32,
        -9999.,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NAN,
        42.,
    ]
    .into_iter()
    .flat_map(f32::to_le_bytes)
    .collect();
    let header = b"ENVI\nfile type = ENVI Standard\nsamples = 1\nlines = 1\nbands = 6\n\
        data type = 4\nbyte order = 0\ndata ignore value = -9999\nwavelength = {400, 500, 600, 700, 800, 900}\n";
    let sidecars = Arc::new(InMemorySidecars::new().with("floats.hdr", header.to_vec()));
    for options in [
        ReadOptions::default(),
        ReadOptions::default().single_record(),
    ] {
        let records =
            open_with_sidecars_and_options("floats.img", &payload, sidecars.clone(), &options)
                .unwrap();
        let values = &records[0].signals["spectrum"].values;
        assert_eq!(values[0], f64::from(0.1_f32));
        assert!(values[1..5].iter().all(|value| value.is_nan()));
        assert_eq!(values[5], 42.);
        let json = write_records(&records, "records-json", &WriteOptions::default()).unwrap();
        assert!(json
            .losses
            .iter()
            .any(|loss| loss.code == "nonfinite_as_null"));
        let output: serde_json::Value = serde_json::from_slice(&json.files[0].bytes).unwrap();
        assert_eq!(
            output[0]["signals"]["spectrum"]["values"],
            json!([f64::from(0.1_f32), null, null, null, null, 42.])
        );
        let csv = write_records(&records, "csv", &WriteOptions::default()).unwrap();
        let text = std::str::from_utf8(&csv.files[0].bytes).unwrap();
        assert!(text.trim_end().ends_with(",,,,,42"), "{text}");
        assert!(!text.contains("-9999"), "{text}");
    }
}

#[test]
fn envi_rotation_is_retained_and_bad_band_flags_require_exact_values() {
    let base = std::str::from_utf8(HEADER).unwrap();
    for options in [
        ReadOptions::default(),
        ReadOptions::default().single_record(),
    ] {
        for (rotation, flags, expected_warning, expected_bbl) in [
            (
                "15",
                "1.000000, 0.000000",
                "envi_standard_unsupported_map_rotation",
                json!([1, 0]),
            ),
            (
                "bad",
                "1.000000000000000000001, 0",
                "envi_standard_invalid_map_rotation",
                json!(null),
            ),
        ] {
            let header = base
                .replace(
                    "units=Meters",
                    &format!("units=Meters, rotation={rotation}"),
                )
                .replace("bbl = {1, 0}", &format!("bbl = {{{flags}}}"));
            let sidecars =
                Arc::new(InMemorySidecars::new().with("rotated.hdr", header.into_bytes()));
            let records =
                open_with_sidecars_and_options("rotated.img", PAYLOAD, sidecars, &options).unwrap();
            let record = &records[0];
            assert_eq!(record.metadata["envi"]["bbl"], expected_bbl);
            assert_eq!(record.metadata["envi"]["bbl_raw"], flags);
            assert_eq!(
                record.metadata.get("map_rotation_degrees"),
                (rotation == "15").then_some(&json!(15.0))
            );
            assert!(!record.metadata.contains_key("spatial_x"));
            assert!(!record.metadata.contains_key("spatial_y"));
            assert!(record
                .provenance
                .warnings
                .contains(&expected_warning.to_string()));
            assert_eq!(
                record
                    .provenance
                    .warnings
                    .iter()
                    .any(|warning| warning == "envi_standard_invalid_bad_band_list"),
                expected_bbl.is_null()
            );
        }
    }
}

#[test]
fn envi_geographic_map_identifies_datum_without_a_utm_zone() {
    let header = std::str::from_utf8(HEADER).unwrap().replace(
        "UTM, 2, 2, 500000, 4100000, 30, 20, 50, North, WGS-84, units=Meters",
        "Geographic Lat/Lon, 2, 2, -75, 43, 0.1, 0.2, WGS-84, units=Degrees",
    );
    let sidecars = Arc::new(InMemorySidecars::new().with("geographic.hdr", header.into_bytes()));
    let options = ReadOptions::default().with_cube_window(CubeWindow::new(1, Some(2), 1, Some(2)));
    for read_options in [options.clone(), options.single_record()] {
        let records = open_with_sidecars_and_options(
            "geographic.img",
            PAYLOAD,
            sidecars.clone(),
            &read_options,
        )
        .unwrap();
        let metadata = &records[0].metadata;
        assert_eq!(metadata["map_datum"], "WGS-84");
        assert_eq!(metadata["map_unit"], "degree");
        assert!(!metadata.contains_key("map_zone"));
        assert!(!metadata.contains_key("map_hemisphere"));
        assert_eq!(metadata["envi"]["map_info_parsed"]["datum"], "WGS-84");
        if !read_options.single_record_cube {
            assert_eq!(metadata["spatial_x"], -75.);
            assert_eq!(metadata["spatial_y"], 43.);
        }
    }
}

#[test]
fn envi_rejects_a_declared_malformed_offset_in_library_and_standard_routes() {
    let dir = tempfile::tempdir().unwrap();
    let library_hdr = include_str!("../../../samples/envi_sli/synthetic_lib.hdr");
    let library_bytes = include_bytes!("../../../samples/envi_sli/synthetic_lib.sli");
    for (name, header, bytes) in [
        ("bad.sli", library_hdr, library_bytes.as_slice()),
        ("bad.img", std::str::from_utf8(HEADER).unwrap(), PAYLOAD),
    ] {
        for malformed in [
            "",
            "no offset",
            "-1",
            "128.0",
            "99999999999999999999999999999",
        ] {
            let header = header
                .lines()
                .map(|line| {
                    if line.trim_start().starts_with("header offset") {
                        format!("header offset = {malformed}")
                    } else {
                        line.to_string()
                    }
                })
                .collect::<Vec<_>>()
                .join("\n");
            let path = dir.path().join(name);
            let header_path = path.with_extension("hdr");
            std::fs::write(&path, bytes).unwrap();
            std::fs::write(&header_path, &header).unwrap();
            let sidecars = Arc::new(InMemorySidecars::new().with("bad.hdr", header.into_bytes()));
            let options = ReadOptions::default();
            let path_error = open_path_with_options(&path, &options).unwrap_err();
            let memory_error =
                open_with_sidecars_and_options(name, bytes, sidecars, &options).unwrap_err();
            for error in [path_error, memory_error] {
                assert!(matches!(error, Error::InvalidRecord(message)
                    if message == format!("invalid ENVI header offset: {malformed}")));
            }
        }
    }
}
