#[cfg(target_os = "macos")]
use crate::Mac;
#[cfg(target_os = "macos")]
use std::process::Command;

pub const DEFAULT_FIAT_URL: &str = "https://api.frankfurter.dev/v2/rates?base=USD";
pub const DEFAULT_CRYPTO_URL: &str =
    "https://cdn.jsdelivr.net/npm/@fawazahmed0/currency-api@{date}/v1/currencies/usd.json";
pub const DEFAULT_CRYPTO_MIRROR_URL: &str =
    "https://{date}.currency-api.pages.dev/v1/currencies/usd.json";

/// Validate and resolve a fiat exchange-rate endpoint.
pub fn resolve_fiat_url(custom: Option<&str>) -> Result<String, String> {
    let url = custom.unwrap_or(DEFAULT_FIAT_URL);
    validate_https_url(url)?;
    Ok(url.to_owned())
}

/// Validate and resolve a dated crypto exchange-rate endpoint (substituting `{date}`).
pub fn resolve_crypto_url(
    (year, month, day): (i32, u8, u8),
    mirror: bool,
    custom: Option<&str>,
) -> Result<String, String> {
    let date = format!("{year:04}-{month:02}-{day:02}");
    let template = match custom {
        Some(url) => url,
        None if mirror => DEFAULT_CRYPTO_MIRROR_URL,
        None => DEFAULT_CRYPTO_URL,
    };
    let resolved = template.replace("{date}", &date);
    if resolved.contains(['{', '}']) {
        return Err("Invalid rate source template placeholder".into());
    }
    validate_https_url(&resolved)?;
    Ok(resolved)
}

fn is_disallowed_rate_host(host: &str) -> bool {
    let lower = host.to_ascii_lowercase();
    if lower == "localhost" || lower.ends_with(".localhost") {
        return true;
    }
    let stripped = lower.trim_start_matches('[').trim_end_matches(']');
    if let Ok(ip) = stripped.parse::<std::net::IpAddr>() {
        return match ip {
            std::net::IpAddr::V4(v4) => {
                v4.is_loopback()
                    || v4.is_private()
                    || v4.is_link_local()
                    || v4.is_unspecified()
                    || v4.is_broadcast()
                    || v4.is_multicast()
            }
            std::net::IpAddr::V6(v6) => {
                v6.is_loopback()
                    || v6.is_unspecified()
                    || v6.is_multicast()
                    || (v6.segments()[0] & 0xfe00) == 0xfc00
                    || (v6.segments()[0] & 0xffc0) == 0xfe80
            }
        };
    }
    false
}

fn validate_https_url(url: &str) -> Result<(), String> {
    if !url.starts_with("https://") {
        return Err("Rate source URL must use https://".into());
    }
    if !crate::util::valid_https_url(url) {
        return Err("Invalid rate source URL".into());
    }
    let rest = &url["https://".len()..];
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = if let Some(after) = authority.strip_prefix('[') {
        after.split(']').next().unwrap_or_default()
    } else {
        authority.split(':').next().unwrap_or_default()
    };
    if is_disallowed_rate_host(host) {
        return Err("Rate source host must be a public address".into());
    }
    Ok(())
}

#[cfg(any(target_os = "macos", test))]
fn parse_http_status(stderr: &[u8]) -> Option<u16> {
    let text = std::str::from_utf8(stderr).ok()?;
    let last = text.lines().rev().find(|line| !line.trim().is_empty())?;
    let trimmed = last.trim();
    (trimmed.len() == 3 && trimmed.bytes().all(|b| b.is_ascii_digit()))
        .then(|| trimmed.parse::<u16>().ok())
        .flatten()
}

/// Only the configured feed URL and public UTC publication date cross this boundary.
/// Calculator text is never an input to the downloader.
pub trait Rates {
    fn fiat(&self) -> Result<Vec<u8>, String>;
    /// None only when this publication does not exist yet (HTTP 404).
    fn crypto(&self, date: (i32, u8, u8), mirror: bool) -> Result<Option<Vec<u8>>, String>;

    fn fiat_from(&self, url: Option<&str>) -> Result<Vec<u8>, String> {
        let _ = url;
        self.fiat()
    }

    fn crypto_from(
        &self,
        date: (i32, u8, u8),
        mirror: bool,
        url: Option<&str>,
    ) -> Result<Option<Vec<u8>>, String> {
        let _ = url;
        self.crypto(date, mirror)
    }
}

#[cfg(target_os = "macos")]
impl Rates for Mac {
    fn fiat(&self) -> Result<Vec<u8>, String> {
        self.fiat_from(None)
    }

    fn crypto(&self, date: (i32, u8, u8), mirror: bool) -> Result<Option<Vec<u8>>, String> {
        self.crypto_from(date, mirror, None)
    }

    fn fiat_from(&self, url: Option<&str>) -> Result<Vec<u8>, String> {
        let target = resolve_fiat_url(url)?;
        download(&target).and_then(|body| body.ok_or_else(|| "Fiat rates unavailable".into()))
    }

    fn crypto_from(
        &self,
        date: (i32, u8, u8),
        mirror: bool,
        url: Option<&str>,
    ) -> Result<Option<Vec<u8>>, String> {
        let target = resolve_crypto_url(date, mirror, url)?;
        download(&target)
    }
}

#[cfg(target_os = "macos")]
fn download(url: &str) -> Result<Option<Vec<u8>>, String> {
    let output = Command::new("/usr/bin/curl")
        .env_clear()
        // -q must be first: ignore ~/.curlrc, including any extra URLs, headers
        // or upload flags. Do not follow redirects off the selected endpoint.
        .args([
            "-q",
            "--globoff",
            "--silent",
            "--fail",
            "--proto",
            "=https",
            "--write-out",
            "%{stderr}\n%{response_code}\n",
        ])
        .args([
            "--connect-timeout",
            "3",
            "--max-time",
            "8",
            "--max-filesize",
            "262144",
        ])
        .args(["--", url])
        .output()
        .map_err(|e| format!("Could not start currency download: {e}"))?;
    let status = parse_http_status(&output.stderr);
    if output.status.code() == Some(22) && status == Some(404) {
        return Ok(None);
    }
    if !output.status.success() || status != Some(200) {
        return Err("Could not download exchange rates".into());
    }
    Ok(Some(output.stdout))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_default_and_custom_rate_urls() {
        assert_eq!(resolve_fiat_url(None).unwrap(), DEFAULT_FIAT_URL);
        assert_eq!(
            resolve_fiat_url(Some("https://rates.example.com/v2/usd")).unwrap(),
            "https://rates.example.com/v2/usd"
        );
        assert_eq!(
            resolve_crypto_url((2024, 2, 29), false, None).unwrap(),
            "https://cdn.jsdelivr.net/npm/@fawazahmed0/currency-api@2024-02-29/v1/currencies/usd.json"
        );
        assert_eq!(
            resolve_crypto_url((2024, 2, 29), true, None).unwrap(),
            "https://2024-02-29.currency-api.pages.dev/v1/currencies/usd.json"
        );
        assert_eq!(
            resolve_crypto_url(
                (2024, 2, 29),
                false,
                Some("https://crypto.example.com/{date}/usd.json")
            )
            .unwrap(),
            "https://crypto.example.com/2024-02-29/usd.json"
        );
        assert_eq!(
            resolve_crypto_url((2024, 2, 29), false, Some("https://crypto.example.com/latest.json"))
                .unwrap(),
            "https://crypto.example.com/latest.json"
        );
    }

    #[test]
    fn rejects_non_https_and_malformed_rate_urls() {
        for bad in [
            "",
            "http://api.frankfurter.dev/v2/rates?base=USD",
            "file:///etc/passwd",
            "https://",
            "https:///path",
            "https://user:pass@example.com/rates",
            "https://example.com/rates with space",
            "https://example.com/rates\nheader",
            "https://example.com:bogus/rates",
            "https://example.com:0/rates",
            "https://localhost/rates",
            "https://127.0.0.1/rates",
            "https://[::1]/rates",
            "https://169.254.169.254/latest/meta-data",
            "https://10.0.0.1/rates",
            "https://192.168.1.1/rates",
            "not-a-url",
        ] {
            assert!(resolve_fiat_url(Some(bad)).is_err(), "fiat accepted {bad}");
            assert!(
                resolve_crypto_url((2024, 2, 29), false, Some(bad)).is_err(),
                "crypto accepted {bad}"
            );
        }
        assert!(resolve_fiat_url(Some("https://rates.example.com:8443/v2")).is_ok());
        assert!(
            resolve_crypto_url(
                (2024, 2, 29),
                false,
                Some("https://example.com/{other}/usd.json")
            )
            .is_err()
        );
    }

    #[test]
    fn parses_trailing_http_status_line_cleanly() {
        assert_eq!(parse_http_status(b"200"), Some(200));
        assert_eq!(parse_http_status(b"\n200\n"), Some(200));
        assert_eq!(
            parse_http_status(b"curl: warning something\n404\n"),
            Some(404)
        );
        assert_eq!(parse_http_status(b""), None);
        assert_eq!(parse_http_status(b"curl: failed\n"), None);
    }
}
