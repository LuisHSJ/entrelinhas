use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE};
use windows::Win32::System::Threading::{
    CreateEventW, CreateMutexW, OpenEventW, SetEvent, WaitForSingleObject, EVENT_MODIFY_STATE, INFINITE,
};
use windows::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, ASFW_ANY};
use windows::core::PCWSTR;

pub fn to_wide(value: &str) -> Vec<u16> {
    OsStr::new(value).encode_wide().chain(Some(0)).collect()
}

/// The names below are per data folder: the installed app keeps the plain names (its installer
/// looks for them), and a build run on another data folder (`ENTRELINHAS_DATA_DIR`, for tests)
/// gets its own, so the two neither block nor close each other.
pub fn instance_scope() -> String {
    instance_scope_for(std::env::var(crate::paths::ENV_DATA_DIR).ok().as_deref())
}

fn instance_scope_for(data_dir: Option<&str>) -> String {
    let Some(dir) = data_dir.map(str::trim).filter(|d| !d.is_empty()) else {
        return String::new();
    };
    let key = dir.trim_end_matches(['\\', '/']).to_lowercase().replace('/', "\\");
    // FNV-1a: the same folder gives the same name in every process and every build.
    let hash = key.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3));
    format!("-{hash:016x}")
}

/// The mutex that says an Entrelinhas is open on this data folder.
pub fn single_instance_mutex_name() -> String {
    format!("Local\\EntrelinhasSingleInstance{}", instance_scope())
}

/// Ensures only one interactive GUI instance runs at a time per data environment.
pub struct SingleInstanceGuard {
    handle: HANDLE,
    already_running: bool,
}

unsafe impl Send for SingleInstanceGuard {}
unsafe impl Sync for SingleInstanceGuard {}

impl SingleInstanceGuard {
    pub fn acquire(mutex_name: &str) -> anyhow::Result<Self> {
        let wide = to_wide(mutex_name);
        let handle = unsafe { CreateMutexW(None, false, PCWSTR(wide.as_ptr())) }?;
        let last_err = unsafe { GetLastError() };
        Ok(Self {
            handle,
            already_running: last_err == ERROR_ALREADY_EXISTS,
        })
    }

    pub fn is_primary(&self) -> bool {
        !self.already_running
    }
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        if !self.handle.is_invalid() {
            unsafe {
                let _ = CloseHandle(self.handle);
            }
        }
    }
}

/// Signalled by `entrelinhas.exe --quit` (the uninstaller runs it) so the running app quits the
/// normal way: a meeting being recorded is closed and kept, instead of the process being killed.
fn quit_event_name() -> String {
    format!("Local\\EntrelinhasQuit{}", instance_scope())
}

/// Signalled by a second launch so the running app shows its window. A named event, not a search
/// by window title: any window called "Entrelinhas" (a folder open in Explorer) would match that.
fn show_event_name() -> String {
    format!("Local\\EntrelinhasShow{}", instance_scope())
}

fn signal(event_name: &str) -> bool {
    let name = to_wide(event_name);
    let Ok(handle) = (unsafe { OpenEventW(EVENT_MODIFY_STATE, false, PCWSTR(name.as_ptr())) }) else {
        return false;
    };
    let asked = unsafe { SetEvent(handle) }.is_ok();
    unsafe {
        let _ = CloseHandle(handle);
    }
    asked
}

/// Asks the running Entrelinhas to quit. False when none is listening.
pub fn ask_running_instance_to_quit() -> bool {
    signal(&quit_event_name())
}

/// Asks the running Entrelinhas to show its window. This launch was started by the person, so it
/// may bring a window forward; it passes that right on first. False when none is listening.
pub fn ask_running_instance_to_show() -> bool {
    unsafe {
        let _ = AllowSetForegroundWindow(ASFW_ANY);
    }
    signal(&show_event_name())
}

/// Runs `on_show` each time another launch asks this one to show its window.
pub fn listen_for_show_requests(on_show: impl Fn() + Send + 'static) {
    listen_on(show_event_name(), on_show);
}

fn listen_on(event_name: String, on_show: impl Fn() + Send + 'static) {
    let spawned = std::thread::Builder::new().name("show-listener".into()).spawn(move || {
        let name = to_wide(&event_name);
        let Ok(handle) = (unsafe { CreateEventW(None, false, false, PCWSTR(name.as_ptr())) }) else {
            tracing::warn!("could not listen for show requests");
            return;
        };
        loop {
            unsafe { WaitForSingleObject(handle, INFINITE) };
            on_show();
        }
    });
    if let Err(err) = spawned {
        tracing::warn!(error = %err, "could not listen for show requests");
    }
}

/// Runs `on_quit` (once) when another process asks this one to quit with `--quit`.
pub fn listen_for_quit_requests(on_quit: impl FnOnce() + Send + 'static) {
    let spawned = std::thread::Builder::new().name("quit-listener".into()).spawn(move || {
        let name = to_wide(&quit_event_name());
        let Ok(handle) = (unsafe { CreateEventW(None, false, false, PCWSTR(name.as_ptr())) }) else {
            tracing::warn!("could not listen for quit requests");
            return;
        };
        unsafe { WaitForSingleObject(handle, INFINITE) };
        tracing::info!("asked to quit by another process (uninstaller)");
        on_quit();
    });
    if let Err(err) = spawned {
        tracing::warn!(error = %err, "could not listen for quit requests");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unique_mutex_reports_primary_then_secondary() {
        let name = format!("Local\\ResonantTest_{}", uuid::Uuid::new_v4());
        let primary = SingleInstanceGuard::acquire(&name).expect("primary mutex");
        assert!(primary.is_primary());

        let secondary = SingleInstanceGuard::acquire(&name).expect("secondary mutex");
        assert!(!secondary.is_primary());
    }

    #[test]
    fn installed_app_keeps_the_plain_names_and_test_folders_get_their_own() {
        assert_eq!(instance_scope_for(None), "");
        assert_eq!(instance_scope_for(Some("  ")), "");
        let a = instance_scope_for(Some(r"C:\dev\teste\dados"));
        assert_eq!(a.len(), 17);
        assert_eq!(a, instance_scope_for(Some("c:/dev/teste/dados/")));
        assert_ne!(a, instance_scope_for(Some(r"C:\dev\outro")));
    }

    #[test]
    fn show_request_reaches_the_listener() {
        // Its own name, so a real Entrelinhas open on this computer isn't asked to show.
        let name = format!("Local\\EntrelinhasShowTest_{}", uuid::Uuid::new_v4());
        let (tx, rx) = std::sync::mpsc::channel();
        listen_on(name.clone(), move || {
            let _ = tx.send(());
        });
        let mut asked = false;
        for _ in 0..50 {
            if signal(&name) {
                asked = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(asked);
        assert!(rx.recv_timeout(std::time::Duration::from_secs(2)).is_ok());
    }
}
