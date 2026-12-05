//! A small HTTP(S) GET with WinHTTP (system proxy settings, TLS), used to
//! download images dropped as web links. The body is limited to `max`
//! bytes (larger answers are refused); runs on the calling thread.

use windows::Win32::Networking::WinHttp::*;
use windows::core::{HSTRING, PCWSTR};

struct Handle(*mut core::ffi::c_void);

impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = WinHttpCloseHandle(self.0);
            }
        }
    }
}

/// Content types (the part after `/`) a dropped web image may have, as
/// the reference accepts them.
pub const IMAGE_TYPES: &[&str] = &["png", "jpg", "jpeg", "bmp", "tga", "apng", "svg", "ico", "tiff", "dds", "webp", "gif"];

/// Downloads `url`; `Err` with a message on failure, an HTTP error, or a
/// body over `max` bytes.
pub fn get(url: &str, max: usize, timeout_ms: i32) -> Result<Vec<u8>, String> {
    fetch(url, max, timeout_ms, None).map(|(b, _)| b)
}

/// Downloads a web image the way the reference does: 20 s timeouts, a
/// `Content-Length` over `max` or a content type outside [`IMAGE_TYPES`]
/// refuses it before the body is read; `i.pximg.net` gets Pixiv's referer.
/// Returns the bytes and the content subtype.
pub fn get_image(url: &str, max: usize) -> Result<(Vec<u8>, String), String> {
    let referer = url.split('/').nth(2).filter(|h| h.eq_ignore_ascii_case("i.pximg.net")).map(|_| "https://www.pixiv.net/");
    fetch(url, max, 20_000, Some(referer)).and_then(|(b, t)| t.map(|t| (b, t)).ok_or_else(|| "no content type".to_string()))
}

/// `image`: Some(referer) checks the headers for an image.
fn fetch(url: &str, max: usize, timeout_ms: i32, image: Option<Option<&str>>) -> Result<(Vec<u8>, Option<String>), String> {
    let wide: Vec<u16> = url.encode_utf16().collect();
    let mut host = vec![0u16; 512];
    let mut path = vec![0u16; 8192];
    let mut parts = URL_COMPONENTS {
        dwStructSize: std::mem::size_of::<URL_COMPONENTS>() as u32,
        lpszHostName: windows::core::PWSTR(host.as_mut_ptr()),
        dwHostNameLength: host.len() as u32,
        lpszUrlPath: windows::core::PWSTR(path.as_mut_ptr()),
        dwUrlPathLength: path.len() as u32,
        dwExtraInfoLength: u32::MAX,
        ..Default::default()
    };
    unsafe {
        WinHttpCrackUrl(&wide, 0, &mut parts).map_err(|e| format!("bad URL: {e}"))?;
        let host = String::from_utf16_lossy(&host[..parts.dwHostNameLength as usize]);
        // Path and query (the extra info follows the path in the original string).
        let path_start = parts.lpszUrlPath.0.offset_from(wide.as_ptr().cast_mut()).max(0) as usize;
        let full_path = if parts.lpszUrlPath.0.is_null() || path_start >= wide.len() {
            String::from_utf16_lossy(&path[..parts.dwUrlPathLength as usize])
        } else {
            String::from_utf16_lossy(&wide[path_start..])
        };
        let full_path = if full_path.is_empty() { "/".to_string() } else { full_path };
        let session = Handle(WinHttpOpen(&HSTRING::from("snipaste-reimpl"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0));
        if session.0.is_null() {
            return Err("WinHttpOpen failed".into());
        }
        let _ = WinHttpSetTimeouts(session.0, timeout_ms, timeout_ms, timeout_ms, timeout_ms);
        let conn = Handle(WinHttpConnect(session.0, &HSTRING::from(host), parts.nPort, 0));
        if conn.0.is_null() {
            return Err("cannot connect".into());
        }
        let secure = parts.nScheme == WINHTTP_INTERNET_SCHEME_HTTPS;
        let req = Handle(WinHttpOpenRequest(conn.0, &HSTRING::from("GET"), &HSTRING::from(full_path), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), if secure { WINHTTP_FLAG_SECURE } else { WINHTTP_OPEN_REQUEST_FLAGS(0) }));
        if req.0.is_null() {
            return Err("cannot open the request".into());
        }
        if let Some(Some(referer)) = image {
            let h: Vec<u16> = format!("Referer: {referer}").encode_utf16().collect();
            let _ = WinHttpAddRequestHeaders(req.0, &h, WINHTTP_ADDREQ_FLAG_ADD);
        }
        WinHttpSendRequest(req.0, None, None, 0, 0, 0).map_err(|e| format!("request failed: {e}"))?;
        WinHttpReceiveResponse(req.0, std::ptr::null_mut()).map_err(|e| format!("no response: {e}"))?;
        let mut status = 0u32;
        let mut size = 4u32;
        let _ = WinHttpQueryHeaders(req.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, PCWSTR::null(), Some(&mut status as *mut u32 as *mut _), &mut size, std::ptr::null_mut());
        if !(200..300).contains(&status) {
            return Err(format!("HTTP {status}"));
        }
        let mut subtype = None;
        if image.is_some() {
            let mut len = 0u32;
            let mut size = 4u32;
            let has_len = WinHttpQueryHeaders(req.0, WINHTTP_QUERY_CONTENT_LENGTH | WINHTTP_QUERY_FLAG_NUMBER, PCWSTR::null(), Some(&mut len as *mut u32 as *mut _), &mut size, std::ptr::null_mut()).is_ok();
            if has_len && len as usize > max {
                return Err(format!("content too large: {len} bytes"));
            }
            let mut buf = vec![0u16; 256];
            let mut size = (buf.len() * 2) as u32;
            let t = if WinHttpQueryHeaders(req.0, WINHTTP_QUERY_CONTENT_TYPE, PCWSTR::null(), Some(buf.as_mut_ptr() as *mut _), &mut size, std::ptr::null_mut()).is_ok() {
                String::from_utf16_lossy(&buf[..size as usize / 2]).to_ascii_lowercase()
            } else {
                String::new()
            };
            let sub = t.rsplit('/').next().unwrap_or("").trim().to_string();
            if !IMAGE_TYPES.contains(&sub.as_str()) {
                return Err(format!("unsupported content type: {t}"));
            }
            subtype = Some(sub);
        }
        let mut body = Vec::new();
        loop {
            let mut avail = 0u32;
            WinHttpQueryDataAvailable(req.0, &mut avail).map_err(|e| format!("read failed: {e}"))?;
            if avail == 0 {
                break;
            }
            if body.len() + avail as usize > max {
                return Err(format!("larger than {:.1} MB", max as f64 / 1_048_576.0));
            }
            let start = body.len();
            body.resize(start + avail as usize, 0);
            let mut read = 0u32;
            WinHttpReadData(req.0, body[start..].as_mut_ptr() as *mut _, avail, &mut read).map_err(|e| format!("read failed: {e}"))?;
            body.truncate(start + read as usize);
        }
        Ok((body, subtype))
    }
}
