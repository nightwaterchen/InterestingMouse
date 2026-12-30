#[cfg(feature = "full")]
use crate::pointer::CursorKind;
use crate::{
    platform::{self, wide, Handle, Point},
    reveal::RevealInput,
};
#[cfg(feature = "full")]
use std::collections::HashMap;
#[cfg(feature = "full")]
use std::sync::atomic::AtomicU16;
use std::{
    cell::RefCell,
    collections::VecDeque,
    ffi::c_void,
    path::{Path, PathBuf},
    ptr::{null, null_mut},
    rc::{Rc, Weak},
    sync::{
        atomic::{AtomicBool, AtomicIsize, AtomicU64, AtomicU8, Ordering},
        mpsc, Mutex, OnceLock,
    },
    thread,
    time::Duration,
};
#[repr(C)]
struct CursorInfo {
    size: u32,
    flags: u32,
    cursor: Handle,
    point: Point,
}
#[repr(C)]
struct MouseHook {
    point: Point,
    data: u32,
    flags: u32,
    time: u32,
    extra: usize,
}
#[repr(C)]
struct KeyHook {
    key: u32,
    scan: u32,
    flags: u32,
    time: u32,
    extra: usize,
}
#[repr(C)]
struct ProcessEntry {
    size: u32,
    usage: u32,
    pid: u32,
    heap: usize,
    module: u32,
    threads: u32,
    parent: u32,
    priority: i32,
    flags: u32,
    name: [u16; 260],
}
#[link(name = "user32")]
extern "system" {
    fn GetCursorInfo(info: *mut CursorInfo) -> i32;
    fn LoadCursorW(instance: Handle, name: *const u16) -> Handle;
    fn DrawIconEx(
        dc: Handle,
        x: i32,
        y: i32,
        icon: Handle,
        w: i32,
        h: i32,
        step: u32,
        brush: Handle,
        flags: u32,
    ) -> i32;
    fn SystemParametersInfoW(action: u32, param: u32, value: *mut c_void, flags: u32) -> i32;
    fn WindowFromPoint(point: Point) -> Handle;
    fn GetAncestor(window: Handle, flags: u32) -> Handle;
    fn GetForegroundWindow() -> Handle;
    fn GetClipCursor(rect: *mut platform::Rect) -> i32;
    fn GetWindow(window: Handle, command: u32) -> Handle;
    fn GetShellWindow() -> Handle;
    fn GetClassNameW(window: Handle, name: *mut u16, length: i32) -> i32;
    fn FindWindowExW(parent: Handle, after: Handle, class: *const u16, title: *const u16)
        -> Handle;
    fn SetCapture(window: Handle) -> Handle;
    fn ReleaseCapture() -> i32;
    fn SetWindowsHookExW(
        kind: i32,
        callback: Option<unsafe extern "system" fn(i32, usize, isize) -> isize>,
        instance: Handle,
        thread: u32,
    ) -> Handle;
    fn UnhookWindowsHookEx(hook: Handle) -> i32;
    fn CallNextHookEx(hook: Handle, code: i32, wparam: usize, lparam: isize) -> isize;
    fn GetMessageW(message: *mut platform::Message, window: Handle, min: u32, max: u32) -> i32;
    fn PostThreadMessageW(thread: u32, message: u32, wparam: usize, lparam: isize) -> i32;
    fn EnumWindows(
        callback: Option<unsafe extern "system" fn(Handle, isize) -> i32>,
        data: isize,
    ) -> i32;
    fn IsWindowVisible(window: Handle) -> i32;
    fn GetWindowThreadProcessId(window: Handle, pid: *mut u32) -> u32;
    fn GetWindowTextW(window: Handle, text: *mut u16, max: i32) -> i32;
}
#[link(name = "gdi32")]
extern "system" {
    fn DeleteObject(object: Handle) -> i32;
}
#[link(name = "Magnification")]
extern "system" {
    fn MagInitialize() -> i32;
    fn MagUninitialize() -> i32;
    fn MagShowSystemCursor(show: i32) -> i32;
}
#[link(name = "kernel32")]
extern "system" {
    fn GetCurrentThreadId() -> u32;
    fn GetCurrentThread() -> Handle;
    fn SetThreadPriority(thread: Handle, priority: i32) -> i32;
    fn GetTickCount64() -> u64;
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> Handle;
    fn CloseHandle(handle: Handle) -> i32;
    fn WaitForSingleObject(handle: Handle, milliseconds: u32) -> u32;
    fn QueryFullProcessImageNameW(
        process: Handle,
        flags: u32,
        path: *mut u16,
        length: *mut u32,
    ) -> i32;
    fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> Handle;
    fn Process32FirstW(snapshot: Handle, entry: *mut ProcessEntry) -> i32;
    fn Process32NextW(snapshot: Handle, entry: *mut ProcessEntry) -> i32;
    fn CreateMutexW(security: *const c_void, owner: i32, name: *const u16) -> Handle;
    fn GetLastError() -> u32;
}
static INPUT: OnceLock<RevealInput> = OnceLock::new();
/// The Explorer desktop icon view class used by both widget placement and reveal.
/// Keep this in one place because a failed lookup falls back to a full top-level
/// window enumeration on every placement refresh.
pub(crate) const DESKTOP_VIEW_CLASS: &str = "SHELLDLL_DefView";

pub(crate) fn desktop_view_class_wide() -> &'static [u16] {
    static CLASS: OnceLock<Vec<u16>> = OnceLock::new();
    CLASS.get_or_init(|| wide(DESKTOP_VIEW_CLASS)).as_slice()
}

const THREAD_PRIORITY_ABOVE_NORMAL: i32 = 1;
const THREAD_PRIORITY_HIGHEST: i32 = 2;

/// Keep the UI, pointer and input-hook workers responsive when another process
/// briefly saturates the machine. This is a thread-level adjustment, so media,
/// diagnostics and background workers keep the normal process priority.
pub(crate) fn set_responsive_thread_priority(role: &str) {
    // Give input and the pointer one step over UI work (e.g. cover resizes).
    // Keep the process at normal priority, never time-critical or realtime.
    let (priority, level) = match role {
        "pointer" | "input" => (THREAD_PRIORITY_HIGHEST, "highest"),
        _ => (THREAD_PRIORITY_ABOVE_NORMAL, "above_normal"),
    };
    unsafe {
        if SetThreadPriority(GetCurrentThread(), priority) == 0 {
            crate::diagnostics::line(&format!(
                "THREAD_PRIORITY role={role} level={level} success=false error={}",
                GetLastError()
            ));
        } else {
            crate::diagnostics::line(&format!(
                "THREAD_PRIORITY role={role} level={level} success=true"
            ));
        }
    }
}
pub(crate) mod menu_routing;
use menu_routing::{MenuMouseRouting, MouseRoute};
static MENU_MOUSE: Mutex<MenuMouseRouting> = Mutex::new(MenuMouseRouting::new());
pub(crate) fn menu_owns_pointer(point: (i32, i32)) -> bool {
    crate::ui::menu_hit(point)
        || crate::ui::menu_pointer_owned()
        || MENU_MOUSE
            .lock()
            .is_ok_and(|routing| routing.menu_has_press())
}
static LAST_KEY: AtomicU64 = AtomicU64::new(0);
pub(crate) static TRAY_REQUEST: AtomicBool = AtomicBool::new(false);
pub(crate) static DESKTOP_CHANGED: AtomicBool = AtomicBool::new(false);
type SessionSaveHook = (Handle, Weak<dyn Fn(bool)>);
thread_local! {
    static SESSION_SAVE_HOOK: RefCell<Option<SessionSaveHook>> = const { RefCell::new(None) };
}

/// The returned handle keeps the callback registered on this UI thread.
pub(crate) fn register_session_save(
    window: Handle,
    save: impl Fn(bool) + 'static,
) -> Rc<dyn Fn(bool)> {
    let save: Rc<dyn Fn(bool)> = Rc::new(save);
    SESSION_SAVE_HOOK.with(|slot| *slot.borrow_mut() = Some((window, Rc::downgrade(&save))));
    save
}

fn save_before_session_end(window: Handle, confirmed: bool) {
    let save = SESSION_SAVE_HOOK.with(|slot| {
        let slot = slot.borrow();
        let (owner, save) = slot.as_ref()?;
        (*owner == window).then(|| save.upgrade()).flatten()
    });
    if let Some(save) = save {
        save(confirmed);
    }
}
static SESSION_LOCKED: AtomicBool = AtomicBool::new(false);
pub(crate) fn session_locked() -> bool {
    SESSION_LOCKED.load(Ordering::Acquire)
}
static DISPLAY_OFF: AtomicBool = AtomicBool::new(false);
pub(crate) fn widgets_unseen() -> bool {
    session_locked() || DISPLAY_OFF.load(Ordering::Acquire)
}
const CONSOLE_DISPLAY: windows::core::GUID =
    windows::core::GUID::from_u128(0x6fe69556_704a_47a0_8f24_c28d936fda47);
#[link(name = "user32")]
extern "system" {
    fn RegisterPowerSettingNotification(
        window: Handle,
        setting: *const windows::core::GUID,
        flags: u32,
    ) -> Handle;
    fn UnregisterPowerSettingNotification(handle: Handle) -> i32;
}
#[link(name = "Wtsapi32")]
extern "system" {
    fn WTSRegisterSessionNotification(window: Handle, flags: u32) -> i32;
    fn WTSUnRegisterSessionNotification(window: Handle) -> i32;
}
pub(crate) struct SessionNotifications(Handle, Handle);
impl SessionNotifications {
    pub(crate) fn new(window: Handle) -> Self {
        unsafe {
            if WTSRegisterSessionNotification(window, 0) == 0 {
                crate::diagnostics::line("NOTE session notification registration failed");
            }
            let power = RegisterPowerSettingNotification(window, &CONSOLE_DISPLAY, 0);
            if power == 0 {
                crate::diagnostics::line("NOTE display power notification registration failed");
            }
            Self(window, power)
        }
    }
}
impl Drop for SessionNotifications {
    fn drop(&mut self) {
        unsafe {
            WTSUnRegisterSessionNotification(self.0);
            if self.1 != 0 {
                UnregisterPowerSettingNotification(self.1);
            }
        }
    }
}
static CURSOR_SCHEME_REVISION: AtomicU64 = AtomicU64::new(0);
pub(crate) fn desktop_revision() -> u64 {
    CURSOR_SCHEME_REVISION.load(Ordering::Acquire)
}
#[derive(Clone, Copy)]
pub(crate) struct KeyEvent {
    pub(crate) key: u16,
    pub(crate) down: bool,
    pub(crate) shortcut_held: bool,
    pub(crate) now: f64,
}
static KEY_EVENTS: Mutex<VecDeque<KeyEvent>> = Mutex::new(VecDeque::new());
static TRAIL_MOTION: Mutex<VecDeque<((i32, i32), std::time::Instant)>> =
    Mutex::new(VecDeque::new());
#[cfg(feature = "full")]
pub(crate) fn latest_motion() -> Option<((i32, i32), std::time::Instant)> {
    TRAIL_MOTION.try_lock().ok()?.back().copied()
}
#[cfg(feature = "full")]
pub(crate) fn take_trail_motion(batch: &mut VecDeque<((i32, i32), std::time::Instant)>) {
    // Recycle both buffers. Never hold the hook's queue while processing samples.
    batch.clear();
    if let Ok(mut q) = TRAIL_MOTION.try_lock() {
        std::mem::swap(&mut *q, batch);
    }
}
#[cfg(feature = "full")]
#[derive(Clone, Copy, Debug)]
pub(crate) struct WidgetEvent {
    pub(crate) window: Handle,
    pub(crate) message: u32,
    pub(crate) x: i32,
    pub(crate) y: i32,
    pub(crate) screen: (i32, i32),
    pub(crate) delta: i32,
    pub(crate) ctrl: bool,
    pub(crate) shift: bool,
}
#[cfg(feature = "full")]
#[derive(Clone, Debug)]
pub(crate) enum WidgetInput {
    Pointer(WidgetEvent),
    KeyDown { vk: u32, shift: bool, ctrl: bool },
    Char(String),
    ImePreedit { text: String, cursor: usize },
    ImeCommit(String),
    ImeClear,
    Blur,
}
#[cfg(feature = "full")]
static NOTE_WINDOW: AtomicIsize = AtomicIsize::new(0);
#[cfg(feature = "full")]
pub(crate) fn set_note_window(window: Handle) {
    NOTE_WINDOW.store(window, Ordering::Release);
}
#[cfg(feature = "full")]
static NOTE_ACTIVATABLE_ZONES: Mutex<crate::media::NoteActivatableZones> =
    Mutex::new(crate::media::NoteActivatableZones {
        add_todo: (0, 0, 0, 0),
        body: (0, 0, 0, 0),
        corner_cutout: (0, 0, 0, 0),
        todo_boxes: Vec::new(),
    });
#[cfg(feature = "full")]
pub(crate) fn set_note_activatable_zones(zones: crate::media::NoteActivatableZones) {
    if let Ok(mut slot) = NOTE_ACTIVATABLE_ZONES.lock() {
        *slot = zones;
    }
}
#[cfg(feature = "full")]
fn note_point_should_activate(x: i32, y: i32) -> bool {
    NOTE_ACTIVATABLE_ZONES
        .lock()
        .is_ok_and(|zones| zones.should_activate(x, y))
}
static NOTE_WHEEL_TARGET: AtomicIsize = AtomicIsize::new(0);
#[cfg(feature = "full")]
pub(crate) fn set_note_wheel_target(window: Handle) {
    NOTE_WHEEL_TARGET.store(window, Ordering::Release);
}
#[cfg(feature = "full")]
static NOTE_IME_CARET: Mutex<(i32, i32, i32)> = Mutex::new((24, 64, 28));
#[cfg(feature = "full")]
pub(crate) fn set_note_ime_caret(x: i32, y: i32, line_h: i32) {
    if let Ok(mut pos) = NOTE_IME_CARET.lock() {
        *pos = (x, y, line_h);
    }
}
#[cfg(feature = "full")]
static NOTE_HIGH_SURROGATE: AtomicU16 = AtomicU16::new(0);
#[cfg(feature = "full")]
static WIDGET_EVENTS: Mutex<VecDeque<WidgetInput>> = Mutex::new(VecDeque::new());
#[cfg(feature = "full")]
pub(crate) fn copy_note_text(text: &str) -> bool {
    platform::clipboard_set_text(NOTE_WINDOW.load(Ordering::Acquire), text)
}
#[cfg(feature = "full")]
fn push_widget_input(event: WidgetInput) {
    let mut queue = WIDGET_EVENTS.lock().unwrap_or_else(|e| e.into_inner());
    // Only redundant motion can be dropped. Never discard an edit or a release.
    if queue.len() >= 512 && matches!(&event,WidgetInput::Pointer(e) if e.message==0x200) {
        if let Some(WidgetInput::Pointer(last)) = queue.back_mut() {
            if last.message == 0x200
                && matches!(&event,WidgetInput::Pointer(e) if e.window==last.window)
            {
                queue.pop_back();
            }
        }
    }
    queue.push_back(event);
    drop(queue);
    platform::scheduling::Target::Ui.notify_input();
}
#[cfg(feature = "full")]
pub(crate) fn take_widget_events() -> VecDeque<WidgetInput> {
    std::mem::take(&mut *WIDGET_EVENTS.lock().unwrap_or_else(|e| e.into_inner()))
}
#[cfg(feature = "full")]
pub(crate) unsafe extern "system" fn widget_proc(
    window: Handle,
    message: u32,
    wparam: usize,
    lparam: isize,
) -> isize {
    const WM_SETFOCUS: u32 = 0x0007;
    const WM_KILLFOCUS: u32 = 0x0008;
    const WM_MOUSEACTIVATE: u32 = 0x0021;
    const WM_KEYDOWN: u32 = 0x0100;
    const WM_CHAR: u32 = 0x0102;
    const WM_IME_STARTCOMPOSITION: u32 = 0x010D;
    const WM_IME_ENDCOMPOSITION: u32 = 0x010E;
    const WM_IME_COMPOSITION: u32 = 0x010F;
    const WM_IME_SETCONTEXT: u32 = 0x0281;
    const GCS_COMPSTR: u32 = 0x0008;
    const GCS_RESULTSTR: u32 = 0x0800;
    const VK_PROCESSKEY: u32 = 0x00E5;

    match message {
        WM_MOUSEACTIVATE => {
            let mouse_msg = ((lparam as usize) >> 16) as u32;
            if window == NOTE_WINDOW.load(Ordering::Acquire) && matches!(mouse_msg, 0x201 | 0x203) {
                let mut pt = Point::default();
                let mut rect = platform::Rect::default();
                if platform::GetCursorPos(&mut pt) != 0
                    && platform::GetWindowRect(window, &mut rect) != 0
                    && note_point_should_activate(pt.x - rect.left, pt.y - rect.top)
                {
                    return 1; // MA_ACTIVATE: let OS grant foreground & IME focus natively.
                }
            }
            return 3; // MA_NOACTIVATE: dragging, resizing, checkboxes, A-/A+ do not steal focus.
        }
        WM_SETFOCUS => {
            if window == NOTE_WINDOW.load(Ordering::Acquire) {
                if let Ok(pos) = NOTE_IME_CARET.lock() {
                    platform::ime_set_caret(window, pos.0, pos.1, pos.2);
                }
            }
            return 0;
        }
        WM_KEYDOWN => {
            let vk = wparam as u32;
            if vk != VK_PROCESSKEY {
                let shift = platform::GetKeyState(0x10) < 0;
                let ctrl = platform::GetKeyState(0x11) < 0;
                push_widget_input(WidgetInput::KeyDown { vk, shift, ctrl });
            }
            return 0;
        }
        WM_CHAR => {
            let unit = wparam as u16;
            if (0xD800..=0xDBFF).contains(&unit) {
                NOTE_HIGH_SURROGATE.store(unit, Ordering::Release);
                return 0;
            }
            if (0xDC00..=0xDFFF).contains(&unit) {
                let hi = NOTE_HIGH_SURROGATE.swap(0, Ordering::AcqRel);
                if hi != 0 {
                    let s = String::from_utf16_lossy(&[hi, unit]);
                    push_widget_input(WidgetInput::Char(s));
                }
                return 0;
            }
            NOTE_HIGH_SURROGATE.store(0, Ordering::Release);
            if unit >= 0x20 && unit != 0x7F {
                let s = String::from_utf16_lossy(&[unit]);
                push_widget_input(WidgetInput::Char(s));
            }
            return 0;
        }
        WM_IME_SETCONTEXT => {
            // Hide the default floating IME composition window because preedit renders inline,
            // while keeping the native candidate list anchored beneath the caret.
            let masked = lparam & !(0x8000_0000u32 as isize);
            let res = platform::default_proc(window, message, wparam, masked);
            if let Ok(pos) = NOTE_IME_CARET.lock() {
                platform::ime_set_caret(window, pos.0, pos.1, pos.2);
            }
            return res;
        }
        WM_IME_STARTCOMPOSITION => {
            if let Ok(pos) = NOTE_IME_CARET.lock() {
                platform::ime_set_caret(window, pos.0, pos.1, pos.2);
            }
            return 0;
        }
        WM_IME_COMPOSITION => {
            if let Ok(pos) = NOTE_IME_CARET.lock() {
                platform::ime_set_caret(window, pos.0, pos.1, pos.2);
            }
            let flags = lparam as u32;
            if flags == 0 {
                push_widget_input(WidgetInput::ImeClear);
                return 0;
            }
            if flags & GCS_RESULTSTR != 0 {
                if let Some(text) = platform::ime_composition_string(window, GCS_RESULTSTR) {
                    if !text.is_empty() {
                        push_widget_input(WidgetInput::ImeCommit(text));
                    }
                }
            }
            if flags & GCS_COMPSTR != 0 {
                if let Some(text) = platform::ime_composition_string(window, GCS_COMPSTR) {
                    let cursor = platform::ime_cursor_pos(window);
                    push_widget_input(WidgetInput::ImePreedit { text, cursor });
                }
            }
            return 0;
        }
        WM_IME_ENDCOMPOSITION => {
            push_widget_input(WidgetInput::ImeClear);
            return 0;
        }
        WM_KILLFOCUS => {
            NOTE_HIGH_SURROGATE.store(0, Ordering::Release);
            push_widget_input(WidgetInput::Blur);
            return 0;
        }
        _ => {}
    }

    // CS_DBLCLKS turns the second physical press into WM_LBUTTONDBLCLK.
    // Feed the same widget action path; multi-click detection runs in the event loop.
    let message = if message == 0x203 { 0x201 } else { message };
    if matches!(message, 0x200 | 0x201 | 0x202 | 0x20a | 0x1f | 0x215) {
        let raw_x = lparam as u16 as i16 as i32;
        let raw_y = (lparam >> 16) as u16 as i16 as i32;
        let delta = if message == 0x20a {
            (wparam >> 16) as u16 as i16 as i32
        } else {
            0
        };
        if message == 0x201
            && window == NOTE_WINDOW.load(Ordering::Acquire)
            && note_point_should_activate(raw_x, raw_y)
        {
            platform::SetFocus(window);
        }
        let mut rect = platform::Rect::default();
        platform::GetWindowRect(window, &mut rect);
        let (x, y, screen) = if message == 0x20a {
            (raw_x - rect.left, raw_y - rect.top, (raw_x, raw_y))
        } else {
            (raw_x, raw_y, (rect.left + raw_x, rect.top + raw_y))
        };
        push_widget_input(WidgetInput::Pointer(WidgetEvent {
            window,
            message,
            x,
            y,
            screen,
            delta,
            ctrl: wparam & 8 != 0,
            shift: wparam & 4 != 0,
        }));
        if message == 0x201 {
            SetCapture(window);
        } else if message == 0x202 || message == 0x1f || message == 0x215 {
            ReleaseCapture();
        }
        return 0;
    }
    platform::default_proc(window, message, wparam, lparam)
}
pub(crate) fn take_keyboard_events() -> Vec<KeyEvent> {
    KEY_EVENTS
        .try_lock()
        .map(|mut q| q.drain(..).collect())
        .unwrap_or_default()
}
pub(crate) fn typing_seconds_since_key() -> f64 {
    now_ms().saturating_sub(LAST_KEY.load(Ordering::Relaxed)) as f64 / 1000.0
}
pub(crate) fn window_at(point: (i32, i32)) -> Handle {
    unsafe { WindowFromPoint(point.into()) }
}
pub(crate) fn is_over_foreground(point: (i32, i32)) -> bool {
    unsafe {
        let foreground = GetForegroundWindow();
        foreground != 0 && GetAncestor(window_at(point), 2) == foreground
    }
}
pub(crate) fn clipped_bounds(r: platform::Rect, screen: platform::Rect) -> bool {
    r.right > r.left
        && r.bottom > r.top
        && screen.right > screen.left
        && screen.bottom > screen.top
        && (r.left > screen.left + 2
            || r.top > screen.top + 2
            || r.right < screen.right - 2
            || r.bottom < screen.bottom - 2)
}
pub(crate) fn is_clipped() -> bool {
    unsafe {
        let mut r = platform::Rect::default();
        GetClipCursor(&mut r) != 0 && clipped_bounds(r, platform::virtual_screen())
    }
}
pub(crate) fn now_ms() -> u64 {
    unsafe { GetTickCount64() }
}
pub(crate) fn covers_screen(
    bounds: platform::Rect,
    screen: platform::Rect,
    point: (i32, i32),
) -> bool {
    bounds.right > bounds.left
        && bounds.bottom > bounds.top
        && screen.right > screen.left
        && screen.bottom > screen.top
        && bounds.left <= screen.left + 2
        && bounds.top <= screen.top + 2
        && bounds.right >= screen.right - 2
        && bounds.bottom >= screen.bottom - 2
        && point.0 >= screen.left
        && point.0 < screen.right
        && point.1 >= screen.top
        && point.1 < screen.bottom
}
pub(crate) fn cursor_is_visible() -> bool {
    let mut cursor = CursorInfo {
        size: std::mem::size_of::<CursorInfo>() as u32,
        flags: 0,
        cursor: 0,
        point: Point::default(),
    };
    unsafe { GetCursorInfo(&mut cursor) != 0 && cursor.flags & 1 != 0 }
}
pub(crate) fn reveal_input_blocked() -> bool {
    is_clipped() || foreground_fullscreen(platform::cursor_position())
}
pub(crate) fn foreground_fullscreen(point: (i32, i32)) -> bool {
    unsafe {
        let foreground = GetForegroundWindow();
        if foreground == 0 || foreground == GetShellWindow() {
            return false;
        }
        let mut bounds = platform::Rect::default();
        if platform::GetWindowRect(foreground, &mut bounds) == 0 {
            return false;
        }
        let Some(monitor) = platform::window_monitor_bounds(foreground) else {
            return false;
        };
        if !covers_screen(bounds, monitor, point) {
            return false;
        }
        let mut class = [0u16; 64];
        let length = GetClassNameW(foreground, class.as_mut_ptr(), 64);
        length <= 0 || !matches!(
            String::from_utf16_lossy(&class[..length as usize]).as_str(),
            "Progman" | "WorkerW" | "Shell_TrayWnd"
        )
    }
}
#[cfg(test)]
mod fullscreen_tests {
    use super::*;

    #[test]
    fn fullscreen_requires_the_whole_monitor_under_the_pointer() {
        let screen = platform::Rect {
            left: -1920,
            top: 0,
            right: 0,
            bottom: 1080,
        };
        assert!(covers_screen(screen, screen, (-960, 540)));
        assert!(!covers_screen(screen, screen, (960, 540)));
        assert!(!covers_screen(screen, screen, (0, 540)));
        let maximized = platform::Rect {
            bottom: 1040,
            ..screen
        };
        assert!(!covers_screen(maximized, screen, (-960, 540)));
    }

    #[test]
    fn pointer_lock_excludes_an_unrestricted_desktop_and_rounding_tolerance() {
        let desktop = platform::Rect {
            left: -1920,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        assert!(!clipped_bounds(desktop, desktop));
        assert!(!clipped_bounds(
            platform::Rect {
                left: -1918,
                ..desktop
            },
            desktop,
        ));
        assert!(clipped_bounds(
            platform::Rect { left: 0, ..desktop },
            desktop,
        ));
    }

    #[cfg(feature = "full")]
    #[test]
    fn note_mouse_activate_only_activates_editable_canvas_and_add_todo() {
        let zones = crate::media::NoteActivatableZones {
            add_todo: (68, 10, 62, 28),
            body: (0, 48, 282, 180),
            corner_cutout: (268, 216, 24, 24),
            todo_boxes: vec![(14, 90, 28, 28)],
        };
        assert!(zones.should_activate(90, 20)); // + 待办
        assert!(zones.should_activate(120, 100)); // 正文
        assert!(!zones.should_activate(24, 20)); // 标题拖动区
        assert!(!zones.should_activate(150, 20)); // A- 按钮
        assert!(!zones.should_activate(24, 100)); // 待办复选框
        assert!(!zones.should_activate(275, 225)); // 右下角缩放手柄
        assert!(!zones.should_activate(285, 100)); // 右边缘缩放条
        assert!(!zones.should_activate(120, 232)); // 底边缘缩放条
    }
}
static DESKTOP_HOST: AtomicIsize = AtomicIsize::new(0);

pub(crate) fn invalidate_desktop_host() {
    DESKTOP_HOST.store(0, Ordering::Release);
}

unsafe fn desktop_host() -> Handle {
    let cached = DESKTOP_HOST.load(Ordering::Acquire);
    if cached != 0
        && unsafe { FindWindowExW(cached, 0, desktop_view_class_wide().as_ptr(), null()) } != 0
    {
        return cached;
    }
    unsafe extern "system" fn visit(w: Handle, data: isize) -> i32 {
        let view = unsafe { FindWindowExW(w, 0, desktop_view_class_wide().as_ptr(), null()) };
        if view != 0 {
            unsafe { *(data as *mut Handle) = w };
            return 0;
        }
        1
    }
    let mut desktop = 0;
    unsafe { EnumWindows(Some(visit), &mut desktop as *mut Handle as isize) };
    DESKTOP_HOST.store(desktop, Ordering::Release);
    desktop
}

/// Retain a normal widget directly above the desktop host, below application windows.
pub(crate) fn place_widget_on_desktop(window: Handle) {
    unsafe {
        let desktop = desktop_host();
        if desktop != 0 {
            let above = GetWindow(desktop, 3);
            if above != 0 && above != window {
                platform::SetWindowPos(window, above, 0, 0, 0, 0, 1 | 2 | 0x10);
            }
        }
    }
}

struct InputWake;

impl Drop for InputWake {
    fn drop(&mut self) {
        use platform::scheduling::Target;
        if !widgets_unseen() {
            #[cfg(feature = "full")]
            Target::Pointer.notify_input();
            Target::Ui.notify_input();
        }
    }
}

unsafe extern "system" fn mouse_hook(code: i32, wparam: usize, lparam: isize) -> isize {
    if code >= 0 {
        let event = &*(lparam as *const MouseHook);
        let message = wparam as u32;
        let point = (event.point.x, event.point.y);
        let physical = event.flags & 1 == 0;
        if message == 0x200 {
            #[cfg(feature = "full")]
            if let Ok(mut trail) = TRAIL_MOTION.try_lock() {
                if trail.len() >= 256 {
                    trail.pop_front();
                }
                trail.push_back((point, std::time::Instant::now()));
            }
            // A move never owns or suppresses a button. Signal the presenter
            // before other hooks, and prefer a redundant UI wake to blocking.
            use platform::scheduling::Target;
            if !widgets_unseen() {
                #[cfg(feature = "full")]
                Target::Pointer.notify_input();
                let menu = physical && MENU_MOUSE.try_lock().map_or(true, |mut routing| {
                    routing.reconcile(message, event.data, platform::key_down);
                    routing.menu_has_press()
                });
                if menu
                    || (physical && crate::ui::wants_mouse_move(point))
                    || INPUT.get().is_some_and(RevealInput::wants_mouse_move)
                    || crate::runtime::should_wake_ui_on_move(point)
                {
                    Target::Ui.notify_input();
                }
            }
            return CallNextHookEx(0, code, wparam, lparam);
        }
        let route = if physical {
            let hit = crate::ui::menu_hit(point);
            let captured = crate::ui::menu_pointer_owned();
            MENU_MOUSE
                .lock()
                .map(|mut routing| {
                    routing.reconcile(message, event.data, platform::key_down);
                    routing.route(message, event.data, hit, captured)
                })
                .unwrap_or(MouseRoute::Reveal)
        } else {
            MouseRoute::Reveal
        };
        let _wake = InputWake;
        if route == MouseRoute::Menu {
            // Menus are real local windows. Let their normal input/polling run;
            // only their queued wheel handler needs hook suppression.
            if crate::ui::handle_mouse(message, event.data, point) {
                return 1;
            }
            return CallNextHookEx(0, code, wparam, lparam);
        }
        if !physical && crate::ui::handle_mouse(message, event.data, point) {
            return 1;
        }
        let swallowed = INPUT
            .get()
            .is_some_and(|input| input.handle_mouse(message, event.flags, event.data, point));
        if physical {
            if let Ok(mut routing) = MENU_MOUSE.lock() {
                routing.revealed(message, event.data, swallowed);
            }
        }
        if swallowed {
            return 1;
        }
        #[cfg(feature = "full")]
        if physical && message == 0x20a {
            let note = NOTE_WHEEL_TARGET.load(Ordering::Acquire);
            if note != 0 && window_at(point) == note {
                let delta = (event.data >> 16) as u16 as i16 as i32;
                // Post to the same window queue as clicks, keyboard and IME.
                let packed = (point.0 as u16 as isize) | ((point.1 as u16 as isize) << 16);
                if platform::PostMessageW(
                    note,
                    0x20a,
                    ((delta as u16 as usize) << 16) | if platform::key_down(0x11) { 8 } else { 0 },
                    packed,
                ) != 0
                {
                    return 1;
                }
            }
        }
    }
    CallNextHookEx(0, code, wparam, lparam)
}
unsafe extern "system" fn keyboard_hook(code: i32, wparam: usize, lparam: isize) -> isize {
    if code >= 0 {
        let _wake = InputWake;
        let event = &*(lparam as *const KeyHook);
        let down = matches!(wparam, 0x100 | 0x104);
        let own = event.extra == 0x4d525645;
        if down
            && !own
            && event.flags & 0x10 == 0
            && !(0x10..=0x12).contains(&event.key)
            && !(0xa0..=0xa5).contains(&event.key)
        {
            LAST_KEY.store(now_ms(), Ordering::Relaxed);
        }
        #[cfg(feature = "full")]
        if !own && event.flags & 0x10 == 0 {
            if let Ok(mut queue) = KEY_EVENTS.lock() {
                if queue.len() < 512 {
                    queue.push_back(KeyEvent {
                        key: event.key as u16,
                        down,
                        shortcut_held: platform::key_down(0x11)
                            || platform::key_down(0x12)
                            || platform::key_down(0x5b)
                            || platform::key_down(0x5c),
                        now: now_ms() as f64 / 1000.0,
                    });
                }
            }
        }
        // A menu can open while the isolated activation key is still held.
        // Reveal must receive that key's release before menu navigation filters it.
        if INPUT
            .get()
            .is_some_and(|input| input.handle_key(event.key, down, own))
        {
            return 1;
        }
        if !own && crate::ui::handle_key(event.key, down) {
            return 1;
        }
    }
    CallNextHookEx(0, code, wparam, lparam)
}
/// A worker may enter its loop only after a live host accepts its startup.
/// On timeout dropping the receiver cancels even a late readiness send.
/// Never join an initializer that may still be blocked inside a driver.
pub(crate) fn start_worker<T: Send + 'static>(
    name: &str,
    timeout: Duration,
    run: impl FnOnce(mpsc::SyncSender<Result<T, String>>) + Send + 'static,
) -> Result<(T, thread::JoinHandle<()>), String> {
    let (tx, rx) = mpsc::sync_channel(0);
    let worker = thread::Builder::new()
        .name(name.into())
        .spawn(move || run(tx))
        .map_err(|e| e.to_string())?;
    let ready = rx
        .recv_timeout(timeout)
        .map_err(|e| format!("{name}: {e}"))??;
    Ok((ready, worker))
}

#[cfg(test)]
#[test]
fn timed_out_startup_rejects_late_activation_without_waiting_for_driver() {
    let (release, gate) = mpsc::channel();
    let (report, finished) = mpsc::channel();
    let result = start_worker(
        "test blocked initialization",
        Duration::from_millis(30),
        move |tx| {
            gate.recv_timeout(Duration::from_secs(5)).unwrap();
            report.send(tx.send(Ok(())).is_ok()).unwrap();
        },
    );
    assert!(result.is_err());
    release.send(()).unwrap();
    assert!(!finished.recv_timeout(Duration::from_secs(5)).unwrap());
    let (id, worker) = start_worker("test ready", Duration::from_secs(5), |tx| {
        tx.send(Ok(42)).unwrap()
    })
    .unwrap();
    assert_eq!(id, 42);
    worker.join().unwrap();
}

pub(crate) struct InputThread {
    id: u32,
    thread: Option<thread::JoinHandle<()>>,
}
impl InputThread {
    pub(crate) fn start(input: RevealInput) -> Result<Self, String> {
        let _ = INPUT.set(input);
        let (id, worker) = start_worker(
            "InterestingMouse input",
            Duration::from_secs(3),
            move |tx| unsafe {
                let id = GetCurrentThreadId();
                set_responsive_thread_priority("input");
                let mouse = SetWindowsHookExW(14, Some(mouse_hook), 0, 0);
                let keyboard = SetWindowsHookExW(13, Some(keyboard_hook), 0, 0);
                if mouse == 0 || keyboard == 0 {
                    if mouse != 0 {
                        UnhookWindowsHookEx(mouse);
                    }
                    if keyboard != 0 {
                        UnhookWindowsHookEx(keyboard);
                    }
                    let _ = tx.send(Err(format!(
                        "Input hook installation failed: {}",
                        GetLastError()
                    )));
                    return;
                }
                let mut message: platform::Message = std::mem::zeroed();
                platform::PeekMessageW(&mut message, 0, 0, 0, 0);
                // A timed-out starter drops its receiver. Never leave a late
                // worker intercepting input without a host to shut it down.
                if tx.send(Ok(id)).is_ok() {
                    while GetMessageW(&mut message, 0, 0, 0) > 0 {
                        platform::TranslateMessage(&message);
                        platform::DispatchMessageW(&message);
                    }
                }
                UnhookWindowsHookEx(mouse);
                UnhookWindowsHookEx(keyboard);
            },
        )?;
        Ok(Self {
            id,
            thread: Some(worker),
        })
    }
}
impl Drop for InputThread {
    fn drop(&mut self) {
        unsafe {
            PostThreadMessageW(self.id, 0x12, 0, 0);
        }
        if let Some(worker) = self.thread.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(feature = "full")]
mod cursor;
#[cfg(feature = "full")]
pub(crate) use cursor::CursorScope;
mod watchdog;
#[cfg(feature = "full")]
pub(crate) use watchdog::take_cursor_restored;
pub(crate) use watchdog::{signal_pointer_perf_alert, watchdog, Guard};
fn unique_mutex(name: &str, owned: bool, busy: &str) -> Result<Handle, String> {
    unsafe {
        let handle = CreateMutexW(null(), i32::from(owned), wide(name).as_ptr());
        if handle == 0 {
            return Err("Could not create single-instance mutex".into());
        }
        if GetLastError() == 183 {
            CloseHandle(handle);
            return Err(busy.into());
        }
        Ok(handle)
    }
}
#[link(name = "kernel32")]
extern "system" {
    fn ReleaseMutex(handle: Handle) -> i32;
}
pub(crate) struct SingleInstance {
    handle: Handle,
    legacy: Handle,
}
impl SingleInstance {
    pub(crate) fn acquire() -> Result<Self, String> {
        Ok(Self {
            handle: unique_mutex(
                "Local\\InterestingMouse.Rust.SingleInstance",
                false,
                "InterestingMouse Rust is already running",
            )?,
            legacy: 0,
        })
    }
    pub(crate) fn reserve_legacy_slot(&mut self) -> Result<(), String> {
        if self.legacy != 0 {
            return Ok(());
        }
        // Share the original application's single-instance contract. Whichever
        // version starts first excludes the other, including simultaneous logon tasks.
        self.legacy = unique_mutex(
            "Local\\InterestingMouse.SingleInstance.v1",
            true,
            "旧版 InterestingMouse 尚未退出；请先从旧版托盘退出并恢复光标。",
        )?;
        Ok(())
    }
}
impl Drop for SingleInstance {
    fn drop(&mut self) {
        unsafe {
            if self.legacy != 0 {
                ReleaseMutex(self.legacy);
                CloseHandle(self.legacy);
            }
            if self.handle != 0 {
                CloseHandle(self.handle);
            }
        }
    }
}
#[cfg(test)]
mod instance_tests {
    use super::*;
    #[test]
    fn original_mutex_protocol_excludes_both_versions_and_releases_on_drop() {
        let name = format!(
            "Local\\InterestingMouse.Rust.Tests.Instance.{}",
            std::process::id()
        );
        let owner = SingleInstance {
            handle: 0,
            legacy: unique_mutex(&name, true, "busy").unwrap(),
        };
        assert!(unique_mutex(&name, true, "busy").is_err());
        drop(owner);
        let next = SingleInstance {
            handle: 0,
            legacy: unique_mutex(&name, true, "busy").unwrap(),
        };
        drop(next);
    }
}
pub(crate) fn legacy_running() -> bool {
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(2, 0);
        if snapshot == -1 {
            return false;
        }
        let mut entry: ProcessEntry = std::mem::zeroed();
        entry.size = std::mem::size_of::<ProcessEntry>() as u32;
        let mut any = Process32FirstW(snapshot, &mut entry) != 0;
        let mut found = false;
        while any {
            let name = String::from_utf16_lossy(
                &entry.name[..entry.name.iter().position(|v| *v == 0).unwrap_or(260)],
            );
            if name.eq_ignore_ascii_case("InterestingMouse.exe") {
                found = true;
                break;
            }
            any = Process32NextW(snapshot, &mut entry) != 0;
        }
        CloseHandle(snapshot);
        found
    }
}
pub(crate) fn running_applications() -> Vec<(String, String)> {
    unsafe extern "system" fn visit(window: Handle, data: isize) -> i32 {
        if IsWindowVisible(window) == 0 {
            return 1;
        }
        let mut title = [0u16; 512];
        let length = GetWindowTextW(window, title.as_mut_ptr(), 512);
        if length <= 0 {
            return 1;
        }
        let mut pid = 0;
        GetWindowThreadProcessId(window, &mut pid);
        let process = OpenProcess(0x1000, 0, pid);
        if process == 0 {
            return 1;
        }
        let mut path = [0u16; 32768];
        let mut count = path.len() as u32;
        if QueryFullProcessImageNameW(process, 0, path.as_mut_ptr(), &mut count) != 0 {
            let v = &mut *(data as *mut Vec<(String, String)>);
            let executable = String::from_utf16_lossy(&path[..count as usize]);
            if !v.iter().any(|(_, p)| p.eq_ignore_ascii_case(&executable)) {
                v.push((
                    String::from_utf16_lossy(&title[..length as usize]),
                    executable,
                ));
            }
        }
        CloseHandle(process);
        1
    }
    let mut apps = vec![];
    unsafe {
        EnumWindows(Some(visit), &mut apps as *mut _ as isize);
    }
    apps.sort();
    apps
}
pub(crate) fn open_file(owner: Option<isize>, image: bool, english: bool) -> Option<PathBuf> {
    use windows::{
        core::{PCWSTR, PWSTR},
        Win32::{
            Foundation::HWND,
            UI::Controls::Dialogs::{
                GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST,
                OPENFILENAMEW,
            },
        },
    };
    let mut file = [0u16; 32768];
    let filter = if image {
        if english {
            wide("Images\0*.png;*.jpg;*.jpeg;*.bmp;*.tif;*.tiff;*.gif\0\0")
        } else {
            wide("图片\0*.png;*.jpg;*.jpeg;*.bmp;*.tif;*.tiff;*.gif\0\0")
        }
    } else if english {
        wide("Applications\0*.exe\0\0")
    } else {
        wide("程序\0*.exe\0\0")
    };
    let title = if image {
        if english {
            wide("Import an Astra background photo")
        } else {
            wide("导入群星鼠标背景照片")
        }
    } else if english {
        wide("Choose application")
    } else {
        wide("选择程序")
    };
    let mut data = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: HWND(owner.unwrap_or(0) as _),
        lpstrFile: PWSTR(file.as_mut_ptr()),
        nMaxFile: file.len() as u32,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        lpstrTitle: PCWSTR(title.as_ptr()),
        Flags: OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    if unsafe { GetOpenFileNameW(&mut data) }.as_bool() {
        Some(PathBuf::from(String::from_utf16_lossy(
            &file[..file.iter().position(|c| *c == 0).unwrap_or(file.len())],
        )))
    } else {
        None
    }
}

fn current_sid() -> Result<String, String> {
    static SID: OnceLock<Result<String, String>> = OnceLock::new();
    SID.get_or_init(|| {
        let output = std::process::Command::new("whoami.exe")
            .args(["/user", "/fo", "csv", "/nh"])
            .creation_flags(0x08000000)
            .output()
            .map_err(|e| e.to_string())?;
        let text = String::from_utf8_lossy(&output.stdout);
        let sid = text
            .split(',')
            .nth(1)
            .ok_or("Cannot read current user SID")?
            .trim()
            .trim_matches('"')
            .to_owned();
        if output.status.success() && sid.starts_with("S-1-") {
            Ok(sid)
        } else {
            Err("Cannot determine startup principal".into())
        }
    })
    .clone()
}
pub(crate) fn startup_name() -> Result<String, String> {
    Ok(format!("InterestingMouse-Rust-Startup-{}", current_sid()?))
}
pub(crate) fn startup_state() -> Result<Option<bool>, String> {
    startup::state(&startup_name()?).map_err(|e| format!("无法读取开机启动任务。{e}"))
}
pub(crate) fn startup_enabled() -> Result<bool, String> {
    Ok(startup_state()?.unwrap_or(false))
}
pub(crate) fn toggle_startup(data: &Path) -> Result<(), String> {
    set_startup(!startup_enabled()?, data)
}
pub(crate) mod startup;
pub(crate) fn set_startup(enabled: bool, data: &Path) -> Result<(), String> {
    let path = std::env::current_exe().map_err(|e| e.to_string())?;
    let name = startup_name()?;
    let mut command = std::process::Command::new("schtasks.exe");
    command.creation_flags(0x08000000);
    if !enabled {
        let output = command
            .args(["/Delete", "/TN", &name, "/F"])
            .output()
            .map_err(|e| e.to_string())?;
        return if output.status.success() {
            Ok(())
        } else {
            Err(String::from_utf8_lossy(&output.stderr).into())
        };
    }
    let sid = current_sid()?;
    let xml = startup::document(&path, data, &sid);
    std::fs::create_dir_all(data).map_err(|e| e.to_string())?;
    let task = data.join("rust-startup-task.xml");
    std::fs::write(&task, startup::encoded(&xml)).map_err(|e| e.to_string())?;
    let output = command
        .args(["/Create", "/TN", &name, "/XML"])
        .arg(task)
        .arg("/F")
        .output()
        .map_err(|e| e.to_string())?;
    if output.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).into())
    }
}

pub(crate) fn wait_for_process_exit(pid: u32, timeout_ms: u32) -> Result<(), String> {
    unsafe {
        let handle = OpenProcess(0x0010_0000, 0, pid);
        if handle == 0 {
            let err = std::io::Error::last_os_error();
            return if err.raw_os_error() == Some(87) {
                Ok(())
            } else {
                Err(err.to_string())
            };
        }
        let result = WaitForSingleObject(handle, timeout_ms);
        CloseHandle(handle);
        match result {
            0 => Ok(()),
            258 => Err(format!("等待进程 {pid} 退出超时，请检查托盘或任务管理器。")),
            _ => Err(format!("无法确认进程 {pid} 是否退出。")),
        }
    }
}

pub(crate) fn request_exit() -> Result<(), String> {
    unsafe {
        let window =
            platform::FindWindowW(wide("InterestingMouse.Rust.Controller").as_ptr(), null());
        if window == 0 {
            return Ok(());
        }
        let mut pid = 0;
        GetWindowThreadProcessId(window, &mut pid);
        if pid == 0 || platform::PostMessageW(window, 0x10, 0, 0) == 0 {
            return Err("无法发送退出请求。".into());
        }
        wait_for_process_exit(pid, 8000)
    }
}

pub(crate) fn sibling_edition_path(target_exe_name: &str) -> Option<PathBuf> {
    let current = std::env::current_exe().ok()?;
    let sibling = current.parent()?.join(target_exe_name);
    sibling.is_file().then_some(sibling)
}

pub(crate) fn spawn_sibling_edition(
    target_exe: &Path,
    data: &Path,
    switching: bool,
) -> Result<(), String> {
    let working_dir = target_exe.parent().unwrap_or_else(|| Path::new("."));
    // CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW; try breakaway first so job-owned dev runners don't reap the sibling.
    for flags in [0x0900_0200u32, 0x0800_0200u32] {
        let mut command = std::process::Command::new(target_exe);
        // Rollback starts after releasing the mutex. It must not wait for the
        // user to dismiss the failed instance's error dialog.
        if switching {
            command
                .args(["--switch-edition", "--wait-exit"])
                .arg(std::process::id().to_string());
        }
        if command
            .current_dir(working_dir)
            .arg("--data-dir")
            .arg(data)
            .creation_flags(flags)
            .spawn()
            .is_ok()
        {
            return Ok(());
        }
    }
    Err(format!("Failed to start {}", target_exe.display()))
}
use std::os::windows::process::CommandExt;

pub fn error_dialog(message: &str) {
    error_dialog_owned(None, "InterestingMouse Rust", message);
}
pub(crate) fn error_dialog_owned(owner: Option<isize>, title: &str, message: &str) {
    use windows::{
        core::PCWSTR,
        Win32::{
            Foundation::HWND,
            UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK},
        },
    };
    unsafe {
        MessageBoxW(
            owner.map(|h| HWND(h as _)),
            PCWSTR(wide(message).as_ptr()),
            PCWSTR(wide(title).as_ptr()),
            MB_OK | MB_ICONERROR,
        );
    }
}
pub(crate) fn info_dialog(message: &str) {
    use windows::{
        core::PCWSTR,
        Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONINFORMATION, MB_OK},
    };
    unsafe {
        MessageBoxW(
            None,
            PCWSTR(wide(message).as_ptr()),
            PCWSTR(wide("InterestingMouse Rust").as_ptr()),
            MB_OK | MB_ICONINFORMATION,
        );
    }
}

pub(crate) static TRAY_EVENTS: AtomicU8 = AtomicU8::new(0);
const TRAY_CREATED: u8 = 1;
const TRAY_POSITION_CHANGED: u8 = 2;
fn taskbar_created() -> u32 {
    static MESSAGE: OnceLock<u32> = OnceLock::new();
    *MESSAGE.get_or_init(|| unsafe {
        windows::Win32::UI::WindowsAndMessaging::RegisterWindowMessageW(windows::core::PCWSTR(
            wide("TaskbarCreated").as_ptr(),
        ))
    })
}
pub(crate) struct TrayIcon {
    data: windows::Win32::UI::Shell::NOTIFYICONDATAW,
    icon: Handle,
    registered: bool,
}
impl TrayIcon {
    pub(crate) fn warn(&self, title: &str, message: &str) {
        if !self.registered {
            return;
        }
        use windows::Win32::UI::Shell::{Shell_NotifyIconW, NIF_INFO, NIIF_WARNING, NIM_MODIFY};
        let mut notification = self.data;
        notification.uFlags = NIF_INFO;
        notification.dwInfoFlags = NIIF_WARNING;
        let title = wide(title);
        let message = wide(message);
        let title_len = title.len().min(notification.szInfoTitle.len() - 1);
        let message_len = message.len().min(notification.szInfo.len() - 1);
        notification.szInfoTitle[..title_len].copy_from_slice(&title[..title_len]);
        notification.szInfo[..message_len].copy_from_slice(&message[..message_len]);
        let _ = unsafe { Shell_NotifyIconW(NIM_MODIFY, &notification) };
    }

    pub(crate) fn handle_shell_events(&mut self, events: u8) {
        if events == 0 || (self.registered && events & TRAY_CREATED == 0) {
            return;
        }
        use windows::Win32::UI::Shell::{Shell_NotifyIconW, NIM_ADD, NIM_MODIFY};
        self.registered = unsafe {
            Shell_NotifyIconW(NIM_ADD, &self.data).as_bool()
                // TaskbarCreated can also mean a DPI change with the icon still present.
                || Shell_NotifyIconW(NIM_MODIFY, &self.data).as_bool()
        };
        crate::diagnostics::line(&format!(
            "TRAY_REGISTER success={} shell_events={events}; failure_waits_for_shell_event",
            self.registered
        ));
    }
    pub(crate) fn new(window: Handle, icon_path: &Path) -> Result<Self, String> {
        Self::with_tip(window, icon_path, "更有趣的鼠标 · Rust")
    }
    pub(crate) fn with_tip(
        window: Handle,
        icon_path: &Path,
        tooltip: &str,
    ) -> Result<Self, String> {
        let taskbar_message = taskbar_created();
        use windows::{
            core::PCWSTR,
            Win32::{
                Foundation::{HINSTANCE, HWND},
                UI::{Shell::*, WindowsAndMessaging::*},
            },
        };
        unsafe {
            // Explorer runs below this application's elevated integrity level.
            // Allow only its taskbar-created notification on this controller window.
            if let Err(error) = ChangeWindowMessageFilterEx(
                HWND(window as *mut c_void),
                taskbar_message,
                MSGFLT_ALLOW,
                None,
            ) {
                crate::diagnostics::line(&format!("TRAY_MESSAGE_FILTER error={error}"));
            }
            let icon = LoadImageW(
                Some(HINSTANCE(null_mut())),
                PCWSTR(wide(&icon_path.to_string_lossy()).as_ptr()),
                IMAGE_ICON,
                32,
                32,
                LR_LOADFROMFILE,
            )
            .map_err(|e| e.to_string())?;
            let mut data = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: HWND(window as *mut c_void),
                uID: 1,
                uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
                uCallbackMessage: 0x8001,
                hIcon: HICON(icon.0),
                ..Default::default()
            };
            let tip = wide(tooltip);
            let tip_len = tip.len().min(data.szTip.len());
            data.szTip[..tip_len].copy_from_slice(&tip[..tip_len]);
            let mut tray = Self {
                data,
                icon: icon.0 as isize,
                registered: false,
            };
            // Login can precede shell readiness. On failure, wait for shell events.
            tray.handle_shell_events(TRAY_CREATED);
            Ok(tray)
        }
    }
}
#[cfg(test)]
mod tray_tests {
    use super::*;

    #[test]
    #[ignore = "Elevated test; requires a separate non-elevated sender and TRAY_PROBE_DIR"]
    fn elevated_tray_receives_shell_notification() {
        let directory = PathBuf::from(std::env::var_os("TRAY_PROBE_DIR").unwrap());
        let window = platform::LayeredWindow::with_proc(
            "InterestingMouse.TrayIntegrity.Test",
            true,
            controller_proc,
        )
        .unwrap();
        let message = taskbar_created();
        std::fs::write(
            directory.join("before-filter.txt"),
            format!("{} {message}", window.hwnd),
        )
        .unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        while !directory.join("baseline-done.txt").exists() {
            assert!(
                std::time::Instant::now() < deadline,
                "Sender did not complete baseline"
            );
            assert!(platform::pump_messages());
            thread::sleep(Duration::from_millis(100));
        }
        let icon = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/app-icon.ico");
        let tray = TrayIcon::new(window.hwnd, &icon).unwrap();
        assert!(tray.registered);
        TRAY_EVENTS.store(0, Ordering::Release);
        std::fs::write(
            directory.join("after-filter.txt"),
            format!("{} {message}", window.hwnd),
        )
        .unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        loop {
            assert!(platform::pump_messages());
            if TRAY_EVENTS.load(Ordering::Acquire) & TRAY_CREATED != 0 {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "Shell notification was not received"
            );
            thread::sleep(Duration::from_millis(100));
        }
        drop(tray);
        drop(window);
    }

    #[test]
    #[ignore = "Requires the Windows notification area; briefly creates a test tray icon"]
    fn tray_registration_waits_for_shell_events_and_recovers() {
        let icon = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/app-icon.ico");
        let mut tray = TrayIcon::new(0, &icon).unwrap();
        assert!(!tray.registered, "Invalid window must fail registration");
        assert_ne!(tray.icon, 0);

        let window = platform::LayeredWindow::with_proc(
            "InterestingMouse.TrayEvents.Test",
            true,
            controller_proc,
        )
        .unwrap();
        tray.data.hWnd = windows::Win32::Foundation::HWND(window.hwnd as *mut c_void);
        // A valid shell/window alone must not cause polling-based recovery.
        for _ in 0..1000 {
            tray.handle_shell_events(0);
        }
        assert!(!tray.registered);
        // Exercise real window-message dispatch, without moving or activating anything.
        TRAY_EVENTS.store(0, Ordering::Release);
        unsafe {
            let mut position = windows::Win32::UI::WindowsAndMessaging::WINDOWPOS::default();
            windows::Win32::UI::WindowsAndMessaging::SendMessageW(
                tray.data.hWnd,
                windows::Win32::UI::WindowsAndMessaging::WM_WINDOWPOSCHANGING,
                None,
                Some(windows::Win32::Foundation::LPARAM(
                    (&mut position as *mut _) as isize,
                )),
            );
        }
        assert_eq!(TRAY_EVENTS.load(Ordering::Acquire), TRAY_POSITION_CHANGED);
        tray.handle_shell_events(TRAY_EVENTS.swap(0, Ordering::AcqRel));
        assert!(tray.registered);
        // Duplicate taskbar notifications must also handle an already-present icon.
        tray.handle_shell_events(TRAY_CREATED);
        assert!(tray.registered);
        unsafe {
            assert!(windows::Win32::UI::Shell::Shell_NotifyIconW(
                windows::Win32::UI::Shell::NIM_DELETE,
                &tray.data,
            )
            .as_bool());
        }
        // No polling / position-event work after success, even if the test removed the icon.
        tray.handle_shell_events(TRAY_POSITION_CHANGED);
        unsafe {
            assert!(!windows::Win32::UI::Shell::Shell_NotifyIconW(
                windows::Win32::UI::Shell::NIM_MODIFY,
                &tray.data,
            )
            .as_bool());
            platform::PostMessageW(window.hwnd, taskbar_created(), 0, 0);
        }
        assert!(platform::pump_messages());
        tray.handle_shell_events(TRAY_EVENTS.swap(0, Ordering::AcqRel));
        assert!(tray.registered);
        unsafe {
            assert!(windows::Win32::UI::Shell::Shell_NotifyIconW(
                windows::Win32::UI::Shell::NIM_DELETE,
                &tray.data,
            )
            .as_bool());
        }
        drop(tray);
        drop(window);
    }
}
impl Drop for TrayIcon {
    fn drop(&mut self) {
        unsafe {
            let _ = windows::Win32::UI::Shell::Shell_NotifyIconW(
                windows::Win32::UI::Shell::NIM_DELETE,
                &self.data,
            );
            let _ = windows::Win32::UI::WindowsAndMessaging::DestroyIcon(
                windows::Win32::UI::WindowsAndMessaging::HICON(self.icon as *mut c_void),
            );
        }
    }
}
const CANCEL_HUNG_REVEAL: u32 = 0x8002;
pub(crate) unsafe extern "system" fn controller_proc(
    window: Handle,
    message: u32,
    wparam: usize,
    lparam: isize,
) -> isize {
    use windows::Win32::UI::WindowsAndMessaging::{WM_ENDSESSION, WM_QUERYENDSESSION};
    if message != 0 && message == taskbar_created() {
        TRAY_EVENTS.fetch_or(TRAY_CREATED, Ordering::Release);
    } else if message == windows::Win32::UI::WindowsAndMessaging::WM_WINDOWPOSCHANGING {
        // Explorer's startup also changes top-level window positions (PowerToys uses
        // this notification when the initial tray registration precedes shell readiness).
        TRAY_EVENTS.fetch_or(TRAY_POSITION_CHANGED, Ordering::Release);
    }
    if message == CANCEL_HUNG_REVEAL {
        if let Some(input) = INPUT.get() {
            input.cancel();
        }
        return 0;
    }
    if message == 0x8001 && (lparam as u32 == 0x205 || lparam as u32 == 0x7b) {
        TRAY_REQUEST.store(true, Ordering::Release);
        return 0;
    }
    if message == 0x2b1 {
        if matches!(wparam, 2 | 4 | 7) {
            SESSION_LOCKED.store(true, Ordering::Release);
        } else if matches!(wparam, 8 | 3 | 1) {
            SESSION_LOCKED.store(false, Ordering::Release);
            CURSOR_SCHEME_REVISION.fetch_add(1, Ordering::Release);
        }
        if matches!(wparam, 1..=4 | 7 | 8) {
            // The release may have gone to the other desktop. Handle a lock
            // and reconnect even if both arrive during a single UI frame.
            *MENU_MOUSE.lock().unwrap_or_else(|e| e.into_inner()) = MenuMouseRouting::new();
            if let Some(input) = INPUT.get() {
                input.set_suspended(true);
                if !session_locked() {
                    input.set_suspended(false);
                }
            }
        }
    }
    if message == 0x218 && wparam == 0x8013 && lparam != 0 {
        let setting = lparam as *const u8;
        let guid = std::ptr::read_unaligned(setting.cast::<windows::core::GUID>());
        let length = std::ptr::read_unaligned(setting.add(16).cast::<u32>());
        if guid == CONSOLE_DISPLAY && length >= 4 {
            DISPLAY_OFF.store(
                std::ptr::read_unaligned(setting.add(20).cast::<u32>()) == 0,
                Ordering::Release,
            );
        }
    }
    if message == 0x218 && matches!(wparam, 7 | 18) {
        CURSOR_SCHEME_REVISION.fetch_add(1, Ordering::Release);
        DESKTOP_CHANGED.store(true, Ordering::Release);
    }
    if matches!(message, 0x1a | 0x7e | 0x02e0) {
        DESKTOP_CHANGED.store(true, Ordering::Release);
        CURSOR_SCHEME_REVISION.fetch_add(1, Ordering::Release);
    }
    if matches!(message, 0x1a | 0x7e | 0x02e0 | 0x218 | 0x2b1) {
        platform::scheduling::Target::Pointer.notify();
    }
    if message == 0x10 {
        crate::diagnostics::set_exit_reason(2);
        crate::diagnostics::line("EXIT_REQUEST source=WM_CLOSE");
        platform::PostQuitMessage(0);
        return 0;
    }
    if message == WM_QUERYENDSESSION || (message == WM_ENDSESSION && wparam != 0) {
        save_before_session_end(window, message == WM_ENDSESSION);
    }
    if message == WM_QUERYENDSESSION {
        return 1;
    }
    if message == WM_ENDSESSION && wparam != 0 {
        crate::diagnostics::set_exit_reason(3);
        crate::diagnostics::line(&format!(
            "EXIT_REQUEST source=WM_ENDSESSION flags=0x{lparam:x}"
        ));
    }
    platform::default_proc(window, message, wparam, lparam)
}

#[cfg(test)]
#[test]
#[ignore = "test-owned window on a private Windows desktop"]
fn session_change_drops_orphaned_menu_press() {
    let _desktop = crate::reveal::private_test_desktop();
    let w =
        platform::LayeredWindow::with_proc("IM.Test.SessionReset", true, controller_proc).unwrap();
    assert_eq!(
        MENU_MOUSE.lock().unwrap().route(0x201, 0, true, false),
        MouseRoute::Menu
    );
    unsafe {
        controller_proc(w.hwnd, 0x2b1, 7, 0);
        assert!(session_locked());
        controller_proc(w.hwnd, 0x2b1, 8, 0);
    }
    assert!(!session_locked());
    assert_eq!(
        MENU_MOUSE.lock().unwrap().route(0x207, 0, false, false),
        MouseRoute::Reveal
    );
}
