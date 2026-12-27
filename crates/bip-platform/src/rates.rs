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

fn validate_https_url(url: &str) -> Result<(), String> {
    let Some(rest) = url.strip_prefix("https://") else {
        return Err("Rate source URL must use https://".into());
    };
    if rest.is_empty() || url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("Invalid rate source URL".into());
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if authority.is_empty() || authority.contains('@') {
        return Err("Invalid rate source host".into());
    }
    let host = authority.split(':').next().unwrap_or_default();
    if host.is_empty()
        || !host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))
    {
        return Err("Invalid rate source host".into());
    }
    Ok(())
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
            "--silent",
            "--fail",
            "--proto",
            "=https",
            "--write-out",
            "%{stderr}%{response_code}",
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
    if output.status.code() == Some(22) && output.stderr == b"404" {
        return Ok(None);
    }
    if !output.status.success() || output.stderr != b"200" {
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
            "not-a-url",
        ] {
            assert!(resolve_fiat_url(Some(bad)).is_err(), "fiat accepted {bad}");
            assert!(
                resolve_crypto_url((2024, 2, 29), false, Some(bad)).is_err(),
                "crypto accepted {bad}"
            );
        }
        assert!(
            resolve_crypto_url(
                (2024, 2, 29),
                false,
                Some("https://example.com/{other}/usd.json")
            )
            .is_err()
        );
    }
}
