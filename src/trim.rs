//! Releases idle RAM pages to Windows Standby after the window stays hidden/occluded for 60s.

use std::time::{Duration, Instant};

/// Continuous hidden/minimized/occluded duration required before trimming the working set.
pub const AFTER: Duration = Duration::from_secs(60);

#[derive(Debug, Default)]
pub struct Trimmer {
    hidden_since: Option<Instant>,
    trimmed: bool,
}

impl Trimmer {
    /// Updates hidden state and trims the process working set at most once per hide cycle.
    pub fn update(&mut self, hidden: bool, now: Instant) -> bool {
        self.update_with(hidden, now, trim_process_working_set)
    }

    pub fn update_with(&mut self, hidden: bool, now: Instant, trim_fn: impl FnOnce()) -> bool {
        if !hidden {
            self.hidden_since = None;
            self.trimmed = false;
            return false;
        }
        if self.trimmed {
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

    /// One-shot deadline for the working-set trim wakeup while hidden and not yet trimmed.
    pub fn next_deadline(&self) -> Option<Instant> {
        if self.trimmed {
            None
        } else {
            self.hidden_since.map(|since| since + AFTER)
        }
    }
}

#[cfg(windows)]
fn trim_process_working_set() {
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
fn trim_process_working_set() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trims_once_after_60s_hidden_and_resets_when_visible() {
        let mut trimmer = Trimmer::default();
        let t0 = Instant::now();
        let mut trims = 0u32;

        assert!(!trimmer.update_with(false, t0, || trims += 1));
        assert_eq!(trimmer.next_deadline(), None);

        assert!(!trimmer.update_with(true, t0, || trims += 1));
        assert_eq!(trimmer.next_deadline(), Some(t0 + AFTER));
        assert!(!trimmer.update_with(true, t0 + Duration::from_secs(59), || trims += 1));
        assert_eq!(trims, 0);

        // Reaching 60s trims once and clears future deadlines so it never spams.
        assert!(trimmer.update_with(true, t0 + AFTER, || trims += 1));
        assert_eq!(trims, 1);
        assert_eq!(trimmer.next_deadline(), None);

        assert!(!trimmer.update_with(true, t0 + Duration::from_secs(180), || trims += 1));
        assert_eq!(trims, 1);

        // Returning visible resets the cycle; a brief hide < 60s does not accumulate across cycles.
        assert!(!trimmer.update_with(false, t0 + Duration::from_secs(181), || trims += 1));
        let t1 = t0 + Duration::from_secs(200);
        assert!(!trimmer.update_with(true, t1, || trims += 1));
        assert!(!trimmer.update_with(true, t1 + Duration::from_secs(30), || trims += 1));
        assert!(!trimmer.update_with(false, t1 + Duration::from_secs(31), || trims += 1));
        let t2 = t1 + Duration::from_secs(40);
        assert!(!trimmer.update_with(true, t2, || trims += 1));
        assert!(!trimmer.update_with(true, t2 + Duration::from_secs(50), || trims += 1));
        assert_eq!(trims, 1);
        assert!(trimmer.update_with(true, t2 + AFTER, || trims += 1));
        assert_eq!(trims, 2);
    }
}
