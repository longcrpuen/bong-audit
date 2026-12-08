pub mod decoder;
pub mod mixer;
pub mod resampler;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample, StreamConfig};
use ringbuf::traits::{Observer, Producer, Split};
use ringbuf::{HeapCons, HeapProd, HeapRb};
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;
use tracing::{error, info, warn};

use crate::audio::decoder::{
    PREFETCH_COMPRESSED_BUFFER_BYTES, TrackStreamSession, prefetch_hls_seek_target,
    start_track_decoder_with_fallback_bounded, start_track_decoder_with_options,
};
use crate::audio::mixer::{
    AMBIENT_GLUE_MANUAL_WET, AMBIENT_GLUE_NATURAL_WET, BASS_SWAP_MIN_OVERLAP_MS,
    MANUAL_SWITCH_MAX_MS, MANUAL_SWITCH_MIN_MS, MAX_LEADING_SILENCE_TRIM_MS, MICRO_RAMP_MS,
    MixerCmd, MixerTelemetry, MultiVoiceMixer, OUTRO_SILENCE_THRESHOLD_LINEAR, PAUSE_FADE_OUT_MS,
    RAPID_SKIP_CROSSFADE_MS, SEEK_CROSSFADE_MS, Voice,
};
use crate::db::Db;
use crate::models::Track;
use crate::sc_api::ScClient;

const DEFAULT_CROSSFADE_MS: u32 = 3500;
const MAX_CROSSFADE_MS: u32 = 12_000;
const AUDIO_HOST_STACK_BYTES: usize = 256 * 1024;
const PREFETCH_RETRY_BACKOFF: Duration = Duration::from_secs(5);
const RAPID_SKIP_WINDOW: Duration = Duration::from_millis(600);
const SEEK_CANCEL_DELAY_MS: u64 = 55;
const OUTRO_SILENCE_HOLD: Duration = Duration::from_millis(400);

/// Snapshot of process Private Working Set, total Working Set, and Private Commit Charge in MiB.
#[derive(Debug, Clone, Copy, Default)]
pub struct ProcessMemoryMb {
    /// Private resident memory (`PrivateWorkingSetSize`, matching Windows Task Manager Memory).
    pub private_working_set_mb: f64,
    /// Total physical resident memory (`WorkingSetSize`).
    pub working_set_mb: f64,
    /// Virtual private commit charge (`PrivateUsage`).
    pub private_commit_mb: f64,
}

/// Reads current process `PrivateWorkingSetSize`, `WorkingSetSize`, and `PrivateUsage` in MiB (`0.0` on non-Windows).
#[cfg(windows)]
pub fn read_process_memory_mb() -> ProcessMemoryMb {
    use std::mem::{size_of, zeroed};

    #[repr(C)]
    struct ProcessMemoryCountersEx {
        cb: u32,
        page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        quota_peak_paged_pool_usage: usize,
        quota_paged_pool_usage: usize,
        quota_peak_non_paged_pool_usage: usize,
        quota_non_paged_pool_usage: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
        private_usage: usize,
    }

    #[repr(C)]
    struct ProcessMemoryCountersEx2 {
        cb: u32,
        page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        quota_peak_paged_pool_usage: usize,
        quota_paged_pool_usage: usize,
        quota_peak_non_paged_pool_usage: usize,
        quota_non_paged_pool_usage: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
        private_usage: usize,
        private_working_set_size: usize,
        shared_commit_usage: u64,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> *mut core::ffi::c_void;
        fn K32GetProcessMemoryInfo(
            process: *mut core::ffi::c_void,
            ppsmem_counters: *mut core::ffi::c_void,
            cb: u32,
        ) -> i32;
    }

    // SAFETY: `GetCurrentProcess()` returns a valid pseudo-handle for the lifetime of the process,
    // and both `ProcessMemoryCountersEx2` and `ProcessMemoryCountersEx` are stack-allocated with exact `cb`.
    unsafe {
        let mib = 1024.0 * 1024.0;
        let mut ex2: ProcessMemoryCountersEx2 = zeroed();
        ex2.cb = size_of::<ProcessMemoryCountersEx2>() as u32;
        if K32GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut ex2).cast(), ex2.cb) != 0 {
            return ProcessMemoryMb {
                private_working_set_mb: ex2.private_working_set_size as f64 / mib,
                working_set_mb: ex2.working_set_size as f64 / mib,
                private_commit_mb: ex2.private_usage as f64 / mib,
            };
        }

        let mut ex1: ProcessMemoryCountersEx = zeroed();
        ex1.cb = size_of::<ProcessMemoryCountersEx>() as u32;
        if K32GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut ex1).cast(), ex1.cb) != 0 {
            let ws = ex1.working_set_size as f64 / mib;
            return ProcessMemoryMb {
                private_working_set_mb: ws,
                working_set_mb: ws,
                private_commit_mb: ex1.private_usage as f64 / mib,
            };
        }

        ProcessMemoryMb::default()
    }
}

#[cfg(not(windows))]
pub fn read_process_memory_mb() -> ProcessMemoryMb {
    ProcessMemoryMb::default()
}

/// Public snapshot of audio engine playback and queue state for UI rendering.
#[derive(Debug, Clone)]
pub struct AudioState {
    pub is_playing: bool,
    pub is_buffering: bool,
    pub is_crossfading: bool,
    pub next_ready: bool,
    pub position_ms: u64,
    pub duration_ms: u64,
    pub active_track: Option<Track>,
    pub queue: Vec<Track>,
    pub queue_index: Option<usize>,
    pub crossfade_ms: u32,
    pub volume: f32,
    pub generation_id: u64,
    pub confirmed_generation_id: u64,
    pub active_voices: usize,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TransitionKind {
    ManualSwitch,
    AutoAdvance,
    Seek,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TransitionGate {
    Idle,
    PreparingIncoming {
        generation_id: u64,
        target_track_id: u64,
    },
}

#[derive(Debug, Clone, Copy)]
struct AutoMixParams {
    crossfade_ms: u32,
    bass_swap: bool,
    ambient_wet_gain: f32,
    loudness_match: bool,
}

fn compute_automix_params(
    kind: TransitionKind,
    is_rapid_skip: bool,
    user_crossfade_ms: u32,
) -> AutoMixParams {
    match kind {
        TransitionKind::Seek => AutoMixParams {
            crossfade_ms: SEEK_CROSSFADE_MS,
            bass_swap: false,
            ambient_wet_gain: 0.0,
            loudness_match: false,
        },
        TransitionKind::AutoAdvance => {
            let crossfade_ms = user_crossfade_ms.max(MICRO_RAMP_MS);
            AutoMixParams {
                crossfade_ms,
                bass_swap: crossfade_ms >= BASS_SWAP_MIN_OVERLAP_MS,
                ambient_wet_gain: AMBIENT_GLUE_NATURAL_WET,
                loudness_match: true,
            }
        }
        TransitionKind::ManualSwitch => {
            if is_rapid_skip {
                AutoMixParams {
                    crossfade_ms: RAPID_SKIP_CROSSFADE_MS,
                    bass_swap: false,
                    ambient_wet_gain: 0.0,
                    loudness_match: true,
                }
            } else {
                let crossfade_ms = if user_crossfade_ms < MANUAL_SWITCH_MIN_MS {
                    user_crossfade_ms.max(MICRO_RAMP_MS)
                } else {
                    (user_crossfade_ms / 5).clamp(MANUAL_SWITCH_MIN_MS, MANUAL_SWITCH_MAX_MS)
                };
                AutoMixParams {
                    crossfade_ms,
                    bass_swap: false,
                    ambient_wet_gain: AMBIENT_GLUE_MANUAL_WET,
                    loudness_match: true,
                }
            }
        }
    }
}

struct PendingLoad {
    generation_id: u64,
    cancel: CancellationToken,
}

struct ActiveMixerLoad {
    generation_id: u64,
    cancel: CancellationToken,
    has_audio: Arc<AtomicBool>,
    error: Arc<Mutex<Option<String>>>,
}

enum PrefetchStage {
    Arming {
        ready_notify: Arc<Notify>,
    },
    Armed {
        session: Arc<TrackStreamSession>,
        voice: Option<Box<Voice>>,
        has_audio: Arc<AtomicBool>,
        error: Arc<Mutex<Option<String>>>,
    },
    Failed {
        failed_at: Instant,
    },
    Cancelled,
}

struct PrefetchedDeck {
    track: Track,
    queue_index: usize,
    cancel: CancellationToken,
    stage: PrefetchStage,
}

struct ClaimedArmingPrefetch {
    track: Track,
    new_gen: u64,
    cancel: CancellationToken,
    ready_notify: Arc<Notify>,
    pf_arc: Arc<Mutex<PrefetchedDeck>>,
    is_rapid_skip: bool,
}

struct EngineMutableState {
    snapshot: AudioState,
    next_generation: u64,
    desired_paused: bool,
    pending_load: Option<PendingLoad>,
    active_load: Option<ActiveMixerLoad>,
    active_session: Option<Arc<TrackStreamSession>>,
    prefetched_next: Option<Arc<Mutex<PrefetchedDeck>>>,
    transition_gate: TransitionGate,
    last_switch_at: Option<Instant>,
    outro_silence_started_at: Option<Instant>,
    logged_playback_mem_gen: u64,
}

impl EngineMutableState {
    fn next_generation_id(&mut self) -> u64 {
        self.next_generation = self.next_generation.saturating_add(1);
        self.next_generation
    }

    fn cancel_prefetch(&mut self) {
        if let Some(pf) = self.prefetched_next.take() {
            if let Ok(mut guard) = pf.lock() {
                guard.cancel.cancel();
                let notify = match &guard.stage {
                    PrefetchStage::Arming { ready_notify } => Some(Arc::clone(ready_notify)),
                    _ => None,
                };
                guard.stage = PrefetchStage::Cancelled;
                if let Some(n) = notify {
                    n.notify_waiters();
                }
            }
        }
        self.snapshot.next_ready = false;
    }
}

type UiWakeupCallback = Arc<dyn Fn() + Send + Sync>;

struct EngineInner {
    sc: ScClient,
    db: Mutex<Db>,
    rt: tokio::runtime::Handle,
    sample_rate: u32,
    telemetry: Arc<MixerTelemetry>,
    cmd_tx: Mutex<HeapProd<MixerCmd>>,
    state: Mutex<EngineMutableState>,
    audio_thread_error: Arc<Mutex<Option<String>>>,
    monitor_cancel: CancellationToken,
    host_shutdown: Mutex<Option<mpsc::SyncSender<()>>>,
    ui_wakeup: Mutex<Option<UiWakeupCallback>>,
}

impl Drop for EngineInner {
    fn drop(&mut self) {
        self.monitor_cancel.cancel();
        if let Ok(mut st) = self.state.lock() {
            st.cancel_prefetch();
            if let Some(pending) = st.pending_load.take() {
                pending.cancel.cancel();
            }
            if let Some(load) = st.active_load.take() {
                load.cancel.cancel();
            }
            st.active_session = None;
        }
        if let Ok(mut tx_opt) = self.host_shutdown.lock() {
            if let Some(tx) = tx_opt.take() {
                let _ = tx.send(());
            }
        }
    }
}

/// Persistent crossfading audio playback engine backed by `cpal`, `symphonia`, and `MultiVoiceMixer`.
#[derive(Clone)]
pub struct AudioEngine {
    inner: Arc<EngineInner>,
}

impl AudioEngine {
    /// Creates a new `AudioEngine`, opens a single persistent `cpal` output stream, and starts
    /// the background playback monitor loop.
    pub fn new(sc: ScClient, db: Db, rt: tokio::runtime::Handle) -> Self {
        let crossfade_ms = db
            .get_crossfade_ms()
            .unwrap_or(DEFAULT_CROSSFADE_MS)
            .min(MAX_CROSSFADE_MS);
        let volume = db.get_volume().unwrap_or(1.0).clamp(0.0, 1.0);

        let cmd_rb = HeapRb::<MixerCmd>::new(64);
        let (cmd_tx, cmd_rx) = cmd_rb.split();
        let telemetry = Arc::new(MixerTelemetry::new());
        let audio_thread_error = Arc::new(Mutex::new(None));

        let (sample_rate, init_error, shutdown_tx) = spawn_persistent_audio_host(
            cmd_rx,
            Arc::clone(&telemetry),
            volume,
            Arc::clone(&audio_thread_error),
        );

        Self::from_parts(
            sc,
            db,
            rt,
            sample_rate,
            crossfade_ms,
            volume,
            telemetry,
            cmd_tx,
            audio_thread_error,
            init_error,
            shutdown_tx,
        )
    }

    #[cfg(test)]
    pub(crate) fn new_headless_for_test(
        sc: ScClient,
        db: Db,
        rt: tokio::runtime::Handle,
        sample_rate: u32,
    ) -> Self {
        let crossfade_ms = db
            .get_crossfade_ms()
            .unwrap_or(DEFAULT_CROSSFADE_MS)
            .min(MAX_CROSSFADE_MS);
        let volume = db.get_volume().unwrap_or(1.0).clamp(0.0, 1.0);

        let cmd_rb = HeapRb::<MixerCmd>::new(64);
        let (cmd_tx, cmd_rx) = cmd_rb.split();
        let telemetry = Arc::new(MixerTelemetry::new());
        let audio_thread_error = Arc::new(Mutex::new(None));
        let rate = sample_rate.max(8_000);
        let shutdown_tx =
            spawn_headless_audio_host_for_test(rate, cmd_rx, Arc::clone(&telemetry), volume);

        Self::from_parts(
            sc,
            db,
            rt,
            rate,
            crossfade_ms,
            volume,
            telemetry,
            cmd_tx,
            audio_thread_error,
            None,
            shutdown_tx,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn from_parts(
        sc: ScClient,
        db: Db,
        rt: tokio::runtime::Handle,
        sample_rate: u32,
        crossfade_ms: u32,
        volume: f32,
        telemetry: Arc<MixerTelemetry>,
        cmd_tx: HeapProd<MixerCmd>,
        audio_thread_error: Arc<Mutex<Option<String>>>,
        init_error: Option<String>,
        shutdown_tx: Option<mpsc::SyncSender<()>>,
    ) -> Self {
        let snapshot = AudioState {
            is_playing: false,
            is_buffering: false,
            is_crossfading: false,
            next_ready: false,
            position_ms: 0,
            duration_ms: 0,
            active_track: None,
            queue: Vec::new(),
            queue_index: None,
            crossfade_ms,
            volume,
            generation_id: 0,
            confirmed_generation_id: 0,
            active_voices: 0,
            last_error: init_error,
        };

        let inner = Arc::new(EngineInner {
            sc,
            db: Mutex::new(db),
            rt: rt.clone(),
            sample_rate,
            telemetry,
            cmd_tx: Mutex::new(cmd_tx),
            state: Mutex::new(EngineMutableState {
                snapshot,
                next_generation: 0,
                desired_paused: false,
                pending_load: None,
                active_load: None,
                active_session: None,
                prefetched_next: None,
                transition_gate: TransitionGate::Idle,
                last_switch_at: None,
                outro_silence_started_at: None,
                logged_playback_mem_gen: 0,
            }),
            audio_thread_error,
            monitor_cancel: CancellationToken::new(),
            host_shutdown: Mutex::new(shutdown_tx),
            ui_wakeup: Mutex::new(None),
        });

        spawn_monitor_loop(Arc::clone(&inner), &rt);
        let mem = read_process_memory_mb();
        info!(
            "AudioEngine initialized (sample_rate={} Hz): PrivateWS={:.1} MB, WS={:.1} MB, Commit={:.1} MB",
            sample_rate, mem.private_working_set_mb, mem.working_set_mb, mem.private_commit_mb
        );
        Self { inner }
    }

    /// Registers a UI repaint wakeup callback triggered whenever buffering clears,
    /// `next_ready` arms, playback finishes, or an error arrives.
    pub fn set_ui_wakeup(&self, wakeup: UiWakeupCallback) {
        if let Ok(mut guard) = self.inner.ui_wakeup.lock() {
            *guard = Some(wakeup);
        }
    }

    /// Pre-warms the target HLS segment (and adjacent boundary segment) in RAM while scrubbing.
    pub fn prefetch_seek_target(&self, preview_ms: u64) {
        let session = self
            .inner
            .state
            .lock()
            .ok()
            .and_then(|st| st.active_session.clone());
        if let Some(sess) = session {
            prefetch_hls_seek_target(self.inner.sc.clone(), &self.inner.rt, sess, preview_ms);
        }
    }

    /// Replaces the queue with `track` and transitions smoothly into it once ready.
    pub fn play_track_now(&self, track: Track) {
        if let Ok(mut st) = self.inner.state.lock() {
            st.snapshot.queue = vec![track.clone()];
            st.snapshot.queue_index = Some(0);
        }
        self.start_track_playback(track, 0, TransitionKind::ManualSwitch);
    }

    /// Plays the track at `index` in the current queue; promotes armed or in-flight arming Deck B without restarting.
    pub fn play_queue_index(&self, index: usize) {
        if try_trigger_prefetched_transition(&self.inner, index, false, None) {
            return;
        }

        if let Some(claimed) = self.try_claim_arming_prefetch(index) {
            let inner = Arc::clone(&self.inner);
            self.inner.rt.spawn(async move {
                loop {
                    let notified = claimed.ready_notify.notified();
                    tokio::pin!(notified);
                    notified.as_mut().enable();

                    enum ArmingOutcome {
                        Ready,
                        Wait,
                        Fallback,
                    }

                    let outcome = {
                        let Ok(guard) = claimed.pf_arc.lock() else {
                            return;
                        };
                        match &guard.stage {
                            PrefetchStage::Armed { voice: Some(_), .. } => ArmingOutcome::Ready,
                            PrefetchStage::Arming { .. } => ArmingOutcome::Wait,
                            _ => ArmingOutcome::Fallback,
                        }
                    };

                    match outcome {
                        ArmingOutcome::Ready => {
                            if try_trigger_prefetched_transition(
                                &inner,
                                index,
                                false,
                                Some(claimed.new_gen),
                            ) {
                                return;
                            }
                            break;
                        }
                        ArmingOutcome::Fallback => break,
                        ArmingOutcome::Wait => {
                            tokio::select! {
                                _ = claimed.cancel.cancelled() => return,
                                _ = notified => {}
                            }
                        }
                    }
                }

                if claimed.cancel.is_cancelled() {
                    return;
                }
                let engine = AudioEngine {
                    inner: Arc::clone(&inner),
                };
                engine
                    .run_track_load_task(
                        claimed.track,
                        0,
                        TransitionKind::ManualSwitch,
                        claimed.is_rapid_skip,
                        claimed.new_gen,
                        claimed.cancel,
                    )
                    .await;
            });
            return;
        }

        let track = {
            let Ok(mut st) = self.inner.state.lock() else {
                return;
            };
            let Some(t) = st.snapshot.queue.get(index).cloned() else {
                return;
            };
            st.snapshot.queue_index = Some(index);
            t
        };
        self.start_track_playback(track, 0, TransitionKind::ManualSwitch);
    }

    fn try_claim_arming_prefetch(&self, index: usize) -> Option<ClaimedArmingPrefetch> {
        let Ok(mut st) = self.inner.state.lock() else {
            return None;
        };
        let target_track = st.snapshot.queue.get(index)?.clone();
        let pf_arc = st.prefetched_next.as_ref().map(Arc::clone)?;

        let ready_notify = {
            let Ok(guard) = pf_arc.lock() else {
                return None;
            };
            if guard.queue_index != index || guard.track.id != target_track.id {
                return None;
            }
            match &guard.stage {
                PrefetchStage::Arming { ready_notify } => Arc::clone(ready_notify),
                _ => return None,
            }
        };

        if let Some(prev_pending) = st.pending_load.take() {
            prev_pending.cancel.cancel();
        }
        let now = Instant::now();
        let is_rapid_skip = st
            .last_switch_at
            .is_some_and(|t| now.saturating_duration_since(t) < RAPID_SKIP_WINDOW);
        st.last_switch_at = Some(now);

        let new_gen = st.next_generation_id();
        let cancel = CancellationToken::new();
        st.pending_load = Some(PendingLoad {
            generation_id: new_gen,
            cancel: cancel.clone(),
        });
        st.transition_gate = TransitionGate::PreparingIncoming {
            generation_id: new_gen,
            target_track_id: target_track.id,
        };
        st.outro_silence_started_at = None;
        st.desired_paused = false;
        st.snapshot.active_track = Some(target_track.clone());
        st.snapshot.queue_index = Some(index);
        st.snapshot.duration_ms = target_track.duration_ms;
        st.snapshot.position_ms = 0;
        st.snapshot.is_playing = true;
        st.snapshot.is_buffering = true;
        st.snapshot.generation_id = new_gen;
        st.snapshot.last_error = None;

        Some(ClaimedArmingPrefetch {
            track: target_track,
            new_gen,
            cancel,
            ready_notify,
            pf_arc,
            is_rapid_skip,
        })
    }

    /// Replaces the queue with `tracks` and starts playing at `start_index`, reusing the active
    /// queue (and armed Deck B) when the track ID list is unchanged.
    pub fn set_queue_and_play(&self, tracks: Vec<Track>, start_index: usize) {
        if tracks.is_empty() {
            self.clear_queue();
            return;
        }
        let clamped_idx = start_index.min(tracks.len() - 1);
        let same_queue = self.inner.state.lock().is_ok_and(|st| {
            st.snapshot.queue.len() == tracks.len()
                && st
                    .snapshot
                    .queue
                    .iter()
                    .zip(tracks.iter())
                    .all(|(a, b)| a.id == b.id)
        });
        if same_queue {
            self.play_queue_index(clamped_idx);
            return;
        }

        let track = tracks[clamped_idx].clone();
        if let Ok(mut st) = self.inner.state.lock() {
            st.snapshot.queue = tracks;
            st.snapshot.queue_index = Some(clamped_idx);
        }
        self.start_track_playback(track, 0, TransitionKind::ManualSwitch);
    }

    /// Appends `track` to the end of the playback queue and arms Deck B if it is now next up.
    pub fn enqueue(&self, track: Track) {
        if let Ok(mut st) = self.inner.state.lock() {
            st.snapshot.queue.push(track);
        }
        maybe_schedule_prefetch(&self.inner);
    }

    /// Removes the track at `index` from the queue, keeping `queue_index` valid and re-syncing Deck B prefetch.
    pub fn remove_from_queue(&self, index: usize) {
        {
            let Ok(mut st) = self.inner.state.lock() else {
                return;
            };
            if index >= st.snapshot.queue.len() {
                return;
            }
            st.snapshot.queue.remove(index);
            if let Some(cur) = st.snapshot.queue_index {
                if st.snapshot.queue.is_empty() {
                    st.snapshot.queue_index = None;
                } else if index < cur {
                    st.snapshot.queue_index = Some(cur - 1);
                } else if index == cur {
                    st.snapshot.queue_index = Some(cur.min(st.snapshot.queue.len() - 1));
                }
            }
            st.cancel_prefetch();
        }
        maybe_schedule_prefetch(&self.inner);
    }

    /// Clears the playback queue and cancels any pending next-track prefetch.
    pub fn clear_queue(&self) {
        if let Ok(mut st) = self.inner.state.lock() {
            st.snapshot.queue.clear();
            st.snapshot.queue_index = None;
            st.cancel_prefetch();
        }
    }

    /// Skips to the next track in the queue with an equal-power fade-out/fade-in transition.
    pub fn next(&self) {
        let next_idx = {
            let Ok(st) = self.inner.state.lock() else {
                return;
            };
            match st.snapshot.queue_index {
                Some(idx) if idx + 1 < st.snapshot.queue.len() => Some(idx + 1),
                _ => None,
            }
        };
        if let Some(idx) = next_idx {
            self.play_queue_index(idx);
        }
    }

    /// Restarts the current track if past 3 seconds, or skips to the previous track in the queue.
    pub fn prev(&self) {
        let action = {
            let Ok(st) = self.inner.state.lock() else {
                return;
            };
            let pos = if self.inner.telemetry.active_generation.load(Ordering::Relaxed)
                == st.snapshot.generation_id
            {
                self.inner.telemetry.position_ms.load(Ordering::Relaxed)
            } else {
                st.snapshot.position_ms
            };
            if pos > 3000 {
                Some(Ok(0u64))
            } else if let Some(idx) = st.snapshot.queue_index {
                if idx > 0 {
                    Some(Err(idx - 1))
                } else if st.snapshot.active_track.is_some() {
                    Some(Ok(0u64))
                } else {
                    None
                }
            } else if st.snapshot.active_track.is_some() {
                Some(Ok(0u64))
            } else {
                None
            }
        };

        match action {
            Some(Ok(pos_ms)) => self.seek(pos_ms),
            Some(Err(prev_idx)) => self.play_queue_index(prev_idx),
            None => {}
        }
    }

    /// Toggles pause/resume with a ~200ms pause / ~160ms resume smooth cosine fade.
    pub fn toggle_pause(&self) {
        let new_paused = {
            let Ok(mut st) = self.inner.state.lock() else {
                return;
            };
            if st.snapshot.active_track.is_none() {
                return;
            }
            st.desired_paused = !st.desired_paused;
            st.snapshot.is_playing = !st.desired_paused;
            st.desired_paused
        };
        send_mixer_cmd(&self.inner.cmd_tx, MixerCmd::SetPaused(new_paused));
    }

    /// Explicitly pauses (`true`) or resumes (`false`) playback with a smooth cosine fade.
    pub fn set_paused(&self, paused: bool) {
        let should_send = {
            let Ok(mut st) = self.inner.state.lock() else {
                return;
            };
            if st.snapshot.active_track.is_none() || st.desired_paused == paused {
                return;
            }
            st.desired_paused = paused;
            st.snapshot.is_playing = !paused;
            true
        };
        if should_send {
            send_mixer_cmd(&self.inner.cmd_tx, MixerCmd::SetPaused(paused));
        }
    }

    /// Seeks the active track to `target_ms` using the cached stream/segment session and a ~100ms crossfade.
    pub fn seek(&self, target_ms: u64) {
        let track_and_clamped = {
            let Ok(st) = self.inner.state.lock() else {
                return;
            };
            st.snapshot.active_track.clone().map(|t| {
                let clamped = if t.duration_ms > 0 {
                    target_ms.min(t.duration_ms)
                } else {
                    target_ms
                };
                (t, clamped)
            })
        };

        if let Some((track, clamped_ms)) = track_and_clamped {
            self.start_track_playback(track, clamped_ms, TransitionKind::Seek);
        }
    }

    /// Sets and persists the automatic crossfade duration in milliseconds.
    pub fn set_crossfade_ms(&self, ms: u32) {
        let clamped = ms.min(MAX_CROSSFADE_MS);
        if let Ok(mut st) = self.inner.state.lock() {
            st.snapshot.crossfade_ms = clamped;
        }
        if let Ok(db) = self.inner.db.lock() {
            if let Err(err) = db.set_crossfade_ms(clamped) {
                warn!("failed to persist crossfade_ms={clamped}: {err}");
            }
        }
    }

    /// Sets and persists master playback volume `[0.0, 1.0]`.
    pub fn set_volume(&self, vol: f32) {
        let clamped = vol.clamp(0.0, 1.0);
        if let Ok(mut st) = self.inner.state.lock() {
            st.snapshot.volume = clamped;
        }
        send_mixer_cmd(&self.inner.cmd_tx, MixerCmd::SetVolume(clamped));
        if let Ok(db) = self.inner.db.lock() {
            if let Err(err) = db.set_volume(clamped) {
                warn!("failed to persist volume={clamped}: {err}");
            }
        }
    }

    /// Returns a fresh snapshot of the current playback and queue state.
    pub fn snapshot(&self) -> AudioState {
        let (snap, mem_checkpoint) = {
            let Ok(mut st) = self.inner.state.lock() else {
                return AudioState {
                    is_playing: false,
                    is_buffering: false,
                    is_crossfading: false,
                    next_ready: false,
                    position_ms: 0,
                    duration_ms: 0,
                    active_track: None,
                    queue: Vec::new(),
                    queue_index: None,
                    crossfade_ms: DEFAULT_CROSSFADE_MS,
                    volume: 1.0,
                    generation_id: 0,
                    confirmed_generation_id: 0,
                    active_voices: 0,
                    last_error: Some("audio state lock poisoned".to_string()),
                };
            };
            let mem_cp = sync_state_from_telemetry(&self.inner, &mut st);
            (st.snapshot.clone(), mem_cp)
        };
        if let Some((gen_id, voices)) = mem_checkpoint {
            log_playback_memory_checkpoint(gen_id, voices);
        }
        snap
    }

    fn start_track_playback(&self, track: Track, seek_ms: u64, kind: TransitionKind) {
        let is_seek = kind == TransitionKind::Seek;
        let preserve_paused_state = is_seek || kind == TransitionKind::AutoAdvance;

        let (new_gen, cancel, is_rapid_skip) = {
            let Ok(mut st) = self.inner.state.lock() else {
                return;
            };
            let _ = sync_state_from_telemetry(&self.inner, &mut st);
            let new_gen = st.next_generation_id();

            // Keep armed Deck B alive across intra-track seeks; cancel immediately on track switches.
            if !is_seek {
                st.cancel_prefetch();
            }

            if let Some(prev_pending) = st.pending_load.take() {
                prev_pending.cancel.cancel();
            }

            if st
                .active_session
                .as_ref()
                .is_some_and(|sess| sess.track_id != track.id)
            {
                st.active_session = None;
            }

            let is_rapid_skip = if !is_seek {
                let now = Instant::now();
                let rapid = st
                    .last_switch_at
                    .is_some_and(|t| now.saturating_duration_since(t) < RAPID_SKIP_WINDOW);
                st.last_switch_at = Some(now);
                rapid
            } else {
                false
            };

            // Zero-Gap Transition Gate: Deck A remains at 100% gain while Deck B buffers!
            st.transition_gate = TransitionGate::PreparingIncoming {
                generation_id: new_gen,
                target_track_id: track.id,
            };
            st.outro_silence_started_at = None;

            let cancel = CancellationToken::new();
            st.pending_load = Some(PendingLoad {
                generation_id: new_gen,
                cancel: cancel.clone(),
            });

            if !preserve_paused_state {
                st.desired_paused = false;
            }
            st.snapshot.active_track = Some(track.clone());
            st.snapshot.duration_ms = track.duration_ms;
            st.snapshot.position_ms = seek_ms;
            st.snapshot.is_playing = !st.desired_paused;
            st.snapshot.is_buffering = true;
            st.snapshot.generation_id = new_gen;
            st.snapshot.last_error = None;

            (new_gen, cancel, is_rapid_skip)
        };

        if new_gen == 5 {
            let mem = read_process_memory_mb();
            info!(
                "Memory snapshot at Gen 5 (rapid skip check): PrivateWS={:.1} MB, WS={:.1} MB, Commit={:.1} MB",
                mem.private_working_set_mb, mem.working_set_mb, mem.private_commit_mb
            );
        }

        let engine = self.clone();
        self.inner.rt.spawn(async move {
            engine
                .run_track_load_task(track, seek_ms, kind, is_rapid_skip, new_gen, cancel)
                .await;
        });
    }

    async fn run_track_load_task(
        &self,
        track: Track,
        seek_ms: u64,
        kind: TransitionKind,
        is_rapid_skip: bool,
        new_gen: u64,
        cancel: CancellationToken,
    ) {
        let is_seek = kind == TransitionKind::Seek;
        let preserve_paused_state = is_seek || kind == TransitionKind::AutoAdvance;
        let record_history = !is_seek;
        let cached_session = self.inner.state.lock().ok().and_then(|st| {
            st.active_session
                .as_ref()
                .filter(|sess| sess.track_id == track.id)
                .cloned()
        });

        let (session, decoded) = match start_track_decoder_with_options(
            self.inner.sc.clone(),
            &self.inner.rt,
            &track,
            new_gen,
            seek_ms,
            self.inner.sample_rate,
            cached_session,
            crate::audio::decoder::MAX_COMPRESSED_BUFFER_BYTES,
            is_seek,
            cancel.clone(),
        )
        .await
        {
            Ok(pair) => pair,
            Err(err_msg) => {
                if !cancel.is_cancelled() {
                    let prev_active = {
                        let Ok(mut st) = self.inner.state.lock() else {
                            return;
                        };
                        if st.snapshot.generation_id == new_gen {
                            st.pending_load = None;
                            st.transition_gate = TransitionGate::Idle;
                            st.snapshot.is_buffering = false;
                            st.snapshot.is_playing = false;
                            st.snapshot.last_error = Some(err_msg);
                            st.active_load.take()
                        } else {
                            None
                        }
                    };
                    if let Some(prev) = prev_active {
                        send_mixer_cmd(
                            &self.inner.cmd_tx,
                            MixerCmd::StopAll {
                                fade_out_ms: PAUSE_FADE_OUT_MS,
                            },
                        );
                        let delay = u64::from(PAUSE_FADE_OUT_MS) + 100;
                        self.inner.rt.spawn(async move {
                            tokio::time::sleep(Duration::from_millis(delay)).await;
                            prev.cancel.cancel();
                        });
                    }
                    notify_ui(&self.inner);
                }
                return;
            }
        };

        let mut voice = Box::new(Voice::new(
            new_gen,
            decoded.pcm_rx,
            decoded.eof,
            decoded.start_offset_frames,
            track.duration_ms,
        ));

        if !is_seek && seek_ms == 0 {
            prepare_incoming_voice_post_silence(
                &mut voice,
                self.inner.sample_rate,
                40,
                1200,
                &cancel,
            )
            .await;
            if cancel.is_cancelled() {
                return;
            }
            voice.prescan_incoming_loudness(self.inner.sample_rate);
        }

        let trimmed_pos_ms =
            (voice.start_offset_frames * 1000) / u64::from(self.inner.sample_rate.max(1));

        let (prev_active, unpause_mixer, params) = {
            let Ok(mut st) = self.inner.state.lock() else {
                cancel.cancel();
                return;
            };
            if cancel.is_cancelled() || st.snapshot.generation_id != new_gen {
                cancel.cancel();
                return;
            }
            if st
                .pending_load
                .as_ref()
                .is_some_and(|p| p.generation_id == new_gen)
            {
                st.pending_load = None;
            }
            st.transition_gate = TransitionGate::Idle;
            st.active_session = Some(session);
            let prev = st.active_load.replace(ActiveMixerLoad {
                generation_id: new_gen,
                cancel: cancel.clone(),
                has_audio: Arc::clone(&decoded.has_audio),
                error: Arc::clone(&decoded.error),
            });
            if !is_seek {
                st.snapshot.position_ms = trimmed_pos_ms;
            }
            st.snapshot.is_buffering = false;
            let params =
                compute_automix_params(kind, is_rapid_skip, st.snapshot.crossfade_ms);
            (prev, !st.desired_paused, params)
        };

        send_mixer_cmd(
            &self.inner.cmd_tx,
            MixerCmd::AutoMixTo {
                voice,
                crossfade_ms: params.crossfade_ms,
                bass_swap: params.bass_swap,
                ambient_wet_gain: params.ambient_wet_gain,
                loudness_match: params.loudness_match,
            },
        );
        if unpause_mixer && !preserve_paused_state {
            send_mixer_cmd(&self.inner.cmd_tx, MixerCmd::SetPaused(false));
        }

        if let Some(prev) = prev_active {
            let delay = if is_seek {
                SEEK_CANCEL_DELAY_MS
            } else {
                u64::from(params.crossfade_ms) + 150
            };
            self.inner.rt.spawn(async move {
                tokio::time::sleep(Duration::from_millis(delay)).await;
                prev.cancel.cancel();
            });
        }

        notify_ui(&self.inner);

        if record_history {
            record_play_async(Arc::clone(&self.inner), track);
        }
        if !is_seek {
            maybe_schedule_prefetch(&self.inner);
        }
    }
}

fn notify_ui(inner: &EngineInner) {
    let cb = inner
        .ui_wakeup
        .lock()
        .ok()
        .and_then(|guard| guard.as_ref().cloned());
    if let Some(wakeup) = cb {
        wakeup();
    }
}

fn log_playback_memory_checkpoint(tel_gen: u64, active_voices: usize) {
    let mem = read_process_memory_mb();
    info!(
        "[RAM Checkpoint D] Active playback (gen={}, voices={}): PrivateWS={:.1} MB, WS={:.1} MB, Commit={:.1} MB",
        tel_gen, active_voices, mem.private_working_set_mb, mem.working_set_mb, mem.private_commit_mb
    );
}

fn record_play_async(inner: Arc<EngineInner>, track: Track) {
    let inner_bg = Arc::clone(&inner);
    inner.rt.spawn_blocking(move || {
        if let Ok(db) = inner_bg.db.lock() {
            if let Err(err) = db.record_play(&track) {
                warn!("failed to record play history: {err}");
            }
        }
    });
}

fn send_mixer_cmd(cmd_tx: &Mutex<HeapProd<MixerCmd>>, cmd: MixerCmd) {
    if let Ok(mut tx) = cmd_tx.lock() {
        if tx.try_push(cmd).is_err() {
            warn!("mixer command queue full; dropping command");
        }
    }
}

#[must_use]
fn sync_state_from_telemetry(
    inner: &EngineInner,
    st: &mut EngineMutableState,
) -> Option<(u64, usize)> {
    let mut should_notify_ui = false;
    let mut mem_checkpoint = None;

    if let Ok(mut err_guard) = inner.audio_thread_error.lock() {
        if let Some(err_msg) = err_guard.take() {
            st.snapshot.last_error = Some(err_msg);
            should_notify_ui = true;
        }
    }

    if let Some(ref load) = st.active_load {
        if load.generation_id == st.snapshot.generation_id {
            if load.has_audio.load(Ordering::Acquire) && st.pending_load.is_none() {
                if st.snapshot.is_buffering {
                    should_notify_ui = true;
                }
                st.snapshot.is_buffering = false;
            }
            if let Ok(mut err_guard) = load.error.lock() {
                if let Some(err_msg) = err_guard.take() {
                    st.snapshot.last_error = Some(err_msg);
                    st.snapshot.is_buffering = false;
                    if inner.telemetry.active_voice_count.load(Ordering::Relaxed) == 0 {
                        st.snapshot.is_playing = false;
                    }
                    should_notify_ui = true;
                }
            }
        }
    }

    let active_voices = inner.telemetry.active_voice_count.load(Ordering::Relaxed);
    let tel_gen = inner.telemetry.active_generation.load(Ordering::Relaxed);
    let tel_pos = inner.telemetry.position_ms.load(Ordering::Relaxed);
    let tel_paused = inner.telemetry.is_master_paused.load(Ordering::Relaxed);
    let tel_crossfading = inner.telemetry.is_crossfading.load(Ordering::Relaxed);

    st.snapshot.active_voices = active_voices;
    st.snapshot.is_crossfading = tel_crossfading;
    if tel_gen > 0 {
        if st.snapshot.confirmed_generation_id != tel_gen {
            should_notify_ui = true;
        }
        st.snapshot.confirmed_generation_id = tel_gen;
    }
    st.snapshot.next_ready = st.prefetched_next.as_ref().is_some_and(|pf| {
        pf.lock()
            .is_ok_and(|g| matches!(g.stage, PrefetchStage::Armed { voice: Some(_), .. }))
    });

    if tel_gen == st.snapshot.generation_id && active_voices > 0 {
        st.snapshot.position_ms = tel_pos;
        st.snapshot.is_playing = !tel_paused && !st.desired_paused;
        if st.snapshot.is_playing
            && !st.snapshot.is_buffering
            && st.logged_playback_mem_gen != tel_gen
        {
            st.logged_playback_mem_gen = tel_gen;
            mem_checkpoint = Some((tel_gen, active_voices));
        }
    } else if active_voices == 0 && !st.snapshot.is_buffering && st.pending_load.is_none() {
        let should_release = st.active_load.as_ref().is_some_and(|load| {
            load.generation_id == st.snapshot.generation_id
                && (tel_gen == st.snapshot.generation_id || st.snapshot.last_error.is_some())
        });
        if should_release {
            if let Some(done_load) = st.active_load.take() {
                done_load.cancel.cancel();
            }
            should_notify_ui = true;
        }
    }

    if should_notify_ui {
        notify_ui(inner);
    }
    mem_checkpoint
}

fn spawn_monitor_loop(inner: Arc<EngineInner>, rt: &tokio::runtime::Handle) {
    let cancel = inner.monitor_cancel.clone();
    rt.spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_millis(50));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

        loop {
            tokio::select! {
                _ = cancel.cancelled() => break,
                _ = interval.tick() => {}
            }
            monitor_tick(&inner);
        }
    });
}

/// Trims leading `< -45 dBFS` near-silence frames with 2 ms RMS hysteresis + zero-crossing snap
/// (capped at `MAX_LEADING_SILENCE_TRIM_MS = 2.5s`) as PCM arrives from the decoder thread.
async fn prepare_incoming_voice_post_silence(
    voice: &mut Voice,
    sample_rate: u32,
    min_post_silence_ms: u32,
    max_wait_ms: u64,
    cancel: &CancellationToken,
) {
    let rate = sample_rate.max(1);
    let max_trim_frames = (u64::from(MAX_LEADING_SILENCE_TRIM_MS) * u64::from(rate)) / 1000;
    let min_post_samples =
        (((u64::from(min_post_silence_ms) * u64::from(rate)) / 1000).max(32) as usize) * 2;
    let step_ms = 10u64;
    let max_steps = (max_wait_ms / step_ms).max(1);

    let mut trimmed_total = 0u64;
    let mut silence_done = false;

    for _ in 0..=max_steps {
        if cancel.is_cancelled() {
            return;
        }
        if !silence_done {
            let rem = max_trim_frames.saturating_sub(trimmed_total);
            let (trimmed_now, hit_audio_or_cap) =
                voice.trim_buffered_leading_silence(rate, rem);
            trimmed_total += trimmed_now;
            if hit_audio_or_cap || trimmed_total >= max_trim_frames {
                silence_done = true;
            }
        }

        let eof_reached = voice.eof.load(Ordering::Acquire);
        if eof_reached && !silence_done {
            let rem = max_trim_frames.saturating_sub(trimmed_total);
            let _ = voice.trim_buffered_leading_silence(rate, rem);
            silence_done = true;
        }

        if silence_done && (voice.pcm_rx.occupied_len() >= min_post_samples || eof_reached) {
            break;
        }

        tokio::time::sleep(Duration::from_millis(step_ms)).await;
    }
}

/// Ensures Deck B (`prefetched_next`) is prefetching and arming the next track in `queue`
/// whenever Deck A (`active_load`) is playing and no foreground load is pending.
fn maybe_schedule_prefetch(inner: &Arc<EngineInner>) {
    let to_spawn = {
        let Ok(mut st) = inner.state.lock() else {
            return;
        };
        if st.active_load.is_none() || st.pending_load.is_some() {
            return;
        }
        let next_entry = st
            .snapshot
            .queue_index
            .and_then(|idx| st.snapshot.queue.get(idx + 1).cloned().map(|t| (idx + 1, t)));

        let Some((next_idx, next_track)) = next_entry else {
            if st.prefetched_next.is_some() {
                st.cancel_prefetch();
            }
            return;
        };

        let already_matching = st.prefetched_next.as_ref().is_some_and(|pf| {
            pf.lock().is_ok_and(|g| {
                if g.queue_index != next_idx || g.track.id != next_track.id {
                    return false;
                }
                match g.stage {
                    PrefetchStage::Arming { .. } | PrefetchStage::Armed { .. } => true,
                    PrefetchStage::Failed { failed_at } => {
                        failed_at.elapsed() < PREFETCH_RETRY_BACKOFF
                    }
                    PrefetchStage::Cancelled => false,
                }
            })
        });

        if already_matching {
            st.snapshot.next_ready = st.prefetched_next.as_ref().is_some_and(|pf| {
                pf.lock()
                    .is_ok_and(|g| matches!(g.stage, PrefetchStage::Armed { voice: Some(_), .. }))
            });
            return;
        }

        st.cancel_prefetch();
        let cancel = CancellationToken::new();
        let ready_notify = Arc::new(Notify::new());
        let pf = Arc::new(Mutex::new(PrefetchedDeck {
            track: next_track.clone(),
            queue_index: next_idx,
            cancel: cancel.clone(),
            stage: PrefetchStage::Arming {
                ready_notify: Arc::clone(&ready_notify),
            },
        }));
        st.prefetched_next = Some(Arc::clone(&pf));
        (pf, next_track, cancel, ready_notify)
    };

    let (pf, track, cancel, ready_notify) = to_spawn;
    let inner_bg = Arc::clone(inner);
    inner.rt.spawn(async move {
        let verified = start_track_decoder_with_fallback_bounded(
            inner_bg.sc.clone(),
            &inner_bg.rt,
            &track,
            0,
            0,
            inner_bg.sample_rate,
            None,
            PREFETCH_COMPRESSED_BUFFER_BYTES,
            cancel.clone(),
        )
        .await;

        if cancel.is_cancelled() {
            ready_notify.notify_waiters();
            return;
        }

        match verified {
            Ok((session, decoded)) => {
                let mut voice = Box::new(Voice::new(
                    0,
                    decoded.pcm_rx,
                    decoded.eof,
                    decoded.start_offset_frames,
                    track.duration_ms,
                ));

                // Trim leading < -45 dBFS silence (up to 2.5s) and pre-roll >= 800ms for RMS pre-scan
                // into Deck B's 4-second ring buffer.
                prepare_incoming_voice_post_silence(
                    &mut voice,
                    inner_bg.sample_rate,
                    800,
                    1200,
                    &cancel,
                )
                .await;

                if cancel.is_cancelled() {
                    ready_notify.notify_waiters();
                    return;
                }
                voice.prescan_incoming_loudness(inner_bg.sample_rate);

                // Always acquire `inner_bg.state` BEFORE `pf` to preserve global lock order.
                let mut armed_ok = false;
                if let Ok(mut st) = inner_bg.state.lock() {
                    let still_current = st
                        .prefetched_next
                        .as_ref()
                        .is_some_and(|cur| Arc::ptr_eq(cur, &pf));
                    if !still_current || cancel.is_cancelled() {
                        cancel.cancel();
                        ready_notify.notify_waiters();
                        return;
                    }
                    if let Ok(mut guard) = pf.lock() {
                        guard.stage = PrefetchStage::Armed {
                            session,
                            voice: Some(voice),
                            has_audio: decoded.has_audio,
                            error: decoded.error,
                        };
                        st.snapshot.next_ready = true;
                        armed_ok = true;
                    }
                }
                ready_notify.notify_waiters();
                if armed_ok {
                    notify_ui(&inner_bg);
                }
            }
            Err(_) => {
                if let Ok(st) = inner_bg.state.lock() {
                    if st
                        .prefetched_next
                        .as_ref()
                        .is_some_and(|cur| Arc::ptr_eq(cur, &pf))
                    {
                        if let Ok(mut guard) = pf.lock() {
                            guard.stage = PrefetchStage::Failed {
                                failed_at: Instant::now(),
                            };
                        }
                    }
                }
                ready_notify.notify_waiters();
            }
        }
    });
}

/// Immediately promotes armed Deck B (`prefetched_next`) into active simultaneous dual-deck
/// transition at 0ms latency if `prefetched_next` matches `target_idx` in `queue`.
fn try_trigger_prefetched_transition(
    inner: &Arc<EngineInner>,
    target_idx: usize,
    is_auto_advance: bool,
    claimed_gen: Option<u64>,
) -> bool {
    struct ArmedHandoff {
        track: Track,
        voice: Box<Voice>,
        params: AutoMixParams,
        unpause_mixer: bool,
        prev_cancel: Option<CancellationToken>,
    }

    let handoff = {
        let Ok(mut st) = inner.state.lock() else {
            return false;
        };
        if let Some(expected_gen) = claimed_gen {
            if st.snapshot.generation_id != expected_gen {
                return false;
            }
        }
        let Some(target_track) = st.snapshot.queue.get(target_idx).cloned() else {
            return false;
        };

        let extracted = st.prefetched_next.as_ref().and_then(|pf_arc| {
            let Ok(mut guard) = pf_arc.lock() else {
                return None;
            };
            if guard.queue_index != target_idx || guard.track.id != target_track.id {
                return None;
            }
            let pf_cancel = guard.cancel.clone();
            match &mut guard.stage {
                PrefetchStage::Armed {
                    session,
                    voice,
                    has_audio,
                    error,
                } => voice.take().map(|v| {
                    (
                        Arc::clone(session),
                        v,
                        Arc::clone(has_audio),
                        Arc::clone(error),
                        pf_cancel,
                    )
                }),
                _ => None,
            }
        });

        let Some((session, mut voice, has_audio, error, pf_cancel)) = extracted else {
            return false;
        };

        st.prefetched_next = None;
        st.snapshot.next_ready = false;

        if let Some(pending) = st.pending_load.take() {
            pending.cancel.cancel();
        }
        st.transition_gate = TransitionGate::Idle;
        st.outro_silence_started_at = None;

        let is_rapid_skip = if !is_auto_advance {
            if claimed_gen.is_some() {
                false
            } else {
                let now = Instant::now();
                let rapid = st
                    .last_switch_at
                    .is_some_and(|t| now.saturating_duration_since(t) < RAPID_SKIP_WINDOW);
                st.last_switch_at = Some(now);
                rapid
            }
        } else {
            false
        };

        let new_gen = claimed_gen.unwrap_or_else(|| st.next_generation_id());
        voice.generation_id = new_gen;

        let prev_cancel = st.active_load.take().map(|l| l.cancel);
        st.active_session = Some(session);
        st.active_load = Some(ActiveMixerLoad {
            generation_id: new_gen,
            cancel: pf_cancel,
            has_audio,
            error,
        });

        if !is_auto_advance {
            st.desired_paused = false;
        }
        let kind = if is_auto_advance {
            TransitionKind::AutoAdvance
        } else {
            TransitionKind::ManualSwitch
        };
        let params = compute_automix_params(kind, is_rapid_skip, st.snapshot.crossfade_ms);
        let start_pos_ms =
            (voice.start_offset_frames * 1000) / u64::from(inner.sample_rate.max(1));

        st.snapshot.active_track = Some(target_track.clone());
        st.snapshot.queue_index = Some(target_idx);
        st.snapshot.duration_ms = target_track.duration_ms;
        st.snapshot.position_ms = start_pos_ms;
        st.snapshot.generation_id = new_gen;
        st.snapshot.is_buffering = false;
        st.snapshot.is_playing = !st.desired_paused;
        st.snapshot.last_error = None;

        ArmedHandoff {
            track: target_track,
            voice,
            params,
            unpause_mixer: !is_auto_advance && !st.desired_paused,
            prev_cancel,
        }
    };

    send_mixer_cmd(
        &inner.cmd_tx,
        MixerCmd::AutoMixTo {
            voice: handoff.voice,
            crossfade_ms: handoff.params.crossfade_ms,
            bass_swap: handoff.params.bass_swap,
            ambient_wet_gain: handoff.params.ambient_wet_gain,
            loudness_match: handoff.params.loudness_match,
        },
    );
    if handoff.unpause_mixer {
        send_mixer_cmd(&inner.cmd_tx, MixerCmd::SetPaused(false));
    }

    if let Some(prev_cancel) = handoff.prev_cancel {
        let delay = u64::from(handoff.params.crossfade_ms) + 180;
        inner.rt.spawn(async move {
            tokio::time::sleep(Duration::from_millis(delay)).await;
            prev_cancel.cancel();
        });
    }

    notify_ui(inner);
    record_play_async(Arc::clone(inner), handoff.track);
    maybe_schedule_prefetch(inner);
    true
}

fn monitor_tick(inner: &Arc<EngineInner>) {
    enum TickAction {
        None {
            notify: bool,
        },
        EnsurePrefetch,
        AutoAdvance {
            next_idx: usize,
            next_track: Track,
            active_voice_finished: bool,
        },
    }

    let (action, mem_checkpoint) = {
        let Ok(mut st) = inner.state.lock() else {
            return;
        };
        let mem_checkpoint = sync_state_from_telemetry(inner, &mut st);

        let act = if st.snapshot.active_track.is_none() || st.pending_load.is_some() {
            TickAction::None { notify: false }
        } else if st.desired_paused {
            st.outro_silence_started_at = None;
            if st.active_load.is_some() && st.prefetched_next.is_none() {
                TickAction::EnsurePrefetch
            } else {
                TickAction::None { notify: false }
            }
        } else {
            let active_voices = st.snapshot.active_voices;
            let tel_gen = inner.telemetry.active_generation.load(Ordering::Relaxed);
            let tel_eof = inner.telemetry.active_voice_eof.load(Ordering::Relaxed);
            let active_rms =
                f32::from_bits(inner.telemetry.active_voice_rms_bits.load(Ordering::Relaxed));
            let cur_gen = st.snapshot.generation_id;
            let duration_ms = st.snapshot.duration_ms;
            let pos_ms = st.snapshot.position_ms;
            let crossfade_ms = st.snapshot.crossfade_ms;
            let remaining_ms = duration_ms.saturating_sub(pos_ms);

            let next_entry = st
                .snapshot
                .queue_index
                .and_then(|idx| st.snapshot.queue.get(idx + 1).cloned().map(|t| (idx + 1, t)));

            let active_voice_finished = tel_gen == cur_gen
                && active_voices == 0
                && !st.snapshot.is_buffering
                && tel_eof;

            let crossfade_window_hit = duration_ms > 0
                && tel_gen == cur_gen
                && active_voices > 0
                && pos_ms > 0
                && remaining_ms <= u64::from(crossfade_ms);

            let near_eof = duration_ms > 0
                && tel_gen == cur_gen
                && active_voices > 0
                && pos_ms > 1_000
                && remaining_ms <= u64::from(crossfade_ms).saturating_add(12_000);
            let outro_silence_hit = if near_eof && active_rms < OUTRO_SILENCE_THRESHOLD_LINEAR {
                let started = st.outro_silence_started_at.get_or_insert_with(Instant::now);
                started.elapsed() >= OUTRO_SILENCE_HOLD
            } else {
                st.outro_silence_started_at = None;
                false
            };

            if let Some((next_idx, next_track)) = next_entry {
                if active_voice_finished || crossfade_window_hit || outro_silence_hit {
                    st.outro_silence_started_at = None;
                    TickAction::AutoAdvance {
                        next_idx,
                        next_track,
                        active_voice_finished,
                    }
                } else {
                    TickAction::EnsurePrefetch
                }
            } else {
                let notify = active_voice_finished && st.snapshot.is_playing;
                if notify {
                    st.snapshot.is_playing = false;
                    st.snapshot.is_crossfading = false;
                }
                TickAction::None { notify }
            }
        };
        (act, mem_checkpoint)
    };

    if let Some((gen_id, voices)) = mem_checkpoint {
        log_playback_memory_checkpoint(gen_id, voices);
    }

    match action {
        TickAction::None { notify } => {
            if notify {
                notify_ui(inner);
            }
        }
        TickAction::EnsurePrefetch => {
            maybe_schedule_prefetch(inner);
        }
        TickAction::AutoAdvance {
            next_idx,
            next_track,
            active_voice_finished,
        } => {
            if try_trigger_prefetched_transition(inner, next_idx, true, None) {
                return;
            }

            // If Deck B is currently mid-arming while Deck A still has audible frames left,
            // let background arming complete rather than cancelling and re-fetching.
            let is_still_arming = !active_voice_finished && {
                inner.state.lock().is_ok_and(|st| {
                    st.prefetched_next.as_ref().is_some_and(|pf| {
                        pf.lock().is_ok_and(|g| {
                            g.queue_index == next_idx
                                && g.track.id == next_track.id
                                && matches!(g.stage, PrefetchStage::Arming { .. })
                        })
                    })
                })
            };
            if is_still_arming {
                return;
            }

            if let Ok(mut st) = inner.state.lock() {
                st.snapshot.queue_index = Some(next_idx);
            }
            let engine = AudioEngine {
                inner: Arc::clone(inner),
            };
            engine.start_track_playback(next_track, 0, TransitionKind::AutoAdvance);
        }
    }
}

#[cfg(test)]
fn spawn_headless_audio_host_for_test(
    sample_rate: u32,
    cmd_rx: HeapCons<MixerCmd>,
    telemetry: Arc<MixerTelemetry>,
    initial_volume: f32,
) -> Option<mpsc::SyncSender<()>> {
    let (shutdown_tx, shutdown_rx) = mpsc::sync_channel::<()>(1);
    let block_frames = (sample_rate as usize / 100).max(64);

    let res = std::thread::Builder::new()
        .name("bong-test-audio".to_string())
        .stack_size(AUDIO_HOST_STACK_BYTES)
        .spawn(move || {
            let mut mixer = MultiVoiceMixer::new(sample_rate, cmd_rx, telemetry, initial_volume);
            let mut scratch = vec![0.0_f32; block_frames * 2];
            loop {
                match shutdown_rx.recv_timeout(Duration::from_millis(10)) {
                    Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        mixer.process(&mut scratch);
                    }
                }
            }
        });

    res.ok().map(|_| shutdown_tx)
}

fn spawn_persistent_audio_host(
    cmd_rx: HeapCons<MixerCmd>,
    telemetry: Arc<MixerTelemetry>,
    initial_volume: f32,
    audio_thread_error: Arc<Mutex<Option<String>>>,
) -> (u32, Option<String>, Option<mpsc::SyncSender<()>>) {
    let (init_tx, init_rx) = mpsc::sync_channel::<Result<u32, String>>(1);
    let (shutdown_tx, shutdown_rx) = mpsc::sync_channel::<()>(1);

    let spawn_res = std::thread::Builder::new()
        .name("bong-audio-host".to_string())
        .stack_size(AUDIO_HOST_STACK_BYTES)
        .spawn(move || {
            match open_output_stream(cmd_rx, telemetry, initial_volume, Arc::clone(&audio_thread_error)) {
                Ok((rate, stream)) => {
                    let _ = init_tx.send(Ok(rate));
                    let _ = shutdown_rx.recv();
                    drop(stream);
                }
                Err(err_msg) => {
                    error!("cpal output stream initialization failed: {err_msg}");
                    let _ = init_tx.send(Err(err_msg));
                }
            }
        });

    if let Err(err) = spawn_res {
        return (
            48_000,
            Some(format!("failed to spawn audio host thread: {err}")),
            None,
        );
    }

    match init_rx.recv() {
        Ok(Ok(rate)) => (rate, None, Some(shutdown_tx)),
        Ok(Err(err_msg)) => (48_000, Some(err_msg), None),
        Err(_) => (
            48_000,
            Some("audio host thread terminated during initialization".to_string()),
            None,
        ),
    }
}

fn open_output_stream(
    cmd_rx: HeapCons<MixerCmd>,
    telemetry: Arc<MixerTelemetry>,
    initial_volume: f32,
    audio_thread_error: Arc<Mutex<Option<String>>>,
) -> Result<(u32, cpal::Stream), String> {
    let host = cpal::default_host();
    let device = host
        .default_output_device()
        .ok_or_else(|| "no default audio output device found".to_string())?;

    let supported_config = device
        .default_output_config()
        .map_err(|e| format!("failed to query default output config: {e}"))?;

    let sample_format = supported_config.sample_format();
    let config: StreamConfig = supported_config.into();
    let sample_rate = config.sample_rate.0.max(1);
    let mixer = MultiVoiceMixer::new(sample_rate, cmd_rx, telemetry, initial_volume);

    let stream = match sample_format {
        SampleFormat::F32 => build_typed_stream::<f32>(&device, &config, mixer, audio_thread_error)?,
        SampleFormat::I16 => build_typed_stream::<i16>(&device, &config, mixer, audio_thread_error)?,
        SampleFormat::U16 => build_typed_stream::<u16>(&device, &config, mixer, audio_thread_error)?,
        other => {
            return Err(format!("unsupported audio output sample format: {other:?}"));
        }
    };

    stream
        .play()
        .map_err(|e| format!("failed to start audio output stream: {e}"))?;

    Ok((sample_rate, stream))
}

fn build_typed_stream<T>(
    device: &cpal::Device,
    config: &StreamConfig,
    mut mixer: MultiVoiceMixer,
    audio_thread_error: Arc<Mutex<Option<String>>>,
) -> Result<cpal::Stream, String>
where
    T: SizedSample + FromSample<f32>,
{
    let channels = usize::from(config.channels).max(1);
    let mut stereo_scratch = vec![0.0_f32; 4096 * 2];

    device
        .build_output_stream(
            config,
            move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
                let frames = data.len() / channels;
                let needed = frames * 2;
                if stereo_scratch.len() < needed {
                    stereo_scratch.resize(needed, 0.0_f32);
                }

                mixer.process(&mut stereo_scratch[..needed]);

                match channels {
                    2 => {
                        for (dst, src) in data
                            .as_chunks_mut::<2>()
                            .0
                            .iter_mut()
                            .zip(stereo_scratch[..needed].as_chunks::<2>().0)
                        {
                            dst[0] = T::from_sample(src[0]);
                            dst[1] = T::from_sample(src[1]);
                        }
                    }
                    1 => {
                        for (dst, src) in data
                            .iter_mut()
                            .zip(stereo_scratch[..needed].as_chunks::<2>().0)
                        {
                            *dst = T::from_sample((src[0] + src[1]) * 0.5);
                        }
                    }
                    ch => {
                        for (dst, src) in data
                            .chunks_exact_mut(ch)
                            .zip(stereo_scratch[..needed].as_chunks::<2>().0)
                        {
                            dst[0] = T::from_sample(src[0]);
                            dst[1] = T::from_sample(src[1]);
                            for extra in &mut dst[2..] {
                                *extra = T::EQUILIBRIUM;
                            }
                        }
                    }
                }
            },
            move |err| {
                if let Ok(mut guard) = audio_thread_error.lock() {
                    *guard = Some(format!("audio output stream error: {err}"));
                }
            },
            None,
        )
        .map_err(|e| format!("failed to build output stream: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use std::time::Instant;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use crate::models::{StreamProtocol, Transcoding};

    fn make_test_wav_48k(silent_frames: usize, tone_frames: usize, freq_hz: f64) -> Vec<u8> {
        let total_frames = silent_frames + tone_frames;
        let data_bytes = (total_frames * 4) as u32;
        let mut wav = Vec::with_capacity(44 + data_bytes as usize);
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + data_bytes).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
        wav.extend_from_slice(&2u16.to_le_bytes()); // stereo
        wav.extend_from_slice(&48_000u32.to_le_bytes());
        wav.extend_from_slice(&(48_000u32 * 4).to_le_bytes());
        wav.extend_from_slice(&4u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&data_bytes.to_le_bytes());

        for _ in 0..silent_frames {
            // ~ -60 dBFS leading near-silence (32 / 32768 ≈ 0.00097 < -45 dBFS)
            let quiet = 32i16.to_le_bytes();
            wav.extend_from_slice(&quiet);
            wav.extend_from_slice(&quiet);
        }
        for i in 0..tone_frames {
            let s = ((std::f64::consts::TAU * freq_hz * (i as f64)) / 48_000.0).sin();
            let pcm = ((s * 14_000.0) as i16).to_le_bytes();
            wav.extend_from_slice(&pcm);
            wav.extend_from_slice(&pcm);
        }
        wav
    }

    #[test]
    fn armed_prefetched_next_triggers_zero_latency_overlap_and_rapid_skip_5x_zero_leaks() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("test tokio runtime");

        rt.block_on(async {
            let listener = TcpListener::bind("127.0.0.1:0")
                .await
                .expect("bind local test server");
            let addr = listener.local_addr().expect("local addr");

            // Track 2 includes 350ms (16,800 frames) of < -45 dBFS leading silence to verify trim on Deck B!
            let normal_wav = Arc::new(make_test_wav_48k(0, 48_000 * 3, 330.0));
            let silent_intro_wav = Arc::new(make_test_wav_48k(16_800, 48_000 * 3, 550.0));
            let track2_api_hits = Arc::new(AtomicUsize::new(0));
            let srv_cancel = CancellationToken::new();

            let srv_cancel_bg = srv_cancel.clone();
            let normal_c = Arc::clone(&normal_wav);
            let intro_c = Arc::clone(&silent_intro_wav);
            let t2_hits_c = Arc::clone(&track2_api_hits);

            tokio::spawn(async move {
                loop {
                    let accepted = tokio::select! {
                        _ = srv_cancel_bg.cancelled() => break,
                        res = listener.accept() => res,
                    };
                    let Ok((mut sock, _)) = accepted else {
                        break;
                    };
                    let normal_c = Arc::clone(&normal_c);
                    let intro_c = Arc::clone(&intro_c);
                    let t2_hits_c = Arc::clone(&t2_hits_c);

                    tokio::spawn(async move {
                        let mut buf = [0u8; 2048];
                        while let Ok(n) = sock.read(&mut buf).await {
                            if n == 0 {
                                break;
                            }
                            let req_str = String::from_utf8_lossy(&buf[..n]);
                            let path = req_str
                                .lines()
                                .next()
                                .and_then(|l| l.split_whitespace().nth(1))
                                .unwrap_or("/");

                            if let Some(rest) = path.strip_prefix("/api/track_") {
                                let id_str = rest.split('?').next().unwrap_or("1");
                                if id_str == "2" {
                                    t2_hits_c.fetch_add(1, Ordering::SeqCst);
                                }
                                let body =
                                    format!(r#"{{"url":"http://{addr}/media/track_{id_str}.wav"}}"#);
                                let resp = format!(
                                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
                                    body.len(),
                                    body
                                );
                                let _ = sock.write_all(resp.as_bytes()).await;
                            } else if let Some(rest) = path.strip_prefix("/media/track_") {
                                let payload = if rest.starts_with("2.") {
                                    &intro_c
                                } else {
                                    &normal_c
                                };
                                let hdr = format!(
                                    "HTTP/1.1 200 OK\r\nContent-Type: audio/wav\r\nContent-Length: {}\r\n\r\n",
                                    payload.len()
                                );
                                let _ = sock.write_all(hdr.as_bytes()).await;
                                let _ = sock.write_all(payload).await;
                            } else {
                                let _ = sock
                                    .write_all(
                                        b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n",
                                    )
                                    .await;
                            }
                        }
                    });
                }
            });

            let db = Db::open_in_memory().expect("in-memory db");
            db.set_cached_client_id("ValidCachedClientIdToken1234567890")
                .expect("seed client_id");
            let sc = ScClient::new(db.clone()).expect("sc client");
            let engine =
                AudioEngine::new_headless_for_test(sc, db, tokio::runtime::Handle::current(), 48_000);
            engine.set_crossfade_ms(600);

            let tracks: Vec<Track> = (1..=7u64)
                .map(|id| Track {
                    id,
                    title: format!("Deck Track {id}"),
                    artist: "Bông DSP".into(),
                    duration_ms: 3_000,
                    artwork_url: None,
                    permalink_url: format!("https://soundcloud.com/bong/deck-{id}"),
                    transcodings: vec![Transcoding {
                        url: format!("http://{addr}/api/track_{id}"),
                        protocol: StreamProtocol::Progressive,
                        mime_type: "audio/wav".into(),
                        quality: "sq".into(),
                        snipped: false,
                    }],
                })
                .collect();

            // 1. Start Track 1 -> Deck B must automatically prefetch & arm Track 2 in background!
            engine.set_queue_and_play(tracks.clone(), 0);

            let mut armed = false;
            for _ in 0..80 {
                let snap = engine.snapshot();
                if snap.next_ready && snap.active_voices >= 1 && !snap.is_buffering {
                    armed = true;
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            assert!(armed, "Deck B (prefetched_next) failed to arm automatically in background");
            assert_eq!(
                track2_api_hits.load(Ordering::SeqCst),
                1,
                "Track 2 transcoding should be resolved once during background prefetch"
            );

            // 2. Press Next -> 0ms instant transition with zero extra network call & leading silence trimmed!
            let t0 = Instant::now();
            engine.next();
            let next_call_elapsed = t0.elapsed();
            let snap_after_next = engine.snapshot();

            assert!(
                next_call_elapsed < Duration::from_millis(20),
                "prefetched Next blocked caller for {next_call_elapsed:?}"
            );
            assert!(
                !snap_after_next.is_buffering,
                "armed Deck B handoff must enter at 0ms without buffering state"
            );
            assert_eq!(
                snap_after_next.active_track.as_ref().map(|t| t.id),
                Some(2)
            );
            assert_eq!(
                track2_api_hits.load(Ordering::SeqCst),
                1,
                "0ms Next must reuse armed Deck B with zero network wait"
            );
            assert!(
                snap_after_next.position_ms >= 330,
                "armed Deck B must trim 350ms leading < -45 dBFS silence, got position_ms={}",
                snap_after_next.position_ms
            );

            // Confirm simultaneous dual-deck overlap (2 active voices) on the real-time mixer
            tokio::time::sleep(Duration::from_millis(35)).await;
            let overlap_snap = engine.snapshot();
            assert!(
                overlap_snap.is_crossfading && overlap_snap.active_voices >= 2,
                "expected simultaneous Deck A + Deck B playback, got voices={}, crossfading={}",
                overlap_snap.active_voices,
                overlap_snap.is_crossfading
            );

            // 3. Queue mutation immediately drops/cancels stale `prefetched_next`
            for _ in 0..60 {
                if engine.snapshot().next_ready {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            assert!(engine.snapshot().next_ready, "Track 3 should arm after Track 2 starts");
            engine.remove_from_queue(2); // Remove Track 3 (index 2)
            assert!(
                !engine.snapshot().next_ready,
                "removing next track from queue must drop stale prefetched_next immediately"
            );

            // 4. Rapid-skip 5x stress across remaining tracks -> zero leaked voices or pending tasks
            for idx in 2..engine.snapshot().queue.len() {
                engine.play_queue_index(idx);
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
            engine.play_queue_index(0);
            tokio::time::sleep(Duration::from_millis(25)).await;
            engine.play_queue_index(1);

            // Allow crossfade tails to settle and final track to stabilize to 1 voice
            let mut settled_single_voice = false;
            for _ in 0..80 {
                let s = engine.snapshot();
                if !s.is_buffering && s.active_voices == 1 {
                    settled_single_voice = true;
                    break;
                }
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
            assert!(
                settled_single_voice,
                "rapid-skip 5x failed to settle cleanly to 1 active voice: {:?}",
                engine.snapshot().active_voices
            );

            // Stop all and verify 0 active voices and 0 retained active/pending/prefetch loads
            send_mixer_cmd(
                &engine.inner.cmd_tx,
                MixerCmd::StopAll { fade_out_ms: 20 },
            );
            engine.clear_queue();
            tokio::time::sleep(Duration::from_millis(80)).await;
            let final_snap = engine.snapshot();
            assert_eq!(final_snap.active_voices, 0);
            let st = engine.inner.state.lock().expect("state lock");
            assert!(st.pending_load.is_none(), "pending_load leaked");
            assert!(st.prefetched_next.is_none(), "prefetched_next leaked");

            srv_cancel.cancel();
        });
    }

    #[test]
    fn zero_gap_preparing_incoming_holds_deck_a_at_full_gain_until_deck_b_ready() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("test tokio runtime");

        rt.block_on(async {
            let listener = TcpListener::bind("127.0.0.1:0")
                .await
                .expect("bind local test server");
            let addr = listener.local_addr().expect("local addr");

            let wav = Arc::new(make_test_wav_48k(0, 48_000 * 3, 440.0));
            let gate_notify = Arc::new(tokio::sync::Notify::new());
            let gate_open = Arc::new(AtomicBool::new(false));
            let srv_cancel = CancellationToken::new();

            let srv_cancel_bg = srv_cancel.clone();
            let wav_c = Arc::clone(&wav);
            let gate_notify_c = Arc::clone(&gate_notify);
            let gate_open_c = Arc::clone(&gate_open);

            tokio::spawn(async move {
                loop {
                    let accepted = tokio::select! {
                        _ = srv_cancel_bg.cancelled() => break,
                        res = listener.accept() => res,
                    };
                    let Ok((mut sock, _)) = accepted else {
                        break;
                    };
                    let wav_c = Arc::clone(&wav_c);
                    let gate_notify_c = Arc::clone(&gate_notify_c);
                    let gate_open_c = Arc::clone(&gate_open_c);

                    tokio::spawn(async move {
                        let mut buf = [0u8; 2048];
                        while let Ok(n) = sock.read(&mut buf).await {
                            if n == 0 {
                                break;
                            }
                            let req_str = String::from_utf8_lossy(&buf[..n]);
                            let path = req_str
                                .lines()
                                .next()
                                .and_then(|l| l.split_whitespace().nth(1))
                                .unwrap_or("/");

                            if let Some(rest) = path.strip_prefix("/api/track_") {
                                let id_str = rest.split('?').next().unwrap_or("1");
                                if id_str == "2" {
                                    while !gate_open_c.load(Ordering::Acquire) {
                                        gate_notify_c.notified().await;
                                    }
                                }
                                let body =
                                    format!(r#"{{"url":"http://{addr}/media/track_{id_str}.wav"}}"#);
                                let resp = format!(
                                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
                                    body.len(),
                                    body
                                );
                                let _ = sock.write_all(resp.as_bytes()).await;
                            } else if path.starts_with("/media/track_") {
                                let hdr = format!(
                                    "HTTP/1.1 200 OK\r\nContent-Type: audio/wav\r\nContent-Length: {}\r\n\r\n",
                                    wav_c.len()
                                );
                                let _ = sock.write_all(hdr.as_bytes()).await;
                                let _ = sock.write_all(&wav_c).await;
                            } else {
                                let _ = sock
                                    .write_all(
                                        b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n",
                                    )
                                    .await;
                            }
                        }
                    });
                }
            });

            let db = Db::open_in_memory().expect("in-memory db");
            db.set_cached_client_id("ValidCachedClientIdToken1234567890")
                .expect("seed client_id");
            let sc = ScClient::new(db.clone()).expect("sc client");
            let engine =
                AudioEngine::new_headless_for_test(sc, db, tokio::runtime::Handle::current(), 48_000);
            engine.set_crossfade_ms(2500);

            let track1 = Track {
                id: 1,
                title: "Deck A".into(),
                artist: "Bông".into(),
                duration_ms: 3_000,
                artwork_url: None,
                permalink_url: "https://soundcloud.com/bong/1".into(),
                transcodings: vec![Transcoding {
                    url: format!("http://{addr}/api/track_1"),
                    protocol: StreamProtocol::Progressive,
                    mime_type: "audio/wav".into(),
                    quality: "sq".into(),
                    snipped: false,
                }],
            };
            let track2 = Track {
                id: 2,
                title: "Deck B".into(),
                artist: "Bông".into(),
                duration_ms: 3_000,
                artwork_url: None,
                permalink_url: "https://soundcloud.com/bong/2".into(),
                transcodings: vec![Transcoding {
                    url: format!("http://{addr}/api/track_2"),
                    protocol: StreamProtocol::Progressive,
                    mime_type: "audio/wav".into(),
                    quality: "sq".into(),
                    snipped: false,
                }],
            };

            engine.play_track_now(track1);
            let mut deck_a_ready = false;
            for _ in 0..80 {
                let snap = engine.snapshot();
                if !snap.is_buffering && snap.active_voices == 1 {
                    deck_a_ready = true;
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            assert!(deck_a_ready, "Deck A failed to start");

            // Request switch to Track 2 while its HTTP endpoint is stalled -> PreparingIncoming gate!
            engine.play_track_now(track2);
            tokio::time::sleep(Duration::from_millis(120)).await;

            let mid_snap = engine.snapshot();
            assert!(mid_snap.is_buffering, "Deck B must still be buffering");
            assert_eq!(
                mid_snap.active_voices, 1,
                "Deck A must remain active (1 voice) while Deck B fetches"
            );
            assert_eq!(
                mid_snap.confirmed_generation_id, 1,
                "mixer must still be playing Deck A gen 1 uninterrupted"
            );
            assert!(
                !mid_snap.is_crossfading,
                "Deck A must NOT prematurely fade out or echo out before Deck B is ready"
            );

            // Release Track 2 -> engine triggers AutoMixTo with simultaneous overlap!
            gate_open.store(true, Ordering::Release);
            gate_notify.notify_waiters();

            let mut overlapped = false;
            for _ in 0..80 {
                let snap = engine.snapshot();
                if !snap.is_buffering && snap.confirmed_generation_id == 2 && snap.active_voices >= 2 {
                    overlapped = true;
                    break;
                }
                tokio::time::sleep(Duration::from_millis(15)).await;
            }
            assert!(
                overlapped,
                "Deck B must overlap simultaneously with Deck A once ready"
            );

            srv_cancel.cancel();
        });
    }

    #[test]
    fn read_process_memory_ex2_reports_positive_private_working_set() {
        let mem = read_process_memory_mb();
        if cfg!(windows) {
            assert!(
                mem.private_working_set_mb > 0.0,
                "expected positive PrivateWorkingSetSize on Windows, got {:?}",
                mem
            );
            assert!(mem.working_set_mb >= mem.private_working_set_mb);
            assert!(mem.private_commit_mb > 0.0);
        }
    }
}
