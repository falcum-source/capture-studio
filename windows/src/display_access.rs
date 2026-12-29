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

// Only an unscaled preview can consume the duplication texture directly.
// The encoder needs a persistent image, even with its cursor turned off.
pub fn direct_preview(preview_lines: Option<u32>, height: u32) -> bool {
    preview_lines.is_some_and(|lines| lines == 0 || lines >= height)
}

/// One composition update per poll. Fall back to the full surface for
/// incomplete metadata, out-of-bounds rectangles or large changes.
pub fn damage(size: [i32; 2], rects: impl Iterator<Item = [i32; 4]>) -> Option<[i32; 4]> {
    let [width, height] = size;
    let mut bounds = [width, height, 0, 0];
    for [l, t, r, b] in rects {
        if l < 0 || t < 0 || r > width || b > height || r <= l || b <= t {
            return None;
        }
        bounds = [
            bounds[0].min(l),
            bounds[1].min(t),
            bounds[2].max(r),
            bounds[3].max(b),
        ];
    }
    let [l, t, r, b] = bounds;
    (l < r
        && t < b
        && i64::from(r - l) * i64::from(b - t) < i64::from(width) * i64::from(height) / 2)
        .then_some(bounds)
}

/// Capture and editor clocks are independent. If the editor misses a
/// presentation, its next patch must include all the intervening changes.
#[derive(Default, Debug, PartialEq, Eq)]
pub enum PendingDamage {
    #[default]
    Clean,
    Full,
    Patch([i32; 4]),
}

impl PendingDamage {
    pub fn add(&mut self, size: [i32; 2], patch: Option<[i32; 4]>) {
        *self = match (&*self, patch) {
            (Self::Clean, Some(r)) => Self::Patch(r),
            (Self::Patch(old), Some(r)) => {
                damage(size, [*old, r].into_iter()).map_or(Self::Full, Self::Patch)
            }
            _ => Self::Full,
        };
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
    fn pending_damage_accumulates_until_presented_and_full_refresh_wins() {
        use PendingDamage::*;
        let size = [3840, 2160];
        let mut pending = Clean;
        let rect = Some([16, 20, 336, 140]);
        pending.add(size, rect);
        pending.add(size, Some([25, 16, 350, 118]));
        assert_eq!(std::mem::take(&mut pending), Patch([16, 16, 350, 140]));
        assert_eq!(pending, Clean);
        pending.add(size, rect);
        pending.add(size, Some([3800, 2000, 3840, 2160]));
        assert_eq!(std::mem::take(&mut pending), Full);
        pending.add(size, rect);
        pending.add(size, None);
        pending.add(size, rect);
        assert_eq!(pending, Full);
    }

    #[test]
    fn encoder_and_scaled_preview_retain_a_texture() {
        assert!(!direct_preview(None, 1440));
        assert!(!direct_preview(Some(720), 1440));
        assert!(direct_preview(Some(0), 1440));
        assert!(direct_preview(Some(1080), 1080));
        assert!(direct_preview(Some(1080), 720));
    }

    #[test]
    fn damage_covers_all_changes_or_requests_a_full_copy() {
        let region = |rects: &[[i32; 4]]| damage([2560, 1440], rects.iter().copied());
        assert_eq!(
            region(&[[100, 8, 200, 21], [45, 50, 93, 90]]),
            Some([45, 8, 200, 90])
        );
        assert_eq!(region(&[]), None);
        for bad in [
            [0, 0, 1, 0],
            [-1, 0, 2, 2],
            [1, 1, 2561, 4],
            [0, 0, 2560, 1440],
        ] {
            assert_eq!(region(&[[2, 2, 4, 4], bad]), None);
        }
        assert_eq!(region(&[[0, 0, 1, 1], [2559, 1439, 2560, 1440]]), None);
    }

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
