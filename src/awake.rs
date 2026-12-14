//! Prevents Windows idle system sleep while audio is actively playing, with a 3s grace
//! period before releasing on pause or track transitions.

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::JoinHandle;
use std::time::Duration;

/// Step-down grace period so brief pauses or track transitions never flap OS power requests.
pub const GRACE: Duration = Duration::from_secs(3);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Keep {
    Nothing,
    /// Prevent system sleep while audio plays (display sleep/lock remains unaffected).
    System,
}

impl Keep {
    pub const fn of(playing: bool) -> Self {
        if playing {
            Self::System
        } else {
            Self::Nothing
        }
    }
}

pub struct Awake {
    tx: Option<Sender<Keep>>,
    worker: Option<JoinHandle<()>>,
    sent: Keep,
}

impl Awake {
    pub fn spawn() -> Option<Self> {
        let (tx, rx) = mpsc::channel();
        let worker = std::thread::Builder::new()
            .name("bong-awake".into())
            .spawn(move || {
                #[allow(clippy::default_constructed_unit_structs)]
                let mut hold = os::Hold::default();
                run(&rx, GRACE, |keep| hold.set(keep));
            })
            .ok()?;
        Some(Self {
            tx: Some(tx),
            worker: Some(worker),
            sent: Keep::Nothing,
        })
    }

    /// Cheap to call every frame/event; only transitions are sent to the worker thread.
    pub fn set(&mut self, keep: Keep) {
        if keep != self.sent {
            self.sent = keep;
            if let Some(ref tx) = self.tx {
                let _ = tx.send(keep);
            }
        }
    }
}

impl Drop for Awake {
    fn drop(&mut self) {
        // Dropping the sender wakes the worker immediately so it releases `ES_SYSTEM_REQUIRED`.
        self.tx.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

/// Applies step-ups immediately, delays step-downs by `grace`, and always releases on exit.
fn run(rx: &Receiver<Keep>, grace: Duration, mut apply: impl FnMut(Keep)) {
    let mut held = Keep::Nothing;
    while let Ok(mut want) = rx.recv() {
        while want < held {
            match rx.recv_timeout(grace) {
                Ok(next) => want = next,
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => {
                    if held != Keep::Nothing {
                        apply(Keep::Nothing);
                    }
                    return;
                }
            }
        }
        if want != held {
            tracing::debug!("keep awake: {want:?}");
            apply(want);
            held = want;
        }
    }
    if held != Keep::Nothing {
        apply(Keep::Nothing);
    }
}

#[cfg(windows)]
mod os {
    use super::Keep;
    use windows::Win32::System::Power::{
        ES_CONTINUOUS, ES_SYSTEM_REQUIRED, SetThreadExecutionState,
    };

    #[derive(Default)]
    pub struct Hold;

    impl Hold {
        pub fn set(&mut self, keep: Keep) {
            let flags = match keep {
                Keep::Nothing => ES_CONTINUOUS,
                Keep::System => ES_CONTINUOUS | ES_SYSTEM_REQUIRED,
            };
            // SAFETY: Valid `EXECUTION_STATE` flags invoked on the dedicated `bong-awake` thread.
            if unsafe { SetThreadExecutionState(flags) }.0 == 0 {
                tracing::warn!("keep awake: SetThreadExecutionState failed");
            }
        }
    }
}

#[cfg(not(windows))]
mod os {
    use super::Keep;

    #[derive(Default)]
    pub struct Hold;

    impl Hold {
        pub fn set(&mut self, _: Keep) {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GRACE_MS: u64 = 120;
    const SHORT_MS: u64 = 15;
    const LONG_MS: u64 = 300;

    fn run_sequence(sends: &[(Keep, u64)], wait_before_exit_ms: u64) -> Vec<Keep> {
        let (tx, rx) = mpsc::channel();
        let sends = sends.to_vec();
        let sender = std::thread::spawn(move || {
            for (k, wait_ms) in sends {
                if wait_ms > 0 {
                    std::thread::sleep(Duration::from_millis(wait_ms));
                }
                tx.send(k).unwrap();
            }
            if wait_before_exit_ms > 0 {
                std::thread::sleep(Duration::from_millis(wait_before_exit_ms));
            }
        });
        let mut applied = Vec::new();
        run(&rx, Duration::from_millis(GRACE_MS), |k| applied.push(k));
        sender.join().unwrap();
        applied
    }

    #[test]
    fn keep_level_maps_playing_without_display_hold() {
        assert_eq!(Keep::of(false), Keep::Nothing);
        assert_eq!(Keep::of(true), Keep::System);
        assert_eq!(GRACE, Duration::from_secs(3));
    }

    #[test]
    fn step_up_is_immediate_brief_pause_does_not_flap_and_sustained_pause_releases() {
        use Keep::{Nothing, System};

        // Brief pause / track switch shorter than grace must not flap OS power requests.
        assert_eq!(
            run_sequence(&[(System, 0), (Nothing, SHORT_MS), (System, SHORT_MS)], LONG_MS),
            [System, Nothing]
        );

        // Sustained pause longer than grace releases cleanly, then re-acquires immediately on resume.
        assert_eq!(
            run_sequence(&[(System, 0), (Nothing, SHORT_MS), (System, LONG_MS)], LONG_MS),
            [System, Nothing, System, Nothing]
        );

        // Pause longer than grace followed by exit releases once cleanly (no duplicate Nothing).
        assert_eq!(
            run_sequence(&[(System, 0), (Nothing, SHORT_MS)], LONG_MS),
            [System, Nothing]
        );

        // App exit while still playing immediately releases without waiting for grace.
        assert_eq!(run_sequence(&[(System, 0)], SHORT_MS), [System, Nothing]);
    }
}
