//! Local-only ETW relay. Each connection requests one PID in its own logon
//! session. The wire carries QPC ticks and opaque chain IDs, never pointers.
use super::{Context, Etw, Present, Properties};
use std::{
    hash::{BuildHasher, RandomState},
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr::{null, null_mut},
    sync::atomic::{AtomicBool, Ordering::Relaxed},
    thread,
    time::{Duration, Instant},
};
use windows_sys::{
    Win32::{
        Foundation::*,
        Security::{Authorization::*, *},
        Storage::FileSystem::*,
        System::{Diagnostics::Etw::FlushTraceW, Pipes::*, Services::*},
    },
    w,
};
const NAME: *const u16 = w!("FastestMonCapture");
const PIPE: *const u16 = w!(r"\\.\pipe\FastestMon.Capture.v1");
const SIZE: usize = 24;
static STOP: AtomicBool = AtomicBool::new(false);

fn write(h: HANDLE, data: &[u8]) -> bool {
    let mut n = 0;
    unsafe {
        WriteFile(h, data.as_ptr(), data.len() as u32, &mut n, null_mut()) != 0
            && n as usize == data.len()
    }
}
fn read(h: HANDLE, data: &mut [u8]) -> Result<bool, ()> {
    let mut available = 0;
    unsafe {
        if PeekNamedPipe(h, null_mut(), 0, null_mut(), &mut available, null_mut()) == 0 {
            return Err(());
        }
        if available == 0 {
            return Ok(false);
        }
        let mut n = 0;
        if ReadFile(h, data.as_mut_ptr(), data.len() as u32, &mut n, null_mut()) == 0
            || n as usize != data.len()
        {
            return Err(());
        }
    }
    Ok(true)
}
fn service_pid() -> Option<u32> {
    unsafe {
        let scm = OpenSCManagerW(null(), null(), SC_MANAGER_CONNECT);
        if scm.is_null() {
            return None;
        }
        let svc = OpenServiceW(scm, NAME, SERVICE_QUERY_STATUS);
        CloseServiceHandle(scm);
        if svc.is_null() {
            return None;
        }
        let mut info = SERVICE_STATUS_PROCESS::default();
        let mut needed = 0;
        let ok = QueryServiceStatusEx(
            svc,
            SC_STATUS_PROCESS_INFO,
            (&mut info as *mut SERVICE_STATUS_PROCESS).cast(),
            size_of_val(&info) as u32,
            &mut needed,
        );
        CloseServiceHandle(svc);
        (ok != 0 && info.dwCurrentState == SERVICE_RUNNING && info.dwProcessId != 0)
            .then_some(info.dwProcessId)
    }
}
pub(super) struct Client {
    pipe: OwnedHandle,
    ctx: Box<Context>,
    target: u32,
    pub(super) losses: Option<u32>,
    pub(super) error: Option<(u8, u32)>,
}
impl Client {
    pub(super) fn connect(target: u32, ctx: Box<Context>) -> Result<Self, u32> {
        let expected = service_pid().ok_or(ERROR_ACCESS_DENIED)?;
        unsafe {
            let h = CreateFileW(
                PIPE,
                FILE_READ_DATA | FILE_WRITE_DATA,
                0,
                null(),
                OPEN_EXISTING,
                SECURITY_SQOS_PRESENT | SECURITY_ANONYMOUS,
                null_mut(),
            );
            if h == INVALID_HANDLE_VALUE {
                return Err(if GetLastError() == ERROR_PIPE_BUSY {
                    ERROR_PIPE_BUSY
                } else {
                    ERROR_ACCESS_DENIED
                });
            }
            let pipe = OwnedHandle::from_raw_handle(h);
            let mut pid = 0;
            if GetNamedPipeServerProcessId(h, &mut pid) == 0
                || pid != expected
                || !write(h, &target.to_le_bytes())
            {
                return Err(ERROR_ACCESS_DENIED);
            }
            Ok(Self {
                pipe,
                ctx,
                target,
                losses: None,
                error: None,
            })
        }
    }
    pub(super) fn poll(&mut self) -> bool {
        let mut data = [0; SIZE];
        for _ in 0..4096 {
            match read(self.pipe.as_raw_handle(), &mut data) {
                Ok(false) => return true,
                Err(()) => return false,
                Ok(true) => {}
            }
            let stamp = i64::from_le_bytes(data[8..16].try_into().unwrap());
            let chain = u64::from_le_bytes(data[16..].try_into().unwrap());
            let pid = self.target;
            match data[0] {
                0 | 1 => {
                    let kernel = data[0] == 1;
                    for i in [0, 1, if kernel { 3 } else { 2 }] {
                        self.ctx.counts[i].fetch_add(1, Relaxed);
                    }
                    if self
                        .ctx
                        .tx
                        .try_send(Present {
                            pid,
                            kernel,
                            timestamp: stamp,
                            chain,
                        })
                        .is_err()
                    {
                        return false;
                    }
                }
                2 => {
                    let _ = self.ctx.markers.try_send((pid, stamp));
                }
                3 => self.losses = Some(chain as u32),
                4 => {
                    self.error = Some((stamp as u8, chain as u32));
                    return false;
                }
                _ => return false,
            }
        }
        true
    }
}

fn create_pipe(name: *const u16) -> Option<OwnedHandle> {
    // Interactive clients can read and write data but cannot create pipe
    // instances. Only the first local server may own this endpoint.
    unsafe {
        let mut sd = null_mut();
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(
            w!("D:P(A;;GA;;;LS)(A;;GA;;;SY)(A;;0x100083;;;IU)(A;;0x100083;;;OW)"),
            SDDL_REVISION_1,
            &mut sd,
            null_mut(),
        ) == 0
        {
            return None;
        }
        let sa = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd,
            bInheritHandle: 0,
        };
        let h = CreateNamedPipeW(
            name,
            PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE | PIPE_NOWAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            131072,
            128,
            0,
            &sa,
        );
        LocalFree(sd);
        if h == INVALID_HANDLE_VALUE {
            None
        } else {
            Some(OwnedHandle::from_raw_handle(h))
        }
    }
}
// DisconnectNamedPipe discards unread records. Allow time to read the error.
fn fail(h: HANDLE, stage: i64, code: u32) {
    if write(h, &packet(4, stage, code.into())) {
        thread::sleep(Duration::from_millis(300));
    }
}
fn packet(kind: u8, stamp: i64, key: u64) -> [u8; SIZE] {
    let mut b = [0; SIZE];
    b[0] = kind;
    b[8..16].copy_from_slice(&stamp.to_le_bytes());
    b[16..].copy_from_slice(&key.to_le_bytes());
    b
}
fn serve(h: HANDLE) {
    let mut request = [0; 4];
    let deadline = Instant::now() + Duration::from_secs(2);
    while !STOP.load(Relaxed) && Instant::now() < deadline {
        match read(h, &mut request) {
            Err(()) => return,
            Ok(true) => break,
            Ok(false) => thread::sleep(Duration::from_millis(20)),
        }
    }
    let pid = u32::from_le_bytes(request);
    let mut id = 0;
    if pid == 0 {
        return;
    }
    if unsafe { GetNamedPipeClientSessionId(h, &mut id) } == 0 || id == 0 {
        return fail(h, 1, unsafe { GetLastError() });
    }
    let etw = match Etw::start(None, Some(id)) {
        Ok(e) => e,
        Err(code) => return fail(h, 2, code),
    };
    etw.pid.store(pid, Relaxed);
    let keys = RandomState::new();
    while !STOP.load(Relaxed) && matches!(read(h, &mut request), Ok(false)) {
        let mut props = Properties::new(&[0]);
        let rc = unsafe { FlushTraceW(etw.session, null(), &mut props.properties) };
        if rc != 0 {
            return fail(h, 3, rc);
        }
        if !write(h, &packet(3, 0, props.properties.EventsLost.into())) {
            return;
        }
        for event in etw.rx.try_iter().take(4096) {
            if !write(
                h,
                &packet(
                    event.kernel as u8,
                    event.timestamp,
                    keys.hash_one(event.chain),
                ),
            ) {
                return;
            }
        }
        for (_, stamp) in etw.markers.try_iter().take(1024) {
            if !write(h, &packet(2, stamp, 0)) {
                return;
            }
        }
        thread::sleep(Duration::from_millis(30));
    }
}
unsafe extern "system" fn control(
    code: u32,
    _: u32,
    _: *mut std::ffi::c_void,
    _: *mut std::ffi::c_void,
) -> u32 {
    match code {
        SERVICE_CONTROL_STOP | SERVICE_CONTROL_SHUTDOWN => STOP.store(true, Relaxed),
        SERVICE_CONTROL_INTERROGATE => {}
        _ => return ERROR_CALL_NOT_IMPLEMENTED,
    }
    0
}
unsafe extern "system" fn run(_: u32, _: *mut *mut u16) {
    let handle = unsafe { RegisterServiceCtrlHandlerExW(NAME, Some(control), null()) };
    if handle.is_null() {
        return;
    }
    let report = |state, err| {
        let status = SERVICE_STATUS {
            dwServiceType: SERVICE_WIN32_OWN_PROCESS,
            dwCurrentState: state,
            dwControlsAccepted: if state == SERVICE_RUNNING {
                SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SHUTDOWN
            } else {
                0
            },
            dwWin32ExitCode: err,
            ..Default::default()
        };
        unsafe { SetServiceStatus(handle, &status) };
    };
    let Some(pipe) = create_pipe(PIPE) else {
        report(SERVICE_STOPPED, ERROR_OPEN_FAILED);
        return;
    };
    report(SERVICE_RUNNING, 0);
    let h = pipe.as_raw_handle();
    while !STOP.load(Relaxed) {
        // With PIPE_NOWAIT the first successful call just begins listening.
        if unsafe { ConnectNamedPipe(h, null_mut()) } == 0
            && unsafe { GetLastError() } == ERROR_PIPE_CONNECTED
        {
            serve(h);
            unsafe { DisconnectNamedPipe(h) };
        } else {
            if unsafe { GetLastError() } == ERROR_NO_DATA {
                unsafe { DisconnectNamedPipe(h) };
            }
            thread::sleep(Duration::from_millis(40));
        }
    }
    drop(pipe);
    report(SERVICE_STOPPED, 0);
}
pub(crate) fn dispatch() {
    let table = [
        SERVICE_TABLE_ENTRYW {
            lpServiceName: NAME.cast_mut(),
            lpServiceProc: Some(run),
        },
        SERVICE_TABLE_ENTRYW::default(),
    ];
    unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) };
}

#[test]
fn local_pipe_preserves_records_and_reports_disconnect() {
    let name: Vec<u16> = format!(r"\\.\pipe\FastestMon.Test.{}", std::process::id())
        .encode_utf16()
        .chain([0])
        .collect();
    let server = create_pipe(name.as_ptr()).unwrap();
    let h = server.as_raw_handle();
    unsafe {
        ConnectNamedPipe(h, null_mut());
    }
    let raw = unsafe {
        CreateFileW(
            name.as_ptr(),
            FILE_READ_DATA | FILE_WRITE_DATA,
            0,
            null(),
            OPEN_EXISTING,
            SECURITY_SQOS_PRESENT | SECURITY_ANONYMOUS,
            null_mut(),
        )
    };
    assert_ne!(
        raw,
        INVALID_HANDLE_VALUE,
        "{}",
        std::io::Error::last_os_error()
    );
    let client = unsafe { OwnedHandle::from_raw_handle(raw) };
    assert_eq!(unsafe { ConnectNamedPipe(h, null_mut()) }, 0);
    assert_eq!(unsafe { GetLastError() }, ERROR_PIPE_CONNECTED);
    assert!(write(raw, &123u32.to_le_bytes()));
    let mut request = [0; 4];
    assert_eq!(read(h, &mut request), Ok(true));
    assert_eq!(u32::from_le_bytes(request), 123);
    let mut buf = [0; SIZE];
    assert_eq!(read(raw, &mut buf), Ok(false));
    for kind in 0..=3 {
        assert!(write(h, &packet(kind, 987654, 42)));
    }
    for kind in 0..=3 {
        assert_eq!(read(raw, &mut buf), Ok(true));
        assert_eq!(buf, packet(kind, 987654, 42));
    }
    drop(client);
    assert!(read(h, &mut request).is_err());
}
