//! Windows clipboard capture, privacy filtering, multi-format writing, and `SendInput` paste.

use super::{
    apps::encode_rgba_png,
    focus,
    win_util::{OwnedHandle, wide},
};
use crate::{
    pasteboard::Item,
    util::{file_uri_to_path, path_to_file_uri},
};
use std::{
    ffi::c_void,
    mem::size_of,
    path::{Path, PathBuf},
    ptr,
    sync::OnceLock,
    thread,
    time::Duration,
};
use windows::{
    Win32::{
        Foundation::{ERROR_ACCESS_DENIED, GetLastError, GlobalFree, HANDLE, HGLOBAL},
        Graphics::Gdi::{BI_BITFIELDS, BI_RGB, BITMAPINFOHEADER},
        Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation},
        System::{
            DataExchange::{
                CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardSequenceNumber,
                IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW,
                SetClipboardData,
            },
            Memory::{
                GMEM_MOVEABLE, GMEM_ZEROINIT, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
            },
            Threading::{
                GetCurrentProcess, OpenProcess, OpenProcessToken,
                PROCESS_QUERY_LIMITED_INFORMATION,
            },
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

/// RAII guard for an `HGLOBAL` allocated for clipboard writing.
/// Automatically calls `GlobalFree` if an error occurs before `SetClipboardData` takes ownership.
struct GlobalGuard(Option<HGLOBAL>);

impl GlobalGuard {
    fn alloc(len: usize) -> Result<Self, String> {
        let h = unsafe { GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, len.max(1)) }
            .map_err(|e| e.to_string())?;
        Ok(Self(Some(h)))
    }

    fn raw(&self) -> HGLOBAL {
        self.0.expect("GlobalGuard already disarmed")
    }

    fn disarm(&mut self) {
        self.0 = None;
    }
}

impl Drop for GlobalGuard {
    fn drop(&mut self) {
        if let Some(h) = self.0.take() {
            // SAFETY: ownership was never transferred to the system clipboard.
            let _ = unsafe { GlobalFree(Some(h)) };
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
                    let uri = path_to_file_uri(Path::new(&path_str));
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
        && let Some(dib_bytes) =
            read_global_bytes(CF_DIB, max_bytes.saturating_mul(4).min(64 * 1024 * 1024))
        && let Some(png_bytes) = dib_to_png(&dib_bytes)
        && png_bytes.len() <= max_bytes
    {
        return Some(vec![vec![("public.png".into(), png_bytes)]]);
    }

    // 4. Unicode plain text (`CF_UNICODETEXT`).
    if format_available(CF_UNICODETEXT)
        && let Some(raw) =
            read_global_bytes(CF_UNICODETEXT, max_bytes.saturating_mul(2).saturating_add(2))
    {
        let u16s: Vec<u16> = raw
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .take_while(|&w| w != 0)
            .collect();
        let text = String::from_utf16_lossy(&u16s);
        if !text.is_empty() && text.len() <= max_bytes {
            return Some(vec![vec![(
                "public.utf8-plain-text".into(),
                text.into_bytes(),
            )]]);
        }
    }

    None
}

fn extract_masked_channel(pixel: u32, mask: u32) -> u8 {
    if mask == 0 {
        return 0;
    }
    let shift = mask.trailing_zeros();
    let max_val = mask >> shift;
    if max_val == 0 {
        return 0;
    }
    let raw = (pixel & mask) >> shift;
    if max_val == 255 {
        raw as u8
    } else {
        ((u64::from(raw) * 255 + u64::from(max_val) / 2) / u64::from(max_val)) as u8
    }
}

fn read_u32_le(bytes: &[u8], offset: usize) -> Option<u32> {
    let slice = bytes.get(offset..offset + 4)?;
    Some(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn dib_to_png(dib: &[u8]) -> Option<Vec<u8>> {
    if dib.len() < size_of::<BITMAPINFOHEADER>() {
        return None;
    }
    // SAFETY: `dib` is at least `size_of::<BITMAPINFOHEADER>()` bytes; `read_unaligned` handles any alignment.
    let header: BITMAPINFOHEADER = unsafe { ptr::read_unaligned(dib.as_ptr().cast()) };
    let header_size = header.biSize as usize;
    if header_size < size_of::<BITMAPINFOHEADER>() || header_size > dib.len() {
        return None;
    }
    if header.biPlanes != 1 {
        return None;
    }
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

    let compression = header.biCompression;
    let (pixel_offset, bitfield_masks): (usize, Option<(u32, u32, u32, u32)>) =
        if compression == BI_RGB.0 {
            let palette_bytes = (header.biClrUsed as usize).checked_mul(4)?;
            (header_size.checked_add(palette_bytes)?, None)
        } else if compression == BI_BITFIELDS.0 {
            if bpp != 32 {
                return None;
            }
            let r_mask = read_u32_le(dib, 40)?;
            let g_mask = read_u32_le(dib, 44)?;
            let b_mask = read_u32_le(dib, 48)?;
            if r_mask == 0 || g_mask == 0 || b_mask == 0 {
                return None;
            }
            let (offset, a_mask) = if header_size == size_of::<BITMAPINFOHEADER>() {
                (header_size + 12, 0)
            } else if header_size >= 56 {
                (header_size, read_u32_le(dib, 52)?)
            } else {
                (header_size, 0)
            };
            (offset, Some((r_mask, g_mask, b_mask, a_mask)))
        } else {
            // Reject unsupported compressions (BI_RLE8, BI_RLE4, BI_JPEG, BI_PNG, etc.).
            return None;
        };

    if pixel_offset > dib.len() {
        return None;
    }
    let src = &dib[pixel_offset..];
    let stride = if bpp == 32 {
        (width as usize).checked_mul(4)?
    } else {
        ((width as usize).checked_mul(3)?.checked_add(3)?) & !3
    };
    let required_src = stride.checked_mul(height as usize)?;
    if src.len() < required_src {
        return None;
    }

    let rgba_len = (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(4)?;
    let mut rgba = vec![0u8; rgba_len];
    let mut saw_nonzero_alpha = false;

    for y in 0..(height as usize) {
        let src_y = if top_down { y } else { (height as usize) - 1 - y };
        let row = &src[src_y * stride..src_y * stride + stride];
        let dst_row = &mut rgba[y * (width as usize) * 4..(y + 1) * (width as usize) * 4];
        if let Some((r_mask, g_mask, b_mask, a_mask)) = bitfield_masks {
            for x in 0..(width as usize) {
                let px = u32::from_le_bytes([
                    row[x * 4],
                    row[x * 4 + 1],
                    row[x * 4 + 2],
                    row[x * 4 + 3],
                ]);
                dst_row[x * 4] = extract_masked_channel(px, r_mask);
                dst_row[x * 4 + 1] = extract_masked_channel(px, g_mask);
                dst_row[x * 4 + 2] = extract_masked_channel(px, b_mask);
                let a = if a_mask != 0 {
                    let v = extract_masked_channel(px, a_mask);
                    if v != 0 {
                        saw_nonzero_alpha = true;
                    }
                    v
                } else {
                    255
                };
                dst_row[x * 4 + 3] = a;
            }
        } else if bpp == 32 {
            for x in 0..(width as usize) {
                dst_row[x * 4] = row[x * 4 + 2];
                dst_row[x * 4 + 1] = row[x * 4 + 1];
                dst_row[x * 4 + 2] = row[x * 4];
                let a = row[x * 4 + 3];
                if a != 0 {
                    saw_nonzero_alpha = true;
                }
                dst_row[x * 4 + 3] = a;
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

    // For 32-bit DIBs where every alpha byte is 0 (classic XRGB screenshot), promote to opaque.
    let uses_32bit_alpha =
        bpp == 32 && bitfield_masks.is_none_or(|(_, _, _, a_mask)| a_mask != 0);
    if uses_32bit_alpha && !saw_nonzero_alpha {
        for px in rgba.chunks_exact_mut(4) {
            px[3] = 255;
        }
    }

    encode_rgba_png(width, height, &rgba)
}

fn set_global_bytes(fmt: u32, bytes: &[u8]) -> Result<(), String> {
    let mut guard = GlobalGuard::alloc(bytes.len())?;
    let ptr = unsafe { GlobalLock(guard.raw()) };
    if ptr.is_null() {
        return Err("Could not lock Windows clipboard buffer".into());
    }
    unsafe {
        ptr::copy_nonoverlapping(bytes.as_ptr(), ptr.cast::<u8>(), bytes.len());
        let _ = GlobalUnlock(guard.raw());
    }
    unsafe { SetClipboardData(fmt, Some(HANDLE(guard.raw().0))) }.map_err(|e| e.to_string())?;
    // Ownership has now transferred to the Windows clipboard; do not call GlobalFree.
    guard.disarm();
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

    // Validate and prepare all payloads BEFORE calling EmptyClipboard() so an unsupported
    // item never wipes the user's existing clipboard contents.
    let f = formats();
    let mut payloads: Vec<(u32, Vec<u8>)> = Vec::new();
    for item in items {
        for (ty, data) in item {
            match ty.as_str() {
                "public.utf8-plain-text"
                | "text/plain"
                | "text/plain;charset=utf-8"
                | "public.plain-text" => {
                    if let Ok(text) = std::str::from_utf8(data) {
                        let utf16: Vec<u16> =
                            text.encode_utf16().chain(std::iter::once(0)).collect();
                        let raw: Vec<u8> = utf16.iter().flat_map(|w| w.to_le_bytes()).collect();
                        payloads.push((CF_UNICODETEXT, raw));
                    }
                }
                "public.png" | "image/png" => {
                    if f.png != 0 {
                        payloads.push((f.png, data.clone()));
                    }
                }
                _ => {}
            }
        }
    }
    if payloads.is_empty() {
        return Err("No Windows-compatible clipboard format in item".into());
    }

    let _guard = ClipboardGuard::open()?;
    unsafe { EmptyClipboard() }.map_err(|e| e.to_string())?;
    for (fmt, raw) in &payloads {
        set_global_bytes(*fmt, raw)?;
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

fn token_is_elevated(process: HANDLE) -> Result<bool, windows::core::Error> {
    let mut token = HANDLE::default();
    unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) }?;
    let token = OwnedHandle(token);
    let mut elev = TOKEN_ELEVATION::default();
    let mut returned = 0u32;
    unsafe {
        GetTokenInformation(
            token.raw(),
            TokenElevation,
            Some((&mut elev as *mut TOKEN_ELEVATION).cast::<c_void>()),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut returned,
        )
    }?;
    Ok(elev.TokenIsElevated != 0)
}

fn target_process_is_elevated(pid: u32) -> bool {
    let handle = match unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) } {
        Ok(h) => OwnedHandle(h),
        Err(_) => {
            return unsafe { GetLastError() } == ERROR_ACCESS_DENIED;
        }
    };
    match token_is_elevated(handle.raw()) {
        Ok(elevated) => elevated,
        // Unelevated processes get ERROR_ACCESS_DENIED when opening an elevated process's token.
        Err(_) => (unsafe { GetLastError() }) == ERROR_ACCESS_DENIED,
    }
}

/// Refocus the previous external window and send `Ctrl+V` via `SendInput`.
/// Detects elevated (Administrator) target windows via `TokenElevation` where UIPI blocks synthetic input.
pub(crate) fn paste() -> Result<(), String> {
    if let Some(target) = focus::last_foreground() {
        let mut pid = 0u32;
        unsafe {
            GetWindowThreadProcessId(target, Some(&mut pid));
        }
        if pid != 0 {
            let self_elevated = token_is_elevated(unsafe { GetCurrentProcess() }).unwrap_or(false);
            if !self_elevated && target_process_is_elevated(pid) {
                return Err(
                    "Copied to clipboard — Windows blocks pasting into elevated (Administrator) windows."
                        .into(),
                );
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

    fn make_dib_header(
        bi_size: u32,
        width: i32,
        height: i32,
        bpp: u16,
        compression: u32,
    ) -> Vec<u8> {
        let hdr = BITMAPINFOHEADER {
            biSize: bi_size,
            biWidth: width,
            biHeight: height,
            biPlanes: 1,
            biBitCount: bpp,
            biCompression: compression,
            ..Default::default()
        };
        let mut out = vec![0u8; size_of::<BITMAPINFOHEADER>()];
        unsafe {
            ptr::copy_nonoverlapping(
                (&hdr as *const BITMAPINFOHEADER).cast::<u8>(),
                out.as_mut_ptr(),
                size_of::<BITMAPINFOHEADER>(),
            );
        }
        out
    }

    fn decode_png_rgba(bytes: &[u8]) -> (u32, u32, Vec<u8>) {
        let decoder = png::Decoder::new(std::io::Cursor::new(bytes));
        let mut reader = decoder.read_info().unwrap();
        let mut buf = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut buf).unwrap();
        buf.truncate(info.buffer_size());
        (info.width, info.height, buf)
    }

    #[test]
    fn dib_to_png_validates_headers_preserves_alpha_and_decodes_bitfields() {
        // Reject biSize < 40.
        let mut bad_size = make_dib_header(20, 1, 1, 32, BI_RGB.0);
        bad_size.extend_from_slice(&[0, 0, 0, 255]);
        assert!(dib_to_png(&bad_size).is_none());

        // Reject unsupported compression (e.g. BI_RLE8 = 1).
        let mut bad_comp = make_dib_header(40, 1, 1, 32, 1);
        bad_comp.extend_from_slice(&[0, 0, 0, 255]);
        assert!(dib_to_png(&bad_comp).is_none());

        // 32-bit BI_RGB with non-zero alpha preserves alpha.
        let mut argb = make_dib_header(40, 1, -1, 32, BI_RGB.0);
        argb.extend_from_slice(&[10, 20, 30, 128]); // B=10, G=20, R=30, A=128
        let png_bytes = dib_to_png(&argb).expect("valid 32-bit BI_RGB");
        let (w, h, rgba) = decode_png_rgba(&png_bytes);
        assert_eq!((w, h, rgba), (1, 1, vec![30, 20, 10, 128]));

        // 32-bit BI_RGB with all-zero alpha promotes to opaque 255.
        let mut xrgb = make_dib_header(40, 1, -1, 32, BI_RGB.0);
        xrgb.extend_from_slice(&[10, 20, 30, 0]);
        let png_xrgb = dib_to_png(&xrgb).expect("valid 32-bit XRGB");
        assert_eq!(decode_png_rgba(&png_xrgb).2, vec![30, 20, 10, 255]);

        // 32-bit BI_BITFIELDS with custom RGBA masks (R=0x000000FF, G=0x0000FF00, B=0x00FF0000).
        let mut bf = make_dib_header(40, 1, -1, 32, BI_BITFIELDS.0);
        bf.extend_from_slice(&0x0000_00FFu32.to_le_bytes());
        bf.extend_from_slice(&0x0000_FF00u32.to_le_bytes());
        bf.extend_from_slice(&0x00FF_0000u32.to_le_bytes());
        bf.extend_from_slice(&[40, 50, 60, 0]); // R=40, G=50, B=60
        let png_bf = dib_to_png(&bf).expect("valid 32-bit BI_BITFIELDS");
        assert_eq!(decode_png_rgba(&png_bf).2, vec![40, 50, 60, 255]);

        // 24-bit bottom-up DIB with row padding.
        let mut bgr24 = make_dib_header(40, 1, 2, 24, BI_RGB.0);
        // Bottom row (y=1): B=1, G=2, R=3 + 1 pad byte; Top row (y=0): B=4, G=5, R=6 + 1 pad byte
        bgr24.extend_from_slice(&[1, 2, 3, 0, 4, 5, 6, 0]);
        let png_24 = dib_to_png(&bgr24).expect("valid 24-bit DIB");
        assert_eq!(
            decode_png_rgba(&png_24),
            (1, 2, vec![6, 5, 4, 255, 3, 2, 1, 255])
        );
    }

    #[test]
    fn write_rejects_empty_and_unsupported_items_without_wiping_clipboard() {
        assert!(write(&[]).is_err());
        assert!(write(&[vec![("application/x-unknown-custom".into(), b"data".to_vec())]]).is_err());
    }

    #[test]
    fn round_trips_windows_and_unc_file_uris_via_shared_util() {
        let p = Path::new(r"C:\Users\demo\my report #1.pdf");
        let uri = path_to_file_uri(p);
        assert_eq!(uri, "file:///C:/Users/demo/my%20report%20%231.pdf");
        assert_eq!(file_uri_to_path(&uri), Some(p.to_path_buf()));

        let unc = Path::new(r"\\server\share\dir\file.txt");
        let unc_uri = path_to_file_uri(unc);
        assert_eq!(unc_uri, "file://server/share/dir/file.txt");
        assert_eq!(file_uri_to_path(&unc_uri), Some(unc.to_path_buf()));
    }
}
