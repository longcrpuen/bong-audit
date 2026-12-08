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
    pub snipped: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Track {
    pub id: u64,
    pub title: String,
    pub artist: String,
    pub duration_ms: u64,
    pub artwork_url: Option<String>,
    pub permalink_url: String,
    pub transcodings: Vec<Transcoding>,
}

#[derive(Debug, Clone)]
pub enum ResolvedResource {
    Track(Track),
    Playlist {
        id: u64,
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
pub struct PlaylistSummary {
    pub id: i64,
    pub name: String,
    pub track_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayHistoryEntry {
    pub id: i64,
    pub track_id: u64,
    pub title: String,
    pub artist: String,
    pub duration_ms: u64,
    pub permalink_url: String,
    pub played_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamInfo {
    pub url: String,
    pub protocol: StreamProtocol,
    pub mime_type: String,
    pub is_preview: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HlsSegment {
    pub url: String,
    pub duration_secs: f64,
    pub start_secs: f64,
}
