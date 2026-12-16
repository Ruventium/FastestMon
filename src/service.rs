//! Optional PresentMon 3.4 frame-event API from Intel's locally installed SDK.
//! The worker owns the loader, session and query. The window only drains a bounded queue.
use std::{
    ffi::c_void,
    os::windows::ffi::OsStrExt,
    path::PathBuf,
    ptr::null_mut,
    sync::mpsc::{self, Receiver, Sender},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{FreeLibrary, HMODULE},
    System::{LibraryLoader::*, Performance::QueryPerformanceFrequency},
};

type Handle = *mut c_void;
type Version = unsafe extern "C" fn(*mut [u16; 20]) -> u32;
type Open = unsafe extern "C" fn(*mut Handle) -> u32;
type Release = unsafe extern "C" fn(Handle) -> u32;

type Command = unsafe extern "C" fn(Handle, u32) -> u32;
type Register = unsafe extern "C" fn(Handle, *mut Handle, *mut Element, u64, *mut u32) -> u32;
type Consume = unsafe extern "C" fn(Handle, u32, *mut u8, *mut u32) -> u32;
#[repr(C)]
#[derive(Default, Clone, Copy)]
struct Element {
    metric: u32,
    stat: u32,
    device: u32,
    index: u32,
    offset: u64,
    size: u64,
}
const _: () = assert!(size_of::<Element>() == 32);

struct Library(HMODULE);
impl Drop for Library {
    fn drop(&mut self) {
        unsafe {
            FreeLibrary(self.0);
        }
    }
}
struct Session {
    _dll: Library,
    session: Handle,
    query: Handle,
    pid: u32,
    close: Release,
    free: Release,
    stop: Command,
    consume: Consume,
    stride: usize,
    chain: usize,
    stamp: usize,
    frequency: f64,
}
impl Drop for Session {
    fn drop(&mut self) {
        unsafe {
            if self.pid != 0 {
                (self.stop)(self.session, self.pid);
            }
            if !self.query.is_null() {
                (self.free)(self.query);
            }
            (self.close)(self.session);
        }
    }
}
pub fn loader_path() -> Option<PathBuf> {
    let base = PathBuf::from(std::env::var_os("ProgramFiles")?).join("Intel/PresentMon");
    ["SDK", "PresentMonApplication"]
        .into_iter()
        .map(|dir| base.join(dir).join("PresentMonAPI2Loader.dll"))
        .find(|p| p.is_absolute() && p.is_file())
}
impl Session {
    fn open(pid: u32) -> Option<Self> {
        let path = loader_path()?;
        let path: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        // Each symbol uses the x64 ABI from the installed PresentMonAPI.h.
        // Check the version and all returned blob offsets before decoding any samples.
        unsafe {
            let module = LoadLibraryExW(
                path.as_ptr(),
                null_mut(),
                LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
            );
            if module.is_null() {
                return None;
            }
            let library = Library(module);
            macro_rules! symbol {
                ($name:expr,$ty:ty) => {
                    std::mem::transmute::<unsafe extern "system" fn() -> isize, $ty>(
                        GetProcAddress(module, $name.as_ptr().cast())?,
                    )
                };
            }
            let version = symbol!(c"pmGetApiVersion", Version);
            let mut v = [0u16; 20];
            if version(&mut v) != 0 || v[0] != 3 || v[1] < 4 {
                return None;
            }
            let open = symbol!(c"pmOpenSession", Open);
            let close = symbol!(c"pmCloseSession", Release);
            let register = symbol!(c"pmRegisterFrameQuery", Register);
            let free = symbol!(c"pmFreeFrameQuery", Release);
            let start = symbol!(c"pmStartTrackingProcess", Command);
            let stop = symbol!(c"pmStopTrackingProcess", Command);
            let consume = symbol!(c"pmConsumeFrames", Consume);
            let period = symbol!(c"pmSetEtwFlushPeriod", Command);
            let mut freq = 0;
            if QueryPerformanceFrequency(&mut freq) == 0 || freq <= 0 {
                return None;
            }
            let mut session = null_mut();
            if open(&mut session) != 0 || session.is_null() {
                return None;
            }
            let mut out = Self {
                _dll: library,
                session,
                query: null_mut(),
                pid: 0,
                close,
                free,
                stop,
                consume,
                stride: 0,
                chain: 0,
                stamp: 0,
                frequency: freq as f64,
            };
            // Ask for swap chain address and Present start QPC. These are event
            // timestamps, not an average FPS converted into synthetic frame times.
            let mut elements = [1, 77].map(|metric| Element {
                metric,
                ..Default::default()
            });
            let mut stride = 0;
            let mut query = null_mut();
            if register(session, &mut query, elements.as_mut_ptr(), 2, &mut stride) != 0
                || query.is_null()
            {
                return None;
            }
            out.query = query;
            if !(16..=4096).contains(&stride)
                || elements
                    .iter()
                    .any(|e| e.size != 8 || e.offset > u64::from(stride - 8))
                || elements[0].offset.abs_diff(elements[1].offset) < 8
            {
                return None;
            }
            out.stride = stride as usize;
            out.chain = elements[0].offset as usize;
            out.stamp = elements[1].offset as usize;
            if start(session, pid) != 0 {
                return None;
            }
            out.pid = pid;
            period(session, 16);

            Some(out)
        }
    }
}
#[derive(Default)]
struct Stream {
    chain: Option<u64>,
    previous: u64,
}
impl Stream {
    fn interval(&mut self, chain: u64, stamp: u64, frequency: f64) -> Option<f64> {
        if stamp == 0 || chain == 0 {
            return None;
        }
        if let Some(active) = self.chain
            && active != chain
            && (stamp.saturating_sub(self.previous) as f64) < frequency * 0.5
        {
            return None;
        }
        if self.chain != Some(chain) {
            self.chain = Some(chain);
            self.previous = stamp;
            return None;
        }
        if stamp <= self.previous {
            return None;
        }
        let ms = (stamp - self.previous) as f64 * 1000. / frequency;
        self.previous = stamp;
        (ms < 1800.).then_some(ms)
    }
}
pub struct Service {
    stop: Sender<()>,
    worker: Option<JoinHandle<()>>,
    pub ready: Receiver<bool>,
}
impl Service {
    #[cfg(test)]
    pub fn silent_for_test() -> Self {
        let (stop, _) = mpsc::channel();
        let (signal, ready) = mpsc::channel();
        signal.send(true).unwrap();
        Self {
            stop,
            worker: None,
            ready,
        }
    }
    pub fn start(pid: u32) -> (Self, Receiver<crate::frames::Interval>) {
        let (sender, receiver) = mpsc::sync_channel(4096);
        let (stop, end) = mpsc::channel();
        let (signal, ready) = mpsc::channel();
        let worker = thread::spawn(move || {
            let Some(s) = Session::open(pid) else {
                let _ = signal.send(false);
                return;
            };
            let _ = signal.send(true);
            const LIMIT: usize = 256;
            let mut buf = vec![0u64; (LIMIT * s.stride).div_ceil(8)];
            let mut stream = Stream::default();
            let mut last_packet = Instant::now();
            loop {
                let mut count = LIMIT as u32;
                // pmConsumeFrames fills at most count records of the registered stride.
                let rc = unsafe { (s.consume)(s.query, pid, buf.as_mut_ptr().cast(), &mut count) };
                if rc != 0 || count as usize > LIMIT {
                    break;
                }
                for i in 0..count as usize {
                    let read = |offset| unsafe {
                        buf.as_ptr()
                            .cast::<u8>()
                            .add(i * s.stride + offset)
                            .cast::<u64>()
                            .read_unaligned()
                    };
                    if let Some(ms) = stream.interval(read(s.chain), read(s.stamp), s.frequency)
                        && let Err(mpsc::TrySendError::Disconnected(_)) =
                            sender.try_send((ms, Some((stream.previous, s.frequency))))
                    {
                        return;
                    }
                }
                // The window drains this queue on its normal refresh timer.
                // Waking it for every SDK packet makes the graph cadence depend
                // on the selected capture backend.
                if count > 0 {
                    last_packet = Instant::now();
                }
                // A full buffer may have more events waiting. Drain immediately,
                // but still check the stop signal. Back off on a static desktop.
                let delay = if count as usize == LIMIT {
                    0
                } else if last_packet.elapsed() > Duration::from_millis(1500) {
                    100
                } else {
                    20
                };
                if !matches!(
                    end.recv_timeout(Duration::from_millis(delay)),
                    Err(mpsc::RecvTimeoutError::Timeout)
                ) {
                    break;
                }
            }
        });
        (
            Self {
                stop,
                worker: Some(worker),
                ready,
            },
            receiver,
        )
    }
}
impl Drop for Service {
    fn drop(&mut self) {
        let _ = self.stop.send(());
        if let Some(t) = self.worker.take() {
            let _ = t.join();
        }
    }
}
#[test]
fn qpc_intervals_do_not_mix_swap_chains() {
    let mut s = Stream::default();
    assert_eq!(s.interval(1, 100, 1000.), None);
    assert_eq!(s.interval(2, 104, 1000.), None);
    assert_eq!(s.interval(1, 110, 1000.), Some(10.));
    assert_eq!(s.interval(1, 110, 1000.), None);
    assert_eq!(s.interval(1, 109, 1000.), None);
    assert_eq!(s.interval(1, 130, 1000.), Some(20.));
    assert_eq!(s.interval(2, 900, 1000.), None);
    assert_eq!(s.interval(2, 920, 1000.), Some(20.));
    assert_eq!(s.interval(2, 2920, 1000.), None);
}
