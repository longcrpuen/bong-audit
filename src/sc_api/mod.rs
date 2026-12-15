pub mod client_id;
pub mod stream;

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use reqwest::StatusCode;
use serde::Deserialize;
use tokio::sync::{Mutex, RwLock};
use tokio_util::sync::CancellationToken;
use tracing::warn;

use crate::db::{Db, DbError};
use crate::models::{
    ArtistSummary, HlsSegment, PlaylistSummary, ResolvedResource, StreamInfo, StreamProtocol,
    Track, Transcoding, UnifiedSearchResults,
};

pub const CLIENT_ID_TTL_SECS: i64 = 86_400;
pub const AUTO_VIBE_RELATED_LIMIT: usize = 30;
pub const AUTO_VIBE_MIN_UPCOMING: usize = 15;
pub const AUTO_VIBE_MAX_UPCOMING: usize = 20;
pub const AUTO_VIBE_MAX_BACKFILL_HOPS: usize = 2;
pub const LONG_SET_THRESHOLD_MS: u64 = 15 * 60 * 1_000;
const TRACK_VIBE_CACHE_CAP: usize = 2048;

const STYLE_VIETMIX: u32 = 1 << 0;
const STYLE_VINAHOUSE: u32 = 1 << 1;
const STYLE_NONSTOP: u32 = 1 << 2;
const STYLE_MIXTAPE: u32 = 1 << 3;
const STYLE_REMIX: u32 = 1 << 4;
const STYLE_LOFI: u32 = 1 << 5;
const STYLE_RAP: u32 = 1 << 6;
const STYLE_BALLAD: u32 = 1 << 7;
const STYLE_TECHNO: u32 = 1 << 8;
const STYLE_HOUSE: u32 = 1 << 9;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TrackVibeMeta {
    pub genre: String,
    pub tag_list: String,
}

#[derive(Debug, Clone)]
struct CachedTrackSnapshot {
    track: Track,
    meta: TrackVibeMeta,
}

#[derive(Default)]
struct TrackVibeCache {
    by_id: HashMap<u64, CachedTrackSnapshot>,
    order: VecDeque<u64>,
}

fn vibe_cache() -> &'static std::sync::Mutex<TrackVibeCache> {
    static CACHE: OnceLock<std::sync::Mutex<TrackVibeCache>> = OnceLock::new();
    CACHE.get_or_init(|| std::sync::Mutex::new(TrackVibeCache::default()))
}

/// Records track metadata (and optional SoundCloud `genre`/`tag_list`) into the bounded
/// in-memory Vibe cache without clobbering richer API metadata already captured for `track.id`.
pub fn record_track_vibe_snapshot(
    track: &Track,
    genre: Option<&str>,
    tag_list: Option<&str>,
) {
    let Ok(mut cache) = vibe_cache().lock() else {
        return;
    };
    let clean_genre = genre.map(str::trim).filter(|s| !s.is_empty());
    let clean_tags = tag_list.map(str::trim).filter(|s| !s.is_empty());
    if let Some(entry) = cache.by_id.get_mut(&track.id) {
        if !track.title.is_empty() {
            entry.track.title = track.title.clone();
        }
        if !track.artist.is_empty() {
            entry.track.artist = track.artist.clone();
        }
        if track.duration_ms > 0 {
            entry.track.duration_ms = track.duration_ms;
        }
        if let Some(g) = clean_genre {
            entry.meta.genre = g.to_string();
        }
        if let Some(t) = clean_tags {
            entry.meta.tag_list = t.to_string();
        }
        return;
    }
    if cache.order.len() >= TRACK_VIBE_CACHE_CAP {
        if let Some(oldest) = cache.order.pop_front() {
            cache.by_id.remove(&oldest);
        }
    }
    cache.order.push_back(track.id);
    cache.by_id.insert(
        track.id,
        CachedTrackSnapshot {
            track: track.clone(),
            meta: TrackVibeMeta {
                genre: clean_genre.unwrap_or_default().to_string(),
                tag_list: clean_tags.unwrap_or_default().to_string(),
            },
        },
    );
}

pub fn track_vibe_meta(track_id: u64) -> Option<TrackVibeMeta> {
    let cache = vibe_cache().lock().ok()?;
    cache.by_id.get(&track_id).map(|e| e.meta.clone())
}

fn cached_track_snapshot(track_id: u64) -> Option<(Track, TrackVibeMeta)> {
    let cache = vibe_cache().lock().ok()?;
    cache
        .by_id
        .get(&track_id)
        .map(|e| (e.track.clone(), e.meta.clone()))
}

fn has_vietnamese_diacritics(s: &str) -> bool {
    s.chars().any(|c| {
        matches!(
            c,
            'đ' | 'Đ'
                | 'ă'
                | 'Ă'
                | 'ơ'
                | 'Ơ'
                | 'ư'
                | 'Ư'
                | '\u{0128}'
                | '\u{0129}'
                | '\u{0168}'
                | '\u{0169}'
                | '\u{1EA0}'..='\u{1EF9}'
        )
    })
}

fn fold_ascii_lower(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        let mapped = match c {
            'đ' | 'Đ' => 'd',
            'à'..='å' | 'À'..='Å' | 'ă' | 'Ă' | '\u{1EA0}'..='\u{1EB7}' => 'a',
            'è'..='ë' | 'È'..='Ë' | '\u{1EB8}'..='\u{1EC7}' => 'e',
            'ì'..='ï' | 'Ì'..='Ï' | '\u{0128}' | '\u{0129}' | '\u{1EC8}'..='\u{1ECB}' => 'i',
            'ò'..='ö' | 'Ò'..='Ö' | 'ơ' | 'Ơ' | '\u{1ECC}'..='\u{1EE3}' => 'o',
            'ù'..='ü' | 'Ù'..='Ü' | 'ư' | 'Ư' | '\u{0168}' | '\u{0169}' | '\u{1EE4}'..='\u{1EF1}' => 'u',
            'ý' | 'ÿ' | 'Ý' | 'Ÿ' | '\u{1EF2}'..='\u{1EF9}' => 'y',
            _ => c.to_ascii_lowercase(),
        };
        out.push(mapped);
    }
    out
}

fn contains_token(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() || haystack.len() < needle.len() {
        return false;
    }
    let bytes = haystack.as_bytes();
    let mut start = 0usize;
    while let Some(rel) = haystack[start..].find(needle) {
        let idx = start + rel;
        let left_ok = idx == 0 || !bytes[idx - 1].is_ascii_alphanumeric();
        let end = idx + needle.len();
        let right_ok = end == bytes.len() || !bytes[end].is_ascii_alphanumeric();
        if left_ok && right_ok {
            return true;
        }
        start = idx + 1;
    }
    false
}

fn contains_any_token(haystack: &str, tokens: &[&str]) -> bool {
    tokens.iter().any(|t| contains_token(haystack, t))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VibeProfile {
    pub duration_ms: u64,
    pub is_long_set: bool,
    pub is_vietnamese: bool,
    pub style_bits: u32,
    pub genre_norm: String,
    pub artist_norm: String,
}

impl VibeProfile {
    pub fn from_track(track: &Track, meta: Option<&TrackVibeMeta>) -> Self {
        let genre_raw = meta.map(|m| m.genre.as_str()).unwrap_or("");
        let tags_raw = meta.map(|m| m.tag_list.as_str()).unwrap_or("");
        let combined_raw = format!("{} {} {} {}", track.title, track.artist, genre_raw, tags_raw);
        let folded = fold_ascii_lower(&combined_raw);

        let mut style_bits = 0u32;
        if contains_any_token(&folded, &["vietmix", "viet mix", "vmix"]) {
            style_bits |= STYLE_VIETMIX;
        }
        if contains_any_token(
            &folded,
            &["vinahouse", "vina house", "vnh", "nhac san", "bay phong", "keo ke"],
        ) {
            style_bits |= STYLE_VINAHOUSE;
        }
        if contains_any_token(
            &folded,
            &["nonstop", "non stop", "nst", "nhac bay", "set nhac"],
        ) {
            style_bits |= STYLE_NONSTOP;
        }
        if contains_any_token(
            &folded,
            &["mixtape", "mix tape", "dj set", "live set", "megamix", "mashup"],
        ) {
            style_bits |= STYLE_MIXTAPE;
        }
        if contains_any_token(&folded, &["remix", "rmx", "bootleg", "vip"]) {
            style_bits |= STYLE_REMIX;
        }
        if contains_any_token(
            &folded,
            &["lofi", "lo-fi", "lo fi", "chillhop", "chill beats", "study beats", "ambient"],
        ) {
            style_bits |= STYLE_LOFI;
        }
        if contains_any_token(
            &folded,
            &["rap", "hiphop", "hip-hop", "hip hop", "trap", "drill", "boom bap", "rnb"],
        ) {
            style_bits |= STYLE_RAP;
        }
        if contains_any_token(
            &folded,
            &["ballad", "acoustic", "indie", "piano", "vpop", "v-pop", "bolero"],
        ) {
            style_bits |= STYLE_BALLAD;
        }
        if contains_any_token(
            &folded,
            &["techno", "melodic techno", "hard techno", "minimal techno"],
        ) {
            style_bits |= STYLE_TECHNO;
        }
        if contains_any_token(
            &folded,
            &[
                "house",
                "deep house",
                "tech house",
                "progressive house",
                "afro house",
                "trance",
                "edm",
                "electro",
            ],
        ) {
            style_bits |= STYLE_HOUSE;
        }

        let is_vietnamese = has_vietnamese_diacritics(&combined_raw)
            || contains_any_token(
                &folded,
                &[
                    "vietmix",
                    "viet mix",
                    "vinahouse",
                    "vina house",
                    "vpop",
                    "v-pop",
                    "nhac bay",
                    "nhac tre",
                    "nhac san",
                    "nhac hoa",
                    "nhac remix",
                    "bolero",
                    "bay phong",
                    "keo ke",
                    "cuc cang",
                    "cuc chay",
                    "nonstop viet",
                    "remix viet",
                    "viet nam",
                    "vietnam",
                ],
            );

        Self {
            duration_ms: track.duration_ms,
            is_long_set: track.duration_ms >= LONG_SET_THRESHOLD_MS,
            is_vietnamese,
            style_bits,
            genre_norm: fold_ascii_lower(genre_raw).trim().to_string(),
            artist_norm: fold_ascii_lower(&track.artist).trim().to_string(),
        }
    }
}

fn pair_vibe_score(seed: &VibeProfile, cand: &VibeProfile) -> f32 {
    let mut score = 0.0_f32;

    if seed.duration_ms > 0 && cand.duration_ms > 0 {
        if seed.is_long_set == cand.is_long_set {
            let max_d = seed.duration_ms.max(cand.duration_ms) as f32;
            let min_d = seed.duration_ms.min(cand.duration_ms).max(1) as f32;
            let ratio = max_d / min_d;
            if seed.is_long_set {
                score += 30.0 + if ratio <= 2.0 { 8.0 } else { 3.0 };
            } else {
                score += 20.0 + if ratio <= 2.0 { 6.0 } else { 0.0 };
                if (seed.duration_ms < 90_000 && cand.duration_ms >= 150_000)
                    || (cand.duration_ms < 90_000 && seed.duration_ms >= 150_000)
                {
                    score -= 8.0;
                }
            }
        } else {
            let max_d = seed.duration_ms.max(cand.duration_ms);
            let min_d = seed.duration_ms.min(cand.duration_ms);
            let severe = max_d >= 30 * 60 * 1_000 && min_d < 8 * 60 * 1_000;
            score -= if severe { 65.0 } else { 45.0 };
        }
    }

    let cand_electronic_intl = (cand.style_bits & (STYLE_TECHNO | STYLE_HOUSE)) != 0
        && (cand.style_bits & (STYLE_VIETMIX | STYLE_VINAHOUSE)) == 0;
    if seed.is_vietnamese && cand.is_vietnamese {
        score += 22.0;
    } else if seed.is_vietnamese && !cand.is_vietnamese {
        score -= if cand_electronic_intl { 28.0 } else { 14.0 };
    } else if !seed.is_vietnamese && cand.is_vietnamese {
        score -= 12.0;
    }

    let shared_bits = (seed.style_bits & cand.style_bits).count_ones();
    score += (shared_bits as f32 * 16.0).min(40.0);

    if !seed.genre_norm.is_empty() && seed.genre_norm == cand.genre_norm {
        score += 10.0;
    }
    if !seed.artist_norm.is_empty() && seed.artist_norm == cand.artist_norm {
        score += 8.0;
    }

    let viet_club_bits = STYLE_VIETMIX | STYLE_VINAHOUSE | STYLE_NONSTOP;
    let chill_bits = STYLE_LOFI | STYLE_BALLAD;
    let club_intl_bits = STYLE_TECHNO | STYLE_HOUSE;

    if ((seed.style_bits & viet_club_bits) != 0
        && (cand.style_bits & viet_club_bits) == 0
        && (cand.style_bits & (club_intl_bits | chill_bits)) != 0)
        || ((seed.style_bits & chill_bits) != 0
            && (cand.style_bits & chill_bits) == 0
            && (cand.style_bits & (STYLE_VINAHOUSE | STYLE_NONSTOP | STYLE_TECHNO)) != 0)
    {
        score -= 25.0;
    } else if (seed.style_bits & club_intl_bits) != 0
        && (seed.style_bits & STYLE_VINAHOUSE) == 0
        && (cand.style_bits & club_intl_bits) == 0
        && (cand.style_bits & (STYLE_BALLAD | STYLE_LOFI | STYLE_VINAHOUSE)) != 0
    {
        score -= 20.0;
    } else if seed.style_bits != 0 && cand.style_bits != 0 && shared_bits == 0 {
        score -= 12.0;
    }

    score
}

/// Computes deterministic Vibe-Affinity score for `candidate` against up to 3 active seed profiles.
pub fn score_vibe_candidate(
    seed_profiles: &[VibeProfile],
    candidate: &Track,
    candidate_meta: Option<&TrackVibeMeta>,
) -> f32 {
    if seed_profiles.is_empty() {
        return 0.0;
    }
    const SEED_WEIGHTS: [f32; 3] = [1.0, 0.65, 0.40];
    let cand = VibeProfile::from_track(candidate, candidate_meta);
    let mut weighted_sum = 0.0_f32;
    let mut weight_total = 0.0_f32;
    for (seed, &w) in seed_profiles.iter().take(3).zip(&SEED_WEIGHTS) {
        weighted_sum += pair_vibe_score(seed, &cand) * w;
        weight_total += w;
    }
    if weight_total > 0.0 {
        weighted_sum / weight_total
    } else {
        0.0
    }
}

/// Re-ranks candidate tracks by descending Vibe-Affinity while preserving API order on ties.
pub fn rank_vibe_candidates(seed_profiles: &[VibeProfile], candidates: Vec<Track>) -> Vec<Track> {
    if seed_profiles.is_empty() || candidates.len() <= 1 {
        return candidates;
    }
    let mut scored: Vec<(usize, f32, Track)> = candidates
        .into_iter()
        .enumerate()
        .map(|(idx, track)| {
            let meta = track_vibe_meta(track.id);
            let s = score_vibe_candidate(seed_profiles, &track, meta.as_ref())
                - idx as f32 * 0.02;
            (idx, s, track)
        })
        .collect();
    scored.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    scored.into_iter().map(|(_, _, t)| t).collect()
}

/// Returns `true` when a track has at least one non-snipped playable stream transcoding.
pub fn is_auto_vibe_playable(track: &Track) -> bool {
    track.transcodings.iter().any(|t| !t.snipped)
}

struct BackfillSeeds<'a> {
    initial_seed_id: u64,
    seed_profiles: &'a [VibeProfile],
    extra_seed_ids: &'a [u64],
}

async fn fetch_auto_vibe_backfill_core<F, Fut>(
    seeds: BackfillSeeds<'_>,
    existing_ids: &HashSet<u64>,
    recent_history_ids: &HashSet<u64>,
    existing_upcoming_count: usize,
    fallback_seed_ids: &[u64],
    mut fetch_related: F,
) -> Result<(Vec<Track>, Vec<Track>), ScError>
where
    F: FnMut(u64, usize) -> Fut,
    Fut: std::future::Future<Output = Result<Vec<Track>, ScError>>,
{
    let initial_seed_id = seeds.initial_seed_id;
    let seed_profiles = seeds.seed_profiles;
    let extra_seed_ids = seeds.extra_seed_ids;
    let first_page_raw = fetch_related(initial_seed_id, AUTO_VIBE_RELATED_LIMIT).await?;

    let mut seen: HashSet<u64> = existing_ids.clone();
    seen.insert(initial_seed_id);
    let mut history_seen = seen.clone();
    let mut collected = Vec::new();
    let mut history_fallback = Vec::new();
    let mut tried_seeds = HashSet::new();
    tried_seeds.insert(initial_seed_id);

    let push_batch = |batch: Vec<Track>,
                      seen: &mut HashSet<u64>,
                      history_seen: &mut HashSet<u64>,
                      collected: &mut Vec<Track>,
                      history_fallback: &mut Vec<Track>| {
        for track in batch {
            if !is_auto_vibe_playable(&track) {
                continue;
            }
            if recent_history_ids.contains(&track.id) {
                if history_seen.insert(track.id) {
                    history_fallback.push(track);
                }
                continue;
            }
            if seen.insert(track.id) {
                collected.push(track);
            }
        }
    };

    push_batch(
        first_page_raw.clone(),
        &mut seen,
        &mut history_seen,
        &mut collected,
        &mut history_fallback,
    );

    let mut hop_cursor = 0usize;
    let mut extra_cursor = 0usize;
    let mut fallback_cursor = 0usize;
    for hop in 0..AUTO_VIBE_MAX_BACKFILL_HOPS {
        let need_more = existing_upcoming_count + collected.len() < AUTO_VIBE_MIN_UPCOMING;
        let blend_extra_seed = hop == 0 && extra_cursor < extra_seed_ids.len();
        if !need_more && !blend_extra_seed {
            break;
        }
        let mut next_seed = None;
        while extra_cursor < extra_seed_ids.len() {
            let candidate = extra_seed_ids[extra_cursor];
            extra_cursor += 1;
            if tried_seeds.insert(candidate) {
                next_seed = Some(candidate);
                break;
            }
        }
        if next_seed.is_none() && need_more {
            while hop_cursor < collected.len() {
                let candidate = collected[hop_cursor].id;
                hop_cursor += 1;
                if tried_seeds.insert(candidate) {
                    next_seed = Some(candidate);
                    break;
                }
            }
        }
        if next_seed.is_none() && need_more {
            while fallback_cursor < fallback_seed_ids.len() {
                let candidate = fallback_seed_ids[fallback_cursor];
                fallback_cursor += 1;
                if tried_seeds.insert(candidate) {
                    next_seed = Some(candidate);
                    break;
                }
            }
        }
        let Some(hop_seed) = next_seed else {
            break;
        };
        let Ok(batch) = fetch_related(hop_seed, AUTO_VIBE_RELATED_LIMIT).await else {
            break;
        };
        push_batch(
            batch,
            &mut seen,
            &mut history_seen,
            &mut collected,
            &mut history_fallback,
        );
    }

    let room = AUTO_VIBE_MAX_UPCOMING.saturating_sub(existing_upcoming_count);
    let final_tracks = if !collected.is_empty() {
        let mut ranked = rank_vibe_candidates(seed_profiles, collected);
        ranked.truncate(room);
        ranked
    } else if !history_fallback.is_empty() {
        let mut ranked = rank_vibe_candidates(seed_profiles, history_fallback);
        ranked.truncate(room);
        ranked
    } else {
        Vec::new()
    };

    Ok((final_tracks, first_page_raw))
}

/// Multi-seed Vibe-Affinity Auto-Vibe backfill around `/tracks/{id}/related`:
/// - Uses up to 3 active context seeds (`seed_tracks`), blending extra seeds and bounded 2-hop
///   expansion while preserving `15..=20` high-affinity playable upcoming tracks.
pub async fn fetch_auto_vibe_backfill_with_seeds<F, Fut>(
    seed_tracks: &[Track],
    existing_ids: &HashSet<u64>,
    recent_history_ids: &HashSet<u64>,
    existing_upcoming_count: usize,
    fallback_seed_ids: &[u64],
    fetch_related: F,
) -> Result<(Vec<Track>, Vec<Track>), ScError>
where
    F: FnMut(u64, usize) -> Fut,
    Fut: std::future::Future<Output = Result<Vec<Track>, ScError>>,
{
    let Some(primary) = seed_tracks.first() else {
        return Ok((Vec::new(), Vec::new()));
    };
    for t in seed_tracks.iter().take(3) {
        record_track_vibe_snapshot(t, None, None);
    }
    let seed_profiles: Vec<VibeProfile> = seed_tracks
        .iter()
        .take(3)
        .map(|t| {
            let meta = track_vibe_meta(t.id);
            VibeProfile::from_track(t, meta.as_ref())
        })
        .collect();
    let extra_seed_ids: Vec<u64> = seed_tracks.iter().skip(1).take(2).map(|t| t.id).collect();
    fetch_auto_vibe_backfill_core(
        BackfillSeeds {
            initial_seed_id: primary.id,
            seed_profiles: &seed_profiles,
            extra_seed_ids: &extra_seed_ids,
        },
        existing_ids,
        recent_history_ids,
        existing_upcoming_count,
        fallback_seed_ids,
        fetch_related,
    )
    .await
}

/// Bounded 2-hop Auto-Vibe backfill around `/tracks/{id}/related` with Vibe-Affinity re-ranking.
pub async fn fetch_auto_vibe_backfill<F, Fut>(
    initial_seed_id: u64,
    existing_ids: &HashSet<u64>,
    recent_history_ids: &HashSet<u64>,
    existing_upcoming_count: usize,
    fallback_seed_ids: &[u64],
    fetch_related: F,
) -> Result<(Vec<Track>, Vec<Track>), ScError>
where
    F: FnMut(u64, usize) -> Fut,
    Fut: std::future::Future<Output = Result<Vec<Track>, ScError>>,
{
    let mut seed_profiles = Vec::new();
    let mut extra_seed_ids = Vec::new();
    if let Some((t, meta)) = cached_track_snapshot(initial_seed_id) {
        seed_profiles.push(VibeProfile::from_track(&t, Some(&meta)));
        for &fb_id in fallback_seed_ids {
            if seed_profiles.len() >= 3 {
                break;
            }
            if existing_ids.contains(&fb_id) {
                if let Some((fb_t, fb_meta)) = cached_track_snapshot(fb_id) {
                    seed_profiles.push(VibeProfile::from_track(&fb_t, Some(&fb_meta)));
                    extra_seed_ids.push(fb_id);
                }
            }
        }
    }
    fetch_auto_vibe_backfill_core(
        BackfillSeeds {
            initial_seed_id,
            seed_profiles: &seed_profiles,
            extra_seed_ids: &extra_seed_ids,
        },
        existing_ids,
        recent_history_ids,
        existing_upcoming_count,
        fallback_seed_ids,
        fetch_related,
    )
    .await
}

/// Alias for [`ScClient`] matching SoundCloud API v2 client naming.
pub type SoundCloudClient = ScClient;

const API_BASE: &str = "https://api-v2.soundcloud.com";
const SOUNDCLOUD_HOME_URL: &str = "https://soundcloud.com";
const MAX_ASSET_SCRIPTS_TO_SCAN: usize = 8;
/// Tight connect/API/chunk timeouts so stalled endpoints fail fast and cannot hang switches.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(4);
const API_REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
const CHUNK_STALL_TIMEOUT: Duration = Duration::from_secs(5);
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

#[derive(Debug, thiserror::Error)]
pub enum ScError {
    #[error("HTTP request failed: {0}")]
    Http(#[from] reqwest::Error),
    #[error("Request timed out")]
    Timeout,
    #[error("JSON parse error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("Failed to discover SoundCloud client_id")]
    ClientIdDiscovery,
    #[error("No playable stream found for track")]
    NoPlayableStream,
    #[error("Operation cancelled")]
    Cancelled,
    #[error("Invalid URL")]
    InvalidUrl,
    #[error("SoundCloud API returned status {0}: {1}")]
    ApiStatus(u16, String),
    #[error("Database error: {0}")]
    Db(#[from] DbError),
}

#[derive(Clone)]
pub struct ScClient {
    http: reqwest::Client,
    db: Db,
    api_base: String,
    client_id: Arc<RwLock<Option<String>>>,
    refresh_lock: Arc<Mutex<()>>,
    #[cfg(test)]
    test_refresh_client_id: Option<String>,
}

impl ScClient {
    pub fn new(db: Db) -> Result<Self, ScError> {
        Self::new_with_base(db, API_BASE.to_string())
    }

    #[cfg(test)]
    pub(crate) fn new_with_api_base(
        db: Db,
        api_base: impl Into<String>,
    ) -> Result<Self, ScError> {
        Self::new_with_base(db, api_base.into())
    }

    #[cfg(test)]
    pub(crate) fn with_test_refresh_client_id(mut self, id: impl Into<String>) -> Self {
        self.test_refresh_client_id = Some(id.into());
        self
    }

    fn new_with_base(db: Db, api_base: String) -> Result<Self, ScError> {
        let http = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .connect_timeout(CONNECT_TIMEOUT)
            .pool_idle_timeout(Duration::from_secs(90))
            .pool_max_idle_per_host(6)
            .http2_keep_alive_interval(Duration::from_secs(20))
            .http2_keep_alive_while_idle(false)
            .tcp_keepalive(Duration::from_secs(30))
            .build()?;

        Ok(Self {
            http,
            db,
            api_base,
            client_id: Arc::new(RwLock::new(None)),
            refresh_lock: Arc::new(Mutex::new(())),
            #[cfg(test)]
            test_refresh_client_id: None,
        })
    }

    pub fn http_client(&self) -> &reqwest::Client {
        &self.http
    }

    pub fn artwork_http_client(&self) -> &reqwest::Client {
        &self.http
    }

    pub async fn get_client_id(&self, cancel: &CancellationToken) -> Result<String, ScError> {
        if cancel.is_cancelled() {
            return Err(ScError::Cancelled);
        }

        if let Some(cached) = self.client_id.read().await.as_ref() {
            return Ok(cached.clone());
        }

        if let Some(cached) = self.db.get_cached_client_id(CLIENT_ID_TTL_SECS)? {
            *self.client_id.write().await = Some(cached.clone());
            return Ok(cached);
        }

        let _guard = self.refresh_lock.lock().await;
        if cancel.is_cancelled() {
            return Err(ScError::Cancelled);
        }

        // Re-check caches after acquiring the refresh lock in case another task finished first.
        if let Some(cached) = self.client_id.read().await.as_ref() {
            return Ok(cached.clone());
        }
        if let Some(cached) = self.db.get_cached_client_id(CLIENT_ID_TTL_SECS)? {
            *self.client_id.write().await = Some(cached.clone());
            return Ok(cached);
        }

        self.discover_and_cache_client_id(cancel).await
    }

    async fn discover_and_cache_client_id(
        &self,
        cancel: &CancellationToken,
    ) -> Result<String, ScError> {
        #[cfg(test)]
        if let Some(ref found) = self.test_refresh_client_id {
            *self.client_id.write().await = Some(found.clone());
            self.db.set_cached_client_id(found)?;
            return Ok(found.clone());
        }

        let home_url = reqwest::Url::parse(SOUNDCLOUD_HOME_URL).map_err(|_| ScError::InvalidUrl)?;
        let home_resp = self.send_get(home_url, cancel).await?;
        if !home_resp.status().is_success() {
            return Err(ScError::ClientIdDiscovery);
        }

        let home_bytes = read_bytes(home_resp, cancel).await?;
        let html = String::from_utf8_lossy(&home_bytes);
        let script_urls = client_id::extract_script_urls(&html);

        for asset_url in script_urls.into_iter().rev().take(MAX_ASSET_SCRIPTS_TO_SCAN) {
            if cancel.is_cancelled() {
                return Err(ScError::Cancelled);
            }
            let Ok(parsed_url) = reqwest::Url::parse(&asset_url) else {
                continue;
            };
            let Ok(resp) = self.send_get(parsed_url, cancel).await else {
                continue;
            };
            if !resp.status().is_success() {
                continue;
            }
            let Ok(js_bytes) = read_bytes(resp, cancel).await else {
                if cancel.is_cancelled() {
                    return Err(ScError::Cancelled);
                }
                continue;
            };
            let js = String::from_utf8_lossy(&js_bytes);
            if let Some(found) = client_id::extract_client_id_from_js(&js) {
                *self.client_id.write().await = Some(found.clone());
                self.db.set_cached_client_id(&found)?;
                return Ok(found);
            }
        }

        Err(ScError::ClientIdDiscovery)
    }

    async fn refresh_client_id(
        &self,
        failed_id: &str,
        cancel: &CancellationToken,
    ) -> Result<String, ScError> {
        let _guard = self.refresh_lock.lock().await;
        if cancel.is_cancelled() {
            return Err(ScError::Cancelled);
        }

        // Another caller may have already refreshed while we waited on the lock.
        if let Some(current) = self.client_id.read().await.as_ref() {
            if current != failed_id {
                return Ok(current.clone());
            }
        }

        *self.client_id.write().await = None;
        self.db.clear_cached_client_id()?;

        self.discover_and_cache_client_id(cancel).await
    }

    async fn send_get(
        &self,
        url: reqwest::Url,
        cancel: &CancellationToken,
    ) -> Result<reqwest::Response, ScError> {
        if cancel.is_cancelled() {
            return Err(ScError::Cancelled);
        }
        tokio::select! {
            biased;
            _ = cancel.cancelled() => Err(ScError::Cancelled),
            res = tokio::time::timeout(API_REQUEST_TIMEOUT, self.http.get(url).send()) => {
                match res {
                    Ok(inner) => Ok(inner?),
                    Err(_) => Err(ScError::Timeout),
                }
            }
        }
    }

    async fn request_json_with_refresh<T: serde::de::DeserializeOwned>(
        &self,
        base_url: &str,
        params: &[(&str, &str)],
        cancel: &CancellationToken,
    ) -> Result<T, ScError> {
        let client_id = self.get_client_id(cancel).await?;
        let url = build_url_with_client_id(base_url, params, &client_id)?;
        let resp = self.send_get(url, cancel).await?;

        let resp = if matches!(
            resp.status(),
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN
        ) {
            let fresh_id = self.refresh_client_id(&client_id, cancel).await?;
            let retry_url = build_url_with_client_id(base_url, params, &fresh_id)?;
            self.send_get(retry_url, cancel).await?
        } else {
            resp
        };

        let status = resp.status();
        let bytes = read_bytes(resp, cancel).await?;
        if !status.is_success() {
            let msg = String::from_utf8_lossy(&bytes).into_owned();
            return Err(ScError::ApiStatus(status.as_u16(), msg));
        }

        Ok(serde_json::from_slice(&bytes)?)
    }

    pub async fn search_tracks(
        &self,
        query: &str,
        limit: usize,
        cancel: &CancellationToken,
    ) -> Result<Vec<Track>, ScError> {
        let limit_str = limit.clamp(1, 200).to_string();
        let endpoint = format!("{}/search/tracks", self.api_base);
        let resp: ApiTrackCollection = self
            .request_json_with_refresh(&endpoint, &[("q", query), ("limit", &limit_str)], cancel)
            .await?;

        Ok(resp
            .collection
            .into_iter()
            .filter_map(ApiTrack::into_track)
            .collect())
    }

    pub async fn search_users(
        &self,
        query: &str,
        limit: usize,
        cancel: &CancellationToken,
    ) -> Result<Vec<ArtistSummary>, ScError> {
        let limit_str = limit.clamp(1, 200).to_string();
        let endpoint = format!("{}/search/users", self.api_base);
        let resp: ApiUserCollection = self
            .request_json_with_refresh(&endpoint, &[("q", query), ("limit", &limit_str)], cancel)
            .await?;

        Ok(resp
            .collection
            .into_iter()
            .filter_map(ApiUser::into_artist_summary)
            .collect())
    }

    pub async fn search_playlists(
        &self,
        query: &str,
        limit: usize,
        cancel: &CancellationToken,
    ) -> Result<Vec<PlaylistSummary>, ScError> {
        let limit_str = limit.clamp(1, 200).to_string();
        let endpoint = format!("{}/search/playlists", self.api_base);
        let resp: ApiPlaylistCollection = self
            .request_json_with_refresh(&endpoint, &[("q", query), ("limit", &limit_str)], cancel)
            .await?;

        Ok(resp
            .collection
            .into_iter()
            .filter_map(ApiPlaylist::into_playlist_summary)
            .collect())
    }

    pub async fn fetch_related_tracks(
        &self,
        track_id: u64,
        limit: usize,
        cancel: &CancellationToken,
    ) -> Result<Vec<Track>, ScError> {
        let limit_str = limit.clamp(1, 50).to_string();
        let endpoint = format!("{}/tracks/{track_id}/related", self.api_base);
        let resp: ApiTrackCollection = self
            .request_json_with_refresh(&endpoint, &[("limit", &limit_str)], cancel)
            .await?;

        Ok(resp
            .collection
            .into_iter()
            .filter_map(ApiTrack::into_track)
            .collect())
    }

    /// Runs `search_tracks`, `search_users`, and `search_playlists` concurrently via `tokio::join!`,
    /// degrading gracefully if a subset of endpoints fail.
    pub async fn search_all(
        &self,
        query: &str,
        cancel: &CancellationToken,
    ) -> Result<UnifiedSearchResults, ScError> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Ok(UnifiedSearchResults::default());
        }
        if cancel.is_cancelled() {
            return Err(ScError::Cancelled);
        }

        // Pre-resolve client_id once before fanning out concurrent search requests.
        let _ = self.get_client_id(cancel).await?;

        let (tracks_res, artists_res, playlists_res) = tokio::join!(
            self.search_tracks(trimmed, 25, cancel),
            self.search_users(trimmed, 10, cancel),
            self.search_playlists(trimmed, 10, cancel),
        );

        if cancel.is_cancelled()
            || matches!(tracks_res, Err(ScError::Cancelled))
            || matches!(artists_res, Err(ScError::Cancelled))
            || matches!(playlists_res, Err(ScError::Cancelled))
        {
            return Err(ScError::Cancelled);
        }

        if let (Err(err), Err(_), Err(_)) = (&tracks_res, &artists_res, &playlists_res) {
            return Err(match tracks_res {
                Err(e) => e,
                Ok(_) => {
                    warn!("unreachable state while collapsing search_all error: {err}");
                    ScError::ClientIdDiscovery
                }
            });
        }

        let tracks = match tracks_res {
            Ok(v) => v,
            Err(err) => {
                warn!("search_all tracks sub-call failed: {err}");
                Vec::new()
            }
        };
        let artists = match artists_res {
            Ok(v) => v,
            Err(err) => {
                warn!("search_all users sub-call failed: {err}");
                Vec::new()
            }
        };
        let playlists = match playlists_res {
            Ok(v) => v,
            Err(err) => {
                warn!("search_all playlists sub-call failed: {err}");
                Vec::new()
            }
        };

        let top_track = tracks.first().cloned();
        Ok(UnifiedSearchResults {
            top_track,
            tracks,
            artists,
            playlists,
        })
    }

    /// Fetches curated Explore vibe tracks via SoundCloud track search, deduplicated by track ID.
    pub async fn fetch_vibe_tracks(
        &self,
        vibe_query: &str,
        limit: usize,
        cancel: &CancellationToken,
    ) -> Result<Vec<Track>, ScError> {
        let trimmed = vibe_query.trim();
        if trimmed.is_empty() || limit == 0 {
            return Ok(Vec::new());
        }
        let tracks = self
            .search_tracks(trimmed, limit.clamp(1, 50), cancel)
            .await?;
        let mut seen = HashSet::with_capacity(tracks.len());
        let mut deduped = Vec::with_capacity(limit.min(tracks.len()));
        for track in tracks {
            if seen.insert(track.id) {
                deduped.push(track);
                if deduped.len() >= limit {
                    break;
                }
            }
        }
        Ok(deduped)
    }

    /// Pulls deduplicated `/tracks/{id}/related` recommendations from up to 2 recent seed tracks.
    pub async fn fetch_home_recommendations(
        &self,
        seed_track_ids: &[u64],
        limit: usize,
        cancel: &CancellationToken,
    ) -> Result<Vec<Track>, ScError> {
        if seed_track_ids.is_empty() || limit == 0 {
            return Ok(Vec::new());
        }
        if cancel.is_cancelled() {
            return Err(ScError::Cancelled);
        }

        let mut seeds = Vec::with_capacity(2);
        let mut seen_seeds = HashSet::new();
        for &id in seed_track_ids {
            if seen_seeds.insert(id) {
                seeds.push(id);
                if seeds.len() == 2 {
                    break;
                }
            }
        }

        let _ = self.get_client_id(cancel).await?;
        let per_seed = limit.clamp(1, 50);

        let lists: Vec<Vec<Track>> = if seeds.len() == 1 {
            vec![self.fetch_related_tracks(seeds[0], per_seed, cancel).await?]
        } else {
            let (r0, r1) = tokio::join!(
                self.fetch_related_tracks(seeds[0], per_seed, cancel),
                self.fetch_related_tracks(seeds[1], per_seed, cancel),
            );
            if cancel.is_cancelled()
                || matches!(r0, Err(ScError::Cancelled))
                || matches!(r1, Err(ScError::Cancelled))
            {
                return Err(ScError::Cancelled);
            }
            match (r0, r1) {
                (Ok(a), Ok(b)) => vec![a, b],
                (Ok(a), Err(err)) => {
                    warn!("home recommendations seed {} failed: {err}", seeds[1]);
                    vec![a]
                }
                (Err(err), Ok(b)) => {
                    warn!("home recommendations seed {} failed: {err}", seeds[0]);
                    vec![b]
                }
                (Err(err), Err(_)) => return Err(err),
            }
        };

        let mut seen: HashSet<u64> = seed_track_ids.iter().copied().collect();
        let mut out = Vec::with_capacity(limit);
        let max_len = lists.iter().map(Vec::len).max().unwrap_or(0);
        'outer: for i in 0..max_len {
            for list in &lists {
                if let Some(track) = list.get(i) {
                    if seen.insert(track.id) {
                        out.push(track.clone());
                        if out.len() >= limit {
                            break 'outer;
                        }
                    }
                }
            }
        }
        Ok(out)
    }

    /// Fetches hydrated `Track` metadata in batches of 50 via `GET /tracks?ids=...`.
    pub async fn fetch_tracks_by_ids(
        &self,
        ids: &[u64],
        cancel: &CancellationToken,
    ) -> Result<Vec<Track>, ScError> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        if cancel.is_cancelled() {
            return Err(ScError::Cancelled);
        }

        let mut seen = HashSet::with_capacity(ids.len());
        let unique_ids: Vec<u64> = ids.iter().copied().filter(|id| seen.insert(*id)).collect();

        let _ = self.get_client_id(cancel).await?;
        let endpoint = format!("{}/tracks", self.api_base);
        let mut tracks = Vec::with_capacity(unique_ids.len());
        for chunk in unique_ids.chunks(50) {
            let ids_param = chunk
                .iter()
                .map(u64::to_string)
                .collect::<Vec<_>>()
                .join(",");
            let fetched: Vec<ApiTrack> = self
                .request_json_with_refresh(&endpoint, &[("ids", &ids_param)], cancel)
                .await?;
            for api_track in fetched {
                if let Some(track) = api_track.into_track() {
                    tracks.push(track);
                }
            }
        }
        Ok(tracks)
    }

    pub async fn fetch_user_tracks(
        &self,
        user_id: u64,
        limit: usize,
        cancel: &CancellationToken,
    ) -> Result<Vec<Track>, ScError> {
        let limit_str = limit.clamp(1, 200).to_string();
        let endpoint = format!("{}/users/{user_id}/tracks", self.api_base);
        let collection: ApiTrackCollection = self
            .request_json_with_refresh(&endpoint, &[("limit", &limit_str)], cancel)
            .await?;
        Ok(collection
            .collection
            .into_iter()
            .filter_map(ApiTrack::into_track)
            .collect())
    }

    pub async fn fetch_playlist_tracks(
        &self,
        playlist_id: u64,
        cancel: &CancellationToken,
    ) -> Result<Vec<Track>, ScError> {
        let endpoint = format!("{}/playlists/{playlist_id}", self.api_base);
        let playlist: ApiPlaylist = self.request_json_with_refresh(&endpoint, &[], cancel).await?;
        self.hydrate_playlist_tracks(playlist.tracks, cancel).await
    }

    /// Fetches live search query autocomplete suggestions from SoundCloud API v2.
    pub async fn search_suggestions(
        &self,
        query: &str,
        limit: usize,
        cancel: &CancellationToken,
    ) -> Result<Vec<String>, ScError> {
        let trimmed = query.trim();
        if trimmed.is_empty() || limit == 0 {
            return Ok(Vec::new());
        }
        let limit_str = limit.clamp(1, 20).to_string();
        let endpoint = format!("{}/search/queries", self.api_base);
        let resp: ApiSearchQueryCollection = self
            .request_json_with_refresh(
                &endpoint,
                &[("q", trimmed), ("limit", &limit_str), ("offset", "0")],
                cancel,
            )
            .await?;

        Ok(collect_suggestions(resp, limit))
    }

    pub async fn resolve_url(
        &self,
        url: &str,
        cancel: &CancellationToken,
    ) -> Result<ResolvedResource, ScError> {
        let parsed = reqwest::Url::parse(url.trim()).map_err(|_| ScError::InvalidUrl)?;
        if !matches!(parsed.scheme(), "http" | "https") {
            return Err(ScError::InvalidUrl);
        }

        let endpoint = format!("{}/resolve", self.api_base);
        let value: serde_json::Value = self
            .request_json_with_refresh(&endpoint, &[("url", parsed.as_str())], cancel)
            .await?;

        let kind = value
            .get("kind")
            .and_then(|v| v.as_str())
            .unwrap_or_default();

        match kind {
            "track" => {
                let api_track: ApiTrack = serde_json::from_value(value)?;
                let track = api_track
                    .into_track()
                    .ok_or_else(|| ScError::ApiStatus(422, "Resolved track missing metadata".into()))?;
                Ok(ResolvedResource::Track(track))
            }
            "playlist" => {
                let playlist: ApiPlaylist = serde_json::from_value(value)?;
                let tracks = self.hydrate_playlist_tracks(playlist.tracks, cancel).await?;
                let creator = playlist
                    .user
                    .and_then(|u| u.username)
                    .unwrap_or_default();
                Ok(ResolvedResource::Playlist {
                    id: playlist.id,
                    title: playlist.title,
                    creator,
                    tracks,
                })
            }
            "user" => {
                let user: ApiUser = serde_json::from_value(value)?;
                let tracks = self.fetch_user_tracks(user.id, 25, cancel).await?;
                Ok(ResolvedResource::User {
                    id: user.id,
                    username: user.username.unwrap_or_default(),
                    tracks,
                })
            }
            other => Err(ScError::ApiStatus(
                422,
                format!("Unsupported SoundCloud resource kind: {other}"),
            )),
        }
    }

    async fn hydrate_playlist_tracks(
        &self,
        items: Vec<ApiTrack>,
        cancel: &CancellationToken,
    ) -> Result<Vec<Track>, ScError> {
        let mut stub_ids = Vec::new();
        for item in &items {
            if !item.is_hydrated() {
                stub_ids.push(item.id);
            }
        }

        let mut hydrated_map: HashMap<u64, Track> = HashMap::new();
        if !stub_ids.is_empty() {
            for track in self.fetch_tracks_by_ids(&stub_ids, cancel).await? {
                hydrated_map.insert(track.id, track);
            }
        }

        let mut ordered = Vec::with_capacity(items.len());
        for item in items {
            let id = item.id;
            if let Some(track) = item.into_track() {
                ordered.push(track);
            } else if let Some(track) = hydrated_map.remove(&id) {
                ordered.push(track);
            }
        }
        Ok(ordered)
    }

    /// Resolves a single `Transcoding` entry into its signed CDN `StreamInfo`.
    ///
    /// Returns `Ok(None)` when the endpoint rejects anonymous access (`401`/`403`/`404`) or returns
    /// an empty URL so the caller can try the next ranked transcoding candidate.
    pub async fn resolve_transcoding_stream_url(
        &self,
        transcoding: &Transcoding,
        cancel: &CancellationToken,
    ) -> Result<Option<StreamInfo>, ScError> {
        if cancel.is_cancelled() {
            return Err(ScError::Cancelled);
        }

        let client_id = self.get_client_id(cancel).await?;
        let url = build_url_with_client_id(&transcoding.url, &[], &client_id)?;
        let resp = self.send_get(url, cancel).await?;

        let resp = if matches!(
            resp.status(),
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN
        ) {
            match self.refresh_client_id(&client_id, cancel).await {
                Ok(fresh_id) => {
                    let retry_url = build_url_with_client_id(&transcoding.url, &[], &fresh_id)?;
                    self.send_get(retry_url, cancel).await?
                }
                Err(ScError::Cancelled) => return Err(ScError::Cancelled),
                Err(err) => {
                    warn!("client_id refresh failed on {}: {err}", resp.status());
                    return Ok(None);
                }
            }
        } else {
            resp
        };

        let status = resp.status();
        if matches!(
            status,
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN | StatusCode::NOT_FOUND
        ) {
            return Ok(None);
        }

        let bytes = read_bytes(resp, cancel).await?;
        if !status.is_success() {
            let msg = String::from_utf8_lossy(&bytes).into_owned();
            return Err(ScError::ApiStatus(status.as_u16(), msg));
        }

        let parsed: StreamUrlResponse = serde_json::from_slice(&bytes)?;
        if parsed.url.is_empty() {
            return Ok(None);
        }

        Ok(Some(StreamInfo {
            url: parsed.url,
            protocol: transcoding.protocol,
            mime_type: transcoding.mime_type.clone(),
            preset: transcoding.preset.clone(),
            is_preview: transcoding.snipped,
        }))
    }

    pub async fn get_track_stream_url(
        &self,
        track: &Track,
        cancel: &CancellationToken,
    ) -> Result<StreamInfo, ScError> {
        let ranked = stream::rank_transcodings(&track.transcodings);
        if ranked.is_empty() {
            return Err(ScError::NoPlayableStream);
        }

        let mut last_error: Option<ScError> = None;

        for transcoding in ranked {
            match self.resolve_transcoding_stream_url(transcoding, cancel).await {
                Ok(Some(info)) => return Ok(info),
                Ok(None) => continue,
                Err(ScError::Cancelled) => return Err(ScError::Cancelled),
                Err(err) => {
                    last_error = Some(err);
                }
            }
        }

        Err(last_error.unwrap_or(ScError::NoPlayableStream))
    }

    pub async fn fetch_hls_playlist(
        &self,
        m3u8_url: &str,
        cancel: &CancellationToken,
    ) -> Result<stream::HlsPlaylist, ScError> {
        let url = reqwest::Url::parse(m3u8_url).map_err(|_| ScError::InvalidUrl)?;
        let resp = self.send_get(url, cancel).await?;
        let status = resp.status();
        let bytes = read_bytes(resp, cancel).await?;
        if !status.is_success() {
            let msg = String::from_utf8_lossy(&bytes).into_owned();
            return Err(ScError::ApiStatus(status.as_u16(), msg));
        }

        let text = String::from_utf8_lossy(&bytes);
        Ok(stream::parse_m3u8_playlist(&text, m3u8_url))
    }

    pub async fn fetch_hls_segments(
        &self,
        m3u8_url: &str,
        cancel: &CancellationToken,
    ) -> Result<Vec<HlsSegment>, ScError> {
        Ok(self.fetch_hls_playlist(m3u8_url, cancel).await?.segments)
    }

    pub async fn fetch_waveform(
        &self,
        url: &str,
        bars: usize,
        cancel: &CancellationToken,
    ) -> Result<Vec<f32>, ScError> {
        let parsed = reqwest::Url::parse(url).map_err(|_| ScError::InvalidUrl)?;
        let resp = self.send_get(parsed, cancel).await?;
        let status = resp.status();
        let bytes = read_bytes(resp, cancel).await?;
        if !status.is_success() {
            let msg = String::from_utf8_lossy(&bytes).into_owned();
            return Err(ScError::ApiStatus(status.as_u16(), msg));
        }
        parse_and_downsample_waveform(&bytes, bars)
    }
}

#[derive(Debug, Deserialize)]
struct WaveformPayload {
    #[serde(default)]
    height: f32,
    #[serde(default)]
    samples: Vec<f32>,
}

/// Parses a SoundCloud waveform JSON payload and downsamples it into `bars`
/// peak-weighted amplitudes clamped to `0.08..=1.0`.
pub fn parse_and_downsample_waveform(bytes: &[u8], bars: usize) -> Result<Vec<f32>, ScError> {
    let payload: WaveformPayload = serde_json::from_slice(bytes)?;
    if bars == 0 || payload.samples.is_empty() {
        return Ok(Vec::new());
    }

    let max_sample = payload
        .samples
        .iter()
        .copied()
        .filter(|v| v.is_finite() && *v > 0.0)
        .fold(0.0_f32, f32::max);
    let denom = if payload.height.is_finite() && payload.height > 0.0 {
        payload.height.max(max_sample)
    } else {
        max_sample.max(1.0)
    };

    let n = payload.samples.len();
    let mut out = Vec::with_capacity(bars);
    for i in 0..bars {
        let start = (i * n) / bars;
        let end = (((i + 1) * n) / bars).max(start + 1).min(n);
        let slice = &payload.samples[start..end];
        let mut peak = 0.0_f32;
        let mut sum = 0.0_f32;
        let mut count = 0usize;
        for &raw in slice {
            if raw.is_finite() {
                let val = raw.max(0.0);
                peak = peak.max(val);
                sum += val;
                count += 1;
            }
        }
        let mean = if count > 0 { sum / count as f32 } else { 0.0 };
        let blended = (0.65 * peak + 0.35 * mean) / denom;
        out.push(blended.clamp(0.08, 1.0));
    }

    Ok(out)
}

fn build_url_with_client_id(
    base_url: &str,
    params: &[(&str, &str)],
    client_id: &str,
) -> Result<reqwest::Url, ScError> {
    let mut url = reqwest::Url::parse_with_params(base_url, params).map_err(|_| ScError::InvalidUrl)?;
    url.query_pairs_mut().append_pair("client_id", client_id);
    Ok(url)
}

async fn read_bytes(
    mut resp: reqwest::Response,
    cancel: &CancellationToken,
) -> Result<Vec<u8>, ScError> {
    if cancel.is_cancelled() {
        return Err(ScError::Cancelled);
    }
    let mut buf = Vec::with_capacity(resp.content_length().unwrap_or(0) as usize);
    loop {
        let next = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(ScError::Cancelled),
            res = tokio::time::timeout(CHUNK_STALL_TIMEOUT, resp.chunk()) => res,
        };
        match next {
            Ok(Ok(Some(chunk))) => buf.extend_from_slice(&chunk),
            Ok(Ok(None)) => return Ok(buf),
            Ok(Err(err)) => return Err(ScError::Http(err)),
            Err(_) => return Err(ScError::Timeout),
        }
    }
}

#[derive(Debug, Deserialize)]
struct ApiTrackCollection {
    #[serde(default)]
    collection: Vec<ApiTrack>,
}

#[derive(Debug, Deserialize)]
struct ApiUserCollection {
    #[serde(default)]
    collection: Vec<ApiUser>,
}

#[derive(Debug, Deserialize)]
struct ApiPlaylistCollection {
    #[serde(default)]
    collection: Vec<ApiPlaylist>,
}

#[derive(Debug, Deserialize)]
struct ApiSearchQueryCollection {
    #[serde(default)]
    collection: Vec<ApiSearchQueryItem>,
}

#[derive(Debug, Deserialize)]
struct ApiSearchQueryItem {
    #[serde(default)]
    output: Option<String>,
}

fn collect_suggestions(resp: ApiSearchQueryCollection, limit: usize) -> Vec<String> {
    let mut out = Vec::with_capacity(limit.min(resp.collection.len()));
    for item in resp.collection {
        let Some(raw) = item.output else {
            continue;
        };
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        if out.iter().any(|existing: &String| existing.eq_ignore_ascii_case(trimmed)) {
            continue;
        }
        out.push(trimmed.to_string());
        if out.len() >= limit {
            break;
        }
    }
    out
}

#[cfg(test)]
pub(crate) fn parse_search_suggestions_json(
    bytes: &[u8],
    limit: usize,
) -> Result<Vec<String>, ScError> {
    let parsed: ApiSearchQueryCollection = serde_json::from_slice(bytes)?;
    Ok(collect_suggestions(parsed, limit))
}

#[derive(Debug, Deserialize)]
struct ApiUser {
    id: u64,
    #[serde(default)]
    username: Option<String>,
    #[serde(default)]
    avatar_url: Option<String>,
    #[serde(default)]
    permalink_url: Option<String>,
    #[serde(default)]
    followers_count: u64,
    #[serde(default)]
    track_count: u64,
}

impl ApiUser {
    fn into_artist_summary(self) -> Option<ArtistSummary> {
        let username = self.username?.trim().to_string();
        if username.is_empty() {
            return None;
        }
        Some(ArtistSummary {
            id: self.id,
            username,
            avatar_url: self.avatar_url,
            permalink_url: self.permalink_url.unwrap_or_default(),
            followers_count: self.followers_count,
            track_count: self.track_count,
        })
    }
}

#[derive(Debug, Deserialize)]
struct ApiPlaylist {
    id: u64,
    #[serde(default)]
    title: String,
    #[serde(default)]
    user: Option<ApiUser>,
    #[serde(default)]
    artwork_url: Option<String>,
    #[serde(default)]
    permalink_url: Option<String>,
    #[serde(default)]
    track_count: Option<u64>,
    #[serde(default)]
    is_album: bool,
    #[serde(default)]
    set_type: Option<String>,
    #[serde(default)]
    tracks: Vec<ApiTrack>,
}

impl ApiPlaylist {
    fn into_playlist_summary(self) -> Option<PlaylistSummary> {
        let title = self.title.trim().to_string();
        if title.is_empty() {
            return None;
        }
        let first_track_art = self.tracks.iter().find_map(|t| t.artwork_url.clone());
        let user_avatar = self.user.as_ref().and_then(|u| u.avatar_url.clone());
        let creator = self
            .user
            .and_then(|u| u.username)
            .unwrap_or_default();
        let is_album = self.is_album
            || self
                .set_type
                .as_deref()
                .is_some_and(|s| s.eq_ignore_ascii_case("album"));
        let track_count = self.track_count.unwrap_or(self.tracks.len() as u64);

        Some(PlaylistSummary {
            id: self.id,
            title,
            creator,
            artwork_url: self.artwork_url.or(first_track_art).or(user_avatar),
            permalink_url: self.permalink_url.unwrap_or_default(),
            track_count,
            is_album,
        })
    }
}

#[derive(Debug, Deserialize)]
struct ApiTrack {
    id: u64,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    user: Option<ApiUser>,
    #[serde(default)]
    duration: Option<u64>,
    #[serde(default)]
    full_duration: Option<u64>,
    #[serde(default)]
    artwork_url: Option<String>,
    #[serde(default)]
    waveform_url: Option<String>,
    #[serde(default)]
    permalink_url: Option<String>,
    #[serde(default)]
    genre: Option<String>,
    #[serde(default)]
    tag_list: Option<String>,
    #[serde(default)]
    streamable: Option<bool>,
    #[serde(default)]
    policy: Option<String>,
    #[serde(default)]
    media: Option<ApiMedia>,
}

impl ApiTrack {
    fn is_hydrated(&self) -> bool {
        self.title.is_some() && self.media.is_some()
    }

    fn into_track(self) -> Option<Track> {
        let title = self.title?;
        let media = self.media?;
        let avatar_fallback = self.user.as_ref().and_then(|u| u.avatar_url.clone());
        let artist = self
            .user
            .and_then(|u| u.username)
            .unwrap_or_default();

        let blocked = self.streamable == Some(false)
            || matches!(self.policy.as_deref(), Some("BLOCK"));
        let transcodings = if blocked {
            Vec::new()
        } else {
            media
                .transcodings
                .into_iter()
                .filter_map(ApiTranscoding::into_transcoding)
                .collect()
        };

        let track = Track {
            id: self.id,
            title,
            artist,
            duration_ms: self.duration.or(self.full_duration).unwrap_or(0),
            artwork_url: self.artwork_url.or(avatar_fallback),
            waveform_url: self.waveform_url,
            permalink_url: self.permalink_url.unwrap_or_default(),
            transcodings,
        };
        record_track_vibe_snapshot(&track, self.genre.as_deref(), self.tag_list.as_deref());
        Some(track)
    }
}

#[derive(Debug, Deserialize)]
struct ApiMedia {
    #[serde(default)]
    transcodings: Vec<ApiTranscoding>,
}

#[derive(Debug, Deserialize)]
struct ApiTranscoding {
    url: String,
    #[serde(default)]
    snipped: bool,
    #[serde(default)]
    format: Option<ApiTranscodingFormat>,
    #[serde(default)]
    quality: Option<String>,
    #[serde(default)]
    preset: Option<String>,
}

impl ApiTranscoding {
    fn into_transcoding(self) -> Option<Transcoding> {
        let format = self.format?;
        let protocol = match format.protocol.as_str() {
            "progressive" => StreamProtocol::Progressive,
            "hls" => StreamProtocol::Hls,
            _ => return None,
        };

        Some(Transcoding {
            url: self.url,
            protocol,
            mime_type: format.mime_type,
            quality: self.quality.unwrap_or_default(),
            preset: self.preset,
            snipped: self.snipped,
        })
    }
}

#[derive(Debug, Deserialize)]
struct ApiTranscodingFormat {
    protocol: String,
    mime_type: String,
}

#[derive(Debug, Deserialize)]
struct StreamUrlResponse {
    #[serde(default)]
    url: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_url_with_params_and_client_id() {
        let url = build_url_with_client_id(
            "https://api-v2.soundcloud.com/search/tracks",
            &[("q", "lofi beats"), ("limit", "20")],
            "AbCdEfGhIjKlMnOpQrSt123456",
        )
        .expect("valid URL");

        assert_eq!(url.scheme(), "https");
        assert_eq!(url.path(), "/search/tracks");
        let pairs: Vec<(String, String)> = url
            .query_pairs()
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect();
        assert_eq!(
            pairs,
            vec![
                ("q".into(), "lofi beats".into()),
                ("limit".into(), "20".into()),
                ("client_id".into(), "AbCdEfGhIjKlMnOpQrSt123456".into()),
            ]
        );
    }

    #[test]
    fn deserializes_full_and_stub_tracks_and_filters_unknown_protocols() {
        let json = r#"{
            "id": 999,
            "title": "Chill Mix",
            "user": { "id": 1, "username": "DJ Bong" },
            "tracks": [
                {
                    "id": 10,
                    "title": "Track Ten",
                    "user": { "id": 2, "username": "Artist A", "avatar_url": "https://i1.sndcdn.com/avatars-a.jpg" },
                    "duration": 180000,
                    "artwork_url": null,
                    "permalink_url": "https://soundcloud.com/artist-a/track-ten",
                    "media": {
                        "transcodings": [
                            {
                                "url": "https://api-v2.soundcloud.com/media/1",
                                "snipped": false,
                                "quality": "sq",
                                "format": { "protocol": "hls", "mime_type": "audio/ogg; codecs=\"opus\"" }
                            },
                            {
                                "url": "https://api-v2.soundcloud.com/media/2",
                                "snipped": false,
                                "quality": "hq",
                                "format": { "protocol": "ctr-encrypted-hls", "mime_type": "audio/mp4" }
                            }
                        ]
                    }
                },
                { "id": 20 }
            ]
        }"#;

        let playlist: ApiPlaylist = serde_json::from_str(json).expect("valid playlist JSON");
        assert_eq!(playlist.tracks.len(), 2);
        assert!(playlist.tracks[0].is_hydrated());
        assert!(!playlist.tracks[1].is_hydrated());

        let mut iter = playlist.tracks.into_iter();
        let t0 = iter.next().expect("first").into_track().expect("hydrated");
        assert_eq!(t0.id, 10);
        assert_eq!(t0.artist, "Artist A");
        assert_eq!(t0.duration_ms, 180000);
        assert_eq!(
            t0.artwork_url.as_deref(),
            Some("https://i1.sndcdn.com/avatars-a.jpg")
        );
        assert_eq!(t0.transcodings.len(), 1);
        assert_eq!(t0.transcodings[0].protocol, StreamProtocol::Hls);

        let t1 = iter.next().expect("second");
        assert_eq!(t1.id, 20);
        assert!(t1.into_track().is_none());
    }

    #[test]
    fn parses_search_queries_suggestions_with_dedup_and_vietnamese() {
        let json = r#"{
            "collection": [
                { "output": "  sơn tùng mtp  ", "query": "sơn tùng" },
                { "output": "Sơn Tùng MTP" },
                { "output": "" },
                { "output": "   " },
                { "output": "lofi chill beats" },
                { "output": "đen vâu" },
                { "output": "extra ignored item" }
            ]
        }"#
        .as_bytes();

        let parsed = parse_search_suggestions_json(json, 3).expect("valid suggestions JSON");
        assert_eq!(
            parsed,
            vec![
                "sơn tùng mtp".to_string(),
                "lofi chill beats".to_string(),
                "đen vâu".to_string(),
            ]
        );
    }

    #[test]
    fn parses_related_tracks_search_users_and_search_playlists_json() {
        let related_json = r#"{
            "collection": [
                {
                    "id": 401,
                    "title": "Related Vibes",
                    "user": { "id": 7, "username": "Vibe Maker", "avatar_url": "https://i1.sndcdn.com/av7.jpg" },
                    "duration": 215000,
                    "artwork_url": "https://i1.sndcdn.com/art401.jpg",
                    "permalink_url": "https://soundcloud.com/vibemaker/related-vibes",
                    "media": {
                        "transcodings": [
                            {
                                "url": "https://api-v2.soundcloud.com/media/401",
                                "snipped": false,
                                "quality": "sq",
                                "format": { "protocol": "progressive", "mime_type": "audio/mpeg" }
                            }
                        ]
                    }
                },
                { "id": 402 }
            ]
        }"#;
        let related: ApiTrackCollection =
            serde_json::from_str(related_json).expect("related collection JSON");
        let related_tracks: Vec<Track> = related
            .collection
            .into_iter()
            .filter_map(ApiTrack::into_track)
            .collect();
        assert_eq!(related_tracks.len(), 1);
        assert_eq!(related_tracks[0].id, 401);
        assert_eq!(related_tracks[0].artist, "Vibe Maker");

        let users_json = r#"{
            "collection": [
                {
                    "id": 501,
                    "username": "Sơn Tùng M-TP",
                    "avatar_url": "https://i1.sndcdn.com/av501.jpg",
                    "permalink_url": "https://soundcloud.com/sontungmtp",
                    "followers_count": 1200000,
                    "track_count": 42
                },
                { "id": 502, "username": "   " }
            ]
        }"#;
        let users: ApiUserCollection =
            serde_json::from_str(users_json).expect("users collection JSON");
        let artists: Vec<ArtistSummary> = users
            .collection
            .into_iter()
            .filter_map(ApiUser::into_artist_summary)
            .collect();
        assert_eq!(
            artists,
            vec![ArtistSummary {
                id: 501,
                username: "Sơn Tùng M-TP".to_string(),
                avatar_url: Some("https://i1.sndcdn.com/av501.jpg".to_string()),
                permalink_url: "https://soundcloud.com/sontungmtp".to_string(),
                followers_count: 1_200_000,
                track_count: 42,
            }]
        );

        let playlists_json = r#"{
            "collection": [
                {
                    "id": 601,
                    "title": "Midnight Lofi",
                    "user": { "id": 10, "username": "Curator" },
                    "artwork_url": "https://i1.sndcdn.com/pl601.jpg",
                    "permalink_url": "https://soundcloud.com/curator/sets/midnight-lofi",
                    "track_count": 18,
                    "is_album": false
                },
                {
                    "id": 602,
                    "title": "Debut Album",
                    "user": { "id": 11, "username": "Band", "avatar_url": "https://i1.sndcdn.com/band.jpg" },
                    "artwork_url": null,
                    "permalink_url": "https://soundcloud.com/band/sets/debut",
                    "track_count": 9,
                    "set_type": "album"
                }
            ]
        }"#;
        let playlists: ApiPlaylistCollection =
            serde_json::from_str(playlists_json).expect("playlists collection JSON");
        let summaries: Vec<PlaylistSummary> = playlists
            .collection
            .into_iter()
            .filter_map(ApiPlaylist::into_playlist_summary)
            .collect();
        assert_eq!(summaries.len(), 2);
        assert!(!summaries[0].is_album);
        assert_eq!(summaries[0].track_count, 18);
        assert!(summaries[1].is_album);
        assert_eq!(
            summaries[1].artwork_url.as_deref(),
            Some("https://i1.sndcdn.com/band.jpg")
        );
    }

    #[test]
    fn parses_and_downsamples_soundcloud_waveform_json() {
        let json = br#"{"width":1800,"height":140,"samples":[0,4,70,140,28,0,112,56]}"#;
        let bars = parse_and_downsample_waveform(json, 4).expect("waveform json");
        assert_eq!(bars.len(), 4);
        assert!(bars.iter().all(|&v| (0.08..=1.0).contains(&v)));
        assert!(bars[1] > bars[3]);
        assert!(bars[3] > bars[0]);
        assert_eq!(bars[0], 0.08);

        let empty = parse_and_downsample_waveform(br#"{"height":140,"samples":[]}"#, 128)
            .expect("empty samples");
        assert!(empty.is_empty());

        let track_json = r#"{
            "id": 999,
            "title": "Wave Track",
            "user": { "id": 1, "username": "Artist" },
            "duration": 120000,
            "waveform_url": "https://wave.sndcdn.com/abc_m.json",
            "permalink_url": "https://soundcloud.com/a/b",
            "media": { "transcodings": [] }
        }"#;
        let api_track: ApiTrack = serde_json::from_str(track_json).expect("track json");
        let track = api_track.into_track().expect("hydrated track");
        assert_eq!(
            track.waveform_url.as_deref(),
            Some("https://wave.sndcdn.com/abc_m.json")
        );
    }

    #[test]
    fn fetch_tracks_by_ids_search_all_and_explore_recommendations() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("tokio runtime");

        rt.block_on(async {
            let listener = TcpListener::bind("127.0.0.1:0")
                .await
                .expect("bind mock server");
            let addr = listener.local_addr().expect("addr");
            let srv_cancel = CancellationToken::new();
            let srv_cancel_bg = srv_cancel.clone();

            let track_json = |id: u64, title: &str| -> String {
                format!(
                    r#"{{"id":{id},"title":"{title}","user":{{"id":1,"username":"Bông Artist"}},"duration":180000,"artwork_url":"https://art/{id}.jpg","waveform_url":"https://wave/{id}.json","permalink_url":"https://soundcloud.com/a/{id}","media":{{"transcodings":[]}}}}"#
                )
            };

            tokio::spawn(async move {
                loop {
                    let accepted = tokio::select! {
                        _ = srv_cancel_bg.cancelled() => break,
                        res = listener.accept() => res,
                    };
                    let Ok((mut sock, _)) = accepted else {
                        break;
                    };
                    tokio::spawn(async move {
                        let mut buf = [0u8; 2048];
                        let Ok(n) = sock.read(&mut buf).await else {
                            return;
                        };
                        if n == 0 {
                            return;
                        }
                        let req = String::from_utf8_lossy(&buf[..n]);
                        let path = req
                            .lines()
                            .next()
                            .and_then(|l| l.split_whitespace().nth(1))
                            .unwrap_or("/");

                        let (status, body) = if path.starts_with("/tracks?") {
                            (
                                "200 OK",
                                format!("[{},{}]", track_json(10, "Ten"), track_json(20, "Twenty")),
                            )
                        } else if path.starts_with("/search/tracks?") {
                            (
                                "200 OK",
                                format!(
                                    r#"{{"collection":[{},{}]}}"#,
                                    track_json(100, "Top Hit"),
                                    track_json(100, "Top Hit Dup")
                                ),
                            )
                        } else if path.starts_with("/search/users?") {
                            (
                                "200 OK",
                                r#"{"collection":[{"id":5,"username":"User Five","followers_count":10,"track_count":2}]}"#.to_string(),
                            )
                        } else if path.starts_with("/search/playlists?") {
                            // Simulate partial sub-call failure on playlists to verify graceful degradation.
                            ("500 Internal Server Error", "oops".to_string())
                        } else if path.starts_with("/tracks/1/related?") {
                            (
                                "200 OK",
                                format!(
                                    r#"{{"collection":[{},{},{}]}}"#,
                                    track_json(1, "Seed 1"),
                                    track_json(201, "Rec A"),
                                    track_json(202, "Rec Shared")
                                ),
                            )
                        } else if path.starts_with("/tracks/2/related?") {
                            (
                                "200 OK",
                                format!(
                                    r#"{{"collection":[{},{}]}}"#,
                                    track_json(202, "Rec Shared"),
                                    track_json(203, "Rec B")
                                ),
                            )
                        } else {
                            ("404 Not Found", "{}".to_string())
                        };

                        let resp = format!(
                            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                            body.len()
                        );
                        let _ = sock.write_all(resp.as_bytes()).await;
                    });
                }
            });

            let db = Db::open_in_memory().expect("in-memory db");
            db.set_cached_client_id("ValidCachedClientIdToken1234567890")
                .expect("seed client_id");
            let sc = ScClient::new_with_api_base(db, format!("http://{addr}")).expect("sc client");
            let cancel = CancellationToken::new();

            // 1. Batch fetch by IDs deduplicates input IDs and hydrates tracks.
            let fetched = sc
                .fetch_tracks_by_ids(&[10, 20, 10], &cancel)
                .await
                .expect("fetch_tracks_by_ids");
            assert_eq!(fetched.iter().map(|t| t.id).collect::<Vec<_>>(), vec![10, 20]);
            assert_eq!(
                fetched[0].artwork_url.as_deref(),
                Some("https://art/10.jpg")
            );

            // 2. search_all runs tracks+users+playlists concurrently and degrades gracefully if playlists 500s.
            let unified = sc.search_all("vinahouse", &cancel).await.expect("search_all");
            assert_eq!(unified.top_track.as_ref().map(|t| t.id), Some(100));
            assert_eq!(unified.tracks.len(), 2);
            assert_eq!(unified.artists.len(), 1);
            assert!(unified.playlists.is_empty());

            // 3. fetch_vibe_tracks deduplicates tracks & ExploreVibe presets are non-empty.
            assert_eq!(crate::models::ExploreVibe::presets().len(), 6);
            let vibe_tracks = sc
                .fetch_vibe_tracks(crate::models::ExploreVibe::presets()[0].query, 5, &cancel)
                .await
                .expect("fetch_vibe_tracks");
            assert_eq!(vibe_tracks.iter().map(|t| t.id).collect::<Vec<_>>(), vec![100]);

            // 4. fetch_home_recommendations pulls from up to 2 seeds and deduplicates seeds/overlaps.
            let recs = sc
                .fetch_home_recommendations(&[1, 2, 3], 10, &cancel)
                .await
                .expect("fetch_home_recommendations");
            assert_eq!(
                recs.iter().map(|t| t.id).collect::<Vec<_>>(),
                vec![202, 201, 203]
            );

            srv_cancel.cancel();
        });
    }

    #[test]
    fn deserializes_transcoding_preset_and_refreshes_client_id_on_401_and_403() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let track_json = r#"{
            "id": 77,
            "title": "Preset Track",
            "user": { "id": 1, "username": "Artist" },
            "duration": 180000,
            "permalink_url": "https://soundcloud.com/a/77",
            "media": {
                "transcodings": [
                    {
                        "url": "https://api-v2.soundcloud.com/media/77/aac",
                        "snipped": false,
                        "quality": "sq",
                        "preset": "aac_160k",
                        "format": { "protocol": "hls", "mime_type": "audio/mp4; codecs=\"mp4a.40.2\"" }
                    }
                ]
            }
        }"#;
        let api_track: ApiTrack = serde_json::from_str(track_json).expect("api track");
        let track = api_track.into_track().expect("track");
        assert_eq!(track.transcodings[0].preset.as_deref(), Some("aac_160k"));

        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("tokio runtime");

        rt.block_on(async {
            let listener = TcpListener::bind("127.0.0.1:0")
                .await
                .expect("bind mock server");
            let addr = listener.local_addr().expect("addr");
            let srv_cancel = CancellationToken::new();
            let srv_cancel_bg = srv_cancel.clone();
            let hits = Arc::new(AtomicUsize::new(0));
            let hits_srv = Arc::clone(&hits);

            tokio::spawn(async move {
                loop {
                    let accepted = tokio::select! {
                        _ = srv_cancel_bg.cancelled() => break,
                        res = listener.accept() => res,
                    };
                    let Ok((mut sock, _)) = accepted else {
                        break;
                    };
                    let hits_c = Arc::clone(&hits_srv);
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
                            hits_c.fetch_add(1, Ordering::SeqCst);

                            let (status, body) = if path.starts_with("/t401") {
                                if path.contains("client_id=FreshClientIdAfterRefresh00001") {
                                    ("200 OK", r#"{"url":"https://cdn.example.com/ok_401.m3u8"}"#)
                                } else {
                                    ("401 Unauthorized", "{}")
                                }
                            } else if path.starts_with("/t403") {
                                if path.contains("client_id=FreshClientIdAfterRefresh00002") {
                                    ("200 OK", r#"{"url":"https://cdn.example.com/ok_403.m3u8"}"#)
                                } else {
                                    ("403 Forbidden", "{}")
                                }
                            } else {
                                ("403 Forbidden", "{}")
                            };

                            let resp = format!(
                                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                                body.len()
                            );
                            if sock.write_all(resp.as_bytes()).await.is_err() {
                                break;
                            }
                        }
                    });
                }
            });

            let cancel = CancellationToken::new();

            // 1. 401 -> refresh_client_id -> retry once -> 200 OK
            let db1 = Db::open_in_memory().expect("db1");
            db1.set_cached_client_id("StaleClientIdToken1234567890abcd")
                .expect("seed");
            let sc1 = ScClient::new_with_api_base(db1.clone(), format!("http://{addr}"))
                .expect("sc1")
                .with_test_refresh_client_id("FreshClientIdAfterRefresh00001");
            let t401 = Transcoding {
                url: format!("http://{addr}/t401"),
                protocol: StreamProtocol::Hls,
                mime_type: r#"audio/mp4; codecs="mp4a.40.2""#.into(),
                quality: "sq".into(),
                preset: Some("aac_160k".into()),
                snipped: false,
            };
            let info1 = sc1
                .resolve_transcoding_stream_url(&t401, &cancel)
                .await
                .expect("401 resolve ok")
                .expect("should succeed after refresh");
            assert_eq!(info1.url, "https://cdn.example.com/ok_401.m3u8");
            assert_eq!(info1.preset.as_deref(), Some("aac_160k"));
            assert_eq!(
                db1.get_cached_client_id(CLIENT_ID_TTL_SECS).unwrap().as_deref(),
                Some("FreshClientIdAfterRefresh00001")
            );

            // 2. 403 -> refresh_client_id -> retry once -> 200 OK
            let db2 = Db::open_in_memory().expect("db2");
            db2.set_cached_client_id("StaleClientIdToken1234567890efgh")
                .expect("seed");
            let sc2 = ScClient::new_with_api_base(db2, format!("http://{addr}"))
                .expect("sc2")
                .with_test_refresh_client_id("FreshClientIdAfterRefresh00002");
            let t403 = Transcoding {
                url: format!("http://{addr}/t403"),
                protocol: StreamProtocol::Hls,
                mime_type: r#"audio/mp4; codecs="mp4a.40.2""#.into(),
                quality: "sq".into(),
                preset: Some("aac_160k".into()),
                snipped: false,
            };
            let info2 = sc2
                .resolve_transcoding_stream_url(&t403, &cancel)
                .await
                .expect("403 resolve ok")
                .expect("should succeed after refresh");
            assert_eq!(info2.url, "https://cdn.example.com/ok_403.m3u8");

            // 3. Still 403 after single retry -> Ok(None) without looping
            let hits_before = hits.load(Ordering::SeqCst);
            let t_fail = Transcoding {
                url: format!("http://{addr}/t_always_403"),
                protocol: StreamProtocol::Hls,
                mime_type: "audio/mpeg".into(),
                quality: "sq".into(),
                preset: Some("mp3_0_0".into()),
                snipped: false,
            };
            let info3 = sc2
                .resolve_transcoding_stream_url(&t_fail, &cancel)
                .await
                .expect("persistent 403 yields Ok(None)");
            assert!(info3.is_none());
            assert_eq!(hits.load(Ordering::SeqCst) - hits_before, 2);

            srv_cancel.cancel();
        });
    }

    #[test]
    fn http_and_artwork_clients_share_single_reqwest_instance() {
        let db = Db::open_in_memory().expect("in-memory db");
        let sc = ScClient::new(db).expect("ScClient");
        assert!(
            std::ptr::eq(sc.http_client(), sc.artwork_http_client()),
            "API and artwork requests must share one reqwest::Client and TLS root store"
        );
    }

    #[test]
    fn auto_vibe_backfill_reaches_15_plus_deduped_playable_tracks_when_first_page_yields_3() {
        let make_track = |id: u64, snipped: bool, has_stream: bool| Track {
            id,
            title: format!("Track {id}"),
            artist: "Bông".into(),
            duration_ms: 180_000,
            artwork_url: None,
            waveform_url: None,
            permalink_url: format!("https://soundcloud.com/bong/{id}"),
            transcodings: if has_stream {
                vec![Transcoding {
                    url: format!("https://api-v2.soundcloud.com/media/{id}"),
                    protocol: StreamProtocol::Progressive,
                    mime_type: "audio/mpeg".into(),
                    quality: "sq".into(),
                    preset: None,
                    snipped,
                }]
            } else {
                Vec::new()
            },
        };

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("rt");

        let mut call_count = 0usize;
        let existing_ids: HashSet<u64> = [1, 50].into_iter().collect();
        let history_ids: HashSet<u64> = [99, 100].into_iter().collect();

        let (backfilled, first_raw) = rt
            .block_on(fetch_auto_vibe_backfill(
                1,
                &existing_ids,
                &history_ids,
                0,
                &[],
                |seed, limit| {
                    call_count += 1;
                    assert_eq!(limit, AUTO_VIBE_RELATED_LIMIT);
                    async move {
                        let tracks = match seed {
                            // First page: only 3 valid fresh tracks (10, 11, 12); rest are duplicates,
                            // history collisions, 30s snipped previews, or non-streamable.
                            1 => vec![
                                make_track(1, false, true),   // existing seed
                                make_track(50, false, true),  // existing queue
                                make_track(99, false, true),  // recent history
                                make_track(200, true, true),  // 30s preview -> skip
                                make_track(201, false, false), // non-streamable -> skip
                                make_track(10, false, true),
                                make_track(10, false, true),  // duplicate
                                make_track(11, false, true),
                                make_track(12, false, true),
                            ],
                            // Hop 1 from track 10: adds 8 valid tracks (13..=20) -> total 11 (< 15)
                            10 => (13..=20)
                                .map(|id| make_track(id, false, true))
                                .chain(std::iter::once(make_track(202, true, true)))
                                .collect(),
                            // Hop 2 from track 11: adds 8 valid tracks (21..=28) -> stops within 15..=20
                            11 => (21..=28).map(|id| make_track(id, false, true)).collect(),
                            _ => Vec::new(),
                        };
                        Ok(tracks)
                    }
                },
            ))
            .expect("backfill succeeds");

        assert_eq!(call_count, 3); // primary + 2 bounded hops
        assert_eq!(first_raw.len(), 9);
        assert!(backfilled.len() >= AUTO_VIBE_MIN_UPCOMING);
        assert!(backfilled.len() <= AUTO_VIBE_MAX_UPCOMING);
        let ids: Vec<u64> = backfilled.iter().map(|t| t.id).collect();
        let unique: HashSet<u64> = ids.iter().copied().collect();
        assert_eq!(ids.len(), unique.len());
        assert!(!unique.contains(&1));
        assert!(!unique.contains(&50));
        assert!(!unique.contains(&99));
        assert!(!unique.contains(&200));
        assert!(!unique.contains(&201));
        assert!(!unique.contains(&202));
    }

    #[test]
    fn vibe_affinity_ranks_vietmix_long_sets_above_short_melodic_techno_and_standard_above_mixes() {
        let make_track = |id: u64, title: &str, artist: &str, duration_ms: u64| Track {
            id,
            title: title.into(),
            artist: artist.into(),
            duration_ms,
            artwork_url: None,
            waveform_url: None,
            permalink_url: format!("https://soundcloud.com/bong/{id}"),
            transcodings: vec![Transcoding {
                url: format!("https://api-v2.soundcloud.com/media/{id}"),
                protocol: StreamProtocol::Progressive,
                mime_type: "audio/mpeg".into(),
                quality: "sq".into(),
                preset: None,
                snipped: false,
            }],
        };

        // Case A: 1-hour Vietnamese Vietmix seeds rank long Vietmix strictly above short English Melodic Techno.
        let seed_a1 = make_track(1001, "Nonstop Vietmix Cực Căng 2025", "DJ Bông", 3_600_000);
        let seed_a2 = make_track(1002, "Vinahouse Bay Phòng Remix", "DJ Việt", 3_200_000);
        record_track_vibe_snapshot(&seed_a1, Some("Vietmix"), Some("vietmix vinahouse nonstop"));
        record_track_vibe_snapshot(&seed_a2, Some("Vinahouse"), Some("vietmix nhac bay"));

        let cand_vietmix = make_track(2001, "Set Nhạc Sàn Vietmix Nonstop", "DJ Minh", 3_400_000);
        let cand_techno = make_track(
            2002,
            "Afterlife Melodic Techno Sunset",
            "Berlin Club",
            195_000,
        );
        record_track_vibe_snapshot(&cand_vietmix, Some("Vietmix"), Some("vietmix nonstop"));
        record_track_vibe_snapshot(&cand_techno, Some("Melodic Techno"), Some("techno house"));

        let seeds_a = vec![
            VibeProfile::from_track(&seed_a1, track_vibe_meta(seed_a1.id).as_ref()),
            VibeProfile::from_track(&seed_a2, track_vibe_meta(seed_a2.id).as_ref()),
        ];
        let s_viet = score_vibe_candidate(&seeds_a, &cand_vietmix, track_vibe_meta(2001).as_ref());
        let s_tech = score_vibe_candidate(&seeds_a, &cand_techno, track_vibe_meta(2002).as_ref());
        assert!(
            s_viet > s_tech + 80.0,
            "Vietnamese long-set Vietmix ({s_viet}) must strictly beat short Melodic Techno ({s_tech})"
        );

        // Case B: 3-4m standard song seeds rank standard songs strictly above 1-hour mixes.
        let seed_b = make_track(1003, "Chiều Hôm Ấy Ballad", "Ca Sĩ Indie", 215_000);
        let cand_song = make_track(2003, "Mưa Rơi Lặng Thầm Acoustic", "Indie Việt", 210_000);
        let cand_mix = make_track(2004, "1 Hour Nonstop Club Mixtape", "Club DJ", 3_600_000);
        let seeds_b = vec![VibeProfile::from_track(&seed_b, None)];
        let s_song = score_vibe_candidate(&seeds_b, &cand_song, None);
        let s_mix = score_vibe_candidate(&seeds_b, &cand_mix, None);
        assert!(
            s_song > s_mix + 60.0,
            "Standard 3-4m song ({s_song}) must strictly beat 1-hour mix ({s_mix})"
        );

        // Case C: Multi-seed backfill blends 2-3 seeds, puts high-affinity Vietmix first, filters
        // snipped/unstreamable, and targets 15..=20 upcoming tracks.
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("rt");
        let existing_ids: HashSet<u64> = [seed_a1.id, seed_a2.id].into_iter().collect();
        let history_ids = HashSet::new();
        let (ranked, _) = rt
            .block_on(fetch_auto_vibe_backfill_with_seeds(
                &[seed_a1.clone(), seed_a2.clone()],
                &existing_ids,
                &history_ids,
                0,
                &[],
                |seed_id, _| {
                    let c_tech = cand_techno.clone();
                    let c_viet = cand_vietmix.clone();
                    async move {
                        let mut out = Vec::new();
                        if seed_id == 1001 {
                            out.push(c_tech); // API puts off-vibe techno first!
                            for i in 0..10_u64 {
                                out.push(make_track(
                                    3000 + i,
                                    &format!("Vietmix Nonstop Vol {i}"),
                                    "DJ Việt",
                                    2_700_000 + i * 10_000,
                                ));
                            }
                            let mut snipped = make_track(3999, "Preview Vietmix", "DJ", 3_000_000);
                            snipped.transcodings[0].snipped = true;
                            out.push(snipped);
                        } else if seed_id == 1002 {
                            out.push(c_viet);
                            for i in 0..10_u64 {
                                out.push(make_track(
                                    4000 + i,
                                    &format!("Vinahouse Remix Tập {i}"),
                                    "DJ Bông",
                                    2_400_000 + i * 10_000,
                                ));
                            }
                        }
                        Ok(out)
                    }
                },
            ))
            .expect("multi-seed backfill");

        assert!(ranked.len() >= AUTO_VIBE_MIN_UPCOMING && ranked.len() <= AUTO_VIBE_MAX_UPCOMING);
        assert_ne!(ranked[0].id, 2002, "off-vibe Melodic Techno must not rank first");
        assert!(!ranked.iter().any(|t| t.id == 3999));
        let pos_viet = ranked.iter().position(|t| t.id == 2001).expect("vietmix included");
        let pos_tech = ranked.iter().position(|t| t.id == 2002);
        if let Some(pt) = pos_tech {
            assert!(pos_viet < pt, "Vietmix ({pos_viet}) must outrank Melodic Techno ({pt})");
        }
    }
}
