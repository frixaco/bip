use bip_platform::pasteboard::Item;
use std::path::PathBuf;
use url::Url;

pub(super) fn image_ext(ty: &str) -> Option<&'static str> {
    Some(match ty {
        "public.png" | "image/png" => "png",
        "public.tiff" | "NSTIFFPboardType" | "image/tiff" => "tiff",
        "public.jpeg" | "image/jpeg" => "jpg",
        "com.compuserve.gif" | "image/gif" => "gif",
        "org.webmproject.webp" | "public.webp" | "image/webp" => "webp",
        "public.heic" | "public.heif" => "heic",
        "public.avif" => "avif",
        "com.microsoft.bmp" => "bmp",
        _ => return None,
    })
}

pub(super) fn text_kind(text: &str) -> &'static str {
    let text = text.trim();
    if text.contains(char::is_whitespace) {
        return "text";
    }
    if let Some(hex) = text.strip_prefix('#')
        && matches!(hex.len(), 3 | 4 | 6 | 8)
        && hex.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return "color";
    }
    if Url::parse(text)
        .is_ok_and(|url| matches!(url.scheme(), "http" | "https" | "ftp") && url.has_host())
    {
        return "link";
    }
    if let Some((local, domain)) = text.split_once('@')
        && !local.is_empty()
        && !local.starts_with('.')
        && !local.ends_with('.')
        && !local.contains("..")
        && local
            .chars()
            .all(|c| c.is_alphanumeric() || ".-_+%".contains(c))
        && domain.contains('.')
        && domain.split('.').all(|part| {
            !part.is_empty()
                && !part.starts_with('-')
                && !part.ends_with('-')
                && part.chars().all(|c| c.is_alphanumeric() || c == '-')
        })
    {
        return "email";
    }
    "text"
}

pub(super) fn plain(item: &Item) -> Option<&str> {
    [
        "public.utf8-plain-text",
        "text/plain;charset=utf-8",
        "text/plain",
        "public.plain-text",
        "NSStringPboardType",
        "public.url",
        "net.daringfireball.markdown",
        "text/markdown",
        "text/markdown;charset=utf-8",
    ]
    .iter()
    .find_map(|name| {
        let (_, data) = item.iter().find(|(ty, _)| ty == name)?;
        std::str::from_utf8(data).ok()
    })
}

pub(super) fn text_item(text: String) -> Item {
    vec![("public.utf8-plain-text".into(), text.into_bytes())]
}

pub(super) fn describe(
    items: &[Item],
) -> Result<(&'static str, String, Vec<PathBuf>), &'static str> {
    // Finder supplies plain text alongside references. Never follow the file to index it.
    let mut files = Vec::new();
    for (_, bytes) in items
        .iter()
        .flatten()
        .filter(|(ty, _)| ty == "public.file-url" || ty == "text/uri-list")
    {
        let path = std::str::from_utf8(bytes)
            .ok()
            .and_then(|s| bip_platform::util::file_uri_to_path(s.trim()))
            .ok_or("Invalid clipboard file reference")?;
        files.push(path);
    }
    if !files.is_empty() {
        let paths = files
            .iter()
            .map(|path| path.to_string_lossy())
            .collect::<Vec<_>>()
            .join("\n");
        return Ok(("files", paths, files));
    }
    if items
        .iter()
        .flatten()
        .any(|(ty, _)| image_ext(ty).is_some())
    {
        return Ok(("image", "Image".into(), files));
    }
    let text = items
        .iter()
        .filter_map(plain)
        .collect::<Vec<_>>()
        .join("\n");
    if text.is_empty() {
        let first = items
            .iter()
            .flatten()
            .next()
            .map(|(ty, _)| ty.clone())
            .ok_or("Empty clipboard entry")?;
        return Ok(("text", first, files));
    }
    Ok((text_kind(&text), text, files))
}
