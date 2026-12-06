//! Intel HEX files (`data/hex_file.cpp` of cc-tool): loading into a
//! section store and saving one.

use std::io::Write;
use std::path::Path;

use crate::data::{DataSection, DataSectionStore};
use crate::{Error, Result};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HexError {
    CrcMismatch,
    NoHeader,
    BadFormat,
    UnknownType,
    SizeMismatch,
    BadCharacter,
    SectionOverlapping,
}

const RT_DATA: u8 = 0;
const RT_EOF: u8 = 1;
const RT_EX_SEGMENT_ADDRESS: u8 = 2;
const RT_EX_LINEAR_ADDRESS: u8 = 4;
const MAX_TYPE_NUMBER: u8 = 5;

struct Record {
    kind: u8,
    address: usize,
    data: Vec<u8>,
}

fn parse_record(line: &str, ignore_crc: bool) -> std::result::Result<Record, HexError> {
    let bytes = line.as_bytes();
    if bytes.first() != Some(&b':') {
        return Err(HexError::NoHeader);
    }
    if bytes.len().is_multiple_of(2) || bytes.len() > 1024 {
        return Err(HexError::SizeMismatch);
    }
    let record_size = bytes.len() / 2;
    let mut data = Vec::with_capacity(record_size);
    for pair in bytes[1..].chunks(2) {
        let s = std::str::from_utf8(pair).map_err(|_| HexError::BadCharacter)?;
        if !pair.iter().all(u8::is_ascii_hexdigit) {
            return Err(HexError::BadCharacter);
        }
        data.push(u8::from_str_radix(s, 16).map_err(|_| HexError::BadCharacter)?);
    }
    if !ignore_crc && data.iter().fold(0u8, |a, b| a.wrapping_add(*b)) != 0 {
        return Err(HexError::CrcMismatch);
    }
    let data_size = data[0] as usize;
    if data_size + 5 != record_size {
        return Err(HexError::SizeMismatch);
    }
    let kind = data[3];
    if kind > MAX_TYPE_NUMBER {
        return Err(HexError::UnknownType);
    }
    let mut address = (usize::from(data[1]) << 8) | usize::from(data[2]);
    if kind == RT_EX_SEGMENT_ADDRESS {
        if data_size != 2 || address != 0 {
            return Err(HexError::BadFormat);
        }
        address = ((usize::from(data[4]) << 8) | usize::from(data[5])) << 4;
    }
    if kind == RT_EX_LINEAR_ADDRESS {
        if data_size != 2 || address != 0 {
            return Err(HexError::BadFormat);
        }
        address = ((usize::from(data[4]) << 8) | usize::from(data[5])) << 16;
    }
    Ok(Record {
        kind,
        address,
        data: if kind == RT_DATA {
            data[4..4 + data_size].to_vec()
        } else {
            Vec::new()
        },
    })
}

fn hex_file_error(file_name: &str, error: HexError, line: usize) -> Error {
    let what = match error {
        HexError::CrcMismatch => format!("CRC mismatch, line: {line}"),
        HexError::NoHeader => format!("Record header not found, line: {line}"),
        HexError::BadFormat => format!("Record format error, line: {line}"),
        HexError::UnknownType => format!("Unknown record type, line: {line}"),
        HexError::SizeMismatch => format!("Record size mismatch, line: {line}"),
        HexError::BadCharacter => format!("Unexpected character, line: {line}"),
        HexError::SectionOverlapping => "Sections overlapped".to_string(),
    };
    Error::new(format!("File '{file_name}' load error: {what}"))
}

/// Parses HEX text into a store.
pub fn hex_parse(
    text: &str,
    file_name: &str,
    ignore_crc: bool,
    allow_overlapping_records: bool,
) -> Result<DataSectionStore> {
    let mut store = DataSectionStore::new();
    let mut prefix = 0usize;
    let mut section: Option<DataSection> = None;
    let mut line_number = 0;
    for raw in text.split('\n') {
        line_number += 1;
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        if line.is_empty() {
            continue;
        }
        let record = parse_record(line, ignore_crc)
            .map_err(|e| hex_file_error(file_name, e, line_number))?;
        match record.kind {
            RT_EOF => {}
            RT_DATA => {
                let address = record.address | prefix;
                if let Some(s) = section.take_if(|s| s.next_address() != address)
                    && !store.add_section(s, allow_overlapping_records)
                {
                    return Err(hex_file_error(
                        file_name,
                        HexError::SectionOverlapping,
                        line_number,
                    ));
                }
                section
                    .get_or_insert_with(|| DataSection::new(address, Vec::new()))
                    .data
                    .extend(record.data);
            }
            RT_EX_SEGMENT_ADDRESS | RT_EX_LINEAR_ADDRESS => prefix = record.address,
            _ => {}
        }
    }
    if let Some(s) = section
        && !store.add_section(s, allow_overlapping_records)
    {
        return Err(hex_file_error(
            file_name,
            HexError::SectionOverlapping,
            line_number,
        ));
    }
    Ok(store)
}

/// Loads a HEX file.
pub fn hex_file_load(
    path: &Path,
    ignore_crc: bool,
    allow_overlapping_records: bool,
) -> Result<DataSectionStore> {
    let name = path.display().to_string();
    let bytes =
        std::fs::read(path).map_err(|_| Error::new(format!("Unable to open file {name}")))?;
    let text = String::from_utf8_lossy(&bytes);
    hex_parse(&text, &name, ignore_crc, allow_overlapping_records)
}

fn data_record(out: &mut String, address: usize, data: &[u8]) {
    let head = [data.len() as u8, (address >> 8) as u8, address as u8, 0x00];
    let sum = head.iter().chain(data).fold(0u8, |a, b| a.wrapping_add(*b));
    out.push(':');
    for b in head.iter().chain(data) {
        out.push_str(&format!("{b:02X}"));
    }
    out.push_str(&format!("{:02X}\r\n", 0u8.wrapping_sub(sum)));
}

fn segment_record(out: &mut String, segment: u16) {
    let rec = [0x02, 0x00, 0x00, 0x02, (segment >> 8) as u8, segment as u8];
    let sum = rec.iter().fold(0u8, |a, b| a.wrapping_add(*b));
    out.push(':');
    for b in rec {
        out.push_str(&format!("{b:02X}"));
    }
    out.push_str(&format!("{:02X}\r\n", 0u8.wrapping_sub(sum)));
}

/// The HEX text of a store: 16-byte records, extended segment address
/// records above 64 KB, CR LF line ends.
pub fn hex_format(store: &DataSectionStore) -> String {
    let mut out = String::new();
    let mut offset = 0usize;
    for s in store.sections() {
        let mut address = s.address;
        let mut size = s.size();
        while size > 0 {
            if address - offset > 0xFFFF {
                offset = address & !0x0F;
                segment_record(&mut out, (offset >> 4) as u16);
            }
            let n = size.min(16);
            let at = address - s.address;
            data_record(&mut out, address - offset, &s.data[at..at + n]);
            address += n;
            size -= n;
        }
    }
    out.push_str(":00000001FF\r\n");
    out
}

/// Saves a store as a HEX file.
pub fn hex_file_save(path: &Path, store: &DataSectionStore) -> Result<()> {
    let name = path.display().to_string();
    let mut f = std::fs::File::create(path)
        .map_err(|_| Error::new(format!("Unable to open file{name}")))?;
    f.write_all(hex_format(store).as_bytes())
        .map_err(|e| Error::new(format!("Unable to write file {name}: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_with_segments() {
        let mut st = DataSectionStore::new();
        st.add_section(DataSection::new(0, (0..40u8).collect::<Vec<_>>()), true);
        st.add_section(DataSection::new(0x1FFF8, vec![0xAA; 8]), true);
        let text = hex_format(&st);
        assert!(text.starts_with(":10000000000102030405060708090A0B0C0D0E0F78\r\n"));
        assert!(text.contains(":020000021FFFDE\r\n"));
        let back = hex_parse(&text, "t", false, false).unwrap();
        assert_eq!(back, st);
    }

    #[test]
    fn errors_name_the_line() {
        let e = hex_parse(":0100000000FE\n", "f.hex", false, false).unwrap_err();
        assert_eq!(
            e.to_string(),
            "File 'f.hex' load error: CRC mismatch, line: 1"
        );
        let e = hex_parse("\nxyz\n", "f.hex", false, false).unwrap_err();
        assert_eq!(
            e.to_string(),
            "File 'f.hex' load error: Record header not found, line: 2"
        );
    }

    #[test]
    fn linear_address() {
        let st = hex_parse(
            ":020000040001F9\r\n:0100000055AA\r\n:00000001FF\r\n",
            "t",
            false,
            false,
        )
        .unwrap();
        assert_eq!(st.sections()[0].address, 0x10000);
    }
}
