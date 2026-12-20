//! A logon task belongs to a specific interactive account and installation.
//! Registration is explicit and never accepts a command or path from the UI.
use super::{Apartment, shortcut};
use std::{io, path::PathBuf};
use windows::{
    Win32::{
        System::{Com::*, TaskScheduler::*, Variant::VARIANT},
        UI::Shell::{CSIDL_PROGRAM_FILES, SHGetFolderPathW},
    },
    core::{BSTR, Interface},
};
use windows_sys::Win32::UI::Shell::IsUserAnAdmin;
const NAME: &str = "FastestMon";
const ARGS: &str = "--startup --scheduled";

struct Scheduler {
    service: ITaskService,
    root: ITaskFolder,
    user: BSTR,
    exe: PathBuf,
    _com: Apartment,
}

fn installed() -> io::Result<Option<PathBuf>> {
    let mut buf = [0; 260];
    unsafe { SHGetFolderPathW(None, CSIDL_PROGRAM_FILES as i32, None, 0, &mut buf)? };
    let dir = PathBuf::from(String::from_utf16_lossy(
        &buf[..buf.iter().position(|&v| v == 0).unwrap_or(buf.len())],
    ))
    .join("FastestMon");
    let exe = dir.join("FastestMon.exe");
    if !std::env::current_exe()?
        .as_os_str()
        .eq_ignore_ascii_case(exe.as_os_str())
        || dir.join("portable.flag").exists()
    {
        return Ok(None);
    }
    // Reject junctions and redirected executables.
    let canonical = std::fs::canonicalize(&exe)?;
    if !canonical
        .to_string_lossy()
        .trim_start_matches(r"\\?\")
        .eq_ignore_ascii_case(&exe.to_string_lossy())
    {
        return Ok(None);
    }
    Ok(Some(exe))
}
impl Scheduler {
    fn open(exe: PathBuf) -> io::Result<Self> {
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
            let com = Apartment;
            let service: ITaskService =
                CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
            let empty = VARIANT::default();
            service.Connect(&empty, &empty, &empty, &empty)?;
            let root = service.GetFolder(&BSTR::from("\\"))?;
            let user = BSTR::from(format!(
                "{}\\{}",
                service.ConnectedDomain()?,
                service.ConnectedUser()?
            ));
            Ok(Self {
                service,
                root,
                user,
                exe,
                _com: com,
            })
        }
    }
    fn existing(&self) -> io::Result<Option<IRegisteredTask>> {
        unsafe {
            let task = match self.root.GetTask(&BSTR::from(NAME)) {
                Ok(t) => t,
                Err(e) if e.code().0 as u32 == 0x80070002 => return Ok(None),
                Err(e) => return Err(e.into()),
            };
            let def = task.Definition()?;
            let actions = def.Actions()?;
            let mut count = 0;
            actions.Count(&mut count)?;
            let action: IExecAction = actions.get_Item(1)?.cast()?;
            let (mut path, mut args, mut user) = (BSTR::new(), BSTR::new(), BSTR::new());
            action.Path(&mut path)?;
            action.Arguments(&mut args)?;
            def.Principal()?.UserId(&mut user)?;
            if count != 1
                || !path
                    .to_string()
                    .eq_ignore_ascii_case(&self.exe.to_string_lossy())
                || args != ARGS
                || !user
                    .to_string()
                    .eq_ignore_ascii_case(&self.user.to_string())
            {
                return Err(io::Error::other("FastestMon task belongs to another setup"));
            }
            Ok(Some(task))
        }
    }
    fn register(&self) -> io::Result<IRegisteredTask> {
        unsafe {
            let def = self.service.NewTask(0)?;
            let principal = def.Principal()?;
            principal.SetUserId(&self.user)?;
            principal.SetLogonType(TASK_LOGON_INTERACTIVE_TOKEN)?;
            principal.SetRunLevel(TASK_RUNLEVEL_HIGHEST)?;
            let trigger: ILogonTrigger = def.Triggers()?.Create(TASK_TRIGGER_LOGON)?.cast()?;
            trigger.SetUserId(&self.user)?;
            let settings = def.Settings()?;
            settings.SetExecutionTimeLimit(&BSTR::from("PT0S"))?;
            settings.SetDisallowStartIfOnBatteries(false.into())?;
            settings.SetStopIfGoingOnBatteries(false.into())?;
            let action: IExecAction = def.Actions()?.Create(TASK_ACTION_EXEC)?.cast()?;
            action.SetPath(&BSTR::from(self.exe.to_string_lossy().as_ref()))?;
            action.SetArguments(&BSTR::from(ARGS))?;
            action.SetWorkingDirectory(&BSTR::from(
                self.exe.parent().unwrap().to_string_lossy().as_ref(),
            ))?;
            let empty = VARIANT::default();
            Ok(self.root.RegisterTaskDefinition(
                &BSTR::from(NAME),
                &def,
                TASK_CREATE.0,
                &empty,
                &empty,
                TASK_LOGON_INTERACTIVE_TOKEN,
                &empty,
            )?)
        }
    }
}
pub(super) fn state(request: Option<bool>) -> io::Result<Option<bool>> {
    let Some(path) = installed()? else {
        return Ok(None);
    };
    let scheduler = Scheduler::open(path)?;
    let Some(task) = scheduler.existing()? else {
        return Ok(None);
    };
    unsafe {
        if let Some(enabled) = request {
            task.SetEnabled(enabled.into())?;
        }
        Ok(Some(task.Enabled()?.as_bool()))
    }
}
// An over-the-shoulder UAC prompt can run Setup as a different account.
// Never install a logon trigger for that administrator by accident.
fn session_field(
    field: windows_sys::Win32::System::RemoteDesktop::WTS_INFO_CLASS,
) -> io::Result<String> {
    use windows_sys::Win32::System::RemoteDesktop::*;
    let mut ptr = std::ptr::null_mut();
    let mut bytes = 0;
    unsafe {
        if WTSQuerySessionInformationW(
            std::ptr::null_mut(),
            WTS_CURRENT_SESSION,
            field,
            &mut ptr,
            &mut bytes,
        ) == 0
            || ptr.is_null()
        {
            return Err(io::Error::last_os_error());
        }
        let value = String::from_utf16(std::slice::from_raw_parts(ptr, bytes as usize / 2));
        WTSFreeMemory(ptr.cast());
        let value = value.map_err(io::Error::other)?;
        let value = value.trim_end_matches('\0');
        if value.is_empty() {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        Ok(value.to_owned())
    }
}
fn same_account(domain: &str, user: &str, principal: &str) -> bool {
    !domain.is_empty()
        && !user.is_empty()
        && format!(r"{domain}\{user}").eq_ignore_ascii_case(principal)
}
#[test]
fn alternate_admin_cannot_take_over_sign_in() {
    assert!(same_account("PC", "alice", r"pc\Alice"));
    assert!(!same_account("PC", "alice", r"PC\Admin"));
    assert!(!same_account("PC", "alice", r"DOMAIN\alice"));
    assert!(!same_account("", "alice", r"\alice"));
}
pub(crate) fn configure(remove: bool) -> io::Result<()> {
    if unsafe { IsUserAnAdmin() } == 0 {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let scheduler = Scheduler::open(installed()?.ok_or(io::ErrorKind::PermissionDenied)?)?;
    let current = scheduler.existing()?;
    if remove {
        if current.is_some() {
            unsafe { scheduler.root.DeleteTask(&BSTR::from(NAME), 0)? };
        }
        return Ok(());
    }
    use windows_sys::Win32::System::RemoteDesktop::{WTSDomainName, WTSUserName};
    if !same_account(
        &session_field(WTSDomainName)?,
        &session_field(WTSUserName)?,
        &scheduler.user.to_string(),
    ) {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let created = current.is_none();
    let task = match current {
        Some(task) => task,
        None => scheduler.register()?,
    };
    unsafe { task.SetEnabled(true.into())? };
    // Only retire our own shortcut after registration succeeded.
    if let Err(err) = shortcut(Some(false)) {
        if created {
            unsafe { scheduler.root.DeleteTask(&BSTR::from(NAME), 0)? };
        }
        return Err(err);
    }
    Ok(())
}

#[test]
fn build_tree_cannot_register_a_logon_task() {
    assert!(installed().unwrap().is_none());
    assert!(configure(false).is_err());
    assert!(configure(true).is_err());
}
