pub mod client_id;
pub mod stream;

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use futures_util::stream::{self as fut_stream, StreamExt};
use reqwest::StatusCode;
use serde::Deserialize;
use tokio::sync::{Mutex, RwLock};
use tokio_util::sync::CancellationToken;
use tracing::{debug, warn};

use crate::auth::{AuthCredentials, SecretToken};
use crate::db::{Db, DbError};
use crate::models::{
    AccountProfile, ArtistProfile, ArtistSummary, ChartKind, ExploreGenre, FeedEntryKind, FeedItem,
    HlsSegment, MixedSelection, PagedResult, PlaylistRawLoad, PlaylistSummary, ResolvedResource,
    StreamInfo, StreamProtocol, Track, Transcoding, UnifiedSearchResults,
    normalize_soundcloud_artwork_opt, stable_urn_id,
};

pub const CLIENT_ID_TTL_SECS: i64 = 86_400;
pub const AUTO_VIBE_RELATED_LIMIT: usize = 30;
pub const AUTO_VIBE_MIN_UPCOMING: usize = 15;
pub const AUTO_VIBE_MAX_UPCOMING: usize = 20;
pub const AUTO_VIBE_MAX_BACKFILL_HOPS: usize = 2;
pub const LONG_SET_THRESHOLD_MS: u64 = 15 * 60 * 1_000;
pub const HYDRATE_BATCH_SIZE: usize = 50;
const MAX_HYDRATE_CONCURRENCY: usize = 3;
const TRACK_VIBE_CACHE_CAP: usize = 256;
const MAX_API_RESPONSE_BYTES: usize = 16 * 1024 * 1024;
const MAX_INITIAL_READ_CAP: usize = 256 * 1024;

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
    pub playback_count: Option<u64>,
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
                playback_count: None,
            },
        },
    );
}

pub fn record_track_playback_count(track_id: u64, count: u64) {
    let Ok(mut cache) = vibe_cache().lock() else {
        return;
    };
    if let Some(entry) = cache.by_id.get_mut(&track_id) {
        entry.meta.playback_count = Some(count);
    }
}

pub fn track_playback_count(track_id: u64) -> Option<u64> {
    let cache = vibe_cache().lock().ok()?;
    cache.by_id.get(&track_id).and_then(|e| e.meta.playback_count)
}

pub fn is_playable_track(track: &Track) -> bool {
    !track.transcodings.is_empty()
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
const SOUNDCLOUD_ORIGIN: &str = "https://soundcloud.com";
const SOUNDCLOUD_REFERER: &str = "https://soundcloud.com/";
const SOUNDCLOUD_MUTATION_ACCEPT: &str = "application/json, text/javascript, */*; q=0.01";
const DEFAULT_APP_VERSION: &str = "1734350892";
const MAX_ASSET_SCRIPTS_TO_SCAN: usize = 8;
/// Tight connect/API/chunk timeouts so stalled endpoints fail fast and cannot hang switches.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(4);
const API_REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
const CHUNK_STALL_TIMEOUT: Duration = Duration::from_secs(5);
pub(crate) const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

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
    #[error("SoundCloud OAuth session expired or unauthorized")]
    Unauthorized,
    #[error("Database error: {0}")]
    Db(#[from] DbError),
}

pub type ScApiError = ScError;

#[derive(Clone)]
pub struct ScClient {
    http: reqwest::Client,
    db: Db,
    api_base: String,
    client_id: Arc<RwLock<Option<String>>>,
    app_version: Arc<RwLock<String>>,
    oauth_credentials: Arc<std::sync::RwLock<Option<(u64, AuthCredentials)>>>,
    next_oauth_gen: Arc<AtomicU64>,
    expired_oauth_gen: Arc<AtomicU64>,
    refresh_lock: Arc<Mutex<()>>,
    discovered_system_urns: Arc<RwLock<Option<Vec<String>>>>,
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
        let base_parsed = reqwest::Url::parse(&api_base).ok();
        let oauth_credentials: Arc<std::sync::RwLock<Option<(u64, AuthCredentials)>>> =
            Arc::new(std::sync::RwLock::new(None));
        let redirect_policy = reqwest::redirect::Policy::custom(move |attempt| {
            if attempt.previous().len() >= 10 {
                return attempt.error("too many redirects");
            }
            // Reject cross-host redirects off OAuth-scoped API hosts unconditionally so a concurrent
            // sign-out can never allow an in-flight authenticated request to redirect off-host.
            if attempt
                .previous()
                .iter()
                .any(|u| is_allowed_oauth_url(u, base_parsed.as_ref()))
                && !is_allowed_oauth_url(attempt.url(), base_parsed.as_ref())
            {
                return attempt.error("blocked cross-host redirect from OAuth API host");
            }
            let carries_client_id = attempt
                .previous()
                .iter()
                .any(|u| u.query_pairs().any(|(k, _)| k == "client_id"))
                || attempt
                    .url()
                    .query_pairs()
                    .any(|(k, _)| k == "client_id");
            if carries_client_id
                && !is_allowed_sc_api_url(attempt.url(), base_parsed.as_ref())
                && !(cfg!(test)
                    && matches!(attempt.url().scheme(), "http" | "https")
                    && attempt.url().host_str() == Some("127.0.0.1"))
            {
                return attempt.stop();
            }
            if validate_media_url(attempt.url().as_str(), base_parsed.as_ref()).is_err() {
                return attempt.error("blocked redirect to untrusted host");
            }
            attempt.follow()
        });
        let http = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .redirect(redirect_policy)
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
            app_version: Arc::new(RwLock::new(DEFAULT_APP_VERSION.to_string())),
            oauth_credentials,
            next_oauth_gen: Arc::new(AtomicU64::new(1)),
            expired_oauth_gen: Arc::new(AtomicU64::new(0)),
            refresh_lock: Arc::new(Mutex::new(())),
            discovered_system_urns: Arc::new(RwLock::new(None)),
            #[cfg(test)]
            test_refresh_client_id: None,
        })
    }

    pub fn set_auth_credentials(&self, creds: AuthCredentials) {
        let gen_id = self.next_oauth_gen.fetch_add(1, Ordering::AcqRel);
        if let Ok(mut guard) = self.oauth_credentials.write() {
            *guard = Some((gen_id, creds));
        }
        self.expired_oauth_gen.store(0, Ordering::Release);
    }

    pub fn set_oauth_token(&self, token: SecretToken) {
        self.set_auth_credentials(AuthCredentials::new(token, None));
    }

    pub fn clear_oauth_token(&self) {
        if let Ok(mut guard) = self.oauth_credentials.write() {
            *guard = None;
        }
        self.expired_oauth_gen.store(0, Ordering::Release);
    }

    pub fn is_authenticated(&self) -> bool {
        self.oauth_credentials
            .read()
            .map(|g| g.is_some())
            .unwrap_or(false)
    }

    /// Returns `true` once when any endpoint received HTTP 401 for the currently active OAuth token.
    pub fn take_session_expired(&self) -> bool {
        let current_gen = self
            .oauth_credentials
            .read()
            .ok()
            .and_then(|g| g.as_ref().map(|(id, _)| *id));
        let Some(cur) = current_gen else {
            return false;
        };
        self.expired_oauth_gen
            .compare_exchange(cur, 0, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }

    fn current_auth_credentials(&self) -> Option<(u64, AuthCredentials)> {
        self.oauth_credentials.read().ok().and_then(|g| g.clone())
    }

    fn current_datadome_cookie(&self) -> Option<SecretToken> {
        self.oauth_credentials
            .read()
            .ok()
            .and_then(|g| g.as_ref().and_then(|(_, creds)| creds.datadome.clone()))
    }

    fn mark_oauth_expired(&self, req_gen: u64) {
        let current_gen = self
            .oauth_credentials
            .read()
            .ok()
            .and_then(|g| g.as_ref().map(|(id, _)| *id));
        if current_gen == Some(req_gen) {
            self.expired_oauth_gen.store(req_gen, Ordering::Release);
        }
    }

    pub fn http_client(&self) -> &reqwest::Client {
        &self.http
    }

    pub fn artwork_http_client(&self) -> &reqwest::Client {
        &self.http
    }

    pub fn api_base(&self) -> &str {
        &self.api_base
    }

    /// Validates an outbound media/HLS/cover URL against allowed SoundCloud/CDN HTTPS hosts
    /// or the configured `api_base` (used by unit tests with local mock HTTP servers).
    pub fn is_allowed_media_url(&self, raw: &str) -> Result<reqwest::Url, ScError> {
        let api_base = reqwest::Url::parse(&self.api_base).ok();
        validate_media_url(raw, api_base.as_ref())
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
        if let Some(ver) = client_id::extract_app_version_from_html(&html) {
            *self.app_version.write().await = ver;
        }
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

    async fn send_request(
        &self,
        method: reqwest::Method,
        url: reqwest::Url,
        cancel: &CancellationToken,
    ) -> Result<(reqwest::Response, Option<u64>), ScError> {
        if cancel.is_cancelled() {
            return Err(ScError::Cancelled);
        }
        let api_base = reqwest::Url::parse(&self.api_base).ok();
        let mut req = self.http.request(method, url.clone());
        let sent_oauth_gen = if is_allowed_oauth_url(&url, api_base.as_ref()) {
            if let Some((gen_id, creds)) = self.current_auth_credentials() {
                req = req.header(
                    reqwest::header::AUTHORIZATION,
                    format!("OAuth {}", creds.oauth_token.as_str()),
                );
                Some(gen_id)
            } else {
                None
            }
        } else {
            None
        };
        tokio::select! {
            biased;
            _ = cancel.cancelled() => Err(ScError::Cancelled),
            res = tokio::time::timeout(API_REQUEST_TIMEOUT, req.send()) => {
                match res {
                    Ok(inner) => Ok((inner?, sent_oauth_gen)),
                    Err(_) => Err(ScError::Timeout),
                }
            }
        }
    }

    async fn send_get(
        &self,
        url: reqwest::Url,
        cancel: &CancellationToken,
    ) -> Result<reqwest::Response, ScError> {
        let (resp, _) = self.send_request(reqwest::Method::GET, url, cancel).await?;
        Ok(resp)
    }

    async fn fetch_api_bytes(
        &self,
        base_url: &str,
        params: &[(&str, &str)],
        cancel: &CancellationToken,
    ) -> Result<Vec<u8>, ScError> {
        let client_id = self.get_client_id(cancel).await?;
        let url = build_url_preserving_client_id(base_url, params, &client_id)?;
        let (resp, sent_oauth_gen) = self.send_request(reqwest::Method::GET, url, cancel).await?;

        if let Some(req_gen) = sent_oauth_gen {
            if resp.status() == StatusCode::UNAUTHORIZED {
                self.mark_oauth_expired(req_gen);
                return Err(ScError::Unauthorized);
            }
        }

        let resp = if matches!(
            resp.status(),
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN
        ) {
            let fresh_id = self.refresh_client_id(&client_id, cancel).await?;
            let retry_url = build_url_preserving_client_id(base_url, params, &fresh_id)?;
            let (retry_resp, retry_oauth_gen) =
                self.send_request(reqwest::Method::GET, retry_url, cancel).await?;
            if let Some(req_gen) = retry_oauth_gen {
                if retry_resp.status() == StatusCode::UNAUTHORIZED {
                    self.mark_oauth_expired(req_gen);
                    return Err(ScError::Unauthorized);
                }
            }
            retry_resp
        } else {
            resp
        };

        let status = resp.status();
        let bytes = read_bytes(resp, cancel).await?;
        if !status.is_success() {
            let msg = String::from_utf8_lossy(&bytes).into_owned();
            return Err(ScError::ApiStatus(status.as_u16(), msg));
        }

        Ok(bytes)
    }

    async fn send_mutation_request(
        &self,
        method: reqwest::Method,
        url: reqwest::Url,
        datadome: Option<&SecretToken>,
        cancel: &CancellationToken,
    ) -> Result<(reqwest::Response, Option<u64>), ScError> {
        if cancel.is_cancelled() {
            return Err(ScError::Cancelled);
        }
        let api_base = reqwest::Url::parse(&self.api_base).ok();
        if !is_allowed_oauth_url(&url, api_base.as_ref()) {
            return Err(ScError::InvalidUrl);
        }
        let Some((gen_id, creds)) = self.current_auth_credentials() else {
            return Err(ScError::Unauthorized);
        };
        let mut req = self
            .http
            .request(method.clone(), url)
            .header(
                reqwest::header::AUTHORIZATION,
                format!("OAuth {}", creds.oauth_token.as_str()),
            )
            .header(reqwest::header::ORIGIN, SOUNDCLOUD_ORIGIN)
            .header(reqwest::header::REFERER, SOUNDCLOUD_REFERER)
            .header(reqwest::header::ACCEPT, SOUNDCLOUD_MUTATION_ACCEPT)
            .header("Sec-Fetch-Site", "same-site")
            .header("Sec-Fetch-Mode", "cors")
            .header("Sec-Fetch-Dest", "empty");
        if let Some(dd) = datadome {
            req = req.header(
                reqwest::header::COOKIE,
                format!("datadome={}", dd.as_str()),
            );
        }
        if method == reqwest::Method::PUT {
            req = req
                .header(reqwest::header::CONTENT_LENGTH, "0")
                .body(Vec::<u8>::new());
        }
        tokio::select! {
            biased;
            _ = cancel.cancelled() => Err(ScError::Cancelled),
            res = tokio::time::timeout(API_REQUEST_TIMEOUT, req.send()) => {
                match res {
                    Ok(inner) => Ok((inner?, Some(gen_id))),
                    Err(_) => Err(ScError::Timeout),
                }
            }
        }
    }

    async fn send_api_mutation(
        &self,
        method: reqwest::Method,
        base_url: &str,
        datadome: Option<&SecretToken>,
        cancel: &CancellationToken,
    ) -> Result<(), ScError> {
        if !self.is_authenticated() {
            return Err(ScError::Unauthorized);
        }
        let client_id = self.get_client_id(cancel).await?;
        let app_version = self.app_version.read().await.clone();
        let url =
            build_url_preserving_client_id(base_url, &[("app_version", &app_version)], &client_id)?;
        let (resp, sent_oauth_gen) = self
            .send_mutation_request(method.clone(), url, datadome, cancel)
            .await?;

        if resp.status() == StatusCode::UNAUTHORIZED {
            if let Some(req_gen) = sent_oauth_gen {
                self.mark_oauth_expired(req_gen);
            }
            return Err(ScError::Unauthorized);
        }

        let resp = if resp.status() == StatusCode::FORBIDDEN {
            let has_datadome_header = resp.headers().contains_key("x-datadome");
            let forbidden_bytes = read_bytes(resp, cancel).await?;
            if has_datadome_header || is_datadome_challenge_body(&forbidden_bytes) {
                let snippet = truncate_response_snippet(&forbidden_bytes, 240);
                warn!(
                    method = %method,
                    endpoint = %base_url,
                    status = StatusCode::FORBIDDEN.as_u16(),
                    has_datadome_header,
                    body = %snippet,
                    "SoundCloud API mutation blocked by DataDome; skipping client_id retry"
                );
                return Err(ScError::ApiStatus(StatusCode::FORBIDDEN.as_u16(), snippet));
            }
            let fresh_id = self.refresh_client_id(&client_id, cancel).await?;
            let fresh_ver = self.app_version.read().await.clone();
            let retry_url = build_url_preserving_client_id(
                base_url,
                &[("app_version", &fresh_ver)],
                &fresh_id,
            )?;
            let (retry_resp, retry_oauth_gen) = self
                .send_mutation_request(method.clone(), retry_url, datadome, cancel)
                .await?;
            if retry_resp.status() == StatusCode::UNAUTHORIZED {
                if let Some(req_gen) = retry_oauth_gen {
                    self.mark_oauth_expired(req_gen);
                }
                return Err(ScError::Unauthorized);
            }
            retry_resp
        } else {
            resp
        };

        let status = resp.status();
        let bytes = read_bytes(resp, cancel).await?;
        if method == reqwest::Method::DELETE && status == StatusCode::NOT_FOUND {
            debug!(
                method = %method,
                endpoint = %base_url,
                "SoundCloud API DELETE returned 404; treating as idempotent success"
            );
            return Ok(());
        }
        if !status.is_success() {
            let snippet = truncate_response_snippet(&bytes, 240);
            warn!(
                method = %method,
                endpoint = %base_url,
                status = status.as_u16(),
                body = %snippet,
                "SoundCloud API mutation failed"
            );
            return Err(ScError::ApiStatus(status.as_u16(), snippet));
        }
        Ok(())
    }

    async fn request_json_with_refresh<T: serde::de::DeserializeOwned>(
        &self,
        base_url: &str,
        params: &[(&str, &str)],
        cancel: &CancellationToken,
    ) -> Result<T, ScError> {
        let bytes = self.fetch_api_bytes(base_url, params, cancel).await?;
        Ok(serde_json::from_slice(&bytes)?)
    }

    fn validate_sc_api_url(&self, raw: &str) -> Result<(), ScError> {
        let parsed = reqwest::Url::parse(raw.trim()).map_err(|_| ScError::InvalidUrl)?;
        let api_base = reqwest::Url::parse(&self.api_base).ok();
        if is_allowed_sc_api_url(&parsed, api_base.as_ref()) {
            Ok(())
        } else {
            Err(ScError::InvalidUrl)
        }
    }

    fn validate_next_href(&self, next_href: &str) -> Result<(), ScError> {
        self.validate_sc_api_url(next_href)
    }

    /// Fetches the next page for any SoundCloud v2 `next_href`, preserving/refreshing `client_id`
    /// and filtering deleted/unplayable entries.
    pub async fn fetch_next_page<T: ScPageItem>(
        &self,
        next_href: &str,
        cancel: &CancellationToken,
    ) -> Result<PagedResult<T>, ScError> {
        self.validate_next_href(next_href)?;
        let bytes = self.fetch_api_bytes(next_href, &[], cancel).await?;
        T::parse_page_bytes(&bytes)
    }

    pub async fn search_tracks_paged(
        &self,
        query: &str,
        limit: usize,
        cancel: &CancellationToken,
    ) -> Result<PagedResult<Track>, ScError> {
        let limit_str = limit.clamp(1, 200).to_string();
        let endpoint = format!("{}/search/tracks", self.api_base);
        let resp: ApiTrackCollection = self
            .request_json_with_refresh(
                &endpoint,
                &[
                    ("q", query),
                    ("limit", &limit_str),
                    ("linked_partitioning", "1"),
                ],
                cancel,
            )
            .await?;

        Ok(PagedResult {
            items: collect_unblocked_tracks(resp.collection),
            next_href: normalize_next_href(resp.next_href),
        })
    }

    pub async fn search_tracks(
        &self,
        query: &str,
        limit: usize,
        cancel: &CancellationToken,
    ) -> Result<Vec<Track>, ScError> {
        Ok(self.search_tracks_paged(query, limit, cancel).await?.items)
    }

    pub async fn search_users_paged(
        &self,
        query: &str,
        limit: usize,
        cancel: &CancellationToken,
    ) -> Result<PagedResult<ArtistSummary>, ScError> {
        let limit_str = limit.clamp(1, 200).to_string();
        let endpoint = format!("{}/search/users", self.api_base);
        let resp: ApiUserCollection = self
            .request_json_with_refresh(
                &endpoint,
                &[
                    ("q", query),
                    ("limit", &limit_str),
                    ("linked_partitioning", "1"),
                ],
                cancel,
            )
            .await?;

        Ok(PagedResult {
            items: collect_unique_artists(resp.collection),
            next_href: normalize_next_href(resp.next_href),
        })
    }

    pub async fn search_users(
        &self,
        query: &str,
        limit: usize,
        cancel: &CancellationToken,
    ) -> Result<Vec<ArtistSummary>, ScError> {
        Ok(self.search_users_paged(query, limit, cancel).await?.items)
    }

    pub async fn search_playlists_paged(
        &self,
        query: &str,
        limit: usize,
        cancel: &CancellationToken,
    ) -> Result<PagedResult<PlaylistSummary>, ScError> {
        let limit_str = limit.clamp(1, 200).to_string();
        let endpoint = format!("{}/search/playlists", self.api_base);
        let resp: ApiPlaylistCollection = self
            .request_json_with_refresh(
                &endpoint,
                &[
                    ("q", query),
                    ("limit", &limit_str),
                    ("linked_partitioning", "1"),
                ],
                cancel,
            )
            .await?;

        Ok(PagedResult {
            items: collect_unique_playlists(resp.collection),
            next_href: normalize_next_href(resp.next_href),
        })
    }

    pub async fn search_playlists(
        &self,
        query: &str,
        limit: usize,
        cancel: &CancellationToken,
    ) -> Result<Vec<PlaylistSummary>, ScError> {
        Ok(self.search_playlists_paged(query, limit, cancel).await?.items)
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

    /// Runs `search_tracks_paged`, `search_users_paged`, and `search_playlists_paged` concurrently,
    /// degrading gracefully if a subset of endpoints fail, and returns `(results, tracks_next, artists_next, playlists_next)`.
    pub async fn search_all_paged(
        &self,
        query: &str,
        cancel: &CancellationToken,
    ) -> Result<
        (
            UnifiedSearchResults,
            Option<String>,
            Option<String>,
            Option<String>,
        ),
        ScError,
    > {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Ok((UnifiedSearchResults::default(), None, None, None));
        }
        if cancel.is_cancelled() {
            return Err(ScError::Cancelled);
        }

        // Pre-resolve client_id once before fanning out concurrent search requests.
        let _ = self.get_client_id(cancel).await?;

        let (tracks_res, artists_res, playlists_res) = tokio::join!(
            self.search_tracks_paged(trimmed, 25, cancel),
            self.search_users_paged(trimmed, 12, cancel),
            self.search_playlists_paged(trimmed, 12, cancel),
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

        let tracks_page = match tracks_res {
            Ok(v) => v,
            Err(err) => {
                warn!("search_all tracks sub-call failed: {err}");
                PagedResult::default()
            }
        };
        let artists_page = match artists_res {
            Ok(v) => v,
            Err(err) => {
                warn!("search_all users sub-call failed: {err}");
                PagedResult::default()
            }
        };
        let playlists_page = match playlists_res {
            Ok(v) => v,
            Err(err) => {
                warn!("search_all playlists sub-call failed: {err}");
                PagedResult::default()
            }
        };

        let top_track = tracks_page.items.first().cloned();
        Ok((
            UnifiedSearchResults {
                top_track,
                tracks: tracks_page.items,
                artists: artists_page.items,
                playlists: playlists_page.items,
            },
            tracks_page.next_href,
            artists_page.next_href,
            playlists_page.next_href,
        ))
    }

    /// Runs `search_tracks`, `search_users`, and `search_playlists` concurrently via `tokio::join!`,
    /// degrading gracefully if a subset of endpoints fail.
    pub async fn search_all(
        &self,
        query: &str,
        cancel: &CancellationToken,
    ) -> Result<UnifiedSearchResults, ScError> {
        let (results, _, _, _) = self.search_all_paged(query, cancel).await?;
        Ok(results)
    }

    async fn discover_system_urns(&self, cancel: &CancellationToken) -> Vec<String> {
        if let Some(cached) = self.discovered_system_urns.read().await.clone() {
            if !cached.is_empty() {
                return cached;
            }
        }
        let endpoint = format!("{}/mixed-selections", self.api_base);
        let urns = match self
            .request_json_with_refresh::<ApiMixedSelectionCollection>(
                &endpoint,
                &[("limit", "20"), ("linked_partitioning", "1")],
                cancel,
            )
            .await
        {
            Ok(resp) => {
                let selections: Vec<MixedSelection> = resp
                    .collection
                    .into_iter()
                    .filter_map(ApiMixedSelection::into_mixed_selection)
                    .collect();
                collect_discovered_system_urns(&selections)
            }
            Err(ScError::Cancelled) => return Vec::new(),
            Err(err) => {
                debug!("system-playlist discovery via /mixed-selections unavailable: {err}");
                Vec::new()
            }
        };
        if !urns.is_empty() {
            *self.discovered_system_urns.write().await = Some(urns.clone());
        }
        urns
    }

    /// Resolves Explore charts via SoundCloud's live system-playlists (`/system-playlists/{urn}`),
    /// falling back silently to a genre-targeted track search when no system playlist exists.
    pub async fn fetch_charts(
        &self,
        kind: ChartKind,
        genre: &ExploreGenre,
        limit: usize,
        cancel: &CancellationToken,
    ) -> Result<PagedResult<Track>, ScError> {
        if cancel.is_cancelled() {
            return Err(ScError::Cancelled);
        }
        let limit = limit.clamp(1, 50);
        let discovered = self.discover_system_urns(cancel).await;
        if cancel.is_cancelled() {
            return Err(ScError::Cancelled);
        }

        for urn in build_chart_system_playlist_candidates(kind, genre.id, &discovered) {
            match self.fetch_system_playlist(&urn, cancel).await {
                Ok((_, tracks)) if !tracks.is_empty() => {
                    return Ok(PagedResult {
                        items: tracks.into_iter().take(limit).collect(),
                        next_href: None,
                    });
                }
                Ok(_) => debug!("system-playlist chart {urn} returned empty tracks"),
                Err(ScError::Cancelled) => return Err(ScError::Cancelled),
                Err(err) => debug!("system-playlist chart candidate {urn} unavailable: {err}"),
            }
        }

        self.search_tracks_paged(genre.fallback_query, limit, cancel)
            .await
    }

    /// Fetches curated `/mixed-selections`, falling back to a curated playlist search when empty/404.
    pub async fn fetch_mixed_selections(
        &self,
        limit: usize,
        cancel: &CancellationToken,
    ) -> Result<Vec<MixedSelection>, ScError> {
        let limit_str = limit.clamp(1, 20).to_string();
        let endpoint = format!("{}/mixed-selections", self.api_base);
        match self
            .request_json_with_refresh::<ApiMixedSelectionCollection>(
                &endpoint,
                &[("limit", &limit_str), ("linked_partitioning", "1")],
                cancel,
            )
            .await
        {
            Ok(resp) => {
                let selections: Vec<MixedSelection> = resp
                    .collection
                    .into_iter()
                    .filter_map(ApiMixedSelection::into_mixed_selection)
                    .collect();
                if !selections.is_empty() {
                    let urns = collect_discovered_system_urns(&selections);
                    if !urns.is_empty() {
                        *self.discovered_system_urns.write().await = Some(urns);
                    }
                    return Ok(selections);
                }
            }
            Err(ScError::Cancelled) => return Err(ScError::Cancelled),
            Err(ScError::Unauthorized) => return Err(ScError::Unauthorized),
            Err(ScError::ApiStatus(404, _)) => {
                debug!("mixed-selections returned 404, falling back to playlist search");
            }
            Err(err) => warn!("mixed-selections fallback to playlists search: {err}"),
        }

        let fallback = self
            .search_playlists_paged("top mix chill", limit.clamp(4, 12), cancel)
            .await?;
        if fallback.items.is_empty() {
            Ok(Vec::new())
        } else {
            Ok(vec![MixedSelection {
                id: "fallback-selections".to_string(),
                title: "Tuyển chọn & Mix".to_string(),
                description: None,
                playlists: fallback.items,
            }])
        }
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

    /// Pulls deduplicated `/tracks/{id}/related` recommendations from up to 3 recent seed tracks.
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

        let mut seeds = Vec::with_capacity(3);
        let mut seen_seeds = HashSet::new();
        for &id in seed_track_ids {
            if seen_seeds.insert(id) {
                seeds.push(id);
                if seeds.len() == 3 {
                    break;
                }
            }
        }

        let _ = self.get_client_id(cancel).await?;
        let per_seed = limit.clamp(1, 50);

        let results: Vec<(u64, Result<Vec<Track>, ScError>)> = fut_stream::iter(seeds)
            .map(|seed_id| async move {
                (
                    seed_id,
                    self.fetch_related_tracks(seed_id, per_seed, cancel).await,
                )
            })
            .buffered(3)
            .collect()
            .await;

        if cancel.is_cancelled()
            || results
                .iter()
                .any(|(_, res)| matches!(res, Err(ScError::Cancelled)))
        {
            return Err(ScError::Cancelled);
        }

        let mut lists = Vec::with_capacity(results.len());
        let mut first_err: Option<ScError> = None;
        for (seed_id, res) in results {
            match res {
                Ok(v) => lists.push(v),
                Err(err) => {
                    warn!("home recommendations seed {seed_id} failed: {err}");
                    if first_err.is_none() {
                        first_err = Some(err);
                    }
                }
            }
        }
        if lists.is_empty() {
            if let Some(err) = first_err {
                return Err(err);
            }
            return Ok(Vec::new());
        }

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

    async fn fetch_tracks_by_ids_inner(
        &self,
        ids: &[u64],
        only_playable: bool,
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
        let chunks: Vec<String> = unique_ids
            .chunks(HYDRATE_BATCH_SIZE)
            .map(|chunk| {
                chunk
                    .iter()
                    .map(u64::to_string)
                    .collect::<Vec<_>>()
                    .join(",")
            })
            .collect();

        let batch_results: Vec<Result<Vec<ApiTrack>, ScError>> = fut_stream::iter(chunks)
            .map(|ids_param| {
                let endpoint = &endpoint;
                async move {
                    let params = [("ids", ids_param.as_str())];
                    self.request_json_with_refresh::<Vec<ApiTrack>>(endpoint, &params, cancel)
                        .await
                }
            })
            .buffer_unordered(MAX_HYDRATE_CONCURRENCY)
            .collect()
            .await;

        if cancel.is_cancelled()
            || batch_results
                .iter()
                .any(|r| matches!(r, Err(ScError::Cancelled)))
        {
            return Err(ScError::Cancelled);
        }

        let mut hydrated_map = HashMap::with_capacity(unique_ids.len());
        let mut any_ok = false;
        let mut first_err: Option<ScError> = None;
        for res in batch_results {
            match res {
                Ok(items) => {
                    any_ok = true;
                    for api_track in items {
                        let converted = if only_playable {
                            api_track.into_playable_track()
                        } else {
                            api_track.into_track()
                        };
                        if let Some(track) = converted {
                            hydrated_map.insert(track.id, track);
                        }
                    }
                }
                Err(ScError::ApiStatus(404, _)) => {
                    any_ok = true;
                }
                Err(err) => {
                    warn!("batch track hydration chunk failed: {err}");
                    if first_err.is_none() {
                        first_err = Some(err);
                    }
                }
            }
        }
        if !any_ok {
            if let Some(err) = first_err {
                return Err(err);
            }
        }

        let mut ordered = Vec::with_capacity(hydrated_map.len());
        for id in unique_ids {
            if let Some(track) = hydrated_map.remove(&id) {
                ordered.push(track);
            }
        }
        Ok(ordered)
    }

    /// Batch-hydrates stub track IDs in chunks of 50 with bounded concurrency (max 3 in flight),
    /// preserving exact input order and filtering unavailable/unplayable entries.
    pub async fn hydrate_tracks_by_ids(
        &self,
        ids: &[u64],
        cancel: &CancellationToken,
    ) -> Result<Vec<Track>, ScError> {
        self.fetch_tracks_by_ids_inner(ids, true, cancel).await
    }

    /// Fetches hydrated `Track` metadata in batches of 50 via `GET /tracks?ids=...`.
    pub async fn fetch_tracks_by_ids(
        &self,
        ids: &[u64],
        cancel: &CancellationToken,
    ) -> Result<Vec<Track>, ScError> {
        self.fetch_tracks_by_ids_inner(ids, false, cancel).await
    }

    pub async fn fetch_user_profile(
        &self,
        user_id: u64,
        cancel: &CancellationToken,
    ) -> Result<ArtistProfile, ScError> {
        let endpoint = format!("{}/users/{user_id}", self.api_base);
        let user: ApiUser = self.request_json_with_refresh(&endpoint, &[], cancel).await?;
        let bio = user
            .description
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let summary = user
            .into_artist_summary()
            .ok_or_else(|| ScError::ApiStatus(422, "User profile missing username".into()))?;
        Ok(ArtistProfile { summary, bio })
    }

    pub async fn fetch_user_tracks_paged(
        &self,
        user_id: u64,
        limit: usize,
        cancel: &CancellationToken,
    ) -> Result<PagedResult<Track>, ScError> {
        let limit_str = limit.clamp(1, 200).to_string();
        let endpoint = format!("{}/users/{user_id}/tracks", self.api_base);
        let collection: ApiTrackCollection = self
            .request_json_with_refresh(
                &endpoint,
                &[("limit", &limit_str), ("linked_partitioning", "1")],
                cancel,
            )
            .await?;
        Ok(PagedResult {
            items: collect_playable_tracks(collection.collection),
            next_href: normalize_next_href(collection.next_href),
        })
    }

    pub async fn fetch_user_top_tracks_paged(
        &self,
        user_id: u64,
        limit: usize,
        cancel: &CancellationToken,
    ) -> Result<PagedResult<Track>, ScError> {
        let limit_str = limit.clamp(1, 200).to_string();
        let endpoint = format!("{}/users/{user_id}/toptracks", self.api_base);
        match self
            .request_json_with_refresh::<ApiTrackCollection>(
                &endpoint,
                &[("limit", &limit_str), ("linked_partitioning", "1")],
                cancel,
            )
            .await
        {
            Ok(col) => {
                let items = collect_playable_tracks(col.collection);
                if !items.is_empty() {
                    return Ok(PagedResult {
                        items,
                        next_href: normalize_next_href(col.next_href),
                    });
                }
            }
            Err(ScError::Cancelled) => return Err(ScError::Cancelled),
            Err(err) => warn!("user {user_id} toptracks fallback to tracks: {err}"),
        }
        self.fetch_user_tracks_paged(user_id, limit, cancel).await
    }

    pub async fn fetch_user_playlists_and_albums_paged(
        &self,
        user_id: u64,
        limit: usize,
        cancel: &CancellationToken,
    ) -> Result<PagedResult<PlaylistSummary>, ScError> {
        let limit_str = limit.clamp(1, 100).to_string();
        let pl_ep = format!("{}/users/{user_id}/playlists_without_albums", self.api_base);
        let alb_ep = format!("{}/users/{user_id}/albums", self.api_base);
        let _ = self.get_client_id(cancel).await?;

        let params = [("limit", limit_str.as_str()), ("linked_partitioning", "1")];
        let (pl_res, alb_res) = tokio::join!(
            self.request_json_with_refresh::<ApiPlaylistCollection>(&pl_ep, &params, cancel),
            self.request_json_with_refresh::<ApiPlaylistCollection>(&alb_ep, &params, cancel),
        );

        if cancel.is_cancelled()
            || matches!(pl_res, Err(ScError::Cancelled))
            || matches!(alb_res, Err(ScError::Cancelled))
        {
            return Err(ScError::Cancelled);
        }

        let mut combined = Vec::new();
        let mut seen = HashSet::new();
        let mut next_href = None;
        let mut any_ok = false;
        let mut first_err: Option<ScError> = None;

        match alb_res {
            Ok(alb) => {
                any_ok = true;
                next_href = normalize_next_href(alb.next_href);
                for mut summary in collect_unique_playlists(alb.collection) {
                    summary.is_album = true;
                    if seen.insert(summary.id) {
                        combined.push(summary);
                    }
                }
            }
            Err(err) => {
                if first_err.is_none() {
                    first_err = Some(err);
                }
            }
        }
        match pl_res {
            Ok(pl) => {
                any_ok = true;
                // shortcut: when both albums and playlists paginate, follow playlists next_href; queue a secondary cursor if users regularly exceed 30 albums.
                if let Some(nh) = normalize_next_href(pl.next_href) {
                    next_href = Some(nh);
                }
                for summary in collect_unique_playlists(pl.collection) {
                    if seen.insert(summary.id) {
                        combined.push(summary);
                    }
                }
            }
            Err(err) => {
                if first_err.is_none() {
                    first_err = Some(err);
                }
            }
        }

        if !any_ok {
            return Err(first_err.unwrap_or_else(|| {
                ScError::ApiStatus(502, "Failed to load playlists and albums".into())
            }));
        }

        Ok(PagedResult {
            items: combined,
            next_href,
        })
    }

    pub async fn fetch_user_reposts_paged(
        &self,
        user_id: u64,
        limit: usize,
        cancel: &CancellationToken,
    ) -> Result<PagedResult<Track>, ScError> {
        let limit_str = limit.clamp(1, 100).to_string();
        let endpoint = format!("{}/stream/users/{user_id}/reposts", self.api_base);
        match self
            .fetch_api_bytes(
                &endpoint,
                &[("limit", &limit_str), ("linked_partitioning", "1")],
                cancel,
            )
            .await
        {
            Ok(bytes) => match Track::parse_page_bytes(&bytes) {
                Ok(page) => Ok(page),
                Err(err) => {
                    warn!("user {user_id} reposts parse fallback: {err}");
                    Ok(PagedResult::default())
                }
            },
            Err(ScError::Cancelled) => Err(ScError::Cancelled),
            Err(err) => {
                warn!("user {user_id} reposts unavailable: {err}");
                Ok(PagedResult::default())
            }
        }
    }

    /// Fetches the authenticated user's SoundCloud `/me` profile.
    pub async fn fetch_me(&self, cancel: &CancellationToken) -> Result<AccountProfile, ScError> {
        if !self.is_authenticated() {
            return Err(ScError::Unauthorized);
        }
        let endpoint = format!("{}/me", self.api_base);
        let user: ApiUser = self.request_json_with_refresh(&endpoint, &[], cancel).await?;
        user.into_account_profile()
            .ok_or_else(|| ScError::ApiStatus(422, "Account profile missing identity".into()))
    }

    /// Fetches the authenticated user's SoundCloud `/stream` feed (`track`, `track-repost`,
    /// `playlist`, `playlist-repost`), or continues pagination via `next_href`.
    pub async fn fetch_stream(
        &self,
        next_href: Option<&str>,
        cancel: &CancellationToken,
    ) -> Result<PagedResult<FeedItem>, ScError> {
        if !self.is_authenticated() {
            return Err(ScError::Unauthorized);
        }
        let bytes = match next_href {
            Some(href) => {
                self.validate_next_href(href)?;
                self.fetch_api_bytes(href, &[], cancel).await?
            }
            None => {
                let endpoint = format!("{}/stream", self.api_base);
                self.fetch_api_bytes(
                    &endpoint,
                    &[("limit", "25"), ("linked_partitioning", "1")],
                    cancel,
                )
                .await?
            }
        };
        parse_stream_page_bytes(&bytes)
    }

    /// Fetches tracks liked by `user_id` (`/users/{user_id}/track_likes`).
    pub async fn fetch_my_likes(
        &self,
        user_id: u64,
        next_href: Option<&str>,
        cancel: &CancellationToken,
    ) -> Result<PagedResult<Track>, ScError> {
        if !self.is_authenticated() {
            return Err(ScError::Unauthorized);
        }
        let bytes = match next_href {
            Some(href) => {
                self.validate_next_href(href)?;
                self.fetch_api_bytes(href, &[], cancel).await?
            }
            None => {
                let endpoint = format!("{}/users/{user_id}/track_likes", self.api_base);
                self.fetch_api_bytes(
                    &endpoint,
                    &[("limit", "50"), ("linked_partitioning", "1")],
                    cancel,
                )
                .await?
            }
        };
        Track::parse_page_bytes(&bytes)
    }

    /// Likes `track_id` on SoundCloud for the authenticated user (`PUT /users/{user_id}/track_likes/{track_id}`).
    pub async fn like_track(
        &self,
        user_id: u64,
        track_id: u64,
        cancel: &CancellationToken,
    ) -> Result<(), ScError> {
        let endpoint = format!("{}/users/{user_id}/track_likes/{track_id}", self.api_base);
        let datadome = self.current_datadome_cookie();
        self.send_api_mutation(reqwest::Method::PUT, &endpoint, datadome.as_ref(), cancel)
            .await
    }

    /// Unlikes `track_id` on SoundCloud for the authenticated user (`DELETE /users/{user_id}/track_likes/{track_id}`).
    pub async fn unlike_track(
        &self,
        user_id: u64,
        track_id: u64,
        cancel: &CancellationToken,
    ) -> Result<(), ScError> {
        let endpoint = format!("{}/users/{user_id}/track_likes/{track_id}", self.api_base);
        let datadome = self.current_datadome_cookie();
        self.send_api_mutation(
            reqwest::Method::DELETE,
            &endpoint,
            datadome.as_ref(),
            cancel,
        )
        .await
    }

    /// Fetches playlists owned/created by `user_id` (`/users/{user_id}/playlists`).
    pub async fn fetch_my_playlists(
        &self,
        user_id: u64,
        next_href: Option<&str>,
        cancel: &CancellationToken,
    ) -> Result<PagedResult<PlaylistSummary>, ScError> {
        if !self.is_authenticated() {
            return Err(ScError::Unauthorized);
        }
        let bytes = match next_href {
            Some(href) => {
                self.validate_next_href(href)?;
                self.fetch_api_bytes(href, &[], cancel).await?
            }
            None => {
                let endpoint = format!("{}/users/{user_id}/playlists", self.api_base);
                self.fetch_api_bytes(
                    &endpoint,
                    &[("limit", "25"), ("linked_partitioning", "1")],
                    cancel,
                )
                .await?
            }
        };
        PlaylistSummary::parse_page_bytes(&bytes)
    }

    /// Fetches artists followed by `user_id` (`/users/{user_id}/followings`).
    pub async fn fetch_my_followings(
        &self,
        user_id: u64,
        next_href: Option<&str>,
        cancel: &CancellationToken,
    ) -> Result<PagedResult<ArtistSummary>, ScError> {
        if !self.is_authenticated() {
            return Err(ScError::Unauthorized);
        }
        let bytes = match next_href {
            Some(href) => {
                self.validate_next_href(href)?;
                self.fetch_api_bytes(href, &[], cancel).await?
            }
            None => {
                let endpoint = format!("{}/users/{user_id}/followings", self.api_base);
                self.fetch_api_bytes(
                    &endpoint,
                    &[("limit", "30"), ("linked_partitioning", "1")],
                    cancel,
                )
                .await?
            }
        };
        ArtistSummary::parse_page_bytes(&bytes)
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

    pub async fn fetch_playlist_raw(
        &self,
        playlist_id: u64,
        cancel: &CancellationToken,
    ) -> Result<PlaylistRawLoad, ScError> {
        let endpoint = format!("{}/playlists/{playlist_id}", self.api_base);
        let playlist: ApiPlaylist = self.request_json_with_refresh(&endpoint, &[], cancel).await?;
        Ok(build_playlist_raw_load(
            playlist,
            playlist_id,
            None,
            format!("Playlist #{playlist_id}"),
        ))
    }

    pub async fn fetch_system_playlist_raw(
        &self,
        urn: &str,
        cancel: &CancellationToken,
    ) -> Result<PlaylistRawLoad, ScError> {
        let trimmed = urn.trim();
        if trimmed.is_empty() {
            return Err(ScError::InvalidUrl);
        }
        let encoded_urn = encode_uri_component(trimmed);
        let endpoint = format!("{}/system-playlists/{encoded_urn}", self.api_base);
        let playlist: ApiPlaylist = self.request_json_with_refresh(&endpoint, &[], cancel).await?;
        let stable_id = stable_urn_id(trimmed);
        let mut raw = build_playlist_raw_load(
            playlist,
            stable_id,
            Some(trimmed.to_string()),
            "System Playlist".to_string(),
        );
        // Keep the deterministic URN-derived ID so UI cache/page state always matches the card ID.
        raw.summary.id = stable_id;
        raw.summary.system_urn = Some(trimmed.to_string());
        Ok(raw)
    }

    /// Fetches a SoundCloud system playlist by URN and hydrates any stub tracks in chunks of 50.
    pub async fn fetch_system_playlist(
        &self,
        urn: &str,
        cancel: &CancellationToken,
    ) -> Result<(PlaylistSummary, Vec<Track>), ScError> {
        let raw = self.fetch_system_playlist_raw(urn, cancel).await?;
        let mut hydrated_map = HashMap::new();
        if !raw.missing_ids.is_empty() {
            for track in self.hydrate_tracks_by_ids(&raw.missing_ids, cancel).await? {
                hydrated_map.insert(track.id, track);
            }
        }
        let tracks = merge_hydrated_playlist_tracks(&raw.slots, &hydrated_map);
        let mut summary = raw.summary;
        if summary.track_count == 0 {
            summary.track_count = tracks.len() as u64;
        }
        Ok((summary, tracks))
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
            "playlist" | "system-playlist" => {
                let playlist: ApiPlaylist = serde_json::from_value(value)?;
                let (id, system_urn) = playlist.resolve_id_and_urn().ok_or_else(|| {
                    ScError::ApiStatus(422, "Resolved playlist missing ID/URN".into())
                })?;
                let title = playlist.resolved_title().unwrap_or_default();
                let creator = playlist
                    .user
                    .as_ref()
                    .and_then(|u| u.username.clone())
                    .unwrap_or_default();
                let tracks = self.hydrate_playlist_tracks(playlist.tracks, cancel).await?;
                Ok(ResolvedResource::Playlist {
                    id,
                    system_urn,
                    title,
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
        let mut slots = Vec::with_capacity(items.len());
        let mut stub_ids = Vec::new();
        let mut seen = HashSet::new();
        for item in items {
            if !item.is_hydrated() {
                if seen.insert(item.id) {
                    stub_ids.push(item.id);
                }
                slots.push(Err(item.id));
            } else if let Some(track) = item.into_playable_track() {
                slots.push(Ok(track));
            }
        }

        let mut hydrated_map = HashMap::new();
        if !stub_ids.is_empty() {
            for track in self.hydrate_tracks_by_ids(&stub_ids, cancel).await? {
                hydrated_map.insert(track.id, track);
            }
        }
        Ok(merge_hydrated_playlist_tracks(&slots, &hydrated_map))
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
        let valid_url = self.validate_sc_api_url(&transcoding.url).is_ok()
            || (cfg!(test)
                && reqwest::Url::parse(transcoding.url.trim())
                    .ok()
                    .is_some_and(|u| {
                        matches!(u.scheme(), "http" | "https") && u.host_str() == Some("127.0.0.1")
                    }));
        if !valid_url {
            return Err(ScError::InvalidUrl);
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
        // Free signed-in accounts still get 401/403 on Go+ `hq` transcodings; fall back to next candidate.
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

/// Merges hydrated `Track` records back into playlist slot order, skipping missing/unplayable IDs.
pub fn merge_hydrated_playlist_tracks(
    slots: &[Result<Track, u64>],
    hydrated: &HashMap<u64, Track>,
) -> Vec<Track> {
    let mut ordered = Vec::with_capacity(slots.len());
    for slot in slots {
        match slot {
            Ok(track) if is_playable_track(track) => ordered.push(track.clone()),
            Err(id) => {
                if let Some(track) = hydrated.get(id) {
                    if is_playable_track(track) {
                        ordered.push(track.clone());
                    }
                }
            }
            Ok(_) => {}
        }
    }
    ordered
}

pub trait ScPageItem: Sized {
    fn parse_page_bytes(bytes: &[u8]) -> Result<PagedResult<Self>, ScError>;
}

impl ScPageItem for Track {
    fn parse_page_bytes(bytes: &[u8]) -> Result<PagedResult<Self>, ScError> {
        let resp: ApiTrackPage = serde_json::from_slice(bytes)?;
        let mut seen = HashSet::with_capacity(resp.collection.len());
        let mut items = Vec::with_capacity(resp.collection.len());
        for entry in resp.collection {
            let Some(api_track) = entry.into_api_track() else {
                continue;
            };
            if let Some(track) = api_track.into_playable_track() {
                if seen.insert(track.id) {
                    items.push(track);
                }
            }
        }
        Ok(PagedResult {
            items,
            next_href: normalize_next_href(resp.next_href),
        })
    }
}

impl ScPageItem for ArtistSummary {
    fn parse_page_bytes(bytes: &[u8]) -> Result<PagedResult<Self>, ScError> {
        let resp: ApiUserCollection = serde_json::from_slice(bytes)?;
        Ok(PagedResult {
            items: collect_unique_artists(resp.collection),
            next_href: normalize_next_href(resp.next_href),
        })
    }
}

impl ScPageItem for PlaylistSummary {
    fn parse_page_bytes(bytes: &[u8]) -> Result<PagedResult<Self>, ScError> {
        let resp: ApiPlaylistCollection = serde_json::from_slice(bytes)?;
        Ok(PagedResult {
            items: collect_unique_playlists(resp.collection),
            next_href: normalize_next_href(resp.next_href),
        })
    }
}

/// Returns true when a 403 response body contains a DataDome challenge marker.
fn is_datadome_challenge_body(bytes: &[u8]) -> bool {
    String::from_utf8_lossy(bytes)
        .to_ascii_lowercase()
        .contains("captcha-delivery.com")
}

/// Collapses whitespace and truncates an HTTP response body for safe diagnostic logging.
fn truncate_response_snippet(bytes: &[u8], max_chars: usize) -> String {
    let raw = String::from_utf8_lossy(bytes);
    let collapsed: String = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = collapsed.chars();
    let snippet: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{snippet}...")
    } else {
        snippet
    }
}

/// Parses `raw_url`, strips stale `client_id` or overridden keys, preserves all other query
/// parameters (e.g. `offset`, `limit`, `linked_partitioning`), and appends the active `client_id`.
pub fn build_url_preserving_client_id(
    raw_url: &str,
    params: &[(&str, &str)],
    client_id: &str,
) -> Result<reqwest::Url, ScError> {
    let mut url = reqwest::Url::parse(raw_url.trim()).map_err(|_| ScError::InvalidUrl)?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(ScError::InvalidUrl);
    }
    let existing: Vec<(String, String)> = url
        .query_pairs()
        .filter(|(k, _)| {
            !k.eq_ignore_ascii_case("client_id") && !params.iter().any(|(pk, _)| k == pk)
        })
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    {
        let mut qp = url.query_pairs_mut();
        qp.clear();
        for (k, v) in existing {
            qp.append_pair(&k, &v);
        }
        for &(k, v) in params {
            qp.append_pair(k, v);
        }
        qp.append_pair("client_id", client_id);
    }
    Ok(url)
}

fn build_url_with_client_id(
    base_url: &str,
    params: &[(&str, &str)],
    client_id: &str,
) -> Result<reqwest::Url, ScError> {
    build_url_preserving_client_id(base_url, params, client_id)
}

/// Strict OAuth host check: attaches `Authorization: OAuth` ONLY to `https://api-v2.soundcloud.com`
/// (and exact `api_base` under `#[cfg(test)]`), never to CDN or third-party hosts.
fn is_allowed_oauth_url(parsed: &reqwest::Url, api_base: Option<&reqwest::Url>) -> bool {
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return false;
    }
    let Some(host) = parsed.host_str() else {
        return false;
    };
    #[cfg(test)]
    if let Some(base) = api_base {
        if let Some(base_host) = base.host_str() {
            if parsed.scheme() == base.scheme()
                && host.eq_ignore_ascii_case(base_host)
                && parsed.port_or_known_default() == base.port_or_known_default()
            {
                return true;
            }
        }
    }
    #[cfg(not(test))]
    let _ = api_base;
    parsed.scheme() == "https"
        && matches!(parsed.port(), None | Some(443))
        && host.eq_ignore_ascii_case("api-v2.soundcloud.com")
}

fn is_allowed_sc_api_url(parsed: &reqwest::Url, api_base: Option<&reqwest::Url>) -> bool {
    let Some(host) = parsed.host_str() else {
        return false;
    };
    if let Some(base) = api_base {
        if let Some(base_host) = base.host_str() {
            if parsed.scheme() == base.scheme()
                && host.eq_ignore_ascii_case(base_host)
                && parsed.port_or_known_default() == base.port_or_known_default()
            {
                return true;
            }
        }
    }
    if parsed.scheme() != "https" || !matches!(parsed.port(), None | Some(443)) {
        return false;
    }
    host.eq_ignore_ascii_case("soundcloud.com")
        || host.to_ascii_lowercase().ends_with(".soundcloud.com")
}

fn host_matches_domain(host: &str, domain: &str) -> bool {
    host.eq_ignore_ascii_case(domain)
        || (host.len() > domain.len() + 1
            && host.as_bytes()[host.len() - domain.len() - 1] == b'.'
            && host[host.len() - domain.len()..].eq_ignore_ascii_case(domain))
}

/// Validates a resolved stream, HLS segment, or cover art URL (HTTPS on allowed SoundCloud/CDN
/// domains, or matching `api_base` for local test servers, with zero embedded userinfo).
pub fn validate_media_url(
    raw: &str,
    api_base: Option<&reqwest::Url>,
) -> Result<reqwest::Url, ScError> {
    let parsed = reqwest::Url::parse(raw.trim()).map_err(|_| ScError::InvalidUrl)?;
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(ScError::InvalidUrl);
    }
    let Some(host) = parsed.host_str() else {
        return Err(ScError::InvalidUrl);
    };
    if let Some(base) = api_base {
        if let Some(base_host) = base.host_str() {
            if parsed.scheme() == base.scheme()
                && host.eq_ignore_ascii_case(base_host)
                && parsed.port_or_known_default() == base.port_or_known_default()
            {
                return Ok(parsed);
            }
        }
    }
    if cfg!(test)
        && matches!(parsed.scheme(), "http" | "https")
        && host == "127.0.0.1"
        && api_base.and_then(|b| b.host_str()) == Some("127.0.0.1")
    {
        return Ok(parsed);
    }
    if parsed.scheme() != "https" || !matches!(parsed.port(), None | Some(443)) {
        return Err(ScError::InvalidUrl);
    }
    const ALLOWED_MEDIA_DOMAINS: &[&str] = &[
        "soundcloud.com",
        "sndcdn.com",
        "soundcloud.cloud",
        "akamaized.net",
        "cloudfront.net",
    ];
    if ALLOWED_MEDIA_DOMAINS
        .iter()
        .any(|d| host_matches_domain(host, d))
    {
        Ok(parsed)
    } else {
        Err(ScError::InvalidUrl)
    }
}

async fn read_bytes(
    mut resp: reqwest::Response,
    cancel: &CancellationToken,
) -> Result<Vec<u8>, ScError> {
    if cancel.is_cancelled() {
        return Err(ScError::Cancelled);
    }
    if let Some(len) = resp.content_length() {
        if len > MAX_API_RESPONSE_BYTES as u64 {
            return Err(ScError::ApiStatus(
                413,
                "API response exceeded maximum size".into(),
            ));
        }
    }
    let init_cap = (resp.content_length().unwrap_or(0) as usize).min(MAX_INITIAL_READ_CAP);
    let mut buf = Vec::with_capacity(init_cap);
    loop {
        let next = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(ScError::Cancelled),
            res = tokio::time::timeout(CHUNK_STALL_TIMEOUT, resp.chunk()) => res,
        };
        match next {
            Ok(Ok(Some(chunk))) => {
                if buf.len().saturating_add(chunk.len()) > MAX_API_RESPONSE_BYTES {
                    return Err(ScError::ApiStatus(
                        413,
                        "API response exceeded maximum size".into(),
                    ));
                }
                buf.extend_from_slice(&chunk);
            }
            Ok(Ok(None)) => return Ok(buf),
            Ok(Err(err)) => return Err(ScError::Http(err)),
            Err(_) => return Err(ScError::Timeout),
        }
    }
}

fn normalize_next_href(raw: Option<String>) -> Option<String> {
    raw.map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

fn collect_unblocked_tracks(items: Vec<ApiTrack>) -> Vec<Track> {
    items
        .into_iter()
        .filter(|item| !item.is_blocked())
        .filter_map(ApiTrack::into_track)
        .collect()
}

fn collect_playable_tracks(items: Vec<ApiTrack>) -> Vec<Track> {
    let mut seen = HashSet::with_capacity(items.len());
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        if let Some(track) = item.into_playable_track() {
            if seen.insert(track.id) {
                out.push(track);
            }
        }
    }
    out
}

fn collect_unique_artists(items: Vec<ApiUser>) -> Vec<ArtistSummary> {
    let mut seen = HashSet::with_capacity(items.len());
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        if let Some(artist) = item.into_artist_summary() {
            if seen.insert(artist.id) {
                out.push(artist);
            }
        }
    }
    out
}

fn collect_unique_playlists(items: Vec<ApiPlaylist>) -> Vec<PlaylistSummary> {
    let mut seen = HashSet::with_capacity(items.len());
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        if let Some(pl) = item.into_playlist_summary() {
            if seen.insert(pl.id) {
                out.push(pl);
            }
        }
    }
    out
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum ApiTrackEntry {
    Wrapped { track: ApiTrack },
    Direct(ApiTrack),
    Ignored(serde::de::IgnoredAny),
}

impl ApiTrackEntry {
    fn into_api_track(self) -> Option<ApiTrack> {
        match self {
            Self::Wrapped { track } => Some(track),
            Self::Direct(track) => Some(track),
            Self::Ignored(_) => None,
        }
    }
}

#[derive(Debug, Deserialize)]
struct ApiTrackPage {
    #[serde(default)]
    collection: Vec<ApiTrackEntry>,
    #[serde(default)]
    next_href: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ApiTrackCollection {
    #[serde(default)]
    collection: Vec<ApiTrack>,
    #[serde(default)]
    next_href: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ApiStreamCollection {
    #[serde(default)]
    collection: Vec<ApiStreamEntry>,
    #[serde(default)]
    next_href: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ApiStreamEntry {
    #[serde(default, rename = "type")]
    entry_type: String,
    #[serde(default)]
    created_at: Option<String>,
    #[serde(default)]
    user: Option<ApiUser>,
    #[serde(default)]
    track: Option<ApiTrack>,
    #[serde(default)]
    playlist: Option<Box<ApiPlaylist>>,
}

fn parse_stream_page_bytes(bytes: &[u8]) -> Result<PagedResult<FeedItem>, ScError> {
    let resp: ApiStreamCollection = serde_json::from_slice(bytes)?;
    let mut seen = HashSet::with_capacity(resp.collection.len());
    let mut items = Vec::with_capacity(resp.collection.len());
    for entry in resp.collection {
        let kind_str = entry.entry_type.trim().to_ascii_lowercase();
        let is_repost = kind_str.ends_with("-repost");
        let reposted_by = if is_repost {
            entry
                .user
                .as_ref()
                .and_then(|u| u.username.as_deref())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        } else {
            None
        };
        let created_at = entry
            .created_at
            .as_deref()
            .map(str::trim)
            .unwrap_or("")
            .to_string();

        let item_kind = match kind_str.as_str() {
            "track" | "track-repost" => entry
                .track
                .and_then(ApiTrack::into_playable_track)
                .map(FeedEntryKind::Track),
            "playlist" | "playlist-repost" => entry
                .playlist
                .and_then(|p| p.into_playlist_summary())
                .map(FeedEntryKind::Playlist),
            _ => continue,
        };
        let Some(kind) = item_kind else {
            continue;
        };
        let item = FeedItem {
            kind,
            is_repost,
            reposted_by,
            created_at,
        };
        if seen.insert(item.stable_key()) {
            items.push(item);
        }
    }
    Ok(PagedResult {
        items,
        next_href: normalize_next_href(resp.next_href),
    })
}

#[derive(Debug, Deserialize)]
struct ApiUserCollection {
    #[serde(default)]
    collection: Vec<ApiUser>,
    #[serde(default)]
    next_href: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ApiPlaylistCollection {
    #[serde(default)]
    collection: Vec<ApiPlaylist>,
    #[serde(default)]
    next_href: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ApiMixedSelectionItems {
    #[serde(default)]
    collection: Vec<ApiPlaylistEntry>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum ApiPlaylistEntry {
    Playlist(Box<ApiPlaylist>),
    Ignored(serde::de::IgnoredAny),
}

impl ApiPlaylistEntry {
    fn into_api_playlist(self) -> Option<ApiPlaylist> {
        match self {
            Self::Playlist(pl) => Some(*pl),
            Self::Ignored(_) => None,
        }
    }
}

#[derive(Debug, Deserialize)]
struct ApiMixedSelectionCollection {
    #[serde(default)]
    collection: Vec<ApiMixedSelection>,
}

#[derive(Debug, Deserialize)]
struct ApiMixedSelection {
    #[serde(default)]
    id: Option<serde_json::Value>,
    #[serde(default)]
    urn: Option<String>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    short_title: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    items: Option<ApiMixedSelectionItems>,
}

impl ApiMixedSelection {
    fn into_mixed_selection(self) -> Option<MixedSelection> {
        let title = self
            .title
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                self.short_title
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
            })
            .map(str::to_string)?;
        let playlists = self
            .items
            .map(|col| {
                collect_unique_playlists(
                    col.collection
                        .into_iter()
                        .filter_map(ApiPlaylistEntry::into_api_playlist)
                        .collect(),
                )
            })
            .unwrap_or_default();
        if playlists.is_empty() {
            return None;
        }
        let id = match self.id {
            Some(serde_json::Value::String(s)) if !s.trim().is_empty() => s.trim().to_string(),
            Some(serde_json::Value::Number(n)) => n.to_string(),
            _ => self
                .urn
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| title.clone()),
        };
        let description = self
            .description
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        Some(MixedSelection {
            id,
            title,
            description,
            playlists,
        })
    }
}

fn encode_uri_component(raw: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(raw.len() + 16);
    for &b in raw.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(b));
        } else {
            out.push('%');
            out.push(char::from(HEX[(b >> 4) as usize]));
            out.push(char::from(HEX[(b & 0x0F) as usize]));
        }
    }
    out
}

fn collect_discovered_system_urns(selections: &[MixedSelection]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for sel in selections {
        for pl in &sel.playlists {
            if let Some(ref urn) = pl.system_urn {
                if seen.insert(urn.clone()) {
                    out.push(urn.clone());
                }
            }
        }
    }
    out
}

fn genre_slug_aliases(genre_id: &str) -> &'static [&'static str] {
    match genre_id {
        "all-music" => &["all-music", "all"],
        "hiphoprap" => &["hiphoprap", "hip-hop-rap"],
        "folksingersongwriter" => &["folksingersongwriter", "folk-singer-songwriter"],
        "rbsoul" => &["rbsoul", "r-b-soul"],
        "electronic" => &["electronic"],
        "house" => &["house"],
        "pop" => &["pop"],
        "indie" => &["indie"],
        "ambient" => &["ambient"],
        _ => &[],
    }
}

fn urn_matches_genre_slug(urn: &str, aliases: &[&str]) -> bool {
    let lower = urn.to_ascii_lowercase();
    lower.split(':').any(|seg| aliases.contains(&seg))
}

fn build_chart_system_playlist_candidates(
    kind: ChartKind,
    genre_id: &str,
    discovered_urns: &[String],
) -> Vec<String> {
    let aliases = genre_slug_aliases(genre_id);
    let preferred_prefixes: &[&str] = match kind {
        ChartKind::Top => &["charts-top", "charts-trending", "trending-by-genre"],
        ChartKind::Trending => &["trending-by-genre", "charts-trending", "charts-top"],
    };

    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut push_unique = |urn: String| {
        if seen.insert(urn.clone()) {
            out.push(urn);
        }
    };

    for prefix in preferred_prefixes {
        let needle = format!("soundcloud:system-playlists:{prefix}:");
        for urn in discovered_urns {
            let lower = urn.to_ascii_lowercase();
            if lower.starts_with(&needle) && urn_matches_genre_slug(urn, aliases) {
                push_unique(urn.clone());
            }
        }
    }

    let primary_slug = aliases.first().copied().unwrap_or(genre_id);
    for prefix in match kind {
        ChartKind::Top => ["charts-top", "trending-by-genre"],
        ChartKind::Trending => ["trending-by-genre", "charts-top"],
    } {
        push_unique(format!("soundcloud:system-playlists:{prefix}:{primary_slug}"));
    }
    out
}

fn build_playlist_raw_load(
    mut playlist: ApiPlaylist,
    fallback_id: u64,
    fallback_urn: Option<String>,
    fallback_title: String,
) -> PlaylistRawLoad {
    let raw_tracks = std::mem::take(&mut playlist.tracks);
    let first_track_art = raw_tracks
        .iter()
        .find_map(|t| normalize_soundcloud_artwork_opt(t.artwork_url.clone()));
    let raw_count = playlist.track_count.unwrap_or(raw_tracks.len() as u64);
    let mut summary = playlist
        .into_playlist_summary()
        .unwrap_or_else(|| PlaylistSummary {
            id: fallback_id,
            system_urn: fallback_urn,
            title: fallback_title,
            creator: String::new(),
            artwork_url: first_track_art.clone(),
            permalink_url: String::new(),
            track_count: raw_count,
            is_album: false,
        });
    if summary.artwork_url.is_none() {
        summary.artwork_url = first_track_art;
    }
    summary.track_count = raw_count;

    let mut slots = Vec::with_capacity(raw_tracks.len());
    let mut missing_ids = Vec::new();
    let mut seen_missing = HashSet::new();
    for item in raw_tracks {
        if !item.is_hydrated() {
            if seen_missing.insert(item.id) {
                missing_ids.push(item.id);
            }
            slots.push(Err(item.id));
        } else if let Some(track) = item.into_playable_track() {
            slots.push(Ok(track));
        }
    }

    PlaylistRawLoad {
        summary,
        slots,
        missing_ids,
    }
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
    full_name: Option<String>,
    #[serde(default)]
    permalink: Option<String>,
    #[serde(default)]
    avatar_url: Option<String>,
    #[serde(default)]
    permalink_url: Option<String>,
    #[serde(default)]
    followers_count: u64,
    #[serde(default)]
    followings_count: u64,
    #[serde(default)]
    track_count: u64,
    #[serde(default)]
    playlist_count: u64,
    #[serde(default)]
    description: Option<String>,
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
            avatar_url: normalize_soundcloud_artwork_opt(self.avatar_url),
            permalink_url: self.permalink_url.unwrap_or_default(),
            followers_count: self.followers_count,
            track_count: self.track_count,
        })
    }

    fn into_account_profile(self) -> Option<AccountProfile> {
        let username = self
            .username
            .as_deref()
            .map(str::trim)
            .unwrap_or("")
            .to_string();
        let full_name = self
            .full_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let permalink = self
            .permalink
            .as_deref()
            .map(str::trim)
            .unwrap_or("")
            .to_string();
        if username.is_empty() && full_name.is_none() && permalink.is_empty() {
            return None;
        }
        Some(AccountProfile {
            id: self.id,
            username,
            full_name,
            permalink,
            permalink_url: self.permalink_url.unwrap_or_default(),
            avatar_url: normalize_soundcloud_artwork_opt(self.avatar_url),
            followers_count: self.followers_count,
            followings_count: self.followings_count,
            track_count: self.track_count,
            playlist_count: self.playlist_count,
        })
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
enum ApiPlaylistId {
    Numeric(u64),
    Text(String),
}

#[derive(Debug, Deserialize)]
struct ApiPlaylist {
    #[serde(default)]
    id: Option<ApiPlaylistId>,
    #[serde(default)]
    urn: Option<String>,
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    short_title: Option<String>,
    #[serde(default)]
    user: Option<ApiUser>,
    #[serde(default)]
    artwork_url: Option<String>,
    #[serde(default)]
    calculated_artwork_url: Option<String>,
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
    fn resolved_title(&self) -> Option<String> {
        self.title
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                self.short_title
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
            })
            .map(str::to_string)
    }

    fn resolve_id_and_urn(&self) -> Option<(u64, Option<String>)> {
        let non_empty_urn = self
            .urn
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if self.kind.as_deref() == Some("system-playlist") {
            if let Some(u) = non_empty_urn {
                return Some((stable_urn_id(u), Some(u.to_string())));
            }
        }
        match &self.id {
            Some(ApiPlaylistId::Numeric(n)) => Some((*n, None)),
            Some(ApiPlaylistId::Text(raw)) => {
                let s = raw.trim();
                if let Ok(n) = s.parse::<u64>() {
                    Some((n, None))
                } else if !s.is_empty() {
                    Some((stable_urn_id(s), Some(s.to_string())))
                } else {
                    non_empty_urn.map(|u| (stable_urn_id(u), Some(u.to_string())))
                }
            }
            None => non_empty_urn.map(|u| (stable_urn_id(u), Some(u.to_string()))),
        }
    }

    fn into_playlist_summary(self) -> Option<PlaylistSummary> {
        let (id, system_urn) = self.resolve_id_and_urn()?;
        let title = self.resolved_title()?;
        let first_track_art = self
            .tracks
            .iter()
            .find_map(|t| normalize_soundcloud_artwork_opt(t.artwork_url.clone()));
        let user_avatar = self
            .user
            .as_ref()
            .and_then(|u| normalize_soundcloud_artwork_opt(u.avatar_url.clone()));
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
            id,
            system_urn,
            title,
            creator,
            artwork_url: normalize_soundcloud_artwork_opt(self.artwork_url)
                .or_else(|| normalize_soundcloud_artwork_opt(self.calculated_artwork_url))
                .or(first_track_art)
                .or(user_avatar),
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
    playback_count: Option<u64>,
    #[serde(default)]
    media: Option<ApiMedia>,
}

impl ApiTrack {
    fn is_hydrated(&self) -> bool {
        self.title.is_some() && self.media.is_some()
    }

    fn is_blocked(&self) -> bool {
        self.streamable == Some(false) || matches!(self.policy.as_deref(), Some("BLOCK"))
    }

    fn into_playable_track(self) -> Option<Track> {
        if self.is_blocked() {
            return None;
        }
        let track = self.into_track()?;
        is_playable_track(&track).then_some(track)
    }

    fn into_track(self) -> Option<Track> {
        let title = self.title?;
        let media = self.media?;
        let avatar_fallback = self
            .user
            .as_ref()
            .and_then(|u| normalize_soundcloud_artwork_opt(u.avatar_url.clone()));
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
            artwork_url: normalize_soundcloud_artwork_opt(self.artwork_url).or(avatar_fallback),
            waveform_url: self.waveform_url,
            permalink_url: self.permalink_url.unwrap_or_default(),
            transcodings,
        };
        record_track_vibe_snapshot(&track, self.genre.as_deref(), self.tag_list.as_deref());
        if let Some(pc) = self.playback_count {
            record_track_playback_count(track.id, pc);
        }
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

    #[test]
    fn build_url_preserving_client_id_and_rejects_untrusted_next_href() {
        let url = build_url_preserving_client_id(
            "https://api-v2.soundcloud.com/charts?kind=top&offset=25&client_id=OLD_TOKEN&limit=25",
            &[("limit", "30")],
            "NEW_TOKEN",
        )
        .expect("valid url");
        let pairs: Vec<(String, String)> = url
            .query_pairs()
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect();
        assert_eq!(
            pairs,
            vec![
                ("kind".into(), "top".into()),
                ("offset".into(), "25".into()),
                ("limit".into(), "30".into()),
                ("client_id".into(), "NEW_TOKEN".into()),
            ]
        );
        assert!(build_url_preserving_client_id("ftp://soundcloud.com/x", &[], "T").is_err());

        let db = Db::open_in_memory().expect("db");
        let sc = ScClient::new(db).expect("sc");
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("rt");
        let cancel = CancellationToken::new();
        let err = rt
            .block_on(sc.fetch_next_page::<Track>("https://evil.example.com/charts?offset=10", &cancel))
            .expect_err("untrusted host must fail");
        assert!(matches!(err, ScError::InvalidUrl));
    }

    #[test]
    fn pagination_next_href_preserves_client_id_refreshes_on_401_and_filters_unplayable() {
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
            let srv_bg = srv_cancel.clone();
            let base = format!("http://{addr}");
            let base_srv = base.clone();

            tokio::spawn(async move {
                let playable = |id: u64, title: &str, pc: u64| -> String {
                    format!(
                        r#"{{"id":{id},"title":"{title}","user":{{"id":1,"username":"DJ Bông"}},"duration":180000,"playback_count":{pc},"permalink_url":"https://soundcloud.com/dj/{id}","media":{{"transcodings":[{{"url":"https://api-v2.soundcloud.com/media/{id}","snipped":false,"quality":"sq","format":{{"protocol":"progressive","mime_type":"audio/mpeg"}}}}]}}}}"#
                    )
                };
                loop {
                    let accepted = tokio::select! {
                        _ = srv_bg.cancelled() => break,
                        res = listener.accept() => res,
                    };
                    let Ok((mut sock, _)) = accepted else {
                        break;
                    };
                    let base_c = base_srv.clone();
                    tokio::spawn(async move {
                        let mut buf = [0u8; 4096];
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

                        let (status, body) = if path.starts_with("/search/tracks?") && path.contains("offset=25") {
                            if path.contains("client_id=FreshTokenNextPage001") {
                                (
                                    "200 OK",
                                    format!(
                                        r#"{{"collection":[{},{{"id":901,"title":"Blocked","streamable":false,"media":{{"transcodings":[]}}}},{{"id":902,"title":"PolicyBlock","policy":"BLOCK","media":{{"transcodings":[{{"url":"x","snipped":false,"format":{{"protocol":"progressive","mime_type":"audio/mpeg"}}}}]}}}},{{"id":903}}],"next_href":null}}"#,
                                        playable(26, "Page Two Track", 54321)
                                    ),
                                )
                            } else {
                                ("401 Unauthorized", "{}".to_string())
                            }
                        } else if path.starts_with("/search/tracks?") {
                            (
                                "200 OK",
                                format!(
                                    r#"{{"collection":[{}],"next_href":"{base_c}/search/tracks?q=top+hits&offset=25&limit=25&client_id=StaleNextHref"}}"#,
                                    playable(1, "Page One Track", 12345)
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

            let db = Db::open_in_memory().expect("db");
            db.set_cached_client_id("InitialClientIdToken1234567890")
                .expect("seed");
            let sc = ScClient::new_with_api_base(db, &base)
                .expect("sc")
                .with_test_refresh_client_id("FreshTokenNextPage001");
            let cancel = CancellationToken::new();

            let p1 = sc
                .fetch_charts(ChartKind::Top, &crate::models::EXPLORE_GENRES[0], 25, &cancel)
                .await
                .expect("charts page 1");
            assert_eq!(p1.items.len(), 1);
            assert_eq!(p1.items[0].id, 1);
            assert_eq!(track_playback_count(1), Some(12345));
            let next = p1.next_href.expect("next_href present");

            let p2 = sc
                .fetch_next_page::<Track>(&next, &cancel)
                .await
                .expect("next page succeeds after 401 refresh");
            assert_eq!(p2.items.len(), 1);
            assert_eq!(p2.items[0].id, 26);
            assert_eq!(track_playback_count(26), Some(54321));
            assert!(p2.next_href.is_none());

            srv_cancel.cancel();
        });
    }

    #[test]
    fn hydrate_tracks_by_ids_chunks_50_preserves_order_and_tolerates_missing() {
        use std::sync::atomic::{AtomicUsize, Ordering};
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
            let srv_bg = srv_cancel.clone();
            let batch_hits = Arc::new(AtomicUsize::new(0));
            let batch_hits_srv = Arc::clone(&batch_hits);

            tokio::spawn(async move {
                let make_item = |id: u64| -> String {
                    if id == 1055 || id == 1119 {
                        // Deleted on server (omitted by /tracks?ids=...)
                        return String::new();
                    }
                    if id == 1088 {
                        return format!(
                            r#"{{"id":{id},"title":"Blocked {id}","streamable":false,"media":{{"transcodings":[]}}}}"#
                        );
                    }
                    format!(
                        r#"{{"id":{id},"title":"Track {id}","user":{{"id":9,"username":"Author"}},"duration":120000,"permalink_url":"https://soundcloud.com/a/{id}","media":{{"transcodings":[{{"url":"https://api-v2.soundcloud.com/media/{id}","snipped":false,"quality":"sq","format":{{"protocol":"progressive","mime_type":"audio/mpeg"}}}}]}}}}"#
                    )
                };
                loop {
                    let accepted = tokio::select! {
                        _ = srv_bg.cancelled() => break,
                        res = listener.accept() => res,
                    };
                    let Ok((mut sock, _)) = accepted else {
                        break;
                    };
                    let hits_c = Arc::clone(&batch_hits_srv);
                    tokio::spawn(async move {
                        let mut buf = [0u8; 4096];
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

                        let (status, body) = if path.starts_with("/playlists/777") {
                            let mut arr = Vec::with_capacity(120);
                            for id in 1001..=1120_u64 {
                                if id <= 1005 {
                                    arr.push(make_item(id));
                                } else {
                                    arr.push(format!(r#"{{"id":{id}}}"#));
                                }
                            }
                            (
                                "200 OK",
                                format!(
                                    r#"{{"id":777,"title":"Big Set","track_count":120,"user":{{"id":9,"username":"Curator"}},"tracks":[{}]}}"#,
                                    arr.join(",")
                                ),
                            )
                        } else if path.starts_with("/tracks?") {
                            hits_c.fetch_add(1, Ordering::SeqCst);
                            let full = format!("http://127.0.0.1{path}");
                            let ids_raw = reqwest::Url::parse(&full)
                                .ok()
                                .and_then(|u| {
                                    u.query_pairs()
                                        .find(|(k, _)| k == "ids")
                                        .map(|(_, v)| v.into_owned())
                                })
                                .unwrap_or_default();
                            let ids: Vec<u64> = ids_raw
                                .split(',')
                                .filter_map(|s| s.parse::<u64>().ok())
                                .collect();
                            assert!(ids.len() <= HYDRATE_BATCH_SIZE, "batch exceeded 50 IDs");
                            // Return in reverse order to prove order preservation comes from merge/unique_ids!
                            let items: Vec<String> = ids
                                .into_iter()
                                .rev()
                                .map(make_item)
                                .filter(|s| !s.is_empty())
                                .collect();
                            ("200 OK", format!("[{}]", items.join(",")))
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

            let db = Db::open_in_memory().expect("db");
            db.set_cached_client_id("ValidCachedClientIdToken1234567890")
                .expect("seed");
            let sc = ScClient::new_with_api_base(db, format!("http://{addr}")).expect("sc");
            let cancel = CancellationToken::new();

            let raw = sc.fetch_playlist_raw(777, &cancel).await.expect("raw load");
            assert_eq!(raw.slots.len(), 120);
            assert_eq!(raw.missing_ids.len(), 115); // 1006..=1120

            let hydrated = sc
                .hydrate_tracks_by_ids(&raw.missing_ids, &cancel)
                .await
                .expect("hydrate");
            assert_eq!(batch_hits.load(Ordering::SeqCst), 3); // 50 + 50 + 15
            let mut map = HashMap::new();
            for t in hydrated {
                map.insert(t.id, t);
            }
            let merged = merge_hydrated_playlist_tracks(&raw.slots, &map);
            let expected_ids: Vec<u64> = (1001..=1120)
                .filter(|id| !matches!(id, 1055 | 1088 | 1119))
                .collect();
            assert_eq!(
                merged.iter().map(|t| t.id).collect::<Vec<_>>(),
                expected_ids
            );

            srv_cancel.cancel();
        });
    }

    #[test]
    fn charts_mixed_selections_search_paged_and_artist_endpoints_with_fallbacks() {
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
            let srv_bg = srv_cancel.clone();

            tokio::spawn(async move {
                let playable = |id: u64, title: &str| -> String {
                    format!(
                        r#"{{"id":{id},"title":"{title}","user":{{"id":42,"username":"Sơn Tùng"}},"duration":200000,"playback_count":9900,"permalink_url":"https://soundcloud.com/st/{id}","media":{{"transcodings":[{{"url":"https://api-v2.soundcloud.com/media/{id}","snipped":false,"quality":"sq","format":{{"protocol":"progressive","mime_type":"audio/mpeg"}}}}]}}}}"#
                    )
                };
                loop {
                    let accepted = tokio::select! {
                        _ = srv_bg.cancelled() => break,
                        res = listener.accept() => res,
                    };
                    let Ok((mut sock, _)) = accepted else {
                        break;
                    };
                    tokio::spawn(async move {
                        let mut buf = [0u8; 4096];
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

                        let (status, body) = if path.starts_with("/charts?") {
                            // Force chart failure -> fallback to genre search!
                            ("500 Internal Server Error", "{}".to_string())
                        } else if path.starts_with("/mixed-selections?") {
                            // Force 404 -> fallback to playlists search!
                            ("404 Not Found", "{}".to_string())
                        } else if path.starts_with("/search/tracks?") {
                            (
                                "200 OK",
                                format!(
                                    r#"{{"collection":[{}],"next_href":"https://api-v2.soundcloud.com/search/tracks?offset=25"}}"#,
                                    playable(301, "Fallback Chart Track")
                                ),
                            )
                        } else if path.starts_with("/search/playlists?") {
                            (
                                "200 OK",
                                r#"{"collection":[{"id":401,"title":"Fallback Mix","user":{"id":1,"username":"Curator"},"track_count":10}],"next_href":"https://api-v2.soundcloud.com/search/playlists?offset=12"}"#.to_string(),
                            )
                        } else if path.starts_with("/search/users?") {
                            (
                                "200 OK",
                                r#"{"collection":[{"id":42,"username":"Sơn Tùng","followers_count":50000,"track_count":15}],"next_href":null}"#.to_string(),
                            )
                        } else if path.starts_with("/users/42/toptracks?") {
                            // Force 404 -> fallback to /users/42/tracks
                            ("404 Not Found", "{}".to_string())
                        } else if path.starts_with("/users/42/tracks?") {
                            (
                                "200 OK",
                                format!(
                                    r#"{{"collection":[{}],"next_href":null}}"#,
                                    playable(501, "Artist Latest Fallback")
                                ),
                            )
                        } else if path.starts_with("/users/42/playlists_without_albums?") {
                            (
                                "200 OK",
                                r#"{"collection":[{"id":601,"title":"Artist Set","user":{"id":42,"username":"Sơn Tùng"},"track_count":5}],"next_href":null}"#.to_string(),
                            )
                        } else if path.starts_with("/users/42/albums?") {
                            (
                                "200 OK",
                                r#"{"collection":[{"id":602,"title":"Artist LP","user":{"id":42,"username":"Sơn Tùng"},"track_count":8}],"next_href":null}"#.to_string(),
                            )
                        } else if path.starts_with("/users/42?") {
                            (
                                "200 OK",
                                r#"{"id":42,"username":"Sơn Tùng","followers_count":50000,"track_count":15,"description":"Artist bio line"}"#.to_string(),
                            )
                        } else if path.starts_with("/stream/users/42/reposts?") {
                            (
                                "200 OK",
                                format!(
                                    r#"{{"collection":[{{"type":"track-repost","track":{}}},{{"type":"playlist-repost","playlist":{{"id":99}}}}],"next_href":null}}"#,
                                    playable(701, "Reposted Gem")
                                ),
                            )
                        } else if path.starts_with("/stream/users/99/reposts?") {
                            ("403 Forbidden", "{}".to_string())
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

            let db = Db::open_in_memory().expect("db");
            db.set_cached_client_id("ValidCachedClientIdToken1234567890")
                .expect("seed");
            let sc = ScClient::new_with_api_base(db, format!("http://{addr}")).expect("sc");
            let cancel = CancellationToken::new();

            let chart = sc
                .fetch_charts(ChartKind::Trending, &crate::models::EXPLORE_GENRES[1], 20, &cancel)
                .await
                .expect("chart fallback");
            assert_eq!(chart.items[0].id, 301);

            let mixed = sc
                .fetch_mixed_selections(8, &cancel)
                .await
                .expect("mixed fallback");
            assert_eq!(mixed.len(), 1);
            assert_eq!(mixed[0].playlists[0].id, 401);

            let (unified, t_next, a_next, p_next) =
                sc.search_all_paged("sơn tùng", &cancel).await.expect("search_all_paged");
            assert_eq!(unified.tracks[0].id, 301);
            assert_eq!(unified.artists[0].id, 42);
            assert_eq!(unified.playlists[0].id, 401);
            assert!(t_next.is_some());
            assert!(p_next.is_some());
            assert!(a_next.is_none());

            let prof = sc.fetch_user_profile(42, &cancel).await.expect("profile");
            assert_eq!(prof.bio.as_deref(), Some("Artist bio line"));

            let top = sc
                .fetch_user_top_tracks_paged(42, 20, &cancel)
                .await
                .expect("top fallback");
            assert_eq!(top.items[0].id, 501);

            let sets = sc
                .fetch_user_playlists_and_albums_paged(42, 20, &cancel)
                .await
                .expect("playlists+albums");
            assert_eq!(sets.items.len(), 2);
            assert!(sets.items[0].is_album);
            assert!(!sets.items[1].is_album);

            let reposts = sc
                .fetch_user_reposts_paged(42, 20, &cancel)
                .await
                .expect("reposts");
            assert_eq!(reposts.items.len(), 1);
            assert_eq!(reposts.items[0].id, 701);

            let blocked_reposts = sc
                .fetch_user_reposts_paged(99, 20, &cancel)
                .await
                .expect("403 reposts degrades cleanly");
            assert!(blocked_reposts.items.is_empty());

            srv_cancel.cancel();
        });
    }

    #[test]
    fn mixed_selections_parses_string_urn_and_numeric_playlists_across_all_shelves() {
        let json = r#"{
            "collection": [
                {
                    "id": "soundcloud:selections:trending-by-genre",
                    "title": "Trending by genre",
                    "description": "Top tracks across SoundCloud",
                    "items": {
                        "collection": [
                            {
                                "id": "soundcloud:system-playlists:trending-by-genre:trap",
                                "urn": "soundcloud:system-playlists:trending-by-genre:trap",
                                "kind": "system-playlist",
                                "short_title": "Trap",
                                "calculated_artwork_url": "https://i1.sndcdn.com/artworks-trap.jpg",
                                "permalink_url": "https://soundcloud.com/discover/sets/trending-by-genre:trap",
                                "track_count": 50,
                                "user": null
                            },
                            { "unexpected": "ignored_entry" }
                        ]
                    }
                },
                {
                    "id": 888,
                    "title": "Made for you",
                    "items": {
                        "collection": [
                            {
                                "id": 123456,
                                "title": "Chill Vietmix",
                                "user": { "id": 42, "username": "DJ Bong" },
                                "track_count": 20,
                                "is_album": false,
                                "permalink_url": "https://soundcloud.com/djbong/sets/chill"
                            }
                        ]
                    }
                }
            ]
        }"#;

        let parsed: ApiMixedSelectionCollection =
            serde_json::from_str(json).expect("mixed-selections URN + u64 must deserialize");
        let selections: Vec<MixedSelection> = parsed
            .collection
            .into_iter()
            .filter_map(ApiMixedSelection::into_mixed_selection)
            .collect();

        assert_eq!(selections.len(), 2);
        assert_eq!(selections[0].title, "Trending by genre");
        assert_eq!(
            selections[0].description.as_deref(),
            Some("Top tracks across SoundCloud")
        );
        assert_eq!(selections[0].playlists.len(), 1);
        let sys_pl = &selections[0].playlists[0];
        assert_eq!(
            sys_pl.id,
            stable_urn_id("soundcloud:system-playlists:trending-by-genre:trap")
        );
        assert_eq!(
            sys_pl.system_urn.as_deref(),
            Some("soundcloud:system-playlists:trending-by-genre:trap")
        );
        assert_eq!(sys_pl.title, "Trap");
        assert_eq!(
            sys_pl.artwork_url.as_deref(),
            Some("https://i1.sndcdn.com/artworks-trap.jpg")
        );

        assert_eq!(selections[1].title, "Made for you");
        let num_pl = &selections[1].playlists[0];
        assert_eq!(num_pl.id, 123456);
        assert_eq!(num_pl.system_urn, None);
        assert_eq!(num_pl.creator, "DJ Bong");
    }

    #[test]
    fn system_playlist_encodes_urn_hydrates_chunks_of_50_and_explore_never_hits_charts() {
        use std::sync::atomic::{AtomicUsize, Ordering};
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
            let srv_bg = srv_cancel.clone();
            let charts_hits = Arc::new(AtomicUsize::new(0));
            let sys_hits = Arc::new(AtomicUsize::new(0));
            let batch_hits = Arc::new(AtomicUsize::new(0));
            let charts_hits_srv = Arc::clone(&charts_hits);
            let sys_hits_srv = Arc::clone(&sys_hits);
            let batch_hits_srv = Arc::clone(&batch_hits);

            tokio::spawn(async move {
                let make_track = |id: u64, title: &str| -> String {
                    format!(
                        r#"{{"id":{id},"title":"{title}","user":{{"id":7,"username":"Trap Artist"}},"duration":185000,"permalink_url":"https://soundcloud.com/trap/{id}","media":{{"transcodings":[{{"url":"https://api-v2.soundcloud.com/media/{id}","snipped":false,"quality":"sq","format":{{"protocol":"progressive","mime_type":"audio/mpeg"}}}}]}}}}"#
                    )
                };
                loop {
                    let accepted = tokio::select! {
                        _ = srv_bg.cancelled() => break,
                        res = listener.accept() => res,
                    };
                    let Ok((mut sock, _)) = accepted else {
                        break;
                    };
                    let charts_hits_srv = Arc::clone(&charts_hits_srv);
                    let sys_hits_srv = Arc::clone(&sys_hits_srv);
                    let batch_hits_srv = Arc::clone(&batch_hits_srv);
                    tokio::spawn(async move {
                        let mut buf = [0u8; 4096];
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

                        let (status, body) = if path.starts_with("/charts?") {
                            charts_hits_srv.fetch_add(1, Ordering::SeqCst);
                            ("404 Not Found", "{}".to_string())
                        } else if path.starts_with("/mixed-selections?") {
                            (
                                "200 OK",
                                r#"{"collection":[{"id":"sel-1","title":"Trending by genre","items":{"collection":[{"id":"soundcloud:system-playlists:trending-by-genre:trap","urn":"soundcloud:system-playlists:trending-by-genre:trap","kind":"system-playlist","short_title":"Trap","track_count":65},{"id":"soundcloud:system-playlists:charts-top:electronic:vn","urn":"soundcloud:system-playlists:charts-top:electronic:vn","kind":"system-playlist","short_title":"Top Electronic","track_count":2}]}}]}"#.to_string(),
                            )
                        } else if path.starts_with(
                            "/system-playlists/soundcloud%3Asystem-playlists%3Atrending-by-genre%3Atrap?",
                        ) {
                            sys_hits_srv.fetch_add(1, Ordering::SeqCst);
                            let mut items = vec![make_track(2001, "Hydrated Trap 1")];
                            for id in 2002..=2065_u64 {
                                items.push(format!(r#"{{"id":{id}}}"#));
                            }
                            (
                                "200 OK",
                                format!(
                                    r#"{{"id":"soundcloud:system-playlists:trending-by-genre:trap","urn":"soundcloud:system-playlists:trending-by-genre:trap","kind":"system-playlist","short_title":"Trap","track_count":65,"tracks":[{}]}}"#,
                                    items.join(",")
                                ),
                            )
                        } else if path.starts_with(
                            "/system-playlists/soundcloud%3Asystem-playlists%3Acharts-top%3Aelectronic%3Avn?",
                        ) {
                            sys_hits_srv.fetch_add(1, Ordering::SeqCst);
                            (
                                "200 OK",
                                format!(
                                    r#"{{"urn":"soundcloud:system-playlists:charts-top:electronic:vn","kind":"system-playlist","title":"Top Electronic","tracks":[{},{}]}}"#,
                                    make_track(3001, "Chart Elec 1"),
                                    r#"{"id":3002}"#
                                ),
                            )
                        } else if path.starts_with("/tracks?") {
                            batch_hits_srv.fetch_add(1, Ordering::SeqCst);
                            let url = reqwest::Url::parse(&format!("http://localhost{path}"))
                                .expect("url");
                            let ids_raw = url
                                .query_pairs()
                                .find(|(k, _)| k == "ids")
                                .map(|(_, v)| v.into_owned())
                                .unwrap_or_default();
                            let ids: Vec<u64> = ids_raw
                                .split(',')
                                .filter_map(|s| s.parse::<u64>().ok())
                                .collect();
                            assert!(ids.len() <= HYDRATE_BATCH_SIZE);
                            let items: Vec<String> = ids
                                .into_iter()
                                .rev()
                                .map(|id| make_track(id, &format!("Track {id}")))
                                .collect();
                            ("200 OK", format!("[{}]", items.join(",")))
                        } else if path.starts_with("/search/tracks?") {
                            (
                                "200 OK",
                                format!(
                                    r#"{{"collection":[{}],"next_href":null}}"#,
                                    make_track(4001, "Silent Search Fallback")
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

            let db = Db::open_in_memory().expect("db");
            db.set_cached_client_id("ValidCachedClientIdToken1234567890")
                .expect("seed");
            let sc = ScClient::new_with_api_base(db, format!("http://{addr}")).expect("sc");
            let cancel = CancellationToken::new();

            let (summary, tracks) = sc
                .fetch_system_playlist("soundcloud:system-playlists:trending-by-genre:trap", &cancel)
                .await
                .expect("fetch_system_playlist");
            assert_eq!(
                summary.id,
                stable_urn_id("soundcloud:system-playlists:trending-by-genre:trap")
            );
            assert_eq!(tracks.len(), 65);
            assert_eq!(tracks[0].id, 2001);
            assert_eq!(tracks[64].id, 2065);
            assert_eq!(batch_hits.load(Ordering::SeqCst), 2); // 50 + 14

            // Explore Electronic Top discovers the regional system-playlist URN via /mixed-selections
            // and never calls deprecated /charts.
            let elec_chart = sc
                .fetch_charts(ChartKind::Top, &crate::models::EXPLORE_GENRES[1], 50, &cancel)
                .await
                .expect("electronic chart");
            assert_eq!(elec_chart.items.len(), 2);
            assert_eq!(elec_chart.items[0].id, 3001);
            assert_eq!(elec_chart.items[1].id, 3002);

            // Genre without system playlist falls back silently to track search without hitting /charts.
            let house_chart = sc
                .fetch_charts(ChartKind::Top, &crate::models::EXPLORE_GENRES[2], 20, &cancel)
                .await
                .expect("house silent fallback");
            assert_eq!(house_chart.items[0].id, 4001);
            assert_eq!(charts_hits.load(Ordering::SeqCst), 0);
            assert!(sys_hits.load(Ordering::SeqCst) >= 2);

            srv_cancel.cancel();
        });
    }

    #[test]
    fn artwork_and_calculated_artwork_urls_normalize_to_t300x300_preserving_t500_and_external() {
        let playlist_json = r#"{
            "id": "soundcloud:system-playlists:curated:voice-notes",
            "urn": "soundcloud:system-playlists:curated:voice-notes",
            "kind": "system-playlist",
            "short_title": "Exclusive Voice Notes",
            "artwork_url": null,
            "calculated_artwork_url": "https://i1.sndcdn.com/artworks-voicenotes-large.jpg",
            "tracks": []
        }"#;
        let parsed_pl: ApiPlaylist = serde_json::from_str(playlist_json).expect("playlist json");
        let summary = parsed_pl.into_playlist_summary().expect("playlist summary");
        assert_eq!(
            summary.artwork_url.as_deref(),
            Some("https://i1.sndcdn.com/artworks-voicenotes-t300x300.jpg")
        );

        let hero_pl_json = r#"{
            "id": 9901,
            "title": "Curated by SoundCloud",
            "artwork_url": "https://i1.sndcdn.com/artworks-curated-t500x500.jpg",
            "calculated_artwork_url": "https://i1.sndcdn.com/artworks-fallback-large.jpg",
            "tracks": []
        }"#;
        let parsed_hero: ApiPlaylist = serde_json::from_str(hero_pl_json).expect("hero playlist");
        let hero_summary = parsed_hero.into_playlist_summary().expect("hero summary");
        assert_eq!(
            hero_summary.artwork_url.as_deref(),
            Some("https://i1.sndcdn.com/artworks-curated-t500x500.jpg")
        );

        let track_json = r#"{
            "id": 551,
            "title": "Track With Small Art",
            "artwork_url": "https://i1.sndcdn.com/artworks-track-t50x50.jpg?v=1",
            "user": {
                "id": 88,
                "username": "Artist",
                "avatar_url": "https://i1.sndcdn.com/avatars-artist-badge.jpg"
            },
            "media": { "transcodings": [] }
        }"#;
        let parsed_track: ApiTrack = serde_json::from_str(track_json).expect("track json");
        let track = parsed_track.into_track().expect("track");
        assert_eq!(
            track.artwork_url.as_deref(),
            Some("https://i1.sndcdn.com/artworks-track-t300x300.jpg?v=1")
        );

        let user_json = r#"{
            "id": 88,
            "username": "Artist",
            "avatar_url": "https://i1.sndcdn.com/avatars-artist-t120x120.png"
        }"#;
        let parsed_user: ApiUser = serde_json::from_str(user_json).expect("user json");
        let artist = parsed_user.into_artist_summary().expect("artist");
        assert_eq!(
            artist.avatar_url.as_deref(),
            Some("https://i1.sndcdn.com/avatars-artist-t300x300.png")
        );

        let ext_json = r#"{
            "id": 9902,
            "title": "External Art",
            "artwork_url": "https://cdn.example.com/cover-large.jpg",
            "tracks": []
        }"#;
        let parsed_ext: ApiPlaylist = serde_json::from_str(ext_json).expect("ext json");
        let ext_summary = parsed_ext.into_playlist_summary().expect("ext summary");
        assert_eq!(
            ext_summary.artwork_url.as_deref(),
            Some("https://cdn.example.com/cover-large.jpg")
        );
    }

    #[tokio::test]
    async fn discover_system_urns_does_not_cache_empty_on_transient_error_and_retries() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_srv = hits.clone();

        let srv = tokio::spawn(async move {
            for _ in 0..2 {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let n = hits_srv.fetch_add(1, Ordering::SeqCst);
                tokio::spawn(async move {
                    let mut buf = [0u8; 1024];
                    let _ = sock.read(&mut buf).await;
                    let resp = if n == 0 {
                        "HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\n\r\n".to_string()
                    } else {
                        let body = r#"{"collection":[{"urn":"soundcloud:selections:1","title":"Charts","items":{"collection":[{"urn":"soundcloud:system-playlists:charts-top:all-music:vn","title":"Top 50"}]}}]}"#;
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
                            body.len(),
                            body
                        )
                    };
                    let _ = sock.write_all(resp.as_bytes()).await;
                });
            }
        });

        let db = Db::open_in_memory().expect("in-memory db");
        db.set_cached_client_id("ValidCachedClientIdToken1234567890")
            .expect("seed client_id");
        let client = ScClient::new_with_api_base(db, format!("http://{addr}")).expect("client");
        let cancel = CancellationToken::new();

        // First call sees 500 -> returns empty and must NOT cache an empty Vec.
        let first = client.discover_system_urns(&cancel).await;
        assert!(first.is_empty());
        assert!(client.discovered_system_urns.read().await.is_none());

        // Second call retries and caches the discovered URN.
        let second = client.discover_system_urns(&cancel).await;
        assert_eq!(
            second,
            vec!["soundcloud:system-playlists:charts-top:all-music:vn".to_string()]
        );
        assert_eq!(hits.load(Ordering::SeqCst), 2);

        // Third call hits the cache without another HTTP request.
        let third = client.discover_system_urns(&cancel).await;
        assert_eq!(third, second);
        assert_eq!(hits.load(Ordering::SeqCst), 2);

        srv.abort();
    }

    #[tokio::test]
    async fn audit_fixes_validate_api_url_short_title_and_transcoding_guard() {
        let db = Db::open_in_memory().expect("in-memory db");
        let client = ScClient::new_with_api_base(db, "http://127.0.0.1:45123")
            .expect("client");

        assert!(client
            .validate_next_href("https://api-v2.soundcloud.com/tracks?offset=10")
            .is_ok());
        assert!(client
            .validate_next_href("http://127.0.0.1:45123/tracks?offset=10")
            .is_ok());
        assert!(client
            .validate_next_href("http://api-v2.soundcloud.com/tracks?offset=10")
            .is_err());
        assert!(client
            .validate_next_href("https://api-v2.soundcloud.com:8443/tracks")
            .is_err());
        assert!(client
            .validate_next_href("http://127.0.0.1:9999/tracks")
            .is_err());
        assert!(client
            .validate_next_href("https://evil.example.com/tracks")
            .is_err());

        let hostile = Transcoding {
            url: "https://evil.example.com/media".into(),
            protocol: StreamProtocol::Progressive,
            mime_type: "audio/mpeg".into(),
            quality: "sq".into(),
            preset: Some("mp3_0_0".into()),
            snipped: false,
        };
        let cancel = CancellationToken::new();
        assert!(matches!(
            client.resolve_transcoding_stream_url(&hostile, &cancel).await,
            Err(ScError::InvalidUrl)
        ));

        let pl: ApiPlaylist = serde_json::from_str(
            r#"{"id":42,"title":"   ","short_title":"Trap Essentials"}"#,
        )
        .expect("parse playlist");
        assert_eq!(pl.resolved_title().as_deref(), Some("Trap Essentials"));

        let sel: ApiMixedSelection = serde_json::from_str(
            r#"{"id":"sel-1","title":"","short_title":"Chill Mix","items":{"collection":[{"id":42,"title":"   ","short_title":"Lo-Fi"}]}}"#,
        )
        .expect("parse selection");
        let parsed = sel.into_mixed_selection().expect("short_title fallback");
        assert_eq!(parsed.title, "Chill Mix");
        assert_eq!(parsed.playlists[0].title, "Lo-Fi");
    }

    #[test]
    fn oauth_host_scoping_allows_only_api_v2_and_exact_test_base() {
        let api_base = reqwest::Url::parse("http://127.0.0.1:45123").unwrap();
        assert!(is_allowed_oauth_url(
            &reqwest::Url::parse("https://api-v2.soundcloud.com/me").unwrap(),
            Some(&api_base),
        ));
        assert!(is_allowed_oauth_url(
            &reqwest::Url::parse("http://127.0.0.1:45123/me").unwrap(),
            Some(&api_base),
        ));
        assert!(!is_allowed_oauth_url(
            &reqwest::Url::parse("https://cf-media.sndcdn.com/track.mp3").unwrap(),
            Some(&api_base),
        ));
        assert!(!is_allowed_oauth_url(
            &reqwest::Url::parse("https://soundcloud.com/me").unwrap(),
            Some(&api_base),
        ));
        assert!(!is_allowed_oauth_url(
            &reqwest::Url::parse("http://api-v2.soundcloud.com/me").unwrap(),
            Some(&api_base),
        ));
        assert!(!is_allowed_oauth_url(
            &reqwest::Url::parse("http://127.0.0.1:49999/me").unwrap(),
            Some(&api_base),
        ));
        assert!(!is_allowed_oauth_url(
            &reqwest::Url::parse("https://user:pass@api-v2.soundcloud.com/me").unwrap(),
            Some(&api_base),
        ));
    }

    #[test]
    fn parses_authenticated_me_stream_likes_playlists_and_followings_fixtures() {
        let me_json = r#"{
            "id": 4242,
            "username": "BongUser",
            "full_name": "Bông Listener",
            "permalink": "bong-user",
            "permalink_url": "https://soundcloud.com/bong-user",
            "avatar_url": "https://i1.sndcdn.com/avatars-001-large.jpg",
            "followers_count": 120,
            "followings_count": 45,
            "track_count": 3,
            "playlist_count": 7
        }"#;
        let api_me: ApiUser = serde_json::from_str(me_json).expect("me json");
        let profile = api_me.into_account_profile().expect("profile");
        assert_eq!(profile.id, 4242);
        assert_eq!(profile.display_name(), "BongUser");
        assert_eq!(
            profile.avatar_url.as_deref(),
            Some("https://i1.sndcdn.com/avatars-001-t300x300.jpg")
        );
        assert_eq!(profile.followings_count, 45);
        assert_eq!(profile.playlist_count, 7);

        let stream_json = r#"{
            "collection": [
                {
                    "type": "track",
                    "created_at": "2026-12-15T10:00:00Z",
                    "track": {
                        "id": 101,
                        "title": "New Track",
                        "user": { "id": 11, "username": "Artist One" },
                        "duration": 180000,
                        "artwork_url": "https://i1.sndcdn.com/art-101-large.jpg",
                        "permalink_url": "https://soundcloud.com/a1/101",
                        "media": { "transcodings": [{ "url": "https://api-v2.soundcloud.com/media/101", "snipped": false, "quality": "sq", "format": { "protocol": "progressive", "mime_type": "audio/mpeg" } }] }
                    }
                },
                {
                    "type": "track-repost",
                    "created_at": "2026-12-15T09:00:00Z",
                    "user": { "id": 99, "username": "DJ Reposter" },
                    "track": {
                        "id": 102,
                        "title": "Reposted Track",
                        "user": { "id": 12, "username": "Artist Two" },
                        "duration": 210000,
                        "permalink_url": "https://soundcloud.com/a2/102",
                        "media": { "transcodings": [{ "url": "https://api-v2.soundcloud.com/media/102", "snipped": false, "quality": "sq", "format": { "protocol": "progressive", "mime_type": "audio/mpeg" } }] }
                    }
                },
                {
                    "type": "playlist",
                    "created_at": "2026-12-15T08:00:00Z",
                    "playlist": {
                        "id": 501,
                        "title": "Fresh EP",
                        "is_album": true,
                        "track_count": 4,
                        "user": { "id": 13, "username": "Artist Three" },
                        "tracks": []
                    }
                },
                {
                    "type": "playlist-repost",
                    "created_at": "2026-12-15T07:00:00Z",
                    "user": { "id": 88, "username": "Curator Repost" },
                    "playlist": {
                        "id": 502,
                        "title": "Weekend Mix",
                        "track_count": 9,
                        "user": { "id": 14, "username": "Curator" },
                        "tracks": []
                    }
                }
            ],
            "next_href": "https://api-v2.soundcloud.com/stream?offset=4"
        }"#;
        let stream_page = parse_stream_page_bytes(stream_json.as_bytes()).expect("stream page");
        assert_eq!(stream_page.items.len(), 4);
        assert!(!stream_page.items[0].is_repost);
        assert!(stream_page.items[1].is_repost);
        assert_eq!(
            stream_page.items[1].reposted_by.as_deref(),
            Some("DJ Reposter")
        );
        assert!(stream_page.items[2].as_playlist().unwrap().is_album);
        assert!(stream_page.items[3].is_repost);
        assert_eq!(
            stream_page.items[3].reposted_by.as_deref(),
            Some("Curator Repost")
        );
        assert_eq!(
            stream_page.next_href.as_deref(),
            Some("https://api-v2.soundcloud.com/stream?offset=4")
        );

        let likes_json = r#"{
            "collection": [
                {
                    "created_at": "2026-12-14T12:00:00Z",
                    "track": {
                        "id": 701,
                        "title": "Liked Song",
                        "user": { "id": 21, "username": "Singer" },
                        "duration": 200000,
                        "permalink_url": "https://soundcloud.com/singer/701",
                        "media": { "transcodings": [{ "url": "https://api-v2.soundcloud.com/media/701", "snipped": false, "quality": "sq", "format": { "protocol": "progressive", "mime_type": "audio/mpeg" } }] }
                    }
                }
            ],
            "next_href": null
        }"#;
        let likes_page = Track::parse_page_bytes(likes_json.as_bytes()).expect("likes");
        assert_eq!(likes_page.items.len(), 1);
        assert_eq!(likes_page.items[0].id, 701);

        let playlists_json = r#"{
            "collection": [{ "id": 801, "title": "My Favorites", "track_count": 12, "user": { "id": 4242, "username": "BongUser" }, "tracks": [] }],
            "next_href": null
        }"#;
        let playlists_page =
            PlaylistSummary::parse_page_bytes(playlists_json.as_bytes()).expect("playlists");
        assert_eq!(playlists_page.items.len(), 1);
        assert_eq!(playlists_page.items[0].title, "My Favorites");

        let followings_json = r#"{
            "collection": [{ "id": 901, "username": "Followed DJ", "followers_count": 5000, "track_count": 30 }],
            "next_href": null
        }"#;
        let followings_page =
            ArtistSummary::parse_page_bytes(followings_json.as_bytes()).expect("followings");
        assert_eq!(followings_page.items.len(), 1);
        assert_eq!(followings_page.items[0].username, "Followed DJ");
    }

    #[tokio::test]
    async fn oauth_header_scoping_redirect_block_and_401_unauthorized_work() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let external_received_auth = Arc::new(AtomicBool::new(false));
        let ext_flag = Arc::clone(&external_received_auth);
        let ext_listener = TcpListener::bind("127.0.0.1:0").await.expect("bind ext");
        let ext_addr = ext_listener.local_addr().expect("ext addr");
        let ext_srv = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = ext_listener.accept().await else {
                    break;
                };
                let ext_flag = Arc::clone(&ext_flag);
                tokio::spawn(async move {
                    let mut buf = [0u8; 4096];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    let req_text = String::from_utf8_lossy(&buf[..n]).to_ascii_lowercase();
                    if req_text.contains("authorization:") {
                        ext_flag.store(true, Ordering::SeqCst);
                    }
                    let body = "external-ok";
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                });
            }
        });

        let return_401 = Arc::new(AtomicBool::new(false));
        let flag_401 = Arc::clone(&return_401);
        let api_seen_auth = Arc::new(AtomicBool::new(false));
        let flag_api_auth = Arc::clone(&api_seen_auth);

        let api_listener = TcpListener::bind("127.0.0.1:0").await.expect("bind api");
        let api_addr = api_listener.local_addr().expect("api addr");
        let ext_url = format!("http://{ext_addr}/steal");
        let api_srv = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = api_listener.accept().await else {
                    break;
                };
                let flag_401 = Arc::clone(&flag_401);
                let flag_api_auth = Arc::clone(&flag_api_auth);
                let ext_url = ext_url.clone();
                tokio::spawn(async move {
                    let mut buf = [0u8; 4096];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    let req_text = String::from_utf8_lossy(&buf[..n]);
                    let first_line = req_text.lines().next().unwrap_or("");
                    let lower = req_text.to_ascii_lowercase();
                    if lower.contains("authorization: oauth test-secret-token-123") {
                        flag_api_auth.store(true, Ordering::SeqCst);
                    }

                    let resp = if first_line.starts_with("GET /redirect-evil") {
                        format!(
                            "HTTP/1.1 302 Found\r\nLocation: {ext_url}\r\nContent-Length: 0\r\n\r\n"
                        )
                    } else if flag_401.load(Ordering::SeqCst) {
                        "HTTP/1.1 401 Unauthorized\r\nContent-Length: 2\r\n\r\n{}".to_string()
                    } else if first_line.starts_with("GET /me") {
                        let body = r#"{"id":77,"username":"OAuthUser","permalink":"oauth-user","permalink_url":"https://soundcloud.com/oauth-user","followers_count":5,"followings_count":2,"track_count":1,"playlist_count":0}"#;
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                            body.len()
                        )
                    } else if first_line.starts_with("GET /transcode/1") {
                        let body = format!(r#"{{"url":"{ext_url}"}}"#);
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                            body.len()
                        )
                    } else {
                        "HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}".to_string()
                    };
                    let _ = sock.write_all(resp.as_bytes()).await;
                });
            }
        });

        let db = Db::open_in_memory().expect("db");
        db.set_cached_client_id("ValidCachedClientIdToken1234567890")
            .expect("seed client_id");
        let sc = ScClient::new_with_api_base(db, format!("http://{api_addr}")).expect("sc");
        let cancel = CancellationToken::new();

        sc.set_oauth_token(SecretToken::new("test-secret-token-123").unwrap());
        let me = sc.fetch_me(&cancel).await.expect("fetch_me");
        assert_eq!(me.id, 77);
        assert!(api_seen_auth.load(Ordering::SeqCst));

        // Resolving transcoding sends Authorization to api_base, NOT to returned external/CDN URL.
        let t = Transcoding {
            url: format!("http://{api_addr}/transcode/1"),
            protocol: StreamProtocol::Progressive,
            mime_type: "audio/mpeg".into(),
            quality: "sq".into(),
            preset: Some("mp3_0_0".into()),
            snipped: false,
        };
        let resolved = sc
            .resolve_transcoding_stream_url(&t, &cancel)
            .await
            .expect("resolve")
            .expect("stream info");
        let _ = sc
            .send_get(reqwest::Url::parse(&resolved.url).unwrap(), &cancel)
            .await
            .expect("fetch cdn url");
        assert!(
            !external_received_auth.load(Ordering::SeqCst),
            "Authorization header leaked to external/CDN URL"
        );

        // Cross-host redirect from api_base to external host MUST be blocked.
        let redir_res = sc
            .fetch_stream(Some(&format!("http://{api_addr}/redirect-evil")), &cancel)
            .await;
        assert!(redir_res.is_err());
        assert!(
            !external_received_auth.load(Ordering::SeqCst),
            "Authorization header leaked across cross-host redirect"
        );

        // 401 on authenticated API endpoint maps cleanly to ScError::Unauthorized
        // and raises the generation-scoped session-expired latch once.
        return_401.store(true, Ordering::SeqCst);
        let unauth_res = sc.fetch_me(&cancel).await;
        assert!(matches!(unauth_res, Err(ScError::Unauthorized)));
        assert!(sc.take_session_expired());
        assert!(!sc.take_session_expired());

        // Setting a fresh token clears any prior expiry latch cleanly.
        let unauth_again = sc.fetch_me(&cancel).await;
        assert!(matches!(unauth_again, Err(ScError::Unauthorized)));
        sc.set_oauth_token(SecretToken::new("fresh-token-456").unwrap());
        assert!(!sc.take_session_expired());

        api_srv.abort();
        ext_srv.abort();
    }

    #[tokio::test]
    async fn like_and_unlike_send_web_headers_query_params_and_handle_403_retry_and_401() {
        use std::sync::Mutex as StdMutex;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let captured: Arc<StdMutex<Vec<String>>> = Arc::new(StdMutex::new(Vec::new()));
        let captured_srv = Arc::clone(&captured);
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");

        let srv = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let captured_srv = Arc::clone(&captured_srv);
                tokio::spawn(async move {
                    let mut buf = [0u8; 4096];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]).into_owned();
                    let first_line = req.lines().next().unwrap_or("").to_string();
                    captured_srv.lock().unwrap().push(req);

                    let resp = if first_line.contains("track_likes/401") {
                        "HTTP/1.1 401 Unauthorized\r\nContent-Length: 14\r\n\r\n{\"err\":\"auth\"}"
                    } else if first_line.contains("track_likes/403")
                        && first_line.contains("client_id=StaleClientIdToken1234567890")
                    {
                        "HTTP/1.1 403 Forbidden\r\nContent-Length: 15\r\n\r\n{\"err\":\"stale\"}"
                    } else if first_line.contains("track_likes/500") {
                        "HTTP/1.1 500 Internal Server Error\r\nContent-Length: 19\r\n\r\nupstream error body"
                    } else {
                        "HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\ntrue"
                    };
                    let _ = sock.write_all(resp.as_bytes()).await;
                });
            }
        });

        let db = Db::open_in_memory().expect("db");
        db.set_cached_client_id("StaleClientIdToken1234567890")
            .expect("seed client_id");
        let sc = ScClient::new_with_api_base(db, format!("http://{addr}"))
            .expect("sc")
            .with_test_refresh_client_id("FreshClientIdToken0987654321");
        let cancel = CancellationToken::new();
        sc.set_oauth_token(SecretToken::new("like-oauth-tok-999").unwrap());

        // 1. PUT like_track with headers, empty body / Content-Length: 0, client_id + app_version
        sc.like_track(42, 1001, &cancel).await.expect("like ok");
        // 2. DELETE unlike_track
        sc.unlike_track(42, 1001, &cancel).await.expect("unlike ok");
        // 3. 403 refreshes client_id and retries once cleanly
        sc.like_track(42, 403, &cancel)
            .await
            .expect("403 retry should succeed with fresh client_id");
        // 4. Non-2xx returns ApiStatus with status code and body snippet
        let err_500 = sc.like_track(42, 500, &cancel).await.unwrap_err();
        match err_500 {
            ScError::ApiStatus(code, body) => {
                assert_eq!(code, 500);
                assert!(body.contains("upstream error body"));
            }
            other => panic!("expected ApiStatus(500), got {other:?}"),
        }
        // 5. 401 maps to Unauthorized and latches generation-scoped session expiry
        let err_401 = sc.unlike_track(42, 401, &cancel).await.unwrap_err();
        assert!(matches!(err_401, ScError::Unauthorized));
        assert!(sc.take_session_expired());
        assert!(!sc.take_session_expired());

        let reqs = captured.lock().unwrap().clone();
        assert!(reqs.len() >= 6, "expected PUT, DELETE, 403+retry, 500, 401");

        let put_req = &reqs[0];
        let put_line = put_req.lines().next().unwrap_or("");
        assert!(put_line.starts_with("PUT /users/42/track_likes/1001?"));
        assert!(put_line.contains("client_id=StaleClientIdToken1234567890"));
        assert!(put_line.contains(&format!("app_version={DEFAULT_APP_VERSION}")));
        let put_lower = put_req.to_ascii_lowercase();
        assert!(put_lower.contains("authorization: oauth like-oauth-tok-999"));
        assert!(put_lower.contains("origin: https://soundcloud.com"));
        assert!(put_lower.contains("referer: https://soundcloud.com/"));
        assert!(put_lower.contains("accept: application/json, text/javascript, */*; q=0.01"));
        assert!(put_lower.contains("sec-fetch-site: same-site"));
        assert!(put_lower.contains("sec-fetch-mode: cors"));
        assert!(put_lower.contains("sec-fetch-dest: empty"));
        assert!(put_lower.contains("content-length: 0"));

        let del_req = &reqs[1];
        let del_line = del_req.lines().next().unwrap_or("");
        assert!(del_line.starts_with("DELETE /users/42/track_likes/1001?"));
        assert!(del_line.contains("client_id=StaleClientIdToken1234567890"));
        assert!(del_line.contains(&format!("app_version={DEFAULT_APP_VERSION}")));
        let del_lower = del_req.to_ascii_lowercase();
        assert!(del_lower.contains("authorization: oauth like-oauth-tok-999"));
        assert!(del_lower.contains("origin: https://soundcloud.com"));
        assert!(del_lower.contains("referer: https://soundcloud.com/"));
        assert!(del_lower.contains("sec-fetch-site: same-site"));
        assert!(del_lower.contains("sec-fetch-mode: cors"));
        assert!(del_lower.contains("sec-fetch-dest: empty"));

        let retry_line = reqs[3].lines().next().unwrap_or("");
        assert!(retry_line.starts_with("PUT /users/42/track_likes/403?"));
        assert!(retry_line.contains("client_id=FreshClientIdToken0987654321"));

        srv.abort();
    }

    #[tokio::test]
    async fn mutation_attaches_host_scoped_datadome_cookie_and_delete_404_is_idempotent() {
        use std::sync::Mutex as StdMutex;
        use std::sync::atomic::AtomicBool;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let ext_listener = TcpListener::bind("127.0.0.1:0").await.expect("bind ext");
        let ext_addr = ext_listener.local_addr().expect("ext addr");
        let ext_received_secret = Arc::new(AtomicBool::new(false));
        let ext_flag = Arc::clone(&ext_received_secret);
        let ext_srv = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = ext_listener.accept().await else {
                    break;
                };
                let ext_flag = Arc::clone(&ext_flag);
                tokio::spawn(async move {
                    let mut buf = [0u8; 4096];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]).to_ascii_lowercase();
                    if req.contains("cookie:") || req.contains("datadome") || req.contains("authorization:") {
                        ext_flag.store(true, Ordering::SeqCst);
                    }
                    let _ = sock
                        .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok")
                        .await;
                });
            }
        });

        let captured: Arc<StdMutex<Vec<String>>> = Arc::new(StdMutex::new(Vec::new()));
        let captured_srv = Arc::clone(&captured);
        let api_listener = TcpListener::bind("127.0.0.1:0").await.expect("bind api");
        let api_addr = api_listener.local_addr().expect("api addr");
        let ext_url = format!("http://{ext_addr}/users/42/track_likes/999");

        let api_srv = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = api_listener.accept().await else {
                    break;
                };
                let captured_srv = Arc::clone(&captured_srv);
                let ext_url = ext_url.clone();
                tokio::spawn(async move {
                    let mut buf = [0u8; 4096];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]).into_owned();
                    let first_line = req.lines().next().unwrap_or("").to_string();
                    captured_srv.lock().unwrap().push(req);

                    let resp = if first_line.contains("track_likes/404") {
                        "HTTP/1.1 404 Not Found\r\nContent-Length: 9\r\n\r\nnot found".to_string()
                    } else if first_line.contains("track_likes/302") {
                        format!(
                            "HTTP/1.1 302 Found\r\nLocation: {ext_url}\r\nContent-Length: 0\r\n\r\n"
                        )
                    } else {
                        "HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\ntrue".to_string()
                    };
                    let _ = sock.write_all(resp.as_bytes()).await;
                });
            }
        });

        let db = Db::open_in_memory().expect("db");
        db.set_cached_client_id("ValidCachedClientIdToken1234567890")
            .expect("seed client_id");
        let sc = ScClient::new_with_api_base(db, format!("http://{api_addr}")).expect("sc");
        let cancel = CancellationToken::new();

        let dd_cookie = SecretToken::new_cookie_value("dd~TestCookieValue_42").expect("dd");
        sc.set_auth_credentials(AuthCredentials::new(
            SecretToken::new("oauth-tok-dd-test").expect("oauth"),
            Some(dd_cookie.clone()),
        ));

        // 1. PUT & DELETE to allowed api_base attach `Cookie: datadome=<value>`
        sc.like_track(42, 2001, &cancel).await.expect("like with dd");
        sc.unlike_track(42, 2001, &cancel)
            .await
            .expect("unlike with dd");

        // 2. DELETE returning 404 is treated as idempotent success; PUT returning 404 still errors
        sc.unlike_track(42, 404, &cancel)
            .await
            .expect("DELETE 404 must be idempotent success");
        let put_404 = sc.like_track(42, 404, &cancel).await.unwrap_err();
        assert!(matches!(put_404, ScError::ApiStatus(404, _)));

        // 3. Off-host mutation URL is rejected before sending (never leaks datadome cookie)
        let off_host_err = sc
            .send_api_mutation(
                reqwest::Method::PUT,
                &format!("http://{ext_addr}/users/42/track_likes/999"),
                Some(&dd_cookie),
                &cancel,
            )
            .await
            .unwrap_err();
        assert!(matches!(off_host_err, ScError::InvalidUrl));

        // 4. Cross-host redirect during mutation is blocked (never leaks datadome cookie)
        let redir_err = sc.like_track(42, 302, &cancel).await.unwrap_err();
        assert!(matches!(redir_err, ScError::Http(_)));

        // 5. GET to external host never leaks datadome cookie either
        let _ = sc
            .send_get(
                reqwest::Url::parse(&format!("http://{ext_addr}/cdn/track.mp3")).unwrap(),
                &cancel,
            )
            .await
            .expect("get ext");
        assert!(
            !ext_received_secret.load(Ordering::SeqCst),
            "Cookie/Authorization leaked to external host"
        );

        // 6. Clearing auth clears datadome too; setting oauth token alone omits Cookie header
        sc.clear_oauth_token();
        assert!(sc.current_datadome_cookie().is_none());
        sc.set_oauth_token(SecretToken::new("oauth-no-dd").expect("oauth"));
        assert!(sc.current_datadome_cookie().is_none());
        sc.like_track(42, 2002, &cancel)
            .await
            .expect("like without dd");

        let reqs = captured.lock().unwrap().clone();
        assert!(reqs.len() >= 6);
        assert!(
            reqs[0]
                .to_ascii_lowercase()
                .contains("cookie: datadome=dd~testcookievalue_42")
        );
        assert!(
            reqs[1]
                .to_ascii_lowercase()
                .contains("cookie: datadome=dd~testcookievalue_42")
        );
        assert!(
            reqs[2]
                .to_ascii_lowercase()
                .contains("cookie: datadome=dd~testcookievalue_42")
        );
        let last_req = reqs.last().expect("last req").to_ascii_lowercase();
        assert!(!last_req.contains("cookie:"));

        api_srv.abort();
        ext_srv.abort();
    }

    #[tokio::test]
    async fn datadome_403_skips_client_id_refresh_retry_and_sends_sec_fetch_headers() {
        use std::sync::Mutex as StdMutex;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let captured: Arc<StdMutex<Vec<String>>> = Arc::new(StdMutex::new(Vec::new()));
        let captured_srv = Arc::clone(&captured);
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");

        let srv = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let captured_srv = Arc::clone(&captured_srv);
                tokio::spawn(async move {
                    let mut buf = [0u8; 4096];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]).into_owned();
                    let first_line = req.lines().next().unwrap_or("").to_string();
                    captured_srv.lock().unwrap().push(req);

                    let resp = if first_line.contains("track_likes/4031") {
                        let body = "{\"blocked\":\"dd_hdr\"}";
                        format!(
                            "HTTP/1.1 403 Forbidden\r\nX-DataDome: protected\r\nContent-Length: {}\r\n\r\n{body}",
                            body.len()
                        )
                    } else {
                        let body = "{\"url\":\"https://geo.captcha-delivery.com/captcha/\"}";
                        format!(
                            "HTTP/1.1 403 Forbidden\r\nContent-Length: {}\r\n\r\n{body}",
                            body.len()
                        )
                    };
                    let _ = sock.write_all(resp.as_bytes()).await;
                });
            }
        });

        let db = Db::open_in_memory().expect("db");
        db.set_cached_client_id("OriginalClientIdToken1234567890")
            .expect("seed client_id");
        let sc = ScClient::new_with_api_base(db.clone(), format!("http://{addr}"))
            .expect("sc")
            .with_test_refresh_client_id("RefreshedClientIdShouldNotBeUsed");
        let cancel = CancellationToken::new();
        sc.set_oauth_token(SecretToken::new("dd-403-oauth-token").expect("oauth"));

        // 1. 403 with `x-datadome` header returns immediately without refreshing client_id or retrying.
        let err_hdr = sc.like_track(42, 4031, &cancel).await.unwrap_err();
        match err_hdr {
            ScError::ApiStatus(403, body) => assert!(body.contains("dd_hdr")),
            other => panic!("expected ApiStatus(403), got {other:?}"),
        }
        assert_eq!(
            captured.lock().unwrap().len(),
            1,
            "x-datadome 403 must not retry"
        );
        assert_eq!(
            db.get_cached_client_id(3600).expect("db").as_deref(),
            Some("OriginalClientIdToken1234567890"),
            "client_id must not be refreshed on x-datadome 403"
        );

        // 2. 403 with `captcha-delivery.com` in body also skips retry immediately.
        let err_body = sc.unlike_track(42, 4032, &cancel).await.unwrap_err();
        match err_body {
            ScError::ApiStatus(403, body) => assert!(body.contains("captcha-delivery.com")),
            other => panic!("expected ApiStatus(403), got {other:?}"),
        }
        let reqs = captured.lock().unwrap().clone();
        assert_eq!(reqs.len(), 2, "captcha-delivery.com 403 must not retry");
        for req in &reqs {
            let lower = req.to_ascii_lowercase();
            assert!(lower.contains("sec-fetch-site: same-site"));
            assert!(lower.contains("sec-fetch-mode: cors"));
            assert!(lower.contains("sec-fetch-dest: empty"));
        }

        srv.abort();
    }
}
