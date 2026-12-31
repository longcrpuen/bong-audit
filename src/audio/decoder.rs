use std::collections::{HashMap, VecDeque};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, LazyLock, Mutex};
use std::time::Duration;

use reqwest::StatusCode;
use reqwest::header::{CONTENT_RANGE, RANGE};
use ringbuf::traits::{Consumer, Observer, Producer, Split};
use ringbuf::{HeapCons, HeapProd, HeapRb};
use symphonia::core::codecs::audio::well_known::{
    CODEC_ID_AAC, CODEC_ID_MP1, CODEC_ID_MP2, CODEC_ID_MP3, CODEC_ID_OPUS,
};
use symphonia::core::codecs::audio::{AudioCodecId, AudioDecoderOptions};
use symphonia::core::codecs::registry::CodecRegistry;
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::probe::{Hint, Probe};
use symphonia::core::formats::{FormatOptions, SeekMode, SeekTo, TrackType};
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::packet::Packet;
use symphonia::core::units::{Time, TimeBase};
use symphonia_opus::OpusDecoder;
use tokio::sync::{Notify, oneshot, watch};
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};

use crate::audio::resampler::StereoResampler;
use crate::models::{HlsSegment, StreamInfo, StreamProtocol, Track};
use crate::sc_api::{ScClient, ScError, stream};

/// Symphonia audio codec identifier alias for decoder preroll and skip helpers.
pub type CodecId = AudioCodecId;

/// Maximum compressed stream bytes buffered per active Deck A voice (2 MB).
pub const MAX_COMPRESSED_BUFFER_BYTES: usize = 2 * 1024 * 1024;

/// Bounded compressed stream bytes for armed Deck B background prefetch (512 KB), keeping
/// Deck B's total memory (1.54 MB 4s PCM + 512 KB compressed + 256 KB stack) strictly <= 3 MB.
pub const PREFETCH_COMPRESSED_BUFFER_BYTES: usize = 512 * 1024;

/// Decoded stereo PCM ring buffer capacity per voice (~1.5 MB / 4s at 48 kHz stereo).
pub const PCM_RINGBUF_SAMPLES: usize = 48_000 * 2 * 4;

/// Bounded per-track HLS segment LRU cache budget (3 MB).
pub const HLS_SEGMENT_CACHE_MAX_BYTES: usize = 3 * 1024 * 1024;

/// Compact stack size for blocking Symphonia decoder threads (256 KB vs 2 MB Windows default).
const DECODER_THREAD_STACK_BYTES: usize = 256 * 1024;

/// Per-request and per-chunk stall timeout for progressive and HLS media reads.
pub const STREAM_STALL_TIMEOUT: Duration = Duration::from_secs(10);

type InitSignal = Arc<Mutex<Option<oneshot::Sender<Result<u32, String>>>>>;

static CODEC_REGISTRY: LazyLock<CodecRegistry> = LazyLock::new(build_codec_registry);
static FORMAT_PROBE: LazyLock<Probe> = LazyLock::new(build_format_probe);

/// Builds a Symphonia `CodecRegistry` explicitly registering MP1/MP2/MP3, AAC, PCM, Vorbis,
/// FLAC, ALAC, ADPCM, and `symphonia-opus` (`CODEC_ID_OPUS`).
pub fn build_codec_registry() -> CodecRegistry {
    let mut registry = CodecRegistry::new();
    symphonia::default::register_enabled_codecs(&mut registry);
    registry.register_audio_decoder::<symphonia::default::codecs::MpaDecoder>();
    registry.register_audio_decoder::<symphonia::default::codecs::AacDecoder>();
    registry.register_audio_decoder::<symphonia::default::codecs::PcmDecoder>();
    registry.register_audio_decoder::<symphonia::default::codecs::VorbisDecoder>();
    registry.register_audio_decoder::<symphonia::default::codecs::FlacDecoder>();
    registry.register_audio_decoder::<symphonia::default::codecs::AlacDecoder>();
    registry.register_audio_decoder::<symphonia::default::codecs::AdpcmDecoder>();
    registry.register_audio_decoder::<OpusDecoder>();
    registry
}

/// Builds a Symphonia `Probe` explicitly registering all enabled container and ID3/tag readers.
pub fn build_format_probe() -> Probe {
    let mut probe = Probe::default();
    symphonia::default::register_enabled_formats(&mut probe);
    probe
}

/// Returns `true` when this build's Symphonia codec registry and format probe support Ogg/Opus.
pub fn supports_ogg_opus() -> bool {
    static SUPPORTED: LazyLock<bool> = LazyLock::new(|| {
        if CODEC_REGISTRY.get_audio_decoder(CODEC_ID_OPUS).is_none() {
            return false;
        }
        let mut ogg_probe = [0u8; 32];
        ogg_probe[..4].copy_from_slice(b"OggS");
        let mss = MediaSourceStream::new(Box::new(io::Cursor::new(ogg_probe)), Default::default());
        let mut hint = Hint::new();
        hint.with_extension("ogg");
        !matches!(
            FORMAT_PROBE.probe(&hint, mss, FormatOptions::default(), MetadataOptions::default()),
            Err(SymphoniaError::Unsupported(_))
        )
    });
    *SUPPORTED
}

fn resolve_init_signal(signal: &InitSignal, result: Result<u32, String>) {
    if let Ok(mut guard) = signal.lock() {
        if let Some(tx) = guard.take() {
            let _ = tx.send(result);
        }
    }
}

struct ByteQueue {
    buf: VecDeque<u8>,
    eof: bool,
    cancelled: bool,
}

struct SharedByteBuffer {
    state: Mutex<ByteQueue>,
    read_cv: Condvar,
    write_notify: Notify,
    capacity: usize,
    byte_len: Option<u64>,
    cancel: CancellationToken,
}

impl SharedByteBuffer {
    fn new(capacity: usize, byte_len: Option<u64>, cancel: CancellationToken) -> Self {
        Self {
            state: Mutex::new(ByteQueue {
                buf: VecDeque::with_capacity(capacity.min(64 * 1024)),
                eof: false,
                cancelled: false,
            }),
            read_cv: Condvar::new(),
            write_notify: Notify::new(),
            capacity: capacity.max(1),
            byte_len,
            cancel,
        }
    }

    async fn push_bytes(&self, mut data: &[u8]) -> bool {
        while !data.is_empty() {
            if self.cancel.is_cancelled() {
                self.mark_cancelled();
                return false;
            }

            let notified = self.write_notify.notified();
            {
                let Ok(mut guard) = self.state.lock() else {
                    return false;
                };
                if guard.cancelled {
                    return false;
                }
                let avail = self.capacity.saturating_sub(guard.buf.len());
                if avail > 0 {
                    let take = avail.min(data.len());
                    guard.buf.extend(&data[..take]);
                    data = &data[take..];
                    self.read_cv.notify_all();
                    continue;
                }
            }

            tokio::select! {
                _ = self.cancel.cancelled() => {
                    self.mark_cancelled();
                    return false;
                }
                _ = notified => {}
            }
        }
        true
    }

    fn mark_eof(&self) {
        if let Ok(mut guard) = self.state.lock() {
            guard.eof = true;
            self.read_cv.notify_all();
        }
    }

    fn mark_cancelled(&self) {
        if let Ok(mut guard) = self.state.lock() {
            guard.cancelled = true;
            guard.buf.clear();
            guard.buf.shrink_to_fit();
            self.read_cv.notify_all();
        }
        self.write_notify.notify_one();
    }
}

/// Bounded streaming `MediaSource` backed by a 2 MB `VecDeque` with `Condvar` backpressure.
pub struct StreamingByteSource {
    shared: Arc<SharedByteBuffer>,
}

impl StreamingByteSource {
    fn new(shared: Arc<SharedByteBuffer>) -> Self {
        Self { shared }
    }
}

impl Drop for StreamingByteSource {
    fn drop(&mut self) {
        // Unblock any pending async writer if the decoder exits early.
        self.shared.mark_cancelled();
    }
}

impl Read for StreamingByteSource {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if out.is_empty() {
            return Ok(0);
        }

        let mut guard = self
            .shared
            .state
            .lock()
            .map_err(|_| io::Error::other("stream buffer lock poisoned"))?;

        loop {
            if guard.cancelled || self.shared.cancel.is_cancelled() {
                return Err(io::Error::new(
                    io::ErrorKind::Interrupted,
                    "stream cancelled",
                ));
            }

            if !guard.buf.is_empty() {
                let to_read = out.len().min(guard.buf.len());
                let (head, tail) = guard.buf.as_slices();
                let first = to_read.min(head.len());
                out[..first].copy_from_slice(&head[..first]);
                let rem = to_read - first;
                if rem > 0 {
                    out[first..to_read].copy_from_slice(&tail[..rem]);
                }
                guard.buf.drain(..to_read);
                if guard.buf.len() < 32 * 1024 && guard.buf.capacity() > 256 * 1024 {
                    guard.buf.shrink_to(64 * 1024);
                }
                drop(guard);
                self.shared.write_notify.notify_one();
                return Ok(to_read);
            }

            if guard.eof {
                return Ok(0);
            }

            let (next_guard, _) = self
                .shared
                .read_cv
                .wait_timeout(guard, Duration::from_millis(50))
                .map_err(|_| io::Error::other("stream buffer condvar poisoned"))?;
            guard = next_guard;
        }
    }
}

impl Seek for StreamingByteSource {
    fn seek(&mut self, _pos: SeekFrom) -> io::Result<u64> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "streaming byte source is not seekable",
        ))
    }
}

impl MediaSource for StreamingByteSource {
    fn is_seekable(&self) -> bool {
        false
    }

    fn byte_len(&self) -> Option<u64> {
        self.shared.byte_len
    }
}

struct SegmentBuffer {
    bytes: Vec<u8>,
    completed: Option<Arc<[u8]>>,
    error: Option<String>,
}

/// Progressive shared buffer for an in-flight HLS segment download.
///
/// Readers subscribe to a `watch` version signal (`borrow_and_update` before inspecting `buf`)
/// so concurrent seekers/prefetchers never miss wakeups and can stream bytes before EOF.
pub struct SharedStreamingSegment {
    buf: Mutex<SegmentBuffer>,
    notify_tx: watch::Sender<u64>,
}

/// Hard per-segment byte cap to prevent unbounded RAM growth from malformed CDN responses.
const MAX_HLS_SEGMENT_BYTES: usize = 4 * 1024 * 1024;
/// Cap speculative scrub-prefetch concurrency so rapid scrubbing stays inside RAM budget.
const MAX_PREFETCH_INFLIGHT: usize = 4;

impl SharedStreamingSegment {
    pub fn new() -> Self {
        let (notify_tx, _rx) = watch::channel(0u64);
        Self {
            buf: Mutex::new(SegmentBuffer {
                bytes: Vec::new(),
                completed: None,
                error: None,
            }),
            notify_tx,
        }
    }

    pub fn subscribe(&self) -> watch::Receiver<u64> {
        self.notify_tx.subscribe()
    }

    pub fn append_bytes(&self, chunk: &[u8]) -> Result<(), String> {
        if chunk.is_empty() {
            return Ok(());
        }
        let res = if let Ok(mut guard) = self.buf.lock() {
            if guard.completed.is_some() || guard.error.is_some() {
                return Ok(());
            }
            if guard.bytes.len().saturating_add(chunk.len()) > MAX_HLS_SEGMENT_BYTES {
                Err(format!(
                    "HLS segment exceeded {MAX_HLS_SEGMENT_BYTES} byte limit"
                ))
            } else {
                guard.bytes.extend_from_slice(chunk);
                Ok(())
            }
        } else {
            Ok(())
        };
        if res.is_ok() {
            self.notify_tx.send_modify(|v| *v = v.wrapping_add(1));
        }
        res
    }

    pub fn mark_done(&self) -> Arc<[u8]> {
        let arc = if let Ok(mut guard) = self.buf.lock() {
            if let Some(ref existing) = guard.completed {
                Arc::clone(existing)
            } else {
                let vec = std::mem::take(&mut guard.bytes);
                let arc: Arc<[u8]> = Arc::from(vec);
                guard.completed = Some(Arc::clone(&arc));
                arc
            }
        } else {
            Arc::from([])
        };
        self.notify_tx.send_modify(|v| *v = v.wrapping_add(1));
        arc
    }

    pub fn fail(&self, err: String) {
        if let Ok(mut guard) = self.buf.lock() {
            if guard.completed.is_none() && guard.error.is_none() {
                guard.bytes.clear();
                guard.bytes.shrink_to_fit();
                guard.error = Some(err);
            }
        }
        self.notify_tx.send_modify(|v| *v = v.wrapping_add(1));
    }
}

impl Default for SharedStreamingSegment {
    fn default() -> Self {
        Self::new()
    }
}

/// Entry stored in [`HlsSegmentCache`] for deduplicating segment fetches and serving from RAM.
#[derive(Clone)]
pub enum SegmentCacheEntry {
    Ready(Arc<[u8]>),
    InFlight(Arc<SharedStreamingSegment>),
}

/// Bounded LRU cache of HLS segments (default 3 MB) with in-flight deduplication.
pub struct HlsSegmentCache {
    max_bytes: usize,
    total_bytes: usize,
    entries: HashMap<usize, SegmentCacheEntry>,
    lru_order: VecDeque<usize>,
}

impl HlsSegmentCache {
    pub fn new(max_bytes: usize) -> Self {
        Self {
            max_bytes,
            total_bytes: 0,
            entries: HashMap::new(),
            lru_order: VecDeque::new(),
        }
    }

    pub fn total_bytes(&self) -> usize {
        self.total_bytes
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn inflight_count(&self) -> usize {
        self.entries
            .values()
            .filter(|e| matches!(e, SegmentCacheEntry::InFlight(_)))
            .count()
    }

    pub fn get(&mut self, seg_idx: usize) -> Option<SegmentCacheEntry> {
        let entry = self.entries.get(&seg_idx)?.clone();
        self.touch_lru(seg_idx);
        Some(entry)
    }

    pub fn get_or_insert_inflight(&mut self, seg_idx: usize) -> (SegmentCacheEntry, bool) {
        if let Some(existing) = self.entries.get(&seg_idx) {
            let cloned = existing.clone();
            self.touch_lru(seg_idx);
            return (cloned, false);
        }
        let seg = Arc::new(SharedStreamingSegment::new());
        let entry = SegmentCacheEntry::InFlight(seg);
        self.entries.insert(seg_idx, entry.clone());
        self.lru_order.push_back(seg_idx);
        (entry, true)
    }

    pub fn finish_inflight(
        &mut self,
        seg_idx: usize,
        expected: &Arc<SharedStreamingSegment>,
        data: Arc<[u8]>,
    ) {
        let matches = matches!(
            self.entries.get(&seg_idx),
            Some(SegmentCacheEntry::InFlight(cur)) if Arc::ptr_eq(cur, expected)
        );
        if !matches {
            return;
        }
        if data.len() > self.max_bytes {
            self.remove_entry(seg_idx);
            return;
        }
        self.total_bytes = self.total_bytes.saturating_add(data.len());
        self.entries.insert(seg_idx, SegmentCacheEntry::Ready(data));
        self.touch_lru(seg_idx);
        self.evict_lru_ready(Some(seg_idx));
    }

    pub fn fail_inflight(&mut self, seg_idx: usize, expected: &Arc<SharedStreamingSegment>) {
        let matches = matches!(
            self.entries.get(&seg_idx),
            Some(SegmentCacheEntry::InFlight(cur)) if Arc::ptr_eq(cur, expected)
        );
        if matches {
            self.remove_entry(seg_idx);
        }
    }

    pub fn insert_ready(&mut self, seg_idx: usize, data: Arc<[u8]>) {
        if data.len() > self.max_bytes {
            self.remove_entry(seg_idx);
            return;
        }
        if let Some(SegmentCacheEntry::Ready(prev)) = self.entries.remove(&seg_idx) {
            self.total_bytes = self.total_bytes.saturating_sub(prev.len());
        }
        self.total_bytes = self.total_bytes.saturating_add(data.len());
        self.entries.insert(seg_idx, SegmentCacheEntry::Ready(data));
        self.touch_lru(seg_idx);
        self.evict_lru_ready(Some(seg_idx));
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.lru_order.clear();
        self.total_bytes = 0;
    }

    fn touch_lru(&mut self, seg_idx: usize) {
        if let Some(pos) = self.lru_order.iter().position(|&x| x == seg_idx) {
            self.lru_order.remove(pos);
        }
        self.lru_order.push_back(seg_idx);
    }

    fn remove_entry(&mut self, seg_idx: usize) {
        if let Some(SegmentCacheEntry::Ready(bytes)) = self.entries.remove(&seg_idx) {
            self.total_bytes = self.total_bytes.saturating_sub(bytes.len());
        }
        if let Some(pos) = self.lru_order.iter().position(|&x| x == seg_idx) {
            self.lru_order.remove(pos);
        }
    }

    fn evict_lru_ready(&mut self, protect_idx: Option<usize>) {
        while self.total_bytes > self.max_bytes {
            let victim = self.lru_order.iter().copied().find(|&idx| {
                Some(idx) != protect_idx
                    && matches!(self.entries.get(&idx), Some(SegmentCacheEntry::Ready(_)))
            });
            let Some(victim_idx) = victim else {
                break;
            };
            self.remove_entry(victim_idx);
        }
    }
}

/// Per-track cached stream session storing the resolved CDN `StreamInfo`, parsed HLS `.m3u8`
/// segment table, optional `#EXT-X-MAP` fMP4 init bytes, Ogg BOS/tags header pages,
/// progressive stream byte length, and bounded 3 MB HLS segment LRU cache.
/// Dropped immediately when switching tracks.
pub struct TrackStreamSession {
    pub track_id: u64,
    pub stream_info: StreamInfo,
    hls_playlist: Mutex<Option<Arc<stream::HlsPlaylist>>>,
    hls_init_bytes: Mutex<Option<Arc<[u8]>>>,
    ogg_header_bytes: Mutex<Option<Arc<[u8]>>>,
    progressive_total_bytes: AtomicU64,
    segment_cache: Arc<Mutex<HlsSegmentCache>>,
    session_cancel: CancellationToken,
}

impl TrackStreamSession {
    pub fn new(track_id: u64, stream_info: StreamInfo) -> Self {
        Self {
            track_id,
            stream_info,
            hls_playlist: Mutex::new(None),
            hls_init_bytes: Mutex::new(None),
            ogg_header_bytes: Mutex::new(None),
            progressive_total_bytes: AtomicU64::new(0),
            segment_cache: Arc::new(Mutex::new(HlsSegmentCache::new(
                HLS_SEGMENT_CACHE_MAX_BYTES,
            ))),
            session_cancel: CancellationToken::new(),
        }
    }

    pub fn new_local(track_id: u64, mime: Option<String>, preset: Option<String>) -> Self {
        Self::new(
            track_id,
            StreamInfo {
                url: String::new(),
                protocol: StreamProtocol::Progressive,
                mime_type: mime.unwrap_or_else(|| "audio/mpeg".to_string()),
                preset,
                is_preview: false,
            },
        )
    }

    pub fn cached_hls_playlist(&self) -> Option<Arc<stream::HlsPlaylist>> {
        self.hls_playlist.lock().ok().and_then(|g| g.clone())
    }

    pub fn set_hls_playlist(&self, playlist: Arc<stream::HlsPlaylist>) {
        if let Ok(mut g) = self.hls_playlist.lock() {
            *g = Some(playlist);
        }
    }

    pub fn cached_hls_init_bytes(&self) -> Option<Arc<[u8]>> {
        self.hls_init_bytes.lock().ok().and_then(|g| g.clone())
    }

    pub fn set_hls_init_bytes(&self, bytes: Arc<[u8]>) {
        if let Ok(mut g) = self.hls_init_bytes.lock() {
            *g = Some(bytes);
        }
    }

    pub fn cached_ogg_header_bytes(&self) -> Option<Arc<[u8]>> {
        self.ogg_header_bytes.lock().ok().and_then(|g| g.clone())
    }

    pub fn set_ogg_header_bytes(&self, bytes: Arc<[u8]>) {
        if let Ok(mut g) = self.ogg_header_bytes.lock() {
            *g = Some(bytes);
        }
    }

    pub fn cached_progressive_total_bytes(&self) -> Option<u64> {
        let len = self.progressive_total_bytes.load(Ordering::Acquire);
        (len > 0).then_some(len)
    }

    pub fn set_progressive_total_bytes(&self, total_bytes: u64) {
        if total_bytes > 0 {
            self.progressive_total_bytes
                .store(total_bytes, Ordering::Release);
        }
    }

    pub fn cancel(&self) {
        self.session_cancel.cancel();
    }
}

impl Drop for TrackStreamSession {
    fn drop(&mut self) {
        self.session_cancel.cancel();
        if let Ok(mut cache) = self.segment_cache.lock() {
            cache.clear();
        }
    }
}

/// Parameters for spawning a bounded stream decoder task.
pub struct StreamDecodeRequest {
    pub generation_id: u64,
    pub stream_info: StreamInfo,
    pub session: Option<Arc<TrackStreamSession>>,
    pub duration_ms: u64,
    pub seek_ms: u64,
    pub dst_sample_rate: u32,
    pub compressed_buffer_bytes: usize,
    pub is_seek: bool,
    pub is_prefetch: bool,
    pub reject_low_rate_aac: bool,
    pub yield_while: Option<Arc<AtomicUsize>>,
    pub cancel: CancellationToken,
}

/// Handle to the decoded stereo `f32` PCM stream for a single voice.
pub struct DecodedVoiceStream {
    pub pcm_rx: HeapCons<f32>,
    pub eof: Arc<AtomicBool>,
    pub has_audio: Arc<AtomicBool>,
    pub error: Arc<Mutex<Option<String>>>,
    pub start_offset_frames: u64,
    pub probed_sample_rate: u32,
}

/// Spawns async HTTP streaming + blocking Symphonia decoding into a bounded stereo `f32` ringbuf.
pub fn spawn_stream_decoder(
    sc: ScClient,
    rt: &tokio::runtime::Handle,
    req: StreamDecodeRequest,
) -> DecodedVoiceStream {
    let (decoded, _init_rx) = spawn_stream_decoder_with_signal(sc, rt, req);
    decoded
}

fn spawn_stream_decoder_with_signal(
    sc: ScClient,
    rt: &tokio::runtime::Handle,
    req: StreamDecodeRequest,
) -> (DecodedVoiceStream, oneshot::Receiver<Result<u32, String>>) {
    let rb = HeapRb::<f32>::new(PCM_RINGBUF_SAMPLES);
    let (pcm_tx, pcm_rx) = rb.split();
    let eof = Arc::new(AtomicBool::new(false));
    let has_audio = Arc::new(AtomicBool::new(false));
    let error = Arc::new(Mutex::new(None));
    let start_offset_frames =
        (req.seek_ms.saturating_mul(u64::from(req.dst_sample_rate))) / 1000;
    let (init_tx, init_rx) = oneshot::channel();
    let init_signal: InitSignal = Arc::new(Mutex::new(Some(init_tx)));

    let eof_clone = Arc::clone(&eof);
    let has_audio_clone = Arc::clone(&has_audio);
    let error_clone = Arc::clone(&error);
    let signal_clone = Arc::clone(&init_signal);
    let rt_handle = rt.clone();

    rt.spawn(async move {
        let res = run_feeder_and_decode(
            sc,
            rt_handle,
            req,
            pcm_tx,
            Arc::clone(&eof_clone),
            has_audio_clone,
            Arc::clone(&error_clone),
            Arc::clone(&signal_clone),
        )
        .await;

        if let Err(err_msg) = res {
            resolve_init_signal(&signal_clone, Err(err_msg.clone()));
            if let Ok(mut guard) = error_clone.lock() {
                if guard.is_none() {
                    *guard = Some(err_msg);
                }
            }
            eof_clone.store(true, Ordering::Release);
        }
    });

    (
        DecodedVoiceStream {
            pcm_rx,
            eof,
            has_audio,
            error,
            start_offset_frames,
            probed_sample_rate: 0,
        },
        init_rx,
    )
}

/// Spawns a stream decoder and waits until format probing, codec initialization, and the first
/// decoded audio packet succeed. Immediately cancels and drops buffers if initialization fails.
pub async fn spawn_stream_decoder_verified(
    sc: ScClient,
    rt: &tokio::runtime::Handle,
    req: StreamDecodeRequest,
) -> Result<DecodedVoiceStream, String> {
    let parent_cancel = req.cancel.clone();
    let cand_cancel = parent_cancel.child_token();
    let cand_req = StreamDecodeRequest {
        cancel: cand_cancel.clone(),
        ..req
    };

    let (mut decoded, init_rx) = spawn_stream_decoder_with_signal(sc, rt, cand_req);

    let outcome = tokio::select! {
        _ = parent_cancel.cancelled() => {
            cand_cancel.cancel();
            return Err("cancelled".to_string());
        }
        res = init_rx => res,
    };

    match outcome {
        Ok(Ok(probed_rate)) => {
            decoded.probed_sample_rate = probed_rate;
            Ok(decoded)
        }
        Ok(Err(err_msg)) => {
            cand_cancel.cancel();
            drop(decoded);
            Err(err_msg)
        }
        Err(_) => {
            cand_cancel.cancel();
            drop(decoded);
            Err("decoder initialization aborted unexpectedly".to_string())
        }
    }
}

/// Resolves and starts decoding a `Track`, reusing `preferred_session` without re-calling
/// SoundCloud APIs or re-downloading `.m3u8` unless the cached URL expired (HTTP 403/410) or failed.
#[allow(clippy::too_many_arguments)]
pub async fn start_track_decoder_with_fallback(
    sc: ScClient,
    rt: &tokio::runtime::Handle,
    track: &Track,
    generation_id: u64,
    seek_ms: u64,
    dst_sample_rate: u32,
    preferred_session: Option<Arc<TrackStreamSession>>,
    cancel: CancellationToken,
) -> Result<(Arc<TrackStreamSession>, DecodedVoiceStream), String> {
    start_track_decoder_with_fallback_bounded(
        sc,
        rt,
        track,
        generation_id,
        seek_ms,
        dst_sample_rate,
        preferred_session,
        MAX_COMPRESSED_BUFFER_BYTES,
        cancel,
    )
    .await
}

/// Resolves and starts decoding a `Track` with an explicit compressed byte buffer cap.
#[allow(clippy::too_many_arguments)]
pub async fn start_track_decoder_with_fallback_bounded(
    sc: ScClient,
    rt: &tokio::runtime::Handle,
    track: &Track,
    generation_id: u64,
    seek_ms: u64,
    dst_sample_rate: u32,
    preferred_session: Option<Arc<TrackStreamSession>>,
    compressed_buffer_bytes: usize,
    cancel: CancellationToken,
) -> Result<(Arc<TrackStreamSession>, DecodedVoiceStream), String> {
    let is_seek = preferred_session.is_some();
    start_track_decoder_with_options(
        sc,
        rt,
        track,
        generation_id,
        seek_ms,
        dst_sample_rate,
        preferred_session,
        compressed_buffer_bytes,
        is_seek,
        false,
        None,
        cancel,
    )
    .await
}

/// Resolves and starts decoding a `Track` with explicit buffer cap, `is_seek`, `is_prefetch`, and optional prefetch yield flag.
#[allow(clippy::too_many_arguments)]
pub async fn start_track_decoder_with_options(
    sc: ScClient,
    rt: &tokio::runtime::Handle,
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
    if cancel.is_cancelled() {
        return Err("cancelled".to_string());
    }

    let cap_bytes = if compressed_buffer_bytes == 0 {
        MAX_COMPRESSED_BUFFER_BYTES
    } else {
        compressed_buffer_bytes
    };

    if let Some(pref_session) = preferred_session {
        match spawn_stream_decoder_verified(
            sc.clone(),
            rt,
            StreamDecodeRequest {
                generation_id,
                stream_info: pref_session.stream_info.clone(),
                session: Some(Arc::clone(&pref_session)),
                duration_ms: track.duration_ms,
                seek_ms,
                dst_sample_rate,
                compressed_buffer_bytes: cap_bytes,
                is_seek,
                is_prefetch,
                reject_low_rate_aac: false,
                yield_while: yield_while.clone(),
                cancel: cancel.clone(),
            },
        )
        .await
        {
            Ok(decoded) => {
                info!(
                    "selected cached stream session: preset={:?}, mime='{}', protocol={:?}, sample_rate={} Hz",
                    pref_session.stream_info.preset.as_deref().unwrap_or("none"),
                    pref_session.stream_info.mime_type,
                    pref_session.stream_info.protocol,
                    decoded.probed_sample_rate
                );
                return Ok((pref_session, decoded));
            }
            Err(err) => {
                if cancel.is_cancelled() {
                    return Err("cancelled".to_string());
                }
                warn!(
                    "cached stream session failed during seek/start (mime='{}', protocol={:?}): {err}; re-resolving transcodings",
                    pref_session.stream_info.mime_type, pref_session.stream_info.protocol
                );
            }
        }
    }

    if track.transcodings.is_empty() {
        return Err("No playable stream found for track (0 transcodings)".to_string());
    }
    info!(
        track_id = track.id,
        count = track.transcodings.len(),
        available = %stream::summarize_transcodings(&track.transcodings),
        "available track transcodings"
    );

    let opus_supported = supports_ogg_opus();
    if !opus_supported {
        for skipped in track
            .transcodings
            .iter()
            .filter(|t| stream::is_ogg_opus_transcoding(t))
        {
            warn!(
                track_id = track.id,
                preset = skipped.preset.as_deref().unwrap_or("none"),
                quality = %skipped.quality,
                protocol = ?skipped.protocol,
                snipped = skipped.snipped,
                reason = "Opus/Ogg decoding unsupported in this build",
                "skipping transcoding candidate before probe"
            );
        }
    }

    let ranked = stream::rank_transcodings_with_opus(&track.transcodings, opus_supported);
    if ranked.is_empty() {
        return Err("No playable stream found for track (all transcodings unsupported)".to_string());
    }

    let mut attempt_errors = Vec::new();

    for (idx, transcoding) in ranked.iter().enumerate() {
        if cancel.is_cancelled() {
            return Err("cancelled".to_string());
        }

        let stream_info = match sc.resolve_transcoding_stream_url(transcoding, &cancel).await {
            Ok(Some(info)) => info,
            Ok(None) => {
                if cancel.is_cancelled() {
                    return Err("cancelled".to_string());
                }
                let preset = transcoding.preset.as_deref().unwrap_or("none");
                warn!(
                    candidate_index = idx + 1,
                    preset,
                    quality = %transcoding.quality,
                    protocol = ?transcoding.protocol,
                    snipped = transcoding.snipped,
                    mime = %transcoding.mime_type,
                    reason = "None (unavailable: 401/403/404 or empty URL)",
                    "transcoding stream URL unavailable; trying next candidate"
                );
                attempt_errors.push(format!(
                    "#{}: unavailable (preset={preset}, mime='{}', protocol={:?})",
                    idx + 1,
                    transcoding.mime_type,
                    transcoding.protocol
                ));
                continue;
            }
            Err(ScError::Cancelled) => return Err("cancelled".to_string()),
            Err(err) => {
                if cancel.is_cancelled() {
                    return Err("cancelled".to_string());
                }
                let preset = transcoding.preset.as_deref().unwrap_or("none");
                warn!(
                    candidate_index = idx + 1,
                    preset,
                    quality = %transcoding.quality,
                    protocol = ?transcoding.protocol,
                    snipped = transcoding.snipped,
                    mime = %transcoding.mime_type,
                    reason = %err,
                    "transcoding stream URL resolution failed; trying next candidate"
                );
                attempt_errors.push(format!(
                    "#{}: URL error (preset={preset}, mime='{}', protocol={:?}): {err}",
                    idx + 1,
                    transcoding.mime_type,
                    transcoding.protocol
                ));
                continue;
            }
        };

        let has_later_unencrypted_candidate = ranked[idx + 1..]
            .iter()
            .any(|next| !stream::is_encrypted_transcoding(next) && next.snipped == transcoding.snipped);
        let reject_low_rate_aac = has_later_unencrypted_candidate;
        let candidate_session = Arc::new(TrackStreamSession::new(track.id, stream_info.clone()));

        match spawn_stream_decoder_verified(
            sc.clone(),
            rt,
            StreamDecodeRequest {
                generation_id,
                stream_info: stream_info.clone(),
                session: Some(Arc::clone(&candidate_session)),
                duration_ms: track.duration_ms,
                seek_ms,
                dst_sample_rate,
                compressed_buffer_bytes: cap_bytes,
                is_seek,
                is_prefetch,
                reject_low_rate_aac,
                yield_while: yield_while.clone(),
                cancel: cancel.clone(),
            },
        )
        .await
        {
            Ok(decoded) => {
                let fallback_note = if attempt_errors.is_empty() {
                    String::new()
                } else {
                    format!(" (fallback after: {})", attempt_errors.join("; "))
                };
                info!(
                    "selected stream candidate #{}: preset={:?}, quality='{}', mime='{}', protocol={:?}, snipped={}, sample_rate={} Hz{}",
                    idx + 1,
                    stream_info.preset.as_deref().unwrap_or("none"),
                    transcoding.quality,
                    stream_info.mime_type,
                    stream_info.protocol,
                    transcoding.snipped,
                    decoded.probed_sample_rate,
                    fallback_note
                );
                return Ok((candidate_session, decoded));
            }
            Err(err) => {
                candidate_session.cancel();
                if cancel.is_cancelled() {
                    return Err("cancelled".to_string());
                }
                warn!(
                    candidate_index = idx + 1,
                    preset = stream_info.preset.as_deref().unwrap_or("none"),
                    quality = %transcoding.quality,
                    protocol = ?stream_info.protocol,
                    snipped = transcoding.snipped,
                    mime = %stream_info.mime_type,
                    reason = %err,
                    "transcoding candidate failed open/probe/decode init; trying next candidate"
                );
                attempt_errors.push(format!("#{}: {err}", idx + 1));
            }
        }
    }

    Err(if attempt_errors.is_empty() {
        "No playable stream found for track".to_string()
    } else {
        attempt_errors.join(" | ")
    })
}

/// Non-blockingly pre-warms the target HLS segment (and `i + 1` if within `< 350 ms` of the next
/// segment boundary) into `session`'s bounded 3 MB `HlsSegmentCache` while scrubbing.
pub fn prefetch_hls_seek_target(
    sc: ScClient,
    rt: &tokio::runtime::Handle,
    session: Arc<TrackStreamSession>,
    preview_ms: u64,
) {
    if session.stream_info.protocol != StreamProtocol::Hls || session.session_cancel.is_cancelled() {
        return;
    }
    let Some(playlist) = session.cached_hls_playlist() else {
        return;
    };
    if playlist.segments.is_empty() {
        return;
    }

    let (idx, _) = select_hls_seek_target(&playlist.segments, preview_ms);
    if session
        .segment_cache
        .lock()
        .is_ok_and(|c| c.inflight_count() >= MAX_PREFETCH_INFLIGHT)
    {
        return;
    }
    let client = sc.http_client().clone();
    let cache = Arc::clone(&session.segment_cache);
    let session_cancel = session.session_cancel.clone();

    let _ = ensure_hls_segment_entry(
        &client,
        rt,
        &cache,
        &session_cancel,
        &session_cancel,
        None,
        idx,
        &playlist.segments[idx].url,
    );

    if idx + 1 < playlist.segments.len() {
        let seg_end_ms =
            ((playlist.segments[idx].start_secs + playlist.segments[idx].duration_secs) * 1000.0)
                .round()
                .max(0.0) as u64;
        if seg_end_ms.saturating_sub(preview_ms) < 350 {
            let _ = ensure_hls_segment_entry(
                &client,
                rt,
                &cache,
                &session_cancel,
                &session_cancel,
                None,
                idx + 1,
                &playlist.segments[idx + 1].url,
            );
        }
    }
}

async fn yield_if_active_filling(
    yield_while: Option<&Arc<AtomicUsize>>,
    cancel: &CancellationToken,
) -> bool {
    while yield_while.is_some_and(|c| c.load(Ordering::Acquire) > 0) {
        tokio::select! {
            biased;
            _ = cancel.cancelled() => return false,
            _ = tokio::time::sleep(Duration::from_millis(100)) => {}
        }
    }
    !cancel.is_cancelled()
}

async fn send_with_timeout(
    req: reqwest::RequestBuilder,
    timeout: Duration,
    cancel: &CancellationToken,
    context: &str,
) -> Result<reqwest::Response, String> {
    tokio::select! {
        biased;
        _ = cancel.cancelled() => Err("cancelled".to_string()),
        res = tokio::time::timeout(timeout, req.send()) => {
            match res {
                Ok(Ok(resp)) => Ok(resp),
                Ok(Err(e)) => Err(format!("{context} request failed: {e}")),
                Err(_) => Err(format!("{context} request timed out after {}ms", timeout.as_millis())),
            }
        }
    }
}

async fn next_chunk_with_timeout(
    resp: &mut reqwest::Response,
    timeout: Duration,
    cancel: &CancellationToken,
    context: &str,
) -> Result<Option<Vec<u8>>, String> {
    tokio::select! {
        biased;
        _ = cancel.cancelled() => Err("cancelled".to_string()),
        res = tokio::time::timeout(timeout, resp.chunk()) => {
            match res {
                Ok(Ok(Some(bytes))) => Ok(Some(bytes.to_vec())),
                Ok(Ok(None)) => Ok(None),
                Ok(Err(e)) => Err(format!("{context} read failed: {e}")),
                Err(_) => Err(format!("{context} stalled after {}ms", timeout.as_millis())),
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_feeder_and_decode(
    sc: ScClient,
    rt: tokio::runtime::Handle,
    req: StreamDecodeRequest,
    pcm_tx: HeapProd<f32>,
    eof: Arc<AtomicBool>,
    has_audio: Arc<AtomicBool>,
    error: Arc<Mutex<Option<String>>>,
    init_signal: InitSignal,
) -> Result<(), String> {
    if req.cancel.is_cancelled() {
        resolve_init_signal(&init_signal, Err("cancelled".to_string()));
        eof.store(true, Ordering::Release);
        return Ok(());
    }

    match req.stream_info.protocol {
        StreamProtocol::Progressive => {
            feed_progressive(sc, req, pcm_tx, eof, has_audio, error, init_signal).await
        }
        StreamProtocol::Hls => feed_hls(sc, rt, req, pcm_tx, eof, has_audio, error, init_signal).await,
    }
}

fn parse_content_range_total(headers: &reqwest::header::HeaderMap) -> Option<u64> {
    let val = headers.get(CONTENT_RANGE)?.to_str().ok()?;
    let (_, total_str) = val.rsplit_once('/')?;
    total_str.trim().parse::<u64>().ok().filter(|&n| n > 0)
}

fn find_ogg_page_sync(data: &[u8]) -> Option<usize> {
    if data.len() < 27 {
        return None;
    }
    (0..=data.len() - 27).find(|&i| &data[i..i + 4] == b"OggS" && data[i + 4] == 0)
}

fn extract_complete_ogg_headers(data: &[u8]) -> Option<&[u8]> {
    let mut offset = 0usize;
    while offset + 27 <= data.len() {
        if &data[offset..offset + 4] != b"OggS" {
            break;
        }
        let granule_bytes: [u8; 8] = data[offset + 6..offset + 14].try_into().ok()?;
        let granule = u64::from_le_bytes(granule_bytes);
        if granule != 0 && offset > 0 {
            return Some(&data[..offset]);
        }
        let num_segments = usize::from(data[offset + 26]);
        let table_end = offset + 27 + num_segments;
        if table_end > data.len() {
            return None;
        }
        let payload_len: usize = data[offset + 27..table_end]
            .iter()
            .map(|&b| usize::from(b))
            .sum();
        let page_end = table_end + payload_len;
        if page_end > data.len() {
            return None;
        }
        offset = page_end;
    }
    None
}

async fn feed_progressive(
    sc: ScClient,
    req: StreamDecodeRequest,
    pcm_tx: HeapProd<f32>,
    eof: Arc<AtomicBool>,
    has_audio: Arc<AtomicBool>,
    error: Arc<Mutex<Option<String>>>,
    init_signal: InitSignal,
) -> Result<(), String> {
    let client = sc.http_client().clone();
    let lower_mime = req.stream_info.mime_type.to_ascii_lowercase();
    let is_mp3_or_aac =
        lower_mime.contains("mpeg") || lower_mime.contains("mp3") || lower_mime.contains("aac");
    let is_ogg = lower_mime.contains("ogg")
        || (lower_mime.contains("opus") && !lower_mime.contains("mp4"))
        || lower_mime.contains("vorbis");
    let supports_byte_range_seek =
        req.seek_ms > 0 && req.duration_ms > 0 && (is_mp3_or_aac || is_ogg);

    let mut content_length: Option<u64> = req
        .session
        .as_ref()
        .and_then(|s| s.cached_progressive_total_bytes());
    let mut skip_ms = req.seek_ms;
    let mut response = None;
    let mut prepend_ogg_header: Option<Arc<[u8]>> = None;
    let mut need_ogg_page_sync = false;

    if supports_byte_range_seek {
        if content_length.is_none() {
            if !yield_if_active_filling(req.yield_while.as_ref(), &req.cancel).await {
                eof.store(true, Ordering::Release);
                return Ok(());
            }
            if let Ok(head) = send_with_timeout(
                client.head(&req.stream_info.url),
                STREAM_STALL_TIMEOUT,
                &req.cancel,
                "HTTP HEAD",
            )
            .await
            {
                if matches!(head.status(), StatusCode::FORBIDDEN | StatusCode::GONE) {
                    return Err(format!("HTTP stream expired: {}", head.status()));
                }
                if head.status().is_success() {
                    content_length = head.content_length();
                    if let (Some(sess), Some(len)) = (&req.session, content_length) {
                        sess.set_progressive_total_bytes(len);
                    }
                }
            }
        }

        // Fallback bitrate estimate (128 kbps MP3/AAC, 96 kbps Ogg/Opus) when server omits Content-Length
        let effective_total = content_length.unwrap_or_else(|| {
            let bytes_per_sec = if is_ogg { 12_000u64 } else { 16_000u64 };
            (req.duration_ms.saturating_mul(bytes_per_sec)) / 1000
        });

        let mut ogg_hdr = req
            .session
            .as_ref()
            .and_then(|s| s.cached_ogg_header_bytes());
        if is_ogg && ogg_hdr.is_none() {
            if !yield_if_active_filling(req.yield_while.as_ref(), &req.cancel).await {
                eof.store(true, Ordering::Release);
                return Ok(());
            }
            if let Ok(mut r) = send_with_timeout(
                client
                    .get(&req.stream_info.url)
                    .header(RANGE, "bytes=0-16383"),
                STREAM_STALL_TIMEOUT,
                &req.cancel,
                "Ogg header range",
            )
            .await
            {
                if r.status().is_success() {
                    if let Some(total) = parse_content_range_total(r.headers()) {
                        if let Some(ref sess) = req.session {
                            sess.set_progressive_total_bytes(total);
                        }
                    }
                    let mut bytes = Vec::new();
                    while let Ok(Some(chunk)) = next_chunk_with_timeout(
                        &mut r,
                        STREAM_STALL_TIMEOUT,
                        &req.cancel,
                        "Ogg header chunk",
                    )
                    .await
                    {
                        bytes.extend_from_slice(&chunk);
                    }
                    if let Some(slice) = extract_ogg_header_pages(&bytes) {
                        let arc: Arc<[u8]> = Arc::from(slice);
                        if let Some(ref sess) = req.session {
                            sess.set_ogg_header_bytes(Arc::clone(&arc));
                        }
                        ogg_hdr = Some(arc);
                    }
                }
            }
        }

        if effective_total > 4096 && (!is_ogg || ogg_hdr.is_some()) {
            if !yield_if_active_filling(req.yield_while.as_ref(), &req.cancel).await {
                eof.store(true, Ordering::Release);
                return Ok(());
            }
            let est_offset = ((u128::from(effective_total) * u128::from(req.seek_ms))
                / u128::from(req.duration_ms)) as u64;
            let offset = est_offset.min(effective_total.saturating_sub(4096));
            let range_resp = send_with_timeout(
                client
                    .get(&req.stream_info.url)
                    .header(RANGE, format!("bytes={offset}-")),
                STREAM_STALL_TIMEOUT,
                &req.cancel,
                "HTTP range",
            )
            .await?;

            if range_resp.status() == StatusCode::PARTIAL_CONTENT {
                if let Some(total) = parse_content_range_total(range_resp.headers()) {
                    if let Some(ref sess) = req.session {
                        sess.set_progressive_total_bytes(total);
                    }
                }
                skip_ms = 0;
                content_length = range_resp.content_length();
                if is_ogg {
                    prepend_ogg_header = ogg_hdr;
                    need_ogg_page_sync = true;
                }
                response = Some(range_resp);
            } else if range_resp.status().is_success() {
                content_length = range_resp.content_length();
                if let (Some(sess), Some(len)) = (&req.session, content_length) {
                    sess.set_progressive_total_bytes(len);
                }
                response = Some(range_resp);
            } else {
                return Err(format!("HTTP stream error: {}", range_resp.status()));
            }
        }
    }

    let mut resp = match response {
        Some(r) => r,
        None => {
            if !yield_if_active_filling(req.yield_while.as_ref(), &req.cancel).await {
                eof.store(true, Ordering::Release);
                return Ok(());
            }
            let r = send_with_timeout(
                client.get(&req.stream_info.url),
                STREAM_STALL_TIMEOUT,
                &req.cancel,
                "HTTP stream",
            )
            .await?;
            if !r.status().is_success() {
                return Err(format!("HTTP stream error: {}", r.status()));
            }
            content_length = r.content_length();
            if let (Some(sess), Some(len)) = (&req.session, content_length) {
                sess.set_progressive_total_bytes(len);
            }
            r
        }
    };

    let cap_bytes = if req.compressed_buffer_bytes == 0 {
        MAX_COMPRESSED_BUFFER_BYTES
    } else {
        req.compressed_buffer_bytes
    };
    let shared = Arc::new(SharedByteBuffer::new(
        cap_bytes,
        if prepend_ogg_header.is_some() {
            None
        } else {
            content_length
        },
        req.cancel.clone(),
    ));
    spawn_decode_thread(
        Arc::clone(&shared),
        req.stream_info.mime_type.clone(),
        req.stream_info.protocol,
        req.dst_sample_rate,
        skip_ms,
        req.is_seek,
        req.is_prefetch || req.yield_while.is_some(),
        req.reject_low_rate_aac,
        pcm_tx,
        Arc::clone(&eof),
        has_audio,
        error,
        init_signal,
        req.cancel.clone(),
    )?;

    if let Some(ref hdr) = prepend_ogg_header {
        if !shared.push_bytes(hdr).await {
            return Ok(());
        }
    }

    let mut sync_buf = Vec::<u8>::new();
    let mut capture_ogg_hdr = is_ogg
        && !need_ogg_page_sync
        && req
            .session
            .as_ref()
            .is_some_and(|s| s.cached_ogg_header_bytes().is_none());
    let mut ogg_probe = Vec::<u8>::new();

    loop {
        if req.cancel.is_cancelled()
            || !yield_if_active_filling(req.yield_while.as_ref(), &req.cancel).await
        {
            shared.mark_cancelled();
            break;
        }
        let chunk_res =
            next_chunk_with_timeout(&mut resp, STREAM_STALL_TIMEOUT, &req.cancel, "HTTP chunk")
                .await;
        match chunk_res {
            Ok(Some(bytes)) => {
                if capture_ogg_hdr {
                    if ogg_probe.len() < 64 * 1024 {
                        let take = (64 * 1024 - ogg_probe.len()).min(bytes.len());
                        ogg_probe.extend_from_slice(&bytes[..take]);
                    }
                    if let Some(hdr) = extract_complete_ogg_headers(&ogg_probe) {
                        if let Some(ref sess) = req.session {
                            sess.set_ogg_header_bytes(Arc::from(hdr));
                        }
                        ogg_probe.clear();
                        ogg_probe.shrink_to_fit();
                        capture_ogg_hdr = false;
                    } else if ogg_probe.len() >= 64 * 1024 {
                        ogg_probe.clear();
                        ogg_probe.shrink_to_fit();
                        capture_ogg_hdr = false;
                    }
                }

                if need_ogg_page_sync {
                    sync_buf.extend_from_slice(&bytes);
                    if let Some(pos) = find_ogg_page_sync(&sync_buf) {
                        need_ogg_page_sync = false;
                        let aligned = &sync_buf[pos..];
                        if !aligned.is_empty() && !shared.push_bytes(aligned).await {
                            break;
                        }
                        sync_buf.clear();
                        sync_buf.shrink_to_fit();
                    } else if sync_buf.len() > 64 * 1024 {
                        let keep_from = sync_buf.len() - 26;
                        sync_buf.drain(..keep_from);
                    }
                } else if !shared.push_bytes(&bytes).await {
                    break;
                }
            }
            Ok(None) => {
                if capture_ogg_hdr {
                    if let (Some(sess), Some(hdr)) =
                        (&req.session, extract_ogg_header_pages(&ogg_probe))
                    {
                        sess.set_ogg_header_bytes(Arc::from(hdr));
                    }
                }
                shared.mark_eof();
                break;
            }
            Err(e) => {
                if e == "cancelled" {
                    shared.mark_cancelled();
                    return Ok(());
                }
                shared.mark_eof();
                return Err(e);
            }
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn ensure_hls_segment_entry(
    client: &reqwest::Client,
    rt: &tokio::runtime::Handle,
    cache: &Arc<Mutex<HlsSegmentCache>>,
    session_cancel: &CancellationToken,
    req_cancel: &CancellationToken,
    yield_while: Option<Arc<AtomicUsize>>,
    seg_idx: usize,
    seg_url: &str,
) -> Option<SegmentCacheEntry> {
    if session_cancel.is_cancelled() || req_cancel.is_cancelled() {
        return None;
    }
    let (entry, is_new) = {
        let mut guard = cache.lock().ok()?;
        guard.get_or_insert_inflight(seg_idx)
    };
    if is_new {
        if let SegmentCacheEntry::InFlight(ref shared_seg) = entry {
            let client_c = client.clone();
            let cache_c = Arc::clone(cache);
            let session_cancel_c = session_cancel.clone();
            let seg_c = Arc::clone(shared_seg);
            let url_c = seg_url.to_string();
            // Bind shared segment downloads to `session_cancel` (never per-request `req_cancel`)
            // so cancelling an outgoing voice never aborts an overlapping seek/playback reader.
            rt.spawn(async move {
                download_hls_segment_into_cache(
                    client_c,
                    cache_c,
                    session_cancel_c,
                    yield_while,
                    seg_idx,
                    url_c,
                    seg_c,
                )
                .await;
            });
        }
    }
    Some(entry)
}

fn fail_and_remove_inflight(
    cache: &Arc<Mutex<HlsSegmentCache>>,
    seg_idx: usize,
    shared_seg: &Arc<SharedStreamingSegment>,
    err_msg: String,
) {
    if let Ok(mut guard) = cache.lock() {
        guard.fail_inflight(seg_idx, shared_seg);
    }
    shared_seg.fail(err_msg);
}

#[allow(clippy::too_many_arguments)]
async fn download_hls_segment_into_cache(
    client: reqwest::Client,
    cache: Arc<Mutex<HlsSegmentCache>>,
    session_cancel: CancellationToken,
    yield_while: Option<Arc<AtomicUsize>>,
    seg_idx: usize,
    url: String,
    shared_seg: Arc<SharedStreamingSegment>,
) {
    if session_cancel.is_cancelled() {
        fail_and_remove_inflight(&cache, seg_idx, &shared_seg, "cancelled".to_string());
        return;
    }

    while yield_while
        .as_ref()
        .is_some_and(|c| c.load(Ordering::Acquire) > 0)
    {
        tokio::select! {
            biased;
            _ = session_cancel.cancelled() => {
                fail_and_remove_inflight(&cache, seg_idx, &shared_seg, "cancelled".to_string());
                return;
            }
            _ = tokio::time::sleep(Duration::from_millis(100)) => {}
        }
    }

    let resp_res = tokio::select! {
        biased;
        _ = session_cancel.cancelled() => {
            fail_and_remove_inflight(&cache, seg_idx, &shared_seg, "cancelled".to_string());
            return;
        }
        res = tokio::time::timeout(STREAM_STALL_TIMEOUT, client.get(&url).send()) => res,
    };

    let mut resp = match resp_res {
        Ok(Ok(r)) => r,
        Ok(Err(e)) => {
            fail_and_remove_inflight(
                &cache,
                seg_idx,
                &shared_seg,
                format!("HLS segment request failed: {e}"),
            );
            return;
        }
        Err(_) => {
            fail_and_remove_inflight(
                &cache,
                seg_idx,
                &shared_seg,
                "HLS segment request timed out".to_string(),
            );
            return;
        }
    };

    if !resp.status().is_success() {
        fail_and_remove_inflight(
            &cache,
            seg_idx,
            &shared_seg,
            format!("HLS segment HTTP error: {}", resp.status()),
        );
        return;
    }

    loop {
        while yield_while
            .as_ref()
            .is_some_and(|c| c.load(Ordering::Acquire) > 0)
        {
            tokio::select! {
                biased;
                _ = session_cancel.cancelled() => {
                    fail_and_remove_inflight(&cache, seg_idx, &shared_seg, "cancelled".to_string());
                    return;
                }
                _ = tokio::time::sleep(Duration::from_millis(100)) => {}
            }
        }

        let chunk_res = tokio::select! {
            biased;
            _ = session_cancel.cancelled() => {
                fail_and_remove_inflight(&cache, seg_idx, &shared_seg, "cancelled".to_string());
                return;
            }
            chunk = tokio::time::timeout(STREAM_STALL_TIMEOUT, resp.chunk()) => chunk,
        };

        match chunk_res {
            Ok(Ok(Some(bytes))) => {
                if let Err(err) = shared_seg.append_bytes(&bytes) {
                    fail_and_remove_inflight(&cache, seg_idx, &shared_seg, err);
                    return;
                }
            }
            Ok(Ok(None)) => {
                let arc = shared_seg.mark_done();
                if let Ok(mut guard) = cache.lock() {
                    guard.finish_inflight(seg_idx, &shared_seg, arc);
                }
                return;
            }
            Ok(Err(e)) => {
                fail_and_remove_inflight(
                    &cache,
                    seg_idx,
                    &shared_seg,
                    format!("HLS segment read failed: {e}"),
                );
                return;
            }
            Err(_) => {
                fail_and_remove_inflight(
                    &cache,
                    seg_idx,
                    &shared_seg,
                    "HLS segment chunk stalled".to_string(),
                );
                return;
            }
        }
    }
}

fn record_ogg_header_chunk(
    seg0_probe: &mut Vec<u8>,
    bytes: &[u8],
    capture_seg0_ogg: &mut bool,
    session: Option<&Arc<TrackStreamSession>>,
) {
    if !*capture_seg0_ogg {
        return;
    }
    if seg0_probe.len() < 64 * 1024 {
        let take = (64 * 1024 - seg0_probe.len()).min(bytes.len());
        seg0_probe.extend_from_slice(&bytes[..take]);
    }
    if let Some(hdr) = extract_complete_ogg_headers(seg0_probe) {
        if let Some(sess) = session {
            sess.set_ogg_header_bytes(Arc::from(hdr));
        }
        seg0_probe.clear();
        seg0_probe.shrink_to_fit();
        *capture_seg0_ogg = false;
    } else if seg0_probe.len() >= 64 * 1024 {
        seg0_probe.clear();
        seg0_probe.shrink_to_fit();
        *capture_seg0_ogg = false;
    }
}

fn finish_ogg_header_capture(
    seg0_probe: &mut Vec<u8>,
    capture_seg0_ogg: &mut bool,
    session: Option<&Arc<TrackStreamSession>>,
) {
    if !*capture_seg0_ogg {
        return;
    }
    if let (Some(sess), Some(hdr)) = (session, extract_ogg_header_pages(seg0_probe)) {
        sess.set_ogg_header_bytes(Arc::from(hdr));
    }
    seg0_probe.clear();
    seg0_probe.shrink_to_fit();
    *capture_seg0_ogg = false;
}

async fn stream_segment_from_entry(
    entry: SegmentCacheEntry,
    shared: &SharedByteBuffer,
    capture_seg0_ogg: &mut bool,
    seg0_probe: &mut Vec<u8>,
    session: Option<&Arc<TrackStreamSession>>,
    cancel: &CancellationToken,
) -> Result<bool, String> {
    match entry {
        SegmentCacheEntry::Ready(bytes) => {
            if *capture_seg0_ogg {
                record_ogg_header_chunk(seg0_probe, &bytes, capture_seg0_ogg, session);
                finish_ogg_header_capture(seg0_probe, capture_seg0_ogg, session);
            }
            Ok(shared.push_bytes(&bytes).await)
        }
        SegmentCacheEntry::InFlight(seg) => {
            let mut rx = seg.subscribe();
            let mut cursor = 0usize;
            loop {
                if cancel.is_cancelled() {
                    shared.mark_cancelled();
                    return Ok(false);
                }
                let _ = *rx.borrow_and_update();

                enum Step {
                    Chunk(Vec<u8>),
                    Completed(Arc<[u8]>),
                    Err(String),
                    Wait,
                }

                let step = {
                    let guard = seg
                        .buf
                        .lock()
                        .map_err(|_| "segment buffer lock poisoned".to_string())?;
                    if let Some(ref arc) = guard.completed {
                        Step::Completed(Arc::clone(arc))
                    } else if let Some(ref err) = guard.error {
                        Step::Err(err.clone())
                    } else if cursor < guard.bytes.len() {
                        Step::Chunk(guard.bytes[cursor..].to_vec())
                    } else {
                        Step::Wait
                    }
                };

                match step {
                    Step::Chunk(chunk) => {
                        cursor += chunk.len();
                        if *capture_seg0_ogg {
                            record_ogg_header_chunk(seg0_probe, &chunk, capture_seg0_ogg, session);
                        }
                        if !shared.push_bytes(&chunk).await {
                            return Ok(false);
                        }
                    }
                    Step::Completed(arc) => {
                        if cursor < arc.len() {
                            let rem = &arc[cursor..];
                            if *capture_seg0_ogg {
                                record_ogg_header_chunk(seg0_probe, rem, capture_seg0_ogg, session);
                            }
                            if !shared.push_bytes(rem).await {
                                return Ok(false);
                            }
                        }
                        if *capture_seg0_ogg {
                            finish_ogg_header_capture(seg0_probe, capture_seg0_ogg, session);
                        }
                        return Ok(true);
                    }
                    Step::Err(err_msg) => {
                        shared.mark_eof();
                        return Err(err_msg);
                    }
                    Step::Wait => {
                        tokio::select! {
                            biased;
                            _ = cancel.cancelled() => {
                                shared.mark_cancelled();
                                return Ok(false);
                            }
                            res = rx.changed() => {
                                if res.is_err() {
                                    let done_or_err = seg
                                        .buf
                                        .lock()
                                        .ok()
                                        .map(|g| (g.completed.is_some(), g.error.is_some()));
                                    match done_or_err {
                                        Some((true, _)) | Some((_, true)) => continue,
                                        _ => {
                                            shared.mark_eof();
                                            return Err("HLS segment download aborted".to_string());
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Strips leading ID3v2 tags (e.g. Apple HLS packed audio timestamps) from `data`.
pub fn skip_id3(mut data: &[u8]) -> &[u8] {
    while data.len() >= 10
        && &data[..3] == b"ID3"
        && data[6..10].iter().all(|&b| b & 0x80 == 0)
    {
        let size = data[6..10]
            .iter()
            .fold(0usize, |acc, &b| (acc << 7) | usize::from(b & 0x7F));
        let footer = if data[5] & 0x10 != 0 { 10 } else { 0 };
        let end = (10 + size + footer).min(data.len());
        if end == 0 {
            break;
        }
        data = &data[end..];
    }
    data
}

/// Returns `true` when `data` is a non-empty multiple of 188-byte MPEG-TS packets starting with `0x47`.
pub fn is_mpeg_ts_segment(data: &[u8]) -> bool {
    data.len() >= 188
        && data.len().is_multiple_of(188)
        && data.as_chunks::<188>().0.iter().all(|pkt| pkt[0] == 0x47)
}

fn validate_adts_frames(data: &[u8]) -> Result<(), String> {
    let mut off = 0usize;
    while off < data.len() {
        let hdr = data
            .get(off..off + 7)
            .ok_or_else(|| "truncated ADTS header in MPEG-TS segment".to_string())?;
        if hdr[0] != 0xFF || (hdr[1] & 0xF6) != 0xF0 {
            return Err("invalid ADTS sync in MPEG-TS segment".to_string());
        }
        let header_len = if hdr[1] & 1 == 1 { 7 } else { 9 };
        let frame_len = (usize::from(hdr[3] & 3) << 11)
            | (usize::from(hdr[4]) << 3)
            | (usize::from(hdr[5]) >> 5);
        if frame_len < header_len || off + frame_len > data.len() {
            return Err("incomplete ADTS frame in MPEG-TS segment".to_string());
        }
        off += frame_len;
    }
    Ok(())
}

/// Demuxes the primary audio elementary stream (AAC ADTS `0x0F` or MPEG audio `0x03`/`0x04`)
/// from a complete 188-byte-aligned MPEG-TS HLS segment, stripping PES/ID3 headers.
pub fn unpack_mpeg_ts_audio(segment: &[u8]) -> Result<Vec<u8>, String> {
    if !is_mpeg_ts_segment(segment) {
        return Err("invalid MPEG-TS segment".to_string());
    }

    let mut pmt_pid: Option<u16> = None;
    let mut audio_pid: Option<u16> = None;
    let mut audio_stream_type: Option<u8> = None;
    let mut prev_cc: Option<u8> = None;
    let mut pes_skip = 0usize;
    let mut audio = Vec::with_capacity(segment.len() / 2);

    for pkt in segment.as_chunks::<188>().0 {
        if pkt[1] & 0x80 != 0 {
            return Err("MPEG-TS transport error indicator set".to_string());
        }
        let pid = (u16::from(pkt[1] & 0x1F) << 8) | u16::from(pkt[2]);
        let pusi = (pkt[1] & 0x40) != 0;
        let afc = (pkt[3] >> 4) & 0x03;
        let cc = pkt[3] & 0x0F;

        let mut off = 4usize;
        let mut discontinuity = false;
        if afc & 0x02 != 0 {
            let af_len = usize::from(pkt[4]);
            if af_len > 0 && 5 < 188 {
                discontinuity = (pkt[5] & 0x80) != 0;
            }
            off = 5 + af_len;
        }
        if afc & 0x01 == 0 || off >= 188 {
            continue;
        }
        let payload = &pkt[off..];

        if pid == 0x0000 {
            if !pusi || payload.is_empty() {
                continue;
            }
            let ptr = usize::from(payload[0]);
            let Some(sec) = payload.get(1 + ptr..) else {
                continue;
            };
            if sec.len() < 8 || sec[0] != 0x00 {
                continue;
            }
            let sec_len = (usize::from(sec[1] & 0x0F) << 8) | usize::from(sec[2]);
            let table_end = (3 + sec_len).saturating_sub(4).min(sec.len());
            let mut idx = 8usize;
            while idx + 4 <= table_end {
                let prog_num = (u16::from(sec[idx]) << 8) | u16::from(sec[idx + 1]);
                let cand_pid = (u16::from(sec[idx + 2] & 0x1F) << 8) | u16::from(sec[idx + 3]);
                if prog_num != 0 {
                    pmt_pid = Some(cand_pid);
                    break;
                }
                idx += 4;
            }
        } else if Some(pid) == pmt_pid {
            if !pusi || payload.is_empty() {
                continue;
            }
            let ptr = usize::from(payload[0]);
            let Some(sec) = payload.get(1 + ptr..) else {
                continue;
            };
            if sec.len() < 12 || sec[0] != 0x02 {
                continue;
            }
            let sec_len = (usize::from(sec[1] & 0x0F) << 8) | usize::from(sec[2]);
            let prog_info_len = (usize::from(sec[10] & 0x0F) << 8) | usize::from(sec[11]);
            let table_end = (3 + sec_len).saturating_sub(4).min(sec.len());
            let mut idx = 12 + prog_info_len;
            while idx + 5 <= table_end {
                let stype = sec[idx];
                let es_pid = (u16::from(sec[idx + 1] & 0x1F) << 8) | u16::from(sec[idx + 2]);
                let es_info_len =
                    (usize::from(sec[idx + 3] & 0x0F) << 8) | usize::from(sec[idx + 4]);
                if matches!(stype, 0x0F | 0x03 | 0x04) && audio_pid.is_none() {
                    audio_pid = Some(es_pid);
                    audio_stream_type = Some(stype);
                    break;
                }
                idx += 5 + es_info_len;
            }
        } else if Some(pid) == audio_pid {
            if let Some(prev) = prev_cc {
                if !discontinuity {
                    if cc == prev {
                        continue;
                    }
                    if cc != ((prev + 1) & 0x0F) {
                        return Err("damaged MPEG-TS audio continuity".to_string());
                    }
                }
            }
            prev_cc = Some(cc);

            if pusi {
                pes_skip = 0;
                if payload.len() < 9 || payload[0..3] != [0x00, 0x00, 0x01] {
                    return Err("invalid PES header in MPEG-TS audio".to_string());
                }
                let hdr_len = 9 + usize::from(payload[8]);
                if hdr_len <= payload.len() {
                    audio.extend_from_slice(&payload[hdr_len..]);
                } else {
                    pes_skip = hdr_len - payload.len();
                }
            } else if pes_skip >= payload.len() {
                pes_skip -= payload.len();
            } else {
                audio.extend_from_slice(&payload[pes_skip..]);
                pes_skip = 0;
            }
        }
    }

    let clean = skip_id3(&audio);
    if clean.is_empty() {
        return Err("no audio frames in MPEG-TS segment".to_string());
    }
    if audio_stream_type == Some(0x0F) {
        validate_adts_frames(clean)?;
    }
    Ok(clean.to_vec())
}

fn read_mp4_box_header(data: &[u8], pos: usize) -> Option<(usize, [u8; 4], usize)> {
    let hdr_end = pos.checked_add(8)?;
    let hdr = data.get(pos..hdr_end)?;
    let size32 = u32::from_be_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]);
    let box_type: [u8; 4] = [hdr[4], hdr[5], hdr[6], hdr[7]];
    if size32 == 0 {
        Some((data.len() - pos, box_type, 8))
    } else if size32 == 1 {
        let ext_end = pos.checked_add(16)?;
        let ext = data.get(hdr_end..ext_end)?;
        let size64 = usize::try_from(u64::from_be_bytes(ext.try_into().ok()?)).ok()?;
        (size64 >= 16 && pos.checked_add(size64).is_some_and(|end| end <= data.len()))
            .then_some((size64, box_type, 16))
    } else {
        let size = size32 as usize;
        (size >= 8 && pos.checked_add(size).is_some_and(|end| end <= data.len()))
            .then_some((size, box_type, 8))
    }
}

pub fn looks_like_fmp4_segment(data: &[u8]) -> bool {
    matches!(
        read_mp4_box_header(data, 0),
        Some((_, btype, _)) if matches!(&btype, b"ftyp" | b"styp" | b"sidx" | b"moof")
    )
}

/// Rewrites explicit `tfhd.base_data_offset` values inside each `moof`/`traf` of an fMP4 HLS
/// segment to match `stream_offset` in the concatenated `StreamingByteSource`, preventing backward
/// seeks or `AtomError::SeekOutOfRange` in Symphonia's `IsoMp4Reader`.
pub fn patch_fmp4_segment_base_offsets(seg: &mut [u8], stream_offset: u64) {
    let mut pos = 0usize;
    let mut pending_moof: Option<(usize, usize, usize)> = None;

    while let Some((size, box_type, hdr_len)) = read_mp4_box_header(seg, pos) {
        let end = pos + size;
        if &box_type == b"moof" {
            pending_moof = Some((pos, hdr_len, end));
        } else if &box_type == b"mdat" {
            if let Some((moof_pos, moof_hdr_len, moof_end)) = pending_moof.take() {
                let mdat_payload_pos = pos + hdr_len;
                let mdat_end = end;
                patch_moof_trafs(
                    seg,
                    moof_pos,
                    moof_pos + moof_hdr_len,
                    moof_end,
                    mdat_payload_pos,
                    mdat_end,
                    stream_offset,
                );
            }
        }
        pos = end;
    }
}

fn patch_moof_trafs(
    seg: &mut [u8],
    moof_pos: usize,
    mut pos: usize,
    moof_end: usize,
    mdat_payload_pos: usize,
    mdat_end: usize,
    stream_offset: u64,
) {
    while pos < moof_end {
        let Some((size, box_type, hdr_len)) = read_mp4_box_header(&seg[..moof_end], pos) else {
            break;
        };
        let end = pos + size;
        if &box_type == b"traf" {
            let mut tfhd_info: Option<(usize, usize, usize)> = None;
            let mut trun_data_offset: Option<i32> = None;
            let mut inner = pos + hdr_len;
            while inner < end {
                let Some((csize, ctype, chdr)) = read_mp4_box_header(&seg[..end], inner) else {
                    break;
                };
                let cend = inner + csize;
                if &ctype == b"tfhd" {
                    tfhd_info = Some((inner + chdr, cend, chdr));
                } else if &ctype == b"trun" && trun_data_offset.is_none() {
                    let payload = inner + chdr;
                    if payload + 12 <= cend {
                        let flags = u32::from_be_bytes([
                            0,
                            seg[payload + 1],
                            seg[payload + 2],
                            seg[payload + 3],
                        ]);
                        if (flags & 0x000001) != 0 {
                            trun_data_offset = Some(i32::from_be_bytes(
                                seg[payload + 8..payload + 12].try_into().unwrap_or([0; 4]),
                            ));
                        }
                    }
                }
                inner = cend;
            }

            if let Some((tfhd_payload, tfhd_end, _)) = tfhd_info {
                if tfhd_payload + 16 <= tfhd_end {
                    let flags = u32::from_be_bytes([
                        0,
                        seg[tfhd_payload + 1],
                        seg[tfhd_payload + 2],
                        seg[tfhd_payload + 3],
                    ]);
                    if (flags & 0x000001) != 0 {
                        let bdo_pos = tfhd_payload + 8;
                        let orig_bdo = u64::from_be_bytes(
                            seg[bdo_pos..bdo_pos + 8].try_into().unwrap_or([0; 8]),
                        );
                        let new_bdo = if let Some(d) = trun_data_offset {
                            let d64 = i64::from(d);
                            let in_mdat = |p: u64| {
                                p >= mdat_payload_pos as u64 && p < mdat_end as u64
                            };
                            if orig_bdo.checked_add_signed(d64).is_some_and(in_mdat) {
                                stream_offset.saturating_add(orig_bdo)
                            } else if (moof_pos as u64)
                                .checked_add_signed(d64)
                                .is_some_and(in_mdat)
                            {
                                stream_offset.saturating_add(moof_pos as u64)
                            } else {
                                stream_offset
                                    .saturating_add(mdat_payload_pos as u64)
                                    .checked_add_signed(-d64)
                                    .unwrap_or(stream_offset.saturating_add(moof_pos as u64))
                            }
                        } else {
                            stream_offset.saturating_add(mdat_payload_pos as u64)
                        };
                        seg[bdo_pos..bdo_pos + 8].copy_from_slice(&new_bdo.to_be_bytes());
                    }
                }
            }
        }
        pos = end;
    }
}

async fn wait_segment_from_entry(
    entry: SegmentCacheEntry,
    cancel: &CancellationToken,
) -> Result<Option<Arc<[u8]>>, String> {
    match entry {
        SegmentCacheEntry::Ready(bytes) => Ok(Some(bytes)),
        SegmentCacheEntry::InFlight(seg) => {
            let mut rx = seg.subscribe();
            loop {
                if cancel.is_cancelled() {
                    return Ok(None);
                }
                let _ = *rx.borrow_and_update();
                {
                    let guard = seg
                        .buf
                        .lock()
                        .map_err(|_| "segment buffer lock poisoned".to_string())?;
                    if let Some(ref arc) = guard.completed {
                        return Ok(Some(Arc::clone(arc)));
                    }
                    if let Some(ref err) = guard.error {
                        return Err(err.clone());
                    }
                }
                tokio::select! {
                    biased;
                    _ = cancel.cancelled() => return Ok(None),
                    res = rx.changed() => {
                        if res.is_err() {
                            let guard = seg
                                .buf
                                .lock()
                                .map_err(|_| "segment buffer lock poisoned".to_string())?;
                            if let Some(ref arc) = guard.completed {
                                return Ok(Some(Arc::clone(arc)));
                            }
                            if let Some(ref err) = guard.error {
                                return Err(err.clone());
                            }
                            return Err("HLS segment download aborted".to_string());
                        }
                    }
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn feed_hls(
    sc: ScClient,
    rt: tokio::runtime::Handle,
    req: StreamDecodeRequest,
    pcm_tx: HeapProd<f32>,
    eof: Arc<AtomicBool>,
    has_audio: Arc<AtomicBool>,
    error: Arc<Mutex<Option<String>>>,
    init_signal: InitSignal,
) -> Result<(), String> {
    if !yield_if_active_filling(req.yield_while.as_ref(), &req.cancel).await {
        resolve_init_signal(&init_signal, Err("cancelled".to_string()));
        eof.store(true, Ordering::Release);
        return Ok(());
    }

    let playlist = if let Some(cached) = req.session.as_ref().and_then(|s| s.cached_hls_playlist())
    {
        cached
    } else {
        let fetched = sc
            .fetch_hls_playlist(&req.stream_info.url, &req.cancel)
            .await
            .map_err(|e| {
                format!(
                    "HLS playlist fetch failed (mime='{}', protocol={:?}): {e}",
                    req.stream_info.mime_type, req.stream_info.protocol
                )
            })?;
        let arc = Arc::new(fetched);
        if let Some(ref sess) = req.session {
            sess.set_hls_playlist(Arc::clone(&arc));
        }
        arc
    };
    let segments = &playlist.segments;

    if segments.is_empty() {
        return Err(format!(
            "HLS playlist contained no segments (mime='{}', protocol={:?})",
            req.stream_info.mime_type, req.stream_info.protocol
        ));
    }
    if req.cancel.is_cancelled() {
        resolve_init_signal(&init_signal, Err("cancelled".to_string()));
        eof.store(true, Ordering::Release);
        return Ok(());
    }

    let (start_idx, skip_ms) = select_hls_seek_target(segments, req.seek_ms);
    let lower_mime = req.stream_info.mime_type.to_ascii_lowercase();
    let is_ogg = lower_mime.contains("ogg")
        || (lower_mime.contains("opus") && !lower_mime.contains("mp4"))
        || lower_mime.contains("vorbis");
    let is_fmp4_playlist = playlist.init_map_url.is_some();
    let needs_ogg_header = !is_fmp4_playlist && start_idx > 0 && is_ogg;

    let cap_bytes = if req.compressed_buffer_bytes == 0 {
        MAX_COMPRESSED_BUFFER_BYTES
    } else {
        req.compressed_buffer_bytes
    };
    let shared = Arc::new(SharedByteBuffer::new(cap_bytes, None, req.cancel.clone()));
    spawn_decode_thread(
        Arc::clone(&shared),
        req.stream_info.mime_type.clone(),
        req.stream_info.protocol,
        req.dst_sample_rate,
        skip_ms,
        req.is_seek,
        req.is_prefetch || req.yield_while.is_some(),
        req.reject_low_rate_aac,
        pcm_tx,
        Arc::clone(&eof),
        has_audio,
        error,
        init_signal,
        req.cancel.clone(),
    )?;

    let client = sc.http_client().clone();
    let mut stream_offset = 0u64;

    if let Some(ref init_url) = playlist.init_map_url {
        let init_bytes =
            if let Some(cached) = req.session.as_ref().and_then(|s| s.cached_hls_init_bytes()) {
                cached
            } else {
                if !yield_if_active_filling(req.yield_while.as_ref(), &req.cancel).await {
                    shared.mark_cancelled();
                    return Ok(());
                }
                let fetched: Arc<[u8]> = Arc::from(
                    fetch_segment_bytes_with_timeout(
                        &client,
                        init_url,
                        STREAM_STALL_TIMEOUT,
                        &req.cancel,
                    )
                    .await?,
                );
                if let Some(ref sess) = req.session {
                    sess.set_hls_init_bytes(Arc::clone(&fetched));
                }
                fetched
            };
        if !shared.push_bytes(&init_bytes).await {
            return Ok(());
        }
        stream_offset = stream_offset.saturating_add(init_bytes.len() as u64);
    } else if needs_ogg_header {
        let ogg_hdr =
            if let Some(cached) = req.session.as_ref().and_then(|s| s.cached_ogg_header_bytes()) {
                cached
            } else {
                if !yield_if_active_filling(req.yield_while.as_ref(), &req.cancel).await {
                    shared.mark_cancelled();
                    return Ok(());
                }
                let seg0_bytes = fetch_segment_bytes_with_timeout(
                    &client,
                    &segments[0].url,
                    STREAM_STALL_TIMEOUT,
                    &req.cancel,
                )
                .await?;
                let header_slice = extract_ogg_header_pages(&seg0_bytes).unwrap_or(&seg0_bytes);
                let arc: Arc<[u8]> = Arc::from(header_slice);
                if let Some(ref sess) = req.session {
                    sess.set_ogg_header_bytes(Arc::clone(&arc));
                }
                arc
            };
        if !shared.push_bytes(&ogg_hdr).await {
            return Ok(());
        }
    }

    let mut capture_seg0_ogg = start_idx == 0
        && playlist.init_map_url.is_none()
        && is_ogg
        && req
            .session
            .as_ref()
            .is_some_and(|s| s.cached_ogg_header_bytes().is_none());
    let mut seg0_probe = Vec::<u8>::new();

    if let Some(ref sess) = req.session {
        if start_idx + 1 < segments.len() {
            let near_seek_boundary = (req.is_seek || req.seek_ms > 0) && {
                let seg_end_ms =
                    ((segments[start_idx].start_secs + segments[start_idx].duration_secs) * 1000.0)
                        .round()
                        .max(0.0) as u64;
                seg_end_ms.saturating_sub(req.seek_ms) < 350
            };
            let warm_short_seg0 = start_idx == 0
                && segments[0].duration_secs < 4.0
                && req.yield_while.is_none();
            if near_seek_boundary || warm_short_seg0 {
                let _ = ensure_hls_segment_entry(
                    &client,
                    &rt,
                    &sess.segment_cache,
                    &sess.session_cancel,
                    &req.cancel,
                    req.yield_while.clone(),
                    start_idx + 1,
                    &segments[start_idx + 1].url,
                );
            }
        }
    }

    for (rel_idx, seg) in segments[start_idx..].iter().enumerate() {
        let seg_idx = start_idx + rel_idx;
        if req.cancel.is_cancelled()
            || !yield_if_active_filling(req.yield_while.as_ref(), &req.cancel).await
        {
            shared.mark_cancelled();
            return Ok(());
        }

        let cached_or_target = req.session.as_ref().and_then(|sess| {
            ensure_hls_segment_entry(
                &client,
                &rt,
                &sess.segment_cache,
                &sess.session_cancel,
                &req.cancel,
                req.yield_while.clone(),
                seg_idx,
                &seg.url,
            )
        });

        if is_ogg {
            if let Some(entry) = cached_or_target {
                let keep_going = stream_segment_from_entry(
                    entry,
                    &shared,
                    &mut capture_seg0_ogg,
                    &mut seg0_probe,
                    req.session.as_ref(),
                    &req.cancel,
                )
                .await?;
                if !keep_going {
                    return Ok(());
                }
                continue;
            }

            let mut resp = send_with_timeout(
                client.get(&seg.url),
                STREAM_STALL_TIMEOUT,
                &req.cancel,
                "HLS segment",
            )
            .await
            .inspect_err(|e| {
                if e == "cancelled" {
                    shared.mark_cancelled();
                } else {
                    shared.mark_eof();
                }
            })?;

            if !resp.status().is_success() {
                shared.mark_eof();
                return Err(format!("HLS segment HTTP error: {}", resp.status()));
            }

            loop {
                if !yield_if_active_filling(req.yield_while.as_ref(), &req.cancel).await {
                    shared.mark_cancelled();
                    return Ok(());
                }
                match next_chunk_with_timeout(
                    &mut resp,
                    STREAM_STALL_TIMEOUT,
                    &req.cancel,
                    "HLS segment",
                )
                .await
                {
                    Ok(Some(bytes)) => {
                        if capture_seg0_ogg && rel_idx == 0 {
                            record_ogg_header_chunk(
                                &mut seg0_probe,
                                &bytes,
                                &mut capture_seg0_ogg,
                                req.session.as_ref(),
                            );
                        }
                        if !shared.push_bytes(&bytes).await {
                            return Ok(());
                        }
                    }
                    Ok(None) => {
                        if capture_seg0_ogg && rel_idx == 0 {
                            finish_ogg_header_capture(
                                &mut seg0_probe,
                                &mut capture_seg0_ogg,
                                req.session.as_ref(),
                            );
                        }
                        break;
                    }
                    Err(e) => {
                        if e == "cancelled" {
                            shared.mark_cancelled();
                            return Ok(());
                        }
                        shared.mark_eof();
                        return Err(e);
                    }
                }
            }
        } else {
            let raw_bytes: Vec<u8> = if let Some(entry) = cached_or_target {
                let Some(arc) = wait_segment_from_entry(entry, &req.cancel).await.inspect_err(|_| {
                    shared.mark_eof();
                })?
                else {
                    shared.mark_cancelled();
                    return Ok(());
                };
                arc.to_vec()
            } else {
                fetch_segment_bytes_with_timeout(
                    &client,
                    &seg.url,
                    STREAM_STALL_TIMEOUT,
                    &req.cancel,
                )
                .await
                .inspect_err(|e| {
                    if e == "cancelled" {
                        shared.mark_cancelled();
                    } else {
                        shared.mark_eof();
                    }
                })?
            };

            if is_fmp4_playlist || looks_like_fmp4_segment(&raw_bytes) {
                let mut patched = raw_bytes;
                patch_fmp4_segment_base_offsets(&mut patched, stream_offset);
                stream_offset = stream_offset.saturating_add(patched.len() as u64);
                if !shared.push_bytes(&patched).await {
                    return Ok(());
                }
            } else if is_mpeg_ts_segment(&raw_bytes) {
                let unpacked = unpack_mpeg_ts_audio(&raw_bytes).inspect_err(|_| {
                    shared.mark_eof();
                })?;
                stream_offset = stream_offset.saturating_add(unpacked.len() as u64);
                if !shared.push_bytes(&unpacked).await {
                    return Ok(());
                }
            } else {
                let clean = skip_id3(&raw_bytes);
                stream_offset = stream_offset.saturating_add(clean.len() as u64);
                if !clean.is_empty() && !shared.push_bytes(clean).await {
                    return Ok(());
                }
            }
        }
    }

    shared.mark_eof();
    Ok(())
}

async fn fetch_segment_bytes_with_timeout(
    client: &reqwest::Client,
    url: &str,
    timeout: Duration,
    cancel: &CancellationToken,
) -> Result<Vec<u8>, String> {
    let mut resp = send_with_timeout(client.get(url), timeout, cancel, "HLS segment").await?;
    if !resp.status().is_success() {
        return Err(format!("HLS segment HTTP error: {}", resp.status()));
    }
    let init_cap = usize::try_from(resp.content_length().unwrap_or(0))
        .unwrap_or(0)
        .min(256 * 1024);
    let mut out = Vec::with_capacity(init_cap);
    while let Some(chunk) = next_chunk_with_timeout(&mut resp, timeout, cancel, "HLS segment").await? {
        if out.len().saturating_add(chunk.len()) > MAX_HLS_SEGMENT_BYTES {
            return Err(format!(
                "HLS segment exceeded {MAX_HLS_SEGMENT_BYTES} byte limit"
            ));
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

/// Selects the HLS segment index for `seek_ms` and any remaining intra-segment milliseconds to skip.
pub fn select_hls_seek_target(segments: &[HlsSegment], seek_ms: u64) -> (usize, u64) {
    if seek_ms == 0 || segments.is_empty() {
        return (0, 0);
    }
    let target_secs = (seek_ms as f64) / 1000.0;
    let idx = segments
        .partition_point(|s| s.start_secs <= target_secs)
        .saturating_sub(1);
    let seg_start_ms = (segments[idx].start_secs * 1000.0).round().max(0.0) as u64;
    (idx, seek_ms.saturating_sub(seg_start_ms))
}

/// Extracts leading Ogg header pages (`OpusHead` + `OpusTags`, where `granule_position == 0`)
/// from segment 0 so seeking past segment 0 in Ogg/Opus HLS streams can initialize the demuxer.
pub fn extract_ogg_header_pages(data: &[u8]) -> Option<&[u8]> {
    let mut offset = 0usize;
    while offset + 27 <= data.len() {
        if &data[offset..offset + 4] != b"OggS" {
            break;
        }
        let granule_bytes: [u8; 8] = data[offset + 6..offset + 14].try_into().ok()?;
        let granule = u64::from_le_bytes(granule_bytes);
        if granule != 0 && offset > 0 {
            break;
        }
        let num_segments = usize::from(data[offset + 26]);
        let table_end = offset + 27 + num_segments;
        if table_end > data.len() {
            break;
        }
        let payload_len: usize = data[offset + 27..table_end]
            .iter()
            .map(|&b| usize::from(b))
            .sum();
        let page_end = table_end + payload_len;
        if page_end > data.len() {
            break;
        }
        offset = page_end;
        if granule != 0 {
            break;
        }
    }
    if offset > 0 {
        Some(&data[..offset])
    } else {
        None
    }
}

/// Parses the RFC 6716 1-byte Opus TOC header and returns total packet duration in 48 kHz frames.
pub fn opus_packet_duration_48k_frames(packet_data: &[u8]) -> Option<u64> {
    let toc = *packet_data.first()?;
    let config = toc >> 3;
    let code = toc & 0x03;

    let frame_samples_48k: u64 = if config < 12 {
        match config & 0x03 {
            0 => 480,
            1 => 960,
            2 => 1_920,
            _ => 2_880,
        }
    } else if config < 16 {
        if config & 0x01 == 0 { 480 } else { 960 }
    } else {
        match config & 0x03 {
            0 => 120,
            1 => 240,
            2 => 480,
            _ => 960,
        }
    };

    let frame_count: u64 = match code {
        0 => 1,
        1 | 2 => 2,
        _ => {
            let count = u64::from(*packet_data.get(1)? & 0x3F);
            if count == 0 {
                return None;
            }
            count
        }
    };

    Some(frame_samples_48k.saturating_mul(frame_count))
}

/// Returns the codec pre-decode convergence window in milliseconds for a given `CodecId`.
pub fn codec_preroll_ms(codec: CodecId) -> u64 {
    match codec {
        CODEC_ID_OPUS => 80,
        CODEC_ID_MP1 | CODEC_ID_MP2 | CODEC_ID_MP3 => 90,
        CODEC_ID_AAC => 50,
        _ => 0,
    }
}

fn ticks_to_src_frames(ticks: u64, time_base: Option<TimeBase>, src_rate: u32) -> u64 {
    if ticks == 0 || src_rate == 0 {
        return 0;
    }
    match time_base {
        Some(tb) => ((u128::from(ticks) * u128::from(tb.numer.get()) * u128::from(src_rate))
            / u128::from(tb.denom.get())) as u64,
        None => ticks,
    }
}

fn scale_48k_to_src_rate(frames_48k: u64, src_rate: u32) -> u64 {
    if src_rate == 0 || src_rate == 48_000 {
        frames_48k
    } else {
        ((u128::from(frames_48k) * u128::from(src_rate)) / 48_000) as u64
    }
}

struct PreDecodeSkipper {
    codec: CodecId,
    time_base: Option<TimeBase>,
    src_rate: u32,
    src_frames_to_skip: u64,
    preroll_src_frames: u64,
    last_pts: Option<i64>,
}

impl PreDecodeSkipper {
    fn new(codec: CodecId, time_base: Option<TimeBase>, src_rate: u32, skip_ms: u64) -> Self {
        let preroll_ms = codec_preroll_ms(codec);
        let src_frames_to_skip = (skip_ms.saturating_mul(u64::from(src_rate))) / 1000;
        let preroll_src_frames = (preroll_ms.saturating_mul(u64::from(src_rate))) / 1000;
        Self {
            codec,
            time_base,
            src_rate,
            src_frames_to_skip,
            preroll_src_frames,
            last_pts: None,
        }
    }

    fn reset_for_chained_track(
        &mut self,
        codec: CodecId,
        time_base: Option<TimeBase>,
        next_rate: u32,
        skip_ms: u64,
    ) {
        self.codec = codec;
        self.time_base = time_base;
        self.last_pts = None;
        if next_rate > 0 {
            self.on_decoded_sample_rate(next_rate, skip_ms);
        } else {
            self.preroll_src_frames =
                (codec_preroll_ms(codec).saturating_mul(u64::from(self.src_rate))) / 1000;
        }
    }

    fn on_decoded_sample_rate(&mut self, buf_rate: u32, skip_ms: u64) {
        if buf_rate == 0 {
            return;
        }
        if self.src_rate != buf_rate {
            if self.src_rate == 0 {
                self.src_frames_to_skip = (skip_ms.saturating_mul(u64::from(buf_rate))) / 1000;
            } else {
                self.src_frames_to_skip =
                    ((u128::from(self.src_frames_to_skip) * u128::from(buf_rate))
                        / u128::from(self.src_rate)) as u64;
            }
            self.src_rate = buf_rate;
        }
        self.preroll_src_frames =
            (codec_preroll_ms(self.codec).saturating_mul(u64::from(buf_rate))) / 1000;
    }

    fn packet_src_frames(&mut self, packet: &Packet) -> u64 {
        let pts = packet.pts.get();
        let raw_dur = packet.dur.get();
        let mut frames = if raw_dur > 0 {
            ticks_to_src_frames(raw_dur, self.time_base, self.src_rate)
        } else if self.codec == CODEC_ID_OPUS {
            opus_packet_duration_48k_frames(&packet.data)
                .map(|f| scale_48k_to_src_rate(f, self.src_rate))
                .unwrap_or(0)
        } else {
            0
        };

        if frames == 0 {
            if let Some(prev) = self.last_pts {
                if pts > prev {
                    frames = ticks_to_src_frames((pts - prev) as u64, self.time_base, self.src_rate);
                }
            }
        }
        self.last_pts = Some(pts);
        frames
    }

    fn should_skip_packet(&mut self, packet: &Packet) -> bool {
        if self.src_rate == 0 || self.src_frames_to_skip <= self.preroll_src_frames {
            return false;
        }
        let pkt_frames = self.packet_src_frames(packet);
        if pkt_frames > 0 {
            if let Some(remaining) = self.src_frames_to_skip.checked_sub(pkt_frames) {
                if remaining >= self.preroll_src_frames {
                    self.src_frames_to_skip = remaining;
                    return true;
                }
            }
        }
        false
    }

    fn trim_decoded_frames(&mut self, decoded_frames: usize) -> Option<usize> {
        let frames_u64 = decoded_frames as u64;
        if self.src_frames_to_skip >= frames_u64 {
            self.src_frames_to_skip -= frames_u64;
            return None;
        }
        let trim = self.src_frames_to_skip as usize;
        self.src_frames_to_skip = 0;
        Some(trim)
    }
}

#[allow(clippy::too_many_arguments)]
fn spawn_decode_thread(
    shared: Arc<SharedByteBuffer>,
    mime_type: String,
    protocol: StreamProtocol,
    dst_sample_rate: u32,
    skip_ms: u64,
    is_seek: bool,
    is_prefetch: bool,
    reject_low_rate_aac: bool,
    pcm_tx: HeapProd<f32>,
    eof: Arc<AtomicBool>,
    has_audio: Arc<AtomicBool>,
    error: Arc<Mutex<Option<String>>>,
    init_signal: InitSignal,
    cancel: CancellationToken,
) -> Result<(), String> {
    std::thread::Builder::new()
        .name("bong-decoder".to_string())
        .stack_size(DECODER_THREAD_STACK_BYTES)
        .spawn(move || {
            let result = decode_stream_loop(
                StreamingByteSource::new(shared),
                &mime_type,
                protocol,
                dst_sample_rate,
                skip_ms,
                is_seek,
                is_prefetch,
                reject_low_rate_aac,
                pcm_tx,
                &has_audio,
                &init_signal,
                &cancel,
            );
            match result {
                Ok(()) => {
                    let fallback_res = if cancel.is_cancelled() {
                        Err("cancelled".to_string())
                    } else {
                        Err(format!(
                            "stream ended before producing decodable audio (mime='{mime_type}', protocol={protocol:?})"
                        ))
                    };
                    resolve_init_signal(&init_signal, fallback_res);
                }
                Err(err_msg) => {
                    resolve_init_signal(&init_signal, Err(err_msg.clone()));
                    if !cancel.is_cancelled() {
                        if let Ok(mut guard) = error.lock() {
                            *guard = Some(err_msg);
                        }
                    }
                }
            }
            eof.store(true, Ordering::Release);
        })
        .map(|_| ())
        .map_err(|e| format!("failed to spawn decoder thread: {e}"))
}

fn hint_from_mime(mime: &str) -> Hint {
    let mut hint = Hint::new();
    let lower = mime.to_ascii_lowercase();
    if lower.contains("ogg") || (lower.contains("opus") && !lower.contains("mp4")) {
        hint.with_extension("ogg");
    } else if lower.contains("mpeg") || lower.contains("mp3") {
        hint.with_extension("mp3");
    } else if lower.contains("mp4") || lower.contains("m4a") {
        hint.with_extension("m4a");
    } else if lower.contains("aac") {
        hint.with_extension("aac");
    } else if lower.contains("wav") {
        hint.with_extension("wav");
    } else if lower.contains("flac") {
        hint.with_extension("flac");
    }
    hint
}

#[inline]
fn decode_ready_samples(dst_sample_rate: u32, is_seek: bool, is_prefetch: bool) -> usize {
    let ready_ms = if is_seek {
        35usize
    } else if is_prefetch {
        60usize
    } else {
        180usize
    };
    (((dst_sample_rate as usize) * ready_ms) / 1000)
        .saturating_mul(2)
        .clamp(2, PCM_RINGBUF_SAMPLES / 4)
}

fn hint_from_local_hints(
    path: &Path,
    ext_hint: Option<&str>,
    mime_hint: Option<&str>,
) -> Hint {
    let mut hint = Hint::new();
    if let Some(ext) = ext_hint
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("part"))
    {
        hint.with_extension(ext.trim_start_matches('.'));
        return hint;
    }
    if let Some(ext) = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("part"))
    {
        hint.with_extension(ext);
        return hint;
    }
    if let Some(mime) = mime_hint {
        return hint_from_mime(mime);
    }
    hint
}

/// Verifies that a local downloaded audio file is non-empty and cleanly probeable + decodable
/// by Symphonia (`FORMAT_PROBE` + supported audio codec). Returns the probed sample rate.
pub fn verify_local_audio_file(
    path: &Path,
    ext_hint: Option<&str>,
    mime_hint: Option<&str>,
) -> Result<u32, String> {
    let meta = std::fs::metadata(path)
        .map_err(|e| format!("failed to stat '{}': {e}", path.display()))?;
    if meta.len() == 0 {
        return Err(format!("downloaded audio file '{}' is empty", path.display()));
    }
    let file = std::fs::File::open(path)
        .map_err(|e| format!("failed to open '{}': {e}", path.display()))?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let hint = hint_from_local_hints(path, ext_hint, mime_hint);
    let format = FORMAT_PROBE
        .probe(&hint, mss, FormatOptions::default(), MetadataOptions::default())
        .map_err(|e| format!("format probe failed for '{}': {e}", path.display()))?;
    let track = format
        .default_track(TrackType::Audio)
        .ok_or_else(|| format!("no audio track found in '{}'", path.display()))?;
    let codec_params = track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .ok_or_else(|| format!("missing audio codec params in '{}'", path.display()))?;
    let decoder_opts = AudioDecoderOptions::default().gapless(true);
    let _decoder = CODEC_REGISTRY
        .make_audio_decoder(codec_params, &decoder_opts)
        .map_err(|e| format!("unsupported codec in '{}': {e}", path.display()))?;
    let sample_rate = codec_params.sample_rate.unwrap_or(44_100);
    Ok(sample_rate)
}

/// Spawns a blocking Symphonia decoder over a local downloaded audio file with full seek,
/// resampling, and ringbuf backpressure parity.
#[allow(clippy::too_many_arguments)]
pub async fn spawn_local_file_decoder_verified(
    rt: &tokio::runtime::Handle,
    path: PathBuf,
    mime_hint: Option<String>,
    seek_ms: u64,
    dst_sample_rate: u32,
    is_seek: bool,
    is_prefetch: bool,
    cancel: CancellationToken,
) -> Result<DecodedVoiceStream, String> {
    if cancel.is_cancelled() {
        return Err("cancelled".to_string());
    }
    let file = std::fs::File::open(&path)
        .map_err(|e| format!("failed to open local audio '{}': {e}", path.display()))?;
    let hint = hint_from_local_hints(&path, None, mime_hint.as_deref());
    let source_label = format!("local_file({})", path.display());

    let rb = HeapRb::<f32>::new(PCM_RINGBUF_SAMPLES);
    let (pcm_tx, pcm_rx) = rb.split();
    let eof = Arc::new(AtomicBool::new(false));
    let has_audio = Arc::new(AtomicBool::new(false));
    let error = Arc::new(Mutex::new(None));
    let start_offset_frames = (seek_ms.saturating_mul(u64::from(dst_sample_rate))) / 1000;
    let (init_tx, init_rx) = oneshot::channel();
    let init_signal: InitSignal = Arc::new(Mutex::new(Some(init_tx)));

    let eof_clone = Arc::clone(&eof);
    let has_audio_clone = Arc::clone(&has_audio);
    let error_clone = Arc::clone(&error);
    let signal_clone = Arc::clone(&init_signal);
    let cancel_thread = cancel.child_token();
    let cancel_run = cancel_thread.clone();

    // Ensure tokio runtime handle stays acknowledged even if local file decoding uses a compact
    // dedicated Symphonia thread like network streaming.
    let _rt_guard = rt;
    std::thread::Builder::new()
        .name("bong-decoder-local".to_string())
        .stack_size(DECODER_THREAD_STACK_BYTES)
        .spawn(move || {
            let result = decode_media_source_loop(
                Box::new(file),
                hint,
                &source_label,
                dst_sample_rate,
                seek_ms,
                true,
                is_seek,
                is_prefetch,
                false,
                pcm_tx,
                &has_audio_clone,
                &signal_clone,
                &cancel_run,
            );
            match result {
                Ok(()) => {
                    let fallback_res = if cancel_run.is_cancelled() {
                        Err("cancelled".to_string())
                    } else {
                        Err(format!("local file ended before producing decodable audio ({source_label})"))
                    };
                    resolve_init_signal(&signal_clone, fallback_res);
                }
                Err(err_msg) => {
                    resolve_init_signal(&signal_clone, Err(err_msg.clone()));
                    if !cancel_run.is_cancelled() {
                        if let Ok(mut guard) = error_clone.lock() {
                            *guard = Some(err_msg);
                        }
                    }
                }
            }
            eof_clone.store(true, Ordering::Release);
        })
        .map_err(|e| format!("failed to spawn local decoder thread: {e}"))?;

    let outcome = tokio::select! {
        _ = cancel.cancelled() => {
            cancel_thread.cancel();
            return Err("cancelled".to_string());
        }
        res = init_rx => res,
    };

    match outcome {
        Ok(Ok(probed_sample_rate)) => Ok(DecodedVoiceStream {
            pcm_rx,
            eof,
            has_audio,
            error,
            start_offset_frames,
            probed_sample_rate,
        }),
        Ok(Err(err_msg)) => {
            cancel_thread.cancel();
            Err(err_msg)
        }
        Err(_) => {
            cancel_thread.cancel();
            Err("local decoder initialization aborted unexpectedly".to_string())
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn decode_stream_loop(
    source: StreamingByteSource,
    mime_type: &str,
    protocol: StreamProtocol,
    dst_sample_rate: u32,
    skip_ms: u64,
    is_seek: bool,
    is_prefetch: bool,
    reject_low_rate_aac: bool,
    pcm_tx: HeapProd<f32>,
    has_audio: &AtomicBool,
    init_signal: &InitSignal,
    cancel: &CancellationToken,
) -> Result<(), String> {
    let hint = hint_from_mime(mime_type);
    let label = format!("mime='{mime_type}', protocol={protocol:?}");
    decode_media_source_loop(
        Box::new(source),
        hint,
        &label,
        dst_sample_rate,
        skip_ms,
        false,
        is_seek,
        is_prefetch,
        reject_low_rate_aac,
        pcm_tx,
        has_audio,
        init_signal,
        cancel,
    )
}

#[allow(clippy::too_many_arguments)]
fn decode_media_source_loop(
    source: Box<dyn MediaSource>,
    hint: Hint,
    source_label: &str,
    dst_sample_rate: u32,
    skip_ms: u64,
    allow_container_seek: bool,
    is_seek: bool,
    is_prefetch: bool,
    reject_low_rate_aac: bool,
    mut pcm_tx: HeapProd<f32>,
    has_audio: &AtomicBool,
    init_signal: &InitSignal,
    cancel: &CancellationToken,
) -> Result<(), String> {
    if cancel.is_cancelled() {
        return Ok(());
    }

    let mss = MediaSourceStream::new(source, Default::default());
    let mut format = FORMAT_PROBE
        .probe(&hint, mss, FormatOptions::default(), MetadataOptions::default())
        .map_err(|e| format!("format probe failed ({source_label}): {e}"))?;

    let track = format
        .default_track(TrackType::Audio)
        .ok_or_else(|| format!("no audio track in stream ({source_label})"))?;
    let mut track_id = track.id;
    let track_time_base = track.time_base;
    let mut codec_params = track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .ok_or_else(|| format!("audio track missing codec parameters ({source_label})"))?
        .clone();
    let mut detected_codec = codec_params.codec;
    let initial_src_rate = codec_params.sample_rate.unwrap_or_else(|| {
        if detected_codec == CODEC_ID_OPUS {
            48_000
        } else {
            0
        }
    });
    if reject_low_rate_aac
        && detected_codec == CODEC_ID_AAC
        && initial_src_rate > 0
        && initial_src_rate <= 24_000
    {
        return Err(format!(
            "rejected likely HE-AAC SBR-stripped candidate (probed sample_rate={initial_src_rate} Hz <= 24000 Hz)"
        ));
    }

    let mut effective_skip_ms = skip_ms;
    if allow_container_seek && skip_ms > 0 {
        if let Some(target_time) =
            Time::try_new((skip_ms / 1000) as i64, ((skip_ms % 1000) * 1_000_000) as u32)
        {
            if let Ok(seeked) = format.seek(
                SeekMode::Coarse,
                SeekTo::Time {
                    time: target_time,
                    track_id: Some(track_id),
                },
            ) {
                if let Some(actual_time) =
                    track_time_base.and_then(|tb| tb.calc_time(seeked.actual_ts))
                {
                    let actual_ms = actual_time.as_millis().max(0) as u64;
                    effective_skip_ms = skip_ms.saturating_sub(actual_ms);
                } else {
                    effective_skip_ms = 0;
                }
            }
        }
    }

    // Symphonia 0.6.1 enables gapless playback on `AudioDecoderOptions::gapless` instead of `FormatOptions`.
    let decoder_opts = AudioDecoderOptions::default().gapless(true);
    let mut decoder = CODEC_REGISTRY
        .make_audio_decoder(&codec_params, &decoder_opts)
        .map_err(|e| {
            format!(
                "unsupported audio codec ({source_label}, codec_id={detected_codec:?}): {e}"
            )
        })?;

    let mut interleaved = Vec::<f32>::new();
    let mut resampled = Vec::<f32>::new();
    let mut resampler: Option<StereoResampler> = None;
    let mut skipper = PreDecodeSkipper::new(
        detected_codec,
        track_time_base,
        initial_src_rate,
        effective_skip_ms,
    );
    let min_ready_samples = decode_ready_samples(dst_sample_rate, is_seek, is_prefetch);
    let mut signaled_ready = false;
    let mut probed_sample_rate = initial_src_rate;
    let mut checked_decoded_rate = false;

    loop {
        if cancel.is_cancelled() || !pcm_tx.read_is_held() {
            return Ok(());
        }

        let packet = match format.next_packet() {
            Ok(Some(packet)) => packet,
            Ok(None) => break,
            Err(SymphoniaError::ResetRequired) => {
                let Some(next_track) = format.default_track(TrackType::Audio) else {
                    break;
                };
                track_id = next_track.id;
                let next_tb = next_track.time_base;
                let Some(next_params) = next_track.codec_params.as_ref().and_then(|p| p.audio())
                else {
                    break;
                };
                let same_opus = detected_codec == CODEC_ID_OPUS
                    && next_params.codec == CODEC_ID_OPUS
                    && next_params.channels == codec_params.channels
                    && next_params.sample_rate == codec_params.sample_rate;
                detected_codec = next_params.codec;
                let next_rate = next_params.sample_rate.unwrap_or_else(|| {
                    if detected_codec == CODEC_ID_OPUS {
                        48_000
                    } else {
                        0
                    }
                });
                skipper.reset_for_chained_track(
                    detected_codec,
                    next_tb,
                    next_rate,
                    effective_skip_ms,
                );
                if !same_opus {
                    codec_params = next_params.clone();
                    decoder = CODEC_REGISTRY
                        .make_audio_decoder(&codec_params, &decoder_opts)
                        .map_err(|e| {
                            format!(
                                "chained stream decoder init failed ({source_label}, codec_id={detected_codec:?}): {e}"
                            )
                        })?;
                }
                continue;
            }
            Err(SymphoniaError::IoError(err))
                if err.kind() == io::ErrorKind::UnexpectedEof
                    || err.kind() == io::ErrorKind::Interrupted =>
            {
                break;
            }
            Err(e) => {
                return Err(format!(
                    "demux error ({source_label}, codec_id={detected_codec:?}): {e}"
                ));
            }
        };

        if packet.track_id != track_id {
            continue;
        }

        if skipper.should_skip_packet(&packet) {
            continue;
        }

        match decoder.decode(&packet) {
            Ok(audio_buf) => {
                let decoded_frames = audio_buf.frames();
                if decoded_frames == 0 {
                    continue;
                }
                let src_rate = audio_buf.spec().rate();
                let src_channels = audio_buf.spec().channels().count();
                if src_channels == 0 {
                    continue;
                }
                if !checked_decoded_rate {
                    checked_decoded_rate = true;
                    probed_sample_rate = src_rate;
                    if reject_low_rate_aac && detected_codec == CODEC_ID_AAC && src_rate <= 24_000 {
                        return Err(format!(
                            "rejected likely HE-AAC SBR-stripped candidate (decoded sample_rate={src_rate} Hz <= 24000 Hz)"
                        ));
                    }
                }

                skipper.on_decoded_sample_rate(src_rate, effective_skip_ms);
                let Some(trim_frames) = skipper.trim_decoded_frames(decoded_frames) else {
                    continue;
                };

                interleaved.resize(audio_buf.samples_interleaved(), 0.0_f32);
                audio_buf.copy_to_slice_interleaved(&mut interleaved);
                let trim_samples = trim_frames.saturating_mul(src_channels);
                if trim_samples >= interleaved.len() {
                    continue;
                }
                let post_skip = &interleaved[trim_samples..];

                let r = resampler.get_or_insert_with(|| {
                    StereoResampler::new(src_rate, src_channels, dst_sample_rate)
                });
                r.reconfigure(src_rate, src_channels);
                r.process(post_skip, &mut resampled);

                let even_len = resampled.len() - (resampled.len() % 2);
                if even_len > 0 {
                    if !push_pcm_blocking(&mut pcm_tx, &resampled[..even_len], cancel) {
                        return Ok(());
                    }
                    has_audio.store(true, Ordering::Release);
                }

                if !signaled_ready
                    && has_audio.load(Ordering::Relaxed)
                    && PCM_RINGBUF_SAMPLES.saturating_sub(pcm_tx.vacant_len()) >= min_ready_samples
                {
                    signaled_ready = true;
                    resolve_init_signal(init_signal, Ok(probed_sample_rate));
                }
            }
            Err(SymphoniaError::DecodeError(_)) | Err(SymphoniaError::IoError(_)) => continue,
            Err(e) => {
                return Err(format!(
                    "decode error ({source_label}, codec_id={detected_codec:?}): {e}"
                ));
            }
        }
    }

    if !cancel.is_cancelled() && pcm_tx.read_is_held() && skipper.src_frames_to_skip == 0 {
        if let Some(ref mut r) = resampler {
            r.flush(&mut resampled);
            let even_len = resampled.len() - (resampled.len() % 2);
            if even_len > 0 && push_pcm_blocking(&mut pcm_tx, &resampled[..even_len], cancel) {
                has_audio.store(true, Ordering::Release);
            }
        }
    }

    if !signaled_ready && has_audio.load(Ordering::Relaxed) {
        resolve_init_signal(init_signal, Ok(probed_sample_rate));
    }

    Ok(())
}

fn push_pcm_blocking(
    prod: &mut HeapProd<f32>,
    mut samples: &[f32],
    cancel: &CancellationToken,
) -> bool {
    while !samples.is_empty() {
        if cancel.is_cancelled() || !prod.read_is_held() {
            return false;
        }
        let pushed = prod.push_slice(samples);
        samples = &samples[pushed..];
        if !samples.is_empty() {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    true
}

/// Probes and decodes the first valid candidate from an ordered slice of `(mime_type, protocol, bytes)`
/// using the exact `StreamingByteSource` + `FORMAT_PROBE` + `CODEC_REGISTRY` fallback pipeline.
pub fn decode_in_memory_candidates_with_fallback(
    candidates: &[(&str, StreamProtocol, &[u8])],
    dst_sample_rate: u32,
) -> Result<(usize, Vec<f32>), String> {
    let mut errors = Vec::new();

    for (idx, (mime, protocol, bytes)) in candidates.iter().enumerate() {
        let cancel = CancellationToken::new();
        let shared = Arc::new(SharedByteBuffer::new(
            MAX_COMPRESSED_BUFFER_BYTES.max(bytes.len() + 1024),
            Some(bytes.len() as u64),
            cancel.clone(),
        ));
        if let Ok(mut guard) = shared.state.lock() {
            guard.buf.extend(bytes.iter().copied());
            guard.eof = true;
        }

        let rb = HeapRb::<f32>::new(PCM_RINGBUF_SAMPLES);
        let (pcm_tx, mut pcm_rx) = rb.split();
        let has_audio = AtomicBool::new(false);
        let (init_tx, mut init_rx) = oneshot::channel();
        let init_signal: InitSignal = Arc::new(Mutex::new(Some(init_tx)));

        let loop_res = decode_stream_loop(
            StreamingByteSource::new(shared),
            mime,
            *protocol,
            dst_sample_rate,
            0,
            false,
            false,
            false,
            pcm_tx,
            &has_audio,
            &init_signal,
            &cancel,
        );

        if let Err(err) = loop_res {
            resolve_init_signal(&init_signal, Err(err));
        } else {
            resolve_init_signal(
                &init_signal,
                Err(format!(
                    "stream ended before producing decodable audio (mime='{mime}', protocol={protocol:?})"
                )),
            );
        }

        match init_rx.try_recv() {
            Ok(Ok(_rate)) => {
                let mut samples = vec![0.0_f32; pcm_rx.occupied_len()];
                let popped = pcm_rx.pop_slice(&mut samples);
                samples.truncate(popped);
                if !samples.is_empty() {
                    return Ok((idx, samples));
                }
                errors.push(format!("#{}: produced 0 PCM samples", idx + 1));
            }
            Ok(Err(err)) => {
                errors.push(format!("#{}: {err}", idx + 1));
            }
            Err(_) => {
                errors.push(format!("#{}: init signal dropped", idx + 1));
            }
        }
    }

    Err(errors.join(" | "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stream_stall_timeout_is_ten_seconds() {
        assert_eq!(STREAM_STALL_TIMEOUT, Duration::from_secs(10));
    }

    fn make_ogg_page(granule: u64, payload: &[u8]) -> Vec<u8> {
        let mut page = Vec::with_capacity(28 + payload.len());
        page.extend_from_slice(b"OggS");
        page.push(0); // version
        page.push(0); // header_type
        page.extend_from_slice(&granule.to_le_bytes());
        page.extend_from_slice(&1u32.to_le_bytes()); // serial
        page.extend_from_slice(&0u32.to_le_bytes()); // seq
        page.extend_from_slice(&0u32.to_le_bytes()); // crc
        page.push(1); // 1 segment
        page.push(payload.len() as u8);
        page.extend_from_slice(payload);
        page
    }

    #[test]
    fn codec_registry_creates_opus_decoder() {
        use symphonia::core::audio::{Channels, Position};
        use symphonia::core::codecs::audio::AudioCodecParameters;
        use symphonia::core::codecs::audio::well_known::{
            CODEC_ID_AAC, CODEC_ID_MP1, CODEC_ID_MP2, CODEC_ID_MP3, CODEC_ID_OPUS, CODEC_ID_VORBIS,
        };

        let registry = build_codec_registry();
        let stereo = Channels::Positioned(Position::FRONT_LEFT | Position::FRONT_RIGHT);

        // 1. MP3 (and MP1 / MP2 via MpaDecoder)
        for mp_codec in [CODEC_ID_MP1, CODEC_ID_MP2, CODEC_ID_MP3] {
            let mut mp_params = AudioCodecParameters::new();
            mp_params
                .for_codec(mp_codec)
                .with_sample_rate(44_100)
                .with_channels(stereo.clone());
            assert!(
                registry
                    .make_audio_decoder(&mp_params, &AudioDecoderOptions::default())
                    .is_ok(),
                "MpaDecoder must instantiate for {mp_codec:?}"
            );
        }

        // 2. AAC-LC (2-byte ISO 14496-3 AudioSpecificConfig: profile=2 AAC-LC, 48 kHz idx=3, 2ch -> 0x11, 0x90)
        let mut aac_params = AudioCodecParameters::new();
        aac_params
            .for_codec(CODEC_ID_AAC)
            .with_sample_rate(48_000)
            .with_channels(stereo.clone())
            .with_extra_data(Box::new([0x11, 0x90]));
        assert!(
            registry
                .make_audio_decoder(&aac_params, &AudioDecoderOptions::default())
                .is_ok(),
            "AacDecoder must instantiate for CODEC_ID_AAC"
        );

        // 3. Opus (CODEC_ID_OPUS / CODEC_TYPE_OPUS with RFC 7845 19-byte OpusHead)
        let opus_head: [u8; 19] = [
            b'O', b'p', b'u', b's', b'H', b'e', b'a', b'd', 1, 2, 0x38, 0x01, 0x80, 0xBB, 0x00,
            0x00, 0x00, 0x00, 0,
        ];
        let mut opus_params = AudioCodecParameters::new();
        opus_params
            .for_codec(CODEC_ID_OPUS)
            .with_sample_rate(48_000)
            .with_channels(stereo)
            .with_extra_data(Box::new(opus_head));
        assert!(
            registry
                .make_audio_decoder(&opus_params, &AudioDecoderOptions::default())
                .is_ok(),
            "OpusDecoder must instantiate for CODEC_ID_OPUS"
        );

        // 4. Vorbis registration check
        assert!(
            registry.get_audio_decoder(CODEC_ID_VORBIS).is_some(),
            "VorbisDecoder must be registered for CODEC_ID_VORBIS"
        );
        assert!(
            supports_ogg_opus(),
            "Ogg/Opus must be supported with symphonia ogg + symphonia-opus enabled"
        );
    }

    fn make_minimal_stereo_wav_48k(frames: usize) -> Vec<u8> {
        let channels = 2u16;
        let sample_rate = 48_000u32;
        let bits_per_sample = 16u16;
        let block_align = channels * (bits_per_sample / 8);
        let byte_rate = sample_rate * u32::from(block_align);
        let data_bytes = (frames * usize::from(block_align)) as u32;
        let riff_size = 36u32 + data_bytes;

        let mut wav = Vec::with_capacity(44 + data_bytes as usize);
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&riff_size.to_le_bytes());
        wav.extend_from_slice(b"WAVE");
        wav.extend_from_slice(b"fmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&channels.to_le_bytes());
        wav.extend_from_slice(&sample_rate.to_le_bytes());
        wav.extend_from_slice(&byte_rate.to_le_bytes());
        wav.extend_from_slice(&block_align.to_le_bytes());
        wav.extend_from_slice(&bits_per_sample.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&data_bytes.to_le_bytes());
        for i in 0..frames {
            let sample = if i % 32 < 16 { 8_000i16 } else { -8_000i16 };
            wav.extend_from_slice(&sample.to_le_bytes());
            wav.extend_from_slice(&sample.to_le_bytes());
        }
        wav
    }

    #[test]
    fn transcoding_fallback_recovers_when_first_candidate_fails_codec_probe() {
        let broken_mp4 = b"not-a-valid-fmp4-stream-payload";
        let valid_wav = make_minimal_stereo_wav_48k(240);

        let candidates: Vec<(&str, StreamProtocol, &[u8])> = vec![
            (r#"audio/mp4; codecs="opus""#, StreamProtocol::Hls, broken_mp4),
            ("audio/wav", StreamProtocol::Progressive, &valid_wav),
        ];

        let (winner_idx, pcm) =
            decode_in_memory_candidates_with_fallback(&candidates, 48_000)
                .expect("should fall back to candidate #2 and decode PCM");
        assert_eq!(winner_idx, 1);
        assert_eq!(pcm.len(), 240 * 2);
        assert!(pcm.iter().any(|s| s.abs() > 0.1));

        let all_bad: Vec<(&str, StreamProtocol, &[u8])> = vec![(
            r#"audio/mp4; codecs="mp4a.40.5""#,
            StreamProtocol::Hls,
            broken_mp4,
        )];
        let err = decode_in_memory_candidates_with_fallback(&all_bad, 48_000)
            .expect_err("all bad candidates must return diagnostic error");
        assert!(err.contains("mp4a.40.5"), "missing mime in diagnostic: {err}");
        assert!(err.contains("Hls"), "missing protocol in diagnostic: {err}");
    }

    #[test]
    fn extract_ogg_header_pages_stops_before_audio() {
        let mut seg0 = Vec::new();
        let head = make_ogg_page(0, b"OpusHead\x01\x02");
        let tags = make_ogg_page(0, b"OpusTags");
        let audio = make_ogg_page(960, b"audio_payload");
        let header_end = head.len() + tags.len();
        seg0.extend_from_slice(&head);
        seg0.extend_from_slice(&tags);
        seg0.extend_from_slice(&audio);

        let extracted = extract_ogg_header_pages(&seg0);
        assert_eq!(extracted.map(<[u8]>::len), Some(header_end));
    }

    #[test]
    fn select_hls_seek_target_finds_segment_and_intra_offset() {
        let segments = vec![
            HlsSegment {
                url: "s0".into(),
                duration_secs: 5.0,
                start_secs: 0.0,
            },
            HlsSegment {
                url: "s1".into(),
                duration_secs: 5.0,
                start_secs: 5.0,
            },
            HlsSegment {
                url: "s2".into(),
                duration_secs: 5.0,
                start_secs: 10.0,
            },
        ];

        assert_eq!(select_hls_seek_target(&segments, 0), (0, 0));
        assert_eq!(select_hls_seek_target(&segments, 7_250), (1, 2_250));
        assert_eq!(select_hls_seek_target(&segments, 12_500), (2, 2_500));
    }

    #[test]
    fn cached_hls_240_segment_binary_search_and_compact_memory() {
        let mut m3u8 = String::from("#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:10\n");
        for idx in 0..240usize {
            m3u8.push_str(&format!(
                "#EXTINF:10.000,\nhttps://cf-hls-media.sndcdn.com/media/{}/{}?Policy=eyJhbGciOiJ&Signature=abc123xyz&Key-Pair-Id=APKAI\n",
                idx * 10_000,
                (idx + 1) * 10_000
            ));
        }
        m3u8.push_str("#EXT-X-ENDLIST\n");

        let playlist = stream::parse_m3u8_playlist(
            &m3u8,
            "https://cf-hls-media.sndcdn.com/playlist.m3u8",
        );
        assert_eq!(playlist.segments.len(), 240);

        // Verify compact in-memory footprint (< 50 KB for a 40-minute 240-segment mix).
        let vec_bytes = playlist.segments.capacity() * std::mem::size_of::<HlsSegment>();
        let str_bytes: usize = playlist.segments.iter().map(|s| s.url.capacity()).sum();
        let total_bytes = vec_bytes + str_bytes;
        assert!(
            total_bytes < 50 * 1024,
            "expected 240-segment HLS table < 50 KB, got {total_bytes} bytes"
        );

        // O(log N) binary search across 40-minute timeline
        assert_eq!(select_hls_seek_target(&playlist.segments, 0), (0, 0));
        assert_eq!(select_hls_seek_target(&playlist.segments, 10_000), (1, 0));
        assert_eq!(
            select_hls_seek_target(&playlist.segments, 735_420),
            (73, 5_420)
        );
        assert_eq!(
            select_hls_seek_target(&playlist.segments, 2_399_999),
            (239, 9_999)
        );
    }

    #[test]
    fn instant_hls_seek_reuses_cached_session_without_api_or_m3u8_refetch() {
        use std::sync::atomic::AtomicUsize;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        use crate::db::Db;
        use crate::models::Transcoding;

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

            let api_hits = Arc::new(AtomicUsize::new(0));
            let m3u8_hits = Arc::new(AtomicUsize::new(0));
            let requested_segs = Arc::new(Mutex::new(Vec::<usize>::new()));
            let expire_next_seg = Arc::new(AtomicBool::new(false));
            let wav_payload = Arc::new(make_minimal_stereo_wav_48k(2_400)); // 50 ms @ 48 kHz

            let server_cancel = CancellationToken::new();
            let srv_cancel_clone = server_cancel.clone();
            let api_c = Arc::clone(&api_hits);
            let m3u8_c = Arc::clone(&m3u8_hits);
            let req_segs_c = Arc::clone(&requested_segs);
            let exp_c = Arc::clone(&expire_next_seg);
            let wav_c = Arc::clone(&wav_payload);

            tokio::spawn(async move {
                loop {
                    let accepted = tokio::select! {
                        _ = srv_cancel_clone.cancelled() => break,
                        res = listener.accept() => res,
                    };
                    let Ok((mut sock, _)) = accepted else {
                        break;
                    };
                    let api_c = Arc::clone(&api_c);
                    let m3u8_c = Arc::clone(&m3u8_c);
                    let req_segs_c = Arc::clone(&req_segs_c);
                    let exp_c = Arc::clone(&exp_c);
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

                            if path.starts_with("/api/transcoding") {
                                api_c.fetch_add(1, Ordering::SeqCst);
                                let body =
                                    format!(r#"{{"url":"http://{addr}/playlist.m3u8"}}"#);
                                let resp = format!(
                                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
                                    body.len(),
                                    body
                                );
                                let _ = sock.write_all(resp.as_bytes()).await;
                            } else if path.starts_with("/playlist.m3u8") {
                                m3u8_c.fetch_add(1, Ordering::SeqCst);
                                let mut body = String::from("#EXTM3U\n#EXT-X-VERSION:3\n");
                                for i in 0..10usize {
                                    body.push_str(&format!(
                                        "#EXTINF:5.0,\nhttp://{addr}/seg_{i}.wav\n"
                                    ));
                                }
                                body.push_str("#EXT-X-ENDLIST\n");
                                let resp = format!(
                                    "HTTP/1.1 200 OK\r\nContent-Type: application/vnd.apple.mpegurl\r\nContent-Length: {}\r\n\r\n{}",
                                    body.len(),
                                    body
                                );
                                let _ = sock.write_all(resp.as_bytes()).await;
                            } else if let Some(rest) = path.strip_prefix("/seg_") {
                                if exp_c.swap(false, Ordering::SeqCst) {
                                    let resp = "HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n";
                                    let _ = sock.write_all(resp.as_bytes()).await;
                                    continue;
                                }
                                if let Some(num_str) = rest.strip_suffix(".wav") {
                                    if let Ok(idx) = num_str.parse::<usize>() {
                                        if let Ok(mut g) = req_segs_c.lock() {
                                            g.push(idx);
                                        }
                                    }
                                }
                                let header = format!(
                                    "HTTP/1.1 200 OK\r\nContent-Type: audio/wav\r\nContent-Length: {}\r\n\r\n",
                                    wav_c.len()
                                );
                                let _ = sock.write_all(header.as_bytes()).await;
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
                .expect("seed cached client_id");
            let sc = ScClient::new(db).expect("sc client");
            let track = Track {
                id: 777,
                title: "Fast Seek Mix".into(),
                artist: "Bông".into(),
                duration_ms: 50_000,
                artwork_url: None,
                waveform_url: None,
                permalink_url: "https://soundcloud.com/bong/fast-seek".into(),
                transcodings: vec![Transcoding {
                    url: format!("http://{addr}/api/transcoding"),
                    protocol: StreamProtocol::Hls,
                    mime_type: "audio/wav".into(),
                    quality: "sq".into(),
                    preset: None,
                    snipped: false,
                }],
            };

            let handle = tokio::runtime::Handle::current();

            // 1. Initial track load resolves transcoding API once and downloads .m3u8 once.
            let c1 = CancellationToken::new();
            let (session, dec1) = start_track_decoder_with_fallback(
                sc.clone(),
                &handle,
                &track,
                1,
                0,
                48_000,
                None,
                c1.clone(),
            )
            .await
            .expect("initial HLS load");
            assert!(dec1.pcm_rx.occupied_len() >= 2, "PCM must be ready immediately");
            assert_eq!(api_hits.load(Ordering::SeqCst), 1);
            assert_eq!(m3u8_hits.load(Ordering::SeqCst), 1);
            c1.cancel();
            drop(dec1);
            tokio::time::sleep(Duration::from_millis(10)).await;

            // 2. Fast seek to 25,010ms (segment 5, intra-offset 10ms) MUST NOT re-call API or .m3u8!
            if let Ok(mut g) = session.segment_cache.lock() {
                g.clear();
            }
            if let Ok(mut g) = requested_segs.lock() {
                g.clear();
            }
            let t0 = std::time::Instant::now();
            let c2 = CancellationToken::new();
            let (session2, dec2) = start_track_decoder_with_fallback(
                sc.clone(),
                &handle,
                &track,
                2,
                25_010,
                48_000,
                Some(Arc::clone(&session)),
                c2.clone(),
            )
            .await
            .expect("fast cached HLS seek");
            let elapsed_ms = t0.elapsed().as_millis();
            assert!(
                elapsed_ms < 300,
                "expected fast seek < 300ms, took {elapsed_ms}ms"
            );
            assert!(dec2.pcm_rx.occupied_len() >= 2);
            assert_eq!(
                api_hits.load(Ordering::SeqCst),
                1,
                "seek must NOT re-call SoundCloud transcoding API"
            );
            assert_eq!(
                m3u8_hits.load(Ordering::SeqCst),
                1,
                "seek must NOT re-download .m3u8"
            );
            let segs_after_seek1 = requested_segs.lock().expect("segs lock").clone();
            assert_eq!(
                segs_after_seek1.first().copied(),
                Some(5),
                "seek must jump directly to target segment 5 via binary search (got {segs_after_seek1:?})"
            );
            c2.cancel();
            drop(dec2);
            tokio::time::sleep(Duration::from_millis(10)).await;

            // 3. Second seek to 40,000ms (segment 8) also hits 0 API and 0 .m3u8 requests.
            if let Ok(mut g) = session2.segment_cache.lock() {
                g.clear();
            }
            if let Ok(mut g) = requested_segs.lock() {
                g.clear();
            }
            let c3 = CancellationToken::new();
            let (_session3, dec3) = start_track_decoder_with_fallback(
                sc.clone(),
                &handle,
                &track,
                3,
                40_000,
                48_000,
                Some(session2),
                c3.clone(),
            )
            .await
            .expect("second fast cached HLS seek");
            assert!(dec3.pcm_rx.occupied_len() >= 2);
            assert_eq!(api_hits.load(Ordering::SeqCst), 1);
            assert_eq!(m3u8_hits.load(Ordering::SeqCst), 1);
            let segs_after_seek2 = requested_segs.lock().expect("segs lock").clone();
            assert_eq!(
                segs_after_seek2.first().copied(),
                Some(8),
                "seek to 40s must jump directly to segment 8 (got {segs_after_seek2:?})"
            );
            c3.cancel();
            drop(dec3);
            tokio::time::sleep(Duration::from_millis(10)).await;

            // 4. When cached URL returns HTTP 403 (expired), fallback automatically re-resolves API + .m3u8.
            if let Ok(mut g) = session.segment_cache.lock() {
                g.clear();
            }
            expire_next_seg.store(true, Ordering::SeqCst);
            let c4 = CancellationToken::new();
            let (_session4, dec4) = start_track_decoder_with_fallback(
                sc,
                &handle,
                &track,
                4,
                15_000,
                48_000,
                Some(session),
                c4.clone(),
            )
            .await
            .expect("403 expired URL recovery");
            assert!(dec4.pcm_rx.occupied_len() >= 2);
            assert_eq!(api_hits.load(Ordering::SeqCst), 2);
            assert_eq!(m3u8_hits.load(Ordering::SeqCst), 2);
            c4.cancel();

            server_cancel.cancel();
        });
    }

    #[test]
    fn hls_segment_cache_enforces_3mb_lru_bound_and_inflight_dedup() {
        assert_eq!(HLS_SEGMENT_CACHE_MAX_BYTES, 3 * 1024 * 1024);

        let mut cache = HlsSegmentCache::new(HLS_SEGMENT_CACHE_MAX_BYTES);
        let one_mb: Arc<[u8]> = Arc::from(vec![0xABu8; 1024 * 1024]);

        cache.insert_ready(0, Arc::clone(&one_mb));
        cache.insert_ready(1, Arc::clone(&one_mb));
        cache.insert_ready(2, Arc::clone(&one_mb));
        assert_eq!(cache.total_bytes(), 3 * 1024 * 1024);
        assert_eq!(cache.len(), 3);

        // Touch segment 0 so segment 1 becomes the least-recently-used entry.
        assert!(matches!(cache.get(0), Some(SegmentCacheEntry::Ready(_))));
        cache.insert_ready(3, Arc::clone(&one_mb));
        assert_eq!(cache.total_bytes(), 3 * 1024 * 1024);
        assert!(matches!(cache.get(0), Some(SegmentCacheEntry::Ready(_))));
        assert!(cache.get(1).is_none(), "LRU segment 1 must be evicted");
        assert!(matches!(cache.get(2), Some(SegmentCacheEntry::Ready(_))));
        assert!(matches!(cache.get(3), Some(SegmentCacheEntry::Ready(_))));

        // In-flight deduplication shares a single SharedStreamingSegment and promotes on completion.
        let (first_entry, is_new_1) = cache.get_or_insert_inflight(9);
        let (second_entry, is_new_2) = cache.get_or_insert_inflight(9);
        assert!(is_new_1);
        assert!(!is_new_2);

        let shared_1 = match first_entry {
            SegmentCacheEntry::InFlight(s) => s,
            SegmentCacheEntry::Ready(_) => panic!("expected InFlight"),
        };
        let shared_2 = match second_entry {
            SegmentCacheEntry::InFlight(s) => s,
            SegmentCacheEntry::Ready(_) => panic!("expected InFlight"),
        };
        assert!(Arc::ptr_eq(&shared_1, &shared_2));

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio test rt");
        rt.block_on(async {
            let mut rx = shared_2.subscribe();
            let _ = *rx.borrow_and_update();
            shared_1.append_bytes(b"hello-").expect("append 1");
            rx.changed().await.expect("chunk notification");
            {
                let g = shared_2.buf.lock().expect("buf lock");
                assert_eq!(&g.bytes, b"hello-");
            }
            shared_1.append_bytes(b"bong").expect("append 2");
            let done_arc = shared_1.mark_done();
            assert_eq!(&*done_arc, b"hello-bong");
            cache.finish_inflight(9, &shared_1, done_arc);
            assert!(matches!(cache.get(9), Some(SegmentCacheEntry::Ready(_))));
        });

        // Drop for TrackStreamSession cancels session_cancel and clears segment_cache immediately.
        let session = TrackStreamSession::new(
            42,
            StreamInfo {
                url: "https://example.com/p.m3u8".into(),
                protocol: StreamProtocol::Hls,
                mime_type: "audio/ogg; codecs=\"opus\"".into(),
                preset: Some("opus_0_0".into()),
                is_preview: false,
            },
        );
        let cancel_probe = session.session_cancel.clone();
        let cache_probe = Arc::clone(&session.segment_cache);
        if let Ok(mut g) = session.segment_cache.lock() {
            g.insert_ready(0, Arc::clone(&one_mb));
        }
        assert!(!cancel_probe.is_cancelled());
        drop(session);
        assert!(cancel_probe.is_cancelled());
        assert_eq!(cache_probe.lock().expect("cache lock").len(), 0);
    }

    #[test]
    fn mp4_box_header_rejects_u64_size_overflow_without_panic() {
        let mut buf = vec![0u8; 32];
        // Box at offset 8 with size32 == 1 (extended 64-bit size = u64::MAX)
        buf[8..12].copy_from_slice(&1u32.to_be_bytes());
        buf[12..16].copy_from_slice(b"moof");
        buf[16..24].copy_from_slice(&u64::MAX.to_be_bytes());
        assert_eq!(read_mp4_box_header(&buf, 8), None);
        assert_eq!(read_mp4_box_header(&buf, usize::MAX - 2), None);

        let seg = SharedStreamingSegment::new();
        let huge = vec![0u8; MAX_HLS_SEGMENT_BYTES + 1];
        assert!(seg.append_bytes(&huge).is_err());
    }

    #[test]
    fn pre_decode_packet_skip_opus_and_mp3_skips_until_preroll() {
        use symphonia::core::codecs::audio::well_known::{
            CODEC_ID_AAC, CODEC_ID_MP1, CODEC_ID_MP2, CODEC_ID_MP3, CODEC_ID_OPUS, CODEC_ID_VORBIS,
        };
        use symphonia::core::units::{Duration as SymDuration, Timestamp};

        assert_eq!(codec_preroll_ms(CODEC_ID_OPUS), 80);
        assert_eq!(codec_preroll_ms(CODEC_ID_MP1), 90);
        assert_eq!(codec_preroll_ms(CODEC_ID_MP2), 90);
        assert_eq!(codec_preroll_ms(CODEC_ID_MP3), 90);
        assert_eq!(codec_preroll_ms(CODEC_ID_AAC), 50);
        assert_eq!(codec_preroll_ms(CODEC_ID_VORBIS), 0);

        // RFC 6716 TOC parser checks
        assert_eq!(opus_packet_duration_48k_frames(&[]), None);
        assert_eq!(opus_packet_duration_48k_frames(&[0xFC]), Some(960)); // CELT FB 20ms x 1
        assert_eq!(opus_packet_duration_48k_frames(&[0xE0]), Some(120)); // CELT FB 2.5ms x 1
        assert_eq!(opus_packet_duration_48k_frames(&[0xF0]), Some(480)); // CELT FB 10ms x 1
        assert_eq!(opus_packet_duration_48k_frames(&[0x08]), Some(960)); // SILK NB 20ms x 1
        assert_eq!(opus_packet_duration_48k_frames(&[0x18]), Some(2_880)); // SILK NB 60ms x 1
        assert_eq!(opus_packet_duration_48k_frames(&[0x78]), Some(960)); // Hybrid FB 20ms x 1
        assert_eq!(opus_packet_duration_48k_frames(&[0xFD]), Some(1_920)); // CELT FB 20ms x 2
        assert_eq!(opus_packet_duration_48k_frames(&[0xFF, 0x03]), Some(2_880)); // code 3, M=3

        // 1. Opus pre-decode skip with packet.dur == 0 (TOC fallback) stopping at 80 ms preroll
        let opus_tb = TimeBase::try_from_recip(48_000);
        let mut opus_skipper = PreDecodeSkipper::new(CODEC_ID_OPUS, opus_tb, 48_000, 1_000);
        let mut opus_skipped = 0usize;
        let mut opus_decoded = 0usize;
        for i in 0..55u64 {
            let pkt = Packet::new(
                0,
                Timestamp::new((i * 960) as i64),
                SymDuration::ZERO,
                vec![0xFC, 0xFF, 0xFE],
            );
            if opus_skipper.should_skip_packet(&pkt) {
                opus_skipped += 1;
            } else {
                opus_decoded += 1;
            }
        }
        // 1000ms = 48_000 frames; 80ms preroll = 3_840 frames => skips 46 packets (920ms), keeps 3_840 frames
        assert_eq!(opus_skipped, 46);
        assert_eq!(opus_decoded, 9);
        assert_eq!(opus_skipper.src_frames_to_skip, 3_840);

        // First 4 decoded preroll packets (4 * 960 = 3_840) are dropped pre-resampler; 5th runs post-skip
        for _ in 0..4 {
            assert_eq!(opus_skipper.trim_decoded_frames(960), None);
        }
        assert_eq!(opus_skipper.trim_decoded_frames(960), Some(0));

        // 2. MP3 pre-decode skip with packet.dur == 1152 @ 44.1 kHz stopping at >= 90 ms preroll
        let mp3_tb = TimeBase::try_from_recip(44_100);
        let mut mp3_skipper = PreDecodeSkipper::new(CODEC_ID_MP3, mp3_tb, 44_100, 2_000);
        let mut mp3_skipped = 0usize;
        for i in 0..80u64 {
            let pkt = Packet::new(
                0,
                Timestamp::new((i * 1_152) as i64),
                SymDuration::new(1_152),
                vec![0xFF, 0xFB, 0x90, 0x00],
            );
            if mp3_skipper.should_skip_packet(&pkt) {
                mp3_skipped += 1;
            }
        }
        // 2000ms @ 44.1k = 88_200 frames; 90ms preroll = 3_969 frames => 73 * 1152 = 84_096 skipped, 4_104 left
        assert_eq!(mp3_skipped, 73);
        assert_eq!(mp3_skipper.src_frames_to_skip, 4_104);

        // 3. PTS delta fallback when packet.dur == 0 on MP3
        let mut pts_skipper = PreDecodeSkipper::new(CODEC_ID_MP3, mp3_tb, 44_100, 500);
        let mut pts_skipped = 0usize;
        for i in 0..25u64 {
            let pkt = Packet::new(
                0,
                Timestamp::new((i * 1_152) as i64),
                SymDuration::ZERO,
                vec![0xFF, 0xFB, 0x90, 0x00],
            );
            if pts_skipper.should_skip_packet(&pkt) {
                pts_skipped += 1;
            }
        }
        // 500ms = 22_050 frames; packet 0 sets last_pts, packets 1..=15 skip 15*1152 = 17_280, leaving 4_770 >= 3_969
        assert_eq!(pts_skipped, 15);
        assert_eq!(pts_skipper.src_frames_to_skip, 4_770);
    }

    #[test]
    fn hls_forward_playback_caches_segments_for_zero_network_backward_seek() {
        use std::sync::atomic::AtomicUsize;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        use crate::db::Db;
        use crate::models::Transcoding;

        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("test tokio runtime");

        rt.block_on(async {
            let listener = TcpListener::bind("127.0.0.1:0")
                .await
                .expect("bind local HLS test server");
            let addr = listener.local_addr().expect("local addr");

            let seg0_wav = Arc::new(make_minimal_stereo_wav_48k(48_000));
            let seg1_wav = Arc::new(make_minimal_stereo_wav_48k(48_000));
            let seg2_wav = Arc::new(make_minimal_stereo_wav_48k(48_000));
            let seg0_hits = Arc::new(AtomicUsize::new(0));
            let seg1_hits = Arc::new(AtomicUsize::new(0));
            let cancel = CancellationToken::new();

            let cancel_srv = cancel.clone();
            let s0 = Arc::clone(&seg0_wav);
            let s1 = Arc::clone(&seg1_wav);
            let s2 = Arc::clone(&seg2_wav);
            let s0_hits_c = Arc::clone(&seg0_hits);
            let s1_hits_c = Arc::clone(&seg1_hits);

            tokio::spawn(async move {
                loop {
                    let accepted = tokio::select! {
                        _ = cancel_srv.cancelled() => break,
                        res = listener.accept() => res,
                    };
                    let Ok((mut sock, _)) = accepted else {
                        break;
                    };
                    let s0 = Arc::clone(&s0);
                    let s1 = Arc::clone(&s1);
                    let s2 = Arc::clone(&s2);
                    let s0_hits_c = Arc::clone(&s0_hits_c);
                    let s1_hits_c = Arc::clone(&s1_hits_c);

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

                            if path.starts_with("/api/hls") {
                                let body = format!(r#"{{"url":"http://{addr}/playlist.m3u8"}}"#);
                                let resp = format!(
                                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
                                    body.len(),
                                    body
                                );
                                let _ = sock.write_all(resp.as_bytes()).await;
                            } else if path == "/playlist.m3u8" {
                                let m3u8 = format!(
                                    "#EXTM3U\n#EXTINF:1.0,\nhttp://{addr}/seg0.wav\n#EXTINF:1.0,\nhttp://{addr}/seg1.wav\n#EXTINF:1.0,\nhttp://{addr}/seg2.wav\n#EXT-X-ENDLIST\n"
                                );
                                let resp = format!(
                                    "HTTP/1.1 200 OK\r\nContent-Type: application/vnd.apple.mpegurl\r\nContent-Length: {}\r\n\r\n{}",
                                    m3u8.len(),
                                    m3u8
                                );
                                let _ = sock.write_all(resp.as_bytes()).await;
                            } else if let Some(body) = match path {
                                "/seg0.wav" => {
                                    s0_hits_c.fetch_add(1, Ordering::SeqCst);
                                    Some(&s0)
                                }
                                "/seg1.wav" => {
                                    s1_hits_c.fetch_add(1, Ordering::SeqCst);
                                    Some(&s1)
                                }
                                "/seg2.wav" => Some(&s2),
                                _ => None,
                            } {
                                let hdr = format!(
                                    "HTTP/1.1 200 OK\r\nContent-Type: audio/wav\r\nContent-Length: {}\r\n\r\n",
                                    body.len()
                                );
                                let _ = sock.write_all(hdr.as_bytes()).await;
                                let _ = sock.write_all(body).await;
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
            let sc = ScClient::new(db).expect("sc client");
            let track = Track {
                id: 888,
                title: "HLS Backward Cache".into(),
                artist: "Bông".into(),
                duration_ms: 15_000,
                artwork_url: None,
                waveform_url: None,
                permalink_url: "https://soundcloud.com/bong/hls-back".into(),
                transcodings: vec![Transcoding {
                    url: format!("http://{addr}/api/hls"),
                    protocol: StreamProtocol::Hls,
                    mime_type: "audio/wav".into(),
                    quality: "sq".into(),
                    preset: None,
                    snipped: false,
                }],
            };

            let handle = tokio::runtime::Handle::current();
            let c1 = CancellationToken::new();
            let (session, _dec1) = start_track_decoder_with_fallback(
                sc.clone(),
                &handle,
                &track,
                1,
                0,
                48_000,
                None,
                c1.clone(),
            )
            .await
            .expect("initial HLS start");

            // Give the background feeder a moment to cache seg0 and seg1 into HlsSegmentCache.
            tokio::time::sleep(Duration::from_millis(80)).await;
            let hits_before_back_seek = seg0_hits.load(Ordering::SeqCst);
            assert!(hits_before_back_seek >= 1);
            assert!(
                session
                    .segment_cache
                    .lock()
                    .expect("cache lock")
                    .get(0)
                    .is_some(),
                "seg0 must be cached in 3 MB LRU HlsSegmentCache"
            );

            // Backward seek into seg0 (500ms) -> 0 redundant network fetches!
            let c2 = CancellationToken::new();
            let (_session2, dec2) = start_track_decoder_with_fallback(
                sc,
                &handle,
                &track,
                2,
                500,
                48_000,
                Some(session),
                c2.clone(),
            )
            .await
            .expect("backward HLS seek from RAM cache");
            assert!(dec2.pcm_rx.occupied_len() >= 2);
            assert_eq!(
                seg0_hits.load(Ordering::SeqCst),
                hits_before_back_seek,
                "backward seek into cached segment 0 must perform 0 redundant HTTP requests"
            );
            c1.cancel();
            c2.cancel();
            cancel.cancel();
        });
    }

    fn make_ts_packet(pid: u16, pusi: bool, cc: u8, payload: &[u8]) -> [u8; 188] {
        let mut pkt = [0xFFu8; 188];
        pkt[0] = 0x47;
        pkt[1] = (if pusi { 0x40 } else { 0x00 }) | ((pid >> 8) as u8 & 0x1F);
        pkt[2] = (pid & 0xFF) as u8;
        let max_payload = 184;
        if payload.len() >= max_payload {
            pkt[3] = 0x10 | (cc & 0x0F);
            pkt[4..188].copy_from_slice(&payload[..max_payload]);
        } else {
            let af_total = max_payload - payload.len();
            if af_total == 1 {
                pkt[3] = 0x30 | (cc & 0x0F);
                pkt[4] = 0; // 1 byte adaptation field length = 0
                pkt[5..5 + payload.len()].copy_from_slice(payload);
            } else {
                pkt[3] = 0x30 | (cc & 0x0F);
                pkt[4] = (af_total - 1) as u8;
                pkt[5] = 0x00;
                let pstart = 4 + af_total;
                pkt[pstart..pstart + payload.len()].copy_from_slice(payload);
            }
        }
        pkt
    }

    fn make_adts_aac_frame(payload_bytes: usize, sample_rate_idx: u8) -> Vec<u8> {
        let total_len = 7 + payload_bytes;
        let mut out = vec![0xA5u8; total_len];
        out[0] = 0xFF;
        out[1] = 0xF1; // MPEG-4 ADTS, no CRC
        out[2] = (1 << 6) | ((sample_rate_idx & 0x0F) << 2);
        out[3] = (2 << 6) | (((total_len >> 11) & 0x03) as u8);
        out[4] = ((total_len >> 3) & 0xFF) as u8;
        out[5] = (((total_len & 0x07) << 5) | 0x1F) as u8;
        out[6] = 0xFC;
        out
    }

    fn mp4_box(box_type: &[u8; 4], payload: &[u8]) -> Vec<u8> {
        let len = (8 + payload.len()) as u32;
        let mut out = Vec::with_capacity(len as usize);
        out.extend_from_slice(&len.to_be_bytes());
        out.extend_from_slice(box_type);
        out.extend_from_slice(payload);
        out
    }

    fn mp4_fullbox(box_type: &[u8; 4], version: u8, flags: u32, payload: &[u8]) -> Vec<u8> {
        let mut inner = Vec::with_capacity(4 + payload.len());
        inner.push(version);
        inner.push(((flags >> 16) & 0xFF) as u8);
        inner.push(((flags >> 8) & 0xFF) as u8);
        inner.push((flags & 0xFF) as u8);
        inner.extend_from_slice(payload);
        mp4_box(box_type, &inner)
    }

    #[test]
    fn skip_id3_and_mpeg_ts_demux_extract_clean_audio_and_reject_truncated_adts() {
        // 1. skip_id3 strips stacked ID3v2 tags (including footer flag) without touching payload.
        let mut tag1 = vec![b'I', b'D', b'3', 4, 0, 0x10, 0, 0, 0, 3];
        tag1.extend_from_slice(b"abc");
        tag1.extend_from_slice(b"3DI4000000"); // 10-byte footer
        let mut tagged = tag1.clone();
        tagged.extend_from_slice(b"PAYLOAD");
        assert_eq!(skip_id3(&tagged), b"PAYLOAD");
        assert_eq!(skip_id3(b"RAW"), b"RAW");

        // 2. Build PAT (PID 0 -> PMT PID 0x100) + PMT (0x100 -> ADTS AAC PID 0x101) + PES audio.
        let pat_sec = [
            0x00, 0x00, 0xB0, 0x0D, 0x00, 0x01, 0xC1, 0x00, 0x00, // PAT hdr
            0x00, 0x01, 0xE1, 0x00, // prog 1 -> PMT 0x0100
            0x00, 0x00, 0x00, 0x00, // CRC placeholder
        ];
        let pmt_sec = [
            0x00, 0x02, 0xB0, 0x12, 0x00, 0x01, 0xC1, 0x00, 0x00, 0xE1, 0x01, 0xF0, 0x00,
            0x0F, 0xE1, 0x01, 0xF0, 0x00, // stream_type 0x0F ADTS AAC on PID 0x0101
            0x00, 0x00, 0x00, 0x00,
        ];
        let adts1 = make_adts_aac_frame(200, 4); // 207 bytes -> spans 2 TS packets!
        let adts2 = make_adts_aac_frame(40, 4);
        let mut expected_audio = Vec::new();
        expected_audio.extend_from_slice(&adts1);
        expected_audio.extend_from_slice(&adts2);

        let mut pes = vec![0x00, 0x00, 0x01, 0xC0, 0x00, 0x00, 0x80, 0x00, 0x00];
        pes.extend_from_slice(&expected_audio);

        let mut ts = Vec::new();
        ts.extend_from_slice(&make_ts_packet(0x0000, true, 0, &pat_sec));
        ts.extend_from_slice(&make_ts_packet(0x0100, true, 0, &pmt_sec));
        let mut cc = 0u8;
        let first_chunk = 184.min(pes.len());
        ts.extend_from_slice(&make_ts_packet(0x0101, true, cc, &pes[..first_chunk]));
        cc += 1;
        for rem in pes[first_chunk..].chunks(184) {
            ts.extend_from_slice(&make_ts_packet(0x0101, false, cc, rem));
            cc += 1;
        }

        let unpacked = unpack_mpeg_ts_audio(&ts).expect("valid TS demux");
        assert_eq!(unpacked, expected_audio);

        // Truncating the final TS packet leaves a broken ADTS frame which must fail cleanly.
        assert!(unpack_mpeg_ts_audio(&ts[..ts.len() - 188]).is_err());
    }

    #[test]
    fn fmp4_hls_base_data_offset_patch_streams_through_symphonia_without_backward_seeks() {
        use symphonia::core::codecs::audio::well_known::CODEC_ID_AAC;
        let ftyp = mp4_box(b"ftyp", b"isom\x00\x00\x02\x00isomiso6");

        let mut mvhd_payload = vec![0u8; 96];
        mvhd_payload[8..12].copy_from_slice(&44_100u32.to_be_bytes());
        let mvhd = mp4_fullbox(b"mvhd", 0, 0, &mvhd_payload);

        let mut tkhd_payload = vec![0u8; 80];
        tkhd_payload[8..12].copy_from_slice(&1u32.to_be_bytes());
        let tkhd = mp4_fullbox(b"tkhd", 0, 3, &tkhd_payload);

        let mut mdhd_payload = vec![0u8; 20];
        mdhd_payload[8..12].copy_from_slice(&44_100u32.to_be_bytes());
        let mdhd = mp4_fullbox(b"mdhd", 0, 0, &mdhd_payload);
        let hdlr = mp4_fullbox(b"hdlr", 0, 0, b"\x00\x00\x00\x00soun\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00SoundHandler\x00");

        let esds_payload = [
            0x03, 0x19, 0x00, 0x01, 0x00,
            0x04, 0x11, 0x40, 0x15, 0x00, 0x00, 0x00, 0x00, 0x02, 0x71, 0x00, 0x00, 0x02, 0x71, 0x00,
            0x05, 0x02, 0x12, 0x10,
            0x06, 0x01, 0x02,
        ];
        let esds = mp4_fullbox(b"esds", 0, 0, &esds_payload);
        let mut mp4a_payload = vec![0u8; 28];
        mp4a_payload[6..8].copy_from_slice(&1u16.to_be_bytes());
        mp4a_payload[16..18].copy_from_slice(&2u16.to_be_bytes());
        mp4a_payload[18..20].copy_from_slice(&16u16.to_be_bytes());
        mp4a_payload[24..28].copy_from_slice(&(44_100u32 << 16).to_be_bytes());
        mp4a_payload.extend_from_slice(&esds);
        let mp4a = mp4_box(b"mp4a", &mp4a_payload);
        let mut stsd_payload = vec![0u8; 4];
        stsd_payload[0..4].copy_from_slice(&1u32.to_be_bytes());
        stsd_payload.extend_from_slice(&mp4a);
        let stsd = mp4_fullbox(b"stsd", 0, 0, &stsd_payload);
        let stts = mp4_fullbox(b"stts", 0, 0, &0u32.to_be_bytes());
        let stsc = mp4_fullbox(b"stsc", 0, 0, &0u32.to_be_bytes());
        let stsz = mp4_fullbox(b"stsz", 0, 0, &[0u8; 8]);
        let stco = mp4_fullbox(b"stco", 0, 0, &0u32.to_be_bytes());
        let mut stbl_inner = Vec::new();
        for b in [&stsd, &stts, &stsc, &stsz, &stco] {
            stbl_inner.extend_from_slice(b);
        }
        let stbl = mp4_box(b"stbl", &stbl_inner);
        let smhd = mp4_fullbox(b"smhd", 0, 0, &[0u8; 4]);
        let dref = mp4_fullbox(b"dref", 0, 0, &[0, 0, 0, 1, 0, 0, 0, 12, b'u', b'r', b'l', b' ', 0, 0, 0, 1]);
        let dinf = mp4_box(b"dinf", &dref);
        let mut minf_inner = smhd;
        minf_inner.extend_from_slice(&dinf);
        minf_inner.extend_from_slice(&stbl);
        let minf = mp4_box(b"minf", &minf_inner);
        let mut mdia_inner = mdhd;
        mdia_inner.extend_from_slice(&hdlr);
        mdia_inner.extend_from_slice(&minf);
        let mdia = mp4_box(b"mdia", &mdia_inner);
        let mut trak_inner = tkhd;
        trak_inner.extend_from_slice(&mdia);
        let trak = mp4_box(b"trak", &trak_inner);

        let mut trex_payload = Vec::new();
        trex_payload.extend_from_slice(&1u32.to_be_bytes());
        trex_payload.extend_from_slice(&1u32.to_be_bytes());
        trex_payload.extend_from_slice(&1024u32.to_be_bytes());
        trex_payload.extend_from_slice(&0u32.to_be_bytes());
        trex_payload.extend_from_slice(&0u32.to_be_bytes());
        let trex = mp4_fullbox(b"trex", 0, 0, &trex_payload);
        let mvex = mp4_box(b"mvex", &trex);

        let mut moov_inner = mvhd;
        moov_inner.extend_from_slice(&trak);
        moov_inner.extend_from_slice(&mvex);
        let moov = mp4_box(b"moov", &moov_inner);

        let mut init = ftyp;
        init.extend_from_slice(&moov);

        let make_seg = |seq: u32, stale_bdo: u64, sample_byte: u8| -> Vec<u8> {
            let mfhd = mp4_fullbox(b"mfhd", 0, 0, &seq.to_be_bytes());
            let mut tfhd_p = Vec::new();
            tfhd_p.extend_from_slice(&1u32.to_be_bytes());
            tfhd_p.extend_from_slice(&stale_bdo.to_be_bytes());
            let tfhd = mp4_fullbox(b"tfhd", 0, 0x000001, &tfhd_p);

            let sample_payload = vec![sample_byte; 16];
            let build_moof = |data_off: i32| {
                let mut trun_p = Vec::new();
                trun_p.extend_from_slice(&1u32.to_be_bytes());
                trun_p.extend_from_slice(&data_off.to_be_bytes());
                trun_p.extend_from_slice(&(sample_payload.len() as u32).to_be_bytes());
                let trun = mp4_fullbox(b"trun", 0, 0x000201, &trun_p);
                let mut traf_p = tfhd.clone();
                traf_p.extend_from_slice(&trun);
                let traf = mp4_box(b"traf", &traf_p);
                let mut moof_p = mfhd.clone();
                moof_p.extend_from_slice(&traf);
                mp4_box(b"moof", &moof_p)
            };
            let moof_sz = build_moof(0).len();
            let moof = build_moof((moof_sz + 8) as i32);
            let mdat = mp4_box(b"mdat", &sample_payload);
            let mut seg = moof;
            seg.extend_from_slice(&mdat);
            seg
        };

        let mut seg1 = make_seg(1, 0, 0x11);
        let mut seg2 = make_seg(2, 999_999, 0x22);
        let mut stream_off = init.len() as u64;
        patch_fmp4_segment_base_offsets(&mut seg1, stream_off);
        stream_off += seg1.len() as u64;
        patch_fmp4_segment_base_offsets(&mut seg2, stream_off);

        let mut combined = init;
        combined.extend_from_slice(&seg1);
        combined.extend_from_slice(&seg2);

        let cancel = CancellationToken::new();
        let shared = Arc::new(SharedByteBuffer::new(
            combined.len() + 1024,
            None,
            cancel,
        ));
        {
            let mut g = shared.state.lock().unwrap();
            g.buf.extend(combined);
            g.eof = true;
        }

        let mss = MediaSourceStream::new(Box::new(StreamingByteSource::new(shared)), Default::default());
        let mut hint = Hint::new();
        hint.with_extension("m4a");
        let mut fmt = FORMAT_PROBE
            .probe(&hint, mss, FormatOptions::default(), MetadataOptions::default())
            .expect("probe fMP4 stream");
        let track = fmt.default_track(TrackType::Audio).expect("audio track");
        assert_eq!(track.codec_params.as_ref().unwrap().audio().unwrap().codec, CODEC_ID_AAC);
        let pkt1 = fmt.next_packet().expect("pkt1 ok").expect("pkt1");
        let pkt2 = fmt.next_packet().expect("pkt2 ok").expect("pkt2");
        assert_eq!(&*pkt1.data, &[0x11u8; 16]);
        assert_eq!(&*pkt2.data, &[0x22u8; 16]);
        assert!(fmt.next_packet().expect("eof ok").is_none());
    }

    #[test]
    fn per_chunk_timeout_aborts_stalled_segment_and_rejects_low_rate_aac_when_fallback_exists() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("tokio rt");

        rt.block_on(async {
            let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
            let addr = listener.local_addr().expect("addr");
            let srv_cancel = CancellationToken::new();
            let srv_cancel_c = srv_cancel.clone();

            tokio::spawn(async move {
                loop {
                    let accepted = tokio::select! {
                        _ = srv_cancel_c.cancelled() => break,
                        res = listener.accept() => res,
                    };
                    let Ok((mut sock, _)) = accepted else {
                        break;
                    };
                    tokio::spawn(async move {
                        let mut buf = [0u8; 1024];
                        if let Ok(n) = sock.read(&mut buf).await {
                            if n > 0 {
                                let req = String::from_utf8_lossy(&buf[..n]);
                                let path = req
                                    .lines()
                                    .next()
                                    .and_then(|l| l.split_whitespace().nth(1))
                                    .unwrap_or("/");
                                if path == "/stalled" {
                                    let _ = sock
                                        .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 1000\r\n\r\nabcd")
                                        .await;
                                    tokio::time::sleep(Duration::from_secs(10)).await;
                                }
                            }
                        }
                    });
                }
            });

            let client = reqwest::Client::new();
            let cancel = CancellationToken::new();
            let t0 = std::time::Instant::now();
            let res = fetch_segment_bytes_with_timeout(
                &client,
                &format!("http://{addr}/stalled"),
                Duration::from_millis(120),
                &cancel,
            )
            .await;
            assert!(res.is_err(), "stalled chunk read must time out");
            assert!(t0.elapsed() < Duration::from_secs(2));
            srv_cancel.cancel();
        });

        let mut adts_24k = Vec::new();
        for _ in 0..8 {
            adts_24k.extend_from_slice(&make_adts_aac_frame(64, 6));
        }
        let shared = Arc::new(SharedByteBuffer::new(
            MAX_COMPRESSED_BUFFER_BYTES,
            Some(adts_24k.len() as u64),
            CancellationToken::new(),
        ));
        {
            let mut g = shared.state.lock().unwrap();
            g.buf.extend(&adts_24k);
            g.eof = true;
        }
        let rb = HeapRb::<f32>::new(PCM_RINGBUF_SAMPLES);
        let (pcm_tx, _pcm_rx) = rb.split();
        let has_audio = AtomicBool::new(false);
        let (init_tx, _init_rx) = oneshot::channel();
        let init_signal: InitSignal = Arc::new(Mutex::new(Some(init_tx)));
        let res = decode_stream_loop(
            StreamingByteSource::new(shared),
            "audio/aac",
            StreamProtocol::Hls,
            48_000,
            0,
            false,
            false,
            true,
            pcm_tx,
            &has_audio,
            &init_signal,
            &CancellationToken::new(),
        );
        assert!(
            res.is_err_and(|e| e.contains("HE-AAC SBR-stripped")),
            "24 kHz AAC must fail over when reject_low_rate_aac is true"
        );
    }

    #[test]
    fn transcoding_url_resolution_fallback_and_cancellation() {
        use crate::db::Db;
        use crate::models::Transcoding;
        use std::sync::atomic::AtomicUsize;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("tokio rt");

        rt.block_on(async {
            let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
            let addr = listener.local_addr().expect("addr");
            let wav = Arc::new(make_minimal_stereo_wav_48k(2_400));
            let hits_cand2 = Arc::new(AtomicUsize::new(0));
            let srv_cancel = CancellationToken::new();

            let srv_cancel_c = srv_cancel.clone();
            let wav_c = Arc::clone(&wav);
            let hits_cand2_c = Arc::clone(&hits_cand2);
            tokio::spawn(async move {
                loop {
                    let accepted = tokio::select! {
                        _ = srv_cancel_c.cancelled() => break,
                        res = listener.accept() => res,
                    };
                    let Ok((mut sock, _)) = accepted else { break };
                    let wav_c = Arc::clone(&wav_c);
                    let hits_cand2_c = Arc::clone(&hits_cand2_c);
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
                            if path.starts_with("/api/none_160") {
                                let _ = sock
                                    .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n")
                                    .await;
                            } else if path.starts_with("/api/err_160") {
                                let body = b"upstream error";
                                let hdr = format!(
                                    "HTTP/1.1 500 Internal Server Error\r\nContent-Length: {}\r\n\r\n",
                                    body.len()
                                );
                                let _ = sock.write_all(hdr.as_bytes()).await;
                                let _ = sock.write_all(body).await;
                            } else if path.starts_with("/api/slow_160") {
                                tokio::time::sleep(Duration::from_secs(5)).await;
                                break;
                            } else if path.starts_with("/api/ok_96") {
                                hits_cand2_c.fetch_add(1, Ordering::AcqRel);
                                let body = format!(r#"{{"url":"http://{addr}/media/ok.wav"}}"#);
                                let resp = format!(
                                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
                                    body.len(),
                                    body
                                );
                                let _ = sock.write_all(resp.as_bytes()).await;
                            } else if path.starts_with("/media/ok.wav") {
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
            let sc = ScClient::new(db).expect("sc");

            let make_track = |cand1_path: &str, include_cand2: bool| {
                let mut transcodings = vec![Transcoding {
                    url: format!("http://{addr}{cand1_path}"),
                    protocol: StreamProtocol::Hls,
                    mime_type: r#"audio/mp4; codecs="mp4a.40.2""#.into(),
                    quality: "hq".into(),
                    snipped: false,
                    preset: Some("aac_160k".into()),
                }];
                if include_cand2 {
                    transcodings.push(Transcoding {
                        url: format!("http://{addr}/api/ok_96"),
                        protocol: StreamProtocol::Progressive,
                        mime_type: "audio/wav".into(),
                        quality: "sq".into(),
                        snipped: false,
                        preset: Some("aac_96k".into()),
                    });
                }
                Track {
                    id: 901,
                    title: "Fallback Check".into(),
                    artist: "Bông".into(),
                    duration_ms: 5_000,
                    artwork_url: None,
                    waveform_url: None,
                    permalink_url: "https://soundcloud.com/bong/fallback".into(),
                    transcodings,
                }
            };

            // 1. Candidate #1 returns Ok(None) (HTTP 404) -> falls back to candidate #2 (aac_96k).
            let cancel1 = CancellationToken::new();
            let (sess1, _dec1) = start_track_decoder_with_options(
                sc.clone(),
                &tokio::runtime::Handle::current(),
                &make_track("/api/none_160", true),
                1,
                0,
                48_000,
                None,
                PREFETCH_COMPRESSED_BUFFER_BYTES,
                false,
                false,
                None,
                cancel1.clone(),
            )
            .await
            .expect("404 on candidate #1 should fall back to candidate #2");
            assert_eq!(sess1.stream_info.preset.as_deref(), Some("aac_96k"));
            cancel1.cancel();

            // 2. Candidate #1 returns Err(ApiStatus(500)) -> falls back to candidate #2 (aac_96k).
            let cancel2 = CancellationToken::new();
            let (sess2, _dec2) = start_track_decoder_with_options(
                sc.clone(),
                &tokio::runtime::Handle::current(),
                &make_track("/api/err_160", true),
                2,
                0,
                48_000,
                None,
                PREFETCH_COMPRESSED_BUFFER_BYTES,
                false,
                false,
                None,
                cancel2.clone(),
            )
            .await
            .expect("500 on candidate #1 should fall back to candidate #2");
            assert_eq!(sess2.stream_info.preset.as_deref(), Some("aac_96k"));
            cancel2.cancel();

            // 3. No fallback candidate -> error includes candidate #1 preset diagnostic.
            let err_only = start_track_decoder_with_options(
                sc.clone(),
                &tokio::runtime::Handle::current(),
                &make_track("/api/none_160", false),
                3,
                0,
                48_000,
                None,
                PREFETCH_COMPRESSED_BUFFER_BYTES,
                false,
                false,
                None,
                CancellationToken::new(),
            )
            .await
            .err()
            .expect("must fail when only candidate is unavailable");
            assert!(
                err_only.contains("aac_160k") && err_only.contains("#1"),
                "expected candidate #1 preset in error, got: {err_only}"
            );

            // 4. Cancellation aborts immediately without touching candidate #2.
            let hits_before = hits_cand2.load(Ordering::Acquire);
            let cancel_pre = CancellationToken::new();
            cancel_pre.cancel();
            let pre_err = start_track_decoder_with_options(
                sc.clone(),
                &tokio::runtime::Handle::current(),
                &make_track("/api/none_160", true),
                4,
                0,
                48_000,
                None,
                PREFETCH_COMPRESSED_BUFFER_BYTES,
                false,
                false,
                None,
                cancel_pre,
            )
            .await
            .err()
            .expect("pre-cancelled must fail");
            assert_eq!(pre_err, "cancelled");

            let cancel_mid = CancellationToken::new();
            let cancel_mid_bg = cancel_mid.clone();
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(60)).await;
                cancel_mid_bg.cancel();
            });
            let mid_err = start_track_decoder_with_options(
                sc,
                &tokio::runtime::Handle::current(),
                &make_track("/api/slow_160", true),
                5,
                0,
                48_000,
                None,
                PREFETCH_COMPRESSED_BUFFER_BYTES,
                false,
                false,
                None,
                cancel_mid,
            )
            .await
            .err()
            .expect("mid-flight cancel must abort");
            assert_eq!(mid_err, "cancelled");
            assert_eq!(
                hits_cand2.load(Ordering::Acquire),
                hits_before,
                "cancelled resolution must not fall through to candidate #2"
            );

            srv_cancel.cancel();
        });
    }

    #[test]
    fn decode_stream_loop_ready_thresholds_cold_vs_seek_vs_prefetch() {
        use std::time::Instant;

        assert_eq!(decode_ready_samples(48_000, false, false), 8_640 * 2);
        assert_eq!(decode_ready_samples(48_000, true, false), 1_680 * 2);
        assert_eq!(decode_ready_samples(48_000, false, true), 2_880 * 2);
        assert_eq!(decode_ready_samples(48_000, true, true), 1_680 * 2);

        // 300 ms 48 kHz stereo 16-bit WAV: 44-byte header + 4 bytes/frame.
        let wav = make_minimal_stereo_wav_48k(14_400);
        let partial_120ms_bytes = 44 + (48_000 * 120 / 1000) * 4;
        let full_240ms_bytes = 44 + (48_000 * 240 / 1000) * 4;

        let spawn_case = |is_seek: bool, is_prefetch: bool, initial_len: usize, initial_eof: bool| {
            let cancel = CancellationToken::new();
            let shared = Arc::new(SharedByteBuffer::new(
                MAX_COMPRESSED_BUFFER_BYTES,
                Some(wav.len() as u64),
                cancel.clone(),
            ));
            {
                let mut g = shared.state.lock().unwrap();
                g.buf.extend(&wav[..initial_len]);
                g.eof = initial_eof;
            }
            let rb = HeapRb::<f32>::new(PCM_RINGBUF_SAMPLES);
            let (pcm_tx, pcm_rx) = rb.split();
            let has_audio = Arc::new(AtomicBool::new(false));
            let (init_tx, init_rx) = oneshot::channel();
            let init_signal: InitSignal = Arc::new(Mutex::new(Some(init_tx)));
            let shared_c = Arc::clone(&shared);
            let has_audio_c = Arc::clone(&has_audio);
            let cancel_c = cancel.clone();
            let handle = std::thread::spawn(move || {
                decode_stream_loop(
                    StreamingByteSource::new(shared_c),
                    "audio/wav",
                    StreamProtocol::Progressive,
                    48_000,
                    0,
                    is_seek,
                    is_prefetch,
                    false,
                    pcm_tx,
                    &has_audio_c,
                    &init_signal,
                    &cancel_c,
                )
            });
            (shared, pcm_rx, has_audio, init_rx, cancel, handle)
        };

        // 1. Seek (35 ms) and prefetch (60 ms) resolve ready with only 120 ms buffered (no EOF).
        for (is_seek, is_prefetch, label) in [(true, false, "seek"), (false, true, "prefetch")] {
            let (_shared, _pcm_rx, _has_audio, mut init_rx, cancel, handle) =
                spawn_case(is_seek, is_prefetch, partial_120ms_bytes, false);
            let deadline = Instant::now() + Duration::from_secs(2);
            let ready = loop {
                if let Ok(res) = init_rx.try_recv() {
                    break res;
                }
                assert!(Instant::now() < deadline, "{label} timed out waiting for ready");
                std::thread::sleep(Duration::from_millis(2));
            };
            assert_eq!(ready, Ok(48_000), "{label} must resolve 48 kHz ready");
            cancel.cancel();
            let _ = handle.join();
        }

        // 2. Foreground cold load (180 ms) must wait at 120 ms, then resolve once >= 180 ms arrives.
        {
            let (shared, pcm_rx, has_audio, mut init_rx, cancel, handle) =
                spawn_case(false, false, partial_120ms_bytes, false);
            let deadline = Instant::now() + Duration::from_secs(2);
            while !has_audio.load(Ordering::Acquire) || pcm_rx.occupied_len() < 4_096 * 2 {
                assert!(Instant::now() < deadline, "decoder failed to produce partial PCM");
                std::thread::sleep(Duration::from_millis(2));
            }
            // Give decoder a brief beat to drain the entire 120 ms slice.
            std::thread::sleep(Duration::from_millis(15));
            assert!(
                init_rx.try_recv().is_err(),
                "foreground cold load must NOT signal ready before 180 ms is buffered (occupied={})",
                pcm_rx.occupied_len()
            );

            {
                let mut g = shared.state.lock().unwrap();
                g.buf.extend(&wav[partial_120ms_bytes..full_240ms_bytes]);
                shared.read_cv.notify_all();
            }
            let ready_deadline = Instant::now() + Duration::from_secs(2);
            let ready = loop {
                if let Ok(res) = init_rx.try_recv() {
                    break res;
                }
                assert!(
                    Instant::now() < ready_deadline,
                    "cold load timed out after pushing 240 ms"
                );
                std::thread::sleep(Duration::from_millis(2));
            };
            assert_eq!(ready, Ok(48_000));
            assert!(
                pcm_rx.occupied_len() >= 8_640 * 2,
                "cold load must buffer >= 180 ms (17,280 samples), got {}",
                pcm_rx.occupied_len()
            );
            cancel.cancel();
            let _ = handle.join();
        }

        // 3. Ultra-short clip (< 180 ms) signals ready immediately on EOF without stalling.
        {
            let short_wav = make_minimal_stereo_wav_48k(960); // 20 ms
            let cancel = CancellationToken::new();
            let shared = Arc::new(SharedByteBuffer::new(
                MAX_COMPRESSED_BUFFER_BYTES,
                Some(short_wav.len() as u64),
                cancel.clone(),
            ));
            {
                let mut g = shared.state.lock().unwrap();
                g.buf.extend(&short_wav);
                g.eof = true;
            }
            let rb = HeapRb::<f32>::new(PCM_RINGBUF_SAMPLES);
            let (pcm_tx, _pcm_rx) = rb.split();
            let has_audio = AtomicBool::new(false);
            let (init_tx, mut init_rx) = oneshot::channel();
            let init_signal: InitSignal = Arc::new(Mutex::new(Some(init_tx)));
            let res = decode_stream_loop(
                StreamingByteSource::new(shared),
                "audio/wav",
                StreamProtocol::Progressive,
                48_000,
                0,
                false,
                false,
                false,
                pcm_tx,
                &has_audio,
                &init_signal,
                &cancel,
            );
            assert!(res.is_ok());
            assert_eq!(init_rx.try_recv(), Ok(Ok(48_000)));
        }
    }
}
