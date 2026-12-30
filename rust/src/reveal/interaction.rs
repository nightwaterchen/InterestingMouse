//! Background pointer routing follows the C# v0.99.28 press ownership rules.
use super::{
    desktop_icons::{forward_shell_click, DesktopDrag, Ghost, GhostImage},
    input::ClickStamp,
    native::{self, Handle},
    Point, Rect,
};

#[derive(Clone)]
pub struct WindowEntry {
    pub handle: Handle,
    pub pid: u32,
    pub name: String,
    pub bounds: Rect,
    pub activated: u64,
    pub first_seen: u64,
    pub widget: bool,
    pub ready: bool,
}
#[derive(Default)]
struct ClickHistory(Option<(Handle, u32, ClickStamp)>);
impl ClickHistory {
    fn record(&mut self, window: Handle, pid: u32, stamp: ClickStamp) -> bool {
        let double = self
            .0
            .is_some_and(|(w, p, first)| w == window && p == pid && stamp.follows(first));
        self.0 = (!double).then_some((window, pid, stamp));
        double
    }
}
pub struct Interaction {
    clicks: ClickHistory,
    press: Option<Press>,
    hover: super::hover::Hover,
    last: Point,
    pub changed: bool,
    pub rescan: bool,
    scroll: Option<super::uia::UiaScroller>,
    desktop_revision: u64,
    parked_ghost: Option<ParkedGhost>,
}
struct ParkedGhost {
    image: GhostImage,
    x: i32,
    y: i32,
    until: u64,
    revision: u64,
}
struct Press {
    entry: WindowEntry,
    child: Handle,
    point: Point,
    window_rect: Rect,
    hit: i32,
    standard_button: bool,
    can_move: bool,
    drag_started: bool,
    client_drag: bool,
    delivered: bool,
    moving_window: bool,
    double: bool,
    desktop: bool,
    shell_click: bool,
    icon_drag: Option<DesktopDrag>,
}
impl Default for Interaction {
    fn default() -> Self {
        Self {
            clicks: ClickHistory::default(),
            press: None,
            hover: super::hover::Hover::default(),
            last: Point::default(),
            changed: false,
            rescan: false,
            scroll: super::uia::UiaScroller::new().ok(),
            desktop_revision: 0,
            parked_ghost: None,
        }
    }
}
fn can_interact(entry: &WindowEntry) -> bool {
    entry.ready
        && native::process_id(entry.handle) == entry.pid
        && unsafe { native::IsWindowEnabled(entry.handle) != 0 }
        && (if entry.widget {
            native::raw_bounds(entry.handle)
        } else {
            native::bounds(entry.handle)
        }) == Some(entry.bounds)
}
fn can_move_window(entry: &WindowEntry) -> bool {
    !entry.widget
        && native::process_id(entry.handle) == entry.pid
        && unsafe {
            native::IsWindowEnabled(entry.handle) != 0 && native::IsZoomed(entry.handle) == 0
        }
        && native::bounds(entry.handle).is_some()
}
fn same_recipient(window: Handle, pid: u32) -> bool {
    window != 0 && native::process_id(window) == pid
}
fn passed_drag(a: Point, b: Point) -> bool {
    (a.x - b.x).abs() >= unsafe { native::GetSystemMetrics(68) }.max(2) / 2
        || (a.y - b.y).abs() >= unsafe { native::GetSystemMetrics(69) }.max(2) / 2
}
impl Interaction {
    pub fn set_desktop_revision(&mut self, revision: u64) {
        self.desktop_revision = revision;
        if self
            .parked_ghost
            .as_ref()
            .is_some_and(|p| p.revision != revision || native::tick() >= p.until)
        {
            self.parked_ghost = None;
            self.changed = true;
        }
    }
    pub fn follows_desktop_drag(&self) -> bool {
        self.press
            .as_ref()
            .is_some_and(|p| p.desktop && p.delivered && p.icon_drag.is_none())
    }
    pub fn freezes_desktop_updates(&self) -> bool {
        self.press.as_ref().is_some_and(|p| {
            p.icon_drag.is_some() || !p.desktop && (p.drag_started || p.moving_window)
        })
    }
    pub fn is_pressed(&self) -> bool {
        self.press.is_some()
    }
    pub fn native_press(&mut self, target: native::DesktopTarget, stamp: ClickStamp) {
        self.clicks.record(target.window, target.pid, stamp);
    }
    pub fn pointer(
        &mut self,
        action: u32,
        stamp: ClickStamp,
        windows: &mut Vec<WindowEntry>,
        sequence: &mut u64,
        desktop: Option<native::DesktopTarget>,
    ) -> bool {
        let point = stamp.point;
        self.last = point;
        if action == 2 {
            return self.release(point, false);
        }
        self.release(point, true);
        self.parked_ghost = None;
        if let Some(index) = windows.iter().position(|w| w.bounds.contains(point)) {
            *sequence = sequence.wrapping_add(1);
            let mut e = windows.remove(index);
            e.activated = *sequence;
            windows.insert(0, e.clone());
            let raw_rect = native::raw_bounds(e.handle);
            let mut p = Press {
                entry: e.clone(),
                child: 0,
                point,
                window_rect: raw_rect.unwrap_or(e.bounds),
                hit: 0,
                standard_button: false,
                can_move: false,
                drag_started: false,
                client_drag: false,
                delivered: false,
                moving_window: false,
                double: false,
                desktop: false,
                shell_click: false,
                icon_drag: None,
            };
            if can_interact(&e) {
                p.child = native::child_at(e.handle, point);
                if let Some(hit) = native::send(e.handle, 0x84, 0, native::pack(point)) {
                    p.hit = hit as i32;
                    p.can_move =
                        !e.widget && unsafe { native::IsZoomed(e.handle) == 0 } && raw_rect.is_some();
                    if p.hit != 1 {
                        p.child = 0;
                        self.clicks.0 = None;
                    } else {
                        p.double = self.clicks.record(p.child, e.pid, stamp);
                        p.client_drag = true;
                        let c = native::class(p.child);
                        p.standard_button = c.eq_ignore_ascii_case("Button")
                            || c.starts_with("WindowsForms10.BUTTON");
                        if e.widget {
                            p.delivered = same_recipient(p.child, e.pid)
                                && native::send_client(
                                    p.child,
                                    if p.double { 0x203 } else { 0x201 },
                                    1,
                                    point,
                                );
                            p.drag_started = true;
                        }
                    }
                } else {
                    p.child = 0;
                    self.clicks.0 = None;
                }
            } else {
                self.clicks.0 = None;
            }
            self.press = Some(p);
            self.changed = true;
            true
        } else {
            let Some(target) = desktop else {
                self.clicks.0 = None;
                return false;
            };
            let desktop = target.window;
            let pid = target.pid;
            let action = if self.clicks.record(desktop, pid, stamp) {
                3
            } else {
                1
            };
            let bounds = native::raw_bounds(desktop).unwrap_or_default();
            let e = WindowEntry {
                handle: desktop,
                pid,
                name: "explorer".into(),
                bounds,
                activated: 0,
                first_seen: 0,
                widget: false,
                ready: true,
            };
            native::send_client(desktop, 0x200, 0, point);
            let icon_drag = if action == 1 && target.shell_list {
                DesktopDrag::try_press(desktop, point)
            } else {
                None
            };
            let native_down = icon_drag.is_none()
                && native::send_client(desktop, if action == 3 { 0x203 } else { 0x201 }, 1, point);
            let shell_click = target.shell_list
                && icon_drag.is_none()
                && !native_down
                && forward_shell_click(action, point);
            let delivered = icon_drag.is_some() || native_down || shell_click;
            self.press = if delivered {
                Some(Press {
                    entry: e,
                    child: desktop,
                    point,
                    window_rect: bounds,
                    hit: 1,
                    standard_button: false,
                    can_move: false,
                    drag_started: native_down,
                    client_drag: true,
                    delivered: native_down,
                    moving_window: false,
                    double: action == 3,
                    desktop: true,
                    shell_click,
                    icon_drag,
                })
            } else {
                self.clicks.0 = None;
                None
            };
            self.changed = delivered;
            delivered
        }
    }
    pub fn move_pointer(
        &mut self,
        point: Point,
        windows: &[WindowEntry],
        desktop: Option<native::DesktopTarget>,
    ) -> bool {
        if let Some(p) = self.press.as_mut() {
            if p.desktop {
                if native::process_id(p.child) != p.entry.pid {
                    return false;
                }
                if p.shell_click {
                    self.last = point;
                    return false;
                }
                if let Some(drag) = p.icon_drag.as_mut() {
                    drag.move_pointer(point);
                    self.last = point;
                    return false;
                }
                if point != self.last {
                    native::send_client(p.child, 0x200, 1, point);
                    self.changed = true;
                }
                self.last = point;
                return false;
            }
            if p.entry.widget {
                if p.drag_started && same_recipient(p.child, p.entry.pid) {
                    native::send_client(p.child, 0x200, 1, point);
                    self.changed = true;
                    self.rescan = true;
                }
                self.last = point;
                return true;
            }
            if p.client_drag {
                if !p.drag_started {
                    if !can_interact(&p.entry) {
                        self.last = point;
                        return true;
                    }
                    if passed_drag(p.point, point) {
                        p.drag_started = true;
                        if same_recipient(p.child, p.entry.pid) {
                            native::send_client(p.child, 0x200, 0, p.point);
                            p.delivered = native::send_client(
                                p.child,
                                if p.double { 0x203 } else { 0x201 },
                                1,
                                p.point,
                            );
                        }
                    }
                }
                if p.drag_started {
                    if native::process_id(p.entry.handle) != p.entry.pid
                        || unsafe { native::IsWindowEnabled(p.entry.handle) == 0 }
                    {
                        self.last = point;
                        return true;
                    }
                    if native::tracks_pointer(p.child) || native::tracks_pointer(p.entry.handle) {
                        p.delivered = true;
                    } else if p.delivered && p.can_move {
                        p.client_drag = false;
                    }
                    if p.client_drag {
                        if same_recipient(p.child, p.entry.pid) {
                            native::send_client(p.child, 0x200, 1, point);
                            self.changed = true;
                            self.rescan = true;
                        }
                    }
                }
            }
            if !p.client_drag
                && p.can_move
                && can_move_window(&p.entry)
                && (p.moving_window || passed_drag(p.point, point))
            {
                p.moving_window = true;
                let moved = unsafe {
                    native::SetWindowPos(
                        p.entry.handle,
                        0,
                        p.window_rect.left + point.x - p.point.x,
                        p.window_rect.top + point.y - p.point.y,
                        0,
                        0,
                        0x0015 | 0x0200 | 0x4000,
                    ) != 0
                };
                if moved {
                    self.rescan = true;
                }
                self.changed = true;
            }
            self.last = point;
            return true;
        }
        let entry = windows.iter().find(|w| w.bounds.contains(point));
        let target = entry
            .filter(|e| can_interact(e))
            .map(|e| native::child_at(e.handle, point))
            .unwrap_or_else(|| desktop.map_or(0, |t| t.window));
        self.changed |= self
            .hover
            .update(target, entry.map(|e| e.handle).unwrap_or(target), point);
        self.last = point;
        entry.is_some()
    }
    pub fn wheel(&mut self, detents: i32, point: Point, windows: &[WindowEntry]) -> bool {
        let Some(e) = windows.iter().find(|w| w.bounds.contains(point)) else {
            return false;
        };
        if !can_interact(e) {
            return true;
        }
        let hit = native::send(e.handle, 0x84, 0, native::pack(point)).unwrap_or(0);
        if hit != 1 && hit != 7 {
            return false;
        }
        let child = native::child_at(e.handle, point);
        let mut target = child;
        let mut has_scroll = false;
        for _ in 0..64 {
            if native::has_scroll(target) {
                has_scroll = true;
                break;
            }
            if target == e.handle {
                break;
            }
            let parent = unsafe { native::GetAncestor(target, 1) };
            if parent == 0 || parent == target {
                break;
            }
            target = parent;
        }
        if native::class(e.handle).starts_with("Chrome_WidgetWin") || e.widget {
            target = child;
        } else if !has_scroll {
            if let Some(scroll) = &self.scroll {
                scroll.request(
                    e.handle,
                    e.pid,
                    e.bounds,
                    child,
                    e.name.eq_ignore_ascii_case("wps"),
                    point,
                    detents,
                );
                self.changed = true;
                return true;
            }
        }
        native::post(
            target,
            0x20a,
            ((detents.wrapping_mul(120) as u16 as u32) << 16) as usize,
            native::pack(point),
        );
        self.changed = true;
        true
    }
    pub fn cancel(&mut self) {
        self.clicks.0 = None;
        if let Some(scroll) = &self.scroll {
            scroll.cancel();
        }
        self.release(self.last, true);
        self.parked_ghost = None;
        self.clear_hover();
    }
    pub fn take_wheel_resizes(&self) -> Vec<i32> {
        self.scroll
            .as_ref()
            .map(|s| s.take_resizes())
            .unwrap_or_default()
    }
    pub fn clear_hover(&mut self) {
        self.changed |= self.hover.clear();
    }
    fn release(&mut self, point: Point, cancel: bool) -> bool {
        let Some(mut p) = self.press.take() else {
            return false;
        };
        if p.desktop && native::process_id(p.child) != p.entry.pid {
            return false;
        }
        if let Some(drag) = p.icon_drag.as_mut() {
            let dragging = drag.dragging;
            if !cancel && dragging {
                drag.release(point, false);
                self.parked_ghost = drag.ghost().map(|ghost| ParkedGhost {
                    image: ghost.image.clone(),
                    x: ghost.x,
                    y: ghost.y,
                    until: native::tick() + 700,
                    revision: self.desktop_revision,
                });
                self.changed = true;
            } else if !cancel {
                if native::send_client(p.child, 0x201, 1, drag.press) {
                    native::send_client(p.child, 0x202, 0, point);
                } else {
                    forward_shell_click(1, drag.press);
                }
                self.changed = true;
            } else {
                drag.release(point, true);
            }
            return true;
        }
        if cancel {
            if p.delivered && same_recipient(p.child, p.entry.pid) {
                native::post(p.child, 0x1f, 0, 0);
            }
            return true;
        }
        if p.desktop {
            if !p.shell_click {
                native::send_client(p.child, 0x202, 0, point);
            }
            self.changed = true;
            return true;
        }
        if p.entry.widget || (p.drag_started && p.client_drag) {
            if same_recipient(p.child, p.entry.pid) {
                native::send_client(p.child, 0x202, 0, point);
                self.rescan = true;
            }
            self.changed = true;
            return true;
        }
        if !p.client_drag
            && p.can_move
            && can_move_window(&p.entry)
            && (p.moving_window || passed_drag(p.point, point))
        {
            p.moving_window = true;
            let moved = unsafe {
                native::SetWindowPos(
                    p.entry.handle,
                    0,
                    p.window_rect.left + point.x - p.point.x,
                    p.window_rect.top + point.y - p.point.y,
                    0,
                    0,
                    0x0015 | 0x0200 | 0x4000,
                ) != 0
            };
            if moved {
                self.rescan = true;
            }
        }
        if !p.moving_window && !p.drag_started && can_interact(&p.entry) {
            if p.standard_button && native::child_at(p.entry.handle, point) == p.child {
                native::post(p.child, 0xf5, 0, 0);
            } else if p.child != 0 && native::child_at(p.entry.handle, point) == p.child {
                native::send_client(p.child, 0x200, 0, p.point);
                native::send_client(p.child, if p.double { 0x203 } else { 0x201 }, 1, p.point);
                native::send_client(p.child, 0x202, 0, point);
            } else if p.child == 0
                && native::send(p.entry.handle, 0x84, 0, native::pack(point))
                    == Some(p.hit as usize)
            {
                let cmd = match p.hit {
                    8 => 0xf020,
                    9 => {
                        if unsafe { native::IsZoomed(p.entry.handle) != 0 } {
                            0xf120
                        } else {
                            0xf030
                        }
                    }
                    20 => 0xf060,
                    _ => 0,
                };
                if cmd != 0 {
                    native::post(p.entry.handle, 0x112, cmd, 0);
                }
            }
        }
        self.changed = true;
        true
    }
    pub fn draw_ghost(&self, frame: &mut super::RevealFrame) {
        let Some(ghost) = self
            .press
            .as_ref()
            .and_then(|p| p.icon_drag.as_ref())
            .and_then(|d| d.ghost())
            .or_else(|| {
                self.parked_ghost.as_ref().map(|p| Ghost {
                    image: &p.image,
                    x: p.x,
                    y: p.y,
                    opacity: 0.72,
                })
            })
        else {
            return;
        };
        let area = Rect {
            left: ghost.x,
            top: ghost.y,
            right: ghost.x + ghost.image.width as i32,
            bottom: ghost.y + ghost.image.height as i32,
        }
        .intersect(frame.bounds());
        for y in area.top..area.bottom {
            for x in area.left..area.right {
                let si = (((y - ghost.y) as u32 * ghost.image.width + (x - ghost.x) as u32) * 4)
                    as usize;
                let di = (((y - frame.y) as u32 * frame.width + (x - frame.x) as u32) * 4) as usize;
                let src = &ghost.image.pixels[si..si + 4];
                let dst = &mut frame.pixels[di..di + 4];
                let alpha = src[3] as f32 * ghost.opacity / 255.0;
                for c in 0..4 {
                    dst[c] = (src[c] as f32 * ghost.opacity + dst[c] as f32 * (1.0 - alpha) + 0.5)
                        .clamp(0.0, 255.0) as u8;
                }
            }
        }
    }
}

#[cfg(test)]
#[test]
fn double_click_requires_the_same_recipient_and_process() {
    let mut history = ClickHistory::default();
    let stamp = ClickStamp {
        point: Point::default(),
        time: 1,
    };
    assert!(!history.record(10, 3, stamp));
    assert!(!history.record(11, 3, stamp));
    assert!(!history.record(11, 4, stamp));
    assert!(history.record(11, 4, stamp));
    assert!(!history.record(11, 4, stamp));
    assert!(!history.record(
        11,
        4,
        ClickStamp {
            time: 60000,
            ..stamp
        }
    ));
}

#[cfg(test)]
#[test]
fn whitelist_window_drag_continues_across_multi_step_moves_and_client_handoff() {
    use crate::platform::{self, LayeredWindow};

    unsafe extern "system" fn caption_proc(
        hwnd: isize,
        msg: u32,
        w: usize,
        l: isize,
    ) -> isize {
        if msg == 0x84 {
            return 2; // HTCAPTION
        }
        unsafe { platform::DefWindowProcW(hwnd, msg, w, l) }
    }

    let _dpi = native::DpiContext::physical();
    let pid = std::process::id();
    let (w, h) = (160u32, 96u32);
    let pixels = vec![40u8; (w * h * 4) as usize];

    for (index, caption_hit) in [true, false].into_iter().enumerate() {
        let class = format!(
            "InterestingMouse.Test.WhitelistDrag.{pid}.{index}.{}",
            native::tick()
        );
        let mut window = if caption_hit {
            LayeredWindow::with_proc(&class, false, caption_proc).unwrap()
        } else {
            LayeredWindow::new(&class, false).unwrap()
        };
        let (x0, y0) = (-31800, -24200);
        window.present(&pixels, w, h, x0, y0, 255).unwrap();
        let initial = native::bounds(window.hwnd).expect("visible offscreen test window");
        assert_eq!((initial.left, initial.top), (x0, y0));

        let mut interaction = Interaction::default();
        let mut sequence = 0u64;

        // An unready placeholder window must consume the press without blind-moving the HWND.
        let start = Point {
            x: x0 + 40,
            y: y0 + 20,
        };
        let mut unready = vec![WindowEntry {
            handle: window.hwnd,
            pid,
            name: "cloudmusic".into(),
            bounds: initial,
            activated: 0,
            first_seen: 0,
            widget: false,
            ready: false,
        }];
        assert!(interaction.pointer(
            1,
            ClickStamp {
                point: start,
                time: 10,
            },
            &mut unready,
            &mut sequence,
            None,
        ));
        interaction.move_pointer(
            Point {
                x: start.x + 30,
                y: start.y + 20,
            },
            &unready,
            None,
        );
        interaction.pointer(
            2,
            ClickStamp {
                point: Point {
                    x: start.x + 30,
                    y: start.y + 20,
                },
                time: 30,
            },
            &mut unready,
            &mut sequence,
            None,
        );
        let _ = platform::pump_messages();
        assert_eq!(native::bounds(window.hwnd), Some(initial));

        // Ready window: multi-frame drag must not lock up after frame 1 changes live bounds.
        let mut windows = vec![WindowEntry {
            handle: window.hwnd,
            pid,
            name: "cloudmusic".into(),
            bounds: initial,
            activated: 0,
            first_seen: 0,
            widget: false,
            ready: true,
        }];
        assert!(interaction.pointer(
            1,
            ClickStamp {
                point: start,
                time: 100,
            },
            &mut windows,
            &mut sequence,
            None,
        ));
        for step in 1..=5 {
            let p = Point {
                x: start.x + step * 18,
                y: start.y + step * 12,
            };
            interaction.rescan = false;
            assert!(interaction.move_pointer(p, &windows, None));
            let _ = platform::pump_messages();
            let current = native::bounds(window.hwnd).unwrap();
            windows[0].bounds = current;
            assert!(interaction.rescan, "step {step} should request bounds rescan");
            assert_eq!(
                (current.left, current.top),
                (x0 + step * 18, y0 + step * 12),
                "caption_hit={caption_hit} locked at step {step}"
            );
        }
        let end = Point {
            x: start.x + 110,
            y: start.y + 75,
        };
        assert!(interaction.pointer(
            2,
            ClickStamp {
                point: end,
                time: 200,
            },
            &mut windows,
            &mut sequence,
            None,
        ));
        let _ = platform::pump_messages();
        let final_bounds = native::bounds(window.hwnd).unwrap();
        assert_eq!((final_bounds.left, final_bounds.top), (x0 + 110, y0 + 75));
        window.hide();
    }
}
