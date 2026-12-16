//! Read only Type 17 configured transfer rates. Raw SMBIOS bytes and string
//! fields never leave this module. Cached for the lifetime of the sampler.
use windows_sys::Win32::System::SystemInformation::{GetSystemFirmwareTable, RSMB};
pub fn rates() -> Vec<u32> {
    let len = unsafe { GetSystemFirmwareTable(RSMB, 0, std::ptr::null_mut(), 0) };
    if !(8..=16 * 1024 * 1024).contains(&len) {
        return vec![];
    }
    let mut data = vec![0; len as usize];
    if unsafe { GetSystemFirmwareTable(RSMB, 0, data.as_mut_ptr(), len) } != len {
        return vec![];
    }
    parse(&data).unwrap_or_default()
}
fn parse(data: &[u8]) -> Option<Vec<u32>> {
    let length = u32::from_le_bytes(data.get(4..8)?.try_into().ok()?) as usize;
    let mut records = data.get(8..8 + length)?;
    let mut values = Vec::new();
    while !records.is_empty() {
        let kind = records[0];
        if kind == 127 {
            break;
        }
        let size = *records.get(1)? as usize;
        if size < 4 {
            return None;
        }
        let fields = records.get(..size)?;
        if kind == 17 && size >= 34 && fields[12..14] != [0, 0] {
            // Configured speed, not the manufacturer's maximum speed.
            let rate = match u16::from_le_bytes([fields[32], fields[33]]) {
                65535 if size >= 92 => u32::from_le_bytes(fields[88..92].try_into().ok()?),
                65535 => 0,
                n => n as u32,
            };
            if rate > 0 && rate < 1_000_000 {
                values.push(rate);
            }
        }
        let strings = records.get(size..)?;
        let end = strings.windows(2).position(|pair| pair == [0, 0])?;
        records = &strings[end + 2..];
    }
    values.sort_unstable();
    values.dedup();
    Some(values)
}
#[test]
fn ignores_strings_empty_slots_and_incomplete_tables() {
    let mut data = vec![0; 8];
    for n in [0u16, 6400, 6400, 65535] {
        let mut record = vec![0; 92];
        record[0] = 17;
        record[1] = 92;
        record[12] = 1;
        record[32..34].copy_from_slice(&n.to_le_bytes());
        record[88..92].copy_from_slice(&72000u32.to_le_bytes());
        data.extend(record);
        data.extend(b"vendor\0serial\0\0");
    }
    let len = (data.len() - 8) as u32;
    data[4..8].copy_from_slice(&len.to_le_bytes());
    assert_eq!(parse(&data), Some(vec![6400, 72000]));
    data[20] = 0;
    data[20 + 107] = 0;
    data[20 + 214] = 0;
    assert_eq!(parse(&data), Some(vec![72000]));
    for i in 0..data.len() {
        assert_eq!(parse(&data[..i]), None);
    }
    data[9] = 0;
    assert_eq!(parse(&data), None);
}
