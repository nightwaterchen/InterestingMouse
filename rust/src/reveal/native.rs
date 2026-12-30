//! Win32 operations used by the reveal. All foreign-window messages are timed.
#![allow(non_snake_case, dead_code)]
use super::{Point, Rect};
use std::{ffi::c_void, mem::size_of, ptr};

pub type Handle = isize;
#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct BitmapInfoHeader {
    size: u32,
    width: i32,
    height: i32,
    planes: u16,
    bit_count: u16,
    compression: u32,
    size_image: u32,
    x: i32,
    y: i32,
    used: u32,
    important: u32,
}
#[repr(C)]
#[derive(Default)]
struct BitmapInfo {
    header: BitmapInfoHeader,
    colors: [u32; 3],
}
#[repr(C)]
#[derive(Default)]
pub struct GuiThreadInfo {
    size: u32,
    flags: u32,
    active: Handle,
    focus: Handle,
    capture: Handle,
    menu_owner: Handle,
    move_size: Handle,
    caret: Handle,
    rect: Rect,
}
#[repr(C)]
#[derive(Default)]
struct ScrollInfo {
    size: u32,
    mask: u32,
    min: i32,
    max: i32,
    page: u32,
    pos: i32,
    track: i32,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct KeyboardInput {
    vk: u16,
    scan: u16,
    flags: u32,
    time: u32,
    extra: usize,
}
#[repr(C)]
union InputData {
    key: KeyboardInput,
    mouse: [usize; 4],
}
#[repr(C)]
struct Input {
    kind: u32,
    data: InputData,
}

#[link(name = "user32")]
unsafe extern "system" {
    pub fn GetShellWindow() -> Handle;
    pub fn GetForegroundWindow() -> Handle;
    pub fn IsWindow(window: Handle) -> i32;
    pub fn IsWindowVisible(window: Handle) -> i32;
    pub fn IsWindowEnabled(window: Handle) -> i32;
    pub fn IsIconic(window: Handle) -> i32;
    pub fn IsZoomed(window: Handle) -> i32;
    pub fn GetWindowRect(window: Handle, rect: *mut Rect) -> i32;
    pub fn GetClientRect(window: Handle, rect: *mut Rect) -> i32;
    pub fn GetWindowThreadProcessId(window: Handle, pid: *mut u32) -> u32;
    pub fn EnumWindows(
        callback: Option<unsafe extern "system" fn(Handle, isize) -> i32>,
        param: isize,
    ) -> i32;
    pub fn FindWindowExW(
        parent: Handle,
        after: Handle,
        class: *const u16,
        title: *const u16,
    ) -> Handle;
    pub fn GetClassNameW(window: Handle, name: *mut u16, len: i32) -> i32;
    pub fn GetWindow(window: Handle, command: u32) -> Handle;
    pub fn GetAncestor(window: Handle, flags: u32) -> Handle;
    pub fn GetWindowLongW(window: Handle, index: i32) -> i32;
    pub fn SetWindowLongPtrW(window: Handle, index: i32, value: isize) -> isize;
    pub fn SetWindowPos(
        window: Handle,
        after: Handle,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        flags: u32,
    ) -> i32;
    pub fn ShowWindow(window: Handle, command: i32) -> i32;
    pub fn SetForegroundWindow(window: Handle) -> i32;
    pub fn ScreenToClient(window: Handle, point: *mut Point) -> i32;
    pub fn ClientToScreen(window: Handle, point: *mut Point) -> i32;
    pub fn ChildWindowFromPointEx(window: Handle, point: Point, flags: u32) -> Handle;
    pub fn SendMessageTimeoutW(
        window: Handle,
        message: u32,
        w: usize,
        l: isize,
        flags: u32,
        timeout: u32,
        result: *mut usize,
    ) -> isize;
    pub fn PostMessageW(window: Handle, message: u32, w: usize, l: isize) -> i32;
    pub fn GetAsyncKeyState(key: i32) -> i16;
    pub fn GetSystemMetrics(index: i32) -> i32;
    pub fn GetDoubleClickTime() -> u32;
    pub fn GetGUIThreadInfo(thread: u32, info: *mut GuiThreadInfo) -> i32;
    fn GetScrollInfo(window: Handle, bar: i32, info: *mut ScrollInfo) -> i32;
    pub fn PrintWindow(window: Handle, dc: Handle, flags: u32) -> i32;
    pub fn GetDC(window: Handle) -> Handle;
    pub fn ReleaseDC(window: Handle, dc: Handle) -> i32;
    pub fn SetWindowRgn(window: Handle, region: Handle, redraw: i32) -> i32;
    pub fn GetWindowRgn(window: Handle, region: Handle) -> i32;
    pub fn WindowFromPoint(point: Point) -> Handle;
    pub fn RedrawWindow(window: Handle, rect: *const Rect, region: Handle, flags: u32) -> i32;
    fn SendInput(count: u32, inputs: *const Input, size: i32) -> u32;
    fn MapVirtualKeyW(code: u32, map: u32) -> u32;
    pub fn OpenInputDesktop(flags: u32, inherit: i32, access: u32) -> Handle;
    pub fn CloseDesktop(desktop: Handle) -> i32;
}
#[link(name = "gdi32")]
unsafe extern "system" {
    pub fn CreateCompatibleDC(dc: Handle) -> Handle;
    pub fn DeleteDC(dc: Handle) -> i32;
    pub fn SelectObject(dc: Handle, object: Handle) -> Handle;
    pub fn DeleteObject(object: Handle) -> i32;
    pub fn GdiFlush() -> i32;
    pub fn PtInRegion(region: Handle, x: i32, y: i32) -> i32;
    pub fn CreateRectRgn(l: i32, t: i32, r: i32, b: i32) -> Handle;
    pub fn EqualRgn(a: Handle, b: Handle) -> i32;
    pub fn CombineRgn(dst: Handle, a: Handle, b: Handle, mode: i32) -> i32;
    pub fn OffsetRgn(region: Handle, x: i32, y: i32) -> i32;
    pub fn GetRegionData(region: Handle, count: u32, data: *mut u8) -> u32;
    pub fn ExtCreateRegion(transform: *const c_void, count: u32, data: *const u8) -> Handle;
}
#[link(name = "dwmapi")]
unsafe extern "system" {
    fn DwmGetWindowAttribute(window: Handle, attribute: u32, data: *mut c_void, size: u32) -> i32;
}
#[link(name = "kernel32")]
unsafe extern "system" {
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> Handle;
    pub fn CloseHandle(handle: Handle) -> i32;
    fn QueryFullProcessImageNameW(
        process: Handle,
        flags: u32,
        name: *mut u16,
        len: *mut u32,
    ) -> i32;
    pub fn GetCurrentProcessId() -> u32;
    pub fn GetTickCount64() -> u64;
    pub fn GetProcessTimes(
        process: Handle,
        created: *mut u64,
        exit: *mut u64,
        kernel: *mut u64,
        user: *mut u64,
    ) -> i32;
}

pub(crate) use crate::platform::key_down;
pub fn tick() -> u64 {
    unsafe { GetTickCount64() }
}
pub fn dpi_at(point: Point) -> u32 {
    crate::platform::dpi_at((point.x, point.y))
}
pub fn message_font(point: Point) -> (String, f32, bool) {
    use windows::Win32::UI::{
        HiDpi::SystemParametersInfoForDpi, WindowsAndMessaging::NONCLIENTMETRICSW,
    };
    let mut metrics = NONCLIENTMETRICSW::default();
    metrics.cbSize = size_of::<NONCLIENTMETRICSW>() as u32;
    let dpi = dpi_at(point);
    if unsafe {
        SystemParametersInfoForDpi(
            0x29,
            metrics.cbSize,
            Some((&mut metrics as *mut NONCLIENTMETRICSW).cast()),
            0,
            dpi,
        )
    }
    .is_ok()
    {
        let font = metrics.lfMessageFont;
        let n = font
            .lfFaceName
            .iter()
            .position(|c| *c == 0)
            .unwrap_or(font.lfFaceName.len());
        return (
            String::from_utf16_lossy(&font.lfFaceName[..n]),
            font.lfHeight.unsigned_abs().max(1) as f32,
            font.lfWeight >= 700,
        );
    }
    ("Segoe UI".into(), 12.0 * dpi as f32 / 96.0, false)
}
#[link(name = "user32")]
unsafe extern "system" {
    fn SystemParametersInfoW(action: u32, param: u32, data: *mut c_void, flags: u32) -> i32;
}
#[link(name = "gdi32")]
unsafe extern "system" {
    fn BitBlt(
        dest: Handle,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        source: Handle,
        sx: i32,
        sy: i32,
        rop: u32,
    ) -> i32;
}
pub fn monitor_bounds(point: Point) -> Rect {
    crate::platform::monitor_bounds((point.x, point.y))
}
pub fn capture_screen(point: Point) -> Option<(Rect, Vec<u8>)> {
    let bounds = monitor_bounds(point);
    let mut dib = Dib::new(bounds.width() as u32, bounds.height() as u32).ok()?;
    let dc = unsafe { GetDC(0) };
    if dc == 0 {
        return None;
    }
    let ok = unsafe {
        BitBlt(
            dib.dc,
            0,
            0,
            bounds.width(),
            bounds.height(),
            dc,
            bounds.left,
            bounds.top,
            0x00cc0020,
        ) != 0
    };
    unsafe {
        ReleaseDC(0, dc);
        GdiFlush();
    }
    if !ok {
        return None;
    }
    for p in dib.bytes_mut().chunks_exact_mut(4) {
        p[3] = 255;
    }
    Some((bounds, dib.bytes().to_vec()))
}
pub fn system_parameter(action: u32, default: u32) -> u32 {
    let mut value = default;
    unsafe {
        SystemParametersInfoW(action, 0, &mut value as *mut _ as _, 0);
    }
    value
}
#[link(name = "user32")]
unsafe extern "system" {
    fn SetThreadDpiAwarenessContext(context: isize) -> isize;
}
pub struct DpiContext(isize);
impl DpiContext {
    pub fn physical() -> Self {
        Self(unsafe { SetThreadDpiAwarenessContext(-4) })
    }
}
impl Drop for DpiContext {
    fn drop(&mut self) {
        if self.0 != 0 {
            unsafe {
                SetThreadDpiAwarenessContext(self.0);
            }
        }
    }
}
pub fn client_point(window: Handle, mut point: Point) -> Point {
    unsafe {
        ScreenToClient(window, &mut point);
    }
    point
}
pub fn process_id(window: Handle) -> u32 {
    let mut p = 0;
    unsafe { GetWindowThreadProcessId(window, &mut p) };
    p
}
pub fn activate_window(window: Handle) -> bool {
    use windows::Win32::{
        Foundation::HWND,
        System::Threading::{AttachThreadInput, GetCurrentThreadId},
        UI::WindowsAndMessaging::BringWindowToTop,
    };
    unsafe {
        if IsWindow(window) == 0 {
            return false;
        }
        if IsIconic(window) != 0 {
            ShowWindow(window, 9);
        }
        if SetForegroundWindow(window) != 0 && GetForegroundWindow() == window {
            return true;
        }
        let foreground = GetForegroundWindow();
        let thread = if foreground == 0 {
            0
        } else {
            GetWindowThreadProcessId(foreground, ptr::null_mut())
        };
        let current = GetCurrentThreadId();
        let attached =
            thread != 0 && thread != current && AttachThreadInput(current, thread, true).as_bool();
        let _ = BringWindowToTop(HWND(window as _));
        SetForegroundWindow(window);
        if attached {
            let _ = AttachThreadInput(current, thread, false);
        }
        GetForegroundWindow() == window
    }
}
pub fn process_name(pid: u32) -> Option<String> {
    unsafe {
        let p = OpenProcess(0x1000, 0, pid);
        if p == 0 {
            return None;
        }
        let mut name = [0u16; 32768];
        let mut n = name.len() as u32;
        let ok = QueryFullProcessImageNameW(p, 0, name.as_mut_ptr(), &mut n);
        CloseHandle(p);
        if ok == 0 {
            return None;
        }
        let path = String::from_utf16_lossy(&name[..n as usize]);
        Some(super::normalize_executable_path(&path))
    }
}
pub fn process_start(pid: u32) -> Option<u64> {
    unsafe {
        let p = OpenProcess(0x1000, 0, pid);
        if p == 0 {
            return None;
        }
        let (mut a, mut b, mut c, mut d) = (0, 0, 0, 0);
        let ok = GetProcessTimes(p, &mut a, &mut b, &mut c, &mut d);
        CloseHandle(p);
        if ok != 0 {
            Some(a)
        } else {
            None
        }
    }
}

/// A retained process object can still report the original creation time
/// after its last thread has exited. Check identity and signal state together.
pub fn journal_owner_may_be_running(pid: u32, expected_start: Option<u64>) -> bool {
    use windows::Win32::{
        Foundation::{CloseHandle, ERROR_INVALID_PARAMETER, FILETIME, WAIT_OBJECT_0},
        System::Threading::{
            GetProcessTimes, OpenProcess, WaitForSingleObject, PROCESS_QUERY_LIMITED_INFORMATION,
            PROCESS_SYNCHRONIZE,
        },
    };
    unsafe {
        let process = match OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            false,
            pid,
        ) {
            Ok(process) => process,
            // A missing PID is stale. If access is denied, keep the journal.
            Err(error) => return error.code() != ERROR_INVALID_PARAMETER.to_hresult(),
        };
        let mut created = FILETIME::default();
        let mut exited = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        let different_owner =
            GetProcessTimes(process, &mut created, &mut exited, &mut kernel, &mut user).is_ok()
                && expected_start.is_some_and(|expected| {
                    let actual = (u64::from(created.dwHighDateTime) << 32)
                        | u64::from(created.dwLowDateTime);
                    actual != expected
                });
        let may_be_running = !different_owner && WaitForSingleObject(process, 0) != WAIT_OBJECT_0;
        let _ = CloseHandle(process);
        may_be_running
    }
}

pub fn class(window: Handle) -> String {
    let mut b = [0u16; 256];
    let n = unsafe { GetClassNameW(window, b.as_mut_ptr(), 256) };
    String::from_utf16_lossy(&b[..n.max(0) as usize])
}
pub fn windows() -> Vec<Handle> {
    unsafe extern "system" fn collect(w: Handle, p: isize) -> i32 {
        unsafe { (*(p as *mut Vec<Handle>)).push(w) }
        1
    }
    let mut v = Vec::new();
    unsafe { EnumWindows(Some(collect), &mut v as *mut _ as isize) };
    v
}
pub fn bounds(window: Handle) -> Option<Rect> {
    unsafe {
        if IsWindowVisible(window) == 0 || IsIconic(window) != 0 {
            return None;
        }
        let mut cloak = 0i32;
        if DwmGetWindowAttribute(window, 14, &mut cloak as *mut _ as _, 4) == 0 && cloak != 0 {
            return None;
        }
        let mut r = Rect::default();
        if DwmGetWindowAttribute(window, 9, &mut r as *mut _ as _, size_of::<Rect>() as u32) != 0
            && GetWindowRect(window, &mut r) == 0
        {
            return None;
        }
        if r.width() > 0 && r.height() > 0 {
            Some(r)
        } else {
            None
        }
    }
}
pub fn raw_bounds(window: Handle) -> Option<Rect> {
    let mut r = Rect::default();
    if unsafe { GetWindowRect(window, &mut r) } != 0 && r.width() > 0 && r.height() > 0 {
        Some(r)
    } else {
        None
    }
}
pub fn child_at(root: Handle, point: Point) -> Handle {
    unsafe {
        let pid = process_id(root);
        let mut parent = root;
        for _ in 0..64 {
            let mut local = point;
            if ScreenToClient(parent, &mut local) == 0 {
                return parent;
            }
            let mut child = ChildWindowFromPointEx(parent, local, 7);
            let transparent = ChildWindowFromPointEx(parent, local, 3);
            if transparent != 0
                && transparent != parent
                && class(transparent) == "Chrome_RenderWidgetHostHWND"
            {
                child = transparent
            }
            if child == 0 || child == parent || process_id(child) != pid {
                return parent;
            }
            parent = child
        }
        parent
    }
}
pub fn pack(point: Point) -> isize {
    (((point.y as u16 as u32) << 16) | (point.x as u16 as u32)) as isize
}
pub fn send(window: Handle, message: u32, w: usize, l: isize) -> Option<usize> {
    let mut result = 0;
    let ok = unsafe { SendMessageTimeoutW(window, message, w, l, 0x23, 50, &mut result) };
    if ok != 0 {
        Some(result)
    } else {
        None
    }
}
pub fn send_client(window: Handle, message: u32, flags: usize, mut point: Point) -> bool {
    unsafe {
        if ScreenToClient(window, &mut point) == 0 {
            return false;
        }
    }
    send(window, message, flags, pack(point)).is_some()
}
pub fn post(window: Handle, message: u32, w: usize, l: isize) -> bool {
    unsafe { PostMessageW(window, message, w, l) != 0 }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DesktopTarget {
    pub window: Handle,
    pub pid: u32,
    pub shell_list: bool,
}

pub fn is_desktop(w: Handle) -> bool {
    matches!(
        class(w).as_str(),
        "Progman" | "WorkerW" | "SHELLDLL_DefView" | "SysListView32"
    )
}
pub fn tracks_pointer(window: Handle) -> bool {
    unsafe {
        let thread = GetWindowThreadProcessId(window, ptr::null_mut());
        let mut i = GuiThreadInfo {
            size: size_of::<GuiThreadInfo>() as u32,
            ..Default::default()
        };
        thread == 0
            || GetGUIThreadInfo(thread, &mut i) == 0
            || i.capture != 0
            || i.flags & 0x1e != 0
    }
}
pub fn has_scroll(window: Handle) -> bool {
    let mut i = ScrollInfo {
        size: size_of::<ScrollInfo>() as u32,
        mask: 3,
        ..Default::default()
    };
    unsafe {
        GetScrollInfo(window, 1, &mut i) != 0
            && (i.max as i64 - i.min as i64 + 1) > i.page.max(1) as i64
    }
}
pub const INJECTED_KEY_MARKER: usize = 0x4d525645;
pub fn release_key(key: u32) -> bool {
    let mut inputs = Vec::new();
    let make = |vk: u16, up: bool| Input {
        kind: 1,
        data: InputData {
            key: KeyboardInput {
                vk,
                scan: unsafe { MapVirtualKeyW(vk as u32, 0) } as u16,
                flags: if up { 2 } else { 0 } | if vk == 0xa3 || vk == 0xa5 { 1 } else { 0 },
                time: 0,
                extra: INJECTED_KEY_MARKER,
            },
        },
    };
    if matches!(key, 0x12 | 0xa4 | 0xa5) {
        inputs.push(make(0xe8, false));
        inputs.push(make(0xe8, true));
    }
    inputs.push(make(key as u16, true));
    unsafe {
        SendInput(
            inputs.len() as u32,
            inputs.as_ptr(),
            size_of::<Input>() as i32,
        ) == inputs.len() as u32
    }
}
pub fn input_accessible() -> bool {
    unsafe {
        let d = OpenInputDesktop(0, 0, 0x100);
        if d == 0 {
            false
        } else {
            CloseDesktop(d);
            let foreground = GetForegroundWindow();
            let point = Point::from(crate::platform::cursor_position());
            allows_window(foreground) && allows_window(WindowFromPoint(point))
        }
    }
}
#[derive(Clone, Copy)]
struct Access {
    integrity: u32,
    ui_access: bool,
}
#[link(name = "advapi32")]
unsafe extern "system" {
    fn OpenProcessToken(process: Handle, access: u32, token: *mut Handle) -> i32;
    fn GetTokenInformation(
        token: Handle,
        kind: i32,
        data: *mut c_void,
        length: u32,
        needed: *mut u32,
    ) -> i32;
    fn GetSidSubAuthorityCount(sid: *const c_void) -> *const u8;
    fn GetSidSubAuthority(sid: *const c_void, index: u32) -> *const u32;
}
fn read_access(pid: u32) -> Option<Access> {
    unsafe {
        let process = OpenProcess(0x1000, 0, pid);
        if process == 0 {
            return None;
        }
        let mut token = 0;
        let opened = OpenProcessToken(process, 8, &mut token) != 0;
        CloseHandle(process);
        if !opened {
            return None;
        }
        let result = (|| {
            let mut needed = 0;
            GetTokenInformation(token, 25, ptr::null_mut(), 0, &mut needed);
            if needed == 0 || needed > 65536 {
                return None;
            }
            let mut buffer = vec![0u8; needed as usize];
            if GetTokenInformation(token, 25, buffer.as_mut_ptr().cast(), needed, &mut needed) == 0
            {
                return None;
            }
            let sid = ptr::read_unaligned(buffer.as_ptr() as *const *const c_void);
            if sid.is_null() {
                return None;
            }
            let count = GetSidSubAuthorityCount(sid);
            if count.is_null() || *count == 0 {
                return None;
            }
            let level = GetSidSubAuthority(sid, *count as u32 - 1);
            if level.is_null() {
                return None;
            }
            let mut ui = 0u32;
            GetTokenInformation(token, 26, &mut ui as *mut _ as _, 4, &mut needed);
            Some(Access {
                integrity: *level,
                ui_access: ui != 0,
            })
        })();
        CloseHandle(token);
        result
    }
}
pub(super) fn allows_window(window: Handle) -> bool {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    if window == 0 {
        return true;
    }
    let pid = process_id(window);
    if pid == unsafe { GetCurrentProcessId() } {
        return true;
    }
    if pid == 0 {
        return false;
    }
    static OWN: OnceLock<Option<Access>> = OnceLock::new();
    static CACHE: OnceLock<Mutex<HashMap<u32, (Option<Access>, u64)>>> = OnceLock::new();
    let own = *OWN.get_or_init(|| read_access(unsafe { GetCurrentProcessId() }));
    let Ok(mut cache) = CACHE.get_or_init(|| Mutex::new(HashMap::new())).lock() else {
        return false;
    };
    let now = tick();
    if cache
        .get(&pid)
        .is_none_or(|(_, at)| now.saturating_sub(*at) >= 500)
    {
        if cache.len() >= 8 {
            cache.clear();
        }
        cache.insert(pid, (read_access(pid), now));
    }
    let target = cache.get(&pid).and_then(|(a, _)| *a);
    match (own, target) {
        (Some(own), Some(other)) => own.ui_access || own.integrity >= other.integrity,
        _ => false,
    }
}

pub struct Dib {
    pub dc: Handle,
    bitmap: Handle,
    previous: Handle,
    pixels: *mut u8,
    pub width: u32,
    pub height: u32,
}
impl Dib {
    pub fn new(width: u32, height: u32) -> Result<Self, String> {
        if width == 0 || height == 0 || width as u64 * height as u64 > 100_000_000 {
            return Err("invalid capture size".into());
        }
        unsafe {
            let dc = CreateCompatibleDC(0);
            let mut pixels = ptr::null_mut();
            use windows::Win32::Graphics::Gdi::{
                CreateDIBSection, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, HDC,
            };
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: 40,
                    biWidth: width as i32,
                    biHeight: -(height as i32),
                    biPlanes: 1,
                    biBitCount: 32,
                    ..Default::default()
                },
                ..Default::default()
            };
            let bitmap = CreateDIBSection(
                Some(HDC(dc as _)),
                &info,
                DIB_RGB_COLORS,
                &mut pixels,
                None,
                0,
            )
            .map(|b| b.0 as isize)
            .unwrap_or(0);
            if dc == 0 || bitmap == 0 || pixels.is_null() {
                if bitmap != 0 {
                    DeleteObject(bitmap);
                }
                if dc != 0 {
                    DeleteDC(dc);
                }
                return Err("CreateDIBSection failed".into());
            }
            let previous = SelectObject(dc, bitmap);
            if previous == 0 || previous == -1 {
                DeleteObject(bitmap);
                DeleteDC(dc);
                return Err("SelectObject failed".into());
            }
            Ok(Self {
                dc,
                bitmap,
                previous,
                pixels: pixels as _,
                width,
                height,
            })
        }
    }
    pub fn bytes(&self) -> &[u8] {
        unsafe {
            std::slice::from_raw_parts(self.pixels, self.width as usize * self.height as usize * 4)
        }
    }
    pub fn bytes_mut(&mut self) -> &mut [u8] {
        unsafe {
            std::slice::from_raw_parts_mut(
                self.pixels,
                self.width as usize * self.height as usize * 4,
            )
        }
    }
    pub fn capture(&mut self, window: Handle) -> bool {
        self.bytes_mut().fill(0);
        let ok = unsafe { PrintWindow(window, self.dc, 2) != 0 };
        unsafe { GdiFlush() };
        ok
    }
    /// Keep the original desktop origin: some organizers ignore translated DCs.
    pub fn capture_clipped(&mut self, window: Handle, width: u32, height: u32) -> bool {
        if width > self.width || height > self.height {
            return false;
        }
        let stride = self.width as usize * 4;
        for row in self
            .bytes_mut()
            .chunks_exact_mut(stride)
            .take(height as usize)
        {
            row[..width as usize * 4].fill(0);
        }
        use windows::Win32::Graphics::Gdi::{IntersectClipRect, RestoreDC, SaveDC, HDC};
        let dc = HDC(self.dc as _);
        let saved = unsafe { SaveDC(dc) };
        unsafe {
            IntersectClipRect(dc, 0, 0, width as i32, height as i32);
        }
        let result = unsafe { PrintWindow(window, self.dc, 2) != 0 };
        if saved != 0 {
            unsafe {
                let _ = RestoreDC(dc, saved);
            }
        }
        unsafe {
            GdiFlush();
        }
        result
    }
}
impl Drop for Dib {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.previous);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}
