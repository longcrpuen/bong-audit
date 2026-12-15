use crate::models::{HlsSegment, StreamProtocol, Transcoding};

/// Parsed HLS media playlist including an optional `#EXT-X-MAP` initialization segment URL
/// (required by fragmented MP4 / ISOBMFF HLS streams).
#[derive(Debug, Clone, PartialEq)]
pub struct HlsPlaylist {
    pub init_map_url: Option<String>,
    pub segments: Vec<HlsSegment>,
}

/// Returns `true` if the transcoding is HE-AAC (implicit SBR that Symphonia 0.6.1 strips).
pub fn is_he_aac_candidate(mime_type: &str, preset: Option<&str>) -> bool {
    let mime = mime_type.to_ascii_lowercase();
    let preset_he = preset.is_some_and(|p| {
        let low = p.to_ascii_lowercase();
        low.contains("he_aac") || low.contains("heaac")
    });
    preset_he || mime.contains("mp4a.40.5") || mime.contains("mp4a.40.29")
}

/// Returns `true` if the transcoding uses an encrypted/DRM protocol or preset.
pub fn is_encrypted_transcoding(t: &Transcoding) -> bool {
    t.preset
        .as_deref()
        .is_some_and(|p| p.to_ascii_lowercase().contains("encrypted"))
        || t.url.to_ascii_lowercase().contains("/encrypted")
}

/// Returns `true` if the transcoding is an Ogg/Opus stream (e.g. `opus_0_0`, `audio/ogg; codecs="opus"`).
/// Fragmented MP4 Opus (`audio/mp4; codecs="opus"`) is intentionally excluded because it uses the
/// ISO/MP4 container rather than Ogg/Opus.
pub fn is_ogg_opus_transcoding(t: &Transcoding) -> bool {
    if is_encrypted_transcoding(t) {
        return false;
    }
    let mime = t.mime_type.to_ascii_lowercase();
    let is_mpegurl = mime.contains("mpegurl") || mime.contains("m3u8");
    if is_mpegurl || mime.contains("mp4") {
        return false;
    }
    let preset_opus = t
        .preset
        .as_deref()
        .is_some_and(|p| p.to_ascii_lowercase().starts_with("opus"));
    preset_opus || mime.contains("opus")
}

/// Formats a concise single-line summary of all transcodings returned for a track.
pub fn summarize_transcodings(transcodings: &[Transcoding]) -> String {
    if transcodings.is_empty() {
        return "none".to_string();
    }
    transcodings
        .iter()
        .map(|t| {
            let preset = t.preset.as_deref().unwrap_or("none");
            let quality = if t.quality.is_empty() {
                "none"
            } else {
                t.quality.as_str()
            };
            format!(
                "preset={preset} quality={quality} protocol={:?} snipped={}",
                t.protocol, t.snipped
            )
        })
        .collect::<Vec<_>>()
        .join("; ")
}

fn aac_preset_bitrate_kbps(preset: &str) -> Option<u32> {
    let low = preset.to_ascii_lowercase();
    let rest = low.strip_prefix("aac_")?;
    let digits_len = rest.bytes().take_while(u8::is_ascii_digit).count();
    if digits_len == 0 {
        return None;
    }
    rest[..digits_len].parse::<u32>().ok()
}

/// Rank transcodings by real audio fidelity for SoundCloud playback, filtering out Ogg/Opus when
/// the current build's Symphonia configuration lacks Opus/Ogg support.
///
/// Full streams (`!snipped`) always precede snipped previews, and encrypted streams are last.
/// Fidelity order:
/// 0. `aac_256k` (or `hq` quality AAC-LC, non-snipped)
/// 1. `aac_160k`
/// 2. `mp3` 128k (`mp3_1_0`, `mp3_0_0`, `audio/mpeg`; `progressive` before `hls`)
/// 3. `opus_0_0` (Ogg/Opus, only if Symphonia supports Opus/Ogg in this build)
/// 4. `aac_96k`
/// 5. Lower/unknown bitrate AAC-LC presets
/// 6. fMP4 Opus
/// 7. `abr_sq` / `audio/mpegurl` adaptive playlists
/// 8. HE-AAC (`mp4a.40.5` / `mp4a.40.29`) — last-resort only
/// 9. Other unknown formats
/// 10. Encrypted formats
pub fn rank_transcodings(transcodings: &[Transcoding]) -> Vec<&Transcoding> {
    rank_transcodings_with_opus(transcodings, crate::audio::decoder::supports_ogg_opus())
}

/// Ranks transcodings with explicit `opus_supported` capability, filtering out Ogg/Opus
/// candidates when `opus_supported` is `false`.
pub fn rank_transcodings_with_opus(
    transcodings: &[Transcoding],
    opus_supported: bool,
) -> Vec<&Transcoding> {
    let mut ranked: Vec<&Transcoding> = transcodings
        .iter()
        .filter(|t| opus_supported || !is_ogg_opus_transcoding(t))
        .collect();
    ranked.sort_by_key(|t| transcoding_rank(t));
    ranked
}

fn transcoding_rank(t: &Transcoding) -> (u8, u8, u8, u8) {
    let snipped_rank = u8::from(t.snipped);
    let mime = t.mime_type.to_ascii_lowercase();
    let is_mpegurl = mime.contains("mpegurl") || mime.contains("m3u8");
    let is_mpeg = !is_mpegurl && (mime.contains("mpeg") || mime.contains("mp3"));
    let preset_lower = t.preset.as_deref().map(str::to_ascii_lowercase);
    let is_abr = preset_lower.as_deref().is_some_and(|p| p.starts_with("abr"));
    let is_aac_lc = !is_mpegurl
        && !is_abr
        && (mime.contains("mp4a")
            || mime.contains("aac")
            || mime.contains("mp4")
            || preset_lower.as_deref().is_some_and(|p| p.starts_with("aac")))
        && !mime.contains("opus")
        && !is_he_aac_candidate(&t.mime_type, t.preset.as_deref());

    let format_rank = if is_encrypted_transcoding(t) {
        10
    } else if is_he_aac_candidate(&t.mime_type, t.preset.as_deref()) {
        8
    } else if is_abr || is_mpegurl {
        7
    } else if is_ogg_opus_transcoding(t) {
        3
    } else if is_mpeg || preset_lower.as_deref().is_some_and(|p| p.starts_with("mp3")) {
        2
    } else if mime.contains("opus") {
        6
    } else if is_aac_lc {
        match preset_lower.as_deref().and_then(aac_preset_bitrate_kbps) {
            Some(kbps) if kbps >= 256 => 0,
            Some(kbps) if kbps >= 160 => 1,
            Some(kbps) if kbps >= 96 => 4,
            Some(_) => 5,
            None if t.quality.eq_ignore_ascii_case("hq") => 0,
            None => 5,
        }
    } else {
        9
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

    fn mk(
        protocol: StreamProtocol,
        mime_type: &str,
        quality: &str,
        preset: Option<&str>,
        snipped: bool,
    ) -> Transcoding {
        Transcoding {
            url: format!("https://api-v2.soundcloud.com/media/{mime_type}/{quality}/{snipped}"),
            protocol,
            mime_type: mime_type.to_string(),
            quality: quality.to_string(),
            preset: preset.map(str::to_string),
            snipped,
        }
    }

    #[test]
    fn ranks_fidelity_preset_order_aac256_aac160_mp3_opus_aac96_heaac_and_snipped_last() {
        let snipped_aac_256 = mk(
            StreamProtocol::Hls,
            r#"audio/mp4; codecs="mp4a.40.2""#,
            "hq",
            Some("aac_256k"),
            true,
        );
        let he_aac = mk(
            StreamProtocol::Hls,
            r#"audio/mp4; codecs="mp4a.40.5""#,
            "hq",
            Some("aac_96k"),
            false,
        );
        let aac_64 = mk(
            StreamProtocol::Progressive,
            r#"audio/mp4; codecs="mp4a.40.2""#,
            "sq",
            Some("aac_64k"),
            false,
        );
        let aac_96_prog = mk(
            StreamProtocol::Progressive,
            r#"audio/mp4; codecs="mp4a.40.2""#,
            "sq",
            Some("aac_96k"),
            false,
        );
        let aac_96_hls = mk(
            StreamProtocol::Hls,
            r#"audio/mp4; codecs="mp4a.40.2""#,
            "sq",
            Some("aac_96k"),
            false,
        );
        let opus_0_0 = mk(
            StreamProtocol::Hls,
            r#"audio/ogg; codecs="opus""#,
            "sq",
            Some("opus_0_0"),
            false,
        );
        let hls_mp3_1_0 = mk(StreamProtocol::Hls, "audio/mpeg", "sq", Some("mp3_1_0"), false);
        let prog_mp3_1_0 = mk(
            StreamProtocol::Progressive,
            "audio/mpeg",
            "sq",
            Some("mp3_1_0"),
            false,
        );
        let aac_160_hq_label = mk(
            StreamProtocol::Progressive,
            r#"audio/mp4; codecs="mp4a.40.2""#,
            "hq",
            Some("aac_160k"),
            false,
        );
        let aac_256 = mk(
            StreamProtocol::Hls,
            r#"audio/mp4; codecs="mp4a.40.2""#,
            "sq",
            Some("aac_256k"),
            false,
        );

        let input = vec![
            snipped_aac_256.clone(),
            he_aac.clone(),
            aac_64.clone(),
            aac_96_hls.clone(),
            aac_96_prog.clone(),
            opus_0_0.clone(),
            hls_mp3_1_0.clone(),
            prog_mp3_1_0.clone(),
            aac_160_hq_label.clone(),
            aac_256.clone(),
        ];

        let ranked: Vec<Transcoding> = rank_transcodings_with_opus(&input, true)
            .into_iter()
            .cloned()
            .collect();
        assert_eq!(
            ranked,
            vec![
                aac_256,
                aac_160_hq_label,
                prog_mp3_1_0,
                hls_mp3_1_0.clone(),
                opus_0_0,
                aac_96_prog.clone(),
                aac_96_hls,
                aac_64,
                he_aac,
                snipped_aac_256,
            ]
        );

        // When Opus/Ogg is unsupported, opus_0_0 is filtered out cleanly before probing.
        let filtered_without_opus: Vec<Transcoding> =
            rank_transcodings_with_opus(&input, false)
                .into_iter()
                .cloned()
                .collect();
        assert!(
            filtered_without_opus
                .iter()
                .all(|t| t.preset.as_deref() != Some("opus_0_0"))
        );
        assert_eq!(filtered_without_opus[3], hls_mp3_1_0);
        assert_eq!(filtered_without_opus[4], aac_96_prog);
    }

    #[test]
    fn summarizes_transcodings_with_preset_quality_protocol_and_snipped() {
        let items = vec![
            mk(
                StreamProtocol::Hls,
                r#"audio/mp4; codecs="mp4a.40.2""#,
                "hq",
                Some("aac_256k"),
                true,
            ),
            mk(StreamProtocol::Progressive, "audio/mpeg", "sq", None, false),
        ];
        let summary = summarize_transcodings(&items);
        assert_eq!(
            summary,
            "preset=aac_256k quality=hq protocol=Hls snipped=true; preset=none quality=sq protocol=Progressive snipped=false"
        );
    }

    #[test]
    fn deprioritizes_fmp4_opus_and_he_aac_below_ogg_opus_mp3_and_aac_lc() {
        let fmp4_opus = mk(StreamProtocol::Hls, r#"audio/mp4; codecs="opus""#, "sq", None, false);
        let he_aac = mk(StreamProtocol::Hls, r#"audio/mp4; codecs="mp4a.40.5""#, "hq", None, false);
        let aac_lc = mk(StreamProtocol::Hls, r#"audio/mp4; codecs="mp4a.40.2""#, "sq", None, false);
        let prog_mp3 = mk(StreamProtocol::Progressive, "audio/mpeg", "sq", None, false);
        let ogg_opus = mk(StreamProtocol::Hls, r#"audio/ogg; codecs="opus""#, "sq", None, false);

        let input = vec![
            fmp4_opus.clone(),
            he_aac.clone(),
            aac_lc.clone(),
            prog_mp3.clone(),
            ogg_opus.clone(),
        ];

        let ranked: Vec<Transcoding> = rank_transcodings(&input).into_iter().cloned().collect();
        assert_eq!(ranked[0], prog_mp3);
        assert_eq!(ranked[1], ogg_opus);
        assert_eq!(ranked[2], aac_lc);
        assert_eq!(ranked[3], fmp4_opus);
        assert_eq!(ranked[4], he_aac);
    }

    #[test]
    fn ranks_aac_160k_and_audio_mp4_strictly_ahead_of_abr_sq_and_none_mpegurl() {
        let abr_sq = mk(
            StreamProtocol::Hls,
            "audio/mpegurl",
            "sq",
            Some("abr_sq"),
            false,
        );
        let none_preset_mpegurl = mk(StreamProtocol::Hls, "audio/mpegurl", "sq", None, false);
        let literal_none_mpegurl = mk(
            StreamProtocol::Hls,
            "audio/mpegurl",
            "hq",
            Some("none"),
            false,
        );
        let plain_mp4 = mk(
            StreamProtocol::Hls,
            r#"audio/mp4; codecs="mp4a.40.2""#,
            "sq",
            None,
            false,
        );
        let aac_160 = mk(
            StreamProtocol::Hls,
            r#"audio/mp4; codecs="mp4a.40.2""#,
            "sq",
            Some("aac_160k"),
            false,
        );

        let input = vec![
            abr_sq.clone(),
            none_preset_mpegurl.clone(),
            literal_none_mpegurl.clone(),
            plain_mp4.clone(),
            aac_160.clone(),
        ];

        let ranked: Vec<Transcoding> = rank_transcodings(&input).into_iter().cloned().collect();
        assert_eq!(ranked[0], aac_160);
        assert_eq!(ranked[1], plain_mp4);
        assert!(ranked[2..].contains(&abr_sq));
        assert!(ranked[2..].contains(&none_preset_mpegurl));
        assert!(ranked[2..].contains(&literal_none_mpegurl));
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
