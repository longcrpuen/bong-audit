pub mod client_id;
pub mod stream;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use reqwest::StatusCode;
use serde::Deserialize;
use tokio::sync::{Mutex, RwLock};
use tokio_util::sync::CancellationToken;

use crate::db::{Db, DbError};
use crate::models::{HlsSegment, ResolvedResource, StreamInfo, StreamProtocol, Track, Transcoding};

pub const CLIENT_ID_TTL_SECS: i64 = 86_400;

const API_BASE: &str = "https://api-v2.soundcloud.com";
const SOUNDCLOUD_HOME_URL: &str = "https://soundcloud.com";
const MAX_ASSET_SCRIPTS_TO_SCAN: usize = 8;
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

#[derive(Debug, thiserror::Error)]
pub enum ScError {
    #[error("HTTP request failed: {0}")]
    Http(#[from] reqwest::Error),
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
    client_id: Arc<RwLock<Option<String>>>,
    refresh_lock: Arc<Mutex<()>>,
}

impl ScClient {
    pub fn new(db: Db) -> Result<Self, ScError> {
        let http = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .connect_timeout(Duration::from_secs(15))
            .pool_idle_timeout(Duration::from_secs(90))
            .pool_max_idle_per_host(4)
            .http2_keep_alive_interval(Duration::from_secs(20))
            .http2_keep_alive_while_idle(true)
            .tcp_keepalive(Duration::from_secs(30))
            .build()?;

        Ok(Self {
            http,
            db,
            client_id: Arc::new(RwLock::new(None)),
            refresh_lock: Arc::new(Mutex::new(())),
        })
    }

    pub fn http_client(&self) -> &reqwest::Client {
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
            res = self.http.get(url).send() => Ok(res?),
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
        let endpoint = format!("{API_BASE}/search/tracks");
        let resp: ApiTrackCollection = self
            .request_json_with_refresh(&endpoint, &[("q", query), ("limit", &limit_str)], cancel)
            .await?;

        Ok(resp
            .collection
            .into_iter()
            .filter_map(ApiTrack::into_track)
            .collect())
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

        let endpoint = format!("{API_BASE}/resolve");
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
                let tracks_endpoint = format!("{API_BASE}/users/{}/tracks", user.id);
                let collection: ApiTrackCollection = self
                    .request_json_with_refresh(&tracks_endpoint, &[("limit", "25")], cancel)
                    .await?;
                let tracks = collection
                    .collection
                    .into_iter()
                    .filter_map(ApiTrack::into_track)
                    .collect();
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
            let endpoint = format!("{API_BASE}/tracks");
            for chunk in stub_ids.chunks(50) {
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
                        hydrated_map.insert(track.id, track);
                    }
                }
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
    resp: reqwest::Response,
    cancel: &CancellationToken,
) -> Result<Vec<u8>, ScError> {
    if cancel.is_cancelled() {
        return Err(ScError::Cancelled);
    }
    tokio::select! {
        biased;
        _ = cancel.cancelled() => Err(ScError::Cancelled),
        res = resp.bytes() => Ok(res?.to_vec()),
    }
}

#[derive(Debug, Deserialize)]
struct ApiTrackCollection {
    #[serde(default)]
    collection: Vec<ApiTrack>,
}

#[derive(Debug, Deserialize)]
struct ApiUser {
    id: u64,
    #[serde(default)]
    username: Option<String>,
    #[serde(default)]
    avatar_url: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ApiPlaylist {
    id: u64,
    #[serde(default)]
    title: String,
    #[serde(default)]
    user: Option<ApiUser>,
    #[serde(default)]
    tracks: Vec<ApiTrack>,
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
    permalink_url: Option<String>,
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

        let transcodings = media
            .transcodings
            .into_iter()
            .filter_map(ApiTranscoding::into_transcoding)
            .collect();

        Some(Track {
            id: self.id,
            title,
            artist,
            duration_ms: self.duration.or(self.full_duration).unwrap_or(0),
            artwork_url: self.artwork_url.or(avatar_fallback),
            permalink_url: self.permalink_url.unwrap_or_default(),
            transcodings,
        })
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
}
