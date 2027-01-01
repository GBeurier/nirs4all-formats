//! Paired SGSpecDB record and dictionary streams. The two versions have
//! different fixed headers. Neither header specifies a trusted axis unit.
use crate::{Error, Result};
use std::collections::{BTreeMap, HashSet};

/// One record with its native identifier, grid and dictionary annotations.
#[derive(Debug)]
pub struct SgSpectrum {
    pub key: u32,
    pub label: String,
    pub fields: BTreeMap<String, Option<String>>,
    pub axis: Vec<f64>,
    pub values: Vec<f64>,
}

fn invalid(reason: &str) -> Error {
    Error::InvalidRecord(format!("SGSpecDB: {reason}"))
}

struct Input<'a>(&'a [u8]);

impl<'a> Input<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let (data, tail) = self
            .0
            .split_at_checked(n)
            .ok_or_else(|| invalid("truncated stream"))?;
        self.0 = tail;
        Ok(data)
    }
    fn u16(&mut self) -> Result<usize> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()) as usize)
    }
    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn float(&mut self) -> Result<f64> {
        let number = f64::from_le_bytes(self.take(8)?.try_into().unwrap());
        if !number.is_finite() {
            return Err(invalid("nonfinite coordinate or value"));
        }
        Ok(number)
    }
    fn word(&mut self) -> Result<String> {
        let size = self.u16()?;
        let data = self.take(size)?;
        if data.is_empty() || !data.is_ascii() || data.iter().any(u8::is_ascii_control) {
            return Err(invalid("invalid dictionary text"));
        }
        Ok(std::str::from_utf8(data).unwrap().to_owned())
    }
    fn header(&mut self) -> Result<(bool, usize)> {
        if self.take(10)? != b"\x08\x00SGSpecDB" {
            return Err(invalid("missing signature"));
        }
        let wide = match self.float()? {
            32.0 => false,
            64.0 => true,
            _ => return Err(invalid("unsupported layout")),
        };
        let n = self.u32()? as usize;
        if !(1..=64).contains(&n) {
            return Err(invalid("invalid field count"));
        }
        Ok((wide, n))
    }
}

/// Read the SGDR spectra and the matching SGDD definitions of one library.
/// Dictionary codes are zero-based. The absent code is retained as None.
pub fn read_sgspecdb(sgdr: &[u8], sgdd: &[u8]) -> Result<Vec<SgSpectrum>> {
    let mut data = Input(sgdr);
    let mut dict = Input(sgdd);
    let (wide, n) = data.header()?;
    if dict.header()? != (wide, n) {
        return Err(invalid("mismatched dictionary"));
    }
    let marker = b"\x06\x00method";
    let mut positions = dict
        .0
        .windows(marker.len())
        .enumerate()
        .filter(|(_, w)| *w == marker);
    let Some((start, _)) = positions.next() else {
        return Err(invalid("missing method dictionary"));
    };
    if positions.next().is_some() {
        return Err(invalid("ambiguous dictionary"));
    }
    dict.take(start)?;
    let mut defs = Vec::new();
    for _ in 0..n {
        let field = dict.word()?;
        let count = dict.u16()?;
        if count == 0 || defs.iter().any(|(name, _)| name == &field) {
            return Err(invalid("empty or duplicate field"));
        }
        let terms = (0..count)
            .map(|_| dict.word())
            .collect::<Result<Vec<_>>>()?;
        defs.push((field, terms));
    }
    if !dict.0.is_empty() {
        return Err(invalid("trailing dictionary bytes"));
    }
    let mut records = Vec::new();
    let mut seen = HashSet::new();
    let count = data.u32()?;
    if count == 0 {
        return Err(invalid("empty library"));
    }
    for _ in 0..count {
        let key = data.u32()?;
        if !seen.insert(key) {
            return Err(invalid("duplicate record key"));
        }
        let label = data.word()?.trim().to_owned();
        if label.is_empty() {
            return Err(invalid("blank record name"));
        }
        let mut fields = BTreeMap::new();
        for (field, terms) in &defs {
            let value = match data.u32()? {
                u32::MAX => None,
                k => Some(
                    terms
                        .get(k as usize)
                        .ok_or_else(|| invalid("invalid dictionary code"))?
                        .clone(),
                ),
            };
            fields.insert(field.clone(), value);
        }
        let mut header = Input(data.take(if wide { 992 } else { 936 })?);
        header.take(848)?;
        let first = header.float()?;
        let step = header.float()?;
        header.take(if wide { 64 } else { 24 })?;
        let width = header.u32()? as usize;
        if width < 2
            || width > data.0.len() / 8
            || step == 0.0
            || !(first + step * (width - 1) as f64).is_finite()
        {
            return Err(invalid("invalid grid or truncated record"));
        }
        let axis = (0..width).map(|i| first + step * i as f64).collect();
        let values = (0..width)
            .map(|_| data.float())
            .collect::<Result<Vec<_>>>()?;
        records.push(SgSpectrum {
            key,
            label,
            fields,
            axis,
            values,
        });
    }
    if !data.0.is_empty() {
        return Err(invalid("trailing record bytes"));
    }
    Ok(records)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn pair(wide: bool) -> (Vec<u8>, Vec<u8>) {
        let mut data = b"\x08\x00SGSpecDB".to_vec();
        data.extend(if wide { 64f64 } else { 32f64 }.to_le_bytes());
        data.extend(1u32.to_le_bytes());
        let mut dict = data.clone();
        dict.extend(b"\x06\x00method\x01\x00\x04\x00FTIR");
        data.extend(1u32.to_le_bytes());
        data.extend(7u32.to_le_bytes());
        data.extend(b"\x01\x00A");
        data.extend(0u32.to_le_bytes());
        let mut header = vec![0; if wide { 992 } else { 936 }];
        header[848..856].copy_from_slice(&12f64.to_le_bytes());
        header[856..864].copy_from_slice(&(-2f64).to_le_bytes());
        let pos = if wide { 928 } else { 888 };
        header[pos..pos + 4].copy_from_slice(&2u32.to_le_bytes());
        data.extend(header);
        data.extend(0.0f64.to_le_bytes());
        data.extend(1.0f64.to_le_bytes());
        (data, dict)
    }
    #[test]
    fn both_layouts_preserve_grid_and_dictionary() {
        for wide in [false, true] {
            let (mut data, dict) = pair(wide);
            let records = read_sgspecdb(&data, &dict).unwrap();
            assert_eq!(records[0].axis, [12., 10.]);
            assert_eq!(records[0].values, [0., 1.]);
            assert_eq!(records[0].fields["method"].as_deref(), Some("FTIR"));
            assert!(read_sgspecdb(&data, &pair(!wide).1).is_err());
            data[33] = 1;
            assert!(read_sgspecdb(&data, &dict).is_err());
            data[33] = 0;
            data.pop();
            assert!(read_sgspecdb(&data, &dict).is_err());
        }
    }
}
