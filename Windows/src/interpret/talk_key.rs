//! The key held to talk. `RegisterHotKey` can't see a key being let go, so this is a low-level
//! keyboard hook on its own thread (the dictation shortcut has another). A modifier talk key
//! (Ctrl, Shift) is passed on to other apps and only counts held alone: another key pressed
//! meanwhile (Ctrl C) ends the press as Interrupted. Any other talk key (Caps Lock, F13…) is
//! kept from them while it is the talk key. Esc while holding cancels. Alt and the Windows key
//! can't be one: released alone Alt opens the window's menu (and right Alt is AltGr on many
//! layouts), and the Windows key opens Start. Ported from the old Entrelinhas `TalkKey.cs` and
//! `PushToTalk`.
//!
//! Adapted from Cicada (https://github.com/wquguru/cicada, Apache-2.0): rewritten from C# to Rust
//! and changed. See NOTICE and Vendor/LICENSE-cicada.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc;

use windows::Win32::Foundation::{HINSTANCE, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetMessageW, KBDLLHOOKSTRUCT, MSG,
    SetWindowsHookExW, TranslateMessage, WH_KEYBOARD_LL, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN,
    WM_SYSKEYUP,
};

/// One key that can be the talk key. Settings keep `name`, never the code or the label.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TalkKey {
    pub name: &'static str,
    pub vk: u32,
    pub label: &'static str,
    pub modifier: bool,
}

const FIXED: [TalkKey; 9] = [
    TalkKey { name: "rcontrol", vk: 0xA3, label: "Ctrl direito", modifier: true },
    TalkKey { name: "lcontrol", vk: 0xA2, label: "Ctrl esquerdo", modifier: true },
    TalkKey { name: "rshift", vk: 0xA1, label: "Shift direito", modifier: true },
    TalkKey { name: "lshift", vk: 0xA0, label: "Shift esquerdo", modifier: true },
    TalkKey { name: "capslock", vk: 0x14, label: "Caps Lock", modifier: false },
    TalkKey { name: "insert", vk: 0x2D, label: "Insert", modifier: false },
    TalkKey { name: "pause", vk: 0x13, label: "Pause", modifier: false },
    TalkKey { name: "scrolllock", vk: 0x91, label: "Scroll Lock", modifier: false },
    TalkKey { name: "apps", vk: 0x5D, label: "Tecla de menu", modifier: false },
];

const F_NAMES: [&str; 24] = [
    "f1", "f2", "f3", "f4", "f5", "f6", "f7", "f8", "f9", "f10", "f11", "f12", "f13", "f14",
    "f15", "f16", "f17", "f18", "f19", "f20", "f21", "f22", "f23", "f24",
];
const F_LABELS: [&str; 24] = [
    "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12", "F13", "F14",
    "F15", "F16", "F17", "F18", "F19", "F20", "F21", "F22", "F23", "F24",
];

/// Every key that can be the talk key, right Ctrl first.
pub fn all() -> Vec<TalkKey> {
    let mut keys = FIXED.to_vec();
    for i in 0..24 {
        keys.push(TalkKey { name: F_NAMES[i], vk: 0x70 + i as u32, label: F_LABELS[i], modifier: false });
    }
    keys
}

/// The saved name's key; an unknown or empty one is right Ctrl.
pub fn named(name: &str) -> TalkKey {
    all().into_iter().find(|k| k.name == name).unwrap_or(FIXED[0])
}

/// The grey line under the key choice, for a key also used for other things.
pub fn note(key: &TalkKey) -> Option<&'static str> {
    match key.name {
        "rcontrol" | "lcontrol" => Some("Só conta segurada sozinha: atalhos como Ctrl C não começam a falar."),
        "rshift" | "lshift" => Some("Só conta segurada sozinha: o Shift de digitar não começa a falar."),
        "capslock" => Some("Segurar para falar não troca maiúsculas e minúsculas."),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TalkEvent {
    Pressed,
    Released,
    /// Another key went down while a modifier talk key was held, or Esc: nothing is wanted.
    Interrupted,
}

/// What the hook decides for one key event. Pure, for the tests.
#[derive(Debug, Default)]
pub struct Machine {
    down: bool,
    combo: bool,
}

impl Machine {
    /// `vk` went down (`is_down`) or up. Returns the event, if any, and whether to keep the key
    /// from other apps.
    pub fn key(&mut self, key: &TalkKey, vk: u32, is_down: bool) -> (Option<TalkEvent>, bool) {
        const VK_ESCAPE: u32 = 0x1B;
        if vk == key.vk {
            let event = if is_down && !self.down {
                self.down = true;
                self.combo = false;
                Some(TalkEvent::Pressed)
            } else if !is_down && self.down {
                self.down = false;
                if self.combo { None } else { Some(TalkEvent::Released) }
            } else {
                None
            };
            return (event, !key.modifier);
        }
        if is_down && self.down && !self.combo && (key.modifier || vk == VK_ESCAPE) {
            self.combo = true;
            // Esc is the user's "cancel": it doesn't go on to the app in front.
            return (Some(TalkEvent::Interrupted), vk == VK_ESCAPE);
        }
        (None, false)
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

struct Shared {
    vk: AtomicU32,
    enabled: AtomicBool,
    machine: std::sync::Mutex<Machine>,
    tx: std::sync::Mutex<Option<mpsc::Sender<TalkEvent>>>,
}

static SHARED: OnceLock<Shared> = OnceLock::new();

fn shared() -> &'static Shared {
    SHARED.get_or_init(|| Shared {
        vk: AtomicU32::new(FIXED[0].vk),
        enabled: AtomicBool::new(false),
        machine: std::sync::Mutex::new(Machine::default()),
        tx: std::sync::Mutex::new(None),
    })
}

unsafe extern "system" fn hook_proc(code: i32, w_param: WPARAM, l_param: LPARAM) -> LRESULT {
    if code >= 0 {
        let s = shared();
        let msg = w_param.0 as u32;
        let is_down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
        let is_up = msg == WM_KEYUP || msg == WM_SYSKEYUP;
        if (is_down || is_up) && s.enabled.load(Ordering::SeqCst) {
            // Injected keys count too: remapped keyboards (AutoHotkey, PowerToys) send them.
            let kb = unsafe { &*(l_param.0 as *const KBDLLHOOKSTRUCT) };
            {
                let vk_now = s.vk.load(Ordering::SeqCst);
                let key = all().into_iter().find(|k| k.vk == vk_now).unwrap_or(FIXED[0]);
                let (event, swallow) = s
                    .machine
                    .lock()
                    .map(|mut m| m.key(&key, kb.vkCode, is_down))
                    .unwrap_or((None, false));
                if let Some(event) = event {
                    if let Ok(tx) = s.tx.lock() {
                        if let Some(tx) = tx.as_ref() {
                            let _ = tx.send(event);
                        }
                    }
                }
                if swallow {
                    return LRESULT(1);
                }
            }
        }
    }
    unsafe { CallNextHookEx(None, code, w_param, l_param) }
}

/// Starts the hook thread once; events arrive on the returned channel.
pub fn start() -> mpsc::Receiver<TalkEvent> {
    let (tx, rx) = mpsc::channel();
    if let Ok(mut slot) = shared().tx.lock() {
        *slot = Some(tx);
    }
    let _ = std::thread::Builder::new()
        .name("entrelinhas-talk-key".into())
        .spawn(|| unsafe {
            let module = GetModuleHandleW(None).ok().map(|h| HINSTANCE(h.0));
            let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook_proc), module, 0);
            if hook.is_err() {
                tracing::warn!("talk key: hook failed");
                return;
            }
            tracing::info!("talk key: hook ready");
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            tracing::warn!(message = msg.message, "talk key: hook thread ended");
        });
    rx
}

/// Which key, and whether it works at all (off: a Caps Lock talk key goes on being Caps Lock).
pub fn configure(key: &TalkKey, enabled: bool) {
    tracing::info!(key = key.name, enabled, "talk key: configured");
    let s = shared();
    s.vk.store(key.vk, Ordering::SeqCst);
    s.enabled.store(enabled, Ordering::SeqCst);
    if let Ok(mut m) = s.machine.lock() {
        m.reset();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_modifier_counts_only_held_alone() {
        let key = named("rcontrol");
        let mut m = Machine::default();
        assert_eq!(m.key(&key, 0xA3, true), (Some(TalkEvent::Pressed), false));
        // Auto-repeat while held: nothing new.
        assert_eq!(m.key(&key, 0xA3, true), (None, false));
        // Ctrl C: the press is over, and C goes on to the app.
        assert_eq!(m.key(&key, 0x43, true), (Some(TalkEvent::Interrupted), false));
        assert_eq!(m.key(&key, 0x43, false), (None, false));
        assert_eq!(m.key(&key, 0xA3, false), (None, false));
        // Held alone this time.
        assert_eq!(m.key(&key, 0xA3, true).0, Some(TalkEvent::Pressed));
        assert_eq!(m.key(&key, 0xA3, false).0, Some(TalkEvent::Released));
    }

    #[test]
    fn other_keys_are_kept_from_apps_and_esc_cancels() {
        let key = named("f13");
        assert_eq!(key.vk, 0x7C);
        let mut m = Machine::default();
        assert_eq!(m.key(&key, 0x7C, true), (Some(TalkEvent::Pressed), true));
        // Typing while holding F13 goes on as typing.
        assert_eq!(m.key(&key, 0x41, true), (None, false));
        assert_eq!(m.key(&key, 0x1B, true), (Some(TalkEvent::Interrupted), true));
        assert_eq!(m.key(&key, 0x7C, false), (None, true));
    }

    #[test]
    fn unknown_names_are_right_ctrl() {
        assert_eq!(named("").name, "rcontrol");
        assert_eq!(named("alt").name, "rcontrol");
        assert_eq!(all().len(), 33);
    }

    /// The hook on the real keyboard queue: an injected right Ctrl press and release.
    #[test]
    #[ignore]
    fn the_hook_sees_right_ctrl() {
        use windows::Win32::UI::Input::KeyboardAndMouse::{KEYBD_EVENT_FLAGS, keybd_event};
        let rx = start();
        configure(&named("rcontrol"), true);
        std::thread::sleep(std::time::Duration::from_millis(300));
        unsafe {
            keybd_event(0xA3, 0x1D, KEYBD_EVENT_FLAGS(1), 0);
            std::thread::sleep(std::time::Duration::from_millis(200));
            keybd_event(0xA3, 0x1D, KEYBD_EVENT_FLAGS(3), 0);
        }
        let a = rx.recv_timeout(std::time::Duration::from_secs(2));
        let b = rx.recv_timeout(std::time::Duration::from_secs(2));
        assert_eq!((a, b), (Ok(TalkEvent::Pressed), Ok(TalkEvent::Released)));
    }

    /// The hook seeing F24 from another process (`ENTRELINHAS_HOOK_WAIT` seconds to send it).
    #[test]
    #[ignore]
    fn the_hook_sees_another_process() {
        let rx = start();
        configure(&named("f24"), true);
        let secs = std::env::var("ENTRELINHAS_HOOK_WAIT").ok().and_then(|v| v.parse().ok()).unwrap_or(8);
        let a = rx.recv_timeout(std::time::Duration::from_secs(secs));
        assert_eq!(a, Ok(TalkEvent::Pressed));
    }
}
