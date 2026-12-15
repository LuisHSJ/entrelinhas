//! Where a dictation lands: back in the window it was started in, and with a space when it
//! follows the last one in the same field.
//!
//! Clicking the dictation pill ("Mãos livres", "Concluir") brings an Entrelinhas window to the
//! front, so its Ctrl+V used to go nowhere: the dictation was saved but never pasted.
//!
//! On the Mac the app reads the character before the caret; Windows gives no such thing for most
//! apps, so each dictation used to land glued to the last one ("Oi.Frase.Pequena."). Here the app
//! remembers its own last paste and adds a space only when nothing can have moved the caret since:
//! same window and focused control, no key typed by the user in between, and not long ago.

use std::mem::size_of;
use std::sync::atomic::{AtomicIsize, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetGUIThreadInfo, GetWindowThreadProcessId, IsWindow,
    SetForegroundWindow, GUITHREADINFO,
};

/// The other app's window in front when the dictation started (0: none, or one of ours).
static DICTATION_TARGET: AtomicIsize = AtomicIsize::new(0);

fn window_process(window: HWND) -> u32 {
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
    pid
}

/// Called when a dictation starts: remembers the window it is being said into.
pub fn note_dictation_target() {
    let window = unsafe { GetForegroundWindow() };
    let ours = window.0.is_null() || window_process(window) == unsafe { GetCurrentProcessId() };
    DICTATION_TARGET.store(if ours { 0 } else { window.0 as isize }, Ordering::Relaxed);
}

/// Called right before pasting: if an Entrelinhas window took the front meanwhile (the pill was
/// clicked), the dictation's window comes back first. A different app the user switched to on
/// purpose is left alone, and the text goes there as before.
pub fn return_to_dictation_target() {
    let target = DICTATION_TARGET.load(Ordering::Relaxed);
    if target == 0 {
        return;
    }
    let target = HWND(target as *mut std::ffi::c_void);
    let front = unsafe { GetForegroundWindow() };
    if front == target || !unsafe { IsWindow(Some(target)) }.as_bool() {
        return;
    }
    if !front.0.is_null() && window_process(front) != unsafe { GetCurrentProcessId() } {
        return;
    }
    if unsafe { SetForegroundWindow(target) }.as_bool() {
        // Give the window a moment to take keyboard focus before the Ctrl+V.
        std::thread::sleep(Duration::from_millis(80));
    }
}

/// Keys the user typed (not injected, not modifiers, not the dictation key), counted by the
/// keyboard hook. Any change means the caret may have moved.
static USER_KEYS_TYPED: AtomicU64 = AtomicU64::new(0);

/// After this long the user may well have clicked elsewhere; better no space than a wrong one.
const STILL_THE_SAME_SPOT: Duration = Duration::from_secs(90);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Spot {
    window: isize,
    focus: isize,
}

#[derive(Clone, Copy, Debug)]
struct LastPaste {
    spot: Spot,
    at: Instant,
    keys_typed: u64,
    ended_in_space: bool,
}

static LAST_PASTE: Mutex<Option<LastPaste>> = Mutex::new(None);

/// Called by the keyboard hook for each key the user types.
pub fn note_user_key() {
    USER_KEYS_TYPED.fetch_add(1, Ordering::Relaxed);
}

fn current_spot() -> Option<Spot> {
    let window = unsafe { GetForegroundWindow() };
    if window.0.is_null() {
        return None;
    }
    let thread = unsafe { GetWindowThreadProcessId(window, None) };
    let mut info = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    let focus = if unsafe { GetGUIThreadInfo(thread, &mut info) }.is_ok() { info.hwndFocus.0 as isize } else { 0 };
    Some(Spot { window: window.0 as isize, focus })
}

/// Whether a new dictation should start with a space, given the last paste.
fn wants_space(last: Option<LastPaste>, spot: Spot, now: Instant, keys_typed: u64, text: &str) -> bool {
    let Some(last) = last else { return false };
    let Some(first) = text.chars().next() else { return false };
    last.spot == spot
        && last.keys_typed == keys_typed
        && !last.ended_in_space
        && now.duration_since(last.at) <= STILL_THE_SAME_SPOT
        && !first.is_whitespace()
        && !matches!(first, '.' | ',' | ';' | ':' | '!' | '?' | ')' | ']' | '}' | '…')
}

/// The text to paste: with a leading space when it follows our own last paste in the same field.
pub fn spaced_for_paste(text: &str) -> String {
    let Some(spot) = current_spot() else { return text.to_string() };
    let last = *LAST_PASTE.lock().unwrap_or_else(|e| e.into_inner());
    if wants_space(last, spot, Instant::now(), USER_KEYS_TYPED.load(Ordering::Relaxed), text) {
        format!(" {text}")
    } else {
        text.to_string()
    }
}

/// Remembers where and what was just pasted.
pub fn remember_paste(text: &str) {
    let Some(spot) = current_spot() else { return };
    let ended_in_space = text.chars().last().is_none_or(char::is_whitespace);
    *LAST_PASTE.lock().unwrap_or_else(|e| e.into_inner()) = Some(LastPaste {
        spot,
        at: Instant::now(),
        keys_typed: USER_KEYS_TYPED.load(Ordering::Relaxed),
        ended_in_space,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const HERE: Spot = Spot { window: 10, focus: 11 };

    fn last(at: Instant) -> Option<LastPaste> {
        Some(LastPaste { spot: HERE, at, keys_typed: 5, ended_in_space: false })
    }

    #[test]
    fn a_dictation_right_after_another_in_the_same_field_gets_a_space() {
        let t = Instant::now();
        assert!(wants_space(last(t), HERE, t + Duration::from_secs(3), 5, "Frase."));
    }

    #[test]
    fn no_space_when_anything_may_have_moved_the_caret() {
        let t = Instant::now();
        let later = t + Duration::from_secs(3);
        assert!(!wants_space(None, HERE, later, 5, "Oi."), "first dictation");
        assert!(!wants_space(last(t), HERE, later, 6, "Oi."), "the user typed");
        assert!(!wants_space(last(t), Spot { window: 10, focus: 12 }, later, 5, "Oi."), "other field");
        assert!(!wants_space(last(t), Spot { window: 20, focus: 11 }, later, 5, "Oi."), "other window");
        assert!(!wants_space(last(t), HERE, t + Duration::from_secs(91), 5, "Oi."), "too long ago");
    }

    #[test]
    fn no_space_before_punctuation_or_after_one() {
        let t = Instant::now();
        let later = t + Duration::from_secs(3);
        assert!(!wants_space(last(t), HERE, later, 5, ", e depois"));
        assert!(!wants_space(last(t), HERE, later, 5, "\nNova linha"));
        let spaced = Some(LastPaste { spot: HERE, at: t, keys_typed: 5, ended_in_space: true });
        assert!(!wants_space(spaced, HERE, later, 5, "Oi."));
    }
}
