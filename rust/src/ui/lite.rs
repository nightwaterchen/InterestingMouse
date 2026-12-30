//! Hand-drawn 3-item paper tray menu for InterestingMouse-Lite (Reveal-only edition).
use super::{palette, palette::ink, PaperKit, MENU, WHEELS};
use crate::{
    platform::{self, LayeredWindow},
    settings::Settings,
};
use std::{
    collections::HashMap,
    path::Path,
    sync::{Arc, Mutex, OnceLock},
};
use windows::{
    core::{implement, Error as WinError, IUnknownImpl, Interface, Result as WinResult, BSTR, GUID, PCWSTR},
    Win32::{
        Foundation::{E_INVALIDARG, E_NOTIMPL, HWND, WPARAM},
        System::{
            Com::{IDispatch, IDispatch_Impl, ITypeInfo, DISPATCH_FLAGS, DISPPARAMS, EXCEPINFO},
            Ole::{DispGetIDsOfNames, DispInvoke, LoadRegTypeLib, LoadTypeLib},
            Variant::VARIANT,
        },
        UI::{
            Accessibility::{
                CreateStdAccessibleObject, IAccessible, IAccessible_Impl, LIBID_Accessibility,
                LresultFromObject, ROLE_SYSTEM_CHECKBUTTON, ROLE_SYSTEM_MENUPOPUP,
                ROLE_SYSTEM_PUSHBUTTON,
            },
            WindowsAndMessaging::{OBJID_CLIENT, OBJID_WINDOW},
        },
    },
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LiteAction {
    SwitchToFull,
    Startup,
    Exit,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum MenuKey {
    Cancel,
    Previous,
    Next,
    Confirm,
}

pub(super) type LiteKeys = super::MenuKeys<MenuKey>;

impl LiteKeys {
    pub(super) fn handle(&mut self, key: u32, down: bool, blocked: impl FnOnce() -> bool) -> bool {
        let command = match key {
            0x1b => MenuKey::Cancel,
            0x26 => MenuKey::Previous,
            0x28 | 0x09 => MenuKey::Next,
            0x0d | 0x20 => MenuKey::Confirm,
            _ => return false,
        };
        self.enqueue(key, down, blocked, command)
    }
}

#[derive(Clone)]
struct LiteRow {
    label: String,
    icon: &'static str,
    action: LiteAction,
    checked: Option<bool>,
}

struct LiteA11yState {
    hwnd: isize,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    scale: f32,
    rows: Vec<LiteRow>,
    hover: Option<usize>,
    pending: Option<LiteAction>,
    focus_request: Option<usize>,
}

static LITE_A11Y: OnceLock<Mutex<HashMap<isize, Arc<Mutex<LiteA11yState>>>>> = OnceLock::new();

fn lite_registry() -> &'static Mutex<HashMap<isize, Arc<Mutex<LiteA11yState>>>> {
    LITE_A11Y.get_or_init(|| Mutex::new(HashMap::new()))
}

fn lite_type_info() -> WinResult<ITypeInfo> {
    unsafe {
        let lib = LoadRegTypeLib(&LIBID_Accessibility, 1, 1, 0)
            .or_else(|_| LoadTypeLib(windows::core::w!("oleacc.dll")))?;
        lib.GetTypeInfoOfGuid(&IAccessible::IID)
    }
}

#[implement(IDispatch, IAccessible)]
struct LiteAccessible {
    state: Arc<Mutex<LiteA11yState>>,
}

impl LiteAccessible {
    fn child_index(var_id: &VARIANT) -> Option<Option<usize>> {
        let raw = unsafe { &var_id.Anonymous.Anonymous };
        if raw.vt.0 != 3 {
            return None;
        }
        let id = unsafe { raw.Anonymous.lVal };
        if id == 0 {
            Some(None)
        } else if id >= 1 {
            Some(Some((id - 1) as usize))
        } else {
            None
        }
    }
}

#[allow(non_snake_case)]
impl IDispatch_Impl for LiteAccessible_Impl {
    fn GetTypeInfoCount(&self) -> WinResult<u32> {
        Ok(1)
    }
    fn GetTypeInfo(&self, index: u32, _: u32) -> WinResult<ITypeInfo> {
        if index == 0 {
            lite_type_info()
        } else {
            Err(WinError::from_hresult(E_INVALIDARG))
        }
    }
    fn GetIDsOfNames(
        &self,
        _: *const GUID,
        names: *const PCWSTR,
        count: u32,
        _: u32,
        ids: *mut i32,
    ) -> WinResult<()> {
        unsafe { DispGetIDsOfNames(&lite_type_info()?, names, count, ids) }
    }
    fn Invoke(
        &self,
        id: i32,
        _: *const GUID,
        _: u32,
        flags: DISPATCH_FLAGS,
        params: *const DISPPARAMS,
        result: *mut VARIANT,
        exception: *mut EXCEPINFO,
        argerr: *mut u32,
    ) -> WinResult<()> {
        let interface: IAccessible = self.to_interface();
        unsafe {
            DispInvoke(
                interface.as_raw(),
                &lite_type_info()?,
                id,
                flags.0,
                params as *mut _,
                result,
                exception,
                argerr,
            )
        }
    }
}

#[allow(non_snake_case)]
impl IAccessible_Impl for LiteAccessible_Impl {
    fn accParent(&self) -> WinResult<IDispatch> {
        let hwnd = self.state.lock().unwrap_or_else(|e| e.into_inner()).hwnd;
        let mut raw = std::ptr::null_mut();
        unsafe {
            CreateStdAccessibleObject(
                HWND(hwnd as _),
                OBJID_WINDOW.0,
                &IAccessible::IID,
                &mut raw,
            )?;
            IAccessible::from_raw(raw).cast()
        }
    }
    fn accChildCount(&self) -> WinResult<i32> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Ok(guard.rows.len() as i32)
    }
    fn get_accChild(&self, _var_child: &VARIANT) -> WinResult<IDispatch> {
        Err(WinError::from_hresult(E_NOTIMPL))
    }
    fn get_accName(&self, var_id: &VARIANT) -> WinResult<BSTR> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        match LiteAccessible::child_index(var_id) {
            Some(None) => Ok(BSTR::from("InterestingMouse Lite")),
            Some(Some(idx)) => guard
                .rows
                .get(idx)
                .map(|r| BSTR::from(r.label.as_str()))
                .ok_or_else(|| WinError::from_hresult(E_INVALIDARG)),
            None => Err(WinError::from_hresult(E_INVALIDARG)),
        }
    }
    fn get_accValue(&self, _var_id: &VARIANT) -> WinResult<BSTR> {
        Ok(BSTR::new())
    }
    fn get_accDescription(&self, _var_id: &VARIANT) -> WinResult<BSTR> {
        Ok(BSTR::new())
    }
    fn get_accRole(&self, var_id: &VARIANT) -> WinResult<VARIANT> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let role = match LiteAccessible::child_index(var_id) {
            Some(None) => ROLE_SYSTEM_MENUPOPUP as i32,
            Some(Some(idx)) => {
                let row = guard
                    .rows
                    .get(idx)
                    .ok_or_else(|| WinError::from_hresult(E_INVALIDARG))?;
                if row.checked.is_some() {
                    ROLE_SYSTEM_CHECKBUTTON as i32
                } else {
                    ROLE_SYSTEM_PUSHBUTTON as i32
                }
            }
            None => return Err(WinError::from_hresult(E_INVALIDARG)),
        };
        Ok(VARIANT::from(role))
    }
    fn get_accState(&self, var_id: &VARIANT) -> WinResult<VARIANT> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let bits = match LiteAccessible::child_index(var_id) {
            Some(None) => 0i32,
            Some(Some(idx)) => {
                let row = guard
                    .rows
                    .get(idx)
                    .ok_or_else(|| WinError::from_hresult(E_INVALIDARG))?;
                let mut s = 0x0010_0000i32;
                if guard.hover == Some(idx) {
                    s |= 0x2 | 0x4;
                }
                if row.checked == Some(true) {
                    s |= 0x10;
                }
                s
            }
            None => return Err(WinError::from_hresult(E_INVALIDARG)),
        };
        Ok(VARIANT::from(bits))
    }
    fn get_accHelp(&self, _var_id: &VARIANT) -> WinResult<BSTR> {
        Ok(BSTR::new())
    }
    fn get_accHelpTopic(&self, psz_help_file: *mut BSTR, _var_id: &VARIANT) -> WinResult<i32> {
        if !psz_help_file.is_null() {
            unsafe { psz_help_file.write(BSTR::new()) };
        }
        Ok(-1)
    }
    fn get_accKeyboardShortcut(&self, _var_id: &VARIANT) -> WinResult<BSTR> {
        Ok(BSTR::new())
    }
    fn accFocus(&self) -> WinResult<VARIANT> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Ok(VARIANT::from(guard.hover.map_or(0i32, |i| (i + 1) as i32)))
    }
    fn accSelection(&self) -> WinResult<VARIANT> {
        self.accFocus()
    }
    fn get_accDefaultAction(&self, var_id: &VARIANT) -> WinResult<BSTR> {
        match LiteAccessible::child_index(var_id) {
            Some(Some(_)) => Ok(BSTR::from("Click")),
            _ => Ok(BSTR::new()),
        }
    }
    fn accSelect(&self, _flags_select: i32, var_id: &VARIANT) -> WinResult<()> {
        if let Some(Some(idx)) = LiteAccessible::child_index(var_id) {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if idx < guard.rows.len() {
                guard.focus_request = Some(idx);
                guard.hover = Some(idx);
                platform::scheduling::Target::Ui.notify();
                return Ok(());
            }
        }
        Err(WinError::from_hresult(E_INVALIDARG))
    }
    fn accLocation(
        &self,
        px_left: *mut i32,
        py_top: *mut i32,
        pcx_width: *mut i32,
        pcy_height: *mut i32,
        var_id: &VARIANT,
    ) -> WinResult<()> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let (l, t, w, h) = match LiteAccessible::child_index(var_id) {
            Some(None) => (guard.x, guard.y, guard.width, guard.height),
            Some(Some(idx)) if idx < guard.rows.len() => {
                row_bounds(guard.x, guard.y, guard.width, guard.scale, idx)
            }
            _ => return Err(WinError::from_hresult(E_INVALIDARG)),
        };
        unsafe {
            if !px_left.is_null() {
                *px_left = l;
            }
            if !py_top.is_null() {
                *py_top = t;
            }
            if !pcx_width.is_null() {
                *pcx_width = w;
            }
            if !pcy_height.is_null() {
                *pcy_height = h;
            }
        }
        Ok(())
    }
    fn accNavigate(&self, _nav_dir: i32, _var_start: &VARIANT) -> WinResult<VARIANT> {
        Err(WinError::from_hresult(E_NOTIMPL))
    }
    fn accHitTest(&self, x: i32, y: i32) -> WinResult<VARIANT> {
        let g = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if !(g.x..g.x + g.width).contains(&x) || !(g.y..g.y + g.height).contains(&y) {
            return Ok(VARIANT::default());
        }
        let row = hit_row((x, y), g.x, g.y, g.width, g.scale, g.rows.len());
        Ok(VARIANT::from(row.map_or(0, |i| i as i32 + 1)))
    }
    fn accDoDefaultAction(&self, var_id: &VARIANT) -> WinResult<()> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(Some(idx)) = LiteAccessible::child_index(var_id) {
            if let Some(action) = guard.rows.get(idx).map(|r| r.action) {
                guard.pending.get_or_insert(action);
                platform::scheduling::Target::Ui.notify();
                return Ok(());
            }
        }
        Err(WinError::from_hresult(E_INVALIDARG))
    }
    fn put_accName(&self, _var_id: &VARIANT, _psz_name: &BSTR) -> WinResult<()> {
        Err(WinError::from_hresult(E_NOTIMPL))
    }
    fn put_accValue(&self, _var_id: &VARIANT, _psz_value: &BSTR) -> WinResult<()> {
        Err(WinError::from_hresult(E_NOTIMPL))
    }
}

unsafe extern "system" fn lite_menu_proc(
    window: platform::Handle,
    message: u32,
    wparam: usize,
    lparam: isize,
) -> isize {
    if message == 0x003D && lparam as i32 == OBJID_CLIENT.0 {
        let found = lite_registry()
            .lock()
            .ok()
            .and_then(|map| map.get(&window).cloned());
        if let Some(state) = found {
            let acc: IAccessible = LiteAccessible { state }.into();
            return LresultFromObject(&IAccessible::IID, WPARAM(wparam), &acc).0;
        }
    }
    if message == 0x0021 {
        return 3; // MA_NOACTIVATE
    }
    platform::default_proc(window, message, wparam, lparam)
}

fn row_bounds(x: i32, y: i32, width: i32, scale: f32, index: usize) -> (i32, i32, i32, i32) {
    let pad = (LiteTrayUi::PADDING * scale).round() as i32;
    let edge = |i: usize| {
        y + ((LiteTrayUi::PADDING + i as f32 * LiteTrayUi::ROW_HEIGHT) * scale).round() as i32
    };
    let top = edge(index);
    (x + pad, top, width - pad * 2, edge(index + 1) - top)
}

fn hit_row(
    point: (i32, i32),
    x: i32,
    y: i32,
    width: i32,
    scale: f32,
    rows: usize,
) -> Option<usize> {
    (0..rows).find(|&i| {
        let (l, t, w, h) = row_bounds(x, y, width, scale, i);
        (l..l + w).contains(&point.0) && (t..t + h).contains(&point.1)
    })
}

struct LiteMenu {
    last_point: Option<(i32, i32)>,
    window: LayeredWindow,
    canvas: crate::frontend::Canvas,
    background_image: crate::frontend::Image,
    rows: Vec<LiteRow>,
    hover: Option<usize>,
    x: i32,
    y: i32,
    width: f32,
    height: f32,
    scale: f32,
    dirty: bool,
    a11y: Arc<Mutex<LiteA11yState>>,
}

impl Drop for LiteMenu {
    fn drop(&mut self) {
        if let Ok(mut map) = lite_registry().lock() {
            map.remove(&self.window.hwnd);
        }
    }
}

pub struct LiteTrayUi {
    kit: PaperKit,
    menu: Option<LiteMenu>,
    startup: bool,
    left: bool,
    right: bool,
    pub(crate) offscreen: bool,
    #[cfg(test)]
    pub(crate) test_input: Option<((i32, i32), bool, bool)>,
}

impl LiteTrayUi {
    const PADDING: f32 = 14.0;
    const ROW_HEIGHT: f32 = 38.0;

    pub fn new(assets: &Path) -> Result<Self, String> {
        palette::refresh();
        Ok(Self {
            kit: PaperKit::load(assets)?,
            menu: None,
            startup: false,
            left: false,
            right: false,
            offscreen: false,
            #[cfg(test)]
            test_input: None,
        })
    }

    fn build_rows(settings: &Settings, startup: bool) -> Vec<LiteRow> {
        vec![
            LiteRow {
                label: settings
                    .label("切换完整版", "Switch to full version")
                    .into(),
                icon: "icon.swap",
                action: LiteAction::SwitchToFull,
                checked: None,
            },
            LiteRow {
                label: settings.label("开机启动", "Run at startup").into(),
                icon: "icon.start",
                action: LiteAction::Startup,
                checked: Some(startup),
            },
            LiteRow {
                label: settings.label("退出", "Exit").into(),
                icon: "icon.exit",
                action: LiteAction::Exit,
                checked: None,
            },
        ]
    }

    pub fn set_startup(&mut self, enabled: bool) {
        if self.startup != enabled {
            self.startup = enabled;
            if let Some(menu) = &mut self.menu {
                if let Some(row) = menu
                    .rows
                    .iter_mut()
                    .find(|r| r.action == LiteAction::Startup)
                {
                    row.checked = Some(enabled);
                }
                menu.dirty = true;
            }
        }
    }

    pub fn is_open(&self) -> bool {
        self.menu.is_some()
    }

    pub fn invalidate(&mut self) {
        if let Some(menu) = &mut self.menu {
            menu.dirty = true;
        }
    }

    pub fn close(&mut self) {
        self.menu = None;
        if let Ok(mut route) = MENU.lock() {
            route.areas.clear();
            route.lite = None;
        }
        if let Ok(mut wheels) = WHEELS.lock() {
            wheels.clear();
        }
    }

    pub fn raise(&self) {
        if let Some(menu) = &self.menu {
            if menu.window.visible {
                menu.window.raise();
            }
        }
    }

    pub fn open(&mut self, settings: &Settings, x: i32, y: i32, dpi: u32) -> Result<(), String> {
        self.close();
        palette::refresh();
        let scale = (dpi.max(96) as f32) / 96.0;
        let rows = Self::build_rows(settings, self.startup);
        let width = if settings.english { 300.0 } else { 260.0 };
        let height = 24.0 + rows.len() as f32 * Self::ROW_HEIGHT;
        let work = platform::work_area(if self.offscreen {
            (x, y)
        } else {
            platform::cursor_position()
        });
        let x = x.clamp(
            work.left,
            (work.right - ((width + 8.0) * scale) as i32).max(work.left),
        );
        let y = y.clamp(
            work.top,
            (work.bottom - ((height + 8.0) * scale) as i32).max(work.top),
        );
        let (bg_w, bg_h, background_image) =
            self.kit.sheet_image("main", width, height, scale)?;
        let canvas = crate::frontend::Canvas::new(bg_w, bg_h)?;
        let window =
            LayeredWindow::with_proc("InterestingMouse.Rust.Menu.0", false, lite_menu_proc)?;
        let a11y = Arc::new(Mutex::new(LiteA11yState {
            hwnd: window.hwnd,
            x,
            y,
            width: (width * scale) as i32,
            height: (height * scale) as i32,
            scale,
            rows: rows.clone(),
            hover: None,
            pending: None,
            focus_request: None,
        }));
        if let Ok(mut map) = lite_registry().lock() {
            map.insert(window.hwnd, a11y.clone());
        }
        self.left = !self.offscreen && platform::key_down(1);
        self.right = !self.offscreen && platform::key_down(2);
        self.menu = Some(LiteMenu {
            last_point: None,
            window,
            canvas,
            background_image,
            rows,
            hover: None,
            x,
            y,
            width,
            height,
            scale,
            dirty: true,
            a11y,
        });
        self.sync_areas();
        self.render(settings)
    }

    fn sync_areas(&self) {
        if let Ok(mut route) = MENU.lock() {
            route.areas.clear();
            if let Some(m) = &self.menu {
                route.lite.get_or_insert_with(LiteKeys::new);
                route.areas.push((
                    m.x,
                    m.y,
                    (m.width * m.scale) as i32,
                    (m.height * m.scale) as i32,
                ));
            }
        }
    }

    fn render(&mut self, settings: &Settings) -> Result<(), String> {
        let Some(menu) = &mut self.menu else {
            return Ok(());
        };
        menu.rows = Self::build_rows(settings, self.startup);
        let s = menu.scale;
        let pad = Self::PADDING;
        let inner_w = menu.width - 2.0 * pad;
        menu.canvas.begin_image(menu.background_image.clone());
        menu.canvas.clip_rect(
            pad * s,
            pad * s,
            inner_w * s,
            (menu.height - pad - 10.0) * s,
        );
        let mut y = pad;
        for (i, row) in menu.rows.iter().enumerate() {
            let h = Self::ROW_HEIGHT;
            if menu.hover == Some(i) {
                self.kit.shape(
                    &mut menu.canvas,
                    &format!("shade.{}x{}", inner_w as u32, h as u32),
                    pad * s,
                    y * s,
                    s,
                );
            }
            if !row.icon.is_empty() {
                self.kit.shape(
                    &mut menu.canvas,
                    row.icon,
                    (pad + 10.0) * s,
                    (y + (h - 18.0) / 2.0) * s,
                    s,
                );
            }
            let is_switch = row.checked.is_some();
            if let Some(on) = row.checked {
                self.kit.shape(
                    &mut menu.canvas,
                    if on { "switch.on" } else { "switch.off" },
                    (pad + inner_w - 46.0) * s,
                    (y + (h - 20.0) / 2.0) * s,
                    s,
                );
            }
            let left = if row.icon.is_empty() { 10.0 } else { 40.0 };
            let right = inner_w - if is_switch { 58.0 } else { 10.0 };
            menu.canvas.text_layout(
                (pad + left) * s,
                y * s,
                (right - left) * s,
                h * s,
                &row.label,
                14.0 * s,
                ink(),
                false,
                "Microsoft YaHei UI",
                4096,
                0,
                1,
                3,
            );
            y += h;
        }
        if self.offscreen {
            menu.canvas.finish()?;
        } else {
            menu.window.paint_retained(
                menu.canvas.width,
                menu.canvas.height,
                menu.x,
                menu.y,
                255,
                |pixels, recreated| menu.canvas.finish_into(Some(pixels), recreated),
            )?;
        }
        menu.dirty = false;
        if let Ok(mut state) = menu.a11y.lock() {
            state.rows = menu.rows.clone();
            state.hover = menu.hover;
            state.x = menu.x;
            state.y = menu.y;
            state.width = (menu.width * s) as i32;
            state.height = (menu.height * s) as i32;
            state.scale = s;
        }
        Ok(())
    }

    pub fn tick(&mut self, settings: &Settings, dpi: u32) -> Result<Option<LiteAction>, String> {
        if self.menu.is_none() {
            return Ok(None);
        }
        if let Ok(mut wheels) = WHEELS.lock() {
            wheels.clear();
        }
        let scale = (dpi.max(96) as f32) / 96.0;
        let palette_changed = palette::refresh();
        if let Some(menu) = &mut self.menu {
            if palette_changed || (menu.scale - scale).abs() > 0.01 {
                menu.scale = scale;
                let (bg_w, bg_h, bg_img) =
                    self.kit.sheet_image("main", menu.width, menu.height, scale)?;
                menu.background_image = bg_img;
                menu.canvas = crate::frontend::Canvas::new(bg_w, bg_h)?;
                menu.dirty = true;
            }
        }
        self.sync_areas();

        // A tick may contain keyboard, pointer and accessibility input. Resolve
        // one selection, and let dismissal veto every pending action.
        let mut action = None;
        let mut focus = None;
        if let Some(menu) = &self.menu {
            if let Ok(mut state) = menu.a11y.lock() {
                action = state.pending.take();
                focus = state.focus_request.take();
            }
        }

        let (point, left_now, right_now) = {
            #[cfg(test)]
            if let Some(input) = self.test_input {
                input
            } else {
                (
                    platform::cursor_position(),
                    !self.offscreen && platform::key_down(1),
                    !self.offscreen && platform::key_down(2),
                )
            }
            #[cfg(not(test))]
            {
                (
                    platform::cursor_position(),
                    !self.offscreen && platform::key_down(1),
                    !self.offscreen && platform::key_down(2),
                )
            }
        };
        let left_pressed = left_now && !self.left;
        let right_pressed = right_now && !self.right;
        self.left = left_now;
        self.right = right_now;

        let keys = MENU
            .lock()
            .ok()
            .and_then(|mut route| {
                route
                    .lite
                    .as_mut()
                    .map(|keys| std::mem::take(&mut keys.pending))
            })
            .unwrap_or_default();

        let mut should_close = false;
        if let Some(menu) = &mut self.menu {
            let w_px = (menu.width * menu.scale) as i32;
            let h_px = (menu.height * menu.scale) as i32;
            let inside = point.0 >= menu.x
                && point.1 >= menu.y
                && point.0 < menu.x + w_px
                && point.1 < menu.y + h_px;
            // A stationary pointer must not steal keyboard or MSAA focus between frames.
            if menu.last_point != Some(point) || left_pressed {
                menu.last_point = Some(point);
                let hit = hit_row(point, menu.x, menu.y, w_px, menu.scale, menu.rows.len());
                if menu.hover != hit {
                    menu.hover = hit;
                    menu.dirty = true;
                }
                if left_pressed {
                    if let Some(idx) = hit {
                        action.get_or_insert(menu.rows[idx].action);
                    }
                }
            }
            if !inside && (left_pressed || right_pressed) {
                should_close = true;
            }
            if let Some(idx) = focus {
                menu.hover = Some(idx);
                menu.dirty = true;
            }

            for key in keys {
                match key {
                    MenuKey::Cancel => {
                        should_close = true;
                        break;
                    }
                    MenuKey::Previous => {
                        // Up
                        let count = menu.rows.len();
                        menu.hover = Some(match menu.hover {
                            Some(0) | None => count.saturating_sub(1),
                            Some(i) => i - 1,
                        });
                        menu.dirty = true;
                    }
                    MenuKey::Next => {
                        // Down / Tab
                        let count = menu.rows.len();
                        menu.hover = Some(match menu.hover {
                            Some(i) if i + 1 < count => i + 1,
                            _ => 0,
                        });
                        menu.dirty = true;
                    }
                    MenuKey::Confirm => {
                        // Enter / Space
                        if let Some(idx) = menu.hover {
                            action.get_or_insert(menu.rows[idx].action);
                        }
                    }
                }
            }
        }

        if should_close {
            self.close();
            return Ok(None);
        }
        if matches!(action, Some(LiteAction::SwitchToFull | LiteAction::Exit)) {
            self.close();
            return Ok(action);
        }
        if self.menu.as_ref().is_some_and(|m| m.dirty) {
            self.render(settings)?;
        }
        Ok(action)
    }

    #[cfg(test)]
    pub fn snapshot(&mut self, settings: &Settings, path: &Path) -> Result<(), String> {
        self.close();
        self.offscreen = true;
        let result = self.open(settings, 0, 0, 96).and_then(|_| {
            self.menu
                .as_ref()
                .ok_or_else(|| "Lite menu missing".to_string())?
                .canvas
                .save_png(path)
        });
        self.close();
        self.offscreen = false;
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys_pressed(keys: &[u32]) {
        for &key in keys {
            assert!(crate::ui::route_key(key, true, || false));
            assert!(crate::ui::route_key(key, false, || false));
        }
    }

    #[test]
    fn lite_keyboard_only_claims_its_commands_and_repeats_navigation() {
        let mut input = LiteKeys::new();
        for vk in 0..=255 {
            let used = matches!(vk, 0x09 | 0x0d | 0x1b | 0x20 | 0x26 | 0x28);
            assert_eq!(input.handle(vk, true, || false), used);
            assert_eq!(input.handle(vk, false, || false), used);
        }
        input.pending.clear();
        for _ in 0..3 {
            input.handle(0x28, true, || false);
        }
        assert_eq!(input.pending, [MenuKey::Next; 3]);
        for vk in [0x0d, 0x20] {
            input.pending.clear();
            assert!(!input.handle(vk, true, || true));
            for _ in 0..3 {
                input.handle(vk, true, || false);
            }
            assert_eq!(input.pending, [MenuKey::Confirm]);
            input.pending.clear();
            input.handle(vk, true, || false);
            assert!(input.pending.is_empty());
            assert!(input.handle(vk, false, || true));
            input.handle(vk, true, || false);
            assert_eq!(input.pending, [MenuKey::Confirm]);
            input.handle(vk, false, || false);
        }
    }

    #[test]
    fn lite_paper_menu_renders_exact_three_actions_and_handles_clicks_and_keys() {
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
        let home = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/probes/lite-menu-test");
        std::fs::create_dir_all(&home).unwrap();
        let mut settings = Settings::load(home.clone()).unwrap();
        let mut ui = LiteTrayUi::new(&assets).unwrap();
        ui.set_startup(true);

        let rows_zh = LiteTrayUi::build_rows(&settings, true);
        assert_eq!(rows_zh.len(), 3);
        assert_eq!(rows_zh[0].label, "切换完整版");
        assert_eq!(rows_zh[1].label, "开机启动");
        assert_eq!(rows_zh[1].checked, Some(true));
        assert_eq!(rows_zh[2].label, "退出");

        ui.snapshot(&settings, &home.join("lite-zh.png")).unwrap();
        settings.english = true;
        ui.snapshot(&settings, &home.join("lite-en.png")).unwrap();
        settings.english = false;

        ui.offscreen = true;
        ui.open(&settings, 100, 100, 96).unwrap();
        // Click row 0 ("切换完整版")
        ui.test_input = Some(((180, 130), true, false));
        let actions = ui.tick(&settings, 96).unwrap();
        assert_eq!(actions, Some(LiteAction::SwitchToFull));
        assert!(!ui.is_open());

        // Reopen and use keyboard Down -> Down -> Enter ("开机启动")
        ui.test_input = Some(((10, 10), false, false));
        ui.open(&settings, 100, 100, 96).unwrap();
        keys_pressed(&[0x28, 0x28, 0x0d]);
        let actions = ui.tick(&settings, 96).unwrap();
        assert_eq!(actions, Some(LiteAction::Startup));
        assert!(ui.is_open());

        // An arrow and Enter normally arrive on different ticks.
        let menu = ui.menu.as_ref().unwrap();
        let (x, y) = (menu.x, menu.y);
        let obj: IAccessible = LiteAccessible {
            state: menu.a11y.clone(),
        }
        .into();
        for (i, dy) in [33, 71, 109].into_iter().enumerate() {
            let v = unsafe { obj.accHitTest(x + 80, y + dy).unwrap() };
            assert_eq!(LiteAccessible::child_index(&v), Some(Some(i)));
        }
        ui.test_input = Some(((x + 80, y + 109), false, false));
        ui.tick(&settings, 96).unwrap();
        keys_pressed(&[0x26]);
        ui.tick(&settings, 96).unwrap();
        ui.tick(&settings, 96).unwrap();
        keys_pressed(&[0x0d]);
        assert_eq!(ui.tick(&settings, 96).unwrap(), Some(LiteAction::Startup));
        unsafe { obj.accSelect(1, &VARIANT::from(1i32)).unwrap() };
        ui.tick(&settings, 96).unwrap();
        assert_eq!(ui.menu.as_ref().unwrap().hover, Some(0));
        ui.test_input = Some(((x + 80, y + 71), false, false));
        ui.tick(&settings, 96).unwrap();
        // Verify the path from the shared low-level hook through the menu, not
        // just the Lite key map. Inject no real global user input.
        for key in [
            0x31, 0x32, 0x33, 0x34, 0x25, 0x27, 0x08, 0x2e, 0x21, 0x22, 0x23, 0x24,
        ] {
            for down in [true, false] {
                assert!(!crate::ui::route_key(key, down, || false));
            }
        }
        for key in [0x0d, 0x20] {
            assert!(crate::ui::route_key(key, true, || false));
            assert_eq!(ui.tick(&settings, 96).unwrap(), Some(LiteAction::Startup));
            assert!(crate::ui::route_key(key, true, || false));
            assert_eq!(ui.tick(&settings, 96).unwrap(), None);
            assert!(crate::ui::route_key(key, false, || false));
            keys_pressed(&[key]);
            assert_eq!(ui.tick(&settings, 96).unwrap(), Some(LiteAction::Startup));
        }
        unsafe { obj.accDoDefaultAction(&VARIANT::from(3i32)).unwrap() };
        ui.test_input = Some(((x + 80, y + 33), true, false));
        keys_pressed(&[0x1b]);
        assert_eq!(ui.tick(&settings, 96).unwrap(), None);
        assert!(!ui.is_open());
        assert!(!crate::ui::route_key(0x0d, true, || false));

        // Cancel takes precedence over confirmation anywhere in the batch.
        for row in [33, 71, 109] {
            for keys in [[0x1b, 0x0d], [0x20, 0x1b]] {
                ui.open(&settings, 100, 100, 96).unwrap();
                ui.test_input = Some(((x + 80, y + row), false, false));
                ui.tick(&settings, 96).unwrap();
                keys_pressed(&keys);
                assert!(ui.tick(&settings, 96).unwrap().is_none());
                assert!(!ui.is_open());
            }
        }
        ui.open(&settings, 100, 100, 96).unwrap();
        ui.test_input = Some(((x + 80, y + 71), false, false));
        ui.tick(&settings, 96).unwrap();
        keys_pressed(&[0x0d, 0x0d, 0x0d]);
        assert_eq!(ui.tick(&settings, 96).unwrap(), Some(LiteAction::Startup));
        // Press Down -> Enter ("退出")
        keys_pressed(&[0x28, 0x0d]);
        let actions = ui.tick(&settings, 96).unwrap();
        assert_eq!(actions, Some(LiteAction::Exit));
        assert!(!ui.is_open());
    }
}
