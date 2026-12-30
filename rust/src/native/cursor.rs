//! Source-faithful application cursor classification and native pointer lease.
use super::*;
use crate::pointer::fingerprint::{self, Fingerprint, KindStabilizer, SplitterContinuity};
mod slots;
#[repr(C)]
#[derive(Default)]
struct IconInfo {
    icon: i32,
    hot_x: u32,
    hot_y: u32,
    mask: Handle,
    color: Handle,
}
#[repr(C)]
#[derive(Default)]
struct BitmapObject {
    kind: i32,
    width: i32,
    height: i32,
    width_bytes: i32,
    planes: u16,
    bits_pixel: u16,
    pixels: *mut c_void,
}
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
struct Identity {
    hot_x: u32,
    hot_y: u32,
    width: i32,
    height: i32,
}
#[link(name = "user32")]
extern "system" {
    fn GetIconInfo(cursor: Handle, info: *mut IconInfo) -> i32;
    fn LoadImageW(
        instance: Handle,
        name: *const u16,
        kind: u32,
        width: i32,
        height: i32,
        flags: u32,
    ) -> Handle;
    fn DestroyCursor(cursor: Handle) -> i32;
}
#[link(name = "gdi32")]
extern "system" {
    fn GetObjectW(object: Handle, size: i32, data: *mut c_void) -> i32;
}
#[link(name = "kernel32")]
extern "system" {
    fn ExpandEnvironmentStringsW(source: *const u16, target: *mut u16, length: u32) -> u32;
}
#[link(name = "advapi32")]
extern "system" {
    fn RegGetValueW(
        key: Handle,
        subkey: *const u16,
        value: *const u16,
        flags: u32,
        kind: *mut u32,
        data: *mut c_void,
        size: *mut u32,
    ) -> i32;
}
#[link(name = "gdiplus")]
extern "system" {
    fn GdipCreateBitmapFromScan0(
        width: i32,
        height: i32,
        stride: i32,
        format: i32,
        pixels: *mut u8,
        bitmap: *mut *mut c_void,
    ) -> i32;
    fn GdipGetImageGraphicsContext(image: *mut c_void, graphics: *mut *mut c_void) -> i32;
    fn GdipGetDC(graphics: *mut c_void, dc: *mut Handle) -> i32;
    fn GdipReleaseDC(graphics: *mut c_void, dc: Handle) -> i32;
    fn GdipDeleteGraphics(graphics: *mut c_void) -> i32;
    fn GdipDisposeImage(image: *mut c_void) -> i32;
}
fn identity(cursor: Handle) -> Identity {
    unsafe {
        let mut icon = IconInfo::default();
        if cursor == 0 || GetIconInfo(cursor, &mut icon) == 0 {
            return Identity::default();
        }
        let handle = if icon.color != 0 {
            icon.color
        } else {
            icon.mask
        };
        let mut object = BitmapObject::default();
        let read = handle != 0
            && GetObjectW(
                handle,
                std::mem::size_of::<BitmapObject>() as i32,
                &mut object as *mut _ as *mut c_void,
            ) != 0;
        let value = Identity {
            hot_x: icon.hot_x,
            hot_y: icon.hot_y,
            width: if read { object.width } else { 0 },
            height: if !read {
                0
            } else if icon.color != 0 {
                object.height
            } else {
                object.height / 2
            },
        };
        if icon.mask != 0 {
            DeleteObject(icon.mask);
        }
        if icon.color != 0 {
            DeleteObject(icon.color);
        }
        value
    }
}
/// Match the source's Bitmap(32bppArgb)/GetHdc/ReleaseHdc path exactly. A raw
/// DIB DrawIconEx can leave different alpha bytes and invalidate fixed hashes.
fn capture(cursor: Handle, side: usize, inset: i32, size: i32) -> Option<Vec<u32>> {
    if cursor == 0 {
        return None;
    }
    let _init = platform::Canvas::new(1, 1).ok()?;
    let mut pixels = vec![fingerprint::BACKGROUND; side * side];
    unsafe {
        let (mut bitmap, mut graphics) = (null_mut(), null_mut());
        if GdipCreateBitmapFromScan0(
            side as i32,
            side as i32,
            side as i32 * 4,
            0x0026200a,
            pixels.as_mut_ptr().cast(),
            &mut bitmap,
        ) != 0
        {
            return None;
        }
        if GdipGetImageGraphicsContext(bitmap, &mut graphics) != 0 {
            GdipDisposeImage(bitmap);
            return None;
        }
        let mut dc = 0;
        let acquired = GdipGetDC(graphics, &mut dc) == 0;
        let success = acquired && DrawIconEx(dc, inset, inset, cursor, size, size, 0, 0, 3) != 0;
        if acquired {
            GdipReleaseDC(graphics, dc);
        }
        GdipDeleteGraphics(graphics);
        GdipDisposeImage(bitmap);
        success.then_some(pixels)
    }
}
fn fingerprint(cursor: Handle) -> Option<Fingerprint> {
    fingerprint::from_argb(&capture(cursor, 48, 8, 32)?, 48, 48).ok()
}
fn scheme_cursor(name: &str) -> Handle {
    unsafe {
        let mut bytes = 0u32;
        let key = 0x80000001u32 as i32 as isize;
        let subkey = wide("Control Panel\\Cursors");
        let value = wide(name);
        let flags = 0x10000006;
        if RegGetValueW(
            key,
            subkey.as_ptr(),
            value.as_ptr(),
            flags,
            null_mut(),
            null_mut(),
            &mut bytes,
        ) != 0
            || bytes < 2
            || bytes > 131072
        {
            return 0;
        }
        let mut raw = vec![0u16; (bytes as usize + 1) / 2];
        if RegGetValueW(
            key,
            subkey.as_ptr(),
            value.as_ptr(),
            flags,
            null_mut(),
            raw.as_mut_ptr().cast(),
            &mut bytes,
        ) != 0
        {
            return 0;
        }
        let text =
            String::from_utf16_lossy(&raw[..raw.iter().position(|v| *v == 0).unwrap_or(raw.len())]);
        let trimmed = wide(text.trim().trim_matches('"'));
        let length = ExpandEnvironmentStringsW(trimmed.as_ptr(), null_mut(), 0);
        if length == 0 || length > 32768 {
            return 0;
        }
        let mut expanded = vec![0u16; length as usize];
        if ExpandEnvironmentStringsW(trimmed.as_ptr(), expanded.as_mut_ptr(), length) == 0 {
            return 0;
        }
        let path = String::from_utf16_lossy(
            &expanded[..expanded
                .iter()
                .position(|c| *c == 0)
                .unwrap_or(expanded.len())],
        );
        if !Path::new(&path).is_file() {
            return 0;
        }
        LoadImageW(0, expanded.as_ptr(), 2, 0, 0, 0x10 | 0x40)
    }
}
#[derive(Clone, Copy)]
struct Classification {
    identity: Identity,
    kind: CursorKind,
}
pub struct CursorScope {
    handles: HashMap<Handle, CursorKind>,
    references: Vec<(CursorKind, Fingerprint)>,
    classified: HashMap<Handle, Classification>,
    recency: VecDeque<Handle>,
    last_classified: Handle,
    last: CursorKind,
    stabilizer: KindStabilizer,
    splitter: SplitterContinuity,
    splitter_position: Option<(i32, i32)>,
    splitter_validated: f64,
    hidden: bool,
    initialized: bool,
    lease: PathBuf,
    lease_owned: bool,
    scheme_revision: u64,
    slots: slots::SystemSlots,
    shell: slots::ShellDetector,
    recovered_at: f64,
}
impl CursorScope {
    fn read_references() -> (HashMap<Handle, CursorKind>, Vec<(CursorKind, Fingerprint)>) {
        let mut handles = HashMap::new();
        let mut references = fingerprint::framework_references();
        for id in [
            32512, 32513, 32514, 32515, 32516, 32642, 32643, 32644, 32645, 32646, 32648, 32649,
            32650, 32651, 32671, 32672,
        ] {
            unsafe {
                let handle = LoadCursorW(0, id as usize as *const u16);
                if handle == 0 {
                    continue;
                }
                if let Some(kind) = CursorKind::from_system_id(id) {
                    handles.insert(handle, kind);
                    if let Some(f) = fingerprint(handle) {
                        references.push((
                            if kind == CursorKind::Link {
                                CursorKind::CustomLink
                            } else {
                                kind
                            },
                            f,
                        ));
                    }
                }
            }
        }
        for (name, kind) in [
            ("NWPen", CursorKind::Handwriting),
            ("Pin", CursorKind::LocationSelect),
            ("Person", CursorKind::PersonSelect),
            ("Zoom-in", CursorKind::Magnifier),
            ("Zoom-out", CursorKind::Magnifier),
            ("Grab", CursorKind::Grab),
            ("Grabbing", CursorKind::Grabbing),
        ] {
            let handle = scheme_cursor(name);
            if handle != 0 {
                if let Some(f) = fingerprint(handle) {
                    references.push((kind, f));
                }
                unsafe {
                    DestroyCursor(handle);
                }
            }
        }
        (handles, references)
    }
    pub fn new(data: &Path) -> Self {
        let (handles, references) = Self::read_references();
        Self {
            handles,
            references,
            classified: HashMap::new(),
            recency: VecDeque::new(),
            last_classified: 0,
            last: CursorKind::None,
            stabilizer: KindStabilizer::default(),
            splitter: SplitterContinuity::default(),
            splitter_position: None,
            splitter_validated: 0.0,
            hidden: false,
            initialized: false,
            lease: data.join("rust-cursor-lease.json"),
            lease_owned: false,
            scheme_revision: CURSOR_SCHEME_REVISION.load(Ordering::Acquire),
            slots: slots::SystemSlots::new(),
            shell: slots::ShellDetector::default(),
            recovered_at: f64::NEG_INFINITY,
        }
    }
    fn classify(&mut self, cursor: Handle) -> CursorKind {
        if cursor == 0 {
            return CursorKind::None;
        }
        let switched = self.last_classified != cursor;
        self.last_classified = cursor;
        let cached = self.classified.get(&cursor).copied();
        let actual = if switched || cached.is_none() {
            Some(identity(cursor))
        } else {
            None
        };
        if let Some(cached) = cached {
            if actual.is_none_or(|i| i == cached.identity) {
                self.recency.retain(|&h| h != cursor);
                self.recency.push_front(cursor);
                return cached.kind;
            }
            self.classified.remove(&cursor);
            self.recency.retain(|&h| h != cursor);
        }
        let mut kind = fingerprint(cursor)
            .map(|f| fingerprint::classify(&f, &self.references))
            .unwrap_or(CursorKind::None);
        if kind == CursorKind::None {
            if let Some(pixels) = capture(cursor, 128, 16, 96) {
                kind = fingerprint::axis_divider(&pixels, 128, 128);
            }
        }
        while self.classified.len() >= 64 {
            if let Some(old) = self.recency.pop_back() {
                self.classified.remove(&old);
            } else {
                break;
            }
        }
        self.classified.insert(
            cursor,
            Classification {
                identity: actual.unwrap_or_else(|| identity(cursor)),
                kind,
            },
        );
        self.recency.push_front(cursor);
        kind
    }
    pub fn read(&mut self, standard: bool, hover_pending: bool) -> (CursorKind, bool) {
        let revision = CURSOR_SCHEME_REVISION.load(Ordering::Acquire);
        if revision != self.scheme_revision {
            let (handles, references) = Self::read_references();
            self.handles = handles;
            self.references = references;
            self.classified.clear();
            self.recency.clear();
            self.last_classified = 0;
            self.scheme_revision = revision;
            self.slots.invalidate();
            self.sync_slots();
            self.recovered_at = f64::NEG_INFINITY;
        }
        let mut info = CursorInfo {
            size: std::mem::size_of::<CursorInfo>() as u32,
            flags: 0,
            cursor: 0,
            point: Point::default(),
        };
        let success = unsafe { GetCursorInfo(&mut info) != 0 };
        let now = now_ms() as f64 / 1000.0;
        // A splitter that hasn't made it to the screen must not get the
        // 32 ms exit grace period. That could turn a fly-by into a dwell.
        let is_splitter =
            !hover_pending && matches!(self.last, CursorKind::SplitWe | CursorKind::SplitNs);
        if !success {
            let point = platform::cursor_position();
            let kind = if self.hidden && is_splitter {
                self.splitter
                    .resolve(self.last, CursorKind::None, false, now)
            } else {
                CursorKind::None
            };
            self.last = self.stabilizer.update(kind, point, true);
            return (self.last, self.last != CursorKind::None);
        }
        if info.flags & 1 == 0 {
            self.last = CursorKind::None;
            self.splitter.reset();
            return (CursorKind::None, false);
        }
        let point = (info.point.x, info.point.y);
        let conclusive = info.cursor != 0;
        if self.hidden && is_splitter {
            let moved = self.splitter_position != Some(point);
            let switched = self.last_classified != info.cursor;
            let interval = if self.splitter.frequent() {
                1.0 / 120.0
            } else {
                1.0 / 20.0
            };
            if !moved && !switched && now - self.splitter_validated < interval {
                return (self.last, true);
            }
            self.splitter_validated = now;
        }
        if !self.handles.contains_key(&info.cursor) && now - self.recovered_at >= 0.25 {
            self.recovered_at = now;
            self.slots.refresh();
            self.sync_slots();
        }
        let mut kind = self
            .handles
            .get(&info.cursor)
            .copied()
            .unwrap_or_else(|| self.classify(info.cursor));
        if self.hidden && is_splitter {
            kind = self.splitter.resolve(self.last, kind, conclusive, now)
        } else {
            self.splitter.reset()
        }
        if matches!(kind, CursorKind::SplitWe | CursorKind::SplitNs) {
            self.splitter_position = Some(point)
        } else {
            self.splitter_position = None
        }
        // Apps may update their cursor after the last mouse move. The standard
        // theme now filters short changes by time instead of freezing the
        // previous kind indefinitely at a stationary point.
        self.last = self
            .stabilizer
            .update(kind, point, !standard && !hover_pending);
        (self.last, true)
    }
    fn sync_slots(&mut self) {
        self.handles.retain(|_, kind| !slots::supported(*kind));
        self.handles.extend(self.slots.known());
    }
    pub fn shell_surface_at(&mut self, point: (i32, i32), overlay: Handle) -> bool {
        self.shell.update(point, overlay, now_ms() as f64 / 1000.0)
    }
    pub fn follow_standard_arrow(
        &mut self,
        frame: &crate::pointer::PointerFrame,
        dpi: u32,
        redraw: bool,
    ) -> Result<bool, String> {
        // A private cursor can look identical to the arrow. Replacing the
        // shared handle would have no effect on that application's cursor.
        let mut info = CursorInfo {
            size: std::mem::size_of::<CursorInfo>() as u32,
            flags: 0,
            cursor: 0,
            point: Point::default(),
        };
        if unsafe { GetCursorInfo(&mut info) } == 0 || info.flags & 1 == 0 {
            return Ok(false);
        }
        self.ensure_lease()?;
        let revision = self.slots.revision;
        let installed = self.slots.update_arrow(info.cursor, frame, dpi, redraw)?;
        if revision != self.slots.revision {
            self.sync_slots();
        }
        Ok(installed)
    }
    pub fn update_system_cursor(
        &mut self,
        kind: CursorKind,
        shape: CursorKind,
        prime: bool,
        frame: &crate::pointer::PointerFrame,
        dpi: u32,
        dt: f64,
    ) -> Result<bool, String> {
        if !slots::supported(kind) {
            return Ok(false);
        }
        let mut info = CursorInfo {
            size: std::mem::size_of::<CursorInfo>() as u32,
            flags: 0,
            cursor: 0,
            point: Point::default(),
        };
        if unsafe { GetCursorInfo(&mut info) } == 0 || info.flags & 1 == 0 || info.cursor == 0 {
            return Ok(false);
        }
        if !self.handles.contains_key(&info.cursor) {
            self.slots.refresh();
            self.sync_slots();
            if !self.handles.contains_key(&info.cursor) {
                return Ok(false);
            }
        }
        self.ensure_lease()?;
        let result =
            self.slots
                .update(kind, shape, prime, frame, dpi, now_ms() as f64 / 1000.0, dt);
        self.sync_slots();
        result
    }
    pub fn restore_system_slots(&mut self) {
        self.slots.restore();
        self.sync_slots();
        self.clear_restored_lease();
    }
    /// The watchdog only reveals the native cursor while this process is alive.
    /// Preserve slot ownership and fingerprints; no system scheme was reloaded.
    pub fn resume_after_watchdog(&mut self) {
        self.hidden = false;
    }
    pub fn hide(&mut self) -> Result<(), String> {
        if self.hidden {
            return Ok(());
        }
        unsafe {
            if !self.initialized {
                if MagInitialize() == 0 {
                    return Err("Magnification API initialization failed".into());
                }
                self.initialized = true;
            }
            self.ensure_lease()?;
            if MagShowSystemCursor(0) == 0 {
                return Err("Could not hide native cursor".into());
            }
            self.hidden = true;
            Ok(())
        }
    }
    pub fn show(&mut self) {
        if self.hidden {
            unsafe {
                if MagShowSystemCursor(1) != 0 {
                    self.hidden = false;
                }
            }
        }
        self.splitter.reset();
        self.splitter_position = None;
        self.clear_restored_lease();
    }
    fn clear_restored_lease(&mut self) {
        if self.lease_owned && !self.hidden && !self.slots.modified {
            match std::fs::remove_file(&self.lease) {
                Ok(()) => self.lease_owned = false,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    self.lease_owned = false
                }
                Err(_) => {}
            }
        }
    }
    fn ensure_lease(&mut self) -> Result<(), String> {
        if self.lease_owned {
            return Ok(());
        }
        // Publish ownership before changing any global cursor state. Replacing
        // atomically leaves the watchdog a readable PID if this process dies,
        // and a held lease needs no per-frame disk writes.
        let temporary = self
            .lease
            .with_extension(format!("{}.tmp", std::process::id()));
        std::fs::write(
            &temporary,
            serde_json::to_vec(&serde_json::json!({"pid":std::process::id()})).unwrap(),
        )
        .map_err(|e| e.to_string())?;
        let result = platform::replace_file(&temporary, &self.lease);
        if result.is_err() {
            let _ = std::fs::remove_file(&temporary);
        }
        result?;
        self.lease_owned = true;
        Ok(())
    }
}
impl Drop for CursorScope {
    fn drop(&mut self) {
        self.show();
        self.restore_system_slots();
        if self.initialized {
            unsafe {
                MagUninitialize();
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn watchdog_ownership_is_atomic_and_survives_unfinished_restore() {
        use std::os::windows::fs::OpenOptionsExt;
        let directory = std::env::temp_dir().join(format!(
            "interesting-rust-cursor-lease-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&directory).unwrap();
        let mut scope = CursorScope::new(&directory);
        scope.ensure_lease().unwrap();
        // A held lease is reused even when the file cannot be replaced. A new
        // publication must fail before any global cursor mutation and preserve
        // the previous complete record for the watchdog.
        let reader = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&scope.lease)
            .unwrap();
        scope.ensure_lease().unwrap();
        scope.lease_owned = false;
        assert!(scope.ensure_lease().is_err());
        let owner: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&scope.lease).unwrap()).unwrap();
        assert_eq!(owner["pid"].as_u64(), Some(std::process::id() as u64));
        drop(reader);
        scope.ensure_lease().unwrap();
        scope.hidden = true;
        scope.clear_restored_lease();
        let retained = scope.lease.exists();
        // Reset the simulated state before assertions/Drop: this test never
        // initializes Magnification or changes the real system pointer.
        scope.hidden = false;
        assert!(retained);
        scope.clear_restored_lease();
        assert!(!scope.lease.exists());
        drop(scope);
        std::fs::remove_dir(directory).unwrap();
    }
    #[test]
    fn watchdog_visibility_recovery_preserves_live_slot_ownership() {
        let mut scope = CursorScope::new(Path::new("."));
        let handles = scope.handles.clone();
        scope.hidden = true;
        scope.slots.modified = true;
        scope.lease_owned = true;
        scope.resume_after_watchdog();
        let state = (scope.hidden, scope.slots.modified, scope.lease_owned);
        let same_handles = scope.handles == handles;
        // Only simulated ownership: prevent Drop from touching the real cursor,
        // even if an assertion below fails.
        scope.hidden = false;
        scope.slots.modified = false;
        scope.lease_owned = false;
        assert_eq!(state, (false, true, true));
        assert!(same_handles);
    }
    #[test]
    fn capturing_a_system_cursor_does_not_change_or_install_it() {
        let handle = unsafe { LoadCursorW(0, 32512usize as *const u16) };
        assert_ne!(handle, 0);
        let f = fingerprint(handle).unwrap();
        assert_eq!(f.signature.len(), 576);
        // A shared system slot may be transparent. Pixel contrast is checked
        // on a known opaque, private cursor in the slots tests.
        assert_eq!(handle, unsafe { LoadCursorW(0, 32512usize as *const u16) });
        let id = identity(handle);
        assert!(id.width > 0 && id.height > 0);
    }
    #[test]
    fn cache_has_source_capacity_and_invalid_handles_stay_unknown() {
        let mut scope = CursorScope::new(Path::new("."));
        assert_eq!(scope.classify(0), CursorKind::None);
        for handle in 1..100 {
            scope.classify(handle);
        }
        assert_eq!(scope.classified.len(), 64);
        assert_eq!(scope.recency.len(), 64);
    }
    #[test]
    fn switched_cursor_identity_invalidates_a_recycled_handle() {
        let handle = unsafe { LoadCursorW(0, 32512usize as *const u16) };
        let mut scope = CursorScope::new(Path::new("."));
        let actual = scope.classify(handle);
        let cached = scope.classified.get_mut(&handle).unwrap();
        cached.identity.hot_x = u32::MAX;
        cached.kind = if actual == CursorKind::Magnifier {
            CursorKind::No
        } else {
            CursorKind::Magnifier
        };
        scope.last_classified = 0;
        assert_eq!(scope.classify(handle), actual);
        assert_eq!(scope.classified[&handle].identity, identity(handle));
    }
}
