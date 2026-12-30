//! Bounded WinHTTP reads on media worker threads. No web runtime or shell helper.
use std::ffi::c_void;
type HInternet = *mut c_void;
#[link(name = "winhttp")]
unsafe extern "system" {
    fn WinHttpOpen(
        agent: *const u16,
        access: u32,
        proxy: *const u16,
        bypass: *const u16,
        flags: u32,
    ) -> HInternet;
    fn WinHttpConnect(
        session: HInternet,
        server: *const u16,
        port: u16,
        reserved: u32,
    ) -> HInternet;
    fn WinHttpOpenRequest(
        connection: HInternet,
        verb: *const u16,
        object: *const u16,
        version: *const u16,
        referer: *const u16,
        types: *const *const u16,
        flags: u32,
    ) -> HInternet;
    fn WinHttpSetTimeouts(
        handle: HInternet,
        resolve: i32,
        connect: i32,
        send: i32,
        receive: i32,
    ) -> i32;
    fn WinHttpSendRequest(
        request: HInternet,
        headers: *const u16,
        length: u32,
        optional: *const c_void,
        optional_length: u32,
        total: u32,
        context: usize,
    ) -> i32;
    fn WinHttpReceiveResponse(request: HInternet, reserved: *mut c_void) -> i32;
    fn WinHttpQueryHeaders(
        request: HInternet,
        level: u32,
        name: *const u16,
        buffer: *mut c_void,
        length: *mut u32,
        index: *mut u32,
    ) -> i32;
    fn WinHttpReadData(request: HInternet, buffer: *mut c_void, wanted: u32, read: *mut u32)
        -> i32;
    fn WinHttpCloseHandle(handle: HInternet) -> i32;
}
struct Handle(HInternet);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            WinHttpCloseHandle(self.0);
        }
    }
}
use crate::platform::wide;
pub fn get(host: &str, path: &str, max: usize) -> Option<Vec<u8>> {
    // A lyric fallback or a queued cover job can outlive the last widget.
    if super::MUSIC_WIDGETS_OFF.load(std::sync::atomic::Ordering::Acquire) {
        return None;
    }
    unsafe {
        let agent = wide(concat!("InterestingMouse-Rust/", env!("CARGO_PKG_VERSION")));
        let server = wide(host);
        let object = wide(path);
        let verb = wide("GET");
        let session = Handle(WinHttpOpen(
            agent.as_ptr(),
            0,
            std::ptr::null(),
            std::ptr::null(),
            0,
        ));
        if session.0.is_null() {
            return None;
        }
        WinHttpSetTimeouts(session.0, 2500, 4000, 4000, 8000);
        let connection = Handle(WinHttpConnect(session.0, server.as_ptr(), 443, 0));
        if connection.0.is_null() {
            return None;
        }
        let request = Handle(WinHttpOpenRequest(
            connection.0,
            verb.as_ptr(),
            object.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            0x00800000,
        ));
        if request.0.is_null()
            || super::MUSIC_WIDGETS_OFF.load(std::sync::atomic::Ordering::Acquire)
        {
            return None;
        }
        if WinHttpSendRequest(request.0, std::ptr::null(), 0, std::ptr::null(), 0, 0, 0) == 0
            || WinHttpReceiveResponse(request.0, std::ptr::null_mut()) == 0
        {
            return None;
        }
        let mut status = 0u32;
        let mut len = 4;
        if WinHttpQueryHeaders(
            request.0,
            19 | 0x20000000,
            std::ptr::null(),
            (&mut status as *mut u32).cast(),
            &mut len,
            std::ptr::null_mut(),
        ) == 0
            || status != 200
        {
            return None;
        }
        let mut output = vec![];
        let mut chunk = [0u8; 16384];
        loop {
            let mut read = 0;
            if WinHttpReadData(
                request.0,
                chunk.as_mut_ptr().cast(),
                chunk.len() as u32,
                &mut read,
            ) == 0
            {
                return None;
            }
            if read == 0 {
                break;
            }
            if output.len() + read as usize > max {
                return None;
            }
            output.extend_from_slice(&chunk[..read as usize]);
        }
        Some(output)
    }
}
pub fn get_url(url: &str, max: usize) -> Option<Vec<u8>> {
    let url = url.strip_prefix("https://")?;
    let (host, path) = url.split_once('/').unwrap_or((url, ""));
    if host.contains(['@', ':']) {
        return None;
    }
    get(host, &format!("/{path}"), max)
}
