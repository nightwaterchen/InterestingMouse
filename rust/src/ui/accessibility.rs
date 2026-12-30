//! Standard MSAA objects for the actual menu HWNDs; callbacks only enqueue existing UI actions.
use super::*;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, OnceLock, Weak},
};
use windows::Win32::UI::{
    Controls,
    WindowsAndMessaging::{OBJID_CLIENT, OBJID_WINDOW},
};
use windows::{
    core::{implement, Error, IUnknownImpl, Interface, Result, BSTR, GUID, PCWSTR},
    Win32::{
        Foundation::{E_ACCESSDENIED, E_FAIL, E_INVALIDARG, E_NOTIMPL, HWND, WPARAM},
        System::{Com::*, Ole::*, Variant::VARIANT},
        UI::Accessibility::*,
    },
};
const STATE_SYSTEM_UNAVAILABLE: u32 = Controls::STATE_SYSTEM_UNAVAILABLE.0;
const STATE_SYSTEM_FOCUSABLE: u32 = Controls::STATE_SYSTEM_FOCUSABLE.0;
const STATE_SYSTEM_OFFSCREEN: u32 = Controls::STATE_SYSTEM_OFFSCREEN.0;
const STATE_SYSTEM_INVISIBLE: u32 = Controls::STATE_SYSTEM_INVISIBLE.0;
// oleacc.h MSAA state bits (these three are omitted from the generated Win32 metadata).
const STATE_SYSTEM_SELECTED: u32 = 0x2;
const STATE_SYSTEM_FOCUSED: u32 = 0x4;
const STATE_SYSTEM_CHECKED: u32 = 0x10;
#[derive(Clone)]
pub(super) enum Target {
    Row(usize),
    Slot(usize),
    Card(usize),
}
#[derive(Clone)]
pub(super) enum Command {
    Action(Action),
    Ring(usize),
    Focus(Target),
}
#[derive(Clone)]
enum Range {
    Slider(Page),
    Plate,
}
#[derive(Clone)]
struct Node {
    parent: Option<usize>,
    children: Vec<usize>,
    name: String,
    description: String,
    value: String,
    role: u32,
    state: u32,
    bounds: [i32; 4],
    action: Option<Command>,
    range: Option<Range>,
    focus: Option<Target>,
}
impl Node {
    fn new(name: impl Into<String>, role: u32, bounds: [i32; 4]) -> Self {
        Self {
            parent: None,
            children: vec![],
            name: name.into(),
            description: String::new(),
            value: String::new(),
            role,
            state: 0,
            bounds,
            action: None,
            range: None,
            focus: None,
        }
    }
}
pub(super) struct Tree {
    hwnd: isize,
    alive: bool,
    burst_scale: Option<f32>,
    nodes: Vec<Node>,
}
type Shared = Arc<Mutex<Tree>>;
static WINDOWS: OnceLock<Mutex<HashMap<isize, Weak<Mutex<Tree>>>>> = OnceLock::new();
static REQUESTS: Mutex<Vec<(isize, Command)>> = Mutex::new(Vec::new());
pub(super) fn drain() -> Vec<(isize, Command)> {
    REQUESTS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .drain(..)
        .collect()
}
pub(super) fn attach(hwnd: isize, burst_scale: Option<f32>) -> Shared {
    let tree = Arc::new(Mutex::new(Tree {
        hwnd,
        alive: true,
        burst_scale,
        nodes: vec![Node::new("InterestingMouse", ROLE_SYSTEM_MENUPOPUP, [0; 4])],
    }));
    WINDOWS
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(hwnd, Arc::downgrade(&tree));
    tree
}
pub(super) unsafe extern "system" fn menu_proc(
    hwnd: isize,
    msg: u32,
    wparam: usize,
    lparam: isize,
) -> isize {
    // The second press of a double-click arrives as WM_LBUTTONDBLCLK.
    if matches!(msg, 0x201 | 0x203) {
        let tree = WINDOWS
            .get()
            .and_then(|m| m.lock().ok()?.get(&hwnd)?.upgrade());
        if let Some(scale) = tree.and_then(|t| t.lock().ok()?.burst_scale) {
            let x = (lparam as i16) as f32 / scale;
            let y = ((lparam >> 16) as i16) as f32 / scale;
            if let Some(pick) = music::hit(2, x, y) {
                REQUESTS
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .push((hwnd, Command::Action(music::action(2, pick, x))));
            }
            return 0;
        }
    }
    if msg == 0x3d && lparam as i32 == OBJID_CLIENT.0 {
        let tree = WINDOWS
            .get()
            .and_then(|m| m.lock().ok()?.get(&hwnd)?.upgrade());
        if let Some(tree) = tree {
            let object = Provider::object(tree, 0);
            return unsafe { LresultFromObject(&IAccessible::IID, WPARAM(wparam), &object).0 };
        }
    }
    if msg == 0x82 {
        if let Some(map) = WINDOWS.get() {
            if let Some(tree) = map
                .lock()
                .ok()
                .and_then(|mut m| m.remove(&hwnd))
                .and_then(|w| w.upgrade())
            {
                tree.lock().unwrap_or_else(|e| e.into_inner()).alive = false;
            }
        }
    }
    unsafe { platform::default_proc(hwnd, msg, wparam, lparam) }
}
#[implement(IAccessible)]
struct Provider {
    tree: Shared,
    index: usize,
}
impl Provider {
    fn object(tree: Shared, index: usize) -> IAccessible {
        Self { tree, index }.into()
    }
    fn resolve(&self, child: &VARIANT) -> Result<usize> {
        let id = i32::try_from(child).map_err(|_| Error::from_hresult(E_INVALIDARG))?;
        let tree = self.tree.lock().unwrap_or_else(|e| e.into_inner());
        if !tree.alive {
            return Err(Error::from_hresult(E_FAIL));
        }
        if id == 0 && self.index < tree.nodes.len() {
            Ok(self.index)
        } else if self.index == 0 && id >= 0x1000 && (id as usize - 0x1000) < tree.nodes.len() {
            Ok(id as usize - 0x1000)
        } else if id > 0 {
            tree.nodes
                .get(self.index)
                .and_then(|n| n.children.get(id as usize - 1))
                .copied()
                .ok_or_else(|| Error::from_hresult(E_INVALIDARG))
        } else {
            Err(Error::from_hresult(E_INVALIDARG))
        }
    }
    fn node(&self, child: &VARIANT) -> Result<Node> {
        let index = self.resolve(child)?;
        self.tree
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .nodes
            .get(index)
            .cloned()
            .ok_or_else(|| Error::from_hresult(E_INVALIDARG))
    }
    fn enqueue(&self, node: &Node, command: Command) -> Result<()> {
        if node.state & STATE_SYSTEM_UNAVAILABLE != 0 {
            return Err(Error::from_hresult(E_ACCESSDENIED));
        }
        let tree = self.tree.lock().unwrap_or_else(|e| e.into_inner());
        if !tree.alive {
            return Err(Error::from_hresult(E_FAIL));
        }
        REQUESTS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((tree.hwnd, command));
        Ok(())
    }
}
fn info() -> Result<ITypeInfo> {
    unsafe {
        let lib = LoadRegTypeLib(&LIBID_Accessibility, 1, 1, 0)
            .or_else(|_| LoadTypeLib(windows::core::w!("oleacc.dll")))?;
        lib.GetTypeInfoOfGuid(&IAccessible::IID)
    }
}
impl IDispatch_Impl for Provider_Impl {
    fn GetTypeInfoCount(&self) -> Result<u32> {
        Ok(1)
    }
    fn GetTypeInfo(&self, index: u32, _: u32) -> Result<ITypeInfo> {
        if index == 0 {
            info()
        } else {
            Err(Error::from_hresult(E_INVALIDARG))
        }
    }
    fn GetIDsOfNames(
        &self,
        _: *const GUID,
        names: *const PCWSTR,
        count: u32,
        _: u32,
        ids: *mut i32,
    ) -> Result<()> {
        unsafe { DispGetIDsOfNames(&info()?, names, count, ids) }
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
    ) -> Result<()> {
        let interface: IAccessible = self.to_interface();
        unsafe {
            DispInvoke(
                interface.as_raw(),
                &info()?,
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
impl IAccessible_Impl for Provider_Impl {
    fn accParent(&self) -> Result<IDispatch> {
        let tree = self.tree.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(parent) = tree.nodes.get(self.index).and_then(|n| n.parent) {
            return Provider::object(self.tree.clone(), parent).cast();
        }
        let hwnd = tree.hwnd;
        drop(tree);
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
    fn accChildCount(&self) -> Result<i32> {
        Ok(self.node(&VARIANT::from(0))?.children.len() as i32)
    }
    fn get_accChild(&self, child: &VARIANT) -> Result<IDispatch> {
        Provider::object(self.tree.clone(), self.resolve(child)?).cast()
    }
    fn get_accName(&self, child: &VARIANT) -> Result<BSTR> {
        Ok(self.node(child)?.name.into())
    }
    fn get_accValue(&self, child: &VARIANT) -> Result<BSTR> {
        Ok(self.node(child)?.value.into())
    }
    fn get_accDescription(&self, child: &VARIANT) -> Result<BSTR> {
        Ok(self.node(child)?.description.into())
    }
    fn get_accRole(&self, child: &VARIANT) -> Result<VARIANT> {
        Ok(VARIANT::from(self.node(child)?.role as i32))
    }
    fn get_accState(&self, child: &VARIANT) -> Result<VARIANT> {
        Ok(VARIANT::from(self.node(child)?.state as i32))
    }
    fn get_accHelp(&self, child: &VARIANT) -> Result<BSTR> {
        self.get_accDescription(child)
    }
    fn get_accHelpTopic(&self, file: *mut BSTR, _: &VARIANT) -> Result<i32> {
        if !file.is_null() {
            unsafe { file.write(BSTR::new()) }
        }
        Ok(-1)
    }
    fn get_accKeyboardShortcut(&self, _: &VARIANT) -> Result<BSTR> {
        Ok(BSTR::new())
    }
    fn accFocus(&self) -> Result<VARIANT> {
        let tree = self.tree.lock().unwrap_or_else(|e| e.into_inner());
        let focused = tree
            .nodes
            .iter()
            .enumerate()
            .find(|(i, n)| n.state & STATE_SYSTEM_FOCUSED != 0 && within(&tree, *i, self.index))
            .map(|(i, _)| i);
        drop(tree);
        Ok(focused
            .map(|i| {
                Provider::object(self.tree.clone(), i)
                    .cast::<IDispatch>()
                    .map(VARIANT::from)
            })
            .transpose()?
            .unwrap_or_default())
    }
    fn accSelection(&self) -> Result<VARIANT> {
        self.accFocus()
    }
    fn get_accDefaultAction(&self, child: &VARIANT) -> Result<BSTR> {
        let n = self.node(child)?;
        Ok(if n.action.is_some() {
            if n.role == ROLE_SYSTEM_CHECKBUTTON {
                "切换 / Toggle"
            } else {
                "选择 / Activate"
            }
        } else {
            ""
        }
        .into())
    }
    fn accSelect(&self, _: i32, child: &VARIANT) -> Result<()> {
        let n = self.node(child)?;
        if let Some(target) = n.focus.clone() {
            self.enqueue(&n, Command::Focus(target))
        } else {
            Ok(())
        }
    }
    fn accLocation(
        &self,
        x: *mut i32,
        y: *mut i32,
        w: *mut i32,
        h: *mut i32,
        child: &VARIANT,
    ) -> Result<()> {
        if x.is_null() || y.is_null() || w.is_null() || h.is_null() {
            return Err(Error::from_hresult(E_INVALIDARG));
        }
        let b = self.node(child)?.bounds;
        unsafe {
            x.write(b[0]);
            y.write(b[1]);
            w.write(b[2]);
            h.write(b[3]);
        }
        Ok(())
    }
    fn accNavigate(&self, direction: i32, child: &VARIANT) -> Result<VARIANT> {
        let at = self.resolve(child)?;
        let tree = self.tree.lock().unwrap_or_else(|e| e.into_inner());
        let node = &tree.nodes[at];
        let target = match direction {
            7 => node.children.first().copied(),
            8 => node.children.last().copied(),
            5 | 6 | 1 | 2 | 3 | 4 => node.parent.and_then(|p| {
                let peers = &tree.nodes[p].children;
                let pos = peers.iter().position(|&i| i == at)?;
                if matches!(direction, 6 | 1 | 3) {
                    pos.checked_sub(1).and_then(|i| peers.get(i)).copied()
                } else {
                    peers.get(pos + 1).copied()
                }
            }),
            _ => None,
        };
        drop(tree);
        Ok(target
            .map(|i| {
                Provider::object(self.tree.clone(), i)
                    .cast::<IDispatch>()
                    .map(VARIANT::from)
            })
            .transpose()?
            .unwrap_or_default())
    }
    fn accHitTest(&self, x: i32, y: i32) -> Result<VARIANT> {
        let tree = self.tree.lock().unwrap_or_else(|e| e.into_inner());
        let at = tree
            .nodes
            .iter()
            .enumerate()
            .rev()
            .find(|(i, n)| {
                within(&tree, *i, self.index)
                    && n.state & STATE_SYSTEM_OFFSCREEN == 0
                    && x >= n.bounds[0]
                    && y >= n.bounds[1]
                    && x < n.bounds[0] + n.bounds[2]
                    && y < n.bounds[1] + n.bounds[3]
            })
            .map(|(i, _)| i);
        drop(tree);
        Ok(at
            .map(|i| {
                Provider::object(self.tree.clone(), i)
                    .cast::<IDispatch>()
                    .map(VARIANT::from)
            })
            .transpose()?
            .unwrap_or_default())
    }
    fn accDoDefaultAction(&self, child: &VARIANT) -> Result<()> {
        let n = self.node(child)?;
        if let Some(command) = n.action.clone() {
            self.enqueue(&n, command)
        } else {
            Err(Error::from_hresult(E_NOTIMPL))
        }
    }
    fn put_accName(&self, _: &VARIANT, _: &BSTR) -> Result<()> {
        Err(Error::from_hresult(E_ACCESSDENIED))
    }
    fn put_accValue(&self, child: &VARIANT, value: &BSTR) -> Result<()> {
        let n = self.node(child)?;
        let text = value.to_string();
        let v = text
            .trim()
            .trim_end_matches('%')
            .trim()
            .parse::<f64>()
            .map_err(|_| Error::from_hresult(E_INVALIDARG))?;
        if !v.is_finite() {
            return Err(Error::from_hresult(E_INVALIDARG));
        }
        let action = match n.range.as_ref() {
            Some(Range::Slider(page)) => {
                let (_, min, max, _) = slider_values(page);
                if v < min || v > max {
                    return Err(Error::from_hresult(E_INVALIDARG));
                }
                slider::setting_action(page, v)
            }
            Some(Range::Plate) => {
                let side = v as i64;
                if v != side as f64 || !music::SIDES.contains(&side) {
                    return Err(Error::from_hresult(E_INVALIDARG));
                }
                Action::Set("/musicLooks/chladniSides".into(), json!(side))
            }
            None => return Err(Error::from_hresult(E_ACCESSDENIED)),
        };
        self.enqueue(&n, Command::Action(action))
    }
}
fn add(nodes: &mut Vec<Node>, parent: usize, mut node: Node) -> usize {
    let id = nodes.len();
    node.parent = Some(parent);
    nodes[parent].children.push(id);
    nodes.push(node);
    id
}
fn within(tree: &Tree, mut at: usize, root: usize) -> bool {
    loop {
        if at == root {
            return true;
        }
        let Some(parent) = tree.nodes.get(at).and_then(|n| n.parent) else {
            return false;
        };
        at = parent;
    }
}
fn bounds(menu: &Menu, x: f32, y: f32, w: f32, h: f32) -> [i32; 4] {
    [
        menu.x + (x * menu.scale).round() as i32,
        menu.y + (y * menu.scale).round() as i32,
        (w * menu.scale).round() as i32,
        (h * menu.scale).round() as i32,
    ]
}
fn actionable(
    mut n: Node,
    action: Command,
    enabled: bool,
    focus: Option<Target>,
    focused: bool,
) -> Node {
    n.action = Some(action);
    n.focus = focus;
    n.state = STATE_SYSTEM_FOCUSABLE
        | if !enabled {
            STATE_SYSTEM_UNAVAILABLE
        } else {
            0
        }
        | if focused {
            STATE_SYSTEM_FOCUSED | STATE_SYSTEM_SELECTED
        } else {
            0
        };
    n
}
pub(super) fn publish(menu: &Menu, s: &Settings) {
    let mut nodes = vec![Node::new(
        match menu.page {
            Page::Main => s.label("InterestingMouse 菜单", "InterestingMouse menu"),
            Page::Gallery => s.label("鼠标图标缩略图", "Cursor thumbnails"),
            Page::Widgets => s.label("小组件", "Widgets"),
            Page::Audio => s.label("音频响应", "Audio response"),
            _ => s.label("InterestingMouse 子菜单", "InterestingMouse submenu"),
        },
        ROLE_SYSTEM_MENUPOPUP,
        bounds(menu, 0.0, 0.0, menu.width, menu.height),
    )];
    if menu.page == Page::Widgets {
        for (i, (zh, en, key)) in [
            ("单独封面", "Single cover", "/desktopMusicWidget/enabled"),
            ("封面簇", "Cover cluster", "/desktopCoverCluster/enabled"),
        ]
        .into_iter()
        .enumerate()
        {
            let mut n = actionable(
                Node::new(
                    if s.english {
                        format!("{en}, click to show or close")
                    } else {
                        format!("{zh}，点击显示或关闭")
                    },
                    ROLE_SYSTEM_CHECKBUTTON,
                    bounds(menu, 22.0 + i as f32 * 211.0, 20.0, 197.0, 235.0),
                ),
                Command::Action(Action::Toggle(key.into())),
                true,
                Some(Target::Card(i)),
                menu.hover == Some(i),
            );
            if s.boolean(key, false) {
                n.state |= STATE_SYSTEM_CHECKED
            }
            n.description = s.label("点击显示或关闭", "Click to show or close").into();
            add(&mut nodes, 0, n);
        }
        slider_node(
            &mut nodes,
            menu,
            s,
            Page::ClusterCount,
            233.0,
            262.0,
            197.0,
            Some(Target::Card(2)),
            menu.hover == Some(2),
        );
        for (index, y, height, zh, en, role) in [
            (3, 20.0, 235.0, "便签", "Sticky note", ROLE_SYSTEM_CHECKBUTTON),
            (4, 262.0, 33.0, "编辑便签", "Edit note", ROLE_SYSTEM_PUSHBUTTON),
        ] {
            let mut node = actionable(
                Node::new(s.label(zh, en), role, bounds(menu, 444.0, y, 197.0, height)),
                Command::Action(widget_menu_action(index).unwrap()),
                true,
                Some(Target::Card(index)),
                menu.hover == Some(index),
            );
            if index == 3 {
                if s.boolean("/desktopNote/enabled", false) {
                    node.state |= STATE_SYSTEM_CHECKED;
                }
                node.description = s.label("点击显示或关闭", "Click to show or close").into();
            }
            add(&mut nodes, 0, node);
        }
        let mut dodge_node = actionable(
            Node::new(
                s.label("鼠标避让", "Mouse dodge"),
                ROLE_SYSTEM_CHECKBUTTON,
                bounds(menu, 28.0, 339.0, 607.0, 50.0),
            ),
            Command::Action(widget_menu_action(5).unwrap()),
            true,
            Some(Target::Card(5)),
            menu.hover == Some(5),
        );
        if s.boolean("desktopWidgetMouseDodge", false) {
            dodge_node.state |= STATE_SYSTEM_CHECKED;
        }
        dodge_node.description = s
            .label(
                "置顶时封面散开，可点击下方窗口。按住触发键可操作封面",
                "Pinned covers spread for clicks below. Hold the trigger key to use the covers.",
            )
            .into();
        add(&mut nodes, 0, dodge_node);
    } else if menu.page == Page::Gallery {
        let grid = GalleryGrid::new(menu.width);
        let mut tx = 28.0;
        for (zh, en, theme) in [
            ("标准", "Standard", 0),
            ("黑色", "Black", 1),
            ("群星", "Astra", 4),
            ("卡通手", "Cartoon hand", 2),
            ("自定义", "Custom", 3),
        ] {
            let label = s.label(zh, en);
            let w = menu
                .canvas
                .measure_text(label, 14.0 * menu.scale, theme_number(s) == theme)
                / menu.scale;
            let mut n = actionable(
                Node::new(label, ROLE_SYSTEM_PAGETAB, bounds(menu, tx, 16.0, w, 19.0)),
                Command::Action(Action::Set("cursorTheme".into(), json!(theme))),
                true,
                None,
                false,
            );
            if theme_number(s) == theme {
                n.state |= STATE_SYSTEM_SELECTED
            }
            add(&mut nodes, 0, n);
            tx += w + 20.0;
        }
        let gallery = add(
            &mut nodes,
            0,
            Node::new(
                s.label("鼠标图标缩略图", "Cursor thumbnails"),
                ROLE_SYSTEM_LIST,
                bounds(
                    menu,
                    GalleryGrid::LEFT,
                    GalleryGrid::TOP,
                    grid.width,
                    GalleryGrid::HEIGHT,
                ),
            ),
        );
        let labels = cursor_labels(s.english);
        for (i, &slot) in GALLERY_KINDS.iter().enumerate() {
            let (x, y) = grid.cell_origin(i);
            let n = actionable(
                Node::new(
                    labels[slot - 1],
                    ROLE_SYSTEM_LISTITEM,
                    bounds(menu, x, y, grid.cell_width(), GalleryGrid::ROW_HEIGHT),
                ),
                Command::Ring(slot),
                true,
                Some(Target::Slot(slot)),
                menu.hover == Some(slot),
            );
            add(&mut nodes, gallery, n);
        }
        if let Some(ring) = menu.ring.filter(|r| !r.closing && r.value > 0.5) {
            let (cx, cy) = grid.ring_center(ring.slot);
            for (i, (zh, en, code)) in [
                ("标准", "Standard", '0'),
                ("黑色", "Black", '1'),
                ("群星", "Astra", '4'),
                ("卡通手", "Cartoon hand", '2'),
            ]
            .into_iter()
            .enumerate()
            {
                let a = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::TAU / 4.0;
                let mut n = actionable(
                    Node::new(
                        s.label(zh, en),
                        ROLE_SYSTEM_RADIOBUTTON,
                        bounds(
                            menu,
                            cx + a.cos() * 53.0 - 21.0,
                            cy + a.sin() * 53.0 - 21.0,
                            42.0,
                            42.0,
                        ),
                    ),
                    Command::Action(Action::CustomStyle(ring.slot, code)),
                    true,
                    None,
                    false,
                );
                if s.text("customCursorStyles", "").chars().nth(ring.slot) == Some(code) {
                    n.state |= STATE_SYSTEM_CHECKED
                }
                add(&mut nodes, 0, n);
            }
            add(
                &mut nodes,
                0,
                actionable(
                    Node::new(
                        s.label("默认", "Default"),
                        ROLE_SYSTEM_PUSHBUTTON,
                        bounds(menu, cx - 13.0, cy - 13.0, 26.0, 26.0),
                    ),
                    Command::Action(Action::CustomStyle(ring.slot, '-')),
                    true,
                    None,
                    false,
                ),
            );
        }
        if theme_number(s) == 4 {
            let mut n = actionable(
                Node::new(
                    s.label("群星背景", "Astra background"),
                    ROLE_SYSTEM_MENUITEM,
                    bounds(menu, 20.0, 483.0, 444.0, 38.0),
                ),
                Command::Action(Action::Open(Page::Background)),
                true,
                Some(Target::Slot(GALLERY_ASTRA_BG_HOVER)),
                menu.hover == Some(GALLERY_ASTRA_BG_HOVER),
            );
            n.value = astra_background_detail(s).into();
            n.state |= STATE_SYSTEM_HASPOPUP;
            add(&mut nodes, 0, n);
        }
    } else if let Page::AudioLook(id) = menu.page {
        look_nodes(&mut nodes, menu, s, id);
    } else if menu.page == Page::TrailColor {
        trail_color_nodes(&mut nodes, menu, s);
    } else {
        let pad = if matches!(menu.page, Page::Main | Page::Language) {
            14.0
        } else {
            16.0
        };
        let mut y = pad - menu.scroll;
        for (i, row) in menu.rows.iter().enumerate() {
            let h = row_height(&menu.page, row);
            if let Action::Shortcut(name) = &row.action {
                let key =
                    presentation::key_label(presentation::effective_key(s, name.as_deref()), s);
                let button = if s.text("desktopRevealTriggerButton", "Middle") == "Right" {
                    s.label("鼠标右键", "Right click")
                } else {
                    s.label("鼠标中键", "Middle click")
                };
                let group = add(
                    &mut nodes,
                    0,
                    Node::new(
                        format!("{key} + {button}"),
                        ROLE_SYSTEM_GROUPING,
                        bounds(menu, pad, y, menu.width - 2.0 * pad, h),
                    ),
                );
                let mut n = actionable(
                    Node::new(
                        &key,
                        ROLE_SYSTEM_COMBOBOX,
                        bounds(menu, pad + 10.0, y + 3.0, 120.0, 34.0),
                    ),
                    Command::Action(Action::Open(Page::ActivationKey(name.clone()))),
                    true,
                    Some(Target::Row(i)),
                    menu.hover == Some(i),
                );
                n.value = key;
                n.state |= STATE_SYSTEM_HASPOPUP;
                add(&mut nodes, group, n);
                let mut n = actionable(
                    Node::new(
                        button,
                        ROLE_SYSTEM_COMBOBOX,
                        bounds(menu, pad + 155.0, y + 3.0, 122.0, 34.0),
                    ),
                    Command::Action(Action::Open(Page::TriggerButton)),
                    name.is_none(),
                    Some(Target::Row(i)),
                    false,
                );
                n.value = button.into();
                n.state |= STATE_SYSTEM_HASPOPUP;
                add(&mut nodes, group, n);
            } else if let Some(page) = row_slider(&menu.page, row) {
                slider_node(
                    &mut nodes,
                    menu,
                    s,
                    page,
                    pad,
                    y,
                    menu.width - 2.0 * pad,
                    Some(Target::Row(i)),
                    menu.hover == Some(i),
                );
            } else {
                let role = if row.separator {
                    ROLE_SYSTEM_SEPARATOR
                } else if matches!(row.action, Action::None) {
                    ROLE_SYSTEM_STATICTEXT
                } else {
                    ROLE_SYSTEM_MENUITEM
                };
                let mut n = Node::new(
                    &row.label,
                    role,
                    bounds(menu, pad, y, menu.width - 2.0 * pad, h),
                );
                n.value = row.detail.clone();
                if role == ROLE_SYSTEM_MENUITEM {
                    n = actionable(
                        n,
                        Command::Action(row.action.clone()),
                        !row.disabled,
                        Some(Target::Row(i)),
                        menu.hover == Some(i) && !row.disabled,
                    );
                    if !row.disabled && row.checked == Some(true) {
                        n.state |= STATE_SYSTEM_CHECKED
                    }
                    if matches!(
                        row.action,
                        Action::Open(_) | Action::Effect(_) | Action::TrailLine
                    ) {
                        n.state |= STATE_SYSTEM_HASPOPUP
                    }
                }
                if y + h <= pad || y >= menu.height - 12.0 {
                    n.state |= STATE_SYSTEM_OFFSCREEN | STATE_SYSTEM_INVISIBLE
                }
                add(&mut nodes, 0, n);
            }
            y += h;
        }
    }
    if !menu.window.visible {
        for node in &mut nodes {
            node.state |= STATE_SYSTEM_INVISIBLE;
        }
    }
    let mut tree = menu.accessible.lock().unwrap_or_else(|e| e.into_inner());
    let old_focus = tree
        .nodes
        .iter()
        .position(|n| n.state & STATE_SYSTEM_FOCUSED != 0);
    let new_focus = nodes
        .iter()
        .position(|n| n.state & STATE_SYSTEM_FOCUSED != 0);
    let changed = tree.nodes.len() != nodes.len()
        || tree.nodes.iter().zip(&nodes).any(|(a, b)| {
            a.name != b.name || a.value != b.value || a.state != b.state || a.bounds != b.bounds
        });
    tree.nodes = nodes;
    let hwnd = tree.hwnd;
    drop(tree);
    if changed {
        unsafe {
            NotifyWinEvent(0x8004, HWND(hwnd as _), OBJID_CLIENT.0, 0);
            NotifyWinEvent(0x800e, HWND(hwnd as _), OBJID_CLIENT.0, 0);
            NotifyWinEvent(0x800a, HWND(hwnd as _), OBJID_CLIENT.0, 0);
        }
    }
    if old_focus != new_focus {
        if let Some(index) = new_focus {
            unsafe {
                NotifyWinEvent(
                    0x8005,
                    HWND(hwnd as _),
                    OBJID_CLIENT.0,
                    0x1000 + index as i32,
                );
            }
        }
    }
}
fn slider_node(
    nodes: &mut Vec<Node>,
    menu: &Menu,
    s: &Settings,
    page: Page,
    x: f32,
    y: f32,
    w: f32,
    focus: Option<Target>,
    focused: bool,
) {
    let label = match page {
        Page::Scale => s.label("鼠标大小", "Cursor size"),
        Page::AudioDelay => s.label("音频响应触发时长", "Audio response trigger delay"),
        Page::ClusterCount => s.label("周边封面数量", "Floating covers"),
        _ => s.label("音频响应大小", "Audio response size"),
    };
    let mut n = Node::new(
        label,
        ROLE_SYSTEM_SLIDER,
        bounds(
            menu,
            x,
            y,
            w,
            if page == Page::ClusterCount {
                67.0
            } else if page == Page::AudioSize {
                59.0
            } else {
                79.0
            },
        ),
    );
    n.state = STATE_SYSTEM_FOCUSABLE
        | if !slider::enabled(&page, s) {
            STATE_SYSTEM_UNAVAILABLE
        } else {
            0
        }
        | if focused && slider::enabled(&page, s) {
            STATE_SYSTEM_FOCUSED
        } else {
            0
        };
    n.focus = focus;
    n.value = format!("{:.0}", slider::value(&page, s));
    n.description = match page {
        Page::Scale => s.label(
            "拖动滑块或使用鼠标滚轮调节动画鼠标大小",
            "Drag the slider or scroll to resize the animated cursor",
        ),
        Page::AudioDelay => s.label(
            "拖动滑块或使用鼠标滚轮调节指针静置多久后随声起舞",
            "Drag the slider or scroll to set how long the pointer rests before it dances",
        ),
        Page::ClusterCount => s.label(
            "周边封面数量，0 到 24 张，默认 8 张；0 时仅显示主封面",
            "Floating covers, 0 to 24, default 8; zero keeps only the main cover",
        ),
        _ => s.label("音频响应大小", "Audio response size"),
    }
    .into();
    n.range = Some(Range::Slider(page.clone()));
    let at = add(nodes, 0, n);
    if page == Page::Scale {
        add(
            nodes,
            at,
            actionable(
                Node::new(
                    s.label("恢复默认鼠标大小 70%", "Reset cursor size to 70%"),
                    ROLE_SYSTEM_PUSHBUTTON,
                    bounds(menu, x + w - 90.0, y + 53.0, 80.0, 16.0),
                ),
                Command::Action(Action::Set("cursorScalePercent".into(), json!(70))),
                slider::value(&page, s) != 70.0,
                None,
                false,
            ),
        );
    }
}
fn trail_color_nodes(nodes: &mut Vec<Node>, menu: &Menu, s: &Settings) {
    let current = TrailLineColor::read(&s.data);
    let default_node = add(
        nodes,
        0,
        actionable(
            Node::new(
                s.label("默认", "Default"),
                ROLE_SYSTEM_RADIOBUTTON,
                bounds(menu, 12.0, 14.0, 272.0, 38.0),
            ),
            Command::Action(music::trail_action(0)),
            true,
            None,
            menu.hover == Some(0),
        ),
    );
    if current == TrailLineColor::Default {
        nodes[default_node].state |= STATE_SYSTEM_CHECKED;
    }
    let count = TrailLineColor::ALL.len();
    for (i, &swatch) in TrailLineColor::ALL.iter().enumerate() {
        let mut n = actionable(
            Node::new(
                swatch.label(s.english),
                ROLE_SYSTEM_RADIOBUTTON,
                bounds(menu, music::circle_x(i, count), 90.0, 24.0, 24.0),
            ),
            Command::Action(music::trail_action(i + 1)),
            true,
            None,
            menu.hover == Some(i + 1),
        );
        if current == swatch {
            n.state |= STATE_SYSTEM_CHECKED;
        }
        add(nodes, 0, n);
    }
}
fn look_nodes(nodes: &mut Vec<Node>, menu: &Menu, s: &Settings, id: u8) {
    let default_node = add(
        nodes,
        0,
        actionable(
            Node::new(
                s.label("默认", "Default"),
                ROLE_SYSTEM_RADIOBUTTON,
                bounds(menu, 12.0, 14.0, 272.0, 38.0),
            ),
            Command::Action(music::action(id, 0, 0.0)),
            true,
            None,
            false,
        ),
    );
    if music::default_selected(id, s) {
        nodes[default_node].state |= STATE_SYSTEM_CHECKED;
    }
    if id == 4 {
        let mut n = Node::new(
            s.label("克拉德尼沙板板形", "Chladni plate shape"),
            ROLE_SYSTEM_SLIDER,
            bounds(menu, 24.0, 88.0, 246.0, 38.0),
        );
        n.value = format!("{}", s.number("/musicLooks/chladniSides", 24.0) as i64);
        n.range = Some(Range::Plate);
        n.state = STATE_SYSTEM_FOCUSABLE;
        add(nodes, 0, n);
    } else if id == 0 {
        for (i, (zh, en)) in [
            ("黑色", "Black"),
            ("白色", "White"),
            ("透明", "Transparent"),
        ]
        .into_iter()
        .enumerate()
        {
            add(
                nodes,
                0,
                actionable(
                    Node::new(
                        s.label(zh, en),
                        ROLE_SYSTEM_RADIOBUTTON,
                        bounds(menu, 12.0, 84.0 + i as f32 * 38.0, 272.0, 38.0),
                    ),
                    Command::Action(music::action(id, i + 1, 0.0)),
                    true,
                    None,
                    false,
                ),
            );
        }
    } else {
        for (i, swatch) in music::catalog(id).iter().enumerate() {
            let name = swatch[if s.english { "en" } else { "zh" }]
                .as_str()
                .or_else(|| {
                    if s.english {
                        swatch["value"].as_str()
                    } else {
                        None
                    }
                })
                .or_else(|| swatch["name"].as_str())
                .unwrap_or("Color");
            let mut n = actionable(
                Node::new(
                    name,
                    if id == 2 {
                        ROLE_SYSTEM_CHECKBUTTON
                    } else {
                        ROLE_SYSTEM_RADIOBUTTON
                    },
                    bounds(
                        menu,
                        music::circle_x(i, music::catalog(id).len()),
                        90.0,
                        24.0,
                        24.0,
                    ),
                ),
                Command::Action(music::action(id, i + 1, 0.0)),
                true,
                None,
                false,
            );
            if music::selected(id, swatch, s) {
                n.state |= STATE_SYSTEM_CHECKED
            }
            add(nodes, 0, n);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    unsafe fn from_window(hwnd: isize) -> IAccessible {
        let mut raw = std::ptr::null_mut();
        unsafe {
            AccessibleObjectFromWindow(
                HWND(hwnd as _),
                OBJID_CLIENT.0 as u32,
                &IAccessible::IID,
                &mut raw,
            )
            .unwrap();
            IAccessible::from_raw(raw)
        }
    }
    fn child_named(root: &IAccessible, name: &str) -> IAccessible {
        unsafe {
            for i in 1..=root.accChildCount().unwrap() {
                let child: IAccessible = root
                    .get_accChild(&VARIANT::from(i))
                    .unwrap()
                    .cast()
                    .unwrap();
                if child.get_accName(&VARIANT::from(0)).unwrap().to_string() == name {
                    return child;
                }
            }
        }
        panic!("missing accessible child {name}")
    }
    #[test]
    #[ignore]
    fn actual_hidden_hwnd_msaa_reads_and_actions() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
        let home = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/probes/ui-msaa");
        std::fs::create_dir_all(&home).unwrap();
        let mut settings = Settings::load(home.clone()).unwrap();
        settings.english = false;
        settings.data["cursorScalePercent"] = json!(70);
        settings.data["cursorTheme"] = json!(3);
        let mut pointer = PointerEngine::new(&assets).unwrap();
        let mut ui = TrayUi::new(&assets).unwrap();
        ui.offscreen = true;
        ui.push(Page::Main, &settings, &mut pointer, 20, 20, 1.0)
            .unwrap();
        let hwnd = ui.menus[0].window.hwnd;
        let root = unsafe { from_window(hwnd) };
        assert_eq!(
            unsafe { root.get_accName(&VARIANT::from(0)).unwrap().to_string() },
            "InterestingMouse 菜单"
        );
        let slider = child_named(&root, "鼠标大小");
        assert_eq!(
            unsafe { i32::try_from(&slider.get_accRole(&VARIANT::from(0)).unwrap()).unwrap() },
            ROLE_SYSTEM_SLIDER as i32
        );
        assert_eq!(
            unsafe { slider.get_accValue(&VARIANT::from(0)).unwrap().to_string() },
            "70"
        );
        assert!(unsafe {
            slider
                .get_accDescription(&VARIANT::from(0))
                .unwrap()
                .to_string()
        }
        .contains("滚轮"));
        let (mut x, mut y, mut w, mut h) = (0, 0, 0, 0);
        unsafe {
            slider
                .accLocation(&mut x, &mut y, &mut w, &mut h, &VARIANT::from(0))
                .unwrap()
        };
        assert!(x >= ui.menus[0].x && y >= ui.menus[0].y && w == 272 && h == 79);
        assert!(unsafe { slider.put_accValue(&VARIANT::from(0), &BSTR::from("999")) }.is_err());
        unsafe {
            slider
                .put_accValue(&VARIANT::from(0), &BSTR::from("120"))
                .unwrap()
        };
        let actions = ui.tick(&settings, &mut pointer, 96).unwrap();
        assert!(actions.iter().any(
            |a| matches!(a,Action::Set(k,v)if k=="cursorScalePercent"&&v.as_f64()==Some(120.0))
        ));
        let reset = child_named(&slider, "恢复默认鼠标大小 70%");
        assert!(unsafe { reset.accDoDefaultAction(&VARIANT::from(0)) }.is_err());
        settings.data["cursorScalePercent"] = json!(120);
        ui.invalidate();
        ui.tick(&settings, &mut pointer, 96).unwrap();
        unsafe { reset.accDoDefaultAction(&VARIANT::from(0)).unwrap() };
        assert!(ui
            .tick(&settings, &mut pointer, 96)
            .unwrap()
            .iter()
            .any(|a| matches!(a,Action::Set(k,v)if k=="cursorScalePercent"&&v==70)));
        let widgets = child_named(&root, "小组件");
        unsafe { widgets.accDoDefaultAction(&VARIANT::from(0)).unwrap() };
        ui.tick(&settings, &mut pointer, 96).unwrap();
        assert_eq!(ui.menus.last().unwrap().page, Page::Widgets);
        let cards = unsafe { from_window(ui.menus.last().unwrap().window.hwnd) };
        assert_eq!(unsafe { cards.accChildCount().unwrap() }, 6);
        let dodge = child_named(&cards, "鼠标避让");
        unsafe { dodge.accDoDefaultAction(&VARIANT::from(0)).unwrap() };
        assert!(ui
            .tick(&settings, &mut pointer, 96)
            .unwrap()
            .iter()
            .any(|a| matches!(a, Action::Toggle(k) if k == "desktopWidgetMouseDodge")));
        let note = child_named(&cards, "便签");
        unsafe { note.accDoDefaultAction(&VARIANT::from(0)).unwrap() };
        assert!(ui
            .tick(&settings, &mut pointer, 96)
            .unwrap()
            .iter()
            .any(|a| matches!(a,Action::Toggle(k) if k=="/desktopNote/enabled")));
        let edit = child_named(&cards, "编辑便签");
        unsafe { edit.accDoDefaultAction(&VARIANT::from(0)).unwrap() };
        assert!(ui
            .tick(&settings, &mut pointer, 96)
            .unwrap()
            .iter()
            .any(|a| matches!(a, Action::EditNote)));
        let count = child_named(&cards, "周边封面数量");
        assert_eq!(
            unsafe { count.get_accValue(&VARIANT::from(0)).unwrap().to_string() },
            "8"
        );
        assert!(unsafe { count.put_accValue(&VARIANT::from(0), &BSTR::from("25")) }.is_err());
        unsafe {
            count
                .put_accValue(&VARIANT::from(0), &BSTR::from("24"))
                .unwrap()
        };
        assert!(ui.tick(&settings,&mut pointer,96).unwrap().iter().any(|a|matches!(a,Action::Set(k,v)if k=="/desktopCoverCluster/floatingCount"&&v.as_f64()==Some(24.0))));
        let cluster = child_named(&cards, "封面簇，点击显示或关闭");
        unsafe { cluster.accDoDefaultAction(&VARIANT::from(0)).unwrap() };
        assert!(ui
            .tick(&settings, &mut pointer, 96)
            .unwrap()
            .iter()
            .any(|a| matches!(a,Action::Toggle(k)if k=="/desktopCoverCluster/enabled")));
        ui.close();
        ui.offscreen = true;
        settings.data["astraMusicEnabled"] = json!(false);
        settings.data["standaloneMusic"]["enabled"] = json!(false);
        ui.push(Page::Audio, &settings, &mut pointer, 20, 20, 1.0)
            .unwrap();
        let audio = unsafe { from_window(ui.menus[0].window.hwnd) };
        let delay = child_named(&audio, "音频响应触发时长");
        let state =
            unsafe { u32::try_from(&delay.get_accState(&VARIANT::from(0)).unwrap()).unwrap() };
        assert!(state & STATE_SYSTEM_UNAVAILABLE != 0);
        assert!(unsafe { delay.put_accValue(&VARIANT::from(0), &BSTR::from("3")) }.is_err());
        ui.close();
        ui.offscreen = true;
        ui.push(Page::Gallery, &settings, &mut pointer, 20, 20, 1.0)
            .unwrap();
        let gallery = unsafe { from_window(ui.menus[0].window.hwnd) };
        let grid = child_named(&gallery, "鼠标图标缩略图");
        assert_eq!(unsafe { grid.accChildCount().unwrap() }, 25);
        let slot: IAccessible = unsafe {
            grid.get_accChild(&VARIANT::from(1))
                .unwrap()
                .cast()
                .unwrap()
        };
        unsafe { slot.accDoDefaultAction(&VARIANT::from(0)).unwrap() };
        ui.tick(&settings, &mut pointer, 96).unwrap();
        assert_eq!(ui.menus[0].ring.unwrap().slot, GALLERY_KINDS[0]);
        ui.menus[0].ring.as_mut().unwrap().value = 1.0;
        ui.render(0, &settings, &mut pointer).unwrap();
        let hub = child_named(&gallery, "默认");
        unsafe { hub.accDoDefaultAction(&VARIANT::from(0)).unwrap() };
        assert!(ui
            .tick(&settings, &mut pointer, 96)
            .unwrap()
            .iter()
            .any(|a| matches!(a,Action::CustomStyle(slot,'-')if *slot==GALLERY_KINDS[0])));
        // Standard automation dispatch uses the actual registered oleacc type library, rather than a private protocol.
        let dispatch: IDispatch = gallery.cast().unwrap();
        let mut id = 0;
        let text = windows::core::w!("accName");
        unsafe {
            dispatch
                .GetIDsOfNames(&GUID::zeroed(), &text, 1, 0, &mut id)
                .unwrap()
        };
        assert_eq!(id, DISPID_ACC_NAME);
        let mut argument = VARIANT::from(0);
        let params = DISPPARAMS {
            rgvarg: &mut argument,
            rgdispidNamedArgs: std::ptr::null_mut(),
            cArgs: 1,
            cNamedArgs: 0,
        };
        let mut dispatched = VARIANT::default();
        unsafe {
            dispatch
                .Invoke(
                    id,
                    &GUID::zeroed(),
                    0,
                    DISPATCH_PROPERTYGET,
                    &params,
                    Some(&mut dispatched),
                    None,
                    None,
                )
                .unwrap()
        };
        assert_eq!(
            BSTR::try_from(&dispatched).unwrap().to_string(),
            "鼠标图标缩略图"
        );
        std::fs::write(home.join("report.json"),serde_json::to_vec_pretty(&json!({"provider":"WM_GETOBJECT/IAccessible","hiddenOwnWindows":true,"mainSliderReadAndSet":true,"disabledSetRejected":true,"resetAction":true,"widgetDefaultAction":true,"galleryChildren":25,"galleryRingAction":true,"dispatchTypeInfo":true,"sentDesktopInput":false})).unwrap()).unwrap();
        ui.close();
        assert!(unsafe { slot.get_accName(&VARIANT::from(0)) }.is_err());
        println!(
            "hidden own HWND MSAA read/actions passed; report {}",
            home.join("report.json").display()
        );
    }
    #[test]
    #[ignore = "real hidden HWND MSAA slider setters through UI action/save; run serially"]
    fn slider_msaa_values_save_with_schema_types() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
        let home =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("artifacts/audio-size-fix-review/msaa-test");
        let mut settings = Settings::load(home).unwrap();
        settings.data["astraMusicEnabled"] = json!(true);
        let mut pointer = PointerEngine::new(&assets).unwrap();
        let mut ui = TrayUi::new(&assets).unwrap();
        ui.offscreen = true;
        for (page, label, key, text, expected) in [
            (
                Page::Main,
                "鼠标大小",
                "cursorScalePercent",
                "120",
                json!(120),
            ),
            (
                Page::Audio,
                "音频响应大小",
                "musicScalePercent",
                "120",
                json!(120),
            ),
            (
                Page::Audio,
                "音频响应触发时长",
                "astraMusicIdleSeconds",
                "3",
                json!(3.0),
            ),
            (
                Page::Widgets,
                "周边封面数量",
                "/desktopCoverCluster/floatingCount",
                "24",
                json!(24),
            ),
        ] {
            ui.close();
            ui.push(page, &settings, &mut pointer, 0, 0, 1.).unwrap();
            let root = unsafe { from_window(ui.menus[0].window.hwnd) };
            let control = child_named(&root, label);
            unsafe {
                control
                    .put_accValue(&VARIANT::from(0), &BSTR::from(text))
                    .unwrap();
            }
            let actions = ui.tick(&settings, &mut pointer, 96).unwrap();
            let (action_key, value) = actions
                .into_iter()
                .find_map(|a| match a {
                    Action::Set(k, v) if k == key => Some((k, v)),
                    _ => None,
                })
                .unwrap();
            assert_eq!(value, expected);
            crate::runtime::apply_setting_for_test(&mut settings.data, &action_key, value);
            settings.save().unwrap();
            assert_eq!(
                Settings::load(settings.directory.clone())
                    .unwrap()
                    .value(key),
                Some(&expected)
            );
        }
        ui.close();
    }
}
