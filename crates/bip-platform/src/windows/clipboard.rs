//! Windows clipboard capture, privacy filtering, multi-format writing, and `SendInput` paste.

use super::{
    apps::encode_rgba_png,
    focus::{self, wide},
};
use crate::pasteboard::Item;
use std::{
    path::PathBuf,
    ptr,
    sync::OnceLock,
    thread,
    time::Duration,
};
use windows::{
    Win32::{
        Foundation::{ERROR_ACCESS_DENIED, GetLastError, HANDLE, HGLOBAL},
        Graphics::Gdi::BITMAPINFOHEADER,
        System::{
            DataExchange::{
                CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardSequenceNumber,
                IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW,
                SetClipboardData,
            },
            Memory::{GMEM_MOVEABLE, GMEM_ZEROINIT, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock},
            Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION},
        },
        UI::{
            Input::KeyboardAndMouse::{
                INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput,
                VK_CONTROL, VK_V,
            },
            Shell::{DROPFILES, DragQueryFileW, HDROP},
            WindowsAndMessaging::GetWindowThreadProcessId,
        },
    },
    core::PCWSTR,
};

const CF_UNICODETEXT: u32 = 13;
const CF_DIB: u32 = 8;
const CF_HDROP: u32 = 15;

struct CustomFormats {
    own_write: u32,
    exclude_monitor: u32,
    can_include_history: u32,
    png: u32,
}

fn formats() -> &'static CustomFormats {
    static FORMATS: OnceLock<CustomFormats> = OnceLock::new();
    FORMATS.get_or_init(|| {
        let reg = |name: &str| {
            let w = wide(name);
            unsafe { RegisterClipboardFormatW(PCWSTR(w.as_ptr())) }
        };
        CustomFormats {
            own_write: reg("com.frixaco.bip.history"),
            exclude_monitor: reg("ExcludeClipboardContentFromMonitorProcessing"),
            can_include_history: reg("CanIncludeInClipboardHistory"),
            png: reg("PNG"),
        }
    })
}

struct ClipboardGuard;

impl ClipboardGuard {
    fn open() -> Result<Self, String> {
        // Another app may briefly hold the Windows clipboard; retry a few times.
        for _ in 0..10 {
            if unsafe { OpenClipboard(None) }.is_ok() {
                return Ok(Self);
            }
            thread::sleep(Duration::from_millis(10));
        }
        Err("Windows clipboard is busy".into())
    }
}

impl Drop for ClipboardGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseClipboard();
        }
    }
}

pub(crate) fn change_count() -> Option<isize> {
    let seq = unsafe { GetClipboardSequenceNumber() };
    (seq != 0).then_some(seq as isize)
}

fn format_available(fmt: u32) -> bool {
    fmt != 0 && unsafe { IsClipboardFormatAvailable(fmt) }.is_ok()
}

fn read_global_bytes(fmt: u32, max_bytes: usize) -> Option<Vec<u8>> {
    let handle = unsafe { GetClipboardData(fmt) }.ok()?;
    let hglobal = HGLOBAL(handle.0);
    let size = unsafe { GlobalSize(hglobal) };
    if size == 0 || size > max_bytes {
        return None;
    }
    let ptr = unsafe { GlobalLock(hglobal) };
    if ptr.is_null() {
        return None;
    }
    let slice = unsafe { std::slice::from_raw_parts(ptr.cast::<u8>(), size) };
    let out = slice.to_vec();
    let _ = unsafe { GlobalUnlock(hglobal) };
    Some(out)
}

fn is_concealed_or_own() -> bool {
    let f = formats();
    if format_available(f.own_write) || format_available(f.exclude_monitor) {
        return true;
    }
    // Windows sets `CanIncludeInClipboardHistory` to DWORD 0 for sensitive items.
    if format_available(f.can_include_history)
        && let Some(bytes) = read_global_bytes(f.can_include_history, 16)
        && bytes.len() >= 4
        && u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) == 0
    {
        return true;
    }
    false
}

/// Read current clipboard items while strictly honoring Windows privacy & self-write flags.
pub(crate) fn read(max_bytes: usize) -> Option<Vec<Item>> {
    let _guard = ClipboardGuard::open().ok()?;
    if is_concealed_or_own() {
        // Never read item data or disturb system clipboard for passwords/self-writes.
        return None;
    }

    let f = formats();

    // 1. File drop list (`CF_HDROP`).
    if format_available(CF_HDROP)
        && let Ok(handle) = unsafe { GetClipboardData(CF_HDROP) }
    {
        let hdrop = HDROP(handle.0);
        let count = unsafe { DragQueryFileW(hdrop, u32::MAX, None) };
        if count > 0 && count <= 512 {
            let mut items = Vec::with_capacity(count as usize);
            for idx in 0..count {
                let len = unsafe { DragQueryFileW(hdrop, idx, None) };
                if len == 0 {
                    continue;
                }
                let mut buf = vec![0u16; len as usize + 1];
                let got = unsafe { DragQueryFileW(hdrop, idx, Some(&mut buf)) };
                if got > 0 {
                    let path_str = String::from_utf16_lossy(&buf[..got as usize]);
                    let uri = path_to_file_uri(&path_str);
                    items.push(vec![("public.file-url".into(), uri.into_bytes())]);
                }
            }
            if !items.is_empty() {
                return Some(items);
            }
        }
    }

    // 2. Native PNG image format.
    if format_available(f.png)
        && let Some(png_bytes) = read_global_bytes(f.png, max_bytes)
    {
        return Some(vec![vec![("public.png".into(), png_bytes)]]);
    }

    // 3. DIB bitmap (`CF_DIB`), converted to PNG.
    if format_available(CF_DIB)
        && let Some(dib_bytes) = read_global_bytes(CF_DIB, max_bytes.saturating_mul(4).min(64 * 1024 * 1024))
        && let Some(png_bytes) = dib_to_png(&dib_bytes)
        && png_bytes.len() <= max_bytes
    {
        return Some(vec![vec![("public.png".into(), png_bytes)]]);
    }

    // 4. Unicode plain text (`CF_UNICODETEXT`).
    if format_available(CF_UNICODETEXT)
        && let Some(raw) = read_global_bytes(CF_UNICODETEXT, max_bytes.saturating_mul(2).saturating_add(2))
    {
        let u16s: Vec<u16> = raw
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .take_while(|&w| w != 0)
            .collect();
        let text = String::from_utf16_lossy(&u16s);
        if !text.is_empty() && text.len() <= max_bytes {
            return Some(vec![vec![
                ("public.utf8-plain-text".into(), text.into_bytes()),
            ]]);
        }
    }

    None
}

fn path_to_file_uri(path: &str) -> String {
    let normalized = path.replace('\\', "/");
    let mut encoded = String::with_capacity(normalized.len() + 16);
    if normalized.starts_with('/') {
        encoded.push_str("file://");
    } else {
        encoded.push_str("file:///");
    }
    for byte in normalized.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' | b':' => {
                encoded.push(byte as char);
            }
            _ => {
                use std::fmt::Write as _;
                let _ = write!(&mut encoded, "%{byte:02X}");
            }
        }
    }
    encoded
}

fn file_uri_to_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let path_part = rest
        .strip_prefix("localhost")
        .filter(|s| s.starts_with('/'))
        .unwrap_or(rest);
    if !path_part.starts_with('/') {
        return None;
    }
    let mut bytes = Vec::with_capacity(path_part.len());
    let raw = path_part.as_bytes();
    let mut i = 0;
    while i < raw.len() {
        if raw[i] == b'%' && i + 2 < raw.len() {
            let hex = std::str::from_utf8(&raw[i + 1..i + 3]).ok()?;
            if let Ok(val) = u8::from_str_radix(hex, 16) {
                bytes.push(val);
                i += 3;
                continue;
            }
        }
        bytes.push(raw[i]);
        i += 1;
    }
    let decoded = String::from_utf8(bytes).ok()?;
    let b = decoded.as_bytes();
    let trimmed = if b.len() >= 3 && b[0] == b'/' && b[1].is_ascii_alphabetic() && b[2] == b':' {
        &decoded[1..]
    } else {
        &decoded
    };
    Some(PathBuf::from(trimmed.replace('/', "\\")))
}

fn dib_to_png(dib: &[u8]) -> Option<Vec<u8>> {
    if dib.len() < size_of::<BITMAPINFOHEADER>() {
        return None;
    }
    let header: BITMAPINFOHEADER = unsafe { ptr::read_unaligned(dib.as_ptr().cast()) };
    let width = u32::try_from(header.biWidth).ok()?;
    let height = header.biHeight.unsigned_abs();
    let top_down = header.biHeight < 0;
    if width == 0 || height == 0 || width > 16384 || height > 16384 {
        return None;
    }
    let bpp = header.biBitCount;
    if bpp != 24 && bpp != 32 {
        return None;
    }
    let header_size = header.biSize as usize;
    let color_masks = if header.biCompression == 3 && header_size == 40 {
        12
    } else {
        0
    };
    let pixel_offset = header_size + color_masks;
    if pixel_offset > dib.len() {
        return None;
    }
    let src = &dib[pixel_offset..];
    let stride = if bpp == 32 {
        (width as usize) * 4
    } else {
        ((width as usize) * 3 + 3) & !3
    };
    if src.len() < stride * (height as usize) {
        return None;
    }
    let mut rgba = vec![0u8; (width as usize) * (height as usize) * 4];
    for y in 0..(height as usize) {
        let src_y = if top_down { y } else { (height as usize) - 1 - y };
        let row = &src[src_y * stride..src_y * stride + stride];
        let dst_row = &mut rgba[y * (width as usize) * 4..(y + 1) * (width as usize) * 4];
        if bpp == 32 {
            for x in 0..(width as usize) {
                dst_row[x * 4] = row[x * 4 + 2];
                dst_row[x * 4 + 1] = row[x * 4 + 1];
                dst_row[x * 4 + 2] = row[x * 4];
                dst_row[x * 4 + 3] = 255;
            }
        } else {
            for x in 0..(width as usize) {
                dst_row[x * 4] = row[x * 3 + 2];
                dst_row[x * 4 + 1] = row[x * 3 + 1];
                dst_row[x * 4 + 2] = row[x * 3];
                dst_row[x * 4 + 3] = 255;
            }
        }
    }
    encode_rgba_png(width, height, &rgba)
}

fn set_global_bytes(fmt: u32, bytes: &[u8]) -> Result<(), String> {
    let hglobal = unsafe { GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, bytes.len().max(1)) }
        .map_err(|e| e.to_string())?;
    let ptr = unsafe { GlobalLock(hglobal) };
    if ptr.is_null() {
        return Err("Could not lock Windows clipboard buffer".into());
    }
    unsafe {
        ptr::copy_nonoverlapping(bytes.as_ptr(), ptr.cast::<u8>(), bytes.len());
        let _ = GlobalUnlock(hglobal);
    }
    unsafe { SetClipboardData(fmt, Some(HANDLE(hglobal.0))) }.map_err(|e| e.to_string())?;
    Ok(())
}

/// Write items to the Windows clipboard and tag with `com.frixaco.bip.history` so Bip won't re-capture its own write.
pub(crate) fn write(items: &[Item]) -> Result<(), String> {
    if items.is_empty() {
        return Err("Nothing to write to clipboard".into());
    }
    let file_paths: Vec<PathBuf> = items
        .iter()
        .flatten()
        .filter(|(ty, _)| ty == "public.file-url" || ty == "text/uri-list")
        .filter_map(|(_, data)| std::str::from_utf8(data).ok().and_then(file_uri_to_path))
        .collect();
    if !file_paths.is_empty() {
        return write_files(&file_paths);
    }

    let _guard = ClipboardGuard::open()?;
    unsafe { EmptyClipboard() }.map_err(|e| e.to_string())?;

    let f = formats();
    let mut wrote_any = false;
    for item in items {
        for (ty, data) in item {
            match ty.as_str() {
                "public.utf8-plain-text" | "text/plain" | "text/plain;charset=utf-8" | "public.plain-text" => {
                    if let Ok(text) = std::str::from_utf8(data) {
                        let utf16: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
                        let raw: Vec<u8> = utf16.iter().flat_map(|w| w.to_le_bytes()).collect();
                        set_global_bytes(CF_UNICODETEXT, &raw)?;
                        wrote_any = true;
                    }
                }
                "public.png" | "image/png" => {
                    if f.png != 0 {
                        set_global_bytes(f.png, data)?;
                        wrote_any = true;
                    }
                }
                _ => {}
            }
        }
    }
    if !wrote_any {
        return Err("No Windows-compatible clipboard format in item".into());
    }
    if f.own_write != 0 {
        let _ = set_global_bytes(f.own_write, b"1");
    }
    Ok(())
}

/// Write local file paths onto the Windows clipboard as `CF_HDROP`.
pub(crate) fn write_files(paths: &[PathBuf]) -> Result<(), String> {
    if paths.is_empty() {
        return Err("No files to copy".into());
    }
    let mut utf16 = Vec::new();
    for path in paths {
        utf16.extend(path.to_string_lossy().encode_utf16());
        utf16.push(0);
    }
    utf16.push(0); // double-null terminator

    let header_size = size_of::<DROPFILES>();
    let total_bytes = header_size + utf16.len() * 2;
    let mut buf = vec![0u8; total_bytes];
    let dropfiles = DROPFILES {
        pFiles: header_size as u32,
        pt: Default::default(),
        fNC: false.into(),
        fWide: true.into(),
    };
    unsafe {
        ptr::copy_nonoverlapping(
            (&dropfiles as *const DROPFILES).cast::<u8>(),
            buf.as_mut_ptr(),
            header_size,
        );
        ptr::copy_nonoverlapping(
            utf16.as_ptr().cast::<u8>(),
            buf.as_mut_ptr().add(header_size),
            utf16.len() * 2,
        );
    }

    let _guard = ClipboardGuard::open()?;
    unsafe { EmptyClipboard() }.map_err(|e| e.to_string())?;
    set_global_bytes(CF_HDROP, &buf)?;
    let f = formats();
    if f.own_write != 0 {
        let _ = set_global_bytes(f.own_write, b"1");
    }
    Ok(())
}

/// Refocus the previous external window and send `Ctrl+V` via `SendInput`.
/// Detects elevated (Administrator) target windows where UIPI blocks synthetic input.
pub(crate) fn paste() -> Result<(), String> {
    if let Some(target) = focus::last_foreground() {
        let mut pid = 0u32;
        unsafe {
            GetWindowThreadProcessId(target, Some(&mut pid));
        }
        if pid != 0 {
            let probe = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) };
            if probe.is_err() && unsafe { GetLastError() } == ERROR_ACCESS_DENIED {
                return Err(
                    "Copied to clipboard — Windows blocks pasting into elevated (Administrator) windows."
                        .into(),
                );
            }
            if let Ok(h) = probe {
                let _ = unsafe { windows::Win32::Foundation::CloseHandle(h) };
            }
        }
    }

    focus::restore_foreground();
    let inputs = [
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VK_CONTROL,
                    ..Default::default()
                },
            },
        },
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VK_V,
                    ..Default::default()
                },
            },
        },
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VK_V,
                    dwFlags: KEYEVENTF_KEYUP,
                    ..Default::default()
                },
            },
        },
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VK_CONTROL,
                    dwFlags: KEYEVENTF_KEYUP,
                    ..Default::default()
                },
            },
        },
    ];
    let sent = unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) };
    if sent == inputs.len() as u32 {
        Ok(())
    } else {
        Err("Copied to clipboard — could not send Ctrl+V to the previous window.".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_windows_file_uris() {
        let p = r"C:\Users\demo\my report #1.pdf";
        let uri = path_to_file_uri(p);
        assert_eq!(uri, "file:///C:/Users/demo/my%20report%20%231.pdf");
        assert_eq!(file_uri_to_path(&uri), Some(PathBuf::from(p)));
        assert_eq!(file_uri_to_path("file://remote/share/x.txt"), None);
    }

    #[test]
    fn reads_windows_clipboard_sequence_number() {
        // GetClipboardSequenceNumber is non-zero in an active Windows desktop session.
        let _ = change_count();
    }
}
