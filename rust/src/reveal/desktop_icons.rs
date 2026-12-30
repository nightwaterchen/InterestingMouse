//! Source-faithful Shell IFolderView2 drag; never treats an organizer's hidden layout as the desktop.
use super::{native, Point, Rect};
use std::{collections::HashSet, path::Path};
use windows::{
    core::{Interface, BSTR},
    Win32::{
        Foundation::{POINT, SIZE},
        System::{
            Com::{
                CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, IDispatch,
                IServiceProvider, CLSCTX_LOCAL_SERVER, COINIT_APARTMENTTHREADED,
            },
            Variant::VARIANT,
        },
        UI::Shell::*,
    },
};

struct Pidl(*mut Common::ITEMIDLIST);
impl Drop for Pidl {
    fn drop(&mut self) {
        unsafe {
            CoTaskMemFree(Some(self.0.cast()));
        }
    }
}
struct FolderView {
    _windows: IShellWindows,
    _dispatch: windows::Win32::System::Com::IDispatch,
    _browser: IShellBrowser,
    view: IShellView,
    folder: IFolderView2,
    window: isize,
}
impl FolderView {
    fn open() -> windows::core::Result<Self> {
        unsafe {
            let windows: IShellWindows =
                CoCreateInstance(&ShellWindows, None, CLSCTX_LOCAL_SERVER)?;
            let mut window = 0;
            let dispatch = windows.FindWindowSW(
                &VARIANT::from(0i32),
                &VARIANT::default(),
                SWC_DESKTOP,
                &mut window,
                SWFO_NEEDDISPATCH,
            )?;
            let service: IServiceProvider = dispatch.cast()?;
            let browser: IShellBrowser = service.QueryService(&SID_STopLevelBrowser)?;
            let view = browser.QueryActiveShellView()?;
            let folder: IFolderView2 = view.cast()?;
            Ok(Self {
                _windows: windows,
                _dispatch: dispatch,
                _browser: browser,
                view,
                folder,
                window: window as isize,
            })
        }
    }
    fn item(&self, index: i32) -> windows::core::Result<Pidl> {
        unsafe { Ok(Pidl(self.folder.Item(index)?)) }
    }
    fn layout(&self) -> windows::core::Result<(Point, Vec<Point>)> {
        unsafe {
            let mut spacing = POINT::default();
            self.folder.GetSpacing(&mut spacing)?;
            let count = self.folder.ItemCount(SVGIO_ALLVIEW)?;
            if !(0..=10000).contains(&count) || spacing.x <= 0 || spacing.y <= 0 {
                return Err(windows::core::Error::from_hresult(windows::core::HRESULT(
                    0x80004005u32 as i32,
                )));
            }
            let mut positions = vec![];
            for index in 0..count {
                let pidl = self.item(index)?;
                let p = self.folder.GetItemPosition(pidl.0)?;
                positions.push(Point { x: p.x, y: p.y });
            }
            Ok((
                Point {
                    x: spacing.x,
                    y: spacing.y,
                },
                positions,
            ))
        }
    }
    fn selected(&self) -> Vec<usize> {
        let mut selected = vec![];
        let mut after = -1;
        while let Ok(index) = unsafe { self.folder.GetSelectedItem(after) } {
            if index <= after {
                break;
            }
            selected.push(index as usize);
            after = index;
        }
        selected
    }
    fn select(&self, index: usize) -> bool {
        unsafe {
            let Ok(pidl) = self.item(index as i32) else {
                return false;
            };
            self.view.UIActivate(2).is_ok()
                && self.view.SelectItem(std::ptr::null(), 4).is_ok()
                && self.view.SelectItem(pidl.0, 1 | 0x10).is_ok()
        }
    }
    fn dual(&self) -> windows::core::Result<IShellFolderViewDual> {
        unsafe { self.view.GetItemObject::<IDispatch>(SVGIO_BACKGROUND)?.cast() }
    }
    fn desktop_item(&self, index: usize) -> Option<FolderItem> {
        unsafe {
            let item = self.folder.GetItem::<IShellItem>(index as i32).ok()?;
            let raw = item.GetDisplayName(SIGDN_PARENTRELATIVEPARSING).ok()?;
            let name = raw.to_string();
            CoTaskMemFree(Some(raw.0.cast()));
            let name = BSTR::from(name.ok()?);
            self.dual()
                .and_then(|dual| dual.Folder())
                .and_then(|folder| folder.ParseName(&name))
                .ok()
        }
    }
    fn invoke(&self, index: usize) -> bool {
        self.desktop_item(index)
            .is_some_and(|item| unsafe { item.InvokeVerb(&VARIANT::default()).is_ok() })
    }
    fn position(&self, items: &[usize], positions: &[Point]) -> bool {
        unsafe {
            let pidls: Vec<Pidl> = items
                .iter()
                .filter_map(|i| self.item(*i as i32).ok())
                .collect();
            if pidls.len() != items.len() {
                return false;
            }
            let pointers: Vec<*const Common::ITEMIDLIST> =
                pidls.iter().map(|p| p.0 as *const _).collect();
            let positions: Vec<POINT> =
                positions.iter().map(|p| POINT { x: p.x, y: p.y }).collect();
            if self
                .folder
                .SelectAndPositionItems(
                    items.len() as u32,
                    pointers.as_ptr(),
                    Some(positions.as_ptr()),
                    0x80,
                )
                .is_err()
            {
                return false;
            }
            let _ = self.view.SelectItem(std::ptr::null(), 4);
            for (i, p) in pointers.iter().enumerate() {
                let _ = self.view.SelectItem(*p, if i == 0 { 1 | 0x10 } else { 1 });
            }
            true
        }
    }
    fn snap(&self) -> bool {
        unsafe {
            self.folder
                .GetCurrentFolderFlags()
                .is_ok_and(|f| f & 4 != 0)
        }
    }
    fn icon_size(&self) -> i32 {
        unsafe {
            let (mut mode, mut size) = (FOLDERVIEWMODE::default(), 0);
            let _ = self.folder.GetViewModeAndIconSize(&mut mode, &mut size);
            size
        }
    }
    fn image(&self, index: usize, size: i32) -> Option<GhostImage> {
        unsafe {
            let item: IShellItem = self.folder.GetItem(index as i32).ok()?;
            let factory: IShellItemImageFactory = item.cast().ok()?;
            let bitmap = factory
                .GetImage(SIZE { cx: size, cy: size }, SIIGBF_RESIZETOFIT)
                .ok()?;
            use windows::Win32::Graphics::Gdi::*;
            let mut header = BITMAP::default();
            if GetObjectW(
                HGDIOBJ(bitmap.0),
                std::mem::size_of::<BITMAP>() as i32,
                Some((&mut header as *mut BITMAP).cast()),
            ) == 0
            {
                let _ = DeleteObject(HGDIOBJ(bitmap.0));
                return None;
            }
            let (w, h) = (header.bmWidth, header.bmHeight.abs());
            if w <= 0 || h <= 0 || w > 4096 || h > 4096 {
                let _ = DeleteObject(HGDIOBJ(bitmap.0));
                return None;
            }
            let mut pixels = vec![0u8; w as usize * h as usize * 4];
            let mut info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: 40,
                    biWidth: w,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    ..Default::default()
                },
                ..Default::default()
            };
            let dc = GetDC(None);
            let rows = GetDIBits(
                dc,
                bitmap,
                0,
                h as u32,
                Some(pixels.as_mut_ptr().cast()),
                &mut info,
                DIB_RGB_COLORS,
            );
            ReleaseDC(None, dc);
            let _ = DeleteObject(HGDIOBJ(bitmap.0));
            if rows != h {
                return None;
            }
            let any = pixels.chunks_exact(4).any(|p| p[3] != 0);
            let premul = pixels
                .chunks_exact(4)
                .all(|p| p[..3].iter().all(|c| *c <= p[3]));
            for p in pixels.chunks_exact_mut(4) {
                if !any {
                    p[3] = 255
                } else if !premul {
                    for c in 0..3 {
                        p[c] = (p[c] as u16 * p[3] as u16 / 255) as u8;
                    }
                }
            }
            Some(GhostImage {
                width: w as u32,
                height: h as u32,
                pixels,
            })
        }
    }
}
/// Delegate external launches to Explorer's desktop Shell so child apps run at
/// the user's normal desktop integrity level instead of inheriting elevation.
pub(crate) fn shell_execute(file: &str, directory: Option<&Path>) -> bool {
    let file = file.to_owned();
    let directory = directory.map(|d| d.as_os_str().to_string_lossy().into_owned());
    std::thread::spawn(move || unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let dir = directory
            .as_deref()
            .map(VARIANT::from)
            .unwrap_or_default();
        let ok = FolderView::open()
            .and_then(|view| view.dual())
            .and_then(|dual| dual.Application())
            .and_then(|app| app.cast::<IShellDispatch2>())
            .and_then(|shell| {
                shell.ShellExecute(
                    &BSTR::from(file.as_str()),
                    &VARIANT::default(),
                    &dir,
                    &VARIANT::default(),
                    &VARIANT::from(1i32),
                )
            })
            .is_ok();
        if com.is_ok() {
            CoUninitialize();
        }
        ok
    })
    .join()
    .unwrap_or(false)
}

/// The desktop's own messages take priority, including organizer subclasses.
/// Use the raw Shell layout only when that preferred route failed.
pub fn forward_shell_click(action: u32, screen: Point) -> bool {
    let Ok(view) = FolderView::open() else {
        return false;
    };
    let client = native::client_point(view.window, screen);
    let Ok((spacing, positions)) = view.layout() else {
        return false;
    };
    let Some(index) = find_item(client, spacing, &positions) else {
        return false;
    };
    if action == 3 {
        view.invoke(index)
    } else {
        view.select(index)
    }
}
#[derive(Clone)]
pub struct GhostImage {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}
pub struct Ghost<'a> {
    pub image: &'a GhostImage,
    pub x: i32,
    pub y: i32,
    pub opacity: f32,
}
pub struct DesktopDrag {
    view: FolderView,
    pub press: Point,
    offset: Point,
    spacing: Point,
    positions: Vec<Point>,
    pressed: usize,
    items: Vec<usize>,
    ghost: Option<GhostImage>,
    ghost_offset: Point,
    pub dragging: bool,
    last: Point,
}
impl DesktopDrag {
    pub fn try_press(list: isize, screen: Point) -> Option<Self> {
        unsafe {
            if list == 0 || native::IsWindowVisible(list) == 0 {
                return None;
            }
            let view = FolderView::open().ok()?;
            let client = native::client_point(view.window, screen);
            let (spacing, positions) = view.layout().ok()?;
            let list_count = native::send(list, 0x1004, 0, 0)? as usize;
            if list_count != positions.len() {
                return None;
            }
            let pressed = find_item(client, spacing, &positions)?;
            Some(Self {
                view,
                press: screen,
                offset: Point {
                    x: screen.x - client.x,
                    y: screen.y - client.y,
                },
                spacing,
                positions,
                pressed,
                items: vec![],
                ghost: None,
                ghost_offset: Point::default(),
                dragging: false,
                last: screen,
            })
        }
    }
    pub fn move_pointer(&mut self, point: Point) -> bool {
        self.last = point;
        if self.dragging {
            return true;
        }
        let threshold = unsafe {
            Point {
                x: native::GetSystemMetrics(68).max(2),
                y: native::GetSystemMetrics(69).max(2),
            }
        };
        if (point.x - self.press.x).abs() < threshold.x / 2
            && (point.y - self.press.y).abs() < threshold.y / 2
        {
            return false;
        }
        self.dragging = true;
        let selected = self.view.selected();
        self.items = vec![self.pressed];
        if selected.contains(&self.pressed) {
            self.items.extend(
                selected
                    .into_iter()
                    .filter(|i| *i != self.pressed && *i < self.positions.len()),
            );
        } else {
            self.view.select(self.pressed);
        }
        let size = self.view.icon_size();
        let size = if size <= 0 || size > self.spacing.x {
            (self.spacing.x * 2 / 3).max(16)
        } else {
            size
        };
        self.ghost = self.view.image(self.pressed, size);
        if let Some(ghost) = &self.ghost {
            let cell = self.positions[self.pressed];
            self.ghost_offset = Point {
                x: cell.x + self.offset.x + (self.spacing.x - ghost.width as i32) / 2
                    - self.press.x,
                y: cell.y + self.offset.y + ((self.spacing.x - ghost.width as i32) / 8).max(1)
                    - self.press.y,
            };
        }
        true
    }
    pub fn ghost(&self) -> Option<Ghost<'_>> {
        self.ghost.as_ref().map(|image| Ghost {
            image,
            x: self.last.x + self.ghost_offset.x,
            y: self.last.y + self.ghost_offset.y,
            opacity: 0.72,
        })
    }
    pub fn release(&mut self, point: Point, cancel: bool) -> bool {
        if !self.dragging || cancel {
            return false;
        }
        let area = crate::platform::work_area((point.x, point.y));
        let area = Rect {
            left: area.left - self.offset.x,
            top: area.top - self.offset.y,
            right: area.right - self.offset.x,
            bottom: area.bottom - self.offset.y,
        };
        let origins: Vec<_> = self.items.iter().map(|i| self.positions[*i]).collect();
        let occupied: Vec<_> = self
            .positions
            .iter()
            .enumerate()
            .filter(|(i, _)| !self.items.contains(i))
            .map(|(_, p)| *p)
            .collect();
        let placed = place_items(
            &origins,
            Point {
                x: point.x - self.press.x,
                y: point.y - self.press.y,
            },
            self.spacing,
            &occupied,
            self.view.snap(),
            area,
        );
        self.view.position(&self.items, &placed)
    }
}
pub fn find_item(point: Point, spacing: Point, positions: &[Point]) -> Option<usize> {
    positions
        .iter()
        .enumerate()
        .filter(|(_, p)| {
            point.x >= p.x
                && point.y >= p.y
                && (point.x as i64) < p.x as i64 + spacing.x as i64
                && (point.y as i64) < p.y as i64 + spacing.y as i64
        })
        .min_by_key(|(_, p)| {
            let x = point.x as i64 - p.x as i64 - spacing.x as i64 / 2;
            let y = point.y as i64 - p.y as i64 - spacing.y as i64 / 2;
            x * x + y * y
        })
        .map(|(i, _)| i)
}
pub fn place_items(
    origins: &[Point],
    delta: Point,
    spacing: Point,
    occupied: &[Point],
    snap: bool,
    area: Rect,
) -> Vec<Point> {
    if origins.is_empty() || spacing.x <= 0 || spacing.y <= 0 {
        return vec![];
    }
    let fits = area.width() >= spacing.x && area.height() >= spacing.y;
    if !snap {
        return origins
            .iter()
            .map(|p| Point {
                x: if fits {
                    (p.x + delta.x).clamp(area.left, area.right - spacing.x)
                } else {
                    p.x + delta.x
                },
                y: if fits {
                    (p.y + delta.y).clamp(area.top, area.bottom - spacing.y)
                } else {
                    p.y + delta.y
                },
            })
            .collect();
    }
    let anchor = origins[0];
    let cell_of = |x: i32, y: i32| {
        (
            ((x - anchor.x) as f64 / spacing.x as f64).round() as i32,
            ((y - anchor.y) as f64 / spacing.y as f64).round() as i32,
        )
    };
    let mut taken: HashSet<(i32, i32)> = occupied.iter().map(|p| cell_of(p.x, p.y)).collect();
    let min = (
        ((area.left - anchor.x) as f64 / spacing.x as f64).ceil() as i32,
        ((area.top - anchor.y) as f64 / spacing.y as f64).ceil() as i32,
    );
    let max = (
        ((area.right - spacing.x - anchor.x) as f64 / spacing.x as f64).floor() as i32,
        ((area.bottom - spacing.y - anchor.y) as f64 / spacing.y as f64).floor() as i32,
    );
    let bounded = fits && min.0 <= max.0 && min.1 <= max.1;
    origins
        .iter()
        .map(|p| {
            let want = (p.x + delta.x, p.y + delta.y);
            let mut cell = cell_of(want.0, want.1);
            if bounded {
                cell = (cell.0.clamp(min.0, max.0), cell.1.clamp(min.1, max.1));
            }
            if taken.contains(&cell) {
                let mut best = None;
                let mut distance = f64::MAX;
                let mut found = 0;
                for ring in 1i32..=64 {
                    if found != 0 && ring > found + 1 {
                        break;
                    }
                    for dy in -ring..=ring {
                        for dx in -ring..=ring {
                            if dx.abs().max(dy.abs()) != ring {
                                continue;
                            }
                            let c = (cell.0 + dx, cell.1 + dy);
                            if taken.contains(&c)
                                || (bounded
                                    && (c.0 < min.0 || c.0 > max.0 || c.1 < min.1 || c.1 > max.1))
                            {
                                continue;
                            }
                            let x = anchor.x as f64 + c.0 as f64 * spacing.x as f64 - want.0 as f64;
                            let y = anchor.y as f64 + c.1 as f64 * spacing.y as f64 - want.1 as f64;
                            let d = x * x + y * y;
                            if d < distance {
                                best = Some(c);
                                distance = d;
                                if found == 0 {
                                    found = ring;
                                }
                            }
                        }
                    }
                }
                if let Some(c) = best {
                    cell = c;
                }
            }
            taken.insert(cell);
            Point {
                x: anchor.x + cell.0 * spacing.x,
                y: anchor.y + cell.1 * spacing.y,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn grid_placement_avoids_occupied_and_group_collisions() {
        let spacing = Point { x: 96, y: 112 };
        let origin = [Point { x: 0, y: 0 }, Point { x: 0, y: 112 }];
        let occupied = [Point { x: 96, y: 0 }];
        let result = place_items(
            &origin,
            Point { x: 96, y: 0 },
            spacing,
            &occupied,
            true,
            Rect {
                left: 0,
                top: 0,
                right: 480,
                bottom: 560,
            },
        );
        assert_eq!(result.len(), 2);
        assert!(result[0] != result[1]);
        assert!(!result.contains(&occupied[0]));
        assert!(result
            .iter()
            .all(|p| p.x >= 0 && p.y >= 0 && p.x <= 384 && p.y <= 448));
    }
    #[test]
    fn icon_cells_keep_negative_monitor_coordinates() {
        assert_eq!(
            find_item(
                Point { x: -1920, y: 20 },
                Point { x: 96, y: 112 },
                &[Point { x: -1920, y: 0 }]
            ),
            Some(0)
        );
    }
    #[test]
    fn desktop_items_and_shell_dispatch_resolve_across_apartments() {
        // Verify from an MTA worker thread (matching MediaService's SMTC worker).
        let resolved = std::thread::spawn(|| unsafe {
            let mta = CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
            let result = std::thread::spawn(|| {
                let sta = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
                let out = (|| -> windows::core::Result<(i32, usize)> {
                    let view = FolderView::open()?;
                    let dual = view.dual()?;
                    let _shell: IShellDispatch2 = dual.Application()?.cast()?;
                    let count = view.folder.ItemCount(SVGIO_ALLVIEW)?;
                    let mut matched = 0usize;
                    for i in 0..count {
                        if view.desktop_item(i as usize).is_some() {
                            matched += 1;
                        }
                    }
                    Ok((count, matched))
                })();
                if sta.is_ok() {
                    CoUninitialize();
                }
                out
            })
            .join()
            .unwrap();
            if mta.is_ok() {
                CoUninitialize();
            }
            result
        })
        .join()
        .unwrap();
        if unsafe { native::GetShellWindow() } != 0 {
            let (count, matched) = resolved.expect("active desktop Shell must resolve FolderView");
            assert!(count >= 0);
            assert_eq!(
                matched, count as usize,
                "every desktop icon (including Public Desktop and virtual items) must resolve"
            );
        }
    }

    #[test]
    #[ignore = "spawns a windowless probe process through Explorer to verify parent PID, working dir, and Medium IL"]
    fn live_shell_execute_spawns_explorer_child_at_medium_integrity() {
        let dir = std::env::temp_dir().join(format!(
            "interestingmouse-shell-probe-{}",
            std::process::id()
        ));
        let work_dir = dir.join("workdir");
        std::fs::create_dir_all(&work_dir).unwrap();
        let src = dir.join("probe.rs");
        let exe = dir.join("probe.exe");
        let out = work_dir.join("result.txt");
        std::fs::write(
            &src,
            r#"#![windows_subsystem = "windows"]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcess() -> isize;
    fn GetCurrentProcessId() -> u32;
    fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> isize;
    fn Process32FirstW(snap: isize, entry: *mut Entry) -> i32;
    fn Process32NextW(snap: isize, entry: *mut Entry) -> i32;
    fn CloseHandle(h: isize) -> i32;
}
#[link(name = "advapi32")]
unsafe extern "system" {
    fn OpenProcessToken(proc: isize, access: u32, tok: *mut isize) -> i32;
    fn GetTokenInformation(tok: isize, class: u32, info: *mut u8, len: u32, ret: *mut u32) -> i32;
    fn GetSidSubAuthorityCount(sid: *const u8) -> *const u8;
    fn GetSidSubAuthority(sid: *const u8, idx: u32) -> *const u32;
}
#[repr(C)]
struct Entry {
    size: u32, usage: u32, pid: u32, heap: usize, module: u32, threads: u32,
    parent: u32, pri: i32, flags: u32, exe: [u16; 260],
}
fn main() {
    unsafe {
        let me = GetCurrentProcessId();
        let mut parent = 0u32;
        let snap = CreateToolhelp32Snapshot(2, 0);
        if snap != -1 {
            let mut e: Entry = std::mem::zeroed();
            e.size = std::mem::size_of::<Entry>() as u32;
            let mut ok = Process32FirstW(snap, &mut e) != 0;
            while ok {
                if e.pid == me { parent = e.parent; break; }
                ok = Process32NextW(snap, &mut e) != 0;
            }
            CloseHandle(snap);
        }
        let mut tok = 0isize;
        let mut il = 0u32;
        if OpenProcessToken(GetCurrentProcess(), 8, &mut tok) != 0 {
            let mut len = 0u32;
            GetTokenInformation(tok, 25, std::ptr::null_mut(), 0, &mut len);
            let mut buf = vec![0u8; len as usize];
            if GetTokenInformation(tok, 25, buf.as_mut_ptr(), len, &mut len) != 0 {
                let sid = *(buf.as_ptr() as *const *const u8);
                let cnt = *GetSidSubAuthorityCount(sid);
                il = *GetSidSubAuthority(sid, (cnt - 1) as u32);
            }
            CloseHandle(tok);
        }
        let cwd = std::env::current_dir().unwrap();
        let _ = std::fs::write("result.txt", format!("parent={parent}\nil=0x{il:X}\ncwd={}", cwd.display()));
    }
}
"#,
        )
        .unwrap();
        let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
        let status = std::process::Command::new(rustc)
            .arg(&src)
            .arg("-o")
            .arg(&exe)
            .status()
            .unwrap();
        assert!(status.success(), "compile windowless probe");

        assert!(shell_execute(&exe.to_string_lossy(), Some(&work_dir)));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !out.is_file() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let report = std::fs::read_to_string(&out).expect("probe output written in working dir");
        let _ = std::fs::remove_dir_all(&dir);

        let mut shell_pid = 0u32;
        unsafe {
            windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId(
                windows::Win32::Foundation::HWND(native::GetShellWindow() as _),
                Some(&mut shell_pid),
            );
        }
        assert!(
            report.contains(&format!("parent={shell_pid}")),
            "expected Explorer ({shell_pid}) as parent, got:\n{report}"
        );
        assert!(
            report.contains("il=0x2000"),
            "expected Medium IL (0x2000), got:\n{report}"
        );
    }
}
