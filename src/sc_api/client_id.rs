use std::collections::HashSet;
use std::sync::OnceLock;

use regex::{Regex, RegexBuilder};

const SCRIPT_URL_PATTERN: &str = r#"https://a-v2\.sndcdn\.com/assets/[^\s"'<>\\]+?\.js"#;
const CLIENT_ID_ASSIGN_PATTERN: &str = r#"client_id["']?\s*[:=]\s*["']([A-Za-z0-9]{20,64})["']"#;
const CLIENT_ID_QUERY_PATTERN: &str = r#"client_id=([A-Za-z0-9]{20,64})"#;
const APP_VERSION_PATTERN: &str = r#"__sc_version\s*=\s*["']([0-9]{6,16})["']"#;

static SCRIPT_URL_RE: OnceLock<Option<Regex>> = OnceLock::new();
static CLIENT_ID_ASSIGN_RE: OnceLock<Option<Regex>> = OnceLock::new();
static CLIENT_ID_QUERY_RE: OnceLock<Option<Regex>> = OnceLock::new();
static APP_VERSION_RE: OnceLock<Option<Regex>> = OnceLock::new();

fn compile_cached<'a>(slot: &'a OnceLock<Option<Regex>>, pattern: &str) -> Option<&'a Regex> {
    slot.get_or_init(|| {
        RegexBuilder::new(pattern)
            .dfa_size_limit(256 * 1024)
            .size_limit(512 * 1024)
            .build()
            .ok()
    })
    .as_ref()
}

/// Extract SoundCloud webpack asset JS URLs (`https://a-v2.sndcdn.com/assets/...js`)
/// from HTML in appearance order, removing duplicates.
pub fn extract_script_urls(html: &str) -> Vec<String> {
    let Some(re) = compile_cached(&SCRIPT_URL_RE, SCRIPT_URL_PATTERN) else {
        return Vec::new();
    };

    let mut seen = HashSet::new();
    let mut urls = Vec::new();
    for m in re.find_iter(html) {
        let url = m.as_str();
        if seen.insert(url) {
            urls.push(url.to_string());
        }
    }
    urls
}

/// Extract SoundCloud's web `app_version` (`window.__sc_version="..."`) from HTML.
pub fn extract_app_version_from_html(html: &str) -> Option<String> {
    let re = compile_cached(&APP_VERSION_RE, APP_VERSION_PATTERN)?;
    re.captures(html)
        .and_then(|caps| caps.get(1))
        .map(|m| m.as_str().to_string())
}

/// Extract a valid `client_id` token from a SoundCloud JS bundle.
pub fn extract_client_id_from_js(js: &str) -> Option<String> {
    for (slot, pattern) in [
        (&CLIENT_ID_ASSIGN_RE, CLIENT_ID_ASSIGN_PATTERN),
        (&CLIENT_ID_QUERY_RE, CLIENT_ID_QUERY_PATTERN),
    ] {
        let Some(re) = compile_cached(slot, pattern) else {
            continue;
        };
        for caps in re.captures_iter(js) {
            if let Some(token) = caps.get(1).map(|m| m.as_str()) {
                if is_plausible_client_id(token) {
                    return Some(token.to_string());
                }
            }
        }
    }
    None
}

fn is_plausible_client_id(token: &str) -> bool {
    if !(20..=64).contains(&token.len()) || !token.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return false;
    }

    // Reject single-character or ultra-low-entropy runs like "aaaa..." or "010101...".
    let unique_chars = token.bytes().collect::<HashSet<u8>>().len();
    if unique_chars <= 4 {
        return false;
    }

    let lower = token.to_ascii_lowercase();
    const PLACEHOLDERS: &[&str] = &[
        "placeholder",
        "yourclientid",
        "clientid",
        "example",
        "dummy",
        "invalid",
        "changeme",
        "testclient",
        "1234567890",
        "abcdefghij",
    ];
    !PLACEHOLDERS.iter().any(|p| lower.contains(p))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_soundcloud_asset_scripts_in_order_and_dedups() {
        let html = r#"
            <!doctype html>
            <html>
              <head>
                <script src="https://cdn.example.com/vendor.js"></script>
                <script crossorigin src="https://a-v2.sndcdn.com/assets/0-1111aaaa.js"></script>
                <script crossorigin src='https://a-v2.sndcdn.com/assets/1-2222bbbb.js'></script>
                <script crossorigin src="https://a-v2.sndcdn.com/assets/0-1111aaaa.js"></script>
                <link rel="preload" as="script" href="https://a-v2.sndcdn.com/assets/50-9999ffff.js">
              </head>
            </html>
        "#;

        assert_eq!(
            extract_script_urls(html),
            vec![
                "https://a-v2.sndcdn.com/assets/0-1111aaaa.js",
                "https://a-v2.sndcdn.com/assets/1-2222bbbb.js",
                "https://a-v2.sndcdn.com/assets/50-9999ffff.js",
            ]
        );
    }

    #[test]
    fn extracts_client_id_with_double_and_single_quotes() {
        let double_quoted = r#"var config = { client_id: "mK9pL2qW8eR4tY6uI1oP3aS5dF7gH0jZ" };"#;
        assert_eq!(
            extract_client_id_from_js(double_quoted).as_deref(),
            Some("mK9pL2qW8eR4tY6uI1oP3aS5dF7gH0jZ")
        );

        let single_quoted = r#"const id = 'ignored'; e.client_id = 'xY7zW9vU5tS3rQ1pO8nM6lK4jI2hG0fE';"#;
        assert_eq!(
            extract_client_id_from_js(single_quoted).as_deref(),
            Some("xY7zW9vU5tS3rQ1pO8nM6lK4jI2hG0fE")
        );
    }

    #[test]
    fn extracts_client_id_from_minified_webpack_object_literals() {
        let minified_unquoted_key =
            r#"!function(e){var t={foo:1,client_id:"iZIs9mchVcX5lhVRyQGGAYlNPVldzAoX",bar:2}}"#;
        assert_eq!(
            extract_client_id_from_js(minified_unquoted_key).as_deref(),
            Some("iZIs9mchVcX5lhVRyQGGAYlNPVldzAoX")
        );

        let minified_quoted_key =
            r#"e.exports={"env":"prod","client_id":"Q1w2E3r4T5y6U7i8O9p0A1s2D3f4G5h6"}"#;
        assert_eq!(
            extract_client_id_from_js(minified_quoted_key).as_deref(),
            Some("Q1w2E3r4T5y6U7i8O9p0A1s2D3f4G5h6")
        );
    }

    #[test]
    fn extracts_client_id_from_url_query_form() {
        let js = r#"fetch("https://api-v2.soundcloud.com/me?client_id=Km9Lp0Qw2Er4Ty6Ui8Op1As3Df5Gh7Jk&app_version=123")"#;
        assert_eq!(
            extract_client_id_from_js(js).as_deref(),
            Some("Km9Lp0Qw2Er4Ty6Ui8Op1As3Df5Gh7Jk")
        );
    }

    #[test]
    fn rejects_placeholders_short_tokens_and_missing_values() {
        assert_eq!(
            extract_client_id_from_js(r#"client_id:"tooShort123""#),
            None
        );
        assert_eq!(
            extract_client_id_from_js(r#"client_id:"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa""#),
            None
        );
        assert_eq!(
            extract_client_id_from_js(r#"client_id:"placeholderClientIdToken123456""#),
            None
        );
        assert_eq!(
            extract_client_id_from_js(r#"client_id:"01234567890123456789012345678901""#),
            None
        );
        assert_eq!(
            extract_client_id_from_js(r#"client_id:"not-valid_chars_here_123456789""#),
            None
        );
        assert_eq!(
            extract_client_id_from_js(r#"const app = { version: "1.0.0" };"#),
            None
        );
    }

    #[test]
    fn skips_placeholder_and_returns_subsequent_valid_token() {
        let js = r#"
            const fake = { client_id: "YOURCLIENTIDPLACEHOLDER123456" };
            const real = { client_id: "ZxCvBnMaSdFgHjKlQwErTyUiOp123456" };
        "#;
        assert_eq!(
            extract_client_id_from_js(js).as_deref(),
            Some("ZxCvBnMaSdFgHjKlQwErTyUiOp123456")
        );
    }

    #[test]
    fn extracts_app_version_from_soundcloud_html() {
        let html = r#"<html><script>window.__sc_version="1734350892"</script></html>"#;
        assert_eq!(
            extract_app_version_from_html(html).as_deref(),
            Some("1734350892")
        );
        assert_eq!(extract_app_version_from_html("<html>no version</html>"), None);
    }
}
