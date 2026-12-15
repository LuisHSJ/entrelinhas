//! Who is holding the meeting's microphone silent: the person (the mic button on the meeting
//! pill) and/or a dictation that runs during the meeting. The mic track stays silent while
//! either one holds it, so the end of a dictation never brings back a mic the person turned off
//! by hand, and turning the mic back on by hand never lets a running dictation into the meeting.

use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Debug, Default)]
pub struct MeetingMicMute {
    manual: AtomicBool,
    dictating: AtomicBool,
}

impl MeetingMicMute {
    /// Whether the meeting's mic track should be silent right now.
    pub fn muted(&self) -> bool {
        self.manual() || self.dictating()
    }

    /// Whether the person silenced the mic from the pill.
    pub fn manual(&self) -> bool {
        self.manual.load(Ordering::SeqCst)
    }

    pub fn dictating(&self) -> bool {
        self.dictating.load(Ordering::SeqCst)
    }

    /// A dictation started (`true`) or ended (`false`) during the meeting. Returns `muted()`.
    pub fn set_dictating(&self, dictating: bool) -> bool {
        self.dictating.store(dictating, Ordering::SeqCst);
        self.muted()
    }

    /// Flips the person's own mute. Returns whether it is now on.
    pub fn toggle_manual(&self) -> bool {
        !self.manual.fetch_xor(true, Ordering::SeqCst)
    }

    /// A new meeting starts with the mic on, unless a dictation is already running.
    pub fn reset(&self, dictating: bool) {
        self.manual.store(false, Ordering::SeqCst);
        self.dictating.store(dictating, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::MeetingMicMute;

    #[test]
    fn the_end_of_a_dictation_keeps_a_mic_muted_by_hand() {
        let m = MeetingMicMute::default();
        assert!(!m.muted());
        assert!(m.toggle_manual());
        assert!(m.set_dictating(true));
        assert!(m.set_dictating(false), "the dictation ended but the person still wants it off");
        assert!(m.manual());
    }

    #[test]
    fn turning_the_mic_on_by_hand_keeps_a_running_dictation_out() {
        let m = MeetingMicMute::default();
        assert!(m.set_dictating(true));
        assert!(m.toggle_manual());
        assert!(!m.toggle_manual());
        assert!(m.muted(), "still dictating");
        assert!(!m.set_dictating(false));
    }

    #[test]
    fn a_dictation_alone_mutes_and_unmutes() {
        let m = MeetingMicMute::default();
        assert!(m.set_dictating(true));
        assert!(!m.manual());
        assert!(!m.set_dictating(false));
    }

    #[test]
    fn a_new_meeting_starts_with_the_mic_on() {
        let m = MeetingMicMute::default();
        m.toggle_manual();
        m.reset(false);
        assert!(!m.muted());
        m.toggle_manual();
        m.reset(true);
        assert!(!m.manual());
        assert!(m.muted(), "a dictation already running stays out of the new meeting");
    }
}
