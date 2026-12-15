//! Releases idle RAM pages to Windows Standby immediately on minimize or after 2s occluded.

use std::time::{Duration, Instant};

/// Continuous occluded duration required before trimming the working set.
pub const AFTER: Duration = Duration::from_secs(2);
/// Delay after an immediate minimize trim for ONE quiet settled follow-up trim.
pub const SETTLED_FOLLOWUP_AFTER: Duration = Duration::from_secs(3);

#[derive(Debug, Default)]
pub struct Trimmer {
    hidden_since: Option<Instant>,
    trimmed: bool,
    followup_deadline: Option<Instant>,
}

impl Trimmer {
    /// Updates hidden state and trims the process working set at most once per hide cycle
    /// (plus ONE quiet settled follow-up trim at `t + 3s` after an immediate minimize trim).
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn update(&mut self, hidden: bool, now: Instant) -> bool {
        self.update_with(hidden, now, working_set)
    }

    pub fn update_with(&mut self, hidden: bool, now: Instant, trim_fn: impl FnOnce()) -> bool {
        if !hidden {
            self.reset();
            return false;
        }
        if self.trimmed {
            if let Some(deadline) = self.followup_deadline {
                if now >= deadline {
                    self.followup_deadline = None;
                    trim_fn();
                    return true;
                }
            }
            return false;
        }
        let since = *self.hidden_since.get_or_insert(now);
        if now.saturating_duration_since(since) >= AFTER {
            self.trimmed = true;
            trim_fn();
            return true;
        }
        false
    }

    /// Trims immediately once for the current hide cycle (e.g. on minimize), suppresses
    /// the delayed 2s occlusion trim, and schedules ONE settled follow-up trim at `t + 3s`.
    pub fn trim_now(&mut self, now: Instant) -> bool {
        self.trim_now_with(now, working_set)
    }

    pub fn trim_now_with(&mut self, now: Instant, trim_fn: impl FnOnce()) -> bool {
        if self.trimmed {
            return false;
        }
        self.hidden_since.get_or_insert(now);
        self.trimmed = true;
        self.followup_deadline = Some(now + SETTLED_FOLLOWUP_AFTER);
        trim_fn();
        true
    }

    /// Resets hide-cycle tracking so the next minimize or occlusion cycle trims again.
    pub fn reset(&mut self) {
        self.hidden_since = None;
        self.trimmed = false;
        self.followup_deadline = None;
    }

    /// Returns whether the working set has already been trimmed in the current hide cycle.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn is_trimmed(&self) -> bool {
        self.trimmed
    }

    /// One-shot deadline for the working-set trim (or single settled 3s follow-up) while hidden.
    pub fn next_deadline(&self) -> Option<Instant> {
        if self.trimmed {
            self.followup_deadline
        } else {
            self.hidden_since.map(|since| since + AFTER)
        }
    }
}

#[cfg(windows)]
pub fn working_set() {
    use windows::Win32::System::Memory::{
        SETPROCESSWORKINGSETSIZEEX_FLAGS, SetProcessWorkingSetSizeEx,
    };
    use windows::Win32::System::Threading::GetCurrentProcess;

    // SAFETY: `GetCurrentProcess()` returns the current process pseudo-handle; passing
    // `usize::MAX` for both limits instructs Windows to trim idle pages to Standby.
    unsafe {
        if let Err(err) = SetProcessWorkingSetSizeEx(
            GetCurrentProcess(),
            usize::MAX,
            usize::MAX,
            SETPROCESSWORKINGSETSIZEEX_FLAGS(0),
        ) {
            tracing::debug!("SetProcessWorkingSetSizeEx failed: {err}");
        }
    }
}

#[cfg(not(windows))]
pub fn working_set() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trims_once_after_2s_occluded_and_resets_when_visible() {
        assert_eq!(AFTER, Duration::from_secs(2));
        let mut trimmer = Trimmer::default();
        let t0 = Instant::now();
        let mut trims = 0u32;

        assert!(!trimmer.update_with(false, t0, || trims += 1));
        assert_eq!(trimmer.next_deadline(), None);

        assert!(!trimmer.update_with(true, t0, || trims += 1));
        assert_eq!(trimmer.next_deadline(), Some(t0 + AFTER));
        assert!(!trimmer.update_with(true, t0 + Duration::from_millis(1999), || trims += 1));
        assert_eq!(trims, 0);

        // Reaching 2s trims once and clears future deadlines so it never spams.
        assert!(trimmer.update_with(true, t0 + AFTER, || trims += 1));
        assert_eq!(trims, 1);
        assert!(trimmer.is_trimmed());
        assert_eq!(trimmer.next_deadline(), None);

        assert!(!trimmer.update_with(true, t0 + Duration::from_secs(60), || trims += 1));
        assert_eq!(trims, 1);

        // Returning visible resets the cycle; a brief hide < 2s does not accumulate across cycles.
        assert!(!trimmer.update_with(false, t0 + Duration::from_secs(61), || trims += 1));
        assert!(!trimmer.is_trimmed());
        let t1 = t0 + Duration::from_secs(70);
        assert!(!trimmer.update_with(true, t1, || trims += 1));
        assert!(!trimmer.update_with(true, t1 + Duration::from_secs(1), || trims += 1));
        assert!(!trimmer.update_with(false, t1 + Duration::from_millis(1500), || trims += 1));
        let t2 = t1 + Duration::from_secs(2);
        assert!(!trimmer.update_with(true, t2, || trims += 1));
        assert!(!trimmer.update_with(true, t2 + Duration::from_millis(1500), || trims += 1));
        assert_eq!(trims, 1);
        assert!(trimmer.update_with(true, t2 + AFTER, || trims += 1));
        assert_eq!(trims, 2);
    }

    #[test]
    fn immediate_trim_on_minimize_fires_once_then_one_3s_settled_followup_and_resets() {
        assert_eq!(SETTLED_FOLLOWUP_AFTER, Duration::from_secs(3));
        let mut trimmer = Trimmer::default();
        let t0 = Instant::now();
        let mut trims = 0u32;

        // First minimize trims immediately at t=0 and schedules ONE settled follow-up at t+3s.
        assert!(trimmer.trim_now_with(t0, || trims += 1));
        assert_eq!(trims, 1);
        assert!(trimmer.is_trimmed());
        assert_eq!(trimmer.next_deadline(), Some(t0 + SETTLED_FOLLOWUP_AFTER));
        assert!(!trimmer.trim_now_with(t0, || trims += 1));
        assert!(!trimmer.update_with(true, t0 + AFTER, || trims += 1));
        assert!(!trimmer.update_with(true, t0 + Duration::from_millis(2999), || trims += 1));
        assert_eq!(trims, 1);

        // At t+3s, the single settled follow-up runs and clears next_deadline() permanently.
        assert!(trimmer.update_with(true, t0 + SETTLED_FOLLOWUP_AFTER, || trims += 1));
        assert_eq!(trims, 2);
        assert_eq!(trimmer.next_deadline(), None);
        assert!(!trimmer.update_with(true, t0 + Duration::from_secs(30), || trims += 1));
        assert_eq!(trims, 2);

        // Restoring resets state so the next minimize cycle trims immediately + schedules 3s follow-up again.
        trimmer.reset();
        assert!(!trimmer.is_trimmed());
        assert_eq!(trimmer.next_deadline(), None);

        let t1 = t0 + Duration::from_secs(40);
        assert!(trimmer.trim_now_with(t1, || trims += 1));
        assert_eq!(trims, 3);
        assert_eq!(trimmer.next_deadline(), Some(t1 + SETTLED_FOLLOWUP_AFTER));
        assert!(!trimmer.update_with(true, t1 + AFTER, || trims += 1));
        assert!(trimmer.update_with(true, t1 + SETTLED_FOLLOWUP_AFTER, || trims += 1));
        assert_eq!(trims, 4);
        assert_eq!(trimmer.next_deadline(), None);
    }
}
