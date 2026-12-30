//! The shell's ten cursor slots and the desktop's single shared arrow.
use super::*;
use crate::pointer::PointerFrame;
#[repr(C)]
struct V5 {
    size: u32,
    width: i32,
    height: i32,
    planes: u16,
    bits: u16,
    compression: u32,
    image: u32,
    x: i32,
    y: i32,
    used: u32,
    important: u32,
    red: u32,
    green: u32,
    blue: u32,
    alpha: u32,
    color_space: u32,
    endpoints: [i32; 9],
    gamma: [u32; 3],
    intent: u32,
    profile: u32,
    profile_size: u32,
    reserved: u32,
}
#[link(name = "user32")]
extern "system" {
    fn GetDC(window: Handle) -> Handle;
    fn ReleaseDC(window: Handle, dc: Handle) -> i32;
    fn CreateIconIndirect(info: *const IconInfo) -> Handle;
    fn SetSystemCursor(cursor: Handle, id: u32) -> i32;
    fn GetDpiForSystem() -> u32;
    fn WindowFromPoint(point: Point) -> Handle;
    fn GetAncestor(window: Handle, kind: u32) -> Handle;
}
#[link(name = "gdi32")]
extern "system" {
    fn CreateBitmap(width: i32, height: i32, planes: u32, bits: u32, data: *const c_void)
        -> Handle;
}
#[link(name = "kernel32")]
extern "system" {
    fn GetModuleHandleW(name: *const u16) -> Handle;
    fn GetProcAddress(module: Handle, name: *const u8) -> *mut c_void;
}
type Scaling = unsafe extern "system" fn(u32) -> u32;
type Band = unsafe extern "system" fn(Handle, *mut u32) -> i32;
fn scaling_api() -> Option<Scaling> {
    static API: OnceLock<Option<Scaling>> = OnceLock::new();
    *API.get_or_init(|| unsafe {
        let address = GetProcAddress(
            GetModuleHandleW(wide("user32.dll").as_ptr()),
            b"SetThreadCursorCreationScaling\0".as_ptr(),
        );
        if address.is_null() {
            None
        } else {
            Some(std::mem::transmute::<*mut c_void, Scaling>(address))
        }
    })
}
fn band_api() -> Option<Band> {
    static API: OnceLock<Option<Band>> = OnceLock::new();
    *API.get_or_init(|| unsafe {
        let address = GetProcAddress(
            GetModuleHandleW(wide("user32.dll").as_ptr()),
            b"GetWindowBand\0".as_ptr(),
        );
        if address.is_null() {
            None
        } else {
            Some(std::mem::transmute::<*mut c_void, Band>(address))
        }
    })
}
struct ScalingGuard {
    api: Option<Scaling>,
    previous: u32,
    pub factor: f64,
}
impl ScalingGuard {
    fn new(dpi: u32) -> Self {
        let api = scaling_api();
        let previous = api.map(|f| unsafe { f(dpi) }).unwrap_or(0);
        let factor = if previous != 0 || dpi == 0 {
            1.0
        } else {
            let system = unsafe { GetDpiForSystem() };
            if system == 0 {
                1.0
            } else {
                system as f64 / dpi as f64
            }
        };
        Self {
            api,
            previous,
            factor,
        }
    }
}
impl Drop for ScalingGuard {
    fn drop(&mut self) {
        if self.previous != 0 {
            if let Some(f) = self.api {
                unsafe {
                    f(self.previous);
                }
            }
        }
    }
}
pub(super) struct OwnedCursor(Handle);
impl Drop for OwnedCursor {
    fn drop(&mut self) {
        if self.0 != 0 {
            unsafe {
                DestroyCursor(self.0);
            }
        }
    }
}
fn straight_bottom_up(frame: &PointerFrame) -> Vec<u8> {
    let mut output = vec![0; frame.pixels.len()];
    for y in 0..frame.height as usize {
        for x in 0..frame.width as usize {
            let src = &frame.pixels[(y * frame.width as usize + x) * 4..][..4];
            let dst = &mut output
                [((frame.height as usize - 1 - y) * frame.width as usize + x) * 4..][..4];
            let a = src[3] as u32;
            dst[3] = src[3];
            if a > 0 {
                for k in 0..3 {
                    dst[k] = ((src[k] as u32 * 255 + a / 2) / a).min(255) as u8;
                }
            }
        }
    }
    output
}
fn create(
    pixels: &[u8],
    width: u32,
    height: u32,
    hot_x: i32,
    hot_y: i32,
) -> Result<OwnedCursor, String> {
    if width == 0 || height == 0 || pixels.len() < width as usize * height as usize * 4 {
        return Err("Invalid system cursor bitmap".into());
    }
    let header = V5 {
        size: 124,
        width: width as i32,
        height: height as i32,
        planes: 1,
        bits: 32,
        compression: 3,
        image: width * height * 4,
        x: 0,
        y: 0,
        used: 0,
        important: 0,
        red: 0x00ff0000,
        green: 0x0000ff00,
        blue: 0x000000ff,
        alpha: 0xff000000,
        color_space: 0,
        endpoints: [0; 9],
        gamma: [0; 3],
        intent: 0,
        profile: 0,
        profile_size: 0,
        reserved: 0,
    };
    unsafe {
        let screen = GetDC(0);
        if screen == 0 {
            return Err("System cursor GetDC failed".into());
        }
        let mut bits = null_mut();
        // The shared binding accepts BITMAPINFO and its V5 header superset.
        let color =
            platform::CreateDIBSection(screen, (&header as *const V5).cast(), 0, &mut bits, 0, 0);
        ReleaseDC(0, screen);
        if color == 0 || bits.is_null() {
            if color != 0 {
                DeleteObject(color);
            }
            return Err("System cursor colour DIB failed".into());
        }
        let mask_bytes = vec![0u8; (((width + 15) / 16) * 2 * height) as usize];
        let mask = CreateBitmap(
            width as i32,
            height as i32,
            1,
            1,
            mask_bytes.as_ptr().cast(),
        );
        if mask == 0 {
            DeleteObject(color);
            return Err("System cursor mask failed".into());
        }
        std::ptr::copy_nonoverlapping(
            pixels.as_ptr(),
            bits.cast(),
            width as usize * height as usize * 4,
        );
        let cursor = CreateIconIndirect(&IconInfo {
            icon: 0,
            hot_x: hot_x.clamp(0, width as i32 - 1) as u32,
            hot_y: hot_y.clamp(0, height as i32 - 1) as u32,
            mask,
            color,
        });
        DeleteObject(mask);
        DeleteObject(color);
        if cursor == 0 {
            Err("CreateIconIndirect failed".into())
        } else {
            Ok(OwnedCursor(cursor))
        }
    }
}
#[derive(Clone, Copy)]
struct Slot {
    kind: CursorKind,
    id: u32,
    current: Handle,
    previous: Handle,
}
impl Slot {
    fn refresh(&mut self) -> bool {
        let current = unsafe { LoadCursorW(0, self.id as usize as *const u16) };
        if current == 0 || current == self.current {
            return false;
        }
        self.previous = self.current;
        self.current = current;
        true
    }
    fn install(&mut self, mut cursor: OwnedCursor) -> bool {
        unsafe {
            if SetSystemCursor(cursor.0, self.id) == 0 {
                return false;
            }
        }
        cursor.0 = 0;
        let previous = self.current;
        self.refresh();
        self.previous = previous;
        true
    }
}
pub(super) fn supported(kind: CursorKind) -> bool {
    matches!(
        kind,
        CursorKind::Normal
            | CursorKind::Busy
            | CursorKind::BackgroundBusy
            | CursorKind::Text
            | CursorKind::Link
            | CursorKind::Move
            | CursorKind::ResizeNwSe
            | CursorKind::ResizeNeSw
            | CursorKind::ResizeWe
            | CursorKind::ResizeNs
    )
}
pub(super) fn should_update(
    visible: CursorKind,
    shape: CursorKind,
    slot: CursorKind,
    prime: bool,
) -> bool {
    let isolated = |k| matches!(k, CursorKind::Link | CursorKind::Move);
    if isolated(slot) {
        return slot == visible;
    }
    if isolated(visible) {
        return slot == CursorKind::Normal;
    }
    if visible.is_loading() {
        return slot == CursorKind::Normal || slot.is_loading();
    }
    if shape.is_loading() || prime {
        return true;
    }
    !slot.is_loading()
}
pub(super) struct SystemSlots {
    slots: Vec<Slot>,
    pub modified: bool,
    primed: bool,
    pub revision: u64,
    last: Option<PointerFrame>,
    last_kind: CursorKind,
    last_shape: CursorKind,
    last_dpi: u32,
    last_at: f64,
    arrow_dpi: Option<u32>,
}
impl SystemSlots {
    pub fn new() -> Self {
        let mut slots = vec![];
        for (kind, id) in [
            (CursorKind::Normal, 32512),
            (CursorKind::Busy, 32514),
            (CursorKind::BackgroundBusy, 32650),
            (CursorKind::Text, 32513),
            (CursorKind::Link, 32649),
            (CursorKind::Move, 32646),
            (CursorKind::ResizeNwSe, 32642),
            (CursorKind::ResizeNeSw, 32643),
            (CursorKind::ResizeWe, 32644),
            (CursorKind::ResizeNs, 32645),
        ] {
            let mut slot = Slot {
                kind,
                id,
                current: 0,
                previous: 0,
            };
            slot.refresh();
            slots.push(slot)
        }
        Self {
            slots,
            modified: false,
            primed: false,
            revision: 0,
            last: None,
            last_kind: CursorKind::None,
            last_shape: CursorKind::None,
            last_dpi: 0,
            last_at: f64::NEG_INFINITY,
            arrow_dpi: None,
        }
    }
    pub fn known(&self) -> impl Iterator<Item = (Handle, CursorKind)> + '_ {
        self.slots
            .iter()
            .flat_map(|s| [(s.previous, s.kind), (s.current, s.kind)])
            .filter(|(h, _)| *h != 0)
    }
    pub fn refresh(&mut self) {
        let mut changed = false;
        for s in &mut self.slots {
            changed |= s.refresh()
        }
        if changed {
            self.revision += 1;
            self.arrow_dpi = None;
            self.primed = false;
            self.last = None
        }
    }
    pub fn invalidate(&mut self) {
        self.arrow_dpi = None;
        self.last = None;
        self.primed = false;
        self.refresh()
    }
    pub fn restore(&mut self) {
        if self.modified && unsafe { SystemParametersInfoW(0x57, 0, null_mut(), 0) } != 0 {
            self.modified = false;
            self.invalidate();
        }
    }
    /// Windows owns position. Only replace OCR_NORMAL when its pixels change.
    /// The shell path below also primes other shapes and has a separate cadence.
    pub fn update_arrow(
        &mut self,
        active: Handle,
        frame: &PointerFrame,
        dpi: u32,
        redraw: bool,
    ) -> Result<bool, String> {
        let Some(slot) = self
            .slots
            .iter_mut()
            .find(|s| s.kind == CursorKind::Normal && active != 0 && s.current == active)
        else {
            return Ok(false);
        };
        if !redraw && self.arrow_dpi == Some(dpi) {
            return Ok(true);
        }
        let density = ScalingGuard::new(dpi);
        let scaled;
        let frame = if (density.factor - 1.0).abs() > 0.0001 {
            scaled = crate::pointer::rescale_system_frame(frame, density.factor)?;
            &scaled
        } else {
            frame
        };
        let cursor = create(
            &straight_bottom_up(frame),
            frame.width,
            frame.height,
            frame.hotspot_x,
            frame.hotspot_y,
        )?;
        if !slot.install(cursor) {
            return Err("Could not install the standard arrow".into());
        }
        self.modified = true;
        self.last = None;
        self.arrow_dpi = Some(dpi);
        self.revision += 1;
        Ok(true)
    }
    pub fn update(
        &mut self,
        kind: CursorKind,
        shape: CursorKind,
        prime: bool,
        frame: &PointerFrame,
        dpi: u32,
        now: f64,
        dt: f64,
    ) -> Result<bool, String> {
        if !supported(kind) {
            return Ok(false);
        }
        self.arrow_dpi = None;
        let state_changed = self.last_kind != kind
            || self.last_shape != shape
            || self.last_dpi != dpi
            || self.last.is_none();
        if !state_changed && !prime {
            if self.last.as_ref().is_some_and(|f| {
                f.width == frame.width
                    && f.height == frame.height
                    && f.hotspot_x == frame.hotspot_x
                    && f.hotspot_y == frame.hotspot_y
                    && f.pixels == frame.pixels
            }) {
                return Ok(true);
            }
            if now - self.last_at < 1.0 / 60.0 - dt * 7.0 / 16.0 {
                return Ok(true);
            }
        }
        let source_frame = frame;
        let density = ScalingGuard::new(dpi);
        let fallback;
        if (density.factor - 1.0).abs() > 0.0001 {
            fallback = crate::pointer::rescale_system_frame(frame, density.factor)?;
        } else {
            fallback = frame.clone();
        }
        let frame = &fallback;
        let mut pixels = straight_bottom_up(frame);
        let mut installed = true;
        for slot in &mut self.slots {
            if should_update(kind, shape, slot.kind, prime) {
                let cursor = create(
                    &pixels,
                    frame.width,
                    frame.height,
                    frame.hotspot_x,
                    frame.hotspot_y,
                )?;
                self.modified = true;
                if !slot.install(cursor) {
                    installed = false;
                    break;
                }
                if matches!(slot.kind, CursorKind::Link | CursorKind::Move) {
                    self.primed = false
                }
            }
        }
        if installed && kind == CursorKind::Normal && shape == CursorKind::Normal && !self.primed {
            for slot in self
                .slots
                .iter_mut()
                .filter(|s| matches!(s.kind, CursorKind::Link | CursorKind::Move))
            {
                let tag = if slot.kind == CursorKind::Link { 1 } else { 2 };
                let index = if tag < frame.width && frame.height >= 2 {
                    Some((((frame.height - 2) * frame.width + tag) * 4) as usize)
                } else {
                    None
                };
                let saved = index.map(|i| pixels[i..i + 4].to_vec());
                if let Some(i) = index {
                    pixels[i..i + 4].copy_from_slice(&[0, 0, 0, 1]);
                }
                let cursor = create(
                    &pixels,
                    frame.width,
                    frame.height,
                    frame.hotspot_x,
                    frame.hotspot_y,
                )?;
                if let (Some(i), Some(saved)) = (index, saved) {
                    pixels[i..i + 4].copy_from_slice(&saved);
                }
                self.modified = true;
                if !slot.install(cursor) {
                    installed = false;
                    break;
                }
            }
            self.primed = installed;
        }
        self.revision += 1;
        if installed {
            self.last = Some(source_frame.clone());
            self.last_kind = kind;
            self.last_shape = shape;
            self.last_dpi = dpi;
            self.last_at = now;
        }
        Ok(installed)
    }
}
pub(super) struct ShellDetector {
    point: Option<(i32, i32)>,
    window: Handle,
    root: Handle,
    pid: u32,
    answer: bool,
    at: f64,
}
impl Default for ShellDetector {
    fn default() -> Self {
        Self {
            point: None,
            window: 0,
            root: 0,
            pid: 0,
            answer: false,
            at: f64::NEG_INFINITY,
        }
    }
}
fn shell_name(name: &str) -> bool {
    [
        "StartMenuExperienceHost.exe",
        "SearchHost.exe",
        "ShellExperienceHost.exe",
        "ShellHost.exe",
        "TextInputHost.exe",
    ]
    .iter()
    .any(|n| name.eq_ignore_ascii_case(n))
}
fn band(window: Handle) -> Option<u32> {
    let f = band_api()?;
    let mut value = 0;
    unsafe { (f(window, &mut value) != 0).then_some(value) }
}
fn above(root: Handle, overlay: Handle) -> bool {
    unsafe {
        let mut window = GetWindow(overlay, 3);
        for _ in 0..64 {
            if window == 0 {
                return false;
            }
            if window == root {
                return true;
            }
            window = GetWindow(window, 3);
        }
        false
    }
}
impl ShellDetector {
    pub fn update(&mut self, point: (i32, i32), overlay: Handle, now: f64) -> bool {
        let due = now - self.at >= 0.25;
        let moved = self.point != Some(point);
        if !moved && !due {
            return self.answer;
        }
        self.point = Some(point);
        self.at = now;
        let window = unsafe {
            WindowFromPoint(Point {
                x: point.0,
                y: point.1,
            })
        };
        let root = if self.window == window {
            self.root
        } else {
            unsafe { GetAncestor(window, 2) }
        };
        let mut pid = 0;
        let thread = unsafe { GetWindowThreadProcessId(window, &mut pid) };
        if !due && self.root == root && self.pid == pid {
            return self.answer;
        }
        self.window = window;
        self.root = root;
        self.pid = pid;
        self.answer = false;
        if window == 0 || thread == 0 || pid == 0 {
            return false;
        }
        let root = if root == 0 { window } else { root };
        if band(root).zip(band(overlay)).is_some_and(|(r, o)| r > o) {
            self.answer = true;
        } else if pid != std::process::id() && above(root, overlay) {
            unsafe {
                platform::SetWindowPos(overlay, -1, 0, 0, 0, 0, 1 | 2 | 0x10);
            }
            self.answer = above(root, overlay);
        }
        if !self.answer {
            unsafe {
                let process = OpenProcess(0x1000, 0, pid);
                if process != 0 {
                    let mut path = [0u16; 32768];
                    let mut count = path.len() as u32;
                    if QueryFullProcessImageNameW(process, 0, path.as_mut_ptr(), &mut count) != 0 {
                        let text = String::from_utf16_lossy(&path[..count as usize]);
                        self.answer = Path::new(&text)
                            .file_name()
                            .is_some_and(|name| shell_name(&name.to_string_lossy()));
                    }
                    CloseHandle(process);
                }
            }
        }
        self.answer
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn opaque_cursor_fingerprint_has_visible_pixels_without_installing_it() {
        let pixels = [0u8, 0, 0, 255].repeat(32 * 32);
        let cursor = create(&pixels, 32, 32, 0, 0).unwrap();
        let before = identity(cursor.0);
        let f = fingerprint(cursor.0).unwrap();
        assert_eq!(f.signature.len(), 576);
        assert!(f.signature.iter().any(|&v| v > 100));
        assert_eq!(identity(cursor.0), before);
    }
    #[test]
    fn self_owned_cursor_preserves_rectangular_size_and_independent_hotspot() {
        let density = ScalingGuard::new(96);
        let f = PointerFrame {
            width: 21,
            height: 25,
            pixels: vec![0; 21 * 25 * 4],
            hotspot_x: 3,
            hotspot_y: 8,
        };
        let cursor = create(&straight_bottom_up(&f), 21, 25, 3, 8).unwrap();
        let id = identity(cursor.0);
        assert_eq!((id.width, id.height, id.hot_x, id.hot_y), (21, 25, 3, 8));
        drop(cursor);
        drop(density);
    }
    #[test]
    fn standard_arrow_accepts_only_the_active_shared_slot_and_reuses_unchanged_pixels() {
        let _context = crate::reveal::native::DpiContext::physical();
        let dpi = unsafe { GetDpiForSystem() };
        let mut slots = SystemSlots::new();
        let arrow = slots
            .slots
            .iter()
            .find(|s| s.kind == CursorKind::Normal)
            .unwrap()
            .current;
        let text = slots
            .slots
            .iter()
            .find(|s| s.kind == CursorKind::Text)
            .unwrap()
            .current;
        let frame = PointerFrame {
            width: 135,
            height: 135,
            hotspot_x: 67,
            hotspot_y: 67,
            pixels: vec![0; 135 * 135 * 4],
        };
        let _scaling = ScalingGuard::new(dpi);
        let private = create(&straight_bottom_up(&frame), 135, 135, 67, 67).unwrap();
        let id = identity(private.0);
        assert_eq!(
            (id.width, id.height, id.hot_x, id.hot_y),
            (135, 135, 67, 67)
        );
        assert_ne!(arrow, 0);
        assert_ne!(arrow, text);
        assert_ne!(arrow, private.0);
        slots.arrow_dpi = Some(dpi);
        for handle in [0, text, private.0] {
            assert!(!slots.update_arrow(handle, &frame, dpi, false).unwrap());
        }
        assert!(slots.update_arrow(arrow, &frame, dpi, false).unwrap());
        assert!(!slots.modified);
        slots.invalidate();
        assert!(slots.arrow_dpi.is_none());
    }
    #[test]
    fn straight_alpha_conversion_keeps_source_rounding_and_bottom_up_order() {
        let f = PointerFrame {
            width: 1,
            height: 2,
            pixels: vec![32, 64, 96, 128, 0, 0, 0, 0],
            hotspot_x: 0,
            hotspot_y: 0,
        };
        assert_eq!(straight_bottom_up(&f), [0, 0, 0, 0, 64, 128, 191, 128]);
    }
    #[test]
    fn isolated_slots_and_loading_planes_follow_source_contract() {
        assert!(should_update(
            CursorKind::Link,
            CursorKind::Link,
            CursorKind::Normal,
            false
        ));
        assert!(should_update(
            CursorKind::Link,
            CursorKind::Link,
            CursorKind::Link,
            false
        ));
        assert!(!should_update(
            CursorKind::Link,
            CursorKind::Link,
            CursorKind::Move,
            true
        ));
        assert!(!should_update(
            CursorKind::Link,
            CursorKind::Link,
            CursorKind::ResizeWe,
            true
        ));
        assert!(!should_update(
            CursorKind::Normal,
            CursorKind::Normal,
            CursorKind::Busy,
            false
        ));
        assert!(should_update(
            CursorKind::Normal,
            CursorKind::Normal,
            CursorKind::Busy,
            true
        ));
        assert!(!should_update(
            CursorKind::Busy,
            CursorKind::Busy,
            CursorKind::Text,
            false
        ));
    }
    #[test]
    fn shell_fallback_names_exclude_ordinary_explorer() {
        assert!(shell_name("textinputhost.EXE"));
        assert!(!shell_name("explorer.exe"));
        assert_eq!(std::mem::size_of::<V5>(), 124);
    }
}
