//! Release builds include the signed Intel console. No runtime downloads and
//! no service installation. An explicit development override takes priority.
use std::{ffi::OsString, path::PathBuf};
pub const BUNDLED: bool = cfg!(feature = "bundle-presentmon");
pub struct Console {
    pub path: PathBuf,
    #[cfg(feature = "bundle-presentmon")]
    _temporary: Option<Temporary>,
}
impl Console {
    fn existing(path: OsString) -> Option<Self> {
        let path = PathBuf::from(path);
        path.is_absolute().then_some(Self {
            path,
            #[cfg(feature = "bundle-presentmon")]
            _temporary: None,
        })
    }
    pub fn prepare() -> Option<Self> {
        let consented = std::env::args_os().any(|a| a == "--consented");
        if !consented && let Some(path) = std::env::var_os("FASTESTMON_PRESENTMON") {
            return Self::existing(path);
        }
        #[cfg(feature = "bundle-presentmon")]
        if let Ok(file) = Temporary::extract() {
            return Some(Self {
                path: file.path.clone(),
                _temporary: Some(file),
            });
        }
        if consented {
            return None;
        }
        Self::existing(crate::frames::presentmon_path()?)
    }
}
#[cfg(feature = "bundle-presentmon")]
const IMAGE: &[u8] = include_bytes!("../.artifacts/PresentMon-2.6.1-x64.exe");
#[cfg(feature = "bundle-presentmon")]
struct Temporary {
    path: PathBuf,
    locked: Option<std::fs::File>,
    created: bool,
}
#[cfg(feature = "bundle-presentmon")]
impl Temporary {
    fn extract() -> std::io::Result<Self> {
        use std::{
            fs::{self, OpenOptions},
            io::{self, Read, Write},
            os::windows::fs::OpenOptionsExt,
            time::{SystemTime, UNIX_EPOCH},
        };
        let base = std::env::temp_dir();
        if !base.is_absolute() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir = base.join(format!("FastestMon-PM-{}-{nonce}", std::process::id()));
        fs::create_dir(&dir)?;
        let mut temp = Self {
            path: dir.join("PresentMon-2.6.1-x64.exe"),
            locked: None,
            created: false,
        };
        let mut writer = OpenOptions::new()
            .write(true)
            .create_new(true)
            .share_mode(0)
            .open(&temp.path)?;
        temp.created = true;
        writer.write_all(IMAGE)?;
        drop(writer);
        // Compare the bytes after reopening and deny modification while in use.
        let mut file = OpenOptions::new()
            .read(true)
            .share_mode(windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ)
            .open(&temp.path)?;
        if file.metadata()?.len() != IMAGE.len() as u64 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut buffer = [0; 16384];
        for part in IMAGE.chunks(buffer.len()) {
            file.read_exact(&mut buffer[..part.len()])?;
            if part != &buffer[..part.len()] {
                return Err(io::ErrorKind::InvalidData.into());
            }
        }
        temp.locked = Some(file);
        Ok(temp)
    }
}
#[cfg(feature = "bundle-presentmon")]
impl Drop for Temporary {
    fn drop(&mut self) {
        self.locked.take();
        if self.created {
            let _ = std::fs::remove_file(&self.path);
        }
        if let Some(dir) = self.path.parent() {
            let _ = std::fs::remove_dir(dir);
        }
    }
}
#[cfg(all(test, feature = "bundle-presentmon"))]
#[test]
fn signed_console_round_trip() {
    let file = Temporary::extract().unwrap();
    let path = file.path.clone();
    assert_eq!(std::fs::read(&path).unwrap(), IMAGE);
    assert!(std::fs::OpenOptions::new().write(true).open(&path).is_err());
    drop(file);
    assert!(!path.exists());
}
