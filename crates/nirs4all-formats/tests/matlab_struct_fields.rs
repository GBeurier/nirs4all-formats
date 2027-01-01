//! Synthetic little-endian MAT5 fixtures. Matrices below are written by column.
#![cfg(feature = "fmt-matlab")]

use nirs4all_formats::{
    read_arrays, read_fertigation_dso, read_mat5_struct_fields, ArrayValues, Mat5Field, NumberKind,
};
use std::path::Path;

fn element(tag: u32, payload: &[u8]) -> Vec<u8> {
    let mut bytes = tag.to_le_bytes().to_vec();
    bytes.extend((payload.len() as u32).to_le_bytes());
    bytes.extend(payload);
    bytes.resize(bytes.len().next_multiple_of(8), 0);
    bytes
}

fn mat_file(matrices: &[Vec<u8>]) -> Vec<u8> {
    let mut bytes = vec![b' '; 128];
    let signature = b"MATLAB 5.0 MAT-file";
    bytes[..signature.len()].copy_from_slice(signature);
    bytes[116..126].fill(0);
    bytes[125] = 1;
    bytes[126..].copy_from_slice(b"IM");
    bytes.extend(matrices.concat());
    bytes
}

fn flags(class: u32) -> Vec<u8> {
    element(6, &[class, 0].map(u32::to_le_bytes).concat())
}

fn matrix(name: &str, class: u32, dims: [u32; 2], payload: Vec<u8>) -> Vec<u8> {
    element(
        14,
        &[
            flags(class),
            element(5, &dims.map(u32::to_le_bytes).concat()),
            element(1, name.as_bytes()),
            payload,
        ]
        .concat(),
    )
}

fn structure(name: &str, fields: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let width = fields.iter().map(|(key, _)| key.len()).max().unwrap() + 1;
    let mut keys = Vec::new();
    for (key, _) in fields {
        keys.extend(key.as_bytes());
        keys.resize(keys.len() + width - key.len(), 0);
    }
    let mut body = element(5, &(width as i32).to_le_bytes());
    body.extend(element(1, &keys));
    for (_, value) in fields {
        body.extend(value);
    }
    matrix(name, 2, [1, 1], body)
}

fn opaque(name: &str, class: &str, reference: Vec<u8>) -> Vec<u8> {
    element(
        14,
        &[
            flags(17),
            element(1, name.as_bytes()),
            element(1, b"MCOS"),
            element(1, class.as_bytes()),
            reference,
        ]
        .concat(),
    )
}

fn numbers() -> Vec<u8> {
    matrix("", 6, [2, 3], element(2, &[1, 4, 2, 5, 3, 6]))
}

#[test]
fn cgl_recovers_split_by_sample_number_and_checks_values() {
    use nirs4all_formats::open_bytes;

    fn block(name: &str, rows: u32, values: &[u8], axis: &[u8]) -> Vec<u8> {
        let data = matrix(
            "",
            6,
            [rows, values.len() as u32 / rows],
            element(2, values),
        );
        let coordinates = matrix("", 6, [1, axis.len() as u32], element(2, axis));
        let scale = matrix("", 1, [1, 1], coordinates);
        structure(name, &[("data", data), ("axisscale", scale)])
    }

    let axis = &[110, 120, 130];
    let file = |last| {
        mat_file(&[
            block("Spectra", 2, &[1, 4, 2, 5, 3, 6], axis),
            block("PropVals", 2, &[11, 21, 12, 22, 13, 23, 14, 24], &[7, 2]),
            block("Xcal", 1, &[4, 5, 6], axis),
            block("Ycal", 1, &[21, 22, 23, 24], &[2]),
            block("Xtest", 1, &[1, 2, 3], axis),
            block("Ytest", 1, &[11, 12, 13, last], &[7]),
        ])
    };
    let records = open_bytes("cgl.mat", &file(14)).unwrap();
    assert_eq!(records.len(), 2);
    assert_eq!(records[0].metadata["sample_id"], 7);
    assert_eq!(records[0].metadata["source_split"], "test");
    assert_eq!(records[1].metadata["source_split"], "calibration");
    assert_eq!(
        records[0].signals["spectra"].axis.values,
        [110., 120., 130.]
    );
    assert_eq!(records[1].signals["spectra"].values, [4., 5., 6.]);
    assert_eq!(records[0].targets["Moisture_wt_pct"], 14.0);
    assert_eq!(records[1].targets["Casein_wt_pct"], 21.0);
    let err = open_bytes("cgl.mat", &file(99)).unwrap_err();
    assert!(err.to_string().contains("split values disagree"), "{err}");
}

#[test]
fn right_aligned_export_labels_keep_their_signal_columns() {
    let labels = |name: &str, rows: &[&str]| {
        let width = rows[0].len();
        let chars: Vec<u8> = (0..width)
            .flat_map(|column| rows.iter().map(move |row| row.as_bytes()[column]))
            .collect();
        let dims = [rows.len() as u32, width as u32];
        matrix(name, 4, dims, element(16, &chars))
    };
    let bytes = mat_file(&[
        labels("VarLabels0", &["fat", "  *", "  *"]),
        labels("ObjLabels", &[" s1", " s2"]),
        matrix("data", 6, [2, 3], element(2, &[1, 4, 2, 5, 3, 6])),
    ]);
    let records = nirs4all_formats::open_bytes("export.mat", &bytes).unwrap();
    assert_eq!(records[0].metadata["sample_id"], "s1");
    assert_eq!(records[0].targets["fat"], 1.0);
    assert_eq!(records[0].signals["signal_2"].values, [2., 3.]);
}

fn mixed_cells() -> Vec<u8> {
    let text = |value: &str| {
        matrix(
            "",
            4,
            [1, value.len() as u32],
            element(16, value.as_bytes()),
        )
    };
    matrix(
        "",
        1,
        [2, 3],
        [
            text(" high  "),
            numbers(),
            text("b"),
            text("e"),
            text("c"),
            text("f"),
        ]
        .concat(),
    )
}

#[test]
fn nested_fields_obey_coordinates_and_ignore_unsupported_siblings() {
    let complex = matrix(
        "z",
        6 | 0x800,
        [1, 1],
        [element(2, &[1]), element(2, &[2])].concat(),
    );
    let sparse = matrix(
        "sp",
        5,
        [1, 1],
        [element(5, &[]), element(5, &[0; 8]), element(9, &[])].concat(),
    );
    let object = opaque("when", "datetime", numbers());
    let wanted = structure("s", &[("mixed", mixed_cells()), ("bad", complex.clone())]);
    let bytes = mat_file(&[complex, sparse, wanted, object]);
    let decoded = read_mat5_struct_fields(&bytes, "s", &["mixed"]).unwrap();
    let cell = &decoded.fields["mixed"][0];
    let Mat5Field::Cells { shape, values } = cell else {
        panic!()
    };
    assert_eq!(shape, &[2, 3]);
    assert_eq!(values[0], Mat5Field::TextRows(vec![" high".into()]));
    assert_eq!(cell.cell_at(&[0, 1]), Some(&values[2]));
    assert_eq!(
        cell.cell_at(&[1, 2]),
        Some(&Mat5Field::TextRows(vec!["f".into()]))
    );
    let nested = cell.cell_at(&[1, 0]).unwrap();
    assert_eq!(
        nested,
        &Mat5Field::Numbers {
            shape: vec![2, 3],
            values: vec![1., 2., 3., 4., 5., 6.]
        }
    );
    assert_eq!(nested.number_at(&[1, 0]), Some(4.));
    assert_eq!(nested.number_at(&[0, 2]), Some(3.));
    assert_eq!(nested.number_at(&[0, 3]), None);
    assert_eq!(cell.cell_at(&[2, 0]), None);
    assert_eq!(cell.cell_at(&[0]), None);
    assert!(read_mat5_struct_fields(&bytes, "s", &["bad"]).is_err());
    assert!(read_mat5_struct_fields(&bytes, "when", &["bad"]).is_err());
    assert!(read_mat5_struct_fields(&bytes[..bytes.len() - 1], "s", &["mixed"]).is_err());
}

#[test]
fn packed_storage_does_not_override_numeric_class_or_logical_flag() {
    let matrices = [6, 7, 9, 9 | 0x200]
        .map(|class| matrix(&format!("v{class}"), class, [1, 2], element(2, &[1, 0])));
    let file = read_arrays(Path::new("types.mat"), &mat_file(&matrices), 4096).unwrap();
    let kinds = file
        .arrays
        .iter()
        .map(|a| {
            let Ok(ArrayValues::Numbers(n)) = &a.values else {
                panic!()
            };
            n.kind
        })
        .collect::<Vec<_>>();
    assert_eq!(
        kinds,
        [
            NumberKind::Float,
            NumberKind::Float,
            NumberKind::Integer,
            NumberKind::Boolean
        ]
    );
}

#[test]
fn positional_mcos_references_are_not_general_string_links() {
    let reference = matrix(
        "",
        13,
        [6, 1],
        element(
            6,
            &[0xdd000000u32, 2, 1, 1, 1, 1]
                .map(u32::to_le_bytes)
                .concat(),
        ),
    );
    let file = mat_file(&[structure(
        "s",
        &[("label", opaque("", "string", reference))],
    )]);
    let error = read_mat5_struct_fields(&file, "s", &["label"]).unwrap_err();
    assert!(error.to_string().contains("pinned tomato"));
}

#[test]
fn fertigation_file_wrapper_keeps_nested_coordinates_and_checks_profile_name() {
    let objects = (0..20)
        .flat_map(|i| match i {
            4 => numbers(),
            5 | 6 | 7 | 11 => mixed_cells(),
            _ => element(14, &[]),
        })
        .collect();
    let wrapper = opaque("", "FileWrapper__", matrix("", 1, [20, 1], objects));
    let mut workspace = b"\0\x01IM\0\0\0\0".to_vec();
    workspace.extend(structure("", &[("MCOS", wrapper)]));
    let file = |name| {
        mat_file(&[
            opaque(name, "dataset", numbers()),
            matrix("", 9, [1, workspace.len() as u32], element(2, &workspace)),
        ])
    };
    let fields = read_fertigation_dso(&file("Wastewater_fertigation_2026")).unwrap();
    assert_eq!(fields["data"].number_at(&[1, 1]), Some(5.));
    assert_eq!(
        fields["classlookup"]
            .cell_at(&[1, 0])
            .unwrap()
            .number_at(&[1, 2]),
        Some(6.)
    );
    assert!(read_fertigation_dso(&file("other")).is_err());
}
