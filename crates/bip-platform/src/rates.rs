use crate::Mac;
use std::process::Command;

/// Only the feed and public UTC publication date cross this boundary. Neither
/// calculator text nor arbitrary URLs are inputs to the downloader.
pub trait Rates {
    fn fiat(&self) -> Result<Vec<u8>, String>;
    /// None only when this publication does not exist yet (HTTP 404).
    fn crypto(&self, date: (i32, u8, u8), mirror: bool) -> Result<Option<Vec<u8>>, String>;
}

impl Rates for Mac {
    fn fiat(&self) -> Result<Vec<u8>, String> {
        download("https://api.frankfurter.dev/v2/rates?base=USD")
            .and_then(|body| body.ok_or_else(|| "Fiat rates unavailable".into()))
    }

    fn crypto(
        &self,
        (year, month, day): (i32, u8, u8),
        mirror: bool,
    ) -> Result<Option<Vec<u8>>, String> {
        let date = format!("{year:04}-{month:02}-{day:02}");
        let url = if mirror {
            format!("https://{date}.currency-api.pages.dev/v1/currencies/usd.json")
        } else {
            format!(
                "https://cdn.jsdelivr.net/npm/@fawazahmed0/currency-api@{date}/v1/currencies/usd.json"
            )
        };
        download(&url)
    }
}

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
