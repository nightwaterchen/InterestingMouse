//! The desktop host, its input surfaces, and detached panels in front-to-back order.
use super::{
    native::{self, DesktopTarget, Handle},
    Point, Rect,
};

#[derive(Default)]
pub(super) struct DesktopScene {
    hosts: Vec<Handle>,
    shell_pid: u32,
    overlay_pid: u32,
    custom_shell_surface: bool,
    pub capture_host: Handle,
    pub providers: Vec<u32>,
    pub panels: Vec<(Handle, u32, Rect)>,
}

fn child_under(parent: Handle, point: Point) -> Option<Handle> {
    let mut local = point;
    if unsafe { native::ScreenToClient(parent, &mut local) } == 0 {
        return None;
    }
    let child = unsafe { native::ChildWindowFromPointEx(parent, local, 7) };
    (child != 0 && child != parent).then_some(child)
}

fn panel_contains(window: Handle, point: Point) -> bool {
    if !native::bounds(window).is_some_and(|rect| rect.contains(point)) {
        return false;
    }
    let Some(rect) = native::raw_bounds(window) else {
        return false;
    };
    unsafe {
        let region = native::CreateRectRgn(0, 0, 0, 0);
        if region == 0 {
            return false;
        }
        let inside = native::GetWindowRgn(window, region) == 0
            || native::PtInRegion(region, point.x - rect.left, point.y - rect.top) != 0;
        native::DeleteObject(region);
        inside
    }
}

fn icon_view(host: Handle) -> Handle {
    unsafe {
        native::FindWindowExW(
            host,
            0,
            crate::native::desktop_view_class_wide().as_ptr(),
            std::ptr::null(),
        )
    }
}

impl DesktopScene {
    pub fn scan(z_order: &[Handle]) -> Self {
        Self::from_host(z_order, unsafe { native::GetShellWindow() }, unsafe {
            native::GetCurrentProcessId()
        })
    }

    fn from_host(z_order: &[Handle], shell: Handle, overlay_pid: u32) -> Self {
        if shell == 0 {
            return Self::default();
        }
        let mut scene = Self {
            shell_pid: native::process_id(shell),
            overlay_pid,
            custom_shell_surface: !native::is_desktop(shell),
            capture_host: shell,
            ..Self::default()
        };
        for &w in z_order {
            if unsafe { native::IsWindowVisible(w) } == 0 {
                continue;
            }
            if w != shell
                && (native::process_id(w) != scene.shell_pid || native::class(w) != "WorkerW")
            {
                continue;
            }
            let view = icon_view(w);
            if view != 0 && unsafe { native::IsWindowVisible(view) } != 0 {
                scene.capture_host = w;
            }
            if w == shell || view != 0 {
                scene.hosts.push(w);
                scene.collect_providers(w);
            }
        }
        for &w in z_order {
            if w == scene.capture_host {
                break;
            }
            if scene.owns_panel(w) {
                if let Some(bounds) = native::bounds(w) {
                    scene.panels.push((w, native::process_id(w), bounds));
                }
            }
        }
        scene.providers.sort_unstable();
        scene.providers.dedup();
        scene
    }

    pub fn owns_panel(&self, w: Handle) -> bool {
        let pid = native::process_id(w);
        if pid == self.overlay_pid
            || pid == 0
            || pid == self.shell_pid && !self.custom_shell_surface && self.providers.is_empty()
        {
            return false;
        }
        let style = unsafe { native::GetWindowLongW(w, -16) } as u32;
        if style & 0x10000000 == 0 || style & 0x00c00000 != 0 {
            return false;
        }
        let mut owner = unsafe { native::GetWindow(w, 4) };
        for _ in 0..16 {
            if owner == 0 {
                break;
            }
            if self
                .hosts
                .contains(&unsafe { native::GetAncestor(owner, 2) })
            {
                return true;
            }
            owner = unsafe { native::GetWindow(owner, 4) };
        }
        false
    }

    fn collect_providers(&mut self, host: Handle) {
        let mut pending = vec![host];
        while let Some(parent) = pending.pop() {
            let parent_class = native::class(parent);
            let mut child = unsafe { native::GetWindow(parent, 5) };
            while child != 0 {
                let next = unsafe { native::GetWindow(child, 2) };
                let child_class = native::class(child);
                if unsafe {
                    native::IsWindowVisible(child) != 0 && native::IsWindowEnabled(child) != 0
                } && unsafe { native::GetWindowLongW(child, -20) & 0x20 == 0 }
                    && (child_class != "WorkerW" || icon_view(child) != 0)
                {
                    let pid = native::process_id(child);
                    if pid == self.shell_pid {
                        if matches!(
                            parent_class.as_str(),
                            "Progman" | "WorkerW" | "SHELLDLL_DefView"
                        ) && !matches!(
                            child_class.as_str(),
                            "WorkerW" | "SHELLDLL_DefView" | "SysListView32"
                        ) && native::raw_bounds(child).is_some()
                        {
                            self.custom_shell_surface = true;
                        }
                        pending.push(child);
                    } else if pid != 0
                        && pid != self.overlay_pid
                        && native::raw_bounds(child).is_some()
                        && !self.providers.contains(&pid)
                    {
                        self.providers.push(pid);
                    }
                }
                child = next;
            }
        }
    }

    pub fn target_at(&self, point: Point) -> Option<DesktopTarget> {
        for &(panel, pid, bounds) in &self.panels {
            if bounds.contains(point)
                && native::process_id(panel) == pid
                && self.owns_panel(panel)
                && panel_contains(panel, point)
                && unsafe {
                    native::IsWindowEnabled(panel) != 0
                        && native::GetWindowLongW(panel, -20) & 0x20 == 0
                }
            {
                let window = native::child_at(panel, point);
                return Some(DesktopTarget {
                    window,
                    pid,
                    shell_list: false,
                });
            }
        }
        let mut background = None;
        for &host in &self.hosts {
            if !native::raw_bounds(host).is_some_and(|b| b.contains(point)) {
                continue;
            }
            let mut window = host;
            let mut shell_list = false;
            for _ in 0..64 {
                let Some(child) = child_under(window, point) else {
                    break;
                };
                let class = native::class(child);
                // A WorkerW can contain the icons or just the wallpaper.
                if class == "WorkerW" && icon_view(child) == 0 {
                    break;
                }
                shell_list = class == "SysListView32"
                    && native::process_id(child) == self.shell_pid
                    && native::class(window) == "SHELLDLL_DefView";
                window = child;
            }
            // An auto-hide strip can leave only the host under the pointer
            // until it opens. Keep that edge exposed while a provider is attached.
            if background.is_none() && self.has_provider() {
                background = Some(DesktopTarget {
                    window,
                    pid: native::process_id(window),
                    shell_list: false,
                });
            }
            if (window != host || !native::is_desktop(host))
                && native::class(window) != "SHELLDLL_DefView"
            {
                let pid = native::process_id(window);
                if pid != 0 {
                    return Some(DesktopTarget {
                        window,
                        pid,
                        shell_list,
                    });
                }
            }
        }
        background
    }

    fn has_provider(&self) -> bool {
        self.custom_shell_surface || !self.providers.is_empty() || !self.panels.is_empty()
    }

    pub fn needs_native(&self, target: DesktopTarget) -> bool {
        !target.shell_list || self.has_provider()
    }
}

#[cfg(test)]
pub(crate) fn private_test_desktop() -> impl Drop {
    // Bind only this worker thread to a private, never-displayed Win32
    // desktop so Windows can hit-test real on-monitor coordinates.
    #[link(name = "user32")]
    unsafe extern "system" {
        fn CreateDesktopW(
            name: *const u16,
            device: *const u16,
            mode: *const (),
            flags: u32,
            access: u32,
            security: *const (),
        ) -> Handle;
        fn SetThreadDesktop(desktop: Handle) -> i32;
        fn GetThreadDesktop(thread: u32) -> Handle;
        fn CloseDesktop(desktop: Handle) -> i32;
    }
    struct PrivateDesktop {
        previous: Handle,
        private: Handle,
    }
    impl Drop for PrivateDesktop {
        fn drop(&mut self) {
            unsafe {
                SetThreadDesktop(self.previous);
                CloseDesktop(self.private);
            }
        }
    }
    let thread = unsafe { windows::Win32::System::Threading::GetCurrentThreadId() };
    let previous = unsafe { GetThreadDesktop(thread) };
    let name = crate::platform::wide(&format!(
        "RevealHoverFixture-{}-{thread}",
        std::process::id()
    ));
    let private = unsafe {
        CreateDesktopW(
            name.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            0,
            0x01ff,
            std::ptr::null(),
        )
    };
    assert_ne!(private, 0);
    let desktop = PrivateDesktop { previous, private };
    assert_ne!(unsafe { SetThreadDesktop(private) }, 0);
    desktop
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::{LayeredWindow, Message, PeekMessageW};
    use crate::reveal::hover::Hover;

    #[test]
    #[ignore = "checks both exit commands on a private desktop with no live controller"]
    fn exit_does_not_open_diagnostics_or_settings() {
        let _desktop = private_test_desktop();
        let class = crate::platform::wide("InterestingMouse.Rust.Controller");
        assert_eq!(
            unsafe { crate::platform::FindWindowW(class.as_ptr(), std::ptr::null()) },
            0
        );
        let dir = std::env::temp_dir().join(format!("im-no-diagnostics-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let blocker = dir.join("diagnostic-sessions");
        std::fs::write(&blocker, b"unavailable").unwrap();
        let args = || {
            vec![
                "--data-dir".into(),
                dir.display().to_string(),
                "--exit".into(),
            ]
        };
        crate::runtime::entry_lite(args()).unwrap();
        #[cfg(feature = "full")]
        crate::runtime::entry(args()).unwrap();
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_file(blocker).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    #[ignore = "test-owned windows on a private Windows desktop"]
    fn hover_on_top_row_opens_and_routes_into_a_detached_panel() {
        use windows::{
            core::w,
            Win32::{
                Foundation::{HWND, LPARAM, LRESULT, WPARAM},
                UI::Shell::{DefSubclassProc, SetWindowSubclass},
                UI::WindowsAndMessaging::{CreateWindowExW, WINDOW_EX_STYLE, WS_CHILD, WS_VISIBLE},
            },
        };
        let _desktop = private_test_desktop();
        let _dpi = native::DpiContext::physical();
        let (x, y) = (80, 0);
        let mut host = LayeredWindow::new("Reveal.Fixture.Desktop", false).unwrap();
        let mut panel = LayeredWindow::new("Reveal.Fixture.Dropdown", false).unwrap();
        let unrelated = LayeredWindow::new("Reveal.Fixture.OrdinaryPopup", false).unwrap();
        unsafe extern "system" fn expand_on_hover(
            w: HWND,
            msg: u32,
            wp: WPARAM,
            lp: LPARAM,
            _: usize,
            panel: usize,
        ) -> LRESULT {
            if msg == 0x2a1 {
                unsafe {
                    native::ShowWindow(panel as Handle, 8);
                }
            }
            unsafe { DefSubclassProc(w, msg, wp, lp) }
        }
        panel
            .present(&vec![255; 128 * 64 * 4], 128, 64, x, y + 4, 255)
            .unwrap();
        panel.hide();
        unsafe {
            host.present(&vec![255; 128 * 128 * 4], 128, 128, x, y, 255)
                .unwrap();
            assert_ne!(
                native::SetWindowPos(unrelated.hwnd, 0, x, y, 128, 128, 0x54),
                0
            );
            native::SetWindowLongPtrW(panel.hwnd, -8, host.hwnd);
        }
        let bar = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("BUTTON"),
                None,
                WS_CHILD | WS_VISIBLE,
                0,
                0,
                128,
                4,
                Some(HWND(host.hwnd as _)),
                None,
                None,
                None,
            )
            .unwrap()
        };
        assert!(
            unsafe { SetWindowSubclass(bar, Some(expand_on_hover), 1, panel.hwnd as usize) }
                .as_bool()
        );
        let tip = Point { x: x + 16, y };
        let closed = DesktopScene::from_host(&native::windows(), host.hwnd, 0);
        let trigger = closed.target_at(tip).unwrap();
        assert_eq!(trigger.window, bar.0 as Handle);
        assert!(closed.needs_native(trigger));
        assert!(closed.panels.is_empty());
        let mut hover = Hover::default();
        hover.update(trigger.window, trigger.window, tip);
        let mut msg: Message = unsafe { std::mem::zeroed() };
        assert_ne!(
            unsafe { PeekMessageW(&mut msg, trigger.window, 0x200, 0x200, 1) },
            0
        );
        assert_eq!(msg.lparam, native::pack(Point { x: 16, y: 0 }));
        unsafe {
            crate::platform::DispatchMessageW(&msg);
        }
        let deadline = std::time::Instant::now()
            + std::time::Duration::from_millis(native::system_parameter(0x66, 400) as u64 + 1000);
        loop {
            hover.update(trigger.window, trigger.window, tip);
            if unsafe { PeekMessageW(&mut msg, trigger.window, 0x2a1, 0x2a1, 1) } != 0 {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "hover message never arrived"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        unsafe {
            crate::platform::DispatchMessageW(&msg);
        }
        let mut opened = DesktopScene::from_host(&native::windows(), host.hwnd, 0);
        assert!(opened.owns_panel(panel.hwnd));
        assert!(!opened.owns_panel(unrelated.hwnd));
        assert_eq!(opened.panels.len(), 1);
        assert_eq!(
            opened
                .target_at(Point { x: tip.x, y: y + 9 })
                .unwrap()
                .window,
            panel.hwnd
        );
        opened.providers.push(native::process_id(unrelated.hwnd));
        assert!(!opened.owns_panel(unrelated.hwnd));
        let old = Point { x: tip.x, y: y + 9 };
        let solid = Point {
            x: x + 80,
            y: old.y,
        };
        // A dropdown appears at the exact location of the first press.
        // Observe messages delivered by the production dispatcher on this private desktop.
        unsafe extern "system" fn count_downs(
            w: HWND,
            msg: u32,
            wp: WPARAM,
            lp: LPARAM,
            _: usize,
            counts: usize,
        ) -> LRESULT {
            if msg == 0x201 || msg == 0x203 {
                let counts = unsafe { &*(counts as *const std::cell::Cell<(u32, u32)>) };
                let (singles, doubles) = counts.get();
                counts.set((
                    singles + (msg == 0x201) as u32,
                    doubles + (msg == 0x203) as u32,
                ));
            }
            unsafe { DefSubclassProc(w, msg, wp, lp) }
        }
        let host_downs = std::cell::Cell::new((0u32, 0u32));
        let panel_downs = std::cell::Cell::new((0u32, 0u32));
        for (w, counts) in [(host.hwnd, &host_downs), (panel.hwnd, &panel_downs)] {
            assert!(unsafe {
                SetWindowSubclass(
                    HWND(w as _),
                    Some(count_downs),
                    2,
                    std::ptr::from_ref(counts) as usize,
                )
            }
            .as_bool());
        }
        let mut interaction = crate::reveal::interaction::Interaction::default();
        let mut windows = Vec::new();
        let mut sequence = 0;
        for (i, visible) in [false, true, true].into_iter().enumerate() {
            unsafe {
                native::ShowWindow(panel.hwnd, if visible { 8 } else { 0 });
            }
            let stamp = crate::reveal::input::ClickStamp {
                point: solid,
                time: 100 + i as u64,
            };
            for action in [1, 2] {
                assert!(interaction.pointer(
                    action,
                    stamp,
                    &mut windows,
                    &mut sequence,
                    opened.target_at(solid)
                ));
            }
        }
        for w in [host.hwnd, panel.hwnd] {
            assert!(unsafe {
                windows::Win32::UI::Shell::RemoveWindowSubclass(HWND(w as _), Some(count_downs), 2)
            }
            .as_bool());
        }
        assert_eq!(host_downs.get(), (1, 0));
        assert_eq!(panel_downs.get(), (1, 1));
        let region = unsafe { native::CreateRectRgn(64, 0, 128, 64) };
        assert_ne!(unsafe { native::SetWindowRgn(panel.hwnd, region, 1) }, 0);
        assert_eq!(opened.target_at(old).unwrap().window, host.hwnd);
        assert_eq!(opened.target_at(solid).unwrap().window, panel.hwnd);
        assert_ne!(
            unsafe { native::SetWindowPos(panel.hwnd, 0, x + 170, y + 4, 128, 64, 0x14) },
            0
        );
        assert_eq!(opened.target_at(solid).unwrap().window, host.hwnd);
        unsafe {
            native::ShowWindow(panel.hwnd, 0);
        }
        let closed = DesktopScene::from_host(&native::windows(), host.hwnd, 0);
        assert!(closed.panels.is_empty());
        assert_eq!(closed.target_at(tip).unwrap().window, trigger.window);
    }
}
