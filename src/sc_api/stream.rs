use crate::models::{HlsSegment, StreamProtocol, Transcoding};

/// Parsed HLS media playlist including an optional `#EXT-X-MAP` initialization segment URL
/// (required by fragmented MP4 / ISOBMFF HLS streams).
#[derive(Debug, Clone, PartialEq)]
pub struct HlsPlaylist {
    pub init_map_url: Option<String>,
    pub segments: Vec<HlsSegment>,
}

/// Rank transcodings from best to worst for anonymous SoundCloud playback.
///
/// Full streams (`!snipped`) always precede snipped previews.
/// Format preference:
/// 0. Ogg/Opus (`audio/ogg; codecs="opus"`)
/// 1. Progressive MP3 (`audio/mpeg` + `Progressive`)
/// 2. HLS MP3 (`audio/mpeg` + `Hls`)
/// 3. AAC-LC (`audio/mp4; codecs="mp4a.40.2"` / `audio/aac`)
/// 4. fMP4 Opus / HE-AAC (`audio/mp4; codecs="opus"` / `mp4a.40.5`)
/// 5. Other formats
///
/// Preferring `hq` over `sq` within the same format tier.
pub fn rank_transcodings(transcodings: &[Transcoding]) -> Vec<&Transcoding> {
    let mut ranked: Vec<&Transcoding> = transcodings.iter().collect();
    ranked.sort_by_key(|t| transcoding_rank(t));
    ranked
}

fn transcoding_rank(t: &Transcoding) -> (u8, u8, u8, u8) {
    let snipped_rank = u8::from(t.snipped);
    let mime = t.mime_type.to_ascii_lowercase();
    let is_mpeg = mime.contains("mpeg") || mime.contains("mp3");
    let is_he_aac = mime.contains("mp4a.40.5") || mime.contains("mp4a.40.29");

    let format_rank = if mime.contains("opus") && !mime.contains("mp4") {
        0
    } else if is_mpeg && t.protocol == StreamProtocol::Progressive {
        1
    } else if is_mpeg && t.protocol == StreamProtocol::Hls {
        2
    } else if (mime.contains("mp4a") || mime.contains("aac") || mime.contains("mp4"))
        && !mime.contains("opus")
        && !is_he_aac
    {
        3
    } else if mime.contains("opus") || mime.contains("mp4a") || mime.contains("aac") || mime.contains("mp4") {
        4
    } else {
        5
    };

    let quality_rank = match t.quality.to_ascii_lowercase().as_str() {
        "hq" => 0,
        "sq" => 1,
        _ => 2,
    };

    let protocol_rank = match t.protocol {
        StreamProtocol::Progressive => 0,
        StreamProtocol::Hls => 1,
    };

    (snipped_rank, format_rank, quality_rank, protocol_rank)
}

/// Parse an HLS `.m3u8` media playlist into an `HlsPlaylist` (including `#EXT-X-MAP` if present).
pub fn parse_m3u8_playlist(playlist_text: &str, base_url: &str) -> HlsPlaylist {
    let parsed_base = reqwest::Url::parse(base_url).ok();
    let mut init_map_url: Option<String> = None;
    let mut segments = Vec::new();
    let mut pending_duration: Option<f64> = None;
    let mut elapsed_secs = 0.0_f64;

    for raw_line in playlist_text.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }

        if let Some(rest) = line.strip_prefix("#EXT-X-MAP:") {
            if let Some(uri) = extract_m3u8_attribute(rest, "URI") {
                if !uri.is_empty() {
                    let mut resolved = resolve_segment_url(uri, base_url, parsed_base.as_ref());
                    resolved.shrink_to_fit();
                    init_map_url = Some(resolved);
                }
            }
            continue;
        }

        if let Some(rest) = line.strip_prefix("#EXTINF:") {
            let duration_str = rest.split(',').next().unwrap_or("").trim();
            let duration = duration_str
                .parse::<f64>()
                .ok()
                .filter(|d| d.is_finite() && *d >= 0.0)
                .unwrap_or(0.0);
            pending_duration = Some(duration);
            continue;
        }

        if line.starts_with('#') {
            continue;
        }

        let duration_secs = pending_duration.take().unwrap_or(0.0);
        let mut url = resolve_segment_url(line, base_url, parsed_base.as_ref());
        url.shrink_to_fit();
        segments.push(HlsSegment {
            url,
            duration_secs,
            start_secs: elapsed_secs,
        });
        elapsed_secs += duration_secs;
    }

    segments.shrink_to_fit();
    HlsPlaylist {
        init_map_url,
        segments,
    }
}

/// Parse an HLS `.m3u8` media playlist into ordered `HlsSegment` items with cumulative `start_secs`.
pub fn parse_m3u8(playlist_text: &str, base_url: &str) -> Vec<HlsSegment> {
    parse_m3u8_playlist(playlist_text, base_url).segments
}

fn extract_m3u8_attribute<'a>(attrs: &'a str, key: &str) -> Option<&'a str> {
    for part in attrs.split(',') {
        let trimmed = part.trim();
        if let Some((k, v)) = trimmed.split_once('=') {
            if k.trim().eq_ignore_ascii_case(key) {
                let v = v.trim();
                return Some(v.trim_matches('"').trim_matches('\''));
            }
        }
    }
    None
}

fn resolve_segment_url(uri: &str, base_url: &str, parsed_base: Option<&reqwest::Url>) -> String {
    if uri.starts_with("http://") || uri.starts_with("https://") {
        return uri.to_string();
    }
    if let Some(base) = parsed_base {
        if let Ok(joined) = base.join(uri) {
            return joined.to_string();
        }
    }
    let trimmed_base = base_url.rsplit_once('/').map(|(dir, _)| dir).unwrap_or(base_url);
    format!(
        "{}/{}",
        trimmed_base.trim_end_matches('/'),
        uri.trim_start_matches('/')
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk(protocol: StreamProtocol, mime_type: &str, quality: &str, snipped: bool) -> Transcoding {
        Transcoding {
            url: format!("https://api-v2.soundcloud.com/media/{mime_type}/{quality}/{snipped}"),
            protocol,
            mime_type: mime_type.to_string(),
            quality: quality.to_string(),
            snipped,
        }
    }

    #[test]
    fn ranks_opus_then_prog_mp3_then_hls_mp3_then_aac_and_snipped_last() {
        let snipped_opus = mk(StreamProtocol::Hls, r#"audio/ogg; codecs="opus""#, "sq", true);
        let aac_sq = mk(StreamProtocol::Hls, r#"audio/mp4; codecs="mp4a.40.2""#, "sq", false);
        let hls_mp3 = mk(StreamProtocol::Hls, "audio/mpeg", "sq", false);
        let prog_mp3 = mk(StreamProtocol::Progressive, "audio/mpeg", "sq", false);
        let opus_sq = mk(StreamProtocol::Hls, r#"audio/ogg; codecs="opus""#, "sq", false);
        let opus_hq = mk(StreamProtocol::Hls, r#"audio/ogg; codecs="opus""#, "hq", false);

        let input = vec![
            snipped_opus.clone(),
            aac_sq.clone(),
            hls_mp3.clone(),
            prog_mp3.clone(),
            opus_sq.clone(),
            opus_hq.clone(),
        ];

        let ranked = rank_transcodings(&input);
        let ranked_owned: Vec<Transcoding> = ranked.into_iter().cloned().collect();
        assert_eq!(
            ranked_owned,
            vec![opus_hq, opus_sq, prog_mp3, hls_mp3, aac_sq, snipped_opus]
        );
    }

    #[test]
    fn deprioritizes_fmp4_opus_and_he_aac_below_ogg_opus_mp3_and_aac_lc() {
        let fmp4_opus = mk(StreamProtocol::Hls, r#"audio/mp4; codecs="opus""#, "sq", false);
        let he_aac = mk(StreamProtocol::Hls, r#"audio/mp4; codecs="mp4a.40.5""#, "hq", false);
        let aac_lc = mk(StreamProtocol::Hls, r#"audio/mp4; codecs="mp4a.40.2""#, "sq", false);
        let prog_mp3 = mk(StreamProtocol::Progressive, "audio/mpeg", "sq", false);
        let ogg_opus = mk(StreamProtocol::Hls, r#"audio/ogg; codecs="opus""#, "sq", false);

        let input = vec![
            fmp4_opus.clone(),
            he_aac.clone(),
            aac_lc.clone(),
            prog_mp3.clone(),
            ogg_opus.clone(),
        ];

        let ranked: Vec<Transcoding> = rank_transcodings(&input).into_iter().cloned().collect();
        assert_eq!(ranked[0], ogg_opus);
        assert_eq!(ranked[1], prog_mp3);
        assert_eq!(ranked[2], aac_lc);
        assert!(ranked[3..].contains(&fmp4_opus));
        assert!(ranked[3..].contains(&he_aac));
    }

    #[test]
    fn parses_m3u8_ext_x_map_init_segment() {
        let playlist = "\
#EXTM3U
#EXT-X-VERSION:7
#EXT-X-MAP:URI=\"init/0.mp4\"
#EXTINF:4.0,
seg/1.m4s
";
        let parsed = parse_m3u8_playlist(playlist, "https://cf-hls-media.sndcdn.com/media/playlist.m3u8");
        assert_eq!(
            parsed.init_map_url.as_deref(),
            Some("https://cf-hls-media.sndcdn.com/media/init/0.mp4")
        );
        assert_eq!(parsed.segments.len(), 1);
        assert_eq!(parsed.segments[0].url, "https://cf-hls-media.sndcdn.com/media/seg/1.m4s");
    }

    #[test]
    fn parses_m3u8_with_absolute_urls_and_cumulative_timestamps() {
        let playlist = "\
#EXTM3U
#EXT-X-VERSION:3
#EXT-X-TARGETDURATION:10
#EXT-X-MEDIA-SEQUENCE:0
#EXTINF:9.984,
https://cf-hls-opus-media.sndcdn.com/media/0/10/seg0.ogg?Policy=abc
#EXTINF:10.0,
https://cf-hls-opus-media.sndcdn.com/media/10/20/seg1.ogg?Policy=abc
#EXTINF:4.5,title ignored
https://cf-hls-opus-media.sndcdn.com/media/20/25/seg2.ogg?Policy=abc
#EXT-X-ENDLIST
";
        let segs = parse_m3u8(playlist, "https://cf-hls-opus-media.sndcdn.com/playlist.m3u8");
        assert_eq!(segs.len(), 3);

        assert_eq!(
            segs[0].url,
            "https://cf-hls-opus-media.sndcdn.com/media/0/10/seg0.ogg?Policy=abc"
        );
        assert!((segs[0].duration_secs - 9.984).abs() < 1e-6);
        assert!((segs[0].start_secs - 0.0).abs() < 1e-6);

        assert_eq!(
            segs[1].url,
            "https://cf-hls-opus-media.sndcdn.com/media/10/20/seg1.ogg?Policy=abc"
        );
        assert!((segs[1].duration_secs - 10.0).abs() < 1e-6);
        assert!((segs[1].start_secs - 9.984).abs() < 1e-6);

        assert_eq!(
            segs[2].url,
            "https://cf-hls-opus-media.sndcdn.com/media/20/25/seg2.ogg?Policy=abc"
        );
        assert!((segs[2].duration_secs - 4.5).abs() < 1e-6);
        assert!((segs[2].start_secs - 19.984).abs() < 1e-6);
    }

    #[test]
    fn parses_m3u8_resolving_relative_and_root_relative_urls() {
        let playlist = "\
#EXTM3U\r
#EXTINF:5.0,\r
seg_000.ts\r
#EXTINF:5.25,\r
/alt/seg_001.ts?token=xyz\r
#EXT-X-ENDLIST\r
";
        let segs = parse_m3u8(
            playlist,
            "https://cf-hls-media.sndcdn.com/hls/123/456/playlist.m3u8?Expires=999",
        );
        assert_eq!(segs.len(), 2);
        assert_eq!(
            segs[0].url,
            "https://cf-hls-media.sndcdn.com/hls/123/456/seg_000.ts"
        );
        assert!((segs[0].start_secs - 0.0).abs() < 1e-6);

        assert_eq!(
            segs[1].url,
            "https://cf-hls-media.sndcdn.com/alt/seg_001.ts?token=xyz"
        );
        assert!((segs[1].duration_secs - 5.25).abs() < 1e-6);
        assert!((segs[1].start_secs - 5.0).abs() < 1e-6);
    }
}
