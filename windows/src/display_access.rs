//! Timing for a monitor interrupted by a Windows desktop switch. Keep polling
//! on the normal preview/encoder clock so audio, stop and UI input stay live.
use std::time::{Duration, Instant};

const POLL: Duration = Duration::from_millis(250);
const FIRST_FRAME: Duration = Duration::from_secs(2);
const RECOVERY_LIMIT: Duration = Duration::from_secs(8);

#[derive(Debug, PartialEq)]
pub enum Update {
    Image,
    Pointer,
    None,
}

// DXGI can report pointer movement before a new duplication session has
// produced its first desktop image. That surface cannot seed our cache.
pub fn classify_update(last_present: i64, has_image: bool, moved: bool) -> Update {
    if last_present != 0 {
        Update::Image
    } else if has_image && moved {
        Update::Pointer
    } else {
        Update::None
    }
}

#[derive(Debug, PartialEq)]
pub enum Action {
    Capture,
    Pause,
    Reopen,
    Failed,
}

pub struct DisplayAccess {
    next_check: Instant,
    recovering_since: Option<Instant>,
    first_frame_due: Option<Instant>,
}

impl DisplayAccess {
    pub fn new(now: Instant) -> Self {
        Self {
            next_check: now,
            recovering_since: None,
            first_frame_due: None,
        }
    }

    pub fn lost(&mut self, now: Instant) {
        self.next_check = now + POLL;
        self.first_frame_due = None;
    }

    pub fn presented(&mut self) {
        self.recovering_since = None;
        self.first_frame_due = None;
    }

    pub fn awaiting_frame(&self) -> bool {
        self.first_frame_due.is_some()
    }

    pub fn poll(&mut self, now: Instant, running: bool, active: impl FnOnce() -> bool) -> Action {
        let current = if running {
            Action::Capture
        } else {
            Action::Pause
        };
        if now < self.next_check {
            return current;
        }
        self.next_check = now + POLL;
        if !active() {
            // Time on the secure desktop never consumes the retry budget.
            self.recovering_since = None;
            self.first_frame_due = None;
            return Action::Pause;
        }
        if running && self.first_frame_due.is_none_or(|due| now < due) {
            return Action::Capture;
        }
        if now.duration_since(*self.recovering_since.get_or_insert(now)) >= RECOVERY_LIMIT {
            return Action::Failed;
        }
        // A successful open can still leave us without a desktop image.
        self.first_frame_due = Some(now + FIRST_FRAME);
        Action::Reopen
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_desktop_present_can_seed_the_cache() {
        assert_eq!(classify_update(0, false, true), Update::None);
        assert_eq!(classify_update(0, false, false), Update::None);
        assert_eq!(classify_update(1, false, false), Update::Image);
        assert_eq!(classify_update(0, true, true), Update::Pointer);
        assert_eq!(classify_update(0, true, false), Update::None);
        assert_eq!(classify_update(2, true, true), Update::Image);
    }

    #[test]
    fn long_prompt_then_delayed_access_then_quiet_desktop() {
        let mut now = Instant::now();
        let mut access = DisplayAccess::new(now);
        assert_eq!(access.poll(now, true, || true), Action::Capture);
        access.lost(now);
        assert_eq!(access.poll(now, false, || unreachable!()), Action::Pause);
        for _ in 0..240 {
            now += POLL;
            assert_eq!(access.poll(now, false, || false), Action::Pause);
        }
        now += POLL;
        assert_eq!(access.poll(now, false, || true), Action::Reopen);
        access.lost(now);
        assert_eq!(access.poll(now, false, || unreachable!()), Action::Pause);
        now += POLL;
        assert_eq!(access.poll(now, false, || true), Action::Reopen);
        assert!(access.awaiting_frame());
        access.presented();
        assert!(!access.awaiting_frame());
        now += Duration::from_secs(60);
        assert_eq!(access.poll(now, true, || true), Action::Capture);
    }

    #[test]
    fn repeated_denials_on_an_active_desktop_eventually_fail() {
        let start = Instant::now();
        let mut access = DisplayAccess::new(start);
        assert_eq!(access.poll(start, false, || true), Action::Reopen);
        let mut now = start + POLL;
        while now < start + RECOVERY_LIMIT {
            access.lost(now - POLL);
            assert_eq!(access.poll(now, false, || true), Action::Reopen);
            now += POLL;
        }
        assert_eq!(
            access.poll(start + RECOVERY_LIMIT, false, || true),
            Action::Failed
        );
    }

    #[test]
    fn switch_without_capture_error_and_reopen_without_a_picture() {
        let mut now = Instant::now();
        let mut access = DisplayAccess::new(now);
        assert_eq!(access.poll(now, true, || false), Action::Pause);
        now += POLL;
        assert_eq!(access.poll(now, false, || true), Action::Reopen);
        now += POLL;
        assert_eq!(access.poll(now, true, || true), Action::Capture);
        now += FIRST_FRAME;
        assert_eq!(access.poll(now, true, || true), Action::Reopen);
        now += RECOVERY_LIMIT;
        assert_eq!(access.poll(now, true, || true), Action::Failed);
    }
}
