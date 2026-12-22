pub mod decoder;
pub mod eq;
pub mod limiter;
pub mod loudness;
pub mod mixer;
pub mod resampler;

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Weak, mpsc};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample, StreamConfig};
use ringbuf::traits::{Observer, Producer, Split};
use ringbuf::{HeapCons, HeapProd, HeapRb};
use tokio::sync::{Notify, mpsc as tokio_mpsc};
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};

use crate::audio::decoder::{
    DecodedVoiceStream, PREFETCH_COMPRESSED_BUFFER_BYTES, TrackStreamSession,
    prefetch_hls_seek_target, spawn_local_file_decoder_verified, start_track_decoder_with_options,
};
use crate::downloads::DownloadIndex;
use crate::audio::mixer::{
    AUTO_DJ_MAX_ALIGN_DELAY_MS, DspParams, INSTANT_FADE_MS, MAX_LEADING_SILENCE_TRIM_MS,
    MICRO_RAMP_MS, MixerCmd, MixerTelemetry, MixerTelemetrySnapshot, MultiVoiceMixer,
    OUTRO_SILENCE_THRESHOLD_LINEAR, PAUSE_FADE_MS, RAPID_SKIP_CROSSFADE_MS, SEEK_CROSSFADE_MS,
    Voice,
};
use crate::audio::resampler::StereoResampler;
use crate::config::AudioDspConfig;
use crate::db::Db;
use crate::models::Track;
pub use crate::models::{CrossfadeStyle, MAX_CROSSFADE_MS, RepeatMode};
use crate::sc_api::ScClient;

const DEFAULT_CROSSFADE_MS: u32 = 3500;
const MANUAL_SWITCH_MAX_CROSSFADE_MS: u32 = 1_500;
/// Extended manual weave ceiling for `CrossfadeStyle::AutoDj` (Next / Prev / Queue click).
const AUTO_DJ_MANUAL_MAX_CROSSFADE_MS: u32 = 5_500;
/// Cap Auto-Mix overlap to `<= 40%` of track duration so short tracks never trigger prematurely.
const SHORT_TRACK_MAX_CROSSFADE_PCT: u64 = 40;
const AUDIO_HOST_STACK_BYTES: usize = 256 * 1024;
const PREFETCH_RETRY_BACKOFF: Duration = Duration::from_secs(5);
const RAPID_SKIP_WINDOW: Duration = Duration::from_millis(800);
const DUPLICATE_CLICK_DEDUP_WINDOW: Duration = Duration::from_millis(500);
/// Deck B ignores the active-fill yield guard once this close (plus crossfade) to the end.
const PREFETCH_URGENT_LEAD_MS: u64 = 30_000;
const OUTRO_SILENCE_HOLD: Duration = Duration::from_millis(400);
const RELATED_FETCH_RETRY_BACKOFF: Duration = Duration::from_secs(30);
static VOICE2_RAM_LOGGED: AtomicBool = AtomicBool::new(false);

fn maybe_log_voice2_ram_checkpoint(stage: &str, gen_id: u64, mem_before: ProcessMemoryMb) {
    if !VOICE2_RAM_LOGGED.swap(true, Ordering::AcqRel) {
        let mem_after = read_process_memory_mb();
        info!(
            "[RAM Checkpoint Voice2] Spawned voice 2 ({}, gen={}): PrivateWS={:.1} MB (delta={:+.1} MB), WS={:.1} MB (delta={:+.1} MB), Commit={:.1} MB (delta={:+.1} MB)",
            stage,
            gen_id,
            mem_after.private_working_set_mb,
            mem_after.private_working_set_mb - mem_before.private_working_set_mb,
            mem_after.working_set_mb,
            mem_after.working_set_mb - mem_before.working_set_mb,
            mem_after.private_commit_mb,
            mem_after.private_commit_mb - mem_before.private_commit_mb,
        );
    }
}
const DEVICE_CHECK: Duration = Duration::from_secs(1);
const IDLE_CLOSE: Duration = Duration::from_secs(300);
/// Wait `PAUSE_FADE_MS + 60 ms` (310 ms) for the WASAPI/cpal output buffer to drain the fade tail
/// cleanly before halting/pausing the hardware stream.
pub(crate) const PAUSE_AFTER: Duration = Duration::from_millis(PAUSE_FADE_MS as u64 + 60);
/// Wait `INSTANT_FADE_MS + 60 ms` (65 ms) when `instant_pause` is enabled.
pub(crate) const INSTANT_PAUSE_AFTER: Duration = Duration::from_millis(INSTANT_FADE_MS as u64 + 60);

/// Clamps an in-flight pause deadline when `instant_pause` is toggled on mid-fade (1:1 ytm-rs).
pub(crate) fn pause_due(
    pause_at: Option<Instant>,
    instant: bool,
    now: Instant,
) -> Option<Instant> {
    if instant {
        pause_at.map(|at| at.min(now + INSTANT_PAUSE_AFTER))
    } else {
        pause_at
    }
}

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
    pub loading_track: Option<Track>,
    pub queue: Arc<[Track]>,
    pub queue_index: Option<usize>,
    pub crossfade_ms: u32,
    pub crossfade_style: CrossfadeStyle,
    pub repeat_mode: RepeatMode,
    pub shuffle_enabled: bool,
    pub volume: f32,
    pub auto_radio_enabled: bool,
    pub instant_pause: bool,
    pub generation_id: u64,
    pub confirmed_generation_id: u64,
    pub active_voices: usize,
    pub active_stream_preset: Option<String>,
    pub last_error: Option<String>,
}

/// Alias for [`AudioState`] matching UI/telemetry snapshot terminology.
pub type PlaybackSnapshot = AudioState;

#[inline]
fn session_stream_preset(session: &TrackStreamSession) -> Option<String> {
    if session.stream_info.url.is_empty() {
        None
    } else {
        session.stream_info.preset.clone()
    }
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
    style: CrossfadeStyle,
    loudness_match: bool,
}

fn effective_transition_duration_ms(outgoing_duration_ms: u64, incoming_duration_ms: u64) -> u64 {
    match (outgoing_duration_ms, incoming_duration_ms) {
        (0, b) => b,
        (a, 0) => a,
        (a, b) => a.min(b),
    }
}

fn max_crossfade_for_track_duration(track_duration_ms: u64) -> u32 {
    if track_duration_ms == 0 {
        MAX_CROSSFADE_MS
    } else {
        ((track_duration_ms * SHORT_TRACK_MAX_CROSSFADE_PCT) / 100)
            .min(u64::from(MAX_CROSSFADE_MS)) as u32
    }
}

/// Clamps Auto-Mix duration to `<= MAX_CROSSFADE_MS` (`20_000 ms`) and `<= 40%` of `track_duration_ms`
/// so short tracks never trigger invalid or negative start points.
fn clamp_crossfade_for_track_duration(user_crossfade_ms: u32, track_duration_ms: u64) -> u32 {
    user_crossfade_ms.min(max_crossfade_for_track_duration(track_duration_ms))
}

fn compute_automix_params(
    kind: TransitionKind,
    is_rapid_skip: bool,
    user_crossfade_ms: u32,
    style: CrossfadeStyle,
    track_duration_ms: u64,
) -> AutoMixParams {
    match kind {
        TransitionKind::Seek => AutoMixParams {
            crossfade_ms: SEEK_CROSSFADE_MS,
            style: CrossfadeStyle::Smooth,
            loudness_match: false,
        },
        TransitionKind::AutoAdvance => {
            let max_for_track = max_crossfade_for_track_duration(track_duration_ms);
            let capped = user_crossfade_ms.min(max_for_track);
            if capped == 0 {
                AutoMixParams {
                    crossfade_ms: 0,
                    style: CrossfadeStyle::Smooth,
                    loudness_match: false,
                }
            } else {
                let min_floor = MICRO_RAMP_MS.min(max_for_track);
                AutoMixParams {
                    crossfade_ms: capped.max(min_floor),
                    style,
                    loudness_match: false,
                }
            }
        }
        TransitionKind::ManualSwitch => {
            if user_crossfade_ms == 0 {
                AutoMixParams {
                    crossfade_ms: 0,
                    style: CrossfadeStyle::Smooth,
                    loudness_match: false,
                }
            } else if is_rapid_skip {
                let max_for_track = max_crossfade_for_track_duration(track_duration_ms);
                let ceiling = RAPID_SKIP_CROSSFADE_MS
                    .min(user_crossfade_ms)
                    .min(max_for_track);
                if ceiling == 0 {
                    AutoMixParams {
                        crossfade_ms: 0,
                        style: CrossfadeStyle::Smooth,
                        loudness_match: false,
                    }
                } else {
                    let min_floor = MICRO_RAMP_MS.min(ceiling);
                    AutoMixParams {
                        crossfade_ms: ceiling.max(min_floor),
                        style: CrossfadeStyle::Smooth,
                        loudness_match: false,
                    }
                }
            } else {
                let manual_cap = match style {
                    CrossfadeStyle::AutoDj => AUTO_DJ_MANUAL_MAX_CROSSFADE_MS,
                    CrossfadeStyle::Smooth | CrossfadeStyle::Linear => {
                        MANUAL_SWITCH_MAX_CROSSFADE_MS
                    }
                };
                let max_for_track = max_crossfade_for_track_duration(track_duration_ms);
                let ceiling = manual_cap.min(max_for_track);
                if ceiling == 0 {
                    AutoMixParams {
                        crossfade_ms: 0,
                        style: CrossfadeStyle::Smooth,
                        loudness_match: false,
                    }
                } else {
                    let min_floor = MICRO_RAMP_MS.min(ceiling);
                    AutoMixParams {
                        crossfade_ms: user_crossfade_ms.clamp(min_floor, ceiling),
                        style,
                        loudness_match: false,
                    }
                }
            }
        }
    }
}

/// Cancels the superseded outgoing decoder once its crossfade tail has finished (or immediately
/// when paused / 0 ms / engine shutting down) so outgoing voices never starve mid-crossfade
/// and never linger past shutdown.
fn cancel_outgoing_after_fade(
    rt: &tokio::runtime::Handle,
    shutdown: CancellationToken,
    prev_cancel: CancellationToken,
    fade_ms: u32,
    paused: bool,
) {
    if paused || fade_ms == 0 {
        prev_cancel.cancel();
    } else {
        let delay_ms = u64::from(fade_ms).saturating_add(120);
        rt.spawn(async move {
            tokio::select! {
                _ = shutdown.cancelled() => {}
                _ = tokio::time::sleep(Duration::from_millis(delay_ms)) => {}
            }
            prev_cancel.cancel();
        });
    }
}

fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

fn deterministic_shuffle_slice(tracks: &mut [Track], anchor_id: u64) {
    if tracks.len() < 2 {
        return;
    }
    let orig_ids: Vec<u64> = tracks.iter().map(|t| t.id).collect();
    let mut seed = splitmix64(anchor_id ^ (tracks.len() as u64).wrapping_mul(0x517C_C1B7_2722_0A95));
    for t in tracks.iter() {
        seed = splitmix64(seed ^ t.id);
    }
    for i in (1..tracks.len()).rev() {
        seed = splitmix64(seed);
        let j = (seed as usize) % (i + 1);
        tracks.swap(i, j);
    }
    if tracks.iter().map(|t| t.id).eq(orig_ids.iter().copied()) {
        tracks.rotate_left(1);
    }
}

fn resolve_next_queue_index(
    queue_len: usize,
    queue_index: Option<usize>,
    repeat_mode: RepeatMode,
    is_manual: bool,
) -> Option<usize> {
    if queue_len == 0 {
        return None;
    }
    let idx = queue_index?;
    if idx >= queue_len {
        return None;
    }
    if is_manual {
        if idx + 1 < queue_len {
            Some(idx + 1)
        } else if repeat_mode == RepeatMode::All {
            Some(0)
        } else {
            None
        }
    } else {
        match repeat_mode {
            RepeatMode::One => Some(idx),
            RepeatMode::All => Some((idx + 1) % queue_len),
            RepeatMode::Off => {
                if idx + 1 < queue_len {
                    Some(idx + 1)
                } else {
                    None
                }
            }
        }
    }
}

fn remap_index_after_move(cur: usize, from: usize, to: usize) -> usize {
    if cur == from {
        to
    } else if from < cur && cur <= to {
        cur - 1
    } else if to <= cur && cur < from {
        cur + 1
    } else {
        cur
    }
}

fn next_queued_track_id(st: &EngineMutableState) -> Option<u64> {
    let next_idx = resolve_next_queue_index(
        st.snapshot.queue.len(),
        st.nav_queue_index(),
        st.snapshot.repeat_mode,
        false,
    )?;
    st.snapshot.queue.get(next_idx).map(|t| t.id)
}

struct PendingLoad {
    generation_id: u64,
    track_id: u64,
    cancel: CancellationToken,
}

struct ActiveMixerLoad {
    generation_id: u64,
    cancel: CancellationToken,
    has_audio: Arc<AtomicBool>,
    error: Arc<Mutex<Option<String>>>,
    committed_at: Instant,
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

enum DbWriteCmd {
    SetCrossfadeMs(u32),
    SetCrossfadeStyle(CrossfadeStyle),
    SetRepeatMode(RepeatMode),
    SetShuffleEnabled(bool),
    SetVolume(f32),
    SetAutoRadioEnabled(bool),
    SetInstantPause(bool),
    RecordPlay(Track),
    #[cfg(test)]
    Flush(tokio::sync::oneshot::Sender<()>),
}

struct FillingGuard(Arc<AtomicUsize>);

impl FillingGuard {
    fn acquire(counter: &Arc<AtomicUsize>) -> Self {
        counter.fetch_add(1, Ordering::AcqRel);
        Self(Arc::clone(counter))
    }
}

impl Drop for FillingGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

struct RelatedFetchState {
    seed_track_id: u64,
    cancel: CancellationToken,
    in_flight: bool,
    last_attempt_at: Instant,
}

struct EngineMutableState {
    snapshot: AudioState,
    unshuffled_queue: Option<Vec<Track>>,
    /// Target queue index held while Deck B buffers behind audible Deck A so the UI queue
    /// highlight stays synced with `active_track` until Deck B commits to the mixer.
    pending_queue_index: Option<usize>,
    next_generation: u64,
    desired_paused: bool,
    pending_load: Option<PendingLoad>,
    active_load: Option<ActiveMixerLoad>,
    active_session: Option<Arc<TrackStreamSession>>,
    prefetched_next: Option<Arc<Mutex<PrefetchedDeck>>>,
    related_fetch: Option<RelatedFetchState>,
    transition_gate: TransitionGate,
    last_switch_at: Option<Instant>,
    outro_silence_started_at: Option<Instant>,
    logged_playback_mem_gen: u64,
    host_active_reported: bool,
    last_synced_sample_rate: u32,
}

impl EngineMutableState {
    fn next_generation_id(&mut self) -> u64 {
        self.next_generation = self.next_generation.saturating_add(1);
        self.next_generation
    }

    /// Active navigation index for `next()` / `prev()` so rapid skips step cleanly from any
    /// in-flight target index without prematurely moving the visible queue highlight.
    fn nav_queue_index(&self) -> Option<usize> {
        self.pending_queue_index.or(self.snapshot.queue_index)
    }

    /// Records a manual switch timestamp and returns `true` ONLY for frantic rapid-skips
    /// (`< RAPID_SKIP_WINDOW` = 800 ms apart) or cancelling an unstarted pending load.
    /// Deliberate mid-weave switches (`>= 800 ms` after the previous switch) keep the full
    /// smooth manual weave duration & style instead of chopping down to 550 ms.
    fn detect_and_mark_manual_switch(&mut self, had_pending_load: bool) -> bool {
        let now = Instant::now();
        let within_window = self
            .last_switch_at
            .is_some_and(|t| now.saturating_duration_since(t) < RAPID_SKIP_WINDOW);
        self.last_switch_at = Some(now);
        within_window || had_pending_load
    }

    /// Returns `true` when a manual play request repeats the same `track_id` that is already
    /// pending load or started within `DUPLICATE_CLICK_DEDUP_WINDOW` (< 500 ms).
    fn is_duplicate_manual_play(
        &self,
        track_id: u64,
        telemetry: &MixerTelemetry,
        now: Instant,
    ) -> bool {
        if self.desired_paused {
            return false;
        }
        if self
            .pending_load
            .as_ref()
            .is_some_and(|p| p.track_id == track_id)
        {
            return true;
        }
        self.snapshot
            .active_track
            .as_ref()
            .is_some_and(|t| t.id == track_id)
            && self.idle_restored_track().is_none()
            && self.recoverable_silent_track(telemetry).is_none()
            && (self.active_load.as_ref().is_some_and(|l| {
                now.saturating_duration_since(l.committed_at) < DUPLICATE_CLICK_DEDUP_WINDOW
            }) || self.last_switch_at.is_some_and(|t| {
                now.saturating_duration_since(t) < DUPLICATE_CLICK_DEDUP_WINDOW
            }))
    }

    /// `Some(track)` while the Player Bar shows a startup-restored track that never started playback
    /// (generation 0, no pending/active load): Play must resolve + start it instead of unpausing.
    fn idle_restored_track(&self) -> Option<Track> {
        if self.snapshot.generation_id == 0
            && self.pending_load.is_none()
            && self.active_load.is_none()
        {
            self.snapshot.active_track.clone()
        } else {
            None
        }
    }

    /// `Some((track, restart_ms, queue_index))` when a current track is selected, no load is
    /// actively in flight, and the mixer has zero audible/pending voices — so Play/Resume must
    /// re-trigger playback instead of sending a no-op `SetPaused(false)` into an empty mixer.
    fn recoverable_silent_track(
        &self,
        telemetry: &MixerTelemetry,
    ) -> Option<(Track, u64, Option<usize>)> {
        let track = self.snapshot.active_track.clone()?;
        if self.pending_load.is_some() {
            return None;
        }
        let tel = telemetry.snapshot();
        if tel.active_voice_count > 0 || tel.has_pending_crossfade {
            return None;
        }
        let tel_gen = tel.active_generation;
        let tel_eof = tel.active_voice_eof;
        let active_load_still_fresh = self.active_load.as_ref().is_some_and(|load| {
            !load.cancel.is_cancelled()
                && self.snapshot.last_error.is_none()
                && !(tel_gen == load.generation_id && tel_eof)
                && load.committed_at.elapsed() < Duration::from_millis(250)
        });
        if active_load_still_fresh {
            return None;
        }
        let pos = self.snapshot.position_ms;
        let dur = self.snapshot.duration_ms;
        let restart_ms = if self.snapshot.generation_id == 0
            || self.snapshot.last_error.is_some()
            || (dur > 0 && pos.saturating_add(1_500) >= dur)
        {
            0
        } else {
            pos
        };
        Some((track, restart_ms, self.snapshot.queue_index))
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
type StaleDownloadCallback = Arc<dyn Fn(u64) + Send + Sync>;

struct EngineInner {
    sc: ScClient,
    db: Mutex<Db>,
    db_tx: tokio_mpsc::UnboundedSender<DbWriteCmd>,
    rt: tokio::runtime::Handle,
    sample_rate: Arc<AtomicU32>,
    active_filling_count: Arc<AtomicUsize>,
    telemetry: Arc<MixerTelemetry>,
    cmd_tx: Mutex<HeapProd<MixerCmd>>,
    state: Mutex<EngineMutableState>,
    audio_thread_error: Arc<Mutex<Option<String>>>,
    host_paused_request: Arc<AtomicBool>,
    instant_pause: Arc<AtomicBool>,
    dsp: Arc<DspParams>,
    monitor_cancel: CancellationToken,
    monitor_wake: Arc<Notify>,
    window_hidden: AtomicBool,
    #[cfg(test)]
    monitor_ticks: Arc<std::sync::atomic::AtomicU64>,
    #[cfg(test)]
    monitor_parked: Arc<AtomicBool>,
    host_tx: Mutex<Option<mpsc::Sender<AudioHostCmd>>>,
    ui_wakeup: Arc<Mutex<Option<UiWakeupCallback>>>,
    download_index: Mutex<Option<Arc<DownloadIndex>>>,
    on_stale_download: Mutex<Option<StaleDownloadCallback>>,
}

impl EngineInner {
    fn current_sample_rate(&self) -> u32 {
        self.sample_rate.load(Ordering::Acquire).max(1)
    }

    fn wake_monitor(&self) {
        self.monitor_wake.notify_one();
    }
}

impl Drop for EngineInner {
    fn drop(&mut self) {
        self.monitor_cancel.cancel();
        if let Ok(mut st) = self.state.lock() {
            st.cancel_prefetch();
            if let Some(rf) = st.related_fetch.take() {
                rf.cancel.cancel();
            }
            if let Some(pending) = st.pending_load.take() {
                pending.cancel.cancel();
            }
            if let Some(load) = st.active_load.take() {
                load.cancel.cancel();
            }
            st.active_session = None;
            st.snapshot.active_stream_preset = None;
        }
        if let Ok(mut tx_opt) = self.host_tx.lock() {
            if let Some(tx) = tx_opt.take() {
                let _ = tx.send(AudioHostCmd::Shutdown);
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
    /// Creates a new `AudioEngine`, initializes the lazy `cpal` audio host thread (without
    /// opening an output stream until playback starts), and starts the playback monitor loop.
    pub fn new(sc: ScClient, db: Db, rt: tokio::runtime::Handle) -> Self {
        let crossfade_ms = db
            .get_crossfade_ms()
            .unwrap_or(DEFAULT_CROSSFADE_MS)
            .min(MAX_CROSSFADE_MS);
        let crossfade_style = db.get_crossfade_style().unwrap_or_default();
        let repeat_mode = db.get_repeat_mode().unwrap_or_default();
        let shuffle_enabled = db.get_shuffle_enabled().unwrap_or(false);
        let volume = db.get_volume().unwrap_or(1.0).clamp(0.0, 1.0);
        let auto_radio_enabled = db.get_auto_radio_enabled().unwrap_or(true);
        let instant_pause = db.get_instant_pause().unwrap_or(false);

        let cmd_rb = HeapRb::<MixerCmd>::new(64);
        let (cmd_tx, cmd_rx) = cmd_rb.split();
        let telemetry = Arc::new(MixerTelemetry::new());
        let audio_thread_error = Arc::new(Mutex::new(None));
        let host_paused_request = Arc::new(AtomicBool::new(false));
        let instant_pause_atomic = Arc::new(AtomicBool::new(instant_pause));
        let dsp = Arc::new(DspParams::default());
        dsp.set_master_volume(volume);
        dsp.set_instant_pause(instant_pause);
        let ui_wakeup = Arc::new(Mutex::new(None));

        let active_sample_rate = Arc::new(AtomicU32::new(48_000));
        let (sample_rate, init_error, host_tx) = spawn_persistent_audio_host(
            cmd_rx,
            Arc::clone(&telemetry),
            volume,
            Arc::clone(&dsp),
            Arc::clone(&active_sample_rate),
            Arc::clone(&audio_thread_error),
            Arc::clone(&host_paused_request),
            Arc::clone(&instant_pause_atomic),
            Arc::clone(&ui_wakeup),
        );

        Self::from_parts(
            sc,
            db,
            rt,
            active_sample_rate,
            sample_rate,
            crossfade_ms,
            crossfade_style,
            repeat_mode,
            shuffle_enabled,
            volume,
            auto_radio_enabled,
            instant_pause,
            instant_pause_atomic,
            dsp,
            telemetry,
            cmd_tx,
            audio_thread_error,
            host_paused_request,
            ui_wakeup,
            init_error,
            host_tx,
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
        let crossfade_style = db.get_crossfade_style().unwrap_or_default();
        let repeat_mode = db.get_repeat_mode().unwrap_or_default();
        let shuffle_enabled = db.get_shuffle_enabled().unwrap_or(false);
        let volume = db.get_volume().unwrap_or(1.0).clamp(0.0, 1.0);
        // Keep headless tests isolated from live SoundCloud unless explicitly enabled in DB or via setter.
        let auto_radio_enabled = db
            .get_setting("auto_radio_enabled")
            .ok()
            .flatten()
            .is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "true" | "1"));
        let instant_pause = db.get_instant_pause().unwrap_or(false);

        let cmd_rb = HeapRb::<MixerCmd>::new(64);
        let (cmd_tx, cmd_rx) = cmd_rb.split();
        let telemetry = Arc::new(MixerTelemetry::new());
        let audio_thread_error = Arc::new(Mutex::new(None));
        let host_paused_request = Arc::new(AtomicBool::new(false));
        let instant_pause_atomic = Arc::new(AtomicBool::new(instant_pause));
        let dsp = Arc::new(DspParams::default());
        dsp.set_master_volume(volume);
        dsp.set_instant_pause(instant_pause);
        let ui_wakeup = Arc::new(Mutex::new(None));
        let rate = sample_rate.max(8_000);
        let active_sample_rate = Arc::new(AtomicU32::new(rate));
        let host_tx = spawn_headless_audio_host_for_test(
            rate,
            cmd_rx,
            Arc::clone(&telemetry),
            volume,
            Arc::clone(&dsp),
        );

        Self::from_parts(
            sc,
            db,
            rt,
            active_sample_rate,
            rate,
            crossfade_ms,
            crossfade_style,
            repeat_mode,
            shuffle_enabled,
            volume,
            auto_radio_enabled,
            instant_pause,
            instant_pause_atomic,
            dsp,
            telemetry,
            cmd_tx,
            audio_thread_error,
            host_paused_request,
            ui_wakeup,
            None,
            host_tx,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn from_parts(
        sc: ScClient,
        db: Db,
        rt: tokio::runtime::Handle,
        sample_rate_atomic: Arc<AtomicU32>,
        sample_rate: u32,
        crossfade_ms: u32,
        crossfade_style: CrossfadeStyle,
        repeat_mode: RepeatMode,
        shuffle_enabled: bool,
        volume: f32,
        auto_radio_enabled: bool,
        instant_pause: bool,
        instant_pause_atomic: Arc<AtomicBool>,
        dsp: Arc<DspParams>,
        telemetry: Arc<MixerTelemetry>,
        cmd_tx: HeapProd<MixerCmd>,
        audio_thread_error: Arc<Mutex<Option<String>>>,
        host_paused_request: Arc<AtomicBool>,
        ui_wakeup: Arc<Mutex<Option<UiWakeupCallback>>>,
        init_error: Option<String>,
        host_tx: Option<mpsc::Sender<AudioHostCmd>>,
    ) -> Self {
        dsp.set_master_volume(volume);
        dsp.set_instant_pause(instant_pause);
        let snapshot = AudioState {
            is_playing: false,
            is_buffering: false,
            is_crossfading: false,
            next_ready: false,
            position_ms: 0,
            duration_ms: 0,
            active_track: None,
            loading_track: None,
            queue: Arc::from([]),
            queue_index: None,
            crossfade_ms,
            crossfade_style,
            repeat_mode,
            shuffle_enabled,
            volume,
            auto_radio_enabled,
            instant_pause,
            generation_id: 0,
            confirmed_generation_id: 0,
            active_voices: 0,
            active_stream_preset: None,
            last_error: init_error,
        };

        let (db_tx, mut db_rx) = tokio_mpsc::unbounded_channel::<DbWriteCmd>();
        let inner = Arc::new(EngineInner {
            sc,
            db: Mutex::new(db),
            db_tx,
            rt: rt.clone(),
            sample_rate: sample_rate_atomic,
            active_filling_count: Arc::new(AtomicUsize::new(0)),
            telemetry,
            cmd_tx: Mutex::new(cmd_tx),
            state: Mutex::new(EngineMutableState {
                snapshot,
                unshuffled_queue: None,
                pending_queue_index: None,
                next_generation: 0,
                desired_paused: false,
                pending_load: None,
                active_load: None,
                active_session: None,
                prefetched_next: None,
                related_fetch: None,
                transition_gate: TransitionGate::Idle,
                last_switch_at: None,
                outro_silence_started_at: None,
                logged_playback_mem_gen: 0,
                host_active_reported: false,
                last_synced_sample_rate: sample_rate,
            }),
            audio_thread_error,
            host_paused_request,
            instant_pause: instant_pause_atomic,
            dsp,
            monitor_cancel: CancellationToken::new(),
            monitor_wake: Arc::new(Notify::new()),
            window_hidden: AtomicBool::new(false),
            #[cfg(test)]
            monitor_ticks: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            #[cfg(test)]
            monitor_parked: Arc::new(AtomicBool::new(false)),
            host_tx: Mutex::new(host_tx),
            ui_wakeup,
            download_index: Mutex::new(None),
            on_stale_download: Mutex::new(None),
        });

        let db_worker_inner = Arc::downgrade(&inner);
        rt.spawn(async move {
            while let Some(mut cmd) = db_rx.recv().await {
                // Coalesce rapid volume slider drags so SQLite only writes the latest volume.
                let mut batch = Vec::new();
                #[cfg(test)]
                let mut flush_waiters = Vec::new();
                while let Ok(next) = db_rx.try_recv() {
                    match (&cmd, &next) {
                        (DbWriteCmd::SetVolume(_), DbWriteCmd::SetVolume(_)) => {
                            cmd = next;
                        }
                        #[cfg(test)]
                        (_, DbWriteCmd::Flush(_)) => {
                            if let DbWriteCmd::Flush(tx) = next {
                                flush_waiters.push(tx);
                            }
                        }
                        _ => {
                            batch.push(cmd);
                            cmd = next;
                        }
                    }
                }
                batch.push(cmd);
                if let Some(strong) = db_worker_inner.upgrade() {
                    let _ = tokio::task::spawn_blocking(move || {
                        for item in batch {
                            apply_db_write_cmd(&strong.db, item);
                        }
                    })
                    .await;
                }
                #[cfg(test)]
                for waiter in flush_waiters {
                    let _ = waiter.send(());
                }
            }
        });

        spawn_monitor_loop(
            Arc::downgrade(&inner),
            inner.monitor_cancel.clone(),
            Arc::clone(&inner.monitor_wake),
            &rt,
        );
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

    /// Clears the UI wakeup callback (breaks any closure-held `AudioEngine` reference on shutdown).
    pub fn clear_ui_wakeup(&self) {
        if let Ok(mut guard) = self.inner.ui_wakeup.lock() {
            *guard = None;
        }
        if let Ok(mut guard) = self.inner.on_stale_download.lock() {
            *guard = None;
        }
    }

    /// Attaches the O(1) offline `DownloadIndex` and optional stale-file reconciliation callback.
    pub fn set_download_index(
        &self,
        index: Arc<DownloadIndex>,
        on_stale: Option<StaleDownloadCallback>,
    ) {
        if let Ok(mut guard) = self.inner.download_index.lock() {
            *guard = Some(index);
        }
        if let Ok(mut guard) = self.inner.on_stale_download.lock() {
            *guard = on_stale;
        }
    }

    /// Tracks whether the main window is hidden/minimized and drops Deck B (`prefetched_next`)
    /// when paused + hidden while strictly preserving Deck A's `active_session`.
    pub fn set_window_hidden(&self, hidden: bool) {
        self.inner.window_hidden.store(hidden, Ordering::Release);
        if hidden {
            self.drop_prefetch_if_paused();
        }
    }

    /// Drops any armed/arming Deck B prefetch while playback is paused, preserving Deck A's
    /// `active_session` and `active_load` for instant resume.
    pub fn drop_prefetch_if_paused(&self) {
        if let Ok(mut st) = self.inner.state.lock() {
            if st.desired_paused && st.prefetched_next.is_some() {
                st.cancel_prefetch();
            }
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
            let _ = sync_state_from_telemetry(&self.inner, &mut st);
            if st.is_duplicate_manual_play(track.id, &self.inner.telemetry, Instant::now()) {
                return;
            }
            st.snapshot.queue = Arc::from([track.clone()]);
            st.snapshot.queue_index = Some(0);
            st.pending_queue_index = None;
            st.unshuffled_queue = if st.snapshot.shuffle_enabled {
                Some(vec![track.clone()])
            } else {
                None
            };
        }
        self.start_track_playback(track, 0, TransitionKind::ManualSwitch, Some(0));
    }

    /// Plays the track at `index` in the current queue; promotes armed or in-flight arming Deck B without restarting.
    pub fn play_queue_index(&self, index: usize) {
        {
            let Ok(mut st) = self.inner.state.lock() else {
                return;
            };
            let _ = sync_state_from_telemetry(&self.inner, &mut st);
            let target_id = st.snapshot.queue.get(index).map(|t| t.id);
            if target_id.is_some_and(|id| {
                st.is_duplicate_manual_play(id, &self.inner.telemetry, Instant::now())
            }) {
                return;
            }
        }
        if try_trigger_prefetched_transition(&self.inner, index, false, None) {
            return;
        }

        if let Some(claimed) = self.try_claim_arming_prefetch(index) {
            self.inner.wake_monitor();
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
                                Some((claimed.new_gen, claimed.is_rapid_skip)),
                            ) {
                                return;
                            }
                            break;
                        }
                        ArmingOutcome::Fallback => break,
                        ArmingOutcome::Wait => {
                            tokio::select! {
                                _ = claimed.cancel.cancelled() => {
                                    // Only cancel the linked prefetch if it was neither promoted
                                    // to active_load nor re-claimed by a newer waiter.
                                    if let Ok(mut st) = inner.state.lock() {
                                        let still_unpromoted = st
                                            .prefetched_next
                                            .as_ref()
                                            .is_some_and(|cur| Arc::ptr_eq(cur, &claimed.pf_arc));
                                        let still_owned = st
                                            .pending_load
                                            .as_ref()
                                            .is_none_or(|p| p.generation_id == claimed.new_gen);
                                        if still_unpromoted && still_owned {
                                            st.cancel_prefetch();
                                        }
                                    }
                                    return;
                                }
                                _ = notified => {}
                            }
                        }
                    }
                }

                // Cancel linked prefetch worker on fallback ONLY if still unpromoted & owned by this claim.
                if let Ok(mut st) = inner.state.lock() {
                    let still_unpromoted = st
                        .prefetched_next
                        .as_ref()
                        .is_some_and(|cur| Arc::ptr_eq(cur, &claimed.pf_arc));
                    let still_owned = st
                        .pending_load
                        .as_ref()
                        .is_none_or(|p| p.generation_id == claimed.new_gen);
                    if still_unpromoted && still_owned {
                        st.cancel_prefetch();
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
            let Ok(st) = self.inner.state.lock() else {
                return;
            };
            let Some(t) = st.snapshot.queue.get(index).cloned() else {
                return;
            };
            t
        };
        self.start_track_playback(track, 0, TransitionKind::ManualSwitch, Some(index));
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

        let had_pending = if let Some(prev_pending) = st.pending_load.take() {
            prev_pending.cancel.cancel();
            true
        } else {
            false
        };
        let is_rapid_skip = st.detect_and_mark_manual_switch(had_pending);

        let new_gen = st.next_generation_id();
        let cancel = CancellationToken::new();
        st.pending_load = Some(PendingLoad {
            generation_id: new_gen,
            track_id: target_track.id,
            cancel: cancel.clone(),
        });
        let has_outgoing_deck = st.active_load.is_some() && st.snapshot.active_track.is_some();
        st.transition_gate = TransitionGate::PreparingIncoming {
            generation_id: new_gen,
            target_track_id: target_track.id,
        };
        st.outro_silence_started_at = None;
        st.desired_paused = false;
        self.inner
            .host_paused_request
            .store(false, Ordering::Release);
        if has_outgoing_deck {
            // Keep `active_track`, `queue_index`, and `position_ms` synced to Deck A until Deck B commits.
            st.snapshot.loading_track = Some(target_track.clone());
            st.pending_queue_index = Some(index);
        } else {
            st.snapshot.active_track = Some(target_track.clone());
            st.snapshot.loading_track = Some(target_track.clone());
            st.snapshot.queue_index = Some(index);
            st.pending_queue_index = None;
            st.snapshot.duration_ms = target_track.duration_ms;
            st.snapshot.position_ms = 0;
        }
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

    /// Replaces the queue with `tracks` and starts playing at `start_index`.
    /// If the target track at `start_index` is already playing/loading, updates `queue` and
    /// `queue_index` in-place without restarting playback or interrupting audio.
    pub fn set_queue_and_play(&self, tracks: Vec<Track>, start_index: usize) {
        if tracks.is_empty() {
            self.clear_queue();
            return;
        }
        let clamped_idx = start_index.min(tracks.len() - 1);
        let target_id = tracks[clamped_idx].id;

        enum QueueSwitchOutcome {
            UpdatedInPlace,
            SameQueuePlayIndex,
            StartNew(Track),
        }

        let outcome = {
            let Ok(mut st) = self.inner.state.lock() else {
                return;
            };
            let _ = sync_state_from_telemetry(&self.inner, &mut st);
            let is_dead_silent = st.recoverable_silent_track(&self.inner.telemetry).is_some();
            let already_active_or_loading = st
                .snapshot
                .loading_track
                .as_ref()
                .is_some_and(|t| t.id == target_id)
                || (st.snapshot.loading_track.is_none()
                    && !is_dead_silent
                    && st
                        .snapshot
                        .active_track
                        .as_ref()
                        .is_some_and(|t| t.id == target_id)
                    && (st.snapshot.is_playing
                        || st.snapshot.is_buffering
                        || st.active_load.is_some()
                        || st.pending_load.is_some()));

            if already_active_or_loading {
                let mut ordered = tracks;
                if st.snapshot.shuffle_enabled {
                    st.unshuffled_queue = Some(ordered.clone());
                    let anchor_id = ordered[clamped_idx].id;
                    if clamped_idx + 1 < ordered.len() {
                        deterministic_shuffle_slice(&mut ordered[clamped_idx + 1..], anchor_id);
                    }
                } else {
                    st.unshuffled_queue = None;
                }
                let next_id = ordered.get(clamped_idx + 1).map(|t| t.id);
                st.snapshot.queue = Arc::from(ordered);
                st.snapshot.queue_index = Some(clamped_idx);
                let keep_prefetch = next_id.is_some_and(|nid| {
                    st.prefetched_next.as_ref().is_some_and(|pf| {
                        if let Ok(mut g) = pf.lock() {
                            if g.track.id == nid {
                                g.queue_index = clamped_idx + 1;
                                return true;
                            }
                        }
                        false
                    })
                });
                if !keep_prefetch {
                    st.cancel_prefetch();
                }
                QueueSwitchOutcome::UpdatedInPlace
            } else {
                let same_queue = st.snapshot.queue.len() == tracks.len()
                    && st
                        .snapshot
                        .queue
                        .iter()
                        .zip(tracks.iter())
                        .all(|(a, b)| a.id == b.id);
                let same_unshuffled = st.unshuffled_queue.as_ref().is_some_and(|orig| {
                    orig.len() == tracks.len() && orig.iter().zip(tracks.iter()).all(|(a, b)| a.id == b.id)
                });
                if same_queue || same_unshuffled {
                    QueueSwitchOutcome::SameQueuePlayIndex
                } else {
                    let mut ordered = tracks;
                    if st.snapshot.shuffle_enabled {
                        st.unshuffled_queue = Some(ordered.clone());
                        let anchor_id = ordered[clamped_idx].id;
                        if clamped_idx + 1 < ordered.len() {
                            deterministic_shuffle_slice(&mut ordered[clamped_idx + 1..], anchor_id);
                        }
                    } else {
                        st.unshuffled_queue = None;
                    }
                    let track = ordered[clamped_idx].clone();
                    let has_outgoing_deck =
                        st.active_load.is_some() && st.snapshot.active_track.is_some();
                    st.snapshot.queue = Arc::from(ordered);
                    if has_outgoing_deck {
                        st.snapshot.queue_index = None;
                        st.pending_queue_index = Some(clamped_idx);
                    } else {
                        st.snapshot.queue_index = Some(clamped_idx);
                        st.pending_queue_index = None;
                    }
                    QueueSwitchOutcome::StartNew(track)
                }
            }
        };

        match outcome {
            QueueSwitchOutcome::UpdatedInPlace => {
                maybe_schedule_prefetch(&self.inner);
                notify_ui(&self.inner);
            }
            QueueSwitchOutcome::SameQueuePlayIndex => {
                let actual_idx = self
                    .inner
                    .state
                    .lock()
                    .ok()
                    .and_then(|st| st.snapshot.queue.iter().position(|t| t.id == target_id))
                    .unwrap_or(clamped_idx);
                self.play_queue_index(actual_idx);
            }
            QueueSwitchOutcome::StartNew(track) => {
                self.start_track_playback(
                    track,
                    0,
                    TransitionKind::ManualSwitch,
                    Some(clamped_idx),
                );
            }
        }
    }

    /// Appends `track` to the end of the playback queue and arms Deck B if it is now next up.
    pub fn enqueue(&self, track: Track) {
        if let Ok(mut st) = self.inner.state.lock() {
            if let Some(ref mut orig) = st.unshuffled_queue {
                orig.push(track.clone());
            }
            let mut next_q = st.snapshot.queue.to_vec();
            next_q.push(track);
            st.snapshot.queue = Arc::from(next_q);
        }
        self.inner.wake_monitor();
        maybe_schedule_prefetch(&self.inner);
    }

    /// Reorders a track in the playback queue from `from` to gap `gap` (0 = before first),
    /// preserving `queue_index` on the active track and re-arming Deck B if the next track changed.
    pub fn reorder_queue(&self, from: usize, gap: usize, expected_track_id: u64) -> bool {
        let next_changed;
        let updated = {
            let Ok(mut st) = self.inner.state.lock() else {
                return false;
            };
            let len = st.snapshot.queue.len();
            if from >= len || st.snapshot.queue[from].id != expected_track_id {
                return false;
            }
            if gap == from || gap == from + 1 {
                return false;
            }
            let to = if gap > from { gap - 1 } else { gap }.min(len - 1);
            if to == from {
                return false;
            }
            let prev_next_id = next_queued_track_id(&st);
            let mut next_q = st.snapshot.queue.to_vec();
            let track = next_q.remove(from);
            next_q.insert(to, track);
            st.snapshot.queue = Arc::from(next_q);
            if let Some(cur) = st.snapshot.queue_index {
                st.snapshot.queue_index = Some(remap_index_after_move(cur, from, to));
            }
            if let Some(p_idx) = st.pending_queue_index {
                st.pending_queue_index = Some(remap_index_after_move(p_idx, from, to));
            }
            next_changed = next_queued_track_id(&st) != prev_next_id;
            if next_changed {
                st.cancel_prefetch();
            }
            true
        };
        if updated {
            self.inner.wake_monitor();
            if next_changed {
                maybe_schedule_prefetch(&self.inner);
            }
            notify_ui(&self.inner);
        }
        updated
    }

    /// Inserts `track` at queue gap `gap` (0 = before first), preserving `queue_index` on the
    /// active track and re-arming Deck B if the next track changed.
    pub fn insert_in_queue(&self, gap: usize, track: Track) {
        let next_changed = {
            let Ok(mut st) = self.inner.state.lock() else {
                return;
            };
            let prev_next_id = next_queued_track_id(&st);
            if let Some(ref mut orig) = st.unshuffled_queue {
                orig.push(track.clone());
            }
            let mut next_q = st.snapshot.queue.to_vec();
            let insert_at = gap.min(next_q.len());
            next_q.insert(insert_at, track);
            st.snapshot.queue = Arc::from(next_q);
            if let Some(cur) = st.snapshot.queue_index {
                if insert_at <= cur {
                    st.snapshot.queue_index = Some(cur + 1);
                }
            }
            if let Some(p_idx) = st.pending_queue_index {
                if insert_at <= p_idx {
                    st.pending_queue_index = Some(p_idx + 1);
                }
            }
            let changed = next_queued_track_id(&st) != prev_next_id;
            if changed {
                st.cancel_prefetch();
            }
            changed
        };
        if next_changed {
            self.inner.wake_monitor();
            maybe_schedule_prefetch(&self.inner);
        }
        notify_ui(&self.inner);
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
            let removed_id = st.snapshot.queue[index].id;
            let mut next_q = st.snapshot.queue.to_vec();
            next_q.remove(index);
            st.snapshot.queue = Arc::from(next_q);
            if let Some(ref mut orig) = st.unshuffled_queue {
                if let Some(pos) = orig.iter().position(|t| t.id == removed_id) {
                    orig.remove(pos);
                }
            }
            if let Some(cur) = st.snapshot.queue_index {
                if st.snapshot.queue.is_empty() {
                    st.snapshot.queue_index = None;
                } else if index < cur {
                    st.snapshot.queue_index = Some(cur - 1);
                } else if index == cur {
                    st.snapshot.queue_index = Some(cur.min(st.snapshot.queue.len() - 1));
                }
            }
            if let Some(p_idx) = st.pending_queue_index {
                if st.snapshot.queue.is_empty() {
                    st.pending_queue_index = None;
                } else if index < p_idx {
                    st.pending_queue_index = Some(p_idx - 1);
                } else if index == p_idx {
                    st.pending_queue_index = Some(p_idx.min(st.snapshot.queue.len() - 1));
                }
            }
            st.cancel_prefetch();
        }
        self.inner.wake_monitor();
        maybe_schedule_prefetch(&self.inner);
    }

    /// Clears the playback queue and cancels any pending next-track prefetch.
    pub fn clear_queue(&self) {
        if let Ok(mut st) = self.inner.state.lock() {
            st.snapshot.queue = Arc::from([]);
            st.snapshot.queue_index = None;
            st.pending_queue_index = None;
            st.unshuffled_queue = None;
            st.cancel_prefetch();
            if let Some(rf) = st.related_fetch.take() {
                rf.cancel.cancel();
            }
        }
    }

    /// Skips to the next track in the queue with a smooth symmetric crossfade transition.
    pub fn next(&self) {
        let next_idx = {
            let Ok(st) = self.inner.state.lock() else {
                return;
            };
            resolve_next_queue_index(
                st.snapshot.queue.len(),
                st.nav_queue_index(),
                st.snapshot.repeat_mode,
                true,
            )
        };
        if let Some(idx) = next_idx {
            self.play_queue_index(idx);
        }
    }

    /// Restarts the current track at `00:00` if past 3 seconds (or at the start of the queue
    /// without Repeat All), or skips to the previous track in the queue — applying the exact
    /// same configured Auto-Mix duration and [`CrossfadeStyle`] as [`Self::next`].
    pub fn prev(&self) {
        enum PrevAction {
            RestartCurrent {
                track: Track,
                queue_index: Option<usize>,
            },
            PlayIndex(usize),
        }

        let action = {
            let Ok(st) = self.inner.state.lock() else {
                return;
            };
            if st.idle_restored_track().is_some() {
                return;
            }
            let switching_tracks = st.snapshot.loading_track.is_some();
            let pos = if switching_tracks {
                0
            } else if self.inner.telemetry.active_generation.load(Ordering::Relaxed)
                == st.snapshot.generation_id
            {
                self.inner.telemetry.position_ms.load(Ordering::Relaxed)
            } else {
                st.snapshot.position_ms
            };
            if pos > 3000 {
                st.snapshot
                    .active_track
                    .clone()
                    .map(|track| PrevAction::RestartCurrent {
                        track,
                        queue_index: st.snapshot.queue_index,
                    })
            } else if let Some(idx) = st.nav_queue_index() {
                if idx > 0 {
                    Some(PrevAction::PlayIndex(idx - 1))
                } else if st.snapshot.repeat_mode == RepeatMode::All && st.snapshot.queue.len() > 1
                {
                    Some(PrevAction::PlayIndex(st.snapshot.queue.len() - 1))
                } else {
                    st.snapshot
                        .active_track
                        .clone()
                        .map(|track| PrevAction::RestartCurrent {
                            track,
                            queue_index: Some(idx),
                        })
                }
            } else {
                st.snapshot
                    .active_track
                    .clone()
                    .map(|track| PrevAction::RestartCurrent {
                        track,
                        queue_index: None,
                    })
            }
        };

        match action {
            Some(PrevAction::RestartCurrent { track, queue_index }) => {
                self.start_track_playback(track, 0, TransitionKind::ManualSwitch, queue_index);
            }
            Some(PrevAction::PlayIndex(prev_idx)) => self.play_queue_index(prev_idx),
            None => {}
        }
    }

    /// Toggles pause/resume with asymmetric smooth fades (250 ms pause, 400 ms resume; or 5 ms anti-click ramp when `instant_pause` is enabled).
    pub fn toggle_pause(&self) {
        enum ToggleAction {
            None,
            StartIdle(Track),
            RecoverSilent {
                track: Track,
                restart_ms: u64,
                queue_index: Option<usize>,
            },
        }

        let action = {
            let Ok(mut st) = self.inner.state.lock() else {
                return;
            };
            let _ = sync_state_from_telemetry(&self.inner, &mut st);
            if st.snapshot.active_track.is_none() {
                ToggleAction::None
            } else if let Some(track) = st.idle_restored_track() {
                ToggleAction::StartIdle(track)
            } else if let Some((track, restart_ms, queue_index)) =
                st.recoverable_silent_track(&self.inner.telemetry)
            {
                ToggleAction::RecoverSilent {
                    track,
                    restart_ms,
                    queue_index,
                }
            } else {
                st.desired_paused = !st.desired_paused;
                st.snapshot.is_playing = !st.desired_paused;
                st.host_active_reported = !st.desired_paused;
                let new_paused = st.desired_paused;
                send_mixer_cmd(&self.inner.cmd_tx, MixerCmd::SetPaused(new_paused));
                if !new_paused {
                    self.inner
                        .host_paused_request
                        .store(false, Ordering::Release);
                    send_host_cmd(&self.inner.host_tx, AudioHostCmd::EnsureStream);
                } else {
                    if self.inner.window_hidden.load(Ordering::Acquire) {
                        st.cancel_prefetch();
                    }
                    send_host_cmd(&self.inner.host_tx, AudioHostCmd::SetPlaybackActive(false));
                }
                ToggleAction::None
            }
        };

        self.inner.wake_monitor();

        match action {
            ToggleAction::None => {}
            ToggleAction::StartIdle(track) => self.play_track_now(track),
            ToggleAction::RecoverSilent {
                track,
                restart_ms,
                queue_index,
            } => {
                self.start_track_playback(
                    track,
                    restart_ms,
                    TransitionKind::ManualSwitch,
                    queue_index,
                );
            }
        }
    }

    /// Hydrates the Player Bar with `track` in paused idle-ready mode. No stream resolve, decode or
    /// audio output happens until the user presses Play (`toggle_pause` / `set_paused(false)`).
    pub fn restore_idle_track(&self, track: Track) {
        let Ok(mut st) = self.inner.state.lock() else {
            return;
        };
        if st.snapshot.active_track.is_some() || st.snapshot.generation_id != 0 {
            return;
        }
        st.desired_paused = true;
        st.snapshot.duration_ms = track.duration_ms;
        st.snapshot.position_ms = 0;
        st.snapshot.is_playing = false;
        st.snapshot.queue = Arc::from([track.clone()]);
        st.snapshot.queue_index = Some(0);
        st.snapshot.active_track = Some(track);
        st.snapshot.active_stream_preset = None;
        drop(st);
        notify_ui(&self.inner);
    }

    /// Explicitly pauses (`true`) or resumes (`false`) playback with a smooth cosine fade.
    pub fn set_paused(&self, paused: bool) {
        enum PauseAction {
            None,
            StartIdle(Track),
            RecoverSilent {
                track: Track,
                restart_ms: u64,
                queue_index: Option<usize>,
            },
        }

        let action = {
            let Ok(mut st) = self.inner.state.lock() else {
                return;
            };
            let _ = sync_state_from_telemetry(&self.inner, &mut st);
            if !paused {
                if let Some(track) = st.idle_restored_track() {
                    PauseAction::StartIdle(track)
                } else if let Some((track, restart_ms, queue_index)) =
                    st.recoverable_silent_track(&self.inner.telemetry)
                {
                    PauseAction::RecoverSilent {
                        track,
                        restart_ms,
                        queue_index,
                    }
                } else if st.snapshot.active_track.is_none() || st.desired_paused == paused {
                    PauseAction::None
                } else {
                    st.desired_paused = false;
                    st.snapshot.is_playing = true;
                    st.host_active_reported = true;
                    self.inner
                        .host_paused_request
                        .store(false, Ordering::Release);
                    send_mixer_cmd(&self.inner.cmd_tx, MixerCmd::SetPaused(false));
                    send_host_cmd(&self.inner.host_tx, AudioHostCmd::EnsureStream);
                    PauseAction::None
                }
            } else if st.snapshot.active_track.is_none() || st.desired_paused == paused {
                PauseAction::None
            } else {
                st.desired_paused = true;
                st.snapshot.is_playing = false;
                st.host_active_reported = false;
                if self.inner.window_hidden.load(Ordering::Acquire) {
                    st.cancel_prefetch();
                }
                send_mixer_cmd(&self.inner.cmd_tx, MixerCmd::SetPaused(true));
                send_host_cmd(&self.inner.host_tx, AudioHostCmd::SetPlaybackActive(false));
                PauseAction::None
            }
        };

        self.inner.wake_monitor();

        match action {
            PauseAction::None => {}
            PauseAction::StartIdle(track) => self.play_track_now(track),
            PauseAction::RecoverSilent {
                track,
                restart_ms,
                queue_index,
            } => {
                self.start_track_playback(
                    track,
                    restart_ms,
                    TransitionKind::ManualSwitch,
                    queue_index,
                );
            }
        }
    }

    /// Seeks the active track to `target_ms` using the cached stream/segment session and a ~200ms smooth crossfade.
    pub fn seek(&self, target_ms: u64) {
        let track_and_clamped = {
            let Ok(st) = self.inner.state.lock() else {
                return;
            };
            if st.idle_restored_track().is_some() {
                return;
            }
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
            self.start_track_playback(track, clamped_ms, TransitionKind::Seek, None);
        }
    }

    /// Sets and persists the automatic crossfade duration in milliseconds.
    pub fn set_crossfade_ms(&self, ms: u32) {
        let clamped = ms.min(MAX_CROSSFADE_MS);
        if let Ok(mut st) = self.inner.state.lock() {
            st.snapshot.crossfade_ms = clamped;
        }
        let _ = self.inner.db_tx.send(DbWriteCmd::SetCrossfadeMs(clamped));
    }

    /// Sets and persists the active [`CrossfadeStyle`] (`AutoDj`, `Smooth`, or `Linear`).
    pub fn set_crossfade_style(&self, style: CrossfadeStyle) {
        if let Ok(mut st) = self.inner.state.lock() {
            st.snapshot.crossfade_style = style;
        }
        let _ = self.inner.db_tx.send(DbWriteCmd::SetCrossfadeStyle(style));
        notify_ui(&self.inner);
    }

    /// Sets and persists the queue [`RepeatMode`] (`Off`, `All`, `One`), re-syncing Deck B prefetch.
    pub fn set_repeat_mode(&self, mode: RepeatMode) {
        if let Ok(mut st) = self.inner.state.lock() {
            if st.snapshot.repeat_mode != mode {
                st.snapshot.repeat_mode = mode;
                st.cancel_prefetch();
            }
        }
        let _ = self.inner.db_tx.send(DbWriteCmd::SetRepeatMode(mode));
        self.inner.wake_monitor();
        maybe_schedule_prefetch(&self.inner);
        notify_ui(&self.inner);
    }

    /// Cycles [`RepeatMode`] (`Off -> All -> One -> Off`), persists it, and returns the new mode.
    pub fn toggle_repeat_mode(&self) -> RepeatMode {
        let next = self
            .inner
            .state
            .lock()
            .map(|st| st.snapshot.repeat_mode.next())
            .unwrap_or(RepeatMode::Off);
        self.set_repeat_mode(next);
        next
    }

    /// Enables or disables deterministic queue shuffling, preserving the currently playing track
    /// at its current position and restoring the original order cleanly when turned off.
    pub fn set_shuffle_enabled(&self, enabled: bool) {
        if let Ok(mut st) = self.inner.state.lock() {
            st.snapshot.shuffle_enabled = enabled;
            if enabled {
                if st.unshuffled_queue.is_none() && !st.snapshot.queue.is_empty() {
                    let mut shuffled = st.snapshot.queue.to_vec();
                    st.unshuffled_queue = Some(shuffled.clone());
                    if let Some(cur) = st.snapshot.queue_index {
                        let anchor_id = shuffled.get(cur).map_or(0, |t| t.id);
                        if cur + 1 < shuffled.len() {
                            deterministic_shuffle_slice(&mut shuffled[cur + 1..], anchor_id);
                        }
                    } else {
                        deterministic_shuffle_slice(&mut shuffled, 0);
                    }
                    st.snapshot.queue = Arc::from(shuffled);
                    st.pending_queue_index = None;
                    st.cancel_prefetch();
                }
            } else if let Some(orig) = st.unshuffled_queue.take() {
                let cur_id = st
                    .snapshot
                    .queue_index
                    .and_then(|idx| st.snapshot.queue.get(idx).map(|t| t.id))
                    .or_else(|| st.snapshot.active_track.as_ref().map(|t| t.id));
                st.snapshot.queue_index =
                    cur_id.and_then(|id| orig.iter().position(|t| t.id == id));
                st.pending_queue_index = None;
                st.snapshot.queue = Arc::from(orig);
                st.cancel_prefetch();
            }
        }
        let _ = self.inner.db_tx.send(DbWriteCmd::SetShuffleEnabled(enabled));
        self.inner.wake_monitor();
        maybe_schedule_prefetch(&self.inner);
        notify_ui(&self.inner);
    }

    /// Sets and persists master playback volume `[0.0, 1.0]`.
    pub fn set_volume(&self, vol: f32) {
        let clamped = vol.clamp(0.0, 1.0);
        if let Ok(mut st) = self.inner.state.lock() {
            st.snapshot.volume = clamped;
        }
        // Lock-free atomic update avoids flooding the 64-slot `cmd_tx` ringbuf while paused/idle.
        self.inner.dsp.set_master_volume(clamped);
        let _ = self.inner.db_tx.send(DbWriteCmd::SetVolume(clamped));
    }

    /// Applies master DSP settings (EQ, Dynamic Loudness, Late Night, Peak Limiter) lock-free.
    pub fn apply_dsp_config(&self, cfg: &AudioDspConfig) {
        self.inner.dsp.apply_config(cfg);
    }

    /// Enables or disables Vibe Auto-Queue (`/tracks/{id}/related` radio) and persists the setting.
    pub fn set_auto_radio_enabled(&self, enabled: bool) {
        if let Ok(mut st) = self.inner.state.lock() {
            st.snapshot.auto_radio_enabled = enabled;
            if !enabled {
                if let Some(rf) = st.related_fetch.take() {
                    rf.cancel.cancel();
                }
            }
        }
        let _ = self
            .inner
            .db_tx
            .send(DbWriteCmd::SetAutoRadioEnabled(enabled));
        notify_ui(&self.inner);
        if enabled {
            self.inner.wake_monitor();
            maybe_schedule_prefetch(&self.inner);
        }
    }

    /// Enables or disables instant pause (`true` = 5 ms anti-click ramp, `false` = smooth 200 ms fade)
    /// and persists the setting.
    pub fn set_instant_pause(&self, enabled: bool) {
        if let Ok(mut st) = self.inner.state.lock() {
            st.snapshot.instant_pause = enabled;
        }
        self.inner.instant_pause.store(enabled, Ordering::Relaxed);
        self.inner.dsp.set_instant_pause(enabled);
        send_host_cmd(&self.inner.host_tx, AudioHostCmd::SyncPauseTimer);
        let _ = self.inner.db_tx.send(DbWriteCmd::SetInstantPause(enabled));
        notify_ui(&self.inner);
    }

    #[cfg(test)]
    pub(crate) async fn flush_db_writes(&self) {
        let (tx, rx) = tokio::sync::oneshot::channel();
        if self.inner.db_tx.send(DbWriteCmd::Flush(tx)).is_ok() {
            let _ = rx.await;
        }
    }

    /// Returns a lock-free smoothed master audio RMS level in `0.0..=1.0`, or `0.0` when paused/idle.
    pub fn audio_level(&self) -> f32 {
        if self.inner.telemetry.is_master_paused.load(Ordering::Relaxed)
            || self.inner.telemetry.active_voice_count.load(Ordering::Relaxed) == 0
        {
            0.0
        } else {
            f32::from_bits(self.inner.telemetry.level_bits.load(Ordering::Relaxed))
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
                    loading_track: None,
                    queue: Arc::from([]),
                    queue_index: None,
                    crossfade_ms: DEFAULT_CROSSFADE_MS,
                    crossfade_style: CrossfadeStyle::default(),
                    repeat_mode: RepeatMode::Off,
                    shuffle_enabled: false,
                    volume: 1.0,
                    auto_radio_enabled: true,
                    instant_pause: false,
                    generation_id: 0,
                    confirmed_generation_id: 0,
                    active_voices: 0,
                    active_stream_preset: None,
                    last_error: Some("audio state lock poisoned".to_string()),
                };
            };
            let (mem_cp, _) = sync_state_from_telemetry(&self.inner, &mut st);
            (st.snapshot.clone(), mem_cp)
        };
        if let Some((gen_id, voices)) = mem_checkpoint {
            log_playback_memory_checkpoint_async(&self.inner.rt, gen_id, voices);
        }
        snap
    }

    fn start_track_playback(
        &self,
        track: Track,
        seek_ms: u64,
        kind: TransitionKind,
        target_queue_index: Option<usize>,
    ) {
        let is_seek = kind == TransitionKind::Seek;
        let preserve_paused_state = is_seek || kind == TransitionKind::AutoAdvance;

        let (new_gen, cancel, is_rapid_skip) = {
            let Ok(mut st) = self.inner.state.lock() else {
                return;
            };
            let _ = sync_state_from_telemetry(&self.inner, &mut st);
            let new_gen = st.next_generation_id();

            // Keep armed Deck B alive across intra-track seeks and current-track restarts; cancel on track switches.
            if !is_seek && st.snapshot.active_track.as_ref().map(|t| t.id) != Some(track.id) {
                st.cancel_prefetch();
            }

            let had_pending = if let Some(prev_pending) = st.pending_load.take() {
                prev_pending.cancel.cancel();
                true
            } else {
                false
            };

            if st
                .active_session
                .as_ref()
                .is_some_and(|sess| sess.track_id != track.id)
            {
                st.active_session = None;
                st.snapshot.active_stream_preset = None;
            }

            let is_rapid_skip = if kind == TransitionKind::ManualSwitch {
                st.detect_and_mark_manual_switch(had_pending)
            } else {
                false
            };

            // Zero-Gap Transition Gate: Deck A remains at 100% gain (and keeps `active_track`,
            // `queue_index`, and `position_ms` synced in snapshot) while Deck B buffers into `loading_track`.
            let has_outgoing_deck =
                !is_seek && st.active_load.is_some() && st.snapshot.active_track.is_some();
            st.transition_gate = TransitionGate::PreparingIncoming {
                generation_id: new_gen,
                target_track_id: track.id,
            };
            st.outro_silence_started_at = None;

            let cancel = CancellationToken::new();
            st.pending_load = Some(PendingLoad {
                generation_id: new_gen,
                track_id: track.id,
                cancel: cancel.clone(),
            });

            if !preserve_paused_state {
                st.desired_paused = false;
                self.inner
                    .host_paused_request
                    .store(false, Ordering::Release);
            }
            if has_outgoing_deck {
                st.snapshot.loading_track = Some(track.clone());
                st.pending_queue_index = target_queue_index;
            } else if !is_seek {
                st.snapshot.active_track = Some(track.clone());
                st.snapshot.loading_track = Some(track.clone());
                if let Some(q_idx) = target_queue_index {
                    st.snapshot.queue_index = Some(q_idx);
                }
                st.pending_queue_index = None;
                st.snapshot.duration_ms = track.duration_ms;
                st.snapshot.position_ms = seek_ms;
                st.snapshot.active_stream_preset = None;
            } else {
                st.snapshot.loading_track = None;
                st.pending_queue_index = None;
                st.snapshot.position_ms = seek_ms;
            }
            st.snapshot.is_playing = !st.desired_paused;
            st.snapshot.is_buffering = true;
            st.snapshot.generation_id = new_gen;
            st.snapshot.last_error = None;

            (new_gen, cancel, is_rapid_skip)
        };

        self.inner.wake_monitor();

        if new_gen == 5 {
            self.inner.rt.spawn_blocking(|| {
                let mem = read_process_memory_mb();
                info!(
                    "Memory snapshot at Gen 5 (rapid skip check): PrivateWS={:.1} MB, WS={:.1} MB, Commit={:.1} MB",
                    mem.private_working_set_mb, mem.working_set_mb, mem.private_commit_mb
                );
            });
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
        let record_history = !is_seek;
        let target_rate = self.inner.current_sample_rate();
        let cached_session = self.inner.state.lock().ok().and_then(|st| {
            st.active_session
                .as_ref()
                .filter(|sess| sess.track_id == track.id)
                .cloned()
        });

        let voice2_mem_before = if new_gen == 2 && !VOICE2_RAM_LOGGED.load(Ordering::Acquire) {
            Some(read_process_memory_mb())
        } else {
            None
        };
        let filling_guard = FillingGuard::acquire(&self.inner.active_filling_count);
        let (session, decoded) = match try_start_local_or_network_decoder(
            &self.inner,
            &track,
            new_gen,
            seek_ms,
            target_rate,
            cached_session,
            crate::audio::decoder::MAX_COMPRESSED_BUFFER_BYTES,
            is_seek,
            false,
            None,
            cancel.clone(),
        )
        .await
        {
            Ok(pair) => {
                drop(filling_guard);
                pair
            }
            Err(err_msg) => {
                drop(filling_guard);
                if !cancel.is_cancelled() {
                    let prev_active = {
                        let Ok(mut st) = self.inner.state.lock() else {
                            return;
                        };
                        if st.snapshot.generation_id == new_gen {
                            st.pending_load = None;
                            st.pending_queue_index = None;
                            st.transition_gate = TransitionGate::Idle;
                            st.snapshot.loading_track = None;
                            st.snapshot.is_buffering = false;
                            st.snapshot.is_playing = false;
                            st.snapshot.active_stream_preset = None;
                            st.snapshot.last_error = Some(err_msg);
                            let prev = st.active_load.take();
                            if prev.is_some() {
                                send_mixer_cmd(
                                    &self.inner.cmd_tx,
                                    MixerCmd::StopAll {
                                        fade_out_ms: PAUSE_FADE_MS,
                                    },
                                );
                            }
                            if st.host_active_reported {
                                st.host_active_reported = false;
                                send_host_cmd(
                                    &self.inner.host_tx,
                                    AudioHostCmd::SetPlaybackActive(false),
                                );
                            }
                            prev
                        } else {
                            None
                        }
                    };
                    if let Some(prev) = prev_active {
                        prev.cancel.cancel();
                    }
                    notify_ui(&self.inner);
                }
                return;
            }
        };

        let mut voice = Box::new(
            Voice::new(
                new_gen,
                decoded.pcm_rx,
                decoded.eof,
                decoded.start_offset_frames,
                track.duration_ms,
            )
            .with_sample_rate(target_rate),
        );
        if let Some(mem_before) = voice2_mem_before {
            maybe_log_voice2_ram_checkpoint("foreground", new_gen, mem_before);
        }

        let trim_post_silence_ms = if seek_ms == 0 && !is_rapid_skip {
            self.inner.state.lock().ok().and_then(|st| {
                if st.snapshot.crossfade_ms == 0 || st.active_load.is_none() {
                    return None;
                }
                match kind {
                    TransitionKind::AutoAdvance => {
                        if st.snapshot.crossfade_style == CrossfadeStyle::AutoDj {
                            Some(180u32)
                        } else {
                            Some(40u32)
                        }
                    }
                    TransitionKind::ManualSwitch
                        if st.snapshot.crossfade_style == CrossfadeStyle::AutoDj =>
                    {
                        Some(180u32)
                    }
                    _ => None,
                }
            })
        } else {
            None
        };
        if let Some(min_post_ms) = trim_post_silence_ms {
            prepare_incoming_voice_post_silence(
                &mut voice,
                target_rate,
                min_post_ms,
                1200,
                &cancel,
            )
            .await;
            if cancel.is_cancelled() {
                return;
            }
        }

        let trimmed_pos_ms =
            (voice.start_offset_frames * 1000) / u64::from(target_rate.max(1));

        let (prev_active, unpause_mixer, params) = {
            let Ok(mut st) = self.inner.state.lock() else {
                cancel.cancel();
                return;
            };
            let _ = sync_state_from_telemetry(&self.inner, &mut st);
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
            st.snapshot.active_stream_preset = session_stream_preset(&session);
            st.active_session = Some(session);
            let prev = st.active_load.replace(ActiveMixerLoad {
                generation_id: new_gen,
                cancel: cancel.clone(),
                has_audio: Arc::clone(&decoded.has_audio),
                error: Arc::clone(&decoded.error),
                committed_at: Instant::now(),
            });
            st.snapshot.active_track = Some(track.clone());
            st.snapshot.loading_track = None;
            if let Some(q_idx) = st.pending_queue_index.take() {
                if q_idx < st.snapshot.queue.len() {
                    st.snapshot.queue_index = Some(q_idx);
                }
            }
            let prev_duration_ms = st.snapshot.duration_ms;
            st.snapshot.duration_ms = track.duration_ms;
            if !is_seek {
                st.snapshot.position_ms = trimmed_pos_ms;
            }
            st.snapshot.is_buffering = false;
            let params = compute_automix_params(
                kind,
                is_rapid_skip,
                st.snapshot.crossfade_ms,
                st.snapshot.crossfade_style,
                effective_transition_duration_ms(prev_duration_ms, track.duration_ms),
            );
            let active_now = !st.desired_paused;
            if active_now {
                st.host_active_reported = true;
                self.inner
                    .host_paused_request
                    .store(false, Ordering::Release);
            }
            if active_now && prev.is_some() && params.crossfade_ms > 0 {
                st.snapshot.is_crossfading = true;
            }
            // Dispatch mixer commands BEFORE `EnsureStream` under `state` so newly opened or
            // resumed streams drain `AutoMixTo` + `SetPaused(false)` on callback #1 with zero race.
            send_mixer_cmd(
                &self.inner.cmd_tx,
                MixerCmd::AutoMixTo {
                    voice,
                    crossfade_ms: params.crossfade_ms,
                    style: params.style,
                    loudness_match: params.loudness_match,
                },
            );
            if active_now {
                send_mixer_cmd(&self.inner.cmd_tx, MixerCmd::SetPaused(false));
                send_host_cmd(&self.inner.host_tx, AudioHostCmd::EnsureStream);
            }
            (prev, active_now, params)
        };

        if let Some(prev) = prev_active {
            let align_headroom = if params.style == CrossfadeStyle::AutoDj
                && params.crossfade_ms > MICRO_RAMP_MS
            {
                AUTO_DJ_MAX_ALIGN_DELAY_MS
            } else {
                0
            };
            cancel_outgoing_after_fade(
                &self.inner.rt,
                self.inner.monitor_cancel.clone(),
                prev.cancel,
                params
                    .crossfade_ms
                    .max(MICRO_RAMP_MS)
                    .saturating_add(align_headroom),
                !unpause_mixer,
            );
        }

        notify_ui(&self.inner);
        self.inner.wake_monitor();

        if record_history {
            record_play_async(&self.inner, track);
        }
        if !is_seek {
            maybe_schedule_prefetch(&self.inner);
        }
    }
}

fn notify_ui_cb(ui_wakeup: &Mutex<Option<UiWakeupCallback>>) {
    let cb = ui_wakeup
        .lock()
        .ok()
        .and_then(|guard| guard.as_ref().cloned());
    if let Some(wakeup) = cb {
        wakeup();
    }
}

fn notify_ui(inner: &EngineInner) {
    notify_ui_cb(&inner.ui_wakeup);
}

fn send_host_cmd(host_tx: &Mutex<Option<mpsc::Sender<AudioHostCmd>>>, cmd: AudioHostCmd) {
    if let Ok(guard) = host_tx.lock() {
        if let Some(ref tx) = *guard {
            let _ = tx.send(cmd);
        }
    }
}

fn log_playback_memory_checkpoint_async(
    rt: &tokio::runtime::Handle,
    tel_gen: u64,
    active_voices: usize,
) {
    rt.spawn_blocking(move || {
        let mem = read_process_memory_mb();
        info!(
            "[RAM Checkpoint D] Active playback (gen={}, voices={}): PrivateWS={:.1} MB, WS={:.1} MB, Commit={:.1} MB",
            tel_gen, active_voices, mem.private_working_set_mb, mem.working_set_mb, mem.private_commit_mb
        );
    });
}

fn apply_db_write_cmd(db_mutex: &Mutex<Db>, cmd: DbWriteCmd) {
    let Ok(db) = db_mutex.lock() else {
        return;
    };
    match cmd {
        DbWriteCmd::SetCrossfadeMs(ms) => {
            if let Err(err) = db.set_crossfade_ms(ms) {
                warn!("failed to persist crossfade_ms={ms}: {err}");
            }
        }
        DbWriteCmd::SetCrossfadeStyle(style) => {
            if let Err(err) = db.set_crossfade_style(style) {
                warn!("failed to persist crossfade_style={}: {err}", style.as_str());
            }
        }
        DbWriteCmd::SetRepeatMode(mode) => {
            if let Err(err) = db.set_repeat_mode(mode) {
                warn!("failed to persist repeat_mode={}: {err}", mode.as_str());
            }
        }
        DbWriteCmd::SetShuffleEnabled(enabled) => {
            if let Err(err) = db.set_shuffle_enabled(enabled) {
                warn!("failed to persist shuffle_enabled={enabled}: {err}");
            }
        }
        DbWriteCmd::SetVolume(vol) => {
            if let Err(err) = db.set_volume(vol) {
                warn!("failed to persist volume={vol}: {err}");
            }
        }
        DbWriteCmd::SetAutoRadioEnabled(enabled) => {
            if let Err(err) = db.set_auto_radio_enabled(enabled) {
                warn!("failed to persist auto_radio_enabled={enabled}: {err}");
            }
        }
        DbWriteCmd::SetInstantPause(enabled) => {
            if let Err(err) = db.set_instant_pause(enabled) {
                warn!("failed to persist instant_pause={enabled}: {err}");
            }
        }
        DbWriteCmd::RecordPlay(track) => {
            if let Err(err) = db.record_play(&track) {
                warn!("failed to record play history: {err}");
            }
        }
        #[cfg(test)]
        DbWriteCmd::Flush(tx) => {
            let _ = tx.send(());
        }
    }
}

fn record_play_async(inner: &EngineInner, track: Track) {
    let _ = inner.db_tx.send(DbWriteCmd::RecordPlay(track));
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
) -> (Option<(u64, usize)>, MixerTelemetrySnapshot) {
    let mut should_notify_ui = false;
    let mut mem_checkpoint = None;

    if inner.host_paused_request.swap(false, Ordering::AcqRel) {
        st.desired_paused = true;
        st.snapshot.is_playing = false;
        st.host_active_reported = false;
        send_mixer_cmd(&inner.cmd_tx, MixerCmd::SetPaused(true));
        should_notify_ui = true;
    }

    if let Ok(mut err_guard) = inner.audio_thread_error.lock() {
        if let Some(err_msg) = err_guard.take() {
            st.snapshot.last_error = Some(err_msg);
            should_notify_ui = true;
        }
    }

    let tel = inner.telemetry.snapshot();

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
                    if tel.active_voice_count == 0 {
                        st.snapshot.is_playing = false;
                        st.snapshot.active_stream_preset = None;
                    }
                    should_notify_ui = true;
                }
            }
        }
    }

    let active_voices = tel.active_voice_count;
    let tel_gen = tel.active_generation;
    let tel_pos = tel.position_ms;
    let tel_paused = tel.is_master_paused;
    let tel_crossfading = tel.is_crossfading;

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

    let outgoing_gen_matches = st.snapshot.loading_track.is_some()
        && matches!(st.transition_gate, TransitionGate::PreparingIncoming { .. })
        && st
            .active_load
            .as_ref()
            .is_some_and(|l| l.generation_id == tel_gen);

    if (tel_gen == st.snapshot.generation_id || outgoing_gen_matches) && active_voices > 0 {
        st.snapshot.position_ms = tel_pos;
        st.snapshot.is_playing = !tel_paused && !st.desired_paused;
        if tel_gen == st.snapshot.generation_id
            && st.snapshot.is_playing
            && !st.snapshot.is_buffering
            && st.logged_playback_mem_gen != tel_gen
        {
            st.logged_playback_mem_gen = tel_gen;
            mem_checkpoint = Some((tel_gen, active_voices));
        }
    } else if active_voices == 0
        && !tel.has_pending_crossfade
        && !st.snapshot.is_buffering
        && st.pending_load.is_none()
    {
        let should_release = st.active_load.as_ref().is_some_and(|load| {
            load.generation_id == st.snapshot.generation_id
                && (tel_gen == st.snapshot.generation_id
                    || st.snapshot.last_error.is_some()
                    || load.cancel.is_cancelled())
        });
        if should_release {
            if let Some(done_load) = st.active_load.take() {
                done_load.cancel.cancel();
            }
            st.snapshot.active_stream_preset = None;
            should_notify_ui = true;
        }
    }

    if should_notify_ui {
        notify_ui(inner);
    }
    (mem_checkpoint, tel)
}

fn should_park_monitor(inner: &EngineInner) -> bool {
    if inner.host_paused_request.load(Ordering::Acquire) {
        return false;
    }
    if inner
        .audio_thread_error
        .lock()
        .is_ok_and(|g| g.is_some())
    {
        return false;
    }
    let Ok(st) = inner.state.lock() else {
        return true;
    };
    if st.pending_load.is_some() || st.snapshot.is_buffering {
        return false;
    }
    if st.desired_paused {
        return true;
    }
    let tel = inner.telemetry.snapshot();
    let has_playback = st.snapshot.is_playing
        || st.active_load.is_some()
        || tel.active_voice_count > 0
        || tel.has_pending_crossfade;
    !has_playback
}

fn spawn_monitor_loop(
    inner: Weak<EngineInner>,
    cancel: CancellationToken,
    wake: Arc<Notify>,
    rt: &tokio::runtime::Handle,
) {
    rt.spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_millis(50));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

        loop {
            let Some(strong) = inner.upgrade() else {
                break;
            };
            if should_park_monitor(&strong) {
                #[cfg(test)]
                strong.monitor_parked.store(true, Ordering::Release);
                drop(strong);
                tokio::select! {
                    _ = cancel.cancelled() => break,
                    _ = wake.notified() => {}
                }
                #[cfg(test)]
                if let Some(s) = inner.upgrade() {
                    s.monitor_parked.store(false, Ordering::Release);
                }
                interval.reset();
            } else {
                drop(strong);
                tokio::select! {
                    _ = cancel.cancelled() => break,
                    _ = wake.notified() => {
                        interval.reset();
                    }
                    _ = interval.tick() => {}
                }
            }
            let Some(strong) = inner.upgrade() else {
                break;
            };
            #[cfg(test)]
            strong.monitor_ticks.fetch_add(1, Ordering::AcqRel);
            monitor_tick(&strong);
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

/// Filters related tracks against existing queue IDs, recent play history IDs, and duplicates.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn filter_new_related_tracks(
    related: Vec<Track>,
    existing_queue: &[Track],
    recent_history_ids: &HashSet<u64>,
) -> Vec<Track> {
    let mut seen: HashSet<u64> = existing_queue.iter().map(|t| t.id).collect();
    seen.extend(recent_history_ids.iter().copied());
    let mut filtered = Vec::new();
    for track in related {
        if seen.insert(track.id) {
            filtered.push(track);
        }
    }
    filtered
}

fn spawn_auto_radio_related_fetch(inner: &Arc<EngineInner>, seed_id: u64, cancel: CancellationToken) {
    let inner_bg = Arc::clone(inner);
    inner.rt.spawn(async move {
        let recent_history_ids: HashSet<u64> = inner_bg
            .db
            .lock()
            .ok()
            .and_then(|db| db.list_play_history(50).ok())
            .map(|entries| entries.into_iter().map(|e| e.track_id).collect())
            .unwrap_or_default();

        let (existing_ids, existing_upcoming, fallback_seeds) = {
            let Ok(st) = inner_bg.state.lock() else {
                return;
            };
            let existing: HashSet<u64> = st
                .snapshot
                .queue
                .iter()
                .map(|t| t.id)
                .chain(std::iter::once(seed_id))
                .collect();
            let upcoming = st
                .snapshot
                .queue_index
                .map(|idx| st.snapshot.queue.len().saturating_sub(idx + 1))
                .unwrap_or(0);
            let mut seeds: Vec<u64> = st
                .snapshot
                .queue
                .iter()
                .rev()
                .map(|t| t.id)
                .filter(|&id| id != seed_id)
                .collect();
            seeds.extend(
                recent_history_ids
                    .iter()
                    .copied()
                    .take(10)
                    .filter(|&id| id != seed_id),
            );
            (existing, upcoming, seeds)
        };

        let sc = inner_bg.sc.clone();
        let cancel_req = cancel.clone();
        let fetched = crate::sc_api::fetch_auto_vibe_backfill(
            seed_id,
            &existing_ids,
            &recent_history_ids,
            existing_upcoming,
            &fallback_seeds,
            move |s, limit| {
                let sc = sc.clone();
                let cancel_req = cancel_req.clone();
                async move { sc.fetch_related_tracks(s, limit, &cancel_req).await }
            },
        )
        .await;

        if cancel.is_cancelled() {
            if let Ok(mut st) = inner_bg.state.lock() {
                if st
                    .related_fetch
                    .as_ref()
                    .is_some_and(|rf| rf.seed_track_id == seed_id)
                {
                    st.related_fetch = None;
                }
            }
            return;
        }

        let appended = match fetched {
            Ok((related, _first_raw)) => {
                let Ok(mut st) = inner_bg.state.lock() else {
                    return;
                };
                if let Some(ref mut rf) = st.related_fetch {
                    if rf.seed_track_id == seed_id {
                        rf.in_flight = false;
                    }
                }
                let still_seed = st.snapshot.auto_radio_enabled
                    && st
                        .snapshot
                        .active_track
                        .as_ref()
                        .is_some_and(|t| t.id == seed_id);
                if !still_seed {
                    false
                } else {
                    let mut seen: HashSet<u64> = st.snapshot.queue.iter().map(|t| t.id).collect();
                    let new_tracks: Vec<Track> = related
                        .into_iter()
                        .filter(|t| seen.insert(t.id))
                        .collect();
                    if new_tracks.is_empty() {
                        false
                    } else {
                        if let Some(ref mut orig) = st.unshuffled_queue {
                            orig.extend(new_tracks.clone());
                        }
                        let mut next_q = st.snapshot.queue.to_vec();
                        next_q.extend(new_tracks);
                        st.snapshot.queue = Arc::from(next_q);
                        true
                    }
                }
            }
            Err(err) => {
                warn!("auto-radio related tracks fetch failed for track {seed_id}: {err}");
                if let Ok(mut st) = inner_bg.state.lock() {
                    if let Some(ref mut rf) = st.related_fetch {
                        if rf.seed_track_id == seed_id {
                            rf.in_flight = false;
                        }
                    }
                }
                false
            }
        };

        if appended {
            notify_ui(&inner_bg);
            maybe_schedule_prefetch(&inner_bg);
        }
    });
}

/// Ensures Deck B (`prefetched_next`) is prefetching and arming the next track in `queue`
/// whenever Deck A (`active_load`) is playing and no foreground load is pending.
/// When at the last track and `auto_radio_enabled` is true, fetches `/tracks/{id}/related`
/// to extend the queue and arm Deck B automatically.
fn maybe_schedule_prefetch(inner: &Arc<EngineInner>) {
    enum ScheduleAction {
        None,
        PrefetchNext(
            (
                Arc<Mutex<PrefetchedDeck>>,
                Track,
                CancellationToken,
                Arc<Notify>,
            ),
        ),
        FetchRelated {
            seed_id: u64,
            cancel: CancellationToken,
        },
    }

    let action = {
        let Ok(mut st) = inner.state.lock() else {
            return;
        };
        if st.active_load.is_none() || st.pending_load.is_some() || st.desired_paused {
            return;
        }
        let next_entry = resolve_next_queue_index(
            st.snapshot.queue.len(),
            st.snapshot.queue_index,
            st.snapshot.repeat_mode,
            false,
        )
        .and_then(|next_idx| {
            st.snapshot
                .queue
                .get(next_idx)
                .cloned()
                .map(|t| (next_idx, t))
        });

        if let Some((next_idx, next_track)) = next_entry {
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
                ScheduleAction::None
            } else {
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
                ScheduleAction::PrefetchNext((pf, next_track, cancel, ready_notify))
            }
        } else {
            if st.prefetched_next.is_some() {
                st.cancel_prefetch();
            }
            let at_end = st
                .snapshot
                .queue_index
                .is_some_and(|idx| idx + 1 >= st.snapshot.queue.len());
            if st.snapshot.auto_radio_enabled && at_end {
                if let Some(seed_id) = st.snapshot.active_track.as_ref().map(|t| t.id) {
                    let skip = st.related_fetch.as_ref().is_some_and(|rf| {
                        rf.seed_track_id == seed_id
                            && (rf.in_flight
                                || rf.last_attempt_at.elapsed() < RELATED_FETCH_RETRY_BACKOFF)
                    });
                    if !skip {
                        if let Some(prev_rf) = st.related_fetch.take() {
                            prev_rf.cancel.cancel();
                        }
                        let cancel = CancellationToken::new();
                        st.related_fetch = Some(RelatedFetchState {
                            seed_track_id: seed_id,
                            cancel: cancel.clone(),
                            in_flight: true,
                            last_attempt_at: Instant::now(),
                        });
                        ScheduleAction::FetchRelated { seed_id, cancel }
                    } else {
                        ScheduleAction::None
                    }
                } else {
                    ScheduleAction::None
                }
            } else {
                ScheduleAction::None
            }
        }
    };

    let (pf, track, cancel, ready_notify) = match action {
        ScheduleAction::None => return,
        ScheduleAction::FetchRelated { seed_id, cancel } => {
            spawn_auto_radio_related_fetch(inner, seed_id, cancel);
            return;
        }
        ScheduleAction::PrefetchNext(parts) => parts,
    };
    // Near the track end Deck B must never wait behind a foreground fill, or the outgoing
    // track reaches EOF before the incoming one is armed.
    let prefetch_yield = {
        let st = inner.state.lock().ok();
        let urgent = st.is_some_and(|st| {
            st.snapshot.duration_ms > 0
                && st.snapshot.duration_ms.saturating_sub(st.snapshot.position_ms)
                    <= u64::from(st.snapshot.crossfade_ms) + PREFETCH_URGENT_LEAD_MS
        });
        (!urgent).then(|| Arc::clone(&inner.active_filling_count))
    };
    let inner_bg = Arc::clone(inner);
    inner.rt.spawn(async move {
        let voice2_mem_before = if !VOICE2_RAM_LOGGED.load(Ordering::Acquire) {
            Some(read_process_memory_mb())
        } else {
            None
        };
        let target_rate = inner_bg.current_sample_rate();
        let verified = try_start_local_or_network_decoder(
            &inner_bg,
            &track,
            0,
            0,
            target_rate,
            None,
            PREFETCH_COMPRESSED_BUFFER_BYTES,
            false,
            true,
            prefetch_yield,
            cancel.clone(),
        )
        .await;

        if cancel.is_cancelled() {
            ready_notify.notify_waiters();
            return;
        }

        match verified {
            Ok((session, decoded)) => {
                let voice = Box::new(
                    Voice::new(
                        0,
                        decoded.pcm_rx,
                        decoded.eof,
                        decoded.start_offset_frames,
                        track.duration_ms,
                    )
                    .with_sample_rate(target_rate),
                );
                if let Some(mem_before) = voice2_mem_before {
                    maybe_log_voice2_ram_checkpoint("deck_b_prefetch", 0, mem_before);
                }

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
                    inner_bg.wake_monitor();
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

#[allow(clippy::too_many_arguments)]
async fn try_start_local_or_network_decoder(
    inner: &EngineInner,
    track: &Track,
    generation_id: u64,
    seek_ms: u64,
    dst_sample_rate: u32,
    preferred_session: Option<Arc<TrackStreamSession>>,
    compressed_buffer_bytes: usize,
    is_seek: bool,
    is_prefetch: bool,
    yield_while: Option<Arc<AtomicUsize>>,
    cancel: CancellationToken,
) -> Result<(Arc<TrackStreamSession>, DecodedVoiceStream), String> {
    let index_opt = inner.download_index.lock().ok().and_then(|g| g.clone());
    let mut fallback_track_owned: Option<Track> = None;
    let mut fell_back_from_local = false;

    if let Some(ref index) = index_opt {
        if let Some(entry) = index.get(track.id) {
            match spawn_local_file_decoder_verified(
                &inner.rt,
                entry.audio_path.clone(),
                entry.mime.clone(),
                seek_ms,
                dst_sample_rate,
                is_seek,
                is_prefetch,
                cancel.clone(),
            )
            .await
            {
                Ok(decoded) => {
                    info!(
                        track_id = track.id,
                        path = %entry.audio_path.display(),
                        seek_ms,
                        sample_rate = decoded.probed_sample_rate,
                        "starting playback (source=local_file)"
                    );
                    let session = Arc::new(TrackStreamSession::new_local(
                        track.id,
                        entry.mime,
                        entry.preset,
                    ));
                    return Ok((session, decoded));
                }
                Err(err) => {
                    if cancel.is_cancelled() {
                        return Err("cancelled".to_string());
                    }
                    let file_intact = std::fs::metadata(&entry.audio_path)
                        .is_ok_and(|m| m.is_file() && m.len() > 0);
                    if seek_ms > 0
                        && file_intact
                        && err.contains("ended before producing decodable audio")
                    {
                        warn!(
                            track_id = track.id,
                            path = %entry.audio_path.display(),
                            seek_ms,
                            error = %err,
                            "local offline audio seek reached EOF while file is intact; preserving download"
                        );
                        return Err(err);
                    }
                    warn!(
                        track_id = track.id,
                        path = %entry.audio_path.display(),
                        error = %err,
                        "local offline audio missing or unreadable; reconciling stale download and falling back to network"
                    );
                    fell_back_from_local = true;
                    index.remove(track.id);
                    let stale_cb = inner
                        .on_stale_download
                        .lock()
                        .ok()
                        .and_then(|g| g.clone());
                    if let Some(cb) = stale_cb {
                        cb(track.id);
                    }
                    if track.transcodings.is_empty() {
                        if let Ok(mut fetched) = inner.sc.fetch_tracks_by_ids(&[track.id], &cancel).await {
                            if let Some(hydrated) = fetched.pop() {
                                if !hydrated.transcodings.is_empty() {
                                    fallback_track_owned = Some(hydrated);
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    let net_track = fallback_track_owned.as_ref().unwrap_or(track);
    let effective_pref = if fell_back_from_local {
        None
    } else {
        preferred_session.filter(|s| !s.stream_info.url.is_empty())
    };
    start_track_decoder_with_options(
        inner.sc.clone(),
        &inner.rt,
        net_track,
        generation_id,
        seek_ms,
        dst_sample_rate,
        effective_pref,
        compressed_buffer_bytes,
        is_seek,
        is_prefetch,
        yield_while,
        cancel,
    )
    .await
}

/// Immediately promotes armed Deck B (`prefetched_next`) into active simultaneous dual-deck
/// transition at 0ms latency if `prefetched_next` matches `target_idx` in `queue`.
fn try_trigger_prefetched_transition(
    inner: &Arc<EngineInner>,
    target_idx: usize,
    is_auto_advance: bool,
    claimed: Option<(u64, bool)>,
) -> bool {
    struct ArmedHandoff {
        track: Track,
        params: AutoMixParams,
        ensure_stream: bool,
        prev_cancel: Option<CancellationToken>,
    }

    let handoff = {
        let Ok(mut st) = inner.state.lock() else {
            return false;
        };
        if let Some((expected_gen, _)) = claimed {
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

        let had_pending = if let Some(pending) = st.pending_load.take() {
            pending.cancel.cancel();
            true
        } else {
            false
        };
        st.transition_gate = TransitionGate::Idle;
        st.outro_silence_started_at = None;

        let is_rapid_skip = if !is_auto_advance {
            if let Some((_, claimed_rapid)) = claimed {
                claimed_rapid
            } else {
                st.detect_and_mark_manual_switch(had_pending)
            }
        } else {
            false
        };

        let new_gen = claimed
            .map(|(g, _)| g)
            .unwrap_or_else(|| st.next_generation_id());
        voice.generation_id = new_gen;

        let prev_cancel = st.active_load.take().map(|l| l.cancel);
        st.snapshot.active_stream_preset = session_stream_preset(&session);
        st.active_session = Some(session);
        st.active_load = Some(ActiveMixerLoad {
            generation_id: new_gen,
            cancel: pf_cancel,
            has_audio,
            error,
            committed_at: Instant::now(),
        });

        if !is_auto_advance {
            st.desired_paused = false;
            inner.host_paused_request.store(false, Ordering::Release);
        } else {
            let _ = sync_state_from_telemetry(inner, &mut st);
        }
        let kind = if is_auto_advance {
            TransitionKind::AutoAdvance
        } else {
            TransitionKind::ManualSwitch
        };
        let params = compute_automix_params(
            kind,
            is_rapid_skip,
            st.snapshot.crossfade_ms,
            st.snapshot.crossfade_style,
            effective_transition_duration_ms(st.snapshot.duration_ms, target_track.duration_ms),
        );
        let voice_rate = if voice.sample_rate > 0 {
            voice.sample_rate
        } else {
            inner.current_sample_rate()
        };
        let should_trim_silence = params.crossfade_ms > MICRO_RAMP_MS
            && (is_auto_advance || (!is_rapid_skip && params.style == CrossfadeStyle::AutoDj));
        if should_trim_silence {
            voice.skip_leading_silence(voice_rate, MAX_LEADING_SILENCE_TRIM_MS);
        }
        let start_pos_ms = (voice.start_offset_frames * 1000) / u64::from(voice_rate.max(1));

        st.snapshot.active_track = Some(target_track.clone());
        st.snapshot.loading_track = None;
        st.snapshot.queue_index = Some(target_idx);
        st.pending_queue_index = None;
        st.snapshot.duration_ms = target_track.duration_ms;
        st.snapshot.position_ms = start_pos_ms;
        st.snapshot.generation_id = new_gen;
        st.snapshot.is_buffering = false;
        st.snapshot.is_playing = !st.desired_paused;
        st.snapshot.last_error = None;
        let ensure_stream = !st.desired_paused;
        if ensure_stream {
            st.host_active_reported = true;
            inner.host_paused_request.store(false, Ordering::Release);
            if prev_cancel.is_some() && params.crossfade_ms > 0 {
                st.snapshot.is_crossfading = true;
            }
        }
        send_mixer_cmd(
            &inner.cmd_tx,
            MixerCmd::AutoMixTo {
                voice,
                crossfade_ms: params.crossfade_ms,
                style: params.style,
                loudness_match: params.loudness_match,
            },
        );
        if ensure_stream {
            send_mixer_cmd(&inner.cmd_tx, MixerCmd::SetPaused(false));
            send_host_cmd(&inner.host_tx, AudioHostCmd::EnsureStream);
        }

        ArmedHandoff {
            track: target_track,
            params,
            ensure_stream,
            prev_cancel,
        }
    };

    if let Some(prev_cancel) = handoff.prev_cancel {
        let align_headroom = if handoff.params.style == CrossfadeStyle::AutoDj
            && handoff.params.crossfade_ms > MICRO_RAMP_MS
        {
            AUTO_DJ_MAX_ALIGN_DELAY_MS
        } else {
            0
        };
        cancel_outgoing_after_fade(
            &inner.rt,
            inner.monitor_cancel.clone(),
            prev_cancel,
            handoff
                .params
                .crossfade_ms
                .max(MICRO_RAMP_MS)
                .saturating_add(align_headroom),
            !handoff.ensure_stream,
        );
    }

    notify_ui(inner);
    inner.wake_monitor();
    record_play_async(inner, handoff.track);
    maybe_schedule_prefetch(inner);
    true
}

fn monitor_tick(inner: &Arc<EngineInner>) {
    enum TickAction {
        None {
            notify: bool,
        },
        EnsurePrefetch,
        ReconfigureSampleRate {
            track: Track,
            pos_ms: u64,
        },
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
        let (mem_checkpoint, tel) = sync_state_from_telemetry(inner, &mut st);

        let cur_rate = inner.current_sample_rate();
        let rate_changed = cur_rate != st.last_synced_sample_rate;
        if rate_changed {
            st.last_synced_sample_rate = cur_rate;
            st.cancel_prefetch();
        }

        let act = if rate_changed
            && st.active_load.is_some()
            && st.pending_load.is_none()
            && !st.snapshot.is_buffering
        {
            if let Some(track) = st.snapshot.active_track.clone() {
                TickAction::ReconfigureSampleRate {
                    track,
                    pos_ms: st.snapshot.position_ms,
                }
            } else {
                TickAction::None { notify: false }
            }
        } else if st.snapshot.active_track.is_none() || st.pending_load.is_some() {
            TickAction::None { notify: false }
        } else if st.desired_paused {
            st.outro_silence_started_at = None;
            TickAction::None { notify: false }
        } else {
            let active_voices = tel.active_voice_count;
            let tel_gen = tel.active_generation;
            let tel_eof = tel.active_voice_eof;
            let active_rms = tel.active_voice_rms;
            let cur_gen = st.snapshot.generation_id;
            let duration_ms = st.snapshot.duration_ms;
            let pos_ms = st.snapshot.position_ms;
            let crossfade_ms = st.snapshot.crossfade_ms;
            let remaining_ms = duration_ms.saturating_sub(pos_ms);

            let next_entry = resolve_next_queue_index(
                st.snapshot.queue.len(),
                st.snapshot.queue_index,
                st.snapshot.repeat_mode,
                false,
            )
            .and_then(|next_idx| {
                st.snapshot
                    .queue
                    .get(next_idx)
                    .cloned()
                    .map(|t| (next_idx, t))
            });

            let next_duration_ms = next_entry.as_ref().map_or(0, |(_, t)| t.duration_ms);
            let effective_crossfade_ms = clamp_crossfade_for_track_duration(
                crossfade_ms,
                effective_transition_duration_ms(duration_ms, next_duration_ms),
            );

            let active_voice_finished = tel_gen == cur_gen
                && active_voices == 0
                && !st.snapshot.is_buffering
                && tel_eof;

            // Decoded tail covers metadata-vs-decoded duration drift: once the decoder hit EOF,
            // start the overlap when only `effective_crossfade_ms` of real audio remains.
            let tail_ms_plus1 = tel.active_voice_tail_ms_plus1;
            let decoded_tail_hit = tail_ms_plus1 > 0
                && tel_gen == cur_gen
                && active_voices > 0
                && pos_ms > 0
                && tail_ms_plus1 - 1 <= u64::from(effective_crossfade_ms);
            let crossfade_window_hit = decoded_tail_hit
                || (duration_ms > 0
                    && tel_gen == cur_gen
                    && active_voices > 0
                    && pos_ms > 0
                    && remaining_ms <= u64::from(effective_crossfade_ms));

            let outro_lead_ms = u64::from(effective_crossfade_ms)
                .saturating_add(12_000)
                .min(duration_ms / 2);
            let near_eof = effective_crossfade_ms > 0
                && duration_ms > 0
                && tel_gen == cur_gen
                && active_voices > 0
                && pos_ms > 1_000
                && remaining_ms <= outro_lead_ms;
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
                    st.snapshot.active_stream_preset = None;
                }
                if !st.snapshot.is_playing
                    && st.active_load.is_none()
                    && st.pending_load.is_none()
                    && st.host_active_reported
                {
                    st.host_active_reported = false;
                    send_host_cmd(&inner.host_tx, AudioHostCmd::SetPlaybackActive(false));
                }
                let should_auto_radio = !active_voice_finished
                    && st.snapshot.auto_radio_enabled
                    && st.active_load.is_some()
                    && st
                        .snapshot
                        .queue_index
                        .is_some_and(|idx| idx + 1 >= st.snapshot.queue.len())
                    && st.snapshot.active_track.as_ref().is_some_and(|active| {
                        !st.related_fetch.as_ref().is_some_and(|rf| {
                            rf.seed_track_id == active.id
                                && (rf.in_flight
                                    || rf.last_attempt_at.elapsed() < RELATED_FETCH_RETRY_BACKOFF)
                        })
                    });
                if should_auto_radio {
                    TickAction::EnsurePrefetch
                } else {
                    TickAction::None { notify }
                }
            }
        };
        (act, mem_checkpoint)
    };

    if let Some((gen_id, voices)) = mem_checkpoint {
        log_playback_memory_checkpoint_async(&inner.rt, gen_id, voices);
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
        TickAction::ReconfigureSampleRate { track, pos_ms } => {
            let engine = AudioEngine {
                inner: Arc::clone(inner),
            };
            engine.start_track_playback(track, pos_ms, TransitionKind::Seek, None);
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

            let engine = AudioEngine {
                inner: Arc::clone(inner),
            };
            engine.start_track_playback(next_track, 0, TransitionKind::AutoAdvance, Some(next_idx));
        }
    }
}

enum AudioHostCmd {
    EnsureStream,
    SetPlaybackActive(bool),
    SyncPauseTimer,
    DeviceLost,
    Shutdown,
}

#[allow(dead_code)]
struct OpenedDeviceInfo {
    id: String,
    sample_rate: u32,
    channels: u16,
}

trait AudioOutputBackend {
    fn default_device_id(&mut self) -> Option<String>;
    fn open_default_device(
        &mut self,
        mixer_slot: &Arc<Mutex<Option<MultiVoiceMixer>>>,
        lost: &Arc<AtomicBool>,
        host_tx: &mpsc::Sender<AudioHostCmd>,
    ) -> Result<OpenedDeviceInfo, String>;
    fn pause_stream(&mut self) -> Result<(), String>;
    fn play_stream(&mut self) -> Result<(), String>;
    fn close_device(&mut self);
    fn is_open(&self) -> bool;
}

/// Caps surround output devices to stereo so the Windows mixer spreads stereo cleanly.
#[inline]
fn output_channels(default_channels: u16) -> u16 {
    default_channels.min(2)
}

/// Returns a stable, leak-free identifier for `d` across repeated polling on Windows WASAPI.
fn device_id(d: &cpal::Device) -> Option<String> {
    #[cfg(windows)]
    {
        use cpal::platform::DeviceInner;
        static KNOWN: Mutex<Vec<(cpal::Device, String)>> = Mutex::new(Vec::new());
        let same = |a: &cpal::Device, b: &cpal::Device| match (a.as_inner(), b.as_inner()) {
            (DeviceInner::Wasapi(a), DeviceInner::Wasapi(b)) => a == b,
            #[allow(unreachable_patterns)]
            _ => false,
        };
        let mut known = KNOWN
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((_, id)) = known.iter().find(|(k, _)| same(k, d)) {
            return Some(id.clone());
        }
        let id = format!("wasapi-{}", known.len());
        if matches!(d.as_inner(), DeviceInner::Wasapi(_)) {
            known.push((d.clone(), id.clone()));
        }
        Some(id)
    }
    #[cfg(not(windows))]
    d.name().ok()
}

struct MixerSlotGuard {
    slot: Arc<Mutex<Option<MultiVoiceMixer>>>,
    mixer: Option<MultiVoiceMixer>,
}

impl Drop for MixerSlotGuard {
    fn drop(&mut self) {
        if let Some(mixer) = self.mixer.take() {
            if let Ok(mut guard) = self.slot.lock() {
                *guard = Some(mixer);
            }
        }
    }
}

fn take_mixer_from_slot(
    slot: &Arc<Mutex<Option<MultiVoiceMixer>>>,
) -> Result<MultiVoiceMixer, String> {
    let waited = Instant::now();
    loop {
        if let Ok(mut guard) = slot.lock() {
            if let Some(mixer) = guard.take() {
                return Ok(mixer);
            }
        } else {
            return Err("audio mixer slot lock poisoned".to_string());
        }
        if waited.elapsed() > Duration::from_secs(1) {
            return Err("audio mixer still held by previous output stream".to_string());
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

struct AudioHostController<B: AudioOutputBackend> {
    backend: B,
    mixer_slot: Arc<Mutex<Option<MultiVoiceMixer>>>,
    host_tx: mpsc::Sender<AudioHostCmd>,
    active_sample_rate: Arc<AtomicU32>,
    audio_thread_error: Arc<Mutex<Option<String>>>,
    host_paused_request: Arc<AtomicBool>,
    instant_pause: Arc<AtomicBool>,
    ui_wakeup: Arc<Mutex<Option<UiWakeupCallback>>>,
    active_device_id: Option<String>,
    playing: bool,
    stream_paused: bool,
    lost: Arc<AtomicBool>,
    checked_at: Instant,
    idle_since: Option<Instant>,
    pause_at: Option<Instant>,
}

impl<B: AudioOutputBackend> AudioHostController<B> {
    #[allow(clippy::too_many_arguments)]
    fn new(
        backend: B,
        mixer_slot: Arc<Mutex<Option<MultiVoiceMixer>>>,
        host_tx: mpsc::Sender<AudioHostCmd>,
        active_sample_rate: Arc<AtomicU32>,
        audio_thread_error: Arc<Mutex<Option<String>>>,
        host_paused_request: Arc<AtomicBool>,
        instant_pause: Arc<AtomicBool>,
        ui_wakeup: Arc<Mutex<Option<UiWakeupCallback>>>,
    ) -> Self {
        Self {
            backend,
            mixer_slot,
            host_tx,
            active_sample_rate,
            audio_thread_error,
            host_paused_request,
            instant_pause,
            ui_wakeup,
            active_device_id: None,
            playing: false,
            stream_paused: false,
            lost: Arc::new(AtomicBool::new(false)),
            checked_at: Instant::now(),
            idle_since: None,
            pause_at: None,
        }
    }

    fn open_stream(&mut self) -> bool {
        let was_closed = !self.backend.is_open();
        self.checked_at = Instant::now();
        self.pause_at = None;
        self.stream_paused = false;
        self.backend.close_device();
        self.active_device_id = None;
        self.lost.store(false, Ordering::Relaxed);
        if was_closed {
            if let Ok(mut guard) = self.mixer_slot.lock() {
                if let Some(mixer) = guard.as_mut() {
                    mixer.arm_cold_start_fade();
                }
            }
        }
        match self
            .backend
            .open_default_device(&self.mixer_slot, &self.lost, &self.host_tx)
        {
            Ok(info) => {
                self.active_device_id = Some(info.id);
                self.active_sample_rate
                    .store(info.sample_rate.max(1), Ordering::Relaxed);
                true
            }
            Err(err_msg) => {
                warn!("cpal output stream open failed: {err_msg}");
                if let Ok(mut guard) = self.audio_thread_error.lock() {
                    *guard = Some(err_msg);
                }
                notify_ui_cb(&self.ui_wakeup);
                false
            }
        }
    }

    fn default_changed(&mut self) -> bool {
        self.checked_at = Instant::now();
        let want = self.backend.default_device_id();
        want.is_some() && want != self.active_device_id
    }

    fn pause_from_device_lost(&mut self) {
        // Wait briefly for `MixerSlotGuard::drop` to return `mixer` after `close_device()`.
        let waited = Instant::now();
        loop {
            if let Ok(mut guard) = self.mixer_slot.lock() {
                if let Some(mixer) = guard.as_mut() {
                    mixer.pause_immediately();
                    break;
                }
            } else {
                break;
            }
            if waited.elapsed() > Duration::from_millis(100) {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        self.playing = false;
        self.pause_at = None;
        self.stream_paused = false;
        self.idle_since = Some(Instant::now());
        self.host_paused_request.store(true, Ordering::Release);
        notify_ui_cb(&self.ui_wakeup);
    }

    fn resume_paused_stream(&mut self) {
        if self.stream_paused && self.backend.is_open() {
            if let Err(err) = self.backend.play_stream() {
                warn!("audio: output stream resume failed ({err}); reopening");
                self.open_stream();
            } else {
                self.stream_paused = false;
            }
        }
    }

    fn handle_command(&mut self, cmd: AudioHostCmd) -> bool {
        match cmd {
            AudioHostCmd::EnsureStream => {
                self.playing = true;
                self.idle_since = None;
                self.pause_at = None;
                if !self.backend.is_open()
                    || self.lost.load(Ordering::Relaxed)
                    || self.default_changed()
                {
                    self.open_stream();
                } else {
                    self.resume_paused_stream();
                }
                true
            }
            AudioHostCmd::SetPlaybackActive(active) => {
                self.playing = active;
                if active {
                    self.idle_since = None;
                    self.pause_at = None;
                    self.resume_paused_stream();
                } else {
                    if self.idle_since.is_none() {
                        self.idle_since = Some(Instant::now());
                    }
                    if self.backend.is_open() && !self.stream_paused && self.pause_at.is_none() {
                        let after = if self.instant_pause.load(Ordering::Relaxed) {
                            INSTANT_PAUSE_AFTER
                        } else {
                            PAUSE_AFTER
                        };
                        self.pause_at = Some(Instant::now() + after);
                    }
                }
                true
            }
            AudioHostCmd::SyncPauseTimer => true,
            AudioHostCmd::DeviceLost => {
                let was_id = self.active_device_id.clone();
                let was_playing = self.playing;
                self.pause_at = None;
                self.stream_paused = false;
                self.backend.close_device();
                self.active_device_id = None;
                let next_id = self.backend.default_device_id();
                let disappeared = was_playing && next_id != was_id;
                if disappeared {
                    info!(
                        "audio: output device disappeared ({was_id:?} -> {next_id:?}), pausing playback"
                    );
                    self.pause_from_device_lost();
                }
                if next_id.is_some() {
                    let opened = self.open_stream();
                    if was_playing && !disappeared && (!opened || self.active_device_id != was_id) {
                        info!("audio: output device failed to recover ({was_id:?}), pausing playback");
                        // Close any fallback stream first so `mixer` returns to `mixer_slot`
                        // before `pause_from_device_lost` calls `mixer.pause_immediately()`.
                        if opened {
                            self.backend.close_device();
                            self.active_device_id = None;
                        }
                        self.pause_from_device_lost();
                    }
                }
                true
            }
            AudioHostCmd::Shutdown => {
                self.pause_at = None;
                self.stream_paused = false;
                self.backend.close_device();
                self.active_device_id = None;
                false
            }
        }
    }

    fn handle_poll_tick(&mut self) {
        let now = Instant::now();
        self.pause_at = pause_due(self.pause_at, self.instant_pause.load(Ordering::Relaxed), now);
        if self.pause_at.is_some_and(|at| at <= now) {
            self.pause_at = None;
            if !self.playing && self.backend.is_open() && !self.stream_paused {
                if let Err(err) = self.backend.pause_stream() {
                    warn!("audio: output stream pause failed: {err}");
                } else {
                    self.stream_paused = true;
                }
            }
        }
        if self.playing
            && self.checked_at.elapsed() >= DEVICE_CHECK
            && !self.lost.load(Ordering::Relaxed)
            && ((!self.backend.is_open() && self.backend.default_device_id().is_some())
                || self.default_changed())
        {
            self.open_stream();
        }
        if self.playing {
            self.idle_since = None;
        } else if self.backend.is_open()
            && self.idle_since.get_or_insert_with(Instant::now).elapsed() >= IDLE_CLOSE
        {
            info!("audio: idle for {:?}, releasing output device", IDLE_CLOSE);
            self.pause_at = None;
            self.stream_paused = false;
            self.backend.close_device();
            self.active_device_id = None;
        }
    }

    fn next_timeout(&self) -> Duration {
        let base = if self.playing {
            DEVICE_CHECK
                .saturating_sub(self.checked_at.elapsed())
                .max(Duration::from_millis(10))
        } else if self.backend.is_open() {
            match self.idle_since {
                Some(since) => IDLE_CLOSE
                    .saturating_sub(since.elapsed())
                    .max(Duration::from_millis(10)),
                None => IDLE_CLOSE,
            }
        } else {
            Duration::from_secs(3600)
        };
        match self.pause_at {
            Some(at) => base.min(at.saturating_duration_since(Instant::now())),
            None => base,
        }
    }
}

struct CpalAudioBackend {
    stream: Option<cpal::Stream>,
}

impl CpalAudioBackend {
    fn new() -> Self {
        Self { stream: None }
    }

    fn probe_default_sample_rate() -> u32 {
        cpal::default_host()
            .default_output_device()
            .and_then(|d| d.default_output_config().ok())
            .map(|c| c.sample_rate().0.max(1))
            .unwrap_or(48_000)
    }
}

impl AudioOutputBackend for CpalAudioBackend {
    fn default_device_id(&mut self) -> Option<String> {
        cpal::default_host()
            .default_output_device()
            .and_then(|d| device_id(&d))
    }

    fn open_default_device(
        &mut self,
        mixer_slot: &Arc<Mutex<Option<MultiVoiceMixer>>>,
        lost: &Arc<AtomicBool>,
        host_tx: &mpsc::Sender<AudioHostCmd>,
    ) -> Result<OpenedDeviceInfo, String> {
        let host = cpal::default_host();
        let device = host
            .default_output_device()
            .ok_or_else(|| "no default audio output device found".to_string())?;
        let id =
            device_id(&device).ok_or_else(|| "failed to resolve output device id".to_string())?;

        let supported_config = device
            .default_output_config()
            .map_err(|e| format!("failed to query default output config: {e}"))?;

        let sample_format = supported_config.sample_format();
        let default_config: StreamConfig = supported_config.into();
        let device_rate = default_config.sample_rate.0.max(1);
        let default_channels = default_config.channels.max(1);
        let wanted_channels = output_channels(default_channels).max(1);

        let try_open = |cfg: &StreamConfig| -> Result<cpal::Stream, String> {
            let mut mixer = take_mixer_from_slot(mixer_slot)?;
            if mixer.active_voice_count() == 0 && mixer.sample_rate() != device_rate {
                mixer.reconfigure_sample_rate(device_rate);
            }
            let guard = MixerSlotGuard {
                slot: Arc::clone(mixer_slot),
                mixer: Some(mixer),
            };
            let lost_cb = Arc::clone(lost);
            let tx_cb = host_tx.clone();
            let err_fn = move |err: cpal::StreamError| {
                warn!("audio output stream error: {err}");
                if !lost_cb.swap(true, Ordering::Relaxed) {
                    let _ = tx_cb.send(AudioHostCmd::DeviceLost);
                }
            };
            let stream = match sample_format {
                SampleFormat::F32 => build_typed_stream::<f32>(&device, cfg, guard, err_fn)?,
                SampleFormat::I16 => build_typed_stream::<i16>(&device, cfg, guard, err_fn)?,
                SampleFormat::U16 => build_typed_stream::<u16>(&device, cfg, guard, err_fn)?,
                SampleFormat::I32 => build_typed_stream::<i32>(&device, cfg, guard, err_fn)?,
                SampleFormat::U8 => build_typed_stream::<u8>(&device, cfg, guard, err_fn)?,
                other => {
                    return Err(format!("unsupported audio output sample format: {other:?}"));
                }
            };
            stream
                .play()
                .map_err(|e| format!("failed to start audio output stream: {e}"))?;
            Ok(stream)
        };

        let (stream, used_channels) = if wanted_channels != default_channels {
            let stereo_cfg = StreamConfig {
                channels: wanted_channels,
                sample_rate: default_config.sample_rate,
                buffer_size: default_config.buffer_size,
            };
            match try_open(&stereo_cfg) {
                Ok(s) => {
                    info!("audio: {default_channels}-channel output device opened as stereo");
                    (s, wanted_channels)
                }
                Err(stereo_err) => {
                    warn!(
                        "audio: stereo open failed on {default_channels}-ch device ({stereo_err}); falling back to default config"
                    );
                    (try_open(&default_config)?, default_channels)
                }
            }
        } else {
            (try_open(&default_config)?, default_channels)
        };

        let sample_rate = default_config.sample_rate.0.max(1);
        info!(
            "audio: opened output device {:?} at {} Hz, {} channels, {:?}",
            id, sample_rate, used_channels, sample_format
        );
        self.stream = Some(stream);
        Ok(OpenedDeviceInfo {
            id,
            sample_rate,
            channels: used_channels,
        })
    }

    fn pause_stream(&mut self) -> Result<(), String> {
        if let Some(ref stream) = self.stream {
            stream
                .pause()
                .map_err(|e| format!("failed to pause audio output stream: {e}"))?;
        }
        Ok(())
    }

    fn play_stream(&mut self) -> Result<(), String> {
        if let Some(ref stream) = self.stream {
            stream
                .play()
                .map_err(|e| format!("failed to resume audio output stream: {e}"))?;
        }
        Ok(())
    }

    fn close_device(&mut self) {
        self.stream = None;
    }

    fn is_open(&self) -> bool {
        self.stream.is_some()
    }
}

fn run_audio_host_loop<B: AudioOutputBackend>(
    mut controller: AudioHostController<B>,
    host_rx: mpsc::Receiver<AudioHostCmd>,
) {
    loop {
        let timeout = controller.next_timeout();
        match host_rx.recv_timeout(timeout) {
            Ok(cmd) => {
                if !controller.handle_command(cmd) {
                    break;
                }
                while let Ok(next_cmd) = host_rx.try_recv() {
                    if !controller.handle_command(next_cmd) {
                        return;
                    }
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                controller.backend.close_device();
                break;
            }
        }
        controller.handle_poll_tick();
    }
}

#[cfg(test)]
fn spawn_headless_audio_host_for_test(
    sample_rate: u32,
    cmd_rx: HeapCons<MixerCmd>,
    telemetry: Arc<MixerTelemetry>,
    initial_volume: f32,
    dsp: Arc<DspParams>,
) -> Option<mpsc::Sender<AudioHostCmd>> {
    let (host_tx, host_rx) = mpsc::channel::<AudioHostCmd>();
    let block_frames = (sample_rate as usize / 100).max(64);

    let res = std::thread::Builder::new()
        .name("bong-test-audio".to_string())
        .stack_size(AUDIO_HOST_STACK_BYTES)
        .spawn(move || {
            let mut mixer = MultiVoiceMixer::new_with_dsp(
                sample_rate,
                cmd_rx,
                telemetry,
                initial_volume,
                dsp,
            );
            let mut scratch = vec![0.0_f32; block_frames * 2];
            loop {
                match host_rx.recv_timeout(Duration::from_millis(10)) {
                    Ok(AudioHostCmd::Shutdown) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    Ok(_) | Err(mpsc::RecvTimeoutError::Timeout) => {
                        mixer.process(&mut scratch);
                    }
                }
            }
        });

    res.ok().map(|_| host_tx)
}

#[allow(clippy::too_many_arguments)]
fn spawn_persistent_audio_host(
    cmd_rx: HeapCons<MixerCmd>,
    telemetry: Arc<MixerTelemetry>,
    initial_volume: f32,
    dsp: Arc<DspParams>,
    active_sample_rate: Arc<AtomicU32>,
    audio_thread_error: Arc<Mutex<Option<String>>>,
    host_paused_request: Arc<AtomicBool>,
    instant_pause: Arc<AtomicBool>,
    ui_wakeup: Arc<Mutex<Option<UiWakeupCallback>>>,
) -> (u32, Option<String>, Option<mpsc::Sender<AudioHostCmd>>) {
    let (init_tx, init_rx) = mpsc::sync_channel::<Result<u32, String>>(1);
    let (host_tx, host_rx) = mpsc::channel::<AudioHostCmd>();
    let thread_host_tx = host_tx.clone();

    let spawn_res = std::thread::Builder::new()
        .name("bong-audio-host".to_string())
        .stack_size(AUDIO_HOST_STACK_BYTES)
        .spawn(move || {
            let sample_rate = CpalAudioBackend::probe_default_sample_rate();
            active_sample_rate.store(sample_rate.max(1), Ordering::Relaxed);
            let mixer = MultiVoiceMixer::new_with_dsp(
                sample_rate,
                cmd_rx,
                telemetry,
                initial_volume,
                dsp,
            );
            let mixer_slot = Arc::new(Mutex::new(Some(mixer)));
            let _ = init_tx.send(Ok(sample_rate));

            let controller = AudioHostController::new(
                CpalAudioBackend::new(),
                mixer_slot,
                thread_host_tx,
                active_sample_rate,
                audio_thread_error,
                host_paused_request,
                instant_pause,
                ui_wakeup,
            );
            run_audio_host_loop(controller, host_rx);
        });

    if let Err(err) = spawn_res {
        return (
            48_000,
            Some(format!("failed to spawn audio host thread: {err}")),
            None,
        );
    }

    match init_rx.recv() {
        Ok(Ok(rate)) => (rate, None, Some(host_tx)),
        Ok(Err(err_msg)) => (48_000, Some(err_msg), None),
        Err(_) => (
            48_000,
            Some("audio host thread terminated during initialization".to_string()),
            None,
        ),
    }
}

struct StreamResampleState {
    resampler: Option<StereoResampler>,
    last_mixer_rate: u32,
    device_rate: u32,
    mixer_scratch: Vec<f32>,
    resampled_scratch: Vec<f32>,
    pending_stereo: Vec<f32>,
}

impl StreamResampleState {
    fn new(mixer_rate: u32, device_rate: u32) -> Self {
        let safe_device_rate = device_rate.max(1);
        let safe_mixer_rate = mixer_rate.max(1);
        let resampler = (safe_device_rate != safe_mixer_rate)
            .then(|| StereoResampler::new(safe_mixer_rate, 2, safe_device_rate));
        let (mixer_scratch, resampled_scratch, pending_stereo) = if resampler.is_some() {
            let src_cap = ((((4096_u64 * u64::from(safe_mixer_rate)) / u64::from(safe_device_rate))
                .max(4096) as usize)
                + 16)
                .min(16_384)
                * 2;
            let out_cap = (4096 + 64) * 2;
            (
                vec![0.0_f32; src_cap],
                Vec::with_capacity(out_cap),
                Vec::with_capacity(out_cap),
            )
        } else {
            (Vec::new(), Vec::new(), Vec::new())
        };
        Self {
            resampler,
            last_mixer_rate: safe_mixer_rate,
            device_rate: safe_device_rate,
            mixer_scratch,
            resampled_scratch,
            pending_stereo,
        }
    }

    fn render_stereo(
        &mut self,
        mixer: &mut MultiVoiceMixer,
        needed_samples: usize,
        stereo_scratch: &mut Vec<f32>,
    ) {
        if stereo_scratch.len() < needed_samples {
            stereo_scratch.resize(needed_samples, 0.0_f32);
        }
        mixer.drain_commands();
        let mixer_rate = mixer.sample_rate().max(1);
        if mixer_rate == self.device_rate {
            self.resampler = None;
            self.pending_stereo.clear();
            self.last_mixer_rate = mixer_rate;
            mixer.process(&mut stereo_scratch[..needed_samples]);
            return;
        }
        if self.resampler.is_none() || self.last_mixer_rate != mixer_rate {
            self.pending_stereo.clear();
            self.resampler = Some(StereoResampler::new(mixer_rate, 2, self.device_rate));
            self.last_mixer_rate = mixer_rate;
        }
        let Some(resampler) = self.resampler.as_mut() else {
            mixer.process(&mut stereo_scratch[..needed_samples]);
            return;
        };
        let ratio_pad = ((mixer_rate / self.device_rate) as usize).max(4) + 4;
        while self.pending_stereo.len() < needed_samples {
            let missing_frames = (needed_samples - self.pending_stereo.len()) / 2;
            let src_frames = ((missing_frames as u64 * u64::from(mixer_rate))
                / u64::from(self.device_rate))
            .max(1) as usize
                + ratio_pad;
            let src_samples = src_frames * 2;
            if self.mixer_scratch.len() < src_samples {
                self.mixer_scratch.resize(src_samples, 0.0_f32);
            }
            mixer.process(&mut self.mixer_scratch[..src_samples]);
            resampler.process(
                &self.mixer_scratch[..src_samples],
                &mut self.resampled_scratch,
            );
            self.pending_stereo
                .extend_from_slice(&self.resampled_scratch);
        }
        stereo_scratch[..needed_samples].copy_from_slice(&self.pending_stereo[..needed_samples]);
        self.pending_stereo.drain(..needed_samples);
    }
}

fn build_typed_stream<T>(
    device: &cpal::Device,
    config: &StreamConfig,
    mut mixer_guard: MixerSlotGuard,
    error_callback: impl FnMut(cpal::StreamError) + Send + 'static,
) -> Result<cpal::Stream, String>
where
    T: SizedSample + FromSample<f32>,
{
    let channels = usize::from(config.channels).max(1);
    let device_rate = config.sample_rate.0.max(1);
    let mixer_rate = mixer_guard
        .mixer
        .as_ref()
        .map_or(device_rate, MultiVoiceMixer::sample_rate);
    let mut resample_state = StreamResampleState::new(mixer_rate, device_rate);
    let mut stereo_scratch = vec![0.0_f32; 4096 * 2];

    device
        .build_output_stream(
            config,
            move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
                let Some(mixer) = mixer_guard.mixer.as_mut() else {
                    data.fill(T::EQUILIBRIUM);
                    return;
                };
                let frames = data.len() / channels;
                let needed = frames * 2;
                resample_state.render_stereo(mixer, needed, &mut stereo_scratch);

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
            error_callback,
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
    fn restored_idle_track_stays_silent_until_play_then_starts_playback() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("test tokio runtime");
        rt.block_on(async {
            let db = Db::open_in_memory().expect("in-memory db");
            db.set_cached_client_id("ValidCachedClientIdToken1234567890")
                .expect("seed client_id");
            let sc = ScClient::new(db.clone()).expect("sc client");
            let engine =
                AudioEngine::new_headless_for_test(sc, db, tokio::runtime::Handle::current(), 48_000);
            let track = Track {
                id: 42,
                title: "Last Played".into(),
                artist: "Bông".into(),
                duration_ms: 180_000,
                artwork_url: None,
                waveform_url: None,
                permalink_url: "https://soundcloud.com/bong/last".into(),
                transcodings: vec![],
            };
            engine.restore_idle_track(track);

            let snap = engine.snapshot();
            assert_eq!(snap.active_track.as_ref().map(|t| t.id), Some(42));
            assert_eq!(snap.duration_ms, 180_000);
            assert!(!snap.is_playing && !snap.is_buffering);
            assert_eq!((snap.generation_id, snap.active_voices), (0, 0));

            engine.seek(60_000);
            assert_eq!(engine.snapshot().generation_id, 0, "seek must not load audio while idle");

            engine.toggle_pause();
            let snap = engine.snapshot();
            assert!(snap.generation_id >= 1, "Play must start normal playback, not unpause");
            // The transcoding-less test track fails to load asynchronously, so `is_playing` races.
        });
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
                    waveform_url: None,
                    permalink_url: format!("https://soundcloud.com/bong/deck-{id}"),
                    transcodings: vec![Transcoding {
                        url: format!("http://{addr}/api/track_{id}"),
                        protocol: StreamProtocol::Progressive,
                        mime_type: "audio/wav".into(),
                        quality: "sq".into(),
                        snipped: false,
                        preset: None,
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
            assert_eq!(
                snap_after_next.position_ms, 0,
                "manual Next must not chop leading silence at 0ms"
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
                waveform_url: None,
                permalink_url: "https://soundcloud.com/bong/1".into(),
                transcodings: vec![Transcoding {
                    url: format!("http://{addr}/api/track_1"),
                    protocol: StreamProtocol::Progressive,
                    mime_type: "audio/wav".into(),
                    quality: "sq".into(),
                    snipped: false,
                    preset: None,
                }],
            };
            let track2 = Track {
                id: 2,
                title: "Deck B".into(),
                artist: "Bông".into(),
                duration_ms: 3_000,
                artwork_url: None,
                waveform_url: None,
                permalink_url: "https://soundcloud.com/bong/2".into(),
                transcodings: vec![Transcoding {
                    url: format!("http://{addr}/api/track_2"),
                    protocol: StreamProtocol::Progressive,
                    mime_type: "audio/wav".into(),
                    quality: "sq".into(),
                    snipped: false,
                    preset: None,
                }],
            };

            engine.play_track_now(track1);
            let mut deck_a_ready = false;
            for _ in 0..80 {
                let snap = engine.snapshot();
                if !snap.is_buffering && snap.active_voices == 1 && snap.position_ms >= 40 {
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
                mid_snap.active_track.as_ref().map(|t| t.id),
                Some(1),
                "active_track must remain outgoing Deck A during PreparingIncoming"
            );
            assert_eq!(
                mid_snap.loading_track.as_ref().map(|t| t.id),
                Some(2),
                "loading_track must carry incoming Deck B during PreparingIncoming"
            );
            assert!(
                mid_snap.position_ms > 0,
                "position_ms must keep tracking outgoing Deck A instead of snapping to 00:00"
            );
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
                    assert_eq!(snap.active_track.as_ref().map(|t| t.id), Some(2));
                    assert!(snap.loading_track.is_none());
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

    #[test]
    fn automix_params_respect_user_duration_and_style_on_auto_and_manual() {
        let long_track_ms = 180_000;

        // 1. Disabled Auto-Mix (0ms) -> 0ms instant cut (mixer enforces 20ms anti-click internally)
        for kind in [TransitionKind::AutoAdvance, TransitionKind::ManualSwitch] {
            let p0 = compute_automix_params(kind, false, 0, CrossfadeStyle::AutoDj, long_track_ms);
            assert_eq!(p0.crossfade_ms, 0);
            assert_eq!(p0.style, CrossfadeStyle::Smooth);
            assert!(!p0.loudness_match);
        }
        let prapid0 = compute_automix_params(
            TransitionKind::ManualSwitch,
            true,
            0,
            CrossfadeStyle::Linear,
            long_track_ms,
        );
        assert_eq!(prapid0.crossfade_ms, 0);

        // 2. AutoAdvance honors full user duration up to 20_000ms on normal tracks and all 3 styles.
        assert_eq!(MAX_CROSSFADE_MS, 20_000);
        for style in [
            CrossfadeStyle::AutoDj,
            CrossfadeStyle::Smooth,
            CrossfadeStyle::Linear,
        ] {
            for user_ms in [500, 800, 3_500, 9_000, 12_000, 16_000, 20_000] {
                let p = compute_automix_params(
                    TransitionKind::AutoAdvance,
                    false,
                    user_ms,
                    style,
                    long_track_ms,
                );
                assert_eq!(p.crossfade_ms, user_ms, "AutoAdvance must honor {user_ms}ms");
                assert_eq!(p.style, style, "AutoAdvance must honor {style:?}");
                assert!(!p.loudness_match);
            }
            let p_cap = compute_automix_params(
                TransitionKind::AutoAdvance,
                false,
                25_000,
                style,
                long_track_ms,
            );
            assert_eq!(p_cap.crossfade_ms, MAX_CROSSFADE_MS);
            assert_eq!(p_cap.style, style);

            // Short-track overlap cap (<= 40% of track duration): never triggers premature/negative start.
            let p_30s = compute_automix_params(
                TransitionKind::AutoAdvance,
                false,
                20_000,
                style,
                30_000,
            );
            assert_eq!(p_30s.crossfade_ms, 12_000, "30s track caps 20s Auto-Mix at 40% (12s)");

            let p_10s = compute_automix_params(
                TransitionKind::AutoAdvance,
                false,
                20_000,
                style,
                10_000,
            );
            assert_eq!(p_10s.crossfade_ms, 4_000, "10s track caps 20s Auto-Mix at 40% (4s)");

            let p_asym = compute_automix_params(
                TransitionKind::AutoAdvance,
                false,
                20_000,
                style,
                effective_transition_duration_ms(180_000, 10_000),
            );
            assert_eq!(p_asym.crossfade_ms, 4_000, "asymmetric short incoming caps at 40%");

            // ManualSwitch (Next / Prev / Click / Prev restart to 00:00):
            // Smooth & Linear stay capped at MANUAL_SWITCH_MAX_CROSSFADE_MS (1_500ms);
            // AutoDj uses extended AUTO_DJ_MANUAL_MAX_CROSSFADE_MS (5_500ms).
            assert_eq!(MANUAL_SWITCH_MAX_CROSSFADE_MS, 1_500);
            assert_eq!(AUTO_DJ_MANUAL_MAX_CROSSFADE_MS, 5_500);
            let manual_cases: &[(u32, u32)] = match style {
                CrossfadeStyle::AutoDj => &[
                    (500, 500),
                    (800, 800),
                    (1_500, 1_500),
                    (3_500, 3_500),
                    (5_500, AUTO_DJ_MANUAL_MAX_CROSSFADE_MS),
                    (9_000, AUTO_DJ_MANUAL_MAX_CROSSFADE_MS),
                    (12_000, AUTO_DJ_MANUAL_MAX_CROSSFADE_MS),
                    (20_000, AUTO_DJ_MANUAL_MAX_CROSSFADE_MS),
                ],
                CrossfadeStyle::Smooth | CrossfadeStyle::Linear => &[
                    (500, 500),
                    (800, 800),
                    (1_500, 1_500),
                    (3_500, MANUAL_SWITCH_MAX_CROSSFADE_MS),
                    (9_000, MANUAL_SWITCH_MAX_CROSSFADE_MS),
                    (12_000, MANUAL_SWITCH_MAX_CROSSFADE_MS),
                    (20_000, MANUAL_SWITCH_MAX_CROSSFADE_MS),
                ],
            };
            for &(user_ms, expected_ms) in manual_cases {
                let p = compute_automix_params(
                    TransitionKind::ManualSwitch,
                    false,
                    user_ms,
                    style,
                    long_track_ms,
                );
                assert_eq!(
                    p.crossfade_ms, expected_ms,
                    "ManualSwitch ({style:?}) with user_ms={user_ms} must resolve to {expected_ms}ms"
                );
                assert_eq!(p.style, style, "ManualSwitch must honor {style:?}");
                assert!(!p.loudness_match);
            }

            // ManualSwitch also respects <= 40% short-track duration cap.
            let p_manual_short = compute_automix_params(
                TransitionKind::ManualSwitch,
                false,
                9_000,
                style,
                10_000,
            );
            let expected_short = match style {
                CrossfadeStyle::AutoDj => 4_000,
                CrossfadeStyle::Smooth | CrossfadeStyle::Linear => 1_500,
            };
            assert_eq!(
                p_manual_short.crossfade_ms, expected_short,
                "ManualSwitch ({style:?}) on 10s track must respect 40% cap"
            );
        }

        // 3. Rapid / stacked consecutive skip -> 550ms equal-power/smooth cap (never expanding shorter user setting or short track cap)
        assert_eq!(RAPID_SKIP_CROSSFADE_MS, 550);
        let prapid = compute_automix_params(
            TransitionKind::ManualSwitch,
            true,
            20_000,
            CrossfadeStyle::AutoDj,
            long_track_ms,
        );
        assert_eq!(prapid.crossfade_ms, RAPID_SKIP_CROSSFADE_MS);
        assert_eq!(prapid.style, CrossfadeStyle::Smooth);

        let prapid_short = compute_automix_params(
            TransitionKind::ManualSwitch,
            true,
            100,
            CrossfadeStyle::Linear,
            long_track_ms,
        );
        assert_eq!(prapid_short.crossfade_ms, 100);
        assert_eq!(prapid_short.style, CrossfadeStyle::Smooth);

        // Very short track (1,000ms) clamps 550ms rapid crossfade to 40% (400ms).
        let prapid_short_track = compute_automix_params(
            TransitionKind::ManualSwitch,
            true,
            3_500,
            CrossfadeStyle::AutoDj,
            1_000,
        );
        assert_eq!(prapid_short_track.crossfade_ms, 400);
        assert_eq!(prapid_short_track.style, CrossfadeStyle::Smooth);

        // 4. Bidirectional Seek -> 200ms Smooth crossfade, Pause fade at 250ms (instant = 5ms).
        let pseek = compute_automix_params(
            TransitionKind::Seek,
            false,
            20_000,
            CrossfadeStyle::AutoDj,
            long_track_ms,
        );
        assert_eq!(pseek.crossfade_ms, SEEK_CROSSFADE_MS);
        assert_eq!(pseek.crossfade_ms, 200);
        assert_eq!(pseek.style, CrossfadeStyle::Smooth);
        assert!(!pseek.loudness_match);
        assert_eq!(PAUSE_FADE_MS, 250);
        assert_eq!(INSTANT_FADE_MS, 5);
        assert_eq!(PAUSE_AFTER, Duration::from_millis(310));
        assert_eq!(INSTANT_PAUSE_AFTER, Duration::from_millis(65));
    }

    #[test]
    fn symmetric_manual_prev_next_and_prev_restart_at_zero_apply_automix() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("test tokio runtime");

        rt.block_on(async {
            let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
            let addr = listener.local_addr().expect("addr");
            let wav = Arc::new(make_test_wav_48k(0, 48_000 * 8, 440.0));
            let gate_open = Arc::new(AtomicBool::new(true));
            let gate_notify = Arc::new(tokio::sync::Notify::new());
            let srv_cancel = CancellationToken::new();

            let srv_cancel_bg = srv_cancel.clone();
            let wav_c = Arc::clone(&wav);
            let gate_open_c = Arc::clone(&gate_open);
            let gate_notify_c = Arc::clone(&gate_notify);
            tokio::spawn(async move {
                loop {
                    let accepted = tokio::select! {
                        _ = srv_cancel_bg.cancelled() => break,
                        res = listener.accept() => res,
                    };
                    let Ok((mut sock, _)) = accepted else { break };
                    let wav_c = Arc::clone(&wav_c);
                    let gate_open_c = Arc::clone(&gate_open_c);
                    let gate_notify_c = Arc::clone(&gate_notify_c);
                    tokio::spawn(async move {
                        let mut buf = [0u8; 2048];
                        while let Ok(n) = sock.read(&mut buf).await {
                            if n == 0 { break; }
                            let req = String::from_utf8_lossy(&buf[..n]);
                            let path = req
                                .lines()
                                .next()
                                .and_then(|l| l.split_whitespace().nth(1))
                                .unwrap_or("/");
                            if let Some(rest) = path.strip_prefix("/api/t_") {
                                let id_str = rest.split('?').next().unwrap_or("1");
                                if id_str == "2" {
                                    while !gate_open_c.load(Ordering::Acquire) {
                                        gate_notify_c.notified().await;
                                    }
                                }
                                let body = format!(r#"{{"url":"http://{addr}/media/{id_str}.wav"}}"#);
                                let resp = format!(
                                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
                                    body.len(),
                                    body
                                );
                                let _ = sock.write_all(resp.as_bytes()).await;
                            } else if path.starts_with("/media/") {
                                let hdr = format!(
                                    "HTTP/1.1 200 OK\r\nContent-Type: audio/wav\r\nContent-Length: {}\r\n\r\n",
                                    wav_c.len()
                                );
                                let _ = sock.write_all(hdr.as_bytes()).await;
                                let _ = sock.write_all(&wav_c).await;
                            }
                        }
                    });
                }
            });

            let db = Db::open_in_memory().expect("db");
            db.set_cached_client_id("ValidCachedClientIdToken1234567890")
                .expect("seed client_id");
            let sc = ScClient::new(db.clone()).expect("sc");
            let engine = AudioEngine::new_headless_for_test(sc, db, rt.handle().clone(), 48_000);
            // Configure 1,200 ms + AutoDj (> 400 ms old manual override) to verify full duration is honored.
            engine.set_crossfade_ms(1_200);
            engine.set_crossfade_style(CrossfadeStyle::AutoDj);

            let make_track = |id: u64| Track {
                id,
                title: format!("Sync {id}"),
                artist: "Bông".into(),
                duration_ms: 8_000,
                artwork_url: None,
                waveform_url: None,
                permalink_url: format!("https://soundcloud.com/bong/sync-{id}"),
                transcodings: vec![Transcoding {
                    url: format!("http://{addr}/api/t_{id}"),
                    protocol: StreamProtocol::Progressive,
                    mime_type: "audio/wav".into(),
                    quality: "sq".into(),
                    snipped: false,
                    preset: None,
                }],
            };

            // Gate track 2 BEFORE setting queue so prefetch/load waits while track 1 plays.
            gate_open.store(false, Ordering::Release);
            engine.set_queue_and_play(vec![make_track(1), make_track(2)], 0);

            let mut t1_ready = false;
            for _ in 0..80 {
                let s = engine.snapshot();
                if !s.is_buffering && s.active_voices == 1 && s.active_track.as_ref().map(|t| t.id) == Some(1) {
                    t1_ready = true;
                    break;
                }
                tokio::time::sleep(Duration::from_millis(15)).await;
            }
            assert!(t1_ready, "Track 1 failed to start");

            // 1. Next while Track 2 is gated: UI active_track AND queue_index stay on Track 1 until commit.
            tokio::time::sleep(Duration::from_millis(650)).await;
            engine.next();
            tokio::time::sleep(Duration::from_millis(60)).await;
            let pre_commit = engine.snapshot();
            assert_eq!(pre_commit.active_track.as_ref().map(|t| t.id), Some(1));
            assert_eq!(
                pre_commit.queue_index,
                Some(0),
                "queue_index must stay synced to Deck A until Deck B begins audible playback"
            );
            assert_eq!(pre_commit.loading_track.as_ref().map(|t| t.id), Some(2));
            assert_eq!(pre_commit.active_voices, 1);

            // Release Track 2 -> overlaps Track 1 for full configured Auto-Mix (still overlapping past 500 ms!).
            gate_open.store(true, Ordering::Release);
            gate_notify.notify_waiters();
            let mut saw_next_overlap = false;
            for _ in 0..100 {
                let s = engine.snapshot();
                if !s.is_buffering
                    && s.active_track.as_ref().map(|t| t.id) == Some(2)
                    && s.queue_index == Some(1)
                    && s.is_crossfading
                    && s.active_voices >= 2
                {
                    saw_next_overlap = true;
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            assert!(
                saw_next_overlap,
                "Next must trigger smooth Auto-Mix overlap with exact UI sync"
            );
            tokio::time::sleep(Duration::from_millis(550)).await;
            let mid_next = engine.snapshot();
            assert!(
                mid_next.is_crossfading && mid_next.active_voices >= 2,
                "Next manual switch must honor configured 1200ms Auto-Mix (not cut at 400ms)"
            );

            // Wait until Track 1 finishes fading out so Track 2 is steady.
            let mut settled_after_next = false;
            for _ in 0..200 {
                let s = engine.snapshot();
                if s.active_voices == 1 && !s.is_crossfading {
                    settled_after_next = true;
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            assert!(settled_after_next, "Track 1 did not finish fading out after Next");

            // 1b. Prev when past 3s on Track 2 -> restarts Track 2 at 00:00 with full configured Auto-Mix!
            engine.seek(4_000);
            let mut seeked_past_3s = false;
            for _ in 0..100 {
                let s = engine.snapshot();
                if !s.is_buffering
                    && s.active_voices == 1
                    && !s.is_crossfading
                    && s.position_ms >= 3_500
                {
                    seeked_past_3s = true;
                    break;
                }
                tokio::time::sleep(Duration::from_millis(15)).await;
            }
            assert!(seeked_past_3s, "Track 2 failed to seek past 3000ms");

            let gen_before_pos_restart = engine.snapshot().generation_id;
            engine.prev();
            let mut saw_pos_restart_overlap = false;
            for _ in 0..100 {
                let s = engine.snapshot();
                if !s.is_buffering
                    && s.confirmed_generation_id > gen_before_pos_restart
                    && s.active_track.as_ref().map(|t| t.id) == Some(2)
                    && s.queue_index == Some(1)
                    && s.is_crossfading
                    && s.active_voices >= 2
                {
                    saw_pos_restart_overlap = true;
                    assert!(
                        s.position_ms < 500,
                        "Prev restart (>3s) must reset position to 00:00, got {} ms",
                        s.position_ms
                    );
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            assert!(
                saw_pos_restart_overlap,
                "Prev restart (>3s) must smoothly crossfade Track 2 back to 00:00"
            );
            tokio::time::sleep(Duration::from_millis(550)).await;
            let mid_pos_restart = engine.snapshot();
            assert!(
                mid_pos_restart.is_crossfading && mid_pos_restart.active_voices >= 2,
                "Prev restart (>3s) must honor configured 1200ms Auto-Mix symmetrically with Next"
            );

            // Wait until Track 2 restart finishes fading out (still < 3000ms after 00:00 restart).
            let mut settled_after_pos_restart = false;
            for _ in 0..200 {
                let s = engine.snapshot();
                if s.active_voices == 1 && !s.is_crossfading {
                    settled_after_pos_restart = true;
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            assert!(
                settled_after_pos_restart,
                "Track 2 restart fade-out did not settle"
            );

            // 2. Prev switching to previous track (Track 2 -> Track 1, pos < 3000ms):
            //    must apply the exact same configured 1200ms Auto-Mix overlap as Next!
            engine.prev();
            let mut saw_prev_track_overlap = false;
            for _ in 0..100 {
                let s = engine.snapshot();
                if !s.is_buffering
                    && s.active_track.as_ref().map(|t| t.id) == Some(1)
                    && s.queue_index == Some(0)
                    && s.is_crossfading
                    && s.active_voices >= 2
                {
                    saw_prev_track_overlap = true;
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            assert!(
                saw_prev_track_overlap,
                "Prev switching to previous track must trigger symmetric Auto-Mix overlap"
            );
            tokio::time::sleep(Duration::from_millis(550)).await;
            let mid_prev = engine.snapshot();
            assert!(
                mid_prev.is_crossfading && mid_prev.active_voices >= 2,
                "Prev manual switch must honor configured 1200ms Auto-Mix symmetrically with Next"
            );

            // Wait until Track 2 finishes fading out and Track 1 settles to 1 voice.
            let mut before_restart = engine.snapshot();
            for _ in 0..200 {
                before_restart = engine.snapshot();
                if before_restart.active_voices == 1 && !before_restart.is_crossfading {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            assert_eq!(before_restart.active_track.as_ref().map(|t| t.id), Some(1));
            assert_eq!(before_restart.active_voices, 1);

            // 3. Prev restarting current track at 00:00 (at queue_index 0, RepeatMode::Off):
            //    must ALSO apply the exact same configured 1200ms Auto-Mix overlap (never cutting abruptly)!
            let gen_before_restart = before_restart.generation_id;
            engine.prev();
            let mut saw_restart_overlap = false;
            for _ in 0..100 {
                let s = engine.snapshot();
                if !s.is_buffering
                    && s.confirmed_generation_id > gen_before_restart
                    && s.active_track.as_ref().map(|t| t.id) == Some(1)
                    && s.queue_index == Some(0)
                    && s.is_crossfading
                    && s.active_voices >= 2
                {
                    saw_restart_overlap = true;
                    assert!(
                        s.position_ms < 500,
                        "Prev restart must reset position to 00:00, got {} ms",
                        s.position_ms
                    );
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            assert!(
                saw_restart_overlap,
                "Prev restarting current track at 00:00 must smoothly crossfade (never hard-cut)"
            );
            tokio::time::sleep(Duration::from_millis(550)).await;
            let mid_restart = engine.snapshot();
            assert!(
                mid_restart.is_crossfading && mid_restart.active_voices >= 2,
                "Prev restart at 00:00 must honor configured 1200ms Auto-Mix symmetrically with Next"
            );

            srv_cancel.cancel();
        });
    }

    #[test]
    fn bidirectional_seek_200ms_forward_backward_and_to_zero_cancels_superseded_scrubs() {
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

            let wav = Arc::new(make_test_wav_48k(0, 48_000 * 6, 440.0));
            let srv_cancel = CancellationToken::new();
            let srv_cancel_bg = srv_cancel.clone();
            let wav_c = Arc::clone(&wav);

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
                            if path.starts_with("/api/seek") {
                                let body = format!(r#"{{"url":"http://{addr}/media/seek.wav"}}"#);
                                let resp = format!(
                                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
                                    body.len(),
                                    body
                                );
                                let _ = sock.write_all(resp.as_bytes()).await;
                            } else if path.starts_with("/media/seek.wav") {
                                let hdr = format!(
                                    "HTTP/1.1 200 OK\r\nContent-Type: audio/wav\r\nAccept-Ranges: bytes\r\nContent-Length: {}\r\n\r\n",
                                    wav_c.len()
                                );
                                let _ = sock.write_all(hdr.as_bytes()).await;
                                let _ = sock.write_all(&wav_c).await;
                            } else {
                                let _ = sock
                                    .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n")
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

            let track = Track {
                id: 777,
                title: "Bidirectional Seek Track".into(),
                artist: "Bông".into(),
                duration_ms: 6_000,
                artwork_url: None,
                waveform_url: None,
                permalink_url: "https://soundcloud.com/bong/seek".into(),
                transcodings: vec![Transcoding {
                    url: format!("http://{addr}/api/seek"),
                    protocol: StreamProtocol::Progressive,
                    mime_type: "audio/wav".into(),
                    quality: "sq".into(),
                    snipped: false,
                    preset: None,
                }],
            };

            engine.play_track_now(track);
            let mut ready = false;
            for _ in 0..80 {
                let s = engine.snapshot();
                if !s.is_buffering && s.active_voices == 1 && s.position_ms >= 200 {
                    ready = true;
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            assert!(ready, "initial playback failed to advance");

            // 1. Forward seek to 3,500 ms -> overlaps pre-seek voice smoothly for ~200 ms, then settles.
            engine.seek(3_500);
            let mut saw_fwd_overlap = false;
            let mut fwd_settled = false;
            for _ in 0..100 {
                let s = engine.snapshot();
                if s.is_crossfading && s.active_voices >= 2 {
                    saw_fwd_overlap = true;
                }
                if !s.is_buffering && s.confirmed_generation_id >= 2 && s.active_voices == 1 {
                    fwd_settled = true;
                    assert!(
                        s.position_ms >= 3_400 && s.position_ms < 5_000,
                        "forward seek landed at unexpected position: {} ms",
                        s.position_ms
                    );
                    break;
                }
                tokio::time::sleep(Duration::from_millis(12)).await;
            }
            assert!(saw_fwd_overlap, "forward seek must smoothly overlap pre-seek voice over ~200ms");
            assert!(fwd_settled, "forward seek did not settle cleanly");

            // 2. Backward seek to 00:00 (0 ms) -> keeps outgoing voice alive for ~200 ms fade-out, settles near 00:00.
            engine.seek(0);
            let mut saw_zero_overlap = false;
            let mut zero_settled = false;
            for _ in 0..100 {
                let s = engine.snapshot();
                if s.is_crossfading && s.active_voices >= 2 {
                    saw_zero_overlap = true;
                }
                if !s.is_buffering && s.confirmed_generation_id >= 3 && s.active_voices == 1 {
                    zero_settled = true;
                    assert!(
                        s.position_ms < 800,
                        "backward seek to 00:00 landed at unexpected position: {} ms",
                        s.position_ms
                    );
                    break;
                }
                tokio::time::sleep(Duration::from_millis(12)).await;
            }
            assert!(saw_zero_overlap, "backward seek to 00:00 must smoothly overlap pre-seek voice over ~200ms");
            assert!(zero_settled, "backward seek to 00:00 did not settle cleanly");

            // 3. Rapid consecutive scrubbing cancels superseded pending seeks and settles cleanly on final target.
            engine.seek(4_000);
            engine.seek(2_500);
            engine.seek(800);
            let final_gen = engine.snapshot().generation_id;
            let mut rapid_settled = false;
            for _ in 0..120 {
                let s = engine.snapshot();
                if !s.is_buffering && s.confirmed_generation_id == final_gen && s.active_voices == 1 {
                    rapid_settled = true;
                    assert!(
                        s.position_ms >= 750 && s.position_ms < 2_000,
                        "rapid scrub landed at unexpected position: {} ms",
                        s.position_ms
                    );
                    break;
                }
                tokio::time::sleep(Duration::from_millis(12)).await;
            }
            assert!(rapid_settled, "rapid consecutive scrubbing did not cancel superseded seeks cleanly");

            srv_cancel.cancel();
        });
    }

    #[test]
    fn set_queue_and_play_matching_active_track_updates_queue_without_restarting() {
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
            let track1_api_hits = Arc::new(AtomicUsize::new(0));
            let srv_cancel = CancellationToken::new();

            let srv_cancel_bg = srv_cancel.clone();
            let wav_c = Arc::clone(&wav);
            let t1_hits_c = Arc::clone(&track1_api_hits);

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
                    let t1_hits_c = Arc::clone(&t1_hits_c);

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
                                if id_str == "1" {
                                    t1_hits_c.fetch_add(1, Ordering::SeqCst);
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
                                    .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n")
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

            let make_track = |id: u64| Track {
                id,
                title: format!("Track {id}"),
                artist: "Bông".into(),
                duration_ms: 3_000,
                artwork_url: None,
                waveform_url: None,
                permalink_url: format!("https://soundcloud.com/bong/{id}"),
                transcodings: vec![Transcoding {
                    url: format!("http://{addr}/api/track_{id}"),
                    protocol: StreamProtocol::Progressive,
                    mime_type: "audio/wav".into(),
                    quality: "sq".into(),
                    snipped: false,
                    preset: None,
                }],
            };

            let t1 = make_track(1);
            let t2 = make_track(2);
            let t3 = make_track(3);

            engine.set_queue_and_play(vec![t1.clone(), t2], 0);
            let mut started = false;
            for _ in 0..80 {
                let snap = engine.snapshot();
                if !snap.is_buffering && snap.confirmed_generation_id == 1 && snap.active_voices == 1
                {
                    started = true;
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            assert!(started, "Track 1 failed to start");

            // Replace queue with [T1, T3] at index 0 -> must NOT restart Track 1!
            engine.set_queue_and_play(vec![t1, t3], 0);
            let snap_after = engine.snapshot();
            assert_eq!(snap_after.generation_id, 1);
            assert_eq!(snap_after.confirmed_generation_id, 1);
            assert_eq!(snap_after.active_voices, 1);
            assert_eq!(
                snap_after.queue.iter().map(|t| t.id).collect::<Vec<_>>(),
                vec![1, 3]
            );
            assert_eq!(snap_after.queue_index, Some(0));
            assert_eq!(track1_api_hits.load(Ordering::SeqCst), 1);

            // Deck B must automatically re-arm Track 3
            let mut armed_t3 = false;
            for _ in 0..80 {
                if engine.snapshot().next_ready {
                    armed_t3 = true;
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            assert!(armed_t3, "Deck B should arm new next track T3 after in-place queue update");

            srv_cancel.cancel();
        });
    }

    #[test]
    fn auto_radio_related_tracks_dedup_and_queue_extension() {
        let make_plain_track = |id: u64| Track {
            id,
            title: format!("Track {id}"),
            artist: "Bông".into(),
            duration_ms: 3_000,
            artwork_url: None,
            waveform_url: None,
            permalink_url: format!("https://soundcloud.com/bong/{id}"),
            transcodings: Vec::new(),
        };

        // 1. Unit dedup check against queue, recent history, and duplicate response items
        let related = vec![
            make_plain_track(1),
            make_plain_track(2),
            make_plain_track(3),
            make_plain_track(3),
            make_plain_track(4),
        ];
        let queue = vec![make_plain_track(1)];
        let history: HashSet<u64> = [2].into_iter().collect();
        let filtered = filter_new_related_tracks(related, &queue, &history);
        assert_eq!(
            filtered.iter().map(|t| t.id).collect::<Vec<_>>(),
            vec![3, 4]
        );

        // 2. End-to-end headless AudioEngine auto-radio queue extension + Deck B auto-arm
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
            let srv_cancel = CancellationToken::new();
            let srv_cancel_bg = srv_cancel.clone();
            let wav_c = Arc::clone(&wav);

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
                            if path.starts_with("/tracks/1/related") {
                                let body = format!(
                                    r#"{{
                                        "collection": [
                                            {{
                                                "id": 1,
                                                "title": "Seed Duplicate",
                                                "user": {{ "id": 9, "username": "Bông" }},
                                                "duration": 3000,
                                                "media": {{ "transcodings": [{{ "url": "http://{addr}/api/track_1", "snipped": false, "quality": "sq", "format": {{ "protocol": "progressive", "mime_type": "audio/wav" }} }}] }}
                                            }},
                                            {{
                                                "id": 99,
                                                "title": "History Duplicate",
                                                "user": {{ "id": 9, "username": "Bông" }},
                                                "duration": 3000,
                                                "media": {{ "transcodings": [{{ "url": "http://{addr}/api/track_99", "snipped": false, "quality": "sq", "format": {{ "protocol": "progressive", "mime_type": "audio/wav" }} }}] }}
                                            }},
                                            {{
                                                "id": 10,
                                                "title": "Related Ten",
                                                "user": {{ "id": 9, "username": "Bông" }},
                                                "duration": 3000,
                                                "media": {{ "transcodings": [{{ "url": "http://{addr}/api/track_10", "snipped": false, "quality": "sq", "format": {{ "protocol": "progressive", "mime_type": "audio/wav" }} }}] }}
                                            }},
                                            {{
                                                "id": 10,
                                                "title": "Related Ten Again",
                                                "user": {{ "id": 9, "username": "Bông" }},
                                                "duration": 3000,
                                                "media": {{ "transcodings": [{{ "url": "http://{addr}/api/track_10", "snipped": false, "quality": "sq", "format": {{ "protocol": "progressive", "mime_type": "audio/wav" }} }}] }}
                                            }}
                                        ]
                                    }}"#
                                );
                                let resp = format!(
                                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
                                    body.len(),
                                    body
                                );
                                let _ = sock.write_all(resp.as_bytes()).await;
                            } else if let Some(rest) = path.strip_prefix("/api/track_") {
                                let id_str = rest.split('?').next().unwrap_or("1");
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
                                    .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n")
                                    .await;
                            }
                        }
                    });
                }
            });

            let db = Db::open_in_memory().expect("in-memory db");
            db.set_cached_client_id("ValidCachedClientIdToken1234567890")
                .expect("seed client_id");
            db.record_play(&make_plain_track(99))
                .expect("seed recent history");

            let sc = ScClient::new_with_api_base(db.clone(), format!("http://{addr}"))
                .expect("sc client");
            let engine =
                AudioEngine::new_headless_for_test(sc, db, tokio::runtime::Handle::current(), 48_000);
            engine.set_crossfade_ms(600);
            engine.set_auto_radio_enabled(true);

            let seed = Track {
                id: 1,
                title: "Seed Track".into(),
                artist: "Bông".into(),
                duration_ms: 3_000,
                artwork_url: None,
                waveform_url: None,
                permalink_url: "https://soundcloud.com/bong/1".into(),
                transcodings: vec![Transcoding {
                    url: format!("http://{addr}/api/track_1"),
                    protocol: StreamProtocol::Progressive,
                    mime_type: "audio/wav".into(),
                    quality: "sq".into(),
                    snipped: false,
                    preset: None,
                }],
            };

            engine.play_track_now(seed);
            let mut radio_armed = false;
            for _ in 0..100 {
                let snap = engine.snapshot();
                if snap.queue.len() == 2 && snap.next_ready {
                    assert_eq!(
                        snap.queue.iter().map(|t| t.id).collect::<Vec<_>>(),
                        vec![1, 10]
                    );
                    radio_armed = true;
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            assert!(
                radio_armed,
                "auto-radio should append deduped related track 10 and arm Deck B"
            );

            srv_cancel.cancel();
        });
    }

    #[test]
    fn repeat_mode_all_wraps_and_one_replays_while_manual_next_advances() {
        // 1. Pure queue index resolution matrix across Off / All / One for manual vs auto-advance.
        assert_eq!(resolve_next_queue_index(3, Some(2), RepeatMode::Off, false), None);
        assert_eq!(resolve_next_queue_index(3, Some(2), RepeatMode::Off, true), None);
        assert_eq!(resolve_next_queue_index(3, Some(2), RepeatMode::All, false), Some(0));
        assert_eq!(resolve_next_queue_index(3, Some(2), RepeatMode::All, true), Some(0));
        assert_eq!(resolve_next_queue_index(3, Some(1), RepeatMode::One, false), Some(1));
        assert_eq!(resolve_next_queue_index(3, Some(1), RepeatMode::One, true), Some(2));
        assert_eq!(resolve_next_queue_index(3, Some(2), RepeatMode::One, true), None);

        // 2. End-to-end headless AudioEngine repeat wrap + replay + persistence.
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
            let short_wav = Arc::new(make_test_wav_48k(0, 14_400, 440.0)); // 300ms
            let srv_cancel = CancellationToken::new();
            let srv_cancel_bg = srv_cancel.clone();
            let wav_c = Arc::clone(&short_wav);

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
                                let body = format!(r#"{{"url":"http://{addr}/media/track_{id_str}.wav"}}"#);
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
                                    .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n")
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
            let engine = AudioEngine::new_headless_for_test(
                sc,
                db.clone(),
                tokio::runtime::Handle::current(),
                48_000,
            );
            engine.set_crossfade_ms(20);
            engine.set_crossfade_style(CrossfadeStyle::Linear);

            let make_track = |id: u64| Track {
                id,
                title: format!("Repeat {id}"),
                artist: "Bông".into(),
                duration_ms: 300,
                artwork_url: None,
                waveform_url: None,
                permalink_url: format!("https://soundcloud.com/bong/rep-{id}"),
                transcodings: vec![Transcoding {
                    url: format!("http://{addr}/api/track_{id}"),
                    protocol: StreamProtocol::Progressive,
                    mime_type: "audio/wav".into(),
                    quality: "sq".into(),
                    snipped: false,
                    preset: None,
                }],
            };

            assert_eq!(engine.toggle_repeat_mode(), RepeatMode::All);
            engine.flush_db_writes().await;
            assert_eq!(db.get_repeat_mode().unwrap(), RepeatMode::All);
            assert_eq!(db.get_crossfade_style().unwrap(), CrossfadeStyle::Linear);

            engine.set_queue_and_play(vec![make_track(1), make_track(2)], 1);

            // RepeatMode::All at index 1 should prefetch index 0 and wrap naturally back to track 1.
            let mut wrapped = false;
            for _ in 0..80 {
                let s = engine.snapshot();
                if s.queue_index == Some(0) && s.active_track.as_ref().map(|t| t.id) == Some(1) {
                    wrapped = true;
                    break;
                }
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
            assert!(wrapped, "RepeatMode::All did not wrap from end of queue to index 0");

            // Switch to RepeatMode::One -> natural end replays track 1 (generation increments, stays at idx 0).
            assert_eq!(engine.toggle_repeat_mode(), RepeatMode::One);
            let gen_before_replay = engine.snapshot().confirmed_generation_id;
            let mut replayed = false;
            for _ in 0..80 {
                let s = engine.snapshot();
                if s.confirmed_generation_id > gen_before_replay
                    && s.queue_index == Some(0)
                    && s.active_track.as_ref().map(|t| t.id) == Some(1)
                {
                    replayed = true;
                    break;
                }
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
            assert!(replayed, "RepeatMode::One failed to replay current track seamlessly");

            // Manual Next still advances to track 2 even when RepeatMode::One is active.
            engine.next();
            let mut advanced = false;
            for _ in 0..40 {
                let s = engine.snapshot();
                if s.queue_index == Some(1) && s.active_track.as_ref().map(|t| t.id) == Some(2) {
                    advanced = true;
                    break;
                }
                tokio::time::sleep(Duration::from_millis(15)).await;
            }
            assert!(advanced, "manual Next should advance even in RepeatMode::One");

            srv_cancel.cancel();
        });
    }

    #[test]
    fn shuffle_deterministically_reorders_upcoming_and_restores_original_order() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("test tokio runtime");

        rt.block_on(async {
            let db = Db::open_in_memory().expect("in-memory db");
            let sc = ScClient::new(db.clone()).expect("sc client");
            let engine = AudioEngine::new_headless_for_test(
                sc,
                db.clone(),
                tokio::runtime::Handle::current(),
                48_000,
            );

            let tracks: Vec<Track> = (1..=8u64)
                .map(|id| Track {
                    id,
                    title: format!("Shuffle {id}"),
                    artist: "Bông".into(),
                    duration_ms: 60_000,
                    artwork_url: None,
                    waveform_url: None,
                    permalink_url: format!("https://soundcloud.com/bong/shuf-{id}"),
                    transcodings: Vec::new(),
                })
                .collect();

            engine.set_queue_and_play(tracks, 2); // Currently on track 3 (index 2)
            engine.set_shuffle_enabled(true);
            engine.flush_db_writes().await;
            assert!(db.get_shuffle_enabled().unwrap());

            let snap_shuf = engine.snapshot();
            assert!(snap_shuf.shuffle_enabled);
            assert_eq!(snap_shuf.queue_index, Some(2));
            assert_eq!(snap_shuf.queue[..3].iter().map(|t| t.id).collect::<Vec<_>>(), vec![1, 2, 3]);
            let upcoming: Vec<u64> = snap_shuf.queue[3..].iter().map(|t| t.id).collect();
            assert_ne!(upcoming, vec![4, 5, 6, 7, 8]);
            let mut sorted_upcoming = upcoming.clone();
            sorted_upcoming.sort_unstable();
            assert_eq!(sorted_upcoming, vec![4, 5, 6, 7, 8]);

            // Deterministic: re-enabling on same original queue produces identical shuffle order.
            engine.set_shuffle_enabled(false);
            let snap_restored = engine.snapshot();
            assert!(!snap_restored.shuffle_enabled);
            assert_eq!(
                snap_restored.queue.iter().map(|t| t.id).collect::<Vec<_>>(),
                vec![1, 2, 3, 4, 5, 6, 7, 8]
            );
            assert_eq!(snap_restored.queue_index, Some(2));

            engine.set_shuffle_enabled(true);
            let snap_shuf2 = engine.snapshot();
            assert_eq!(
                snap_shuf2.queue[3..].iter().map(|t| t.id).collect::<Vec<_>>(),
                upcoming
            );

            // Simulate advancing to shuffled index 4, then turning shuffle off -> restores order and maps queue_index!
            let playing_id_at_4 = snap_shuf2.queue[4].id;
            {
                let mut st = engine.inner.state.lock().expect("state lock");
                st.snapshot.queue_index = Some(4);
                st.snapshot.active_track = Some(snap_shuf2.queue[4].clone());
            }
            engine.set_shuffle_enabled(false);
            engine.flush_db_writes().await;
            assert!(!db.get_shuffle_enabled().unwrap());
            let snap_final = engine.snapshot();
            assert_eq!(
                snap_final.queue.iter().map(|t| t.id).collect::<Vec<_>>(),
                vec![1, 2, 3, 4, 5, 6, 7, 8]
            );
            let expected_idx = (playing_id_at_4 - 1) as usize;
            assert_eq!(snap_final.queue_index, Some(expected_idx));
        });
    }

    struct MockAudioBackend {
        default_id: Arc<Mutex<Option<String>>>,
        default_rate: Arc<AtomicU32>,
        default_queries: Arc<AtomicUsize>,
        open_count: Arc<AtomicUsize>,
        close_count: Arc<AtomicUsize>,
        pause_count: Arc<AtomicUsize>,
        play_count: Arc<AtomicUsize>,
        stream_paused: bool,
        fail_open: Arc<AtomicBool>,
        opened_id: Option<String>,
        held_guard: Option<MixerSlotGuard>,
        lost_flag: Option<Arc<AtomicBool>>,
        host_tx: Option<mpsc::Sender<AudioHostCmd>>,
    }

    impl MockAudioBackend {
        fn new(initial_default: Option<&str>) -> Self {
            Self {
                default_id: Arc::new(Mutex::new(initial_default.map(str::to_owned))),
                default_rate: Arc::new(AtomicU32::new(48_000)),
                default_queries: Arc::new(AtomicUsize::new(0)),
                open_count: Arc::new(AtomicUsize::new(0)),
                close_count: Arc::new(AtomicUsize::new(0)),
                pause_count: Arc::new(AtomicUsize::new(0)),
                play_count: Arc::new(AtomicUsize::new(0)),
                stream_paused: false,
                fail_open: Arc::new(AtomicBool::new(false)),
                opened_id: None,
                held_guard: None,
                lost_flag: None,
                host_tx: None,
            }
        }

        fn trigger_stream_error(&self) {
            if let (Some(lost), Some(tx)) = (&self.lost_flag, &self.host_tx) {
                if !lost.swap(true, Ordering::Relaxed) {
                    let _ = tx.send(AudioHostCmd::DeviceLost);
                }
            }
        }
    }

    impl AudioOutputBackend for MockAudioBackend {
        fn default_device_id(&mut self) -> Option<String> {
            self.default_queries.fetch_add(1, Ordering::SeqCst);
            self.default_id.lock().expect("mock default lock").clone()
        }

        fn open_default_device(
            &mut self,
            mixer_slot: &Arc<Mutex<Option<MultiVoiceMixer>>>,
            lost: &Arc<AtomicBool>,
            host_tx: &mpsc::Sender<AudioHostCmd>,
        ) -> Result<OpenedDeviceInfo, String> {
            if self.fail_open.load(Ordering::SeqCst) {
                return Err("mock open failed".to_string());
            }
            let id = self
                .default_id
                .lock()
                .expect("mock default lock")
                .clone()
                .ok_or_else(|| "no mock output device".to_string())?;
            let rate = self.default_rate.load(Ordering::Relaxed).max(1);
            let mut mixer = take_mixer_from_slot(mixer_slot)?;
            if mixer.active_voice_count() == 0 && mixer.sample_rate() != rate {
                mixer.reconfigure_sample_rate(rate);
            }
            self.held_guard = Some(MixerSlotGuard {
                slot: Arc::clone(mixer_slot),
                mixer: Some(mixer),
            });
            self.opened_id = Some(id.clone());
            self.stream_paused = false;
            self.lost_flag = Some(Arc::clone(lost));
            self.host_tx = Some(host_tx.clone());
            self.open_count.fetch_add(1, Ordering::SeqCst);
            Ok(OpenedDeviceInfo {
                id,
                sample_rate: rate,
                channels: 2,
            })
        }

        fn pause_stream(&mut self) -> Result<(), String> {
            if self.opened_id.is_some() {
                self.stream_paused = true;
                self.pause_count.fetch_add(1, Ordering::SeqCst);
            }
            Ok(())
        }

        fn play_stream(&mut self) -> Result<(), String> {
            if self.opened_id.is_some() {
                self.stream_paused = false;
                self.play_count.fetch_add(1, Ordering::SeqCst);
            }
            Ok(())
        }

        fn close_device(&mut self) {
            if self.opened_id.take().is_some() {
                self.close_count.fetch_add(1, Ordering::SeqCst);
            }
            self.stream_paused = false;
            self.held_guard = None;
        }

        fn is_open(&self) -> bool {
            self.opened_id.is_some()
        }
    }

    struct TestHostHarness {
        ctrl: AudioHostController<MockAudioBackend>,
        host_rx: mpsc::Receiver<AudioHostCmd>,
        mixer_slot: Arc<Mutex<Option<MultiVoiceMixer>>>,
        cmd_tx: HeapProd<MixerCmd>,
        telemetry: Arc<MixerTelemetry>,
        paused_req: Arc<AtomicBool>,
        wakeup_hits: Arc<AtomicUsize>,
        active_sample_rate: Arc<AtomicU32>,
    }

    fn make_test_host_controller(initial_default: Option<&str>) -> TestHostHarness {
        let cmd_rb = HeapRb::<MixerCmd>::new(16);
        let (cmd_tx, cmd_rx) = cmd_rb.split();
        let telemetry = Arc::new(MixerTelemetry::new());
        let mixer = MultiVoiceMixer::new(48_000, cmd_rx, Arc::clone(&telemetry), 1.0);
        let mixer_slot = Arc::new(Mutex::new(Some(mixer)));
        let (host_tx, host_rx) = mpsc::channel();
        let active_sample_rate = Arc::new(AtomicU32::new(48_000));
        let audio_thread_error = Arc::new(Mutex::new(None));
        let host_paused_request = Arc::new(AtomicBool::new(false));
        let instant_pause = Arc::new(AtomicBool::new(false));
        let wakeup_hits = Arc::new(AtomicUsize::new(0));
        let hits_cb = Arc::clone(&wakeup_hits);
        let ui_wakeup: Arc<Mutex<Option<UiWakeupCallback>>> =
            Arc::new(Mutex::new(Some(Arc::new(move || {
                hits_cb.fetch_add(1, Ordering::SeqCst);
            }))));

        let ctrl = AudioHostController::new(
            MockAudioBackend::new(initial_default),
            Arc::clone(&mixer_slot),
            host_tx,
            Arc::clone(&active_sample_rate),
            audio_thread_error,
            Arc::clone(&host_paused_request),
            instant_pause,
            ui_wakeup,
        );
        TestHostHarness {
            ctrl,
            host_rx,
            mixer_slot,
            cmd_tx,
            telemetry,
            paused_req: host_paused_request,
            wakeup_hits,
            active_sample_rate,
        }
    }

    #[test]
    fn stereo_channel_capping_clamps_surround_to_two() {
        assert_eq!(output_channels(1), 1);
        assert_eq!(output_channels(2), 2);
        assert_eq!(output_channels(6), 2);
        assert_eq!(output_channels(8), 2);
    }

    #[test]
    fn default_device_change_detection_polls_only_while_playing_and_checks_on_resume() {
        let TestHostHarness {
            mut ctrl,
            mixer_slot,
            ..
        } = make_test_host_controller(Some("speakers"));

        // Lazy startup: no stream opened yet and paused poll tick must never query devices.
        assert!(!ctrl.backend.is_open());
        assert_eq!(ctrl.backend.open_count.load(Ordering::SeqCst), 0);
        ctrl.handle_poll_tick();
        assert_eq!(ctrl.backend.default_queries.load(Ordering::SeqCst), 0);
        assert_eq!(ctrl.next_timeout(), Duration::from_secs(3600));

        // Play starts -> EnsureStream opens immediately on current default ("speakers").
        assert!(ctrl.handle_command(AudioHostCmd::EnsureStream));
        assert!(ctrl.backend.is_open());
        assert_eq!(ctrl.active_device_id.as_deref(), Some("speakers"));
        assert_eq!(ctrl.backend.open_count.load(Ordering::SeqCst), 1);

        // Same default after DEVICE_CHECK elapsed -> no hot-swap.
        ctrl.checked_at = Instant::now() - DEVICE_CHECK - Duration::from_millis(50);
        let queries_before = ctrl.backend.default_queries.load(Ordering::SeqCst);
        ctrl.handle_poll_tick();
        assert_eq!(
            ctrl.backend.default_queries.load(Ordering::SeqCst),
            queries_before + 1
        );
        assert_eq!(ctrl.backend.open_count.load(Ordering::SeqCst), 1);
        assert_eq!(ctrl.active_device_id.as_deref(), Some("speakers"));

        // Default changes to "headphones" while playing -> hot-swap triggered, mixer preserved, stays playing!
        *ctrl.backend.default_id.lock().expect("mock default") = Some("headphones".to_string());
        ctrl.checked_at = Instant::now() - DEVICE_CHECK - Duration::from_millis(50);
        ctrl.handle_poll_tick();
        assert_eq!(ctrl.backend.open_count.load(Ordering::SeqCst), 2);
        assert_eq!(ctrl.active_device_id.as_deref(), Some("headphones"));
        assert!(ctrl.playing);
        assert!(ctrl.backend.held_guard.is_some());
        assert!(mixer_slot.lock().expect("slot").is_none());

        // Pause -> periodic ticks must NOT poll default_output_device() even after DEVICE_CHECK.
        assert!(ctrl.handle_command(AudioHostCmd::SetPlaybackActive(false)));
        let queries_when_paused = ctrl.backend.default_queries.load(Ordering::SeqCst);
        *ctrl.backend.default_id.lock().expect("mock default") = Some("usb-dac".to_string());
        ctrl.checked_at = Instant::now() - DEVICE_CHECK - Duration::from_millis(50);
        ctrl.handle_poll_tick();
        assert_eq!(
            ctrl.backend.default_queries.load(Ordering::SeqCst),
            queries_when_paused,
            "must never poll default output device while paused"
        );
        assert_eq!(ctrl.active_device_id.as_deref(), Some("headphones"));

        // Resume -> EnsureStream immediately detects "usb-dac" and swaps before playback resumes.
        assert!(ctrl.handle_command(AudioHostCmd::EnsureStream));
        assert_eq!(ctrl.backend.open_count.load(Ordering::SeqCst), 3);
        assert_eq!(ctrl.active_device_id.as_deref(), Some("usb-dac"));
        assert!(ctrl.playing);

        // Pause for >= IDLE_CLOSE -> stream is released and mixer returns to slot; 0% idle sleep after.
        assert!(ctrl.handle_command(AudioHostCmd::SetPlaybackActive(false)));
        ctrl.idle_since = Some(Instant::now() - IDLE_CLOSE - Duration::from_millis(50));
        ctrl.handle_poll_tick();
        assert!(!ctrl.backend.is_open());
        assert!(ctrl.active_device_id.is_none());
        assert!(mixer_slot.lock().expect("slot").is_some());
        assert_eq!(ctrl.next_timeout(), Duration::from_secs(3600));
    }

    #[test]
    fn host_reopen_after_idle_close_arms_cold_start_fade_even_with_instant_pause() {
        let TestHostHarness {
            mut ctrl,
            mut cmd_tx,
            mixer_slot,
            ..
        } = make_test_host_controller(Some("speakers"));
        assert_eq!(IDLE_CLOSE, Duration::from_secs(300));
        let rate = 48_000u32;
        let cold_frames = (crate::audio::mixer::COLD_START_FADE_MS as usize * rate as usize) / 1000;
        let preroll_frames =
            (crate::audio::mixer::PREROLL_SILENCE_MS as usize * rate as usize) / 1000;

        let rb = HeapRb::<f32>::new(rate as usize * 3 * 2);
        let (mut prod, cons) = rb.split();
        prod.push_slice(&vec![0.8_f32; rate as usize * 2 * 2]);
        let v = Box::new(Voice::new(1, cons, Arc::new(AtomicBool::new(false)), 0, 5_000));
        assert!(cmd_tx.try_push(MixerCmd::AddVoice { voice: v, fade_in_ms: 0 }).is_ok());
        assert!(cmd_tx.try_push(MixerCmd::SetInstantPause(true)).is_ok());

        // Open stream, play steady audio past the 80 ms DAC wake-up pre-roll, then pause and close after IDLE_CLOSE.
        assert!(ctrl.handle_command(AudioHostCmd::EnsureStream));
        {
            let mixer = ctrl
                .backend
                .held_guard
                .as_mut()
                .expect("held")
                .mixer
                .as_mut()
                .expect("mixer");
            let mut steady = vec![0.0_f32; (preroll_frames + 960) * 2];
            mixer.process(&mut steady);
            assert!(steady[steady.len() - 2] > 0.7);
        }

        assert!(cmd_tx.try_push(MixerCmd::SetPaused(true)).is_ok());
        {
            let mixer = ctrl
                .backend
                .held_guard
                .as_mut()
                .expect("held")
                .mixer
                .as_mut()
                .expect("mixer");
            let mut drain = vec![0.0_f32; (rate as usize * 20 / 1000) * 2];
            mixer.process(&mut drain);
        }
        assert!(ctrl.handle_command(AudioHostCmd::SetPlaybackActive(false)));
        ctrl.idle_since = Some(Instant::now() - IDLE_CLOSE - Duration::from_millis(50));
        ctrl.handle_poll_tick();
        assert!(!ctrl.backend.is_open());
        assert!(mixer_slot.lock().expect("slot").is_some());

        // Reopen stream after IDLE_CLOSE and resume -> must output 80 ms silent pre-roll then 700 ms perceptual fade!
        assert!(ctrl.handle_command(AudioHostCmd::EnsureStream));
        assert!(cmd_tx.try_push(MixerCmd::SetPaused(false)).is_ok());
        let mixer = ctrl
            .backend
            .held_guard
            .as_mut()
            .expect("held")
            .mixer
            .as_mut()
            .expect("mixer");
        let mut resumed = vec![0.0_f32; (preroll_frames + cold_frames + 960) * 2];
        mixer.process(&mut resumed);
        assert!(
            resumed[..preroll_frames * 2].iter().all(|&s| s == 0.0),
            "reopening after IDLE_CLOSE must emit 80 ms silent DAC wake-up pre-roll"
        );
        let mid_gain = resumed[(preroll_frames + cold_frames / 2) * 2] / 0.8;
        assert!(
            (mid_gain - 0.1).abs() < 0.02,
            "reopening after IDLE_CLOSE must apply 700ms perceptual_fade_in (midpoint ~0.10), got {mid_gain}"
        );
        assert!(
            resumed[resumed.len() - 2] > 0.75,
            "reopened stream must reach unity after 80 ms pre-roll + 700 ms fade, got {}",
            resumed[resumed.len() - 2]
        );
    }

    #[test]
    fn host_waits_pause_after_before_pausing_stream_and_cancels_on_mid_fade_resume() {
        let now = Instant::now();
        let long = Some(now + PAUSE_AFTER);
        assert_eq!(pause_due(long, false, now), long);
        assert_eq!(pause_due(long, true, now), Some(now + INSTANT_PAUSE_AFTER));
        let soon = Some(now + Duration::from_millis(10));
        assert_eq!(pause_due(soon, true, now), soon);
        assert_eq!(pause_due(None, true, now), None);

        let TestHostHarness { mut ctrl, .. } = make_test_host_controller(Some("speakers"));
        assert!(ctrl.handle_command(AudioHostCmd::EnsureStream));
        assert!(ctrl.backend.is_open());
        assert!(!ctrl.backend.stream_paused);

        // Pausing schedules `pause_at = now + PAUSE_AFTER` (310 ms) and does NOT halt stream prematurely.
        assert!(ctrl.handle_command(AudioHostCmd::SetPlaybackActive(false)));
        assert!(ctrl.pause_at.is_some());
        ctrl.handle_poll_tick();
        assert!(!ctrl.backend.stream_paused);
        assert_eq!(ctrl.backend.pause_count.load(Ordering::SeqCst), 0);

        // Resuming mid-fade cancels `pause_at` so the hardware stream never pauses/chops the fade tail.
        assert!(ctrl.handle_command(AudioHostCmd::EnsureStream));
        assert!(ctrl.pause_at.is_none());
        assert!(!ctrl.backend.stream_paused);
        assert_eq!(ctrl.backend.pause_count.load(Ordering::SeqCst), 0);

        // Full pause drain: once `pause_at` elapses, hardware stream pauses cleanly, then resumes via `play_stream`.
        assert!(ctrl.handle_command(AudioHostCmd::SetPlaybackActive(false)));
        ctrl.pause_at = Some(Instant::now() - Duration::from_millis(1));
        ctrl.handle_poll_tick();
        assert!(ctrl.backend.stream_paused);
        assert_eq!(ctrl.backend.pause_count.load(Ordering::SeqCst), 1);

        assert!(ctrl.handle_command(AudioHostCmd::EnsureStream));
        assert!(!ctrl.backend.stream_paused);
        assert_eq!(ctrl.backend.play_count.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn device_lost_pauses_on_disappeared_device_and_continues_on_same_device_or_manual_switch() {
        // 1. Headphones unplugged while playing -> Windows falls back to speakers -> pauses cleanly!
        let TestHostHarness {
            mut ctrl,
            host_rx,
            mut cmd_tx,
            telemetry: tel,
            paused_req,
            wakeup_hits: wake,
            ..
        } = make_test_host_controller(Some("headphones"));

        // Seed mixer with an active DC voice so we verify pause_immediately zeroes output.
        let rb = HeapRb::<f32>::new(4096);
        let (mut prod, cons) = rb.split();
        prod.push_slice(&vec![0.5_f32; 2048]);
        let v = Box::new(Voice::new(1, cons, Arc::new(AtomicBool::new(false)), 0, 5_000));
        assert!(cmd_tx.try_push(MixerCmd::AddVoice { voice: v, fade_in_ms: 0 }).is_ok());

        assert!(ctrl.handle_command(AudioHostCmd::EnsureStream));
        {
            let guard = ctrl.backend.held_guard.as_mut().expect("held mixer");
            let mixer = guard.mixer.as_mut().expect("mixer");
            let preroll_frames =
                (crate::audio::mixer::PREROLL_SILENCE_MS as usize * mixer.sample_rate() as usize)
                    / 1000;
            let mut warmup = vec![0.0_f32; (preroll_frames + 480) * 2];
            mixer.process(&mut warmup);
            assert!(warmup[warmup.len() - 2] > 0.4);
        }

        // Simulate headphones unplugged: default switches to speakers AND err_fn fires twice (debounced).
        *ctrl.backend.default_id.lock().expect("mock default") = Some("speakers".to_string());
        ctrl.backend.trigger_stream_error();
        ctrl.backend.trigger_stream_error();
        assert!(ctrl.lost.load(Ordering::Relaxed));

        // While DeviceLost is pending, DEVICE_CHECK must NOT hot-swap ahead of DeviceLost.
        ctrl.checked_at = Instant::now() - DEVICE_CHECK - Duration::from_millis(50);
        let opens_before_lost = ctrl.backend.open_count.load(Ordering::SeqCst);
        ctrl.handle_poll_tick();
        assert_eq!(ctrl.backend.open_count.load(Ordering::SeqCst), opens_before_lost);

        // Only 1 DeviceLost command was queued despite 2 error callbacks.
        let cmd = host_rx.try_recv().expect("expected debounced DeviceLost");
        assert!(matches!(cmd, AudioHostCmd::DeviceLost));
        assert!(host_rx.try_recv().is_err());

        assert!(ctrl.handle_command(cmd));
        assert!(!ctrl.playing, "disappeared device must pause playback cleanly");
        assert!(paused_req.load(Ordering::Acquire));
        assert!(tel.is_master_paused.load(Ordering::Relaxed));
        assert!(wake.load(Ordering::SeqCst) >= 1);
        assert!(!ctrl.lost.load(Ordering::Relaxed));

        // Fallback speakers stream (if open while paused) must output pure silence (0.0) so nothing blasts!
        if let Some(guard) = ctrl.backend.held_guard.as_mut() {
            let mixer = guard.mixer.as_mut().expect("mixer");
            let mut after_lost = vec![0.0_f32; 480 * 2];
            mixer.process(&mut after_lost);
            assert!(after_lost.iter().all(|&s| s == 0.0));
        }

        // 2. Last device unplugged (None available) while playing -> pauses cleanly with no open stream.
        *ctrl.backend.default_id.lock().expect("mock default") = Some("headphones".to_string());
        assert!(ctrl.handle_command(AudioHostCmd::EnsureStream));
        *ctrl.backend.default_id.lock().expect("mock default") = None;
        ctrl.backend.trigger_stream_error();
        let cmd2 = host_rx.try_recv().expect("DeviceLost");
        assert!(ctrl.handle_command(cmd2));
        assert!(!ctrl.playing);
        assert!(!ctrl.backend.is_open());

        // 3. Same device transient hiccup -> recovers and stays playing.
        *ctrl.backend.default_id.lock().expect("mock default") = Some("headphones".to_string());
        assert!(ctrl.handle_command(AudioHostCmd::EnsureStream));
        paused_req.store(false, Ordering::Release);
        ctrl.backend.trigger_stream_error();
        let cmd3 = host_rx.try_recv().expect("DeviceLost");
        assert!(ctrl.handle_command(cmd3));
        assert!(ctrl.playing, "transient hiccup on same device must stay playing");
        assert!(!paused_req.load(Ordering::Acquire));
        assert_eq!(ctrl.active_device_id.as_deref(), Some("headphones"));

        // 4. Manual Windows default switch while playing -> stays playing on new device.
        *ctrl.backend.default_id.lock().expect("mock default") = Some("speakers".to_string());
        ctrl.checked_at = Instant::now() - DEVICE_CHECK - Duration::from_millis(50);
        ctrl.handle_poll_tick();
        assert!(ctrl.playing, "manual default switch must stay playing");
        assert!(!paused_req.load(Ordering::Acquire));
        assert_eq!(ctrl.active_device_id.as_deref(), Some("speakers"));
    }

    #[test]
    fn host_paused_request_syncs_audio_engine_snapshot_to_paused() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("test tokio runtime");
        rt.block_on(async {
            let db = Db::open_in_memory().expect("in-memory db");
            let sc = ScClient::new(db.clone()).expect("sc client");
            let engine =
                AudioEngine::new_headless_for_test(sc, db, tokio::runtime::Handle::current(), 48_000);
            let track = Track {
                id: 99,
                title: "Headphone Track".into(),
                artist: "Bông".into(),
                duration_ms: 120_000,
                artwork_url: None,
                waveform_url: None,
                permalink_url: "https://soundcloud.com/bong/99".into(),
                transcodings: vec![],
            };
            {
                let mut st = engine.inner.state.lock().expect("state lock");
                st.snapshot.active_track = Some(track);
                st.snapshot.is_playing = true;
                st.desired_paused = false;
            }
            engine
                .inner
                .host_paused_request
                .store(true, Ordering::Release);

            let snap = engine.snapshot();
            assert!(!snap.is_playing, "snapshot must reflect DeviceLost pause");
            assert!(
                engine.inner.state.lock().expect("state").desired_paused,
                "desired_paused must be synced to true"
            );
        });
    }

    #[test]
    fn sample_rate_mismatch_resamples_mixer_output_cleanly_without_reloading_voice() {
        let cmd_rb = HeapRb::<MixerCmd>::new(8);
        let (mut cmd_tx, cmd_rx) = cmd_rb.split();
        let telemetry = Arc::new(MixerTelemetry::new());
        let mut mixer = MultiVoiceMixer::new(48_000, cmd_rx, telemetry, 1.0);

        let rb = HeapRb::<f32>::new(48_000 * 2 + 16);
        let (mut prod, cons) = rb.split();
        let mut sine = Vec::with_capacity(48_000 * 2);
        for i in 0..48_000 {
            let s = ((std::f64::consts::TAU * 440.0 * (i as f64)) / 48_000.0).sin() as f32 * 0.5;
            sine.push(s);
            sine.push(s);
        }
        prod.push_slice(&sine);
        let v = Box::new(Voice::new(1, cons, Arc::new(AtomicBool::new(true)), 0, 1_000));
        assert!(cmd_tx.try_push(MixerCmd::AddVoice { voice: v, fade_in_ms: 0 }).is_ok());

        // Hot-swapped onto a 44.1 kHz output device while mixer runs at 48 kHz.
        let mut resample_state = StreamResampleState::new(48_000, 44_100);
        let mut stereo_scratch = Vec::new();

        for _ in 0..10 {
            resample_state.render_stereo(
                &mut mixer,
                441 * 2, // 10 ms at 44.1 kHz
                &mut stereo_scratch,
            );
            assert_eq!(stereo_scratch.len(), 441 * 2);
        }
        let rms: f32 = (stereo_scratch.iter().map(|s| s * s).sum::<f32>()
            / (stereo_scratch.len() as f32))
            .sqrt();
        assert!(rms > 0.25 && rms < 0.45, "unexpected resampled RMS: {rms}");
    }

    #[test]
    fn wasapi_hot_swap_updates_active_rate_and_bypasses_resampler() {
        let mut h = make_test_host_controller(Some("dev-48k"));
        assert!(h.ctrl.handle_command(AudioHostCmd::SetPlaybackActive(true)));
        assert_eq!(h.active_sample_rate.load(Ordering::Relaxed), 48_000);

        // Hot-swap default device to 44.1 kHz while mixer has no active voices.
        h.ctrl.backend.default_rate.store(44_100, Ordering::Relaxed);
        *h.ctrl.backend.default_id.lock().unwrap() = Some("dev-44k".to_string());
        h.ctrl.backend.trigger_stream_error();
        assert!(h.ctrl.handle_command(AudioHostCmd::DeviceLost));
        assert_eq!(h.active_sample_rate.load(Ordering::Relaxed), 44_100);

        let mixer_rate = h
            .ctrl
            .backend
            .held_guard
            .as_ref()
            .and_then(|g| g.mixer.as_ref())
            .map(MultiVoiceMixer::sample_rate);
        assert_eq!(
            mixer_rate,
            Some(44_100),
            "idle mixer must reconfigure to new WASAPI native sample rate without 44.1->48->44.1"
        );

        // Also verify StreamResampleState bypasses resampling once a native-rate voice arrives.
        let cmd_rb = HeapRb::<MixerCmd>::new(8);
        let (mut cmd_tx, cmd_rx) = cmd_rb.split();
        let tel = Arc::new(MixerTelemetry::new());
        let mut mixer = MultiVoiceMixer::new(48_000, cmd_rx, tel, 1.0);
        let mut resample_state = StreamResampleState::new(48_000, 44_100);
        assert!(resample_state.resampler.is_some());

        let rb = HeapRb::<f32>::new(1024);
        let (mut prod, cons) = rb.split();
        prod.push_slice(&vec![0.25_f32; 512]);
        let voice = Box::new(
            Voice::new(1, cons, Arc::new(AtomicBool::new(false)), 0, 1_000)
                .with_sample_rate(44_100),
        );
        assert!(cmd_tx.try_push(MixerCmd::AddVoice { voice, fade_in_ms: 0 }).is_ok());

        let mut scratch = Vec::new();
        resample_state.render_stereo(&mut mixer, 256, &mut scratch);
        assert!(
            resample_state.resampler.is_none(),
            "native 44.1kHz voice on 44.1kHz device must bypass resampler cleanly"
        );
        assert_eq!(mixer.sample_rate(), 44_100);
    }

    #[test]
    fn rapid_skip_immediately_cancels_superseded_load_and_plays_latest() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("tokio runtime");

        rt.block_on(async {
            let listener = TcpListener::bind("127.0.0.1:0")
                .await
                .expect("bind");
            let addr = listener.local_addr().expect("addr");
            let wav_track2 = Arc::new(make_test_wav_48k(0, 48_000 * 2, 440.0));
            let srv_cancel = CancellationToken::new();
            let srv_cancel_bg = srv_cancel.clone();

            tokio::spawn(async move {
                loop {
                    let accepted = tokio::select! {
                        _ = srv_cancel_bg.cancelled() => break,
                        res = listener.accept() => res,
                    };
                    let Ok((mut sock, _)) = accepted else {
                        break;
                    };
                    let wav = Arc::clone(&wav_track2);
                    tokio::spawn(async move {
                        let mut buf = [0u8; 2048];
                        while let Ok(n) = sock.read(&mut buf).await {
                            if n == 0 {
                                break;
                            }
                            let req = String::from_utf8_lossy(&buf[..n]);
                            let path = req
                                .lines()
                                .next()
                                .and_then(|l| l.split_whitespace().nth(1))
                                .unwrap_or("/");
                            if path.starts_with("/api/track_1") {
                                tokio::time::sleep(Duration::from_secs(5)).await;
                                break;
                            } else if path.starts_with("/api/track_2") {
                                let body = format!(r#"{{"url":"http://{addr}/media/2.wav"}}"#);
                                let resp = format!(
                                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
                                    body.len(),
                                    body
                                );
                                let _ = sock.write_all(resp.as_bytes()).await;
                            } else if path.starts_with("/media/2.wav") {
                                let hdr = format!(
                                    "HTTP/1.1 200 OK\r\nContent-Type: audio/wav\r\nContent-Length: {}\r\n\r\n",
                                    wav.len()
                                );
                                let _ = sock.write_all(hdr.as_bytes()).await;
                                let _ = sock.write_all(&wav).await;
                            }
                        }
                    });
                }
            });

            let db = Db::open_in_memory().expect("db");
            db.set_cached_client_id("ValidCachedClientIdToken1234567890")
                .expect("seed client_id");
            let sc = ScClient::new(db.clone()).expect("sc");
            let engine = AudioEngine::new_headless_for_test(sc, db, rt.handle().clone(), 48_000);

            let make_track = |id: u64| Track {
                id,
                title: format!("Rapid {id}"),
                artist: "Bông".into(),
                duration_ms: 2_000,
                artwork_url: None,
                waveform_url: None,
                permalink_url: format!("https://soundcloud.com/bong/r-{id}"),
                transcodings: vec![Transcoding {
                    url: format!("http://{addr}/api/track_{id}"),
                    protocol: StreamProtocol::Progressive,
                    mime_type: "audio/wav".into(),
                    quality: "sq".into(),
                    snipped: false,
                    preset: None,
                }],
            };

            engine.play_track_now(make_track(1));
            let track1_cancel = {
                let st = engine.inner.state.lock().expect("state lock");
                st.pending_load
                    .as_ref()
                    .map(|l| l.cancel.clone())
                    .or_else(|| st.active_load.as_ref().map(|l| l.cancel.clone()))
            };
            let track1_cancel = track1_cancel.expect("track 1 pending or active load handle");
            assert!(!track1_cancel.is_cancelled());

            engine.play_track_now(make_track(2));
            assert!(
                track1_cancel.is_cancelled(),
                "manual rapid skip must cancel superseded track load immediately"
            );

            let mut played_2 = false;
            for _ in 0..80 {
                let snap = engine.snapshot();
                if snap.active_track.as_ref().map(|t| t.id) == Some(2) && !snap.is_buffering {
                    played_2 = true;
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            srv_cancel.cancel();
            assert!(played_2, "latest track 2 did not finish loading promptly");
        });
    }

    #[test]
    fn manual_play_preserves_leading_silence_while_autoadvance_trims_crossfade() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("tokio runtime");

        rt.block_on(async {
            let listener = TcpListener::bind("127.0.0.1:0")
                .await
                .expect("bind");
            let addr = listener.local_addr().expect("addr");
            // Track 1: 700ms audible tone; Track 2: 450ms leading < -60 dBFS silence + 1200ms tone.
            let wav1 = Arc::new(make_test_wav_48k(0, 48 * 700, 330.0));
            let wav2 = Arc::new(make_test_wav_48k(48 * 450, 48 * 1200, 550.0));
            let srv_cancel = CancellationToken::new();
            let srv_cancel_bg = srv_cancel.clone();

            tokio::spawn(async move {
                loop {
                    let accepted = tokio::select! {
                        _ = srv_cancel_bg.cancelled() => break,
                        res = listener.accept() => res,
                    };
                    let Ok((mut sock, _)) = accepted else {
                        break;
                    };
                    let wav1 = Arc::clone(&wav1);
                    let wav2 = Arc::clone(&wav2);
                    tokio::spawn(async move {
                        let mut buf = [0u8; 2048];
                        while let Ok(n) = sock.read(&mut buf).await {
                            if n == 0 {
                                break;
                            }
                            let req = String::from_utf8_lossy(&buf[..n]);
                            let path = req
                                .lines()
                                .next()
                                .and_then(|l| l.split_whitespace().nth(1))
                                .unwrap_or("/");
                            if let Some(rest) = path.strip_prefix("/api/track_") {
                                let id_str = rest.split('?').next().unwrap_or("1");
                                let body =
                                    format!(r#"{{"url":"http://{addr}/media/{id_str}.wav"}}"#);
                                let resp = format!(
                                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
                                    body.len(),
                                    body
                                );
                                let _ = sock.write_all(resp.as_bytes()).await;
                            } else if let Some(rest) = path.strip_prefix("/media/") {
                                let payload = if rest.starts_with("2.") { &wav2 } else { &wav1 };
                                let hdr = format!(
                                    "HTTP/1.1 200 OK\r\nContent-Type: audio/wav\r\nContent-Length: {}\r\n\r\n",
                                    payload.len()
                                );
                                let _ = sock.write_all(hdr.as_bytes()).await;
                                let _ = sock.write_all(payload).await;
                            }
                        }
                    });
                }
            });

            let db = Db::open_in_memory().expect("db");
            db.set_cached_client_id("ValidCachedClientIdToken1234567890")
                .expect("seed client_id");
            let sc = ScClient::new(db.clone()).expect("sc");
            let engine = AudioEngine::new_headless_for_test(sc, db, rt.handle().clone(), 48_000);
            engine.set_crossfade_ms(300);

            let make_track = |id: u64, duration_ms: u64| Track {
                id,
                title: format!("Silence {id}"),
                artist: "Bông".into(),
                duration_ms,
                artwork_url: None,
                waveform_url: None,
                permalink_url: format!("https://soundcloud.com/bong/s-{id}"),
                transcodings: vec![Transcoding {
                    url: format!("http://{addr}/api/track_{id}"),
                    protocol: StreamProtocol::Progressive,
                    mime_type: "audio/wav".into(),
                    quality: "sq".into(),
                    snipped: false,
                    preset: None,
                }],
            };

            let t1 = make_track(1, 700);
            let t2 = make_track(2, 1650);

            // Manual play on Track 2 (450ms leading silence) must NOT chop its intro.
            engine.play_track_now(t2.clone());
            let mut manual_offset = None;
            for _ in 0..80 {
                let snap = engine.snapshot();
                if snap.active_track.as_ref().map(|t| t.id) == Some(2) && !snap.is_buffering {
                    let st = engine.inner.state.lock().expect("state");
                    manual_offset = Some(st.snapshot.position_ms);
                    break;
                }
                tokio::time::sleep(Duration::from_millis(15)).await;
            }
            assert!(
                manual_offset.is_some_and(|ms| ms < 100),
                "manual play must start from 0ms without trimming intro, got {manual_offset:?}"
            );

            // AutoAdvance into Track 2 with crossfade active MUST trim the 450ms leading silence.
            engine.set_queue_and_play(vec![t1, t2], 0);
            let mut auto_advanced_trimmed = false;
            for _ in 0..120 {
                let snap = engine.snapshot();
                if snap.active_track.as_ref().map(|t| t.id) == Some(2)
                    && !snap.is_buffering
                    && snap.position_ms >= 350
                {
                    auto_advanced_trimmed = true;
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            srv_cancel.cancel();
            assert!(
                auto_advanced_trimmed,
                "AutoAdvance crossfade should trim < -60 dBFS leading silence"
            );
        });
    }

    #[test]
    fn manual_auto_dj_switch_trims_leading_silence_extends_weave_and_rapid_cuts_mid_weave() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("tokio runtime");

        rt.block_on(async {
            let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
            let addr = listener.local_addr().expect("addr");
            // Track 1: 12s tone; Track 2: 450ms leading silence + 12s tone; Track 3: 12s tone.
            let wav1 = Arc::new(make_test_wav_48k(0, 48_000 * 12, 330.0));
            let wav2 = Arc::new(make_test_wav_48k(48 * 450, 48_000 * 12, 550.0));
            let wav3 = Arc::new(make_test_wav_48k(0, 48_000 * 12, 660.0));
            let srv_cancel = CancellationToken::new();
            let srv_cancel_bg = srv_cancel.clone();

            tokio::spawn(async move {
                loop {
                    let accepted = tokio::select! {
                        _ = srv_cancel_bg.cancelled() => break,
                        res = listener.accept() => res,
                    };
                    let Ok((mut sock, _)) = accepted else { break };
                    let wav1 = Arc::clone(&wav1);
                    let wav2 = Arc::clone(&wav2);
                    let wav3 = Arc::clone(&wav3);
                    tokio::spawn(async move {
                        let mut buf = [0u8; 2048];
                        while let Ok(n) = sock.read(&mut buf).await {
                            if n == 0 {
                                break;
                            }
                            let req = String::from_utf8_lossy(&buf[..n]);
                            let path = req
                                .lines()
                                .next()
                                .and_then(|l| l.split_whitespace().nth(1))
                                .unwrap_or("/");
                            if let Some(rest) = path.strip_prefix("/api/t_") {
                                let id_str = rest.split('?').next().unwrap_or("1");
                                let body =
                                    format!(r#"{{"url":"http://{addr}/media/{id_str}.wav"}}"#);
                                let resp = format!(
                                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
                                    body.len(),
                                    body
                                );
                                let _ = sock.write_all(resp.as_bytes()).await;
                            } else if let Some(rest) = path.strip_prefix("/media/") {
                                let payload = if rest.starts_with("2.") {
                                    &wav2
                                } else if rest.starts_with("3.") {
                                    &wav3
                                } else {
                                    &wav1
                                };
                                let hdr = format!(
                                    "HTTP/1.1 200 OK\r\nContent-Type: audio/wav\r\nContent-Length: {}\r\n\r\n",
                                    payload.len()
                                );
                                let _ = sock.write_all(hdr.as_bytes()).await;
                                let _ = sock.write_all(payload).await;
                            }
                        }
                    });
                }
            });

            let db = Db::open_in_memory().expect("db");
            db.set_cached_client_id("ValidCachedClientIdToken1234567890")
                .expect("seed client_id");
            let sc = ScClient::new(db.clone()).expect("sc");
            let engine = AudioEngine::new_headless_for_test(sc, db, rt.handle().clone(), 48_000);
            engine.set_crossfade_ms(4_500);
            engine.set_crossfade_style(CrossfadeStyle::AutoDj);

            let make_track = |id: u64, duration_ms: u64| Track {
                id,
                title: format!("AutoDJ {id}"),
                artist: "Bông".into(),
                duration_ms,
                artwork_url: None,
                waveform_url: None,
                permalink_url: format!("https://soundcloud.com/bong/adj-{id}"),
                transcodings: vec![Transcoding {
                    url: format!("http://{addr}/api/t_{id}"),
                    protocol: StreamProtocol::Progressive,
                    mime_type: "audio/wav".into(),
                    quality: "sq".into(),
                    snipped: false,
                    preset: None,
                }],
            };

            engine.set_queue_and_play(
                vec![
                    make_track(1, 12_000),
                    make_track(2, 12_450),
                    make_track(3, 12_000),
                ],
                0,
            );
            let mut t1_ready = false;
            for _ in 0..80 {
                let s = engine.snapshot();
                if !s.is_buffering
                    && s.active_voices == 1
                    && s.active_track.as_ref().map(|t| t.id) == Some(1)
                {
                    t1_ready = true;
                    break;
                }
                tokio::time::sleep(Duration::from_millis(15)).await;
            }
            assert!(t1_ready, "Track 1 did not start");

            // Wait past RAPID_SKIP_WINDOW (800 ms) so manual Next triggers full Auto DJ weave.
            tokio::time::sleep(Duration::from_millis(850)).await;
            engine.next();

            let mut entered_t2 = None;
            for _ in 0..100 {
                let s = engine.snapshot();
                if !s.is_buffering
                    && s.active_track.as_ref().map(|t| t.id) == Some(2)
                    && s.is_crossfading
                    && s.active_voices >= 2
                {
                    entered_t2 = Some(s.position_ms);
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            let pos_t2 = entered_t2.expect("Manual Auto DJ Next must enter simultaneous weave");
            assert!(
                pos_t2 >= 350,
                "Manual Auto DJ switch must trim leading silence (expected >= 350ms, got {pos_t2}ms)"
            );

            // Sleep 1,700 ms (> 800 ms rapid-skip window & > old 1,500 ms manual cap) -> must STILL be weaving!
            tokio::time::sleep(Duration::from_millis(1_700)).await;
            let mid_weave = engine.snapshot();
            assert!(
                mid_weave.is_crossfading && mid_weave.active_voices >= 2,
                "Auto DJ manual weave must stay overlapping past old 1,500 ms cap"
            );

            // Trigger a deliberate manual Next mid-weave (>= 800 ms after Track 2 click):
            // must keep the FULL smooth manual Auto DJ weave duration (NOT 550 ms rapid-skip chop)!
            engine.next();
            let mut switched_t3 = false;
            for _ in 0..100 {
                let s = engine.snapshot();
                if !s.is_buffering
                    && s.active_track.as_ref().map(|t| t.id) == Some(3)
                    && s.is_crossfading
                    && s.active_voices >= 2
                {
                    switched_t3 = true;
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            assert!(switched_t3, "mid-weave manual Next must enter smooth weave into Track 3");

            // 1,200 ms into Track 3 (> 550 ms rapid-skip cap!) Track 3 must STILL be smoothly weaving!
            tokio::time::sleep(Duration::from_millis(1_200)).await;
            let still_weaving_t3 = engine.snapshot();
            assert!(
                still_weaving_t3.is_crossfading && still_weaving_t3.active_voices >= 2,
                "deliberate mid-weave switch (>= 800 ms apart) must keep full manual Auto DJ weave, not 550 ms chop"
            );

            // Now trigger a frantic rapid-skip (< 800 ms apart): two immediate switches back-to-back
            // must still engage the crisp 550 ms equal-power rapid-skip crossfade!
            engine.play_queue_index(0);
            tokio::time::sleep(Duration::from_millis(150)).await;
            engine.play_queue_index(2);
            let mut rapid_settled = None;
            let mut saw_rapid_xfade = false;
            for _ in 0..120 {
                let s = engine.snapshot();
                if s.active_track.as_ref().map(|t| t.id) == Some(3)
                    && s.is_crossfading
                    && s.active_voices >= 2
                {
                    saw_rapid_xfade = true;
                }
                if saw_rapid_xfade
                    && s.active_track.as_ref().map(|t| t.id) == Some(3)
                    && !s.is_crossfading
                    && s.active_voices == 1
                {
                    rapid_settled = Some(s.position_ms);
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            srv_cancel.cancel();
            let settled_pos_ms =
                rapid_settled.expect("frantic rapid-skip (< 800 ms) must settle smoothly");
            assert!(
                (350..1_300).contains(&settled_pos_ms),
                "frantic rapid-skip (< 800 ms) must settle around 550 ms, not 4.5s (got {settled_pos_ms} ms)"
            );
        });
    }

    #[cfg(windows)]
    #[test]
    fn windows_device_id_is_stable_across_repeated_queries() {
        let host = cpal::default_host();
        if let Some(dev) = host.default_output_device() {
            let id1 = device_id(&dev);
            let id2 = device_id(&dev);
            assert!(id1.is_some());
            assert_eq!(id1, id2);
        }
    }

    #[test]
    fn reorder_and_insert_queue_preserve_current_index_and_detect_next_track_change() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("test tokio runtime");
        rt.block_on(async {
            let db = Db::open_in_memory().expect("in-memory db");
            db.set_cached_client_id("ValidCachedClientIdToken1234567890")
                .expect("seed client_id");
            let sc = ScClient::new(db.clone()).expect("sc client");
            let engine = AudioEngine::new_headless_for_test(
                sc,
                db,
                tokio::runtime::Handle::current(),
                48_000,
            );

            let track = |id: u64| Track {
                id,
                title: format!("Track {id}"),
                artist: "Bông".into(),
                duration_ms: 180_000,
                artwork_url: None,
                waveform_url: None,
                permalink_url: format!("https://soundcloud.com/bong/{id}"),
                transcodings: vec![],
            };

            {
                let mut st = engine.inner.state.lock().expect("lock");
                st.snapshot.queue = Arc::from(vec![track(1), track(2), track(3), track(4)]);
                st.snapshot.queue_index = Some(1);
            }

            // Moving row 0 past active row 1 -> active track 2 shifts to index 0.
            assert!(engine.reorder_queue(0, 3, 1));
            let s1 = engine.snapshot();
            let ids1: Vec<u64> = s1.queue.iter().map(|t| t.id).collect();
            assert_eq!(ids1, vec![2, 3, 1, 4]);
            assert_eq!(s1.queue_index, Some(0));
            assert_eq!(s1.queue[0].id, 2);

            // Moving active row 0 to gap 4 -> active track 2 moves to index 3.
            assert!(engine.reorder_queue(0, 4, 2));
            let s2 = engine.snapshot();
            let ids2: Vec<u64> = s2.queue.iter().map(|t| t.id).collect();
            assert_eq!(ids2, vec![3, 1, 4, 2]);
            assert_eq!(s2.queue_index, Some(3));

            // Mismatched track id is rejected.
            assert!(!engine.reorder_queue(0, 2, 999));

            // Inserting before active track shifts queue_index by +1.
            engine.insert_in_queue(1, track(9));
            let s3 = engine.snapshot();
            let ids3: Vec<u64> = s3.queue.iter().map(|t| t.id).collect();
            assert_eq!(ids3, vec![3, 9, 1, 4, 2]);
            assert_eq!(s3.queue_index, Some(4));

            // Inserting after active track leaves queue_index unchanged.
            engine.insert_in_queue(5, track(10));
            let s4 = engine.snapshot();
            let ids4: Vec<u64> = s4.queue.iter().map(|t| t.id).collect();
            assert_eq!(ids4, vec![3, 9, 1, 4, 2, 10]);
            assert_eq!(s4.queue_index, Some(4));
        });
    }

    #[test]
    fn rapid_switch_a_to_b_cancelled_while_loading_to_c_preserves_smooth_a_to_c_crossfade() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("tokio runtime");

        rt.block_on(async {
            let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
            let addr = listener.local_addr().expect("addr");
            let wav_a = Arc::new(make_test_wav_48k(0, 48_000 * 6, 330.0));
            let wav_c = Arc::new(make_test_wav_48k(0, 48_000 * 6, 520.0));
            let srv_cancel = CancellationToken::new();
            let srv_cancel_bg = srv_cancel.clone();

            tokio::spawn(async move {
                loop {
                    let accepted = tokio::select! {
                        _ = srv_cancel_bg.cancelled() => break,
                        res = listener.accept() => res,
                    };
                    let Ok((mut sock, _)) = accepted else { break };
                    let wav_a = Arc::clone(&wav_a);
                    let wav_c = Arc::clone(&wav_c);
                    let cancel_conn = srv_cancel_bg.clone();
                    tokio::spawn(async move {
                        let mut buf = [0u8; 2048];
                        while let Ok(n) = sock.read(&mut buf).await {
                            if n == 0 {
                                break;
                            }
                            let req = String::from_utf8_lossy(&buf[..n]);
                            let path = req
                                .lines()
                                .next()
                                .and_then(|l| l.split_whitespace().nth(1))
                                .unwrap_or("/");
                            if let Some(rest) = path.strip_prefix("/api/t_") {
                                let id_str = rest.split('?').next().unwrap_or("1");
                                if id_str == "2" {
                                    // Track B stalls while loading until cancelled by Track C.
                                    tokio::select! {
                                        _ = cancel_conn.cancelled() => break,
                                        _ = tokio::time::sleep(Duration::from_secs(10)) => {}
                                    }
                                    break;
                                }
                                let body = format!(r#"{{"url":"http://{addr}/media/{id_str}.wav"}}"#);
                                let resp = format!(
                                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
                                    body.len(),
                                    body
                                );
                                let _ = sock.write_all(resp.as_bytes()).await;
                            } else if let Some(rest) = path.strip_prefix("/media/") {
                                let payload = if rest.starts_with("3.") { &wav_c } else { &wav_a };
                                let hdr = format!(
                                    "HTTP/1.1 200 OK\r\nContent-Type: audio/wav\r\nContent-Length: {}\r\n\r\n",
                                    payload.len()
                                );
                                let _ = sock.write_all(hdr.as_bytes()).await;
                                let _ = sock.write_all(payload).await;
                            }
                        }
                    });
                }
            });

            let db = Db::open_in_memory().expect("db");
            db.set_cached_client_id("ValidCachedClientIdToken1234567890")
                .expect("seed client_id");
            let sc = ScClient::new(db.clone()).expect("sc");
            let engine = AudioEngine::new_headless_for_test(sc, db, rt.handle().clone(), 48_000);
            engine.set_crossfade_ms(3_500);
            engine.set_crossfade_style(CrossfadeStyle::AutoDj);

            let make_track = |id: u64| Track {
                id,
                title: format!("LoadCancel {id}"),
                artist: "Bông".into(),
                duration_ms: 6_000,
                artwork_url: None,
                waveform_url: None,
                permalink_url: format!("https://soundcloud.com/bong/lc-{id}"),
                transcodings: vec![Transcoding {
                    url: format!("http://{addr}/api/t_{id}"),
                    protocol: StreamProtocol::Progressive,
                    mime_type: "audio/wav".into(),
                    quality: "sq".into(),
                    snipped: false,
                    preset: None,
                }],
            };

            // 1. Start Track A and confirm it is actively playing.
            engine.set_queue_and_play(vec![make_track(1), make_track(2), make_track(3)], 0);
            let mut a_ready = false;
            for _ in 0..80 {
                let s = engine.snapshot();
                if !s.is_buffering
                    && s.active_voices == 1
                    && s.active_track.as_ref().map(|t| t.id) == Some(1)
                {
                    a_ready = true;
                    break;
                }
                tokio::time::sleep(Duration::from_millis(15)).await;
            }
            assert!(a_ready, "Track A did not start playing");

            // 2. Switch to Track B (which stalls on HTTP): Track A must stay playing uninterrupted!
            engine.play_queue_index(1);
            tokio::time::sleep(Duration::from_millis(120)).await;
            let during_b_load = engine.snapshot();
            assert_eq!(
                during_b_load.active_track.as_ref().map(|t| t.id),
                Some(1),
                "Track A must remain active while Track B is still loading"
            );
            assert_eq!(
                during_b_load.loading_track.as_ref().map(|t| t.id),
                Some(2),
                "Track B should be the pending loading track"
            );
            assert_eq!(
                during_b_load.active_voices, 1,
                "Track A must keep playing uninterrupted while Track B loads"
            );

            // 3. Cancel Track B mid-load by switching to Track C:
            //    Track A must NEVER cut/stop and must smoothly crossfade into Track C over ~750 ms!
            engine.play_queue_index(2);
            let mut saw_crossfade_ac = false;
            let mut ever_stopped = false;
            let mut settled_c_pos = None;
            for _ in 0..160 {
                let s = engine.snapshot();
                if s.active_voices == 0 {
                    ever_stopped = true;
                }
                if s.active_track.as_ref().map(|t| t.id) == Some(3)
                    && s.is_crossfading
                    && s.active_voices >= 2
                {
                    saw_crossfade_ac = true;
                }
                if saw_crossfade_ac
                    && s.active_track.as_ref().map(|t| t.id) == Some(3)
                    && !s.is_crossfading
                    && s.active_voices == 1
                {
                    settled_c_pos = Some(s.position_ms);
                    break;
                }
                tokio::time::sleep(Duration::from_millis(15)).await;
            }
            srv_cancel.cancel();

            assert!(
                !ever_stopped,
                "Track A must never hard-stop/drop to 0 voices when Track B is cancelled mid-load"
            );
            assert!(
                saw_crossfade_ac,
                "Track A must smoothly crossfade into Track C after cancelling pending Track B"
            );
            let settled_ms = settled_c_pos.expect("Track C did not finish settling after A -> C fade");
            assert!(
                (500..1_500).contains(&settled_ms),
                "A -> (cancelled B) -> C crossfade should settle around 750 ms, got {settled_ms} ms"
            );
        });
    }

    #[test]
    fn rapid_burst_skip_arming_prefetch_promotion_and_gen_n_to_n_plus_3_commits_latest() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("tokio runtime");

        rt.block_on(async {
            let listener = TcpListener::bind("127.0.0.1:0")
                .await
                .expect("bind");
            let addr = listener.local_addr().expect("addr");
            let wav = Arc::new(make_test_wav_48k(0, 48_000 * 3, 440.0));
            let srv_cancel = CancellationToken::new();
            let srv_cancel_bg = srv_cancel.clone();
            let track2_gate = Arc::new(Notify::new());
            let track2_gate_bg = Arc::clone(&track2_gate);
            let track2_waiting = Arc::new(AtomicBool::new(false));
            let track2_waiting_bg = Arc::clone(&track2_waiting);

            tokio::spawn(async move {
                loop {
                    let accepted = tokio::select! {
                        _ = srv_cancel_bg.cancelled() => break,
                        res = listener.accept() => res,
                    };
                    let Ok((mut sock, _)) = accepted else {
                        break;
                    };
                    let wav = Arc::clone(&wav);
                    let gate = Arc::clone(&track2_gate_bg);
                    let waiting = Arc::clone(&track2_waiting_bg);
                    tokio::spawn(async move {
                        let mut buf = [0u8; 2048];
                        while let Ok(n) = sock.read(&mut buf).await {
                            if n == 0 {
                                break;
                            }
                            let req = String::from_utf8_lossy(&buf[..n]);
                            let path = req
                                .lines()
                                .next()
                                .and_then(|l| l.split_whitespace().nth(1))
                                .unwrap_or("/");
                            if let Some(rest) = path.strip_prefix("/api/track_") {
                                let id_str = rest.split('?').next().unwrap_or("1");
                                if id_str == "2" && !waiting.swap(true, Ordering::AcqRel) {
                                    gate.notified().await;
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
                                    wav.len()
                                );
                                let _ = sock.write_all(hdr.as_bytes()).await;
                                let _ = sock.write_all(&wav).await;
                            }
                        }
                    });
                }
            });

            let db = Db::open_in_memory().expect("db");
            db.set_cached_client_id("ValidCachedClientIdToken1234567890")
                .expect("seed client_id");
            let sc = ScClient::new(db.clone()).expect("sc");
            let engine = AudioEngine::new_headless_for_test(sc, db, rt.handle().clone(), 48_000);
            engine.set_crossfade_ms(600);

            let tracks: Vec<Track> = (1..=6u64)
                .map(|id| Track {
                    id,
                    title: format!("Burst Track {id}"),
                    artist: "Bông".into(),
                    duration_ms: 3_000,
                    artwork_url: None,
                    waveform_url: None,
                    permalink_url: format!("https://soundcloud.com/bong/b-{id}"),
                    transcodings: vec![Transcoding {
                        url: format!("http://{addr}/api/track_{id}"),
                        protocol: StreamProtocol::Progressive,
                        mime_type: "audio/wav".into(),
                        quality: "sq".into(),
                        snipped: false,
                        preset: None,
                    }],
                })
                .collect();

            // 1. Start Track 1 and wait until Track 2 prefetch is actively Arming.
            engine.set_queue_and_play(tracks.clone(), 0);
            let mut prefetch_arming = false;
            for _ in 0..100 {
                if track2_waiting.load(Ordering::Acquire) && engine.snapshot().active_voices >= 1 {
                    prefetch_arming = true;
                    break;
                }
                tokio::time::sleep(Duration::from_millis(15)).await;
            }
            assert!(prefetch_arming, "Track 2 background prefetch did not enter Arming state");

            // 2. User clicks Track 2 twice while Arming (creating a superseded arming waiter that
            //    shares the same `pf_arc`) and then Deck B finishes arming -> the superseded waiter
            //    MUST NOT cancel the shared `pf_cancel` of the active/promoted Track 2!
            engine.play_queue_index(1);
            engine.play_queue_index(1);
            // Give the first superseded waiter time to observe cancellation before releasing gate.
            tokio::time::sleep(Duration::from_millis(30)).await;
            track2_gate.notify_waiters();

            let mut promoted_2 = false;
            for _ in 0..100 {
                let s = engine.snapshot();
                if s.active_track.as_ref().map(|t| t.id) == Some(2)
                    && !s.is_buffering
                    && s.active_voices >= 1
                {
                    promoted_2 = true;
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            assert!(promoted_2, "Track 2 did not commit");
            // Give any racing superseded arming waiter time to run.
            tokio::time::sleep(Duration::from_millis(80)).await;
            let active_cancelled = engine
                .inner
                .state
                .lock()
                .ok()
                .and_then(|st| st.active_load.as_ref().map(|l| l.cancel.is_cancelled()))
                .unwrap_or(true);
            assert!(
                !active_cancelled,
                "superseded arming-prefetch waiter must never cancel promoted active_load"
            );
            let snap2 = engine.snapshot();
            assert!(snap2.is_playing && snap2.active_voices >= 1);

            // 3. Rapid burst skip gen N -> N+1 -> N+2 -> N+3 (indices 2 -> 3 -> 4 -> 5).
            engine.play_queue_index(2);
            engine.play_queue_index(3);
            engine.play_queue_index(4);
            engine.play_queue_index(5);

            let mut settled_6 = false;
            for _ in 0..150 {
                let s = engine.snapshot();
                if s.active_track.as_ref().map(|t| t.id) == Some(6)
                    && !s.is_buffering
                    && s.is_playing
                    && s.active_voices >= 1
                    && s.confirmed_generation_id == s.generation_id
                {
                    settled_6 = true;
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            srv_cancel.cancel();
            assert!(
                settled_6,
                "rapid burst skip (N -> N+1 -> N+2 -> N+3) must always commit latest track into active playback: {:?}",
                engine.snapshot()
            );
        });
    }

    #[test]
    fn play_resume_recovers_when_mixer_has_zero_voices_with_active_track() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("tokio runtime");

        rt.block_on(async {
            let listener = TcpListener::bind("127.0.0.1:0")
                .await
                .expect("bind");
            let addr = listener.local_addr().expect("addr");
            let wav = Arc::new(make_test_wav_48k(0, 48_000 * 3, 440.0));
            let srv_cancel = CancellationToken::new();
            let srv_cancel_bg = srv_cancel.clone();

            tokio::spawn(async move {
                loop {
                    let accepted = tokio::select! {
                        _ = srv_cancel_bg.cancelled() => break,
                        res = listener.accept() => res,
                    };
                    let Ok((mut sock, _)) = accepted else {
                        break;
                    };
                    let wav = Arc::clone(&wav);
                    tokio::spawn(async move {
                        let mut buf = [0u8; 2048];
                        while let Ok(n) = sock.read(&mut buf).await {
                            if n == 0 {
                                break;
                            }
                            let req = String::from_utf8_lossy(&buf[..n]);
                            let path = req
                                .lines()
                                .next()
                                .and_then(|l| l.split_whitespace().nth(1))
                                .unwrap_or("/");
                            if let Some(rest) = path.strip_prefix("/api/track_") {
                                let id_str = rest.split('?').next().unwrap_or("1");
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
                                    wav.len()
                                );
                                let _ = sock.write_all(hdr.as_bytes()).await;
                                let _ = sock.write_all(&wav).await;
                            }
                        }
                    });
                }
            });

            let db = Db::open_in_memory().expect("db");
            db.set_cached_client_id("ValidCachedClientIdToken1234567890")
                .expect("seed client_id");
            let sc = ScClient::new(db.clone()).expect("sc");
            let engine = AudioEngine::new_headless_for_test(sc, db, rt.handle().clone(), 48_000);

            let make_track = |id: u64| Track {
                id,
                title: format!("Recover {id}"),
                artist: "Bông".into(),
                duration_ms: 3_000,
                artwork_url: None,
                waveform_url: None,
                permalink_url: format!("https://soundcloud.com/bong/rec-{id}"),
                transcodings: vec![Transcoding {
                    url: format!("http://{addr}/api/track_{id}"),
                    protocol: StreamProtocol::Progressive,
                    mime_type: "audio/wav".into(),
                    quality: "sq".into(),
                    snipped: false,
                    preset: None,
                }],
            };

            // 1. Start Track 2 (the last track in a 2-track queue so monitor_tick cannot auto-advance).
            engine.set_queue_and_play(vec![make_track(1), make_track(2)], 1);
            let mut playing_2 = false;
            for _ in 0..100 {
                let s = engine.snapshot();
                if s.active_voices >= 1 && s.is_playing && !s.is_buffering {
                    playing_2 = true;
                    break;
                }
                tokio::time::sleep(Duration::from_millis(15)).await;
            }
            assert!(playing_2, "Track 2 did not start playing");

            // 2. Simulate dead silent mixer (0 active voices, no active_load, current track still selected).
            send_mixer_cmd(&engine.inner.cmd_tx, MixerCmd::StopAll { fade_out_ms: 0 });
            if let Ok(mut st) = engine.inner.state.lock() {
                if let Some(load) = st.active_load.take() {
                    load.cancel.cancel();
                }
                st.snapshot.is_playing = false;
                st.desired_paused = true;
            }
            for _ in 0..50 {
                if engine.snapshot().active_voices == 0 {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(15)).await;
            }
            let dead_snap = engine.snapshot();
            assert_eq!(dead_snap.active_voices, 0);
            assert!(dead_snap.generation_id >= 1);
            assert_eq!(dead_snap.active_track.as_ref().map(|t| t.id), Some(2));

            // Pressing Play (toggle_pause) must automatically re-trigger Track 2 and preserve the queue!
            engine.toggle_pause();
            let mut recovered_toggle = false;
            for _ in 0..120 {
                let s = engine.snapshot();
                if s.active_voices >= 1
                    && s.is_playing
                    && !s.is_buffering
                    && s.active_track.as_ref().map(|t| t.id) == Some(2)
                    && s.generation_id > dead_snap.generation_id
                {
                    recovered_toggle = true;
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            assert!(
                recovered_toggle,
                "toggle_pause must recover playback when mixer has 0 voices: {:?}",
                engine.snapshot()
            );
            assert_eq!(engine.snapshot().queue.len(), 2, "recovery must preserve queue");

            // 3. Repeat with desired_paused == false and set_paused(false) (e.g. end-of-queue / stalled state).
            let gen_before_set = engine.snapshot().generation_id;
            send_mixer_cmd(&engine.inner.cmd_tx, MixerCmd::StopAll { fade_out_ms: 0 });
            if let Ok(mut st) = engine.inner.state.lock() {
                if let Some(load) = st.active_load.take() {
                    load.cancel.cancel();
                }
                st.snapshot.is_playing = false;
                st.desired_paused = false;
            }
            for _ in 0..50 {
                if engine.snapshot().active_voices == 0 {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(15)).await;
            }
            engine.set_paused(false);
            let mut recovered_set_paused = false;
            for _ in 0..120 {
                let s = engine.snapshot();
                if s.active_voices >= 1
                    && s.is_playing
                    && !s.is_buffering
                    && s.active_track.as_ref().map(|t| t.id) == Some(2)
                    && s.generation_id > gen_before_set
                {
                    recovered_set_paused = true;
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            srv_cancel.cancel();
            assert!(
                recovered_set_paused,
                "set_paused(false) must recover playback when mixer has 0 voices: {:?}",
                engine.snapshot()
            );
            assert_eq!(engine.snapshot().queue.len(), 2, "recovery must preserve queue");
        });
    }

    #[test]
    fn volume_drag_while_paused_does_not_fill_cmd_queue_and_engine_drops_cleanly() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("test tokio runtime");
        rt.block_on(async {
            let db = Db::open_in_memory().expect("in-memory db");
            let sc = ScClient::new(db.clone()).expect("sc client");
            let engine = AudioEngine::new_headless_for_test(
                sc,
                db,
                tokio::runtime::Handle::current(),
                48_000,
            );
            for i in 0..200 {
                engine.set_volume((i as f32) / 200.0);
                engine.set_instant_pause(i % 2 == 0);
            }
            let occupied = engine
                .inner
                .cmd_tx
                .lock()
                .expect("cmd_tx lock")
                .occupied_len();
            assert_eq!(
                occupied, 0,
                "volume/instant_pause updates must stay lock-free and never flood cmd_tx"
            );

            let weak = Arc::downgrade(&engine.inner);
            drop(engine);
            // Allow monitor task / db worker a brief yield to drop any temporary upgrade.
            for _ in 0..40 {
                if weak.upgrade().is_none() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            assert!(
                weak.upgrade().is_none(),
                "EngineInner must not be kept alive by spawn_monitor_loop cycle"
            );
        });
    }

    #[test]
    fn spawn_monitor_loop_parks_when_idle_or_paused_wakes_on_command_and_drops_prefetch_when_paused_hidden() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("test tokio runtime");
        rt.block_on(async {
            let db = Db::open_in_memory().expect("in-memory db");
            let sc = ScClient::new(db.clone()).expect("sc client");
            let engine = AudioEngine::new_headless_for_test(
                sc,
                db,
                tokio::runtime::Handle::current(),
                48_000,
            );

            // 1. Idle engine parks immediately with zero 20 Hz polling ticks.
            tokio::time::sleep(Duration::from_millis(180)).await;
            assert!(
                engine.inner.monitor_parked.load(Ordering::Acquire),
                "idle monitor loop must park on Notify instead of polling at 20 Hz"
            );
            assert_eq!(
                engine.inner.monitor_ticks.load(Ordering::Acquire),
                0,
                "idle monitor loop must not burn ticks while parked"
            );

            // 2. Active playback wakes the monitor immediately and ticks at 50 ms.
            let t1 = Track {
                id: 901,
                title: "Deck A".into(),
                artist: "Artist".into(),
                duration_ms: 180_000,
                artwork_url: None,
                permalink_url: "https://soundcloud.com/a/1".into(),
                waveform_url: None,
                transcodings: Vec::new(),
            };
            let t2 = Track {
                id: 902,
                title: "Deck B".into(),
                artist: "Artist".into(),
                duration_ms: 180_000,
                artwork_url: None,
                permalink_url: "https://soundcloud.com/a/2".into(),
                waveform_url: None,
                transcodings: Vec::new(),
            };
            {
                let mut st = engine.inner.state.lock().expect("state lock");
                st.snapshot.active_track = Some(t1.clone());
                st.snapshot.duration_ms = t1.duration_ms;
                st.snapshot.generation_id = 1;
                st.snapshot.queue = Arc::from([t1.clone(), t2.clone()]);
                st.snapshot.queue_index = Some(0);
                st.snapshot.is_playing = true;
                st.desired_paused = false;
                st.active_load = Some(ActiveMixerLoad {
                    generation_id: 1,
                    cancel: CancellationToken::new(),
                    has_audio: Arc::new(AtomicBool::new(true)),
                    error: Arc::new(Mutex::new(None)),
                    committed_at: Instant::now(),
                });
                st.prefetched_next = Some(Arc::new(Mutex::new(PrefetchedDeck {
                    track: t2.clone(),
                    queue_index: 1,
                    cancel: CancellationToken::new(),
                    stage: PrefetchStage::Arming {
                        ready_notify: Arc::new(Notify::new()),
                    },
                })));
            }
            engine.inner.wake_monitor();
            tokio::time::sleep(Duration::from_millis(140)).await;
            let active_ticks = engine.inner.monitor_ticks.load(Ordering::Acquire);
            assert!(
                active_ticks >= 2,
                "active playback must wake monitor and tick periodically (got {active_ticks})"
            );

            // 3. Pausing parks the monitor again and does not schedule Deck B prefetch;
            // hiding while paused drops `prefetched_next` immediately.
            engine.set_paused(true);
            tokio::time::sleep(Duration::from_millis(40)).await;
            let ticks_after_pause = engine.inner.monitor_ticks.load(Ordering::Acquire);
            tokio::time::sleep(Duration::from_millis(160)).await;
            assert!(
                engine.inner.monitor_parked.load(Ordering::Acquire),
                "paused monitor loop must park on Notify"
            );
            assert_eq!(
                engine.inner.monitor_ticks.load(Ordering::Acquire),
                ticks_after_pause,
                "paused monitor loop must not keep polling at 20 Hz"
            );

            engine.set_window_hidden(true);
            {
                let st = engine.inner.state.lock().expect("state lock");
                assert!(
                    st.prefetched_next.is_none(),
                    "paused + hidden must drop prefetched_next (Deck B)"
                );
                assert!(
                    st.active_load.is_some(),
                    "paused + hidden must preserve Deck A active_load"
                );
            }
        });
    }

    #[test]
    fn local_first_playback_uses_local_file_without_network_and_falls_back_when_deleted() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("test tokio runtime");

        let dir = std::env::temp_dir().join(format!(
            "bong_local_first_audio_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let local_wav_path = dir.join("777.wav");

        // Build a valid 48 kHz stereo WAV (~250 ms = 12,000 frames).
        let frames = 12_000usize;
        let data_bytes = (frames * 4) as u32;
        let mut wav = Vec::with_capacity(44 + data_bytes as usize);
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36u32 + data_bytes).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&48_000u32.to_le_bytes());
        wav.extend_from_slice(&192_000u32.to_le_bytes());
        wav.extend_from_slice(&4u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&data_bytes.to_le_bytes());
        for i in 0..frames {
            let s = if i % 64 < 32 { 6_000i16 } else { -6_000i16 };
            wav.extend_from_slice(&s.to_le_bytes());
            wav.extend_from_slice(&s.to_le_bytes());
        }
        std::fs::write(&local_wav_path, &wav).unwrap();

        rt.block_on(async {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            let base = format!("http://127.0.0.1:{}", addr.port());
            let net_hits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
            let net_hits_srv = Arc::clone(&net_hits);
            let wav_srv = wav.clone();
            let srv_cancel = CancellationToken::new();
            let srv_cancel_c = srv_cancel.clone();
            let base_srv = base.clone();

            tokio::spawn(async move {
                loop {
                    let accepted = tokio::select! {
                        _ = srv_cancel_c.cancelled() => break,
                        res = listener.accept() => res,
                    };
                    let Ok((mut sock, _)) = accepted else { break };
                    let hits = Arc::clone(&net_hits_srv);
                    let wav_body = wav_srv.clone();
                    let b = base_srv.clone();
                    tokio::spawn(async move {
                        let mut buf = [0u8; 2048];
                        let Ok(n) = sock.read(&mut buf).await else { return };
                        let req = String::from_utf8_lossy(&buf[..n]);
                        let path = req
                            .lines()
                            .next()
                            .and_then(|l| l.split_whitespace().nth(1))
                            .unwrap_or("/");
                        hits.fetch_add(1, Ordering::AcqRel);
                        if path.starts_with("/resolve-stream") {
                            let body = format!(r#"{{"url":"{b}/audio.wav"}}"#);
                            let resp = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                body.len(),
                                body
                            );
                            let _ = sock.write_all(resp.as_bytes()).await;
                        } else if path.starts_with("/audio.wav") {
                            let hdr = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: audio/wav\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                wav_body.len()
                            );
                            let _ = sock.write_all(hdr.as_bytes()).await;
                            let _ = sock.write_all(&wav_body).await;
                        } else {
                            let _ = sock.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n").await;
                        }
                    });
                }
            });

            let db = Db::open_in_memory().unwrap();
            db.set_cached_client_id("local-first-cid").unwrap();
            let sc = ScClient::new_with_api_base(db.clone(), &base).unwrap();
            let engine = AudioEngine::new_headless_for_test(
                sc,
                db,
                tokio::runtime::Handle::current(),
                48_000,
            );

            let dl_index = Arc::new(crate::downloads::DownloadIndex::new());
            dl_index.insert(
                777,
                crate::downloads::LocalDownloadEntry {
                    audio_path: local_wav_path.clone(),
                    cover_path: None,
                    mime: Some("audio/wav".to_string()),
                    preset: None,
                },
            );
            let stale_notified = Arc::new(AtomicBool::new(false));
            let stale_flag = Arc::clone(&stale_notified);
            engine.set_download_index(
                Arc::clone(&dl_index),
                Some(Arc::new(move |id| {
                    if id == 777 {
                        stale_flag.store(true, Ordering::Release);
                    }
                })),
            );

            let track = Track {
                id: 777,
                title: "Local First".to_string(),
                artist: "Artist".to_string(),
                duration_ms: 250,
                artwork_url: None,
                waveform_url: None,
                permalink_url: "https://soundcloud.com/a/777".to_string(),
                transcodings: vec![crate::models::Transcoding {
                    url: format!("{base}/resolve-stream"),
                    protocol: crate::models::StreamProtocol::Progressive,
                    mime_type: "audio/wav".to_string(),
                    quality: "hq".to_string(),
                    preset: None,
                    snipped: false,
                }],
            };

            // 1. Local file present -> plays purely from disk with ZERO network hits.
            let cancel1 = CancellationToken::new();
            let (sess1, decoded1) = try_start_local_or_network_decoder(
                &engine.inner,
                &track,
                1,
                50,
                48_000,
                None,
                512 * 1024,
                true,
                false,
                None,
                cancel1,
            )
            .await
            .expect("local file playback + seek should succeed");
            assert_eq!(sess1.track_id, 777);
            assert_eq!(decoded1.probed_sample_rate, 48_000);
            assert_eq!(
                net_hits.load(Ordering::Acquire),
                0,
                "local-first playback must make zero network requests"
            );
            drop(decoded1);

            // 1b. Seeking past EOF on a valid local file must NOT evict the download or call stale callback.
            let cancel_eof = CancellationToken::new();
            let eof_seek = try_start_local_or_network_decoder(
                &engine.inner,
                &track,
                99,
                5_000,
                48_000,
                None,
                512 * 1024,
                true,
                false,
                None,
                cancel_eof,
            )
            .await;
            assert!(eof_seek.is_err(), "seeking past EOF should return error");
            assert!(
                !stale_notified.load(Ordering::Acquire),
                "seeking past EOF on an intact local file must not trigger stale deletion"
            );
            assert!(
                dl_index.contains(777),
                "seeking past EOF on an intact local file must keep DownloadIndex entry"
            );
            assert_eq!(
                net_hits.load(Ordering::Acquire),
                0,
                "seeking past EOF on an intact local file must not hit network"
            );

            // 2. Delete local file -> invokes stale callback, clears index, falls back to network!
            std::fs::remove_file(&local_wav_path).unwrap();
            let cancel2 = CancellationToken::new();
            let (_sess2, decoded2) = try_start_local_or_network_decoder(
                &engine.inner,
                &track,
                2,
                0,
                48_000,
                None,
                512 * 1024,
                false,
                false,
                None,
                cancel2,
            )
            .await
            .expect("deleted local file must fall back seamlessly to network stream");
            assert!(
                stale_notified.load(Ordering::Acquire),
                "missing local file must invoke stale download callback"
            );
            assert!(
                !dl_index.contains(777),
                "missing local file must be evicted from DownloadIndex"
            );
            assert!(
                net_hits.load(Ordering::Acquire) >= 1,
                "fallback must fetch stream from network"
            );
            assert_eq!(decoded2.probed_sample_rate, 48_000);

            srv_cancel.cancel();
        });

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn local_file_decoder_honors_180ms_cold_prebuffer_and_zero_crossfade_preserves_20ms_tail() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("test tokio runtime");

        let dir = std::env::temp_dir().join(format!(
            "bong_local_prebuf_fade_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let wav_path = dir.join("prebuf.wav");
        // 500 ms stereo 48 kHz WAV
        let wav = make_test_wav_48k(0, 24_000, 440.0);
        std::fs::write(&wav_path, &wav).unwrap();

        rt.block_on(async {
            let cancel_fg = CancellationToken::new();
            let fg = spawn_local_file_decoder_verified(
                &tokio::runtime::Handle::current(),
                wav_path.clone(),
                Some("audio/wav".to_string()),
                0,
                48_000,
                false,
                false,
                cancel_fg.clone(),
            )
            .await
            .expect("local cold foreground decode");
            let min_180ms_samples = ((48_000usize * 180) / 1000) * 2;
            assert!(
                fg.pcm_rx.occupied_len() >= min_180ms_samples,
                "local cold foreground decode must pre-buffer >=180ms ({min_180ms_samples} samples), got {}",
                fg.pcm_rx.occupied_len()
            );
            cancel_fg.cancel();

            // Outgoing cancel with mandatory MICRO_RAMP_MS floor stays alive during 20ms anti-click tail.
            let prev_cancel = CancellationToken::new();
            let shutdown = CancellationToken::new();
            let zero_params = compute_automix_params(
                TransitionKind::ManualSwitch,
                false,
                0,
                CrossfadeStyle::Smooth,
                180_000,
            );
            assert_eq!(zero_params.crossfade_ms, 0);
            cancel_outgoing_after_fade(
                &tokio::runtime::Handle::current(),
                shutdown,
                prev_cancel.clone(),
                zero_params.crossfade_ms.max(MICRO_RAMP_MS),
                false,
            );
            tokio::time::sleep(Duration::from_millis(40)).await;
            assert!(
                !prev_cancel.is_cancelled(),
                "outgoing decoder must stay alive across the 20ms anti-click crossfade"
            );
            tokio::time::sleep(Duration::from_millis(140)).await;
            assert!(
                prev_cancel.is_cancelled(),
                "outgoing decoder must cancel cleanly once fade tail + headroom finishes"
            );
        });

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn duplicate_manual_play_within_dedup_window_is_ignored_while_pending_and_after_commit() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("test tokio runtime");

        rt.block_on(async {
            let listener = TcpListener::bind("127.0.0.1:0")
                .await
                .expect("bind test server");
            let addr = listener.local_addr().expect("local addr");
            let wav = Arc::new(make_test_wav_48k(0, 48_000 * 2, 440.0));
            let gate_open = Arc::new(AtomicBool::new(false));
            let gate_notify = Arc::new(tokio::sync::Notify::new());
            let srv_cancel = CancellationToken::new();
            let srv_cancel_bg = srv_cancel.clone();
            let wav_c = Arc::clone(&wav);
            let gate_open_c = Arc::clone(&gate_open);
            let gate_notify_c = Arc::clone(&gate_notify);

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
                    let gate_open_c = Arc::clone(&gate_open_c);
                    let gate_notify_c = Arc::clone(&gate_notify_c);
                    tokio::spawn(async move {
                        let mut buf = [0u8; 2048];
                        while let Ok(n) = sock.read(&mut buf).await {
                            if n == 0 {
                                break;
                            }
                            let req = String::from_utf8_lossy(&buf[..n]);
                            let path = req
                                .lines()
                                .next()
                                .and_then(|l| l.split_whitespace().nth(1))
                                .unwrap_or("/");
                            if path.starts_with("/api/track_1") {
                                while !gate_open_c.load(Ordering::Acquire) {
                                    gate_notify_c.notified().await;
                                }
                                let body = format!(r#"{{"url":"http://{addr}/media/1.wav"}}"#);
                                let resp = format!(
                                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
                                    body.len(),
                                    body
                                );
                                let _ = sock.write_all(resp.as_bytes()).await;
                            } else if path.starts_with("/media/1.wav") {
                                let hdr = format!(
                                    "HTTP/1.1 200 OK\r\nContent-Type: audio/wav\r\nContent-Length: {}\r\n\r\n",
                                    wav_c.len()
                                );
                                let _ = sock.write_all(hdr.as_bytes()).await;
                                let _ = sock.write_all(&wav_c).await;
                            }
                        }
                    });
                }
            });

            let db = Db::open_in_memory().expect("in-memory db");
            db.set_cached_client_id("ValidCachedClientIdToken1234567890")
                .expect("seed client_id");
            let sc = ScClient::new(db.clone()).expect("sc");
            let engine = AudioEngine::new_headless_for_test(sc, db, rt.handle().clone(), 48_000);

            let track1 = Track {
                id: 1,
                title: "Dedup Track".into(),
                artist: "Bông".into(),
                duration_ms: 2_000,
                artwork_url: None,
                waveform_url: None,
                permalink_url: "https://soundcloud.com/bong/1".into(),
                transcodings: vec![Transcoding {
                    url: format!("http://{addr}/api/track_1"),
                    protocol: StreamProtocol::Progressive,
                    mime_type: "audio/wav".into(),
                    quality: "sq".into(),
                    snipped: false,
                    preset: None,
                }],
            };

            engine.play_track_now(track1.clone());
            let (pending_cancel, switch_t0) = {
                let st = engine.inner.state.lock().expect("state lock");
                let pending = st.pending_load.as_ref().expect("track 1 pending");
                assert_eq!((pending.generation_id, pending.track_id), (1, 1));
                (pending.cancel.clone(), st.last_switch_at.expect("switch_at"))
            };

            // Duplicate play_track_now & play_queue_index while pending must be ignored cleanly.
            engine.play_track_now(track1.clone());
            engine.play_queue_index(0);
            {
                let st = engine.inner.state.lock().expect("state lock");
                assert_eq!(st.next_generation, 1);
                assert_eq!(st.snapshot.generation_id, 1);
                assert!(!pending_cancel.is_cancelled());
                assert_eq!(st.last_switch_at, Some(switch_t0));
            }

            // Commit Track 1 and verify duplicate click right after commit is also ignored.
            gate_open.store(true, Ordering::Release);
            gate_notify.notify_waiters();
            let mut committed = false;
            for _ in 0..80 {
                let snap = engine.snapshot();
                if !snap.is_buffering && snap.confirmed_generation_id == 1 && snap.active_voices == 1 {
                    committed = true;
                    break;
                }
                tokio::time::sleep(Duration::from_millis(15)).await;
            }
            assert!(committed, "track 1 failed to commit");

            let switch_t1 = Instant::now();
            {
                let mut st = engine.inner.state.lock().expect("state lock");
                if let Some(load) = st.active_load.as_mut() {
                    load.committed_at = switch_t1;
                }
                st.last_switch_at = Some(switch_t1);
            }

            engine.play_track_now(track1.clone());
            engine.play_queue_index(0);
            {
                let st = engine.inner.state.lock().expect("state lock");
                assert_eq!(st.next_generation, 1);
                assert!(st.pending_load.is_none());
                assert_eq!(st.last_switch_at, Some(switch_t1));
            }

            // Failed / silent track retry must NEVER be blocked by duplicate-click dedup.
            send_mixer_cmd(&engine.inner.cmd_tx, MixerCmd::StopAll { fade_out_ms: 0 });
            for _ in 0..40 {
                if engine.snapshot().active_voices == 0 {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            {
                let mut st = engine.inner.state.lock().expect("state lock");
                st.snapshot.last_error = Some("stream failed".into());
            }
            engine.play_track_now(track1);
            assert_eq!(engine.inner.state.lock().expect("state lock").next_generation, 2);

            srv_cancel.cancel();
        });
    }

    #[test]
    fn rapid_skip_across_different_tracks_still_advances_generation_and_marks_rapid_skip() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("test tokio runtime");

        rt.block_on(async {
            let listener = TcpListener::bind("127.0.0.1:0")
                .await
                .expect("bind test server");
            let addr = listener.local_addr().expect("local addr");
            let wav3 = Arc::new(make_test_wav_48k(0, 48_000 * 2, 520.0));
            let srv_cancel = CancellationToken::new();
            let srv_cancel_bg = srv_cancel.clone();
            let wav3_c = Arc::clone(&wav3);

            tokio::spawn(async move {
                loop {
                    let accepted = tokio::select! {
                        _ = srv_cancel_bg.cancelled() => break,
                        res = listener.accept() => res,
                    };
                    let Ok((mut sock, _)) = accepted else {
                        break;
                    };
                    let wav3_c = Arc::clone(&wav3_c);
                    tokio::spawn(async move {
                        let mut buf = [0u8; 2048];
                        while let Ok(n) = sock.read(&mut buf).await {
                            if n == 0 {
                                break;
                            }
                            let req = String::from_utf8_lossy(&buf[..n]);
                            let path = req
                                .lines()
                                .next()
                                .and_then(|l| l.split_whitespace().nth(1))
                                .unwrap_or("/");
                            if path.starts_with("/api/track_1") || path.starts_with("/api/track_2") {
                                tokio::time::sleep(Duration::from_secs(5)).await;
                                break;
                            } else if path.starts_with("/api/track_3") {
                                let body = format!(r#"{{"url":"http://{addr}/media/3.wav"}}"#);
                                let resp = format!(
                                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
                                    body.len(),
                                    body
                                );
                                let _ = sock.write_all(resp.as_bytes()).await;
                            } else if path.starts_with("/media/3.wav") {
                                let hdr = format!(
                                    "HTTP/1.1 200 OK\r\nContent-Type: audio/wav\r\nContent-Length: {}\r\n\r\n",
                                    wav3_c.len()
                                );
                                let _ = sock.write_all(hdr.as_bytes()).await;
                                let _ = sock.write_all(&wav3_c).await;
                            }
                        }
                    });
                }
            });

            let db = Db::open_in_memory().expect("in-memory db");
            db.set_cached_client_id("ValidCachedClientIdToken1234567890")
                .expect("seed client_id");
            let sc = ScClient::new(db.clone()).expect("sc");
            let engine = AudioEngine::new_headless_for_test(sc, db, rt.handle().clone(), 48_000);

            let make_track = |id: u64| Track {
                id,
                title: format!("Track {id}"),
                artist: "Bông".into(),
                duration_ms: 2_000,
                artwork_url: None,
                waveform_url: None,
                permalink_url: format!("https://soundcloud.com/bong/{id}"),
                transcodings: vec![Transcoding {
                    url: format!("http://{addr}/api/track_{id}"),
                    protocol: StreamProtocol::Progressive,
                    mime_type: "audio/wav".into(),
                    quality: "sq".into(),
                    snipped: false,
                    preset: None,
                }],
            };

            let t1 = make_track(1);
            let t2 = make_track(2);
            let t3 = make_track(3);

            engine.play_track_now(t1.clone());
            let cancel1 = engine
                .inner
                .state
                .lock()
                .expect("state lock")
                .pending_load
                .as_ref()
                .expect("t1 pending")
                .cancel
                .clone();

            // Rapid skip to a different track via play_track_now (< 800 ms) must advance gen & cancel t1.
            engine.play_track_now(t2);
            assert!(cancel1.is_cancelled());
            let cancel2 = {
                let st = engine.inner.state.lock().expect("state lock");
                assert_eq!(st.next_generation, 2);
                let p = st.pending_load.as_ref().expect("t2 pending");
                assert_eq!((p.generation_id, p.track_id), (2, 2));
                p.cancel.clone()
            };

            // Rapid skip via play_queue_index across different track_ids must advance gen & mark rapid_skip.
            engine.enqueue(t1);
            engine.enqueue(t3);
            engine.play_queue_index(1);
            assert!(cancel2.is_cancelled());
            {
                let mut st = engine.inner.state.lock().expect("state lock");
                assert_eq!(st.next_generation, 3);
                assert!(st.detect_and_mark_manual_switch(false));
            }
            engine.play_queue_index(2);

            let mut played_3 = false;
            for _ in 0..80 {
                let snap = engine.snapshot();
                if snap.active_track.as_ref().map(|t| t.id) == Some(3) && !snap.is_buffering {
                    played_3 = true;
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            assert!(played_3, "rapid-skip to track 3 did not finish loading");

            srv_cancel.cancel();
        });
    }
}
