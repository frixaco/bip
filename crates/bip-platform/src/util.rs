//! Cross-platform pure utility helpers shared across `bip-platform`, `bip-core`, and `bip-native`.

use std::path::{Path, PathBuf};

const BASE64_TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Standard RFC 4648 Base64 encoding with `=` padding.
pub fn base64_encode(input: &[u8]) -> String {
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(BASE64_TABLE[((n >> 18) & 0x3f) as usize] as char);
        out.push(BASE64_TABLE[((n >> 12) & 0x3f) as usize] as char);
        out.push(if chunk.len() > 1 {
            BASE64_TABLE[((n >> 6) & 0x3f) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            BASE64_TABLE[(n & 0x3f) as usize] as char
        } else {
            '='
        });
    }
    out
}

/// Validates a strict `https://` URL with non-empty host, optional numeric port, and no credentials or whitespace/control chars.
pub fn valid_https_url(value: &str) -> bool {
    let Some(rest) = value.strip_prefix("https://") else {
        return false;
    };
    if rest.is_empty() || value.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return false;
    }
    valid_authority(authority)
}

/// Validates an `http://` loopback URL (`localhost`, `127.0.0.1`, `[::1]`) with optional valid port.
pub fn is_loopback_http_url(value: &str) -> bool {
    let Some(rest) = value.strip_prefix("http://") else {
        return false;
    };
    if rest.is_empty() || value.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return false;
    }
    if let Some(after_v6) = authority.strip_prefix("[::1]") {
        return after_v6.is_empty()
            || after_v6
                .strip_prefix(':')
                .is_some_and(|p| p.parse::<u16>().is_ok_and(|n| n > 0));
    }
    let (host, port) = match authority.split_once(':') {
        Some((h, p)) => (h, Some(p)),
        None => (authority, None),
    };
    if !host.eq_ignore_ascii_case("localhost") && host != "127.0.0.1" {
        return false;
    }
    port.is_none_or(|p| p.parse::<u16>().is_ok_and(|n| n > 0))
}

fn valid_authority(authority: &str) -> bool {
    if let Some(rest) = authority.strip_prefix('[') {
        let Some((v6, tail)) = rest.split_once(']') else {
            return false;
        };
        if v6.is_empty() || !v6.chars().all(|c| c.is_ascii_hexdigit() || c == ':' || c == '.') {
            return false;
        }
        return tail.is_empty()
            || tail
                .strip_prefix(':')
                .is_some_and(|p| p.parse::<u16>().is_ok_and(|n| n > 0));
    }
    let (host, port) = match authority.split_once(':') {
        Some((h, p)) => (h, Some(p)),
        None => (authority, None),
    };
    if host.is_empty()
        || host.starts_with('.')
        || host.ends_with('.')
        || host.contains("..")
        || !host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
    {
        return false;
    }
    port.is_none_or(|p| p.parse::<u16>().is_ok_and(|n| n > 0))
}

/// Expand leading `~`, `~/...`, or `~\...` against the current user's home directory.
pub fn expand_tilde(raw: &str) -> Result<PathBuf, String> {
    if raw == "~" {
        return std::env::home_dir().ok_or_else(|| "Home directory unavailable".into());
    }
    if let Some(rest) = raw.strip_prefix("~/").or_else(|| raw.strip_prefix("~\\")) {
        let home = std::env::home_dir().ok_or_else(|| "Home directory unavailable".to_owned())?;
        return Ok(home.join(rest));
    }
    Ok(PathBuf::from(raw))
}

/// Percent-encode a path component or full path into a canonical `file://` URI.
/// Handles POSIX paths (`/Users/a b`), Windows drive paths (`C:\Users\a b`), and Windows UNC (`\\server\share\file`).
pub fn path_to_file_uri(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let stripped = raw.strip_prefix(r"\\?\").unwrap_or(&raw);
    if let Some(unc) = stripped
        .strip_prefix(r"\\")
        .or_else(|| stripped.strip_prefix("UNC\\"))
    {
        let normalized = unc.replace('\\', "/");
        let mut parts = normalized.splitn(2, '/');
        let host = parts.next().unwrap_or("");
        let rest = parts.next().unwrap_or("");
        let mut out = format!("file://{host}/");
        percent_encode_path(&mut out, rest);
        return out;
    }
    let normalized = stripped.replace('\\', "/");
    let mut out = String::from("file://");
    if !normalized.starts_with('/') {
        out.push('/');
    }
    percent_encode_path(&mut out, &normalized);
    out
}

fn percent_encode_path(out: &mut String, path: &str) {
    for &b in path.as_bytes() {
        let safe = b.is_ascii_alphanumeric()
            || matches!(b, b'/' | b'-' | b'_' | b'.' | b'~' | b':');
        if safe {
            out.push(b as char);
        } else {
            use std::fmt::Write as _;
            let _ = write!(out, "%{b:02X}");
        }
    }
}

/// Decode a `file://` URI into a filesystem path (supports POSIX, `file://localhost/...`,
/// Windows `file:///C:/...`, and UNC `file://server/share/...`).
pub fn file_uri_to_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let rest = rest.split(['?', '#']).next().unwrap_or(rest);
    let (authority, raw_path) = if let Some(after_slash) = rest.strip_prefix('/') {
        ("", format!("/{after_slash}"))
    } else if let Some((host, tail)) = rest.split_once('/') {
        (host, format!("/{tail}"))
    } else {
        return None;
    };

    let decoded = percent_decode_utf8(&raw_path)?;
    if authority.is_empty() || authority.eq_ignore_ascii_case("localhost") {
        // Windows drive path encoded as `/C:/foo`
        let bytes = decoded.as_bytes();
        if bytes.len() >= 3
            && bytes[0] == b'/'
            && bytes[1].is_ascii_alphabetic()
            && bytes[2] == b':'
        {
            return Some(PathBuf::from(decoded[1..].replace('/', "\\")));
        }
        return Some(PathBuf::from(decoded));
    }
    // UNC network share: `file://server/share/path` -> `\\server\share\path`
    Some(PathBuf::from(format!(
        "\\\\{}{}",
        authority,
        decoded.replace('/', "\\")
    )))
}

fn percent_decode_utf8(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return None;
            }
            let hi = (bytes[i + 1] as char).to_digit(16)?;
            let lo = (bytes[i + 2] as char).to_digit(16)?;
            out.push(((hi << 4) | lo) as u8);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches_rfc4648() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn https_and_loopback_validation_handles_ports_and_rejects_bad_urls() {
        assert!(valid_https_url("https://example.com/path?a=1"));
        assert!(valid_https_url("https://example.com:8443/feed.json"));
        assert!(valid_https_url("https://[::1]:443/feed.json"));
        assert!(!valid_https_url("http://example.com"));
        assert!(!valid_https_url("https://user:pass@example.com"));
        assert!(!valid_https_url("https://example.com:bogus/path"));
        assert!(!valid_https_url("https://example.com:0/path"));
        assert!(!valid_https_url("https://.example.com"));
        assert!(!valid_https_url("https://example.com/a b"));

        assert!(is_loopback_http_url("http://127.0.0.1:4199/latest.json"));
        assert!(is_loopback_http_url("http://localhost:4199/latest.json"));
        assert!(is_loopback_http_url("http://[::1]:4199/latest.json"));
        assert!(!is_loopback_http_url("http://127.0.0.1:bogus/latest.json"));
        assert!(!is_loopback_http_url("http://example.com/latest.json"));
    }

    #[test]
    fn file_uri_roundtrips_posix_windows_and_unc() {
        assert_eq!(
            path_to_file_uri(Path::new("/Users/a/my file.txt")),
            "file:///Users/a/my%20file.txt"
        );
        assert_eq!(
            file_uri_to_path("file:///Users/a/my%20file.txt"),
            Some(PathBuf::from("/Users/a/my file.txt"))
        );
        assert_eq!(
            file_uri_to_path("file://LOCALHOST/Users/a/file.txt?x=1#top"),
            Some(PathBuf::from("/Users/a/file.txt"))
        );
        assert_eq!(
            path_to_file_uri(Path::new(r"C:\Users\alice\my doc.pdf")),
            "file:///C:/Users/alice/my%20doc.pdf"
        );
        assert_eq!(
            file_uri_to_path("file:///C:/Users/alice/my%20doc.pdf"),
            Some(PathBuf::from(r"C:\Users\alice\my doc.pdf"))
        );
        assert_eq!(
            path_to_file_uri(Path::new(r"\\fileserver\share\dir\a b.txt")),
            "file://fileserver/share/dir/a%20b.txt"
        );
        assert_eq!(
            file_uri_to_path("file://fileserver/share/dir/a%20b.txt"),
            Some(PathBuf::from(r"\\fileserver\share\dir\a b.txt"))
        );
    }

    #[test]
    fn expand_tilde_supports_both_separators() {
        assert_eq!(expand_tilde("/abs/path").unwrap(), PathBuf::from("/abs/path"));
        if let Some(home) = std::env::home_dir() {
            assert_eq!(expand_tilde("~").unwrap(), home);
            assert_eq!(expand_tilde("~/notes").unwrap(), home.join("notes"));
            assert_eq!(expand_tilde(r"~\notes").unwrap(), home.join("notes"));
        }
    }
}
