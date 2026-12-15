use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StreamProtocol {
    Progressive,
    Hls,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Transcoding {
    pub url: String,
    pub protocol: StreamProtocol,
    pub mime_type: String,
    pub quality: String,
    #[serde(default)]
    pub preset: Option<String>,
    pub snipped: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Track {
    pub id: u64,
    pub title: String,
    pub artist: String,
    pub duration_ms: u64,
    pub artwork_url: Option<String>,
    #[serde(default)]
    pub waveform_url: Option<String>,
    pub permalink_url: String,
    pub transcodings: Vec<Transcoding>,
}

#[derive(Debug, Clone)]
pub enum ResolvedResource {
    Track(Track),
    Playlist {
        id: u64,
        system_urn: Option<String>,
        title: String,
        creator: String,
        tracks: Vec<Track>,
    },
    User {
        id: u64,
        username: String,
        tracks: Vec<Track>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalPlaylistSummary {
    pub id: i64,
    pub name: String,
    pub track_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtistSummary {
    pub id: u64,
    pub username: String,
    pub avatar_url: Option<String>,
    pub permalink_url: String,
    pub followers_count: u64,
    pub track_count: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountProfile {
    pub id: u64,
    pub username: String,
    pub full_name: Option<String>,
    pub permalink: String,
    pub permalink_url: String,
    pub avatar_url: Option<String>,
    pub followers_count: u64,
    pub followings_count: u64,
    pub track_count: u64,
    pub playlist_count: u64,
}

impl AccountProfile {
    pub fn display_name(&self) -> &str {
        let user = self.username.trim();
        if !user.is_empty() {
            return user;
        }
        if let Some(full) = self.full_name.as_deref().map(str::trim) {
            if !full.is_empty() {
                return full;
            }
        }
        self.permalink.trim()
    }

    pub fn to_artist_summary(&self) -> ArtistSummary {
        ArtistSummary {
            id: self.id,
            username: self.display_name().to_string(),
            avatar_url: self.avatar_url.clone(),
            permalink_url: self.permalink_url.clone(),
            followers_count: self.followers_count,
            track_count: self.track_count,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FeedEntryKind {
    Track(Track),
    Playlist(PlaylistSummary),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeedItem {
    pub kind: FeedEntryKind,
    pub is_repost: bool,
    pub reposted_by: Option<String>,
    pub created_at: String,
}

impl FeedItem {
    pub fn stable_key(&self) -> (u8, u64, bool) {
        match &self.kind {
            FeedEntryKind::Track(t) => (0, t.id, self.is_repost),
            FeedEntryKind::Playlist(p) => (1, p.id, self.is_repost),
        }
    }

    pub fn as_track(&self) -> Option<&Track> {
        match &self.kind {
            FeedEntryKind::Track(t) => Some(t),
            FeedEntryKind::Playlist(_) => None,
        }
    }

    pub fn as_playlist(&self) -> Option<&PlaylistSummary> {
        match &self.kind {
            FeedEntryKind::Playlist(p) => Some(p),
            FeedEntryKind::Track(_) => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaylistSummary {
    pub id: u64,
    #[serde(default)]
    pub system_urn: Option<String>,
    pub title: String,
    pub creator: String,
    pub artwork_url: Option<String>,
    pub permalink_url: String,
    pub track_count: u64,
    pub is_album: bool,
}

/// Maps a SoundCloud system-playlist URN string to a deterministic non-zero `u64`
/// with bit 63 set so URN playlists never collide with numeric SoundCloud IDs.
pub fn stable_urn_id(urn: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in urn.trim().as_bytes() {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash | (1_u64 << 63)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayHistoryEntry {
    pub id: i64,
    pub track_id: u64,
    pub title: String,
    pub artist: String,
    pub duration_ms: u64,
    pub permalink_url: String,
    pub artwork_url: Option<String>,
    pub waveform_url: Option<String>,
    pub transcodings: Vec<Transcoding>,
    pub played_at: i64,
}

impl PlayHistoryEntry {
    /// Converts this persisted history entry into a directly playable `Track`.
    pub fn to_track(&self) -> Track {
        Track {
            id: self.track_id,
            title: self.title.clone(),
            artist: self.artist.clone(),
            duration_ms: self.duration_ms,
            artwork_url: self.artwork_url.clone(),
            waveform_url: self.waveform_url.clone(),
            permalink_url: self.permalink_url.clone(),
            transcodings: self.transcodings.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamInfo {
    pub url: String,
    pub protocol: StreamProtocol,
    pub mime_type: String,
    pub preset: Option<String>,
    pub is_preview: bool,
}

/// Maximum Auto-Mix crossfade duration in milliseconds (`20s`).
pub const MAX_CROSSFADE_MS: u32 = 20_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CrossfadeStyle {
    #[default]
    #[serde(alias = "bass_swap")]
    AutoDj,
    Smooth,
    Linear,
}

impl CrossfadeStyle {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::AutoDj => "auto_dj",
            Self::Smooth => "smooth",
            Self::Linear => "linear",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "auto_dj" | "autodj" | "auto-dj" | "bass_swap" | "bassswap" | "bass-swap" => {
                Some(Self::AutoDj)
            }
            "smooth" => Some(Self::Smooth),
            "linear" => Some(Self::Linear),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RepeatMode {
    #[default]
    Off,
    All,
    One,
}

impl RepeatMode {
    pub fn next(self) -> Self {
        match self {
            Self::Off => Self::All,
            Self::All => Self::One,
            Self::One => Self::Off,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::All => "all",
            Self::One => "one",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "off" => Some(Self::Off),
            "all" => Some(Self::All),
            "one" => Some(Self::One),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UnifiedSearchResults {
    pub top_track: Option<Track>,
    pub tracks: Vec<Track>,
    pub artists: Vec<ArtistSummary>,
    pub playlists: Vec<PlaylistSummary>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExploreVibe {
    pub id: &'static str,
    pub label: &'static str,
    pub query: &'static str,
}

pub const EXPLORE_VIBES: &[ExploreVibe] = &[
    ExploreVibe {
        id: "remix_vinahouse",
        label: "Remix & Vinahouse",
        query: "vinahouse remix vietnam",
    },
    ExploreVibe {
        id: "rap_hiphop",
        label: "Rap & Hip-Hop",
        query: "rap viet hip hop",
    },
    ExploreVibe {
        id: "chill_lofi",
        label: "Chill & Lofi",
        query: "lofi chill viet",
    },
    ExploreVibe {
        id: "ballad_viet",
        label: "Ballad Việt",
        query: "nhac viet ballad acoustic",
    },
    ExploreVibe {
        id: "edm_house",
        label: "EDM & House",
        query: "edm house melodic",
    },
    ExploreVibe {
        id: "late_night",
        label: "Đêm khuya",
        query: "nhac buon dem khuya chill",
    },
];

impl ExploreVibe {
    pub fn presets() -> &'static [ExploreVibe] {
        EXPLORE_VIBES
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct HlsSegment {
    pub url: String,
    pub duration_secs: f64,
    pub start_secs: f64,
}

/// Paginated SoundCloud v2 collection page with an optional `next_href` cursor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PagedResult<T> {
    pub items: Vec<T>,
    pub next_href: Option<String>,
}

impl<T> Default for PagedResult<T> {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            next_href: None,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum ChartKind {
    #[default]
    Top,
    Trending,
}

impl ChartKind {
    pub fn as_api_str(self) -> &'static str {
        match self {
            Self::Top => "top",
            Self::Trending => "trending",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Top => "Bảng xếp hạng",
            Self::Trending => "Mới & Hot",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExploreGenre {
    pub id: &'static str,
    pub label: &'static str,
    pub api_genre: &'static str,
    pub fallback_query: &'static str,
}

pub const EXPLORE_GENRES: &[ExploreGenre] = &[
    ExploreGenre {
        id: "all-music",
        label: "Tất cả",
        api_genre: "soundcloud:genres:all-music",
        fallback_query: "top hits trending",
    },
    ExploreGenre {
        id: "electronic",
        label: "Electronic",
        api_genre: "soundcloud:genres:electronic",
        fallback_query: "electronic edm",
    },
    ExploreGenre {
        id: "house",
        label: "House",
        api_genre: "soundcloud:genres:house",
        fallback_query: "deep house melodic house",
    },
    ExploreGenre {
        id: "hiphoprap",
        label: "Hip-Hop & Rap",
        api_genre: "soundcloud:genres:hiphoprap",
        fallback_query: "hip hop rap",
    },
    ExploreGenre {
        id: "pop",
        label: "Pop",
        api_genre: "soundcloud:genres:pop",
        fallback_query: "pop hits",
    },
    ExploreGenre {
        id: "indie",
        label: "Indie",
        api_genre: "soundcloud:genres:indie",
        fallback_query: "indie alternative",
    },
    ExploreGenre {
        id: "ambient",
        label: "Lo-Fi / Ambient",
        api_genre: "soundcloud:genres:ambient",
        fallback_query: "lofi ambient chill",
    },
    ExploreGenre {
        id: "folksingersongwriter",
        label: "Acoustic / Folk",
        api_genre: "soundcloud:genres:folksingersongwriter",
        fallback_query: "acoustic folk ballad",
    },
    ExploreGenre {
        id: "rbsoul",
        label: "R&B & Soul",
        api_genre: "soundcloud:genres:rbsoul",
        fallback_query: "rnb soul",
    },
];

impl ExploreGenre {
    pub fn presets() -> &'static [ExploreGenre] {
        EXPLORE_GENRES
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MixedSelection {
    pub id: String,
    pub title: String,
    pub description: Option<String>,
    pub playlists: Vec<PlaylistSummary>,
}

/// Initial playlist payload before stub tracks (`Err(track_id)`) are batch-hydrated.
#[derive(Debug, Clone)]
pub struct PlaylistRawLoad {
    pub summary: PlaylistSummary,
    pub slots: Vec<Result<Track, u64>>,
    pub missing_ids: Vec<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtistProfile {
    pub summary: ArtistSummary,
    pub bio: Option<String>,
}

const SMALL_SNDCDN_VARIANTS: &[&str] = &[
    "-large",
    "-t120x120",
    "-small",
    "-badge",
    "-t50x50",
    "-t67x67",
    "-t200x200",
    "-tiny",
    "-mini",
];

fn split_sndcdn_artwork_parts(url: &str) -> Option<(&str, &str, &str, &str)> {
    let trimmed = url.trim();
    if trimmed.is_empty() || trimmed.contains("default_avatar") {
        return None;
    }
    let (scheme, after_scheme) = trimmed.split_once("://")?;
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return None;
    }
    let auth_end = after_scheme
        .find(['/', '?', '#'])
        .unwrap_or(after_scheme.len());
    let authority = &after_scheme[..auth_end];
    let host_port = authority
        .rsplit_once('@')
        .map_or(authority, |(_, right)| right);
    let host = if host_port.starts_with('[') {
        host_port
    } else {
        host_port.split_once(':').map_or(host_port, |(h, _)| h)
    };
    let is_sndcdn = host.eq_ignore_ascii_case("sndcdn.com")
        || (host.len() > ".sndcdn.com".len()
            && host.as_bytes()[host.len() - ".sndcdn.com".len()..]
                .eq_ignore_ascii_case(b".sndcdn.com"));
    if !is_sndcdn {
        return None;
    }

    let rest = &after_scheme[auth_end..];
    let q_idx = rest.find(['?', '#']).unwrap_or(rest.len());
    let path = &rest[..q_idx];
    let query_and_frag = &rest[q_idx..];
    let slash_idx = path.rfind('/')?;
    let filename = &path[slash_idx + 1..];
    let dot_idx = filename.rfind('.')?;
    let stem = &filename[..dot_idx];
    let ext = &filename[dot_idx..];
    if ext.len() <= 1 || !ext[1..].bytes().all(|b| b.is_ascii_alphanumeric()) {
        return None;
    }

    let prefix_len = scheme.len() + "://".len() + auth_end + slash_idx + 1;
    let before_stem = &trimmed[..prefix_len];
    Some((before_stem, stem, ext, query_and_frag))
}

/// Upgrades small SoundCloud CDN artwork/avatar variants (`-large.`, `-t50x50.`, `-badge.`,
/// `-small.`, `-t120x120.`, etc.) to `-t300x300.` while preserving `-t500x500.`, default avatars,
/// and non-`sndcdn.com` URLs untouched.
pub fn normalize_soundcloud_artwork_url(url: &str) -> String {
    let trimmed = url.trim();
    let Some((before_stem, stem, ext, suffix)) = split_sndcdn_artwork_parts(trimmed) else {
        return trimmed.to_string();
    };
    for variant in SMALL_SNDCDN_VARIANTS {
        if stem.len() >= variant.len()
            && stem.as_bytes()[stem.len() - variant.len()..].eq_ignore_ascii_case(variant.as_bytes())
        {
            let base = &stem[..stem.len() - variant.len()];
            return format!("{before_stem}{base}-t300x300{ext}{suffix}");
        }
    }
    trimmed.to_string()
}

/// Normalizes an optional SoundCloud artwork/avatar URL, dropping empty/whitespace-only entries.
pub fn normalize_soundcloud_artwork_opt(raw: Option<String>) -> Option<String> {
    raw.and_then(|url| {
        let trimmed = url.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(normalize_soundcloud_artwork_url(trimmed))
        }
    })
}

/// Returns the `-large` fallback URL when a `-t300x300` SoundCloud CDN URL returns HTTP 404.
pub fn fallback_soundcloud_artwork_url(url: &str) -> Option<String> {
    let (before_stem, stem, ext, suffix) = split_sndcdn_artwork_parts(url)?;
    const TARGET: &str = "-t300x300";
    if stem.len() >= TARGET.len()
        && stem.as_bytes()[stem.len() - TARGET.len()..].eq_ignore_ascii_case(TARGET.as_bytes())
    {
        let base = &stem[..stem.len() - TARGET.len()];
        Some(format!("{before_stem}{base}-large{ext}{suffix}"))
    } else {
        None
    }
}

/// Persisted metadata for a locally downloaded offline track.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DownloadedTrack {
    pub track_id: u64,
    pub title: String,
    pub artist: String,
    pub artist_url: Option<String>,
    pub artwork_url: Option<String>,
    pub duration_ms: u64,
    pub audio_path: String,
    pub cover_path: Option<String>,
    pub preset: Option<String>,
    pub mime: Option<String>,
    pub file_bytes: u64,
    pub downloaded_at: i64,
    pub playlist_id: Option<String>,
}

impl DownloadedTrack {
    /// Returns the preferred artwork key/URL: remote URL if present, otherwise `file://<cover_path>`.
    pub fn effective_artwork_url(&self) -> Option<String> {
        self.artwork_url
            .clone()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| self.cover_path.as_ref().map(|p| format!("file://{p}")))
    }

    /// Converts this downloaded record into a `Track` playable local-first.
    pub fn to_track(&self) -> Track {
        Track {
            id: self.track_id,
            title: self.title.clone(),
            artist: self.artist.clone(),
            duration_ms: self.duration_ms,
            artwork_url: self.effective_artwork_url(),
            waveform_url: None,
            permalink_url: self.artist_url.clone().unwrap_or_default(),
            transcodings: Vec::new(),
        }
    }

    /// Short human-readable codec/format label derived from `preset`, `mime`, or `audio_path`.
    pub fn format_label(&self) -> &'static str {
        let preset = self.preset.as_deref().unwrap_or("").to_ascii_lowercase();
        let mime = self.mime.as_deref().unwrap_or("").to_ascii_lowercase();
        let ext = std::path::Path::new(&self.audio_path)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();

        if preset.contains("opus") || mime.contains("opus") {
            "OPUS"
        } else if preset.contains("aac")
            || mime.contains("mp4")
            || mime.contains("aac")
            || matches!(ext.as_str(), "m4a" | "aac")
        {
            "AAC"
        } else if preset.contains("mp3")
            || mime.contains("mpeg")
            || mime.contains("mp3")
            || ext == "mp3"
        {
            "MP3"
        } else if mime.contains("ogg") || ext == "ogg" {
            "OGG"
        } else if mime.contains("flac") || ext == "flac" {
            "FLAC"
        } else if mime.contains("wav") || ext == "wav" {
            "WAV"
        } else {
            "AUDIO"
        }
    }

    /// Compact badge text combining format and size (e.g. `"AAC · 4.2 MB"`).
    pub fn format_badge(&self) -> String {
        format!(
            "{} · {}",
            self.format_label(),
            format_bytes_human(self.file_bytes)
        )
    }
}

/// Formats a byte count into a compact human-readable storage label (`KB`, `MB`, `GB`).
pub fn format_bytes_human(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = 1024.0 * 1024.0;
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    if bytes == 0 {
        "0 MB".to_string()
    } else if (bytes as f64) < MIB {
        let kb = ((bytes as f64) / KIB).ceil().max(1.0) as u64;
        format!("{kb} KB")
    } else if (bytes as f64) < GIB {
        format!("{:.1} MB", bytes as f64 / MIB)
    } else {
        format!("{:.2} GB", bytes as f64 / GIB)
    }
}
