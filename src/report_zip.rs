//! Small, uncompressed ZIP for bounded UTF-8 reports. No user-supplied paths.
use std::{
    fs::File,
    io::{self, Write},
    path::PathBuf,
};
use windows_sys::Win32::System::SystemInformation::GetLocalTime;
fn crc(data: &[u8]) -> u32 {
    let mut c = !0u32;
    for b in data {
        c ^= *b as u32;
        for _ in 0..8 {
            c = (c >> 1) ^ ((0u32.wrapping_sub(c & 1)) & 0xedb88320);
        }
    }
    !c
}
fn archive(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut t = Default::default();
    unsafe {
        GetLocalTime(&mut t);
    }
    let date = ((t.wYear.clamp(1980, 2107) - 1980) << 9) | (t.wMonth << 5) | t.wDay;
    let time = (t.wHour << 11) | (t.wMinute << 5) | (t.wSecond / 2);
    let mut out = vec![];
    let mut index = vec![];
    for &(name, data) in files {
        let offset = out.len() as u32;
        let mut fields = vec![];
        for v in [20u16, 0x800, 0, time, date] {
            fields.extend(v.to_le_bytes());
        }
        for v in [crc(data), data.len() as u32, data.len() as u32] {
            fields.extend(v.to_le_bytes());
        }
        fields.extend((name.len() as u16).to_le_bytes());
        fields.extend([0, 0]);
        out.extend(b"PK\x03\x04");
        out.extend(&fields);
        out.extend(name.as_bytes());
        out.extend(data);
        index.extend(b"PK\x01\x02\x14\x00");
        index.extend(fields);
        index.extend([0; 10]);
        index.extend(offset.to_le_bytes());
        index.extend(name.as_bytes());
    }
    let offset = out.len() as u32;
    out.extend(&index);
    out.extend(b"PK\x05\x06\0\0\0\0");
    for _ in 0..2 {
        out.extend((files.len() as u16).to_le_bytes());
    }
    out.extend((index.len() as u32).to_le_bytes());
    out.extend(offset.to_le_bytes());
    out.extend([0, 0]);
    out
}
pub fn save(json: &str, summary: &str) -> io::Result<PathBuf> {
    let data = archive(&[
        ("report.json", json.as_bytes()),
        ("summary.txt", summary.as_bytes()),
    ]);
    let mut t = Default::default();
    unsafe { GetLocalTime(&mut t) };
    let name = format!(
        "FastestMon-report-{:04}{:02}{:02}-{:02}{:02}{:02}-{:03}.zip",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds
    );
    let mut error = io::Error::other("report");
    for dir in [
        std::env::current_exe()?.with_file_name(&name),
        std::env::temp_dir().join(name),
    ] {
        match File::create_new(&dir) {
            Ok(mut f) => {
                let r = f.write_all(&data).and_then(|_| f.sync_all());
                drop(f);
                match r {
                    Ok(()) => return Ok(dir),
                    Err(e) => {
                        error = e;
                        let _ = std::fs::remove_file(dir);
                    }
                }
            }
            Err(e) => error = e,
        }
    }
    Err(error)
}
#[test]
fn known_checksum() {
    assert_eq!(crc(b"123456789"), 0xcbf43926);
}
