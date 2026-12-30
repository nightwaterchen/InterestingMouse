//! Native Windows drawing and premultiplied BGRA layered-window presentation.
mod reveal_stage;
pub(crate) mod scheduling;
pub use reveal_stage::RevealStage;
use std::{
    ffi::c_void,
    path::Path,
    ptr::{null, null_mut},
    sync::{
        atomic::{AtomicIsize, AtomicU64, Ordering},
        OnceLock,
    },
};
pub type Handle = isize;
static POINTER_OVERLAY: AtomicIsize = AtomicIsize::new(0);
static NEXT_CANVAS_ID: AtomicU64 = AtomicU64::new(1);
#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}
impl From<(i32, i32)> for Point {
    fn from(p: (i32, i32)) -> Self {
        Self { x: p.0, y: p.1 }
    }
}
#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}
impl Rect {
    pub fn width(self) -> i32 {
        (self.right - self.left).max(0)
    }
    pub fn height(self) -> i32 {
        (self.bottom - self.top).max(0)
    }
    pub fn is_empty(self) -> bool {
        self.right <= self.left || self.bottom <= self.top
    }
    pub fn contains(self, p: Point) -> bool {
        p.x >= self.left && p.x < self.right && p.y >= self.top && p.y < self.bottom
    }
    pub fn contains_rect(self, r: Self) -> bool {
        r.left >= self.left && r.right <= self.right && r.top >= self.top && r.bottom <= self.bottom
    }
    pub fn intersects(self, r: Self) -> bool {
        !self.intersect(r).is_empty()
    }
    pub fn intersect(self, r: Self) -> Self {
        Self {
            left: self.left.max(r.left),
            top: self.top.max(r.top),
            right: self.right.min(r.right),
            bottom: self.bottom.min(r.bottom),
        }
    }
    pub fn union(self, r: Self) -> Self {
        if self.is_empty() {
            return r;
        }
        if r.is_empty() {
            return self;
        }
        Self {
            left: self.left.min(r.left),
            top: self.top.min(r.top),
            right: self.right.max(r.right),
            bottom: self.bottom.max(r.bottom),
        }
    }
    pub fn from_center(p: Point, half_w: i32, half_h: i32) -> Self {
        Self {
            left: p.x - half_w,
            top: p.y - half_h,
            right: p.x + half_w,
            bottom: p.y + half_h,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum FrameDamage {
    Unchanged,
    Full,
    Partial(Rect),
}
#[repr(C)]
#[derive(Default)]
struct Size {
    cx: i32,
    cy: i32,
}
#[repr(C)]
struct Blend {
    operation: u8,
    flags: u8,
    alpha: u8,
    format: u8,
}
#[repr(C)]
struct BitmapInfo {
    size: u32,
    width: i32,
    height: i32,
    planes: u16,
    bits: u16,
    compression: u32,
    image_size: u32,
    x: i32,
    y: i32,
    used: u32,
    important: u32,
    colors: u32,
}
#[repr(C)]
pub struct Message {
    pub hwnd: Handle,
    pub message: u32,
    pub wparam: usize,
    pub lparam: isize,
    pub time: u32,
    pub point: Point,
    pub private: u32,
}
#[repr(C)]
struct WindowClass {
    size: u32,
    style: u32,
    proc: Option<unsafe extern "system" fn(Handle, u32, usize, isize) -> isize>,
    extra: i32,
    window_extra: i32,
    instance: Handle,
    icon: Handle,
    cursor: Handle,
    background: Handle,
    menu: *const u16,
    class: *const u16,
    small_icon: Handle,
}
#[repr(C)]
struct GdiStartup {
    version: u32,
    callback: *const c_void,
    no_thread: i32,
    no_codecs: i32,
}
#[repr(C)]
struct FloatRect {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
}
#[repr(C)]
struct LayerInfo {
    size: u32,
    screen: Handle,
    destination: *const Point,
    window_size: *const Size,
    source: Handle,
    source_point: *const Point,
    key: u32,
    blend: *const Blend,
    flags: u32,
    dirty: *const Rect,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct FloatPoint {
    x: f32,
    y: f32,
}

#[link(name = "user32")]
extern "system" {
    fn RegisterClassExW(class: *const WindowClass) -> u16;
    fn LoadCursorW(instance: Handle, name: *const u16) -> Handle;
    fn SetCursor(cursor: Handle) -> Handle;
    fn SetPropW(window: Handle, name: *const u16, value: Handle) -> i32;
    fn GetPropW(window: Handle, name: *const u16) -> Handle;
    fn CreateWindowExW(
        ex: u32,
        class: *const u16,
        title: *const u16,
        style: u32,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        parent: Handle,
        menu: Handle,
        instance: Handle,
        param: *const c_void,
    ) -> Handle;
    pub fn DefWindowProcW(hwnd: Handle, message: u32, wparam: usize, lparam: isize) -> isize;
    fn DestroyWindow(hwnd: Handle) -> i32;
    pub fn ShowWindow(hwnd: Handle, command: i32) -> i32;
    pub fn SetWindowPos(
        hwnd: Handle,
        after: Handle,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        flags: u32,
    ) -> i32;
    fn UpdateLayeredWindow(
        hwnd: Handle,
        screen: Handle,
        destination: *const Point,
        size: *const Size,
        source: Handle,
        point: *const Point,
        key: u32,
        blend: *const Blend,
        flags: u32,
    ) -> i32;
    fn UpdateLayeredWindowIndirect(hwnd: Handle, info: *const LayerInfo) -> i32;
    fn EnumDisplayMonitors(
        dc: Handle,
        clip: *const Rect,
        callback: Option<unsafe extern "system" fn(Handle, Handle, *mut Rect, isize) -> i32>,
        data: isize,
    ) -> i32;
    pub fn PeekMessageW(
        message: *mut Message,
        window: Handle,
        min: u32,
        max: u32,
        remove: u32,
    ) -> i32;
    pub fn TranslateMessage(message: *const Message) -> i32;
    pub fn DispatchMessageW(message: *const Message) -> isize;
    pub fn PostQuitMessage(code: i32);
    pub fn GetCursorPos(point: *mut Point) -> i32;
    pub fn GetAsyncKeyState(key: i32) -> i16;
    pub fn GetKeyState(key: i32) -> i16;
    pub fn GetWindowRect(hwnd: Handle, rect: *mut Rect) -> i32;
    pub fn PostMessageW(hwnd: Handle, message: u32, wparam: usize, lparam: isize) -> i32;
    pub fn FindWindowW(class: *const u16, title: *const u16) -> Handle;
    pub fn GetSystemMetrics(index: i32) -> i32;
    pub fn SetForegroundWindow(hwnd: Handle) -> i32;
    pub fn SetFocus(hwnd: Handle) -> Handle;
    pub fn GetFocus() -> Handle;
    fn OpenClipboard(hwnd: Handle) -> i32;
    fn CloseClipboard() -> i32;
    fn EmptyClipboard() -> i32;
    fn GetClipboardData(format: u32) -> Handle;
    fn SetClipboardData(format: u32, mem: Handle) -> Handle;
}
#[link(name = "imm32")]
extern "system" {
    fn ImmGetContext(hwnd: Handle) -> Handle;
    fn ImmReleaseContext(hwnd: Handle, himc: Handle) -> i32;
    fn ImmGetCompositionStringW(himc: Handle, index: u32, buf: *mut c_void, len: u32) -> i32;
    fn ImmSetCompositionWindow(himc: Handle, form: *const CompositionForm) -> i32;
    fn ImmSetCandidateWindow(himc: Handle, form: *const CandidateForm) -> i32;
}
#[repr(C)]
struct CompositionForm {
    style: u32,
    current_pos: Point,
    area: Rect,
}
#[repr(C)]
struct CandidateForm {
    index: u32,
    style: u32,
    current_pos: Point,
    area: Rect,
}
#[link(name = "gdi32")]
extern "system" {
    fn CreateCompatibleDC(dc: Handle) -> Handle;
    fn DeleteDC(dc: Handle) -> i32;
    pub(crate) fn CreateDIBSection(
        dc: Handle,
        info: *const c_void,
        usage: u32,
        bits: *mut *mut c_void,
        section: Handle,
        offset: u32,
    ) -> Handle;
    fn SelectObject(dc: Handle, object: Handle) -> Handle;
    fn DeleteObject(object: Handle) -> i32;
}
#[link(name = "kernel32")]
extern "system" {
    fn GetModuleHandleW(name: *const u16) -> Handle;
    fn GetLastError() -> u32;
    fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32;
    fn GlobalAlloc(flags: u32, bytes: usize) -> Handle;
    fn GlobalLock(mem: Handle) -> *mut c_void;
    fn GlobalUnlock(mem: Handle) -> i32;
    fn GlobalFree(mem: Handle) -> Handle;
    fn GlobalSize(mem: Handle) -> usize;
}
#[link(name = "gdiplus")]
extern "system" {
    fn GdiplusStartup(token: *mut usize, input: *const GdiStartup, output: *mut c_void) -> i32;
    fn GdipCreateBitmapFromScan0(
        width: i32,
        height: i32,
        stride: i32,
        format: i32,
        pixels: *mut u8,
        bitmap: *mut *mut c_void,
    ) -> i32;
    fn GdipGetImageGraphicsContext(image: *mut c_void, graphics: *mut *mut c_void) -> i32;
    fn GdipDeleteGraphics(graphics: *mut c_void) -> i32;
    fn GdipDisposeImage(image: *mut c_void) -> i32;
    fn GdipSetSmoothingMode(graphics: *mut c_void, mode: i32) -> i32;
    fn GdipSetPixelOffsetMode(graphics: *mut c_void, mode: i32) -> i32;
    fn GdipSetTextRenderingHint(graphics: *mut c_void, hint: i32) -> i32;
    fn GdipGraphicsClear(graphics: *mut c_void, color: u32) -> i32;
    fn GdipFlush(graphics: *mut c_void, intention: i32) -> i32;
    fn GdipSaveGraphics(graphics: *mut c_void, state: *mut u32) -> i32;
    fn GdipRestoreGraphics(graphics: *mut c_void, state: u32) -> i32;
    fn GdipTranslateWorldTransform(graphics: *mut c_void, x: f32, y: f32, order: i32) -> i32;
    fn GdipScaleWorldTransform(graphics: *mut c_void, x: f32, y: f32, order: i32) -> i32;
    fn GdipCreateMatrix2(
        m11: f32,
        m12: f32,
        m21: f32,
        m22: f32,
        dx: f32,
        dy: f32,
        matrix: *mut *mut c_void,
    ) -> i32;
    fn GdipMultiplyWorldTransform(graphics: *mut c_void, matrix: *mut c_void, order: i32) -> i32;
    fn GdipGetWorldTransform(graphics: *mut c_void, matrix: *mut c_void) -> i32;
    fn GdipGetMatrixElements(matrix: *mut c_void, elements: *mut f32) -> i32;
    fn GdipDeleteMatrix(matrix: *mut c_void) -> i32;
    fn GdipLoadImageFromFile(path: *const u16, image: *mut *mut c_void) -> i32;
    fn GdipCreateBitmapFromHICON(icon: Handle, image: *mut *mut c_void) -> i32;
    fn GdipLoadImageFromStream(stream: *mut c_void, image: *mut *mut c_void) -> i32;
    fn GdipGetImageWidth(image: *mut c_void, width: *mut u32) -> i32;
    fn GdipGetImageHeight(image: *mut c_void, height: *mut u32) -> i32;
    fn GdipGetPropertyItemSize(image: *mut c_void, id: u32, size: *mut u32) -> i32;
    fn GdipGetPropertyItem(image: *mut c_void, id: u32, size: u32, item: *mut c_void) -> i32;
    fn GdipImageRotateFlip(image: *mut c_void, kind: i32) -> i32;
    fn GdipSetInterpolationMode(graphics: *mut c_void, mode: i32) -> i32;
    fn GdipSetCompositingQuality(graphics: *mut c_void, mode: i32) -> i32;
    fn GdipDrawImageRect(
        graphics: *mut c_void,
        image: *mut c_void,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
    ) -> i32;
    fn GdipDrawImageRectRect(
        graphics: *mut c_void,
        image: *mut c_void,
        dx: f32,
        dy: f32,
        dw: f32,
        dh: f32,
        sx: f32,
        sy: f32,
        sw: f32,
        sh: f32,
        unit: i32,
        attributes: *mut c_void,
        callback: *const c_void,
        data: *mut c_void,
    ) -> i32;
    fn GdipDrawImageRectRectI(
        graphics: *mut c_void,
        image: *mut c_void,
        dx: i32,
        dy: i32,
        dw: i32,
        dh: i32,
        sx: i32,
        sy: i32,
        sw: i32,
        sh: i32,
        unit: i32,
        attributes: *mut c_void,
        callback: *const c_void,
        data: *mut c_void,
    ) -> i32;
    fn GdipCreateImageAttributes(attributes: *mut *mut c_void) -> i32;
    fn GdipDisposeImageAttributes(attributes: *mut c_void) -> i32;
    fn GdipSetImageAttributesColorMatrix(
        attributes: *mut c_void,
        kind: i32,
        enabled: i32,
        matrix: *const f32,
        gray_matrix: *const f32,
        flags: i32,
    ) -> i32;
    fn GdipSetImageAttributesWrapMode(
        attributes: *mut c_void,
        mode: i32,
        color: u32,
        clamp: i32,
    ) -> i32;
    fn GdipGetInterpolationMode(graphics: *mut c_void, mode: *mut i32) -> i32;
    fn GdipSetPathGradientCenterPoint(brush: *mut c_void, point: *const FloatPoint) -> i32;
    fn GdipSetPathGradientPresetBlend(
        brush: *mut c_void,
        colors: *const u32,
        positions: *const f32,
        count: i32,
    ) -> i32;
    fn GdipCreateLineBrushFromRectWithAngle(
        rect: *const FloatRect,
        first: u32,
        last: u32,
        angle: f32,
        scalable: i32,
        wrap: i32,
        brush: *mut *mut c_void,
    ) -> i32;
    fn GdipSetLinePresetBlend(
        brush: *mut c_void,
        colors: *const u32,
        positions: *const f32,
        count: i32,
    ) -> i32;
    fn GdipSetClipRect(graphics: *mut c_void, x: f32, y: f32, w: f32, h: f32, mode: i32) -> i32;
    fn GdipSetClipRectI(graphics: *mut c_void, x: i32, y: i32, w: i32, h: i32, mode: i32) -> i32;
    fn GdipResetClip(graphics: *mut c_void) -> i32;
    fn GdipSetClipPath(graphics: *mut c_void, path: *mut c_void, mode: i32) -> i32;
    fn GdipCreateSolidFill(color: u32, brush: *mut *mut c_void) -> i32;
    fn GdipDeleteBrush(brush: *mut c_void) -> i32;
    fn GdipCreatePen1(color: u32, width: f32, unit: i32, pen: *mut *mut c_void) -> i32;
    fn GdipSetPenLineJoin(pen: *mut c_void, join: i32) -> i32;
    fn GdipSetPenStartCap(pen: *mut c_void, cap: i32) -> i32;
    fn GdipSetPenEndCap(pen: *mut c_void, cap: i32) -> i32;
    fn GdipDeletePen(pen: *mut c_void) -> i32;
    fn GdipSetPenColor(pen: *mut c_void, color: u32) -> i32;
    fn GdipSetPenWidth(pen: *mut c_void, width: f32) -> i32;
    fn GdipSetSolidFillColor(brush: *mut c_void, color: u32) -> i32;
    fn GdipDrawLine(
        graphics: *mut c_void,
        pen: *mut c_void,
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
    ) -> i32;
    fn GdipFillRectangle(
        graphics: *mut c_void,
        brush: *mut c_void,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
    ) -> i32;
    fn GdipFillEllipse(
        graphics: *mut c_void,
        brush: *mut c_void,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
    ) -> i32;
    fn GdipDrawEllipse(
        graphics: *mut c_void,
        pen: *mut c_void,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
    ) -> i32;
    fn GdipDrawArc(
        graphics: *mut c_void,
        pen: *mut c_void,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        start: f32,
        sweep: f32,
    ) -> i32;
    fn GdipCreatePath(fill: i32, path: *mut *mut c_void) -> i32;
    fn GdipStartPathFigure(path: *mut c_void) -> i32;
    fn GdipClosePathFigure(path: *mut c_void) -> i32;
    fn GdipAddPathLine(path: *mut c_void, x1: f32, y1: f32, x2: f32, y2: f32) -> i32;
    fn GdipAddPathBezier(
        path: *mut c_void,
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
        x3: f32,
        y3: f32,
        x4: f32,
        y4: f32,
    ) -> i32;
    fn GdipAddPathPolygon(path: *mut c_void, points: *const FloatPoint, count: i32) -> i32;
    fn GdipAddPathEllipse(path: *mut c_void, x: f32, y: f32, width: f32, height: f32) -> i32;
    fn GdipCreatePathGradientFromPath(path: *mut c_void, brush: *mut *mut c_void) -> i32;
    fn GdipSetPathGradientCenterColor(brush: *mut c_void, color: u32) -> i32;
    fn GdipSetPathGradientSurroundColorsWithCount(
        brush: *mut c_void,
        colors: *const u32,
        count: *mut i32,
    ) -> i32;
    fn GdipSetPathGradientFocusScales(brush: *mut c_void, x: f32, y: f32) -> i32;
    fn GdipFillPath(graphics: *mut c_void, brush: *mut c_void, path: *mut c_void) -> i32;
    fn GdipDrawPath(graphics: *mut c_void, pen: *mut c_void, path: *mut c_void) -> i32;
    fn GdipDeletePath(path: *mut c_void) -> i32;
    fn GdipCreateFontFamilyFromName(
        name: *const u16,
        collection: *mut c_void,
        family: *mut *mut c_void,
    ) -> i32;
    fn GdipGetGenericFontFamilySansSerif(family: *mut *mut c_void) -> i32;
    fn GdipDeleteFontFamily(family: *mut c_void) -> i32;
    fn GdipCreateFont(
        family: *mut c_void,
        size: f32,
        style: i32,
        unit: i32,
        font: *mut *mut c_void,
    ) -> i32;
    fn GdipDeleteFont(font: *mut c_void) -> i32;
    fn GdipGetFontHeight(font: *mut c_void, graphics: *mut c_void, height: *mut f32) -> i32;
    fn GdipCreateStringFormat(flags: i32, language: u16, format: *mut *mut c_void) -> i32;
    fn GdipStringFormatGetGenericTypographic(format: *mut *mut c_void) -> i32;
    fn GdipCloneStringFormat(format: *const c_void, new_format: *mut *mut c_void) -> i32;
    fn GdipSetStringFormatFlags(format: *mut c_void, flags: i32) -> i32;
    fn GdipSetStringFormatAlign(format: *mut c_void, align: i32) -> i32;
    fn GdipSetStringFormatLineAlign(format: *mut c_void, align: i32) -> i32;
    fn GdipSetStringFormatTrimming(format: *mut c_void, trimming: i32) -> i32;
    fn GdipDeleteStringFormat(format: *mut c_void) -> i32;
    fn GdipDrawString(
        graphics: *mut c_void,
        text: *const u16,
        length: i32,
        font: *mut c_void,
        layout: *const FloatRect,
        format: *mut c_void,
        brush: *mut c_void,
    ) -> i32;
    fn GdipMeasureString(
        graphics: *mut c_void,
        text: *const u16,
        length: i32,
        font: *mut c_void,
        layout: *const FloatRect,
        format: *mut c_void,
        bounds: *mut FloatRect,
        fitted: *mut i32,
        lines: *mut i32,
    ) -> i32;
}

pub struct FontMeasurer {
    family: *mut c_void,
    font: *mut c_void,
    format: *mut c_void,
}
impl FontMeasurer {
    pub fn new(size: f32, bold: bool) -> Self {
        let _ = gdiplus();
        unsafe {
            let (mut family, mut font, mut generic, mut format) =
                (null_mut(), null_mut(), null_mut(), null_mut());
            if GdipCreateFontFamilyFromName(
                wide("Microsoft YaHei UI").as_ptr(),
                null_mut(),
                &mut family,
            ) != 0
            {
                GdipGetGenericFontFamilySansSerif(&mut family);
            }
            GdipCreateFont(family, size.max(1.0), if bold { 1 } else { 0 }, 2, &mut font);
            if GdipStringFormatGetGenericTypographic(&mut generic) == 0 && !generic.is_null() {
                GdipCloneStringFormat(generic, &mut format);
            }
            if format.is_null() {
                GdipCreateStringFormat(4096 | 2048, 0, &mut format);
            } else {
                // NoWrap (4096) | MeasureTrailingSpaces (2048)
                GdipSetStringFormatFlags(format, 4096 | 2048);
            }
            GdipSetStringFormatAlign(format, 0);
            GdipSetStringFormatLineAlign(format, 1);
            GdipSetStringFormatTrimming(format, 0);
            Self {
                family,
                font,
                format,
            }
        }
    }
    pub fn measure(&self, canvas: &Canvas, text: &str) -> f32 {
        if text.is_empty() || self.font.is_null() || self.format.is_null() {
            return 0.0;
        }
        unsafe {
            let chars: Vec<u16> = text.encode_utf16().collect();
            let mut bounds = FloatRect {
                x: 0.0,
                y: 0.0,
                width: 0.0,
                height: 0.0,
            };
            GdipMeasureString(
                canvas.graphics,
                chars.as_ptr(),
                chars.len() as i32,
                self.font,
                &FloatRect {
                    x: 0.0,
                    y: 0.0,
                    width: 100000.0,
                    height: 10000.0,
                },
                self.format,
                &mut bounds,
                null_mut(),
                null_mut(),
            );
            bounds.width
        }
    }
    pub fn draw(
        &self,
        canvas: &mut Canvas,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        text: &str,
        color: u32,
    ) {
        if text.is_empty() || self.font.is_null() || self.format.is_null() {
            return;
        }
        unsafe {
            let mut brush = null_mut();
            GdipCreateSolidFill(color, &mut brush);
            let chars: Vec<u16> = text.encode_utf16().collect();
            GdipDrawString(
                canvas.graphics,
                chars.as_ptr(),
                chars.len() as i32,
                self.font,
                &FloatRect {
                    x,
                    y,
                    width,
                    height,
                },
                self.format,
                brush,
            );
            GdipDeleteBrush(brush);
        }
    }
}
impl Drop for FontMeasurer {
    fn drop(&mut self) {
        unsafe {
            if !self.format.is_null() {
                GdipDeleteStringFormat(self.format);
            }
            if !self.font.is_null() {
                GdipDeleteFont(self.font);
            }
            if !self.family.is_null() {
                GdipDeleteFontFamily(self.family);
            }
        }
    }
}

pub fn clipboard_get_text() -> Option<String> {
    const CF_UNICODETEXT: u32 = 13;
    unsafe {
        if OpenClipboard(0) == 0 {
            return None;
        }
        let result = (|| {
            let mem = GetClipboardData(CF_UNICODETEXT);
            if mem == 0 {
                return None;
            }
            let bytes = GlobalSize(mem);
            let ptr = GlobalLock(mem) as *const u16;
            if ptr.is_null() || bytes < 2 {
                return None;
            }
            let max_units = bytes / 2;
            let slice = std::slice::from_raw_parts(ptr, max_units);
            let len = slice.iter().position(|&u| u == 0).unwrap_or(max_units);
            let text = String::from_utf16_lossy(&slice[..len]);
            GlobalUnlock(mem);
            Some(text)
        })();
        CloseClipboard();
        result
    }
}

pub fn clipboard_set_text(owner: Handle, text: &str) -> bool {
    const CF_UNICODETEXT: u32 = 13;
    const GMEM_MOVEABLE: u32 = 0x0002;
    if owner == 0 || text.contains('\0') {
        return false;
    }
    let units: Vec<u16> = text
        .replace('\n', "\r\n")
        .encode_utf16()
        .chain(Some(0))
        .collect();
    let bytes = units.len() * 2;
    unsafe {
        // Prepare a complete movable block before touching the previous clipboard.
        let mem = GlobalAlloc(GMEM_MOVEABLE, bytes);
        if mem == 0 {
            return false;
        }
        let ptr = GlobalLock(mem) as *mut u16;
        if ptr.is_null() {
            GlobalFree(mem);
            return false;
        }
        std::ptr::copy_nonoverlapping(units.as_ptr(), ptr, units.len());
        GlobalUnlock(mem);
        let mut transferred = false;
        if OpenClipboard(owner) != 0 {
            transferred = EmptyClipboard() != 0 && SetClipboardData(CF_UNICODETEXT, mem) != 0;
            CloseClipboard();
        }
        if !transferred {
            GlobalFree(mem);
        }
        transferred
    }
}

pub fn ime_composition_string(hwnd: Handle, index: u32) -> Option<String> {
    unsafe {
        let himc = ImmGetContext(hwnd);
        if himc == 0 {
            return None;
        }
        let bytes = ImmGetCompositionStringW(himc, index, null_mut(), 0);
        let result = if bytes > 0 {
            let mut buf = vec![0u16; (bytes as usize) / 2];
            let read =
                ImmGetCompositionStringW(himc, index, buf.as_mut_ptr().cast(), bytes as u32);
            if read > 0 {
                let len = ((read as usize) / 2).min(buf.len());
                Some(String::from_utf16_lossy(&buf[..len]))
            } else {
                None
            }
        } else if bytes == 0 {
            Some(String::new())
        } else {
            None
        };
        ImmReleaseContext(hwnd, himc);
        result
    }
}

pub fn ime_cursor_pos(hwnd: Handle) -> usize {
    const GCS_CURSORPOS: u32 = 0x0080;
    unsafe {
        let himc = ImmGetContext(hwnd);
        if himc == 0 {
            return 0;
        }
        let pos = ImmGetCompositionStringW(himc, GCS_CURSORPOS, null_mut(), 0);
        ImmReleaseContext(hwnd, himc);
        pos.max(0) as usize
    }
}

pub fn ime_set_caret(hwnd: Handle, x: i32, y: i32, line_h: i32) {
    const CFS_POINT: u32 = 0x0002;
    const CFS_EXCLUDE: u32 = 0x0080;
    unsafe {
        let himc = ImmGetContext(hwnd);
        if himc == 0 {
            return;
        }
        let comp = CompositionForm {
            style: CFS_POINT,
            current_pos: Point { x, y },
            area: Rect::default(),
        };
        ImmSetCompositionWindow(himc, &comp);
        let cand = CandidateForm {
            index: 0,
            style: CFS_EXCLUDE,
            current_pos: Point { x, y: y + line_h },
            area: Rect {
                left: x,
                top: y,
                right: x + 2,
                bottom: y + line_h,
            },
        };
        ImmSetCandidateWindow(himc, &cand);
        ImmReleaseContext(hwnd, himc);
    }
}

pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}
pub(crate) fn local_time() -> (u16, u16, u16, u16, u16, u16, u16) {
    #[repr(C)]
    #[derive(Default)]
    struct SystemTime {
        year: u16,
        month: u16,
        weekday: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        millis: u16,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetLocalTime(time: *mut SystemTime);
    }
    let mut t = SystemTime::default();
    unsafe { GetLocalTime(&mut t) };
    (t.year, t.month, t.day, t.hour, t.minute, t.second, t.millis)
}
pub(crate) fn virtual_screen() -> Rect {
    unsafe {
        let left = GetSystemMetrics(76);
        let top = GetSystemMetrics(77);
        Rect {
            left,
            top,
            right: left + GetSystemMetrics(78),
            bottom: top + GetSystemMetrics(79),
        }
    }
}
fn monitor_rects(monitor: windows::Win32::Graphics::Gdi::HMONITOR) -> Option<(Rect, Rect)> {
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITORINFO};
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool().then(|| {
        (
            Rect {
                left: info.rcMonitor.left,
                top: info.rcMonitor.top,
                right: info.rcMonitor.right,
                bottom: info.rcMonitor.bottom,
            },
            Rect {
                left: info.rcWork.left,
                top: info.rcWork.top,
                right: info.rcWork.right,
                bottom: info.rcWork.bottom,
            },
        )
    })
}
pub(crate) fn monitor_bounds(point: (i32, i32)) -> Rect {
    use windows::Win32::{
        Foundation::POINT,
        Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTONEAREST},
    };
    let monitor = unsafe { MonitorFromPoint(POINT { x: point.0, y: point.1 }, MONITOR_DEFAULTTONEAREST) };
    monitor_rects(monitor).map_or_else(virtual_screen, |(bounds, _)| bounds)
}
pub(crate) fn work_area(point: (i32, i32)) -> Rect {
    use windows::Win32::{
        Foundation::POINT,
        Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTONEAREST},
    };
    let monitor = unsafe { MonitorFromPoint(POINT { x: point.0, y: point.1 }, MONITOR_DEFAULTTONEAREST) };
    monitor_rects(monitor).map_or_else(virtual_screen, |(_, work)| work)
}
pub(crate) fn window_monitor_bounds(window: Handle) -> Option<Rect> {
    use windows::Win32::{
        Foundation::HWND,
        Graphics::Gdi::{MonitorFromWindow, MONITOR_DEFAULTTONEAREST},
    };
    let monitor = unsafe { MonitorFromWindow(HWND(window as *mut c_void), MONITOR_DEFAULTTONEAREST) };
    monitor_rects(monitor).map(|(bounds, _)| bounds)
}
pub(crate) fn dpi_at(point: (i32, i32)) -> u32 {
    use windows::Win32::{
        Foundation::POINT,
        Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTONEAREST},
    };
    let monitor = unsafe { MonitorFromPoint(POINT { x: point.0, y: point.1 }, MONITOR_DEFAULTTONEAREST) };
    monitor_dpi(monitor).unwrap_or(96)
}
fn monitor_dpi(monitor: windows::Win32::Graphics::Gdi::HMONITOR) -> Option<u32> {
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    let (mut x, mut y) = (0, 0);
    unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y) }.ok()?;
    (x != 0).then_some(x.max(96))
}
pub(crate) fn animations_enabled() -> bool {
    #[link(name = "user32")]
    extern "system" {
        fn SystemParametersInfoW(action: u32, param: u32, value: *mut c_void, flags: u32) -> i32;
    }
    let mut enabled = 1i32;
    unsafe {
        SystemParametersInfoW(0x1042, 0, (&mut enabled as *mut i32).cast(), 0);
    }
    enabled != 0
}
pub(crate) fn box_blur_plane(
    plane: &mut [i32],
    line: &mut [i32],
    width: usize,
    height: usize,
    radius: usize,
) {
    if width == 0 || height == 0 || radius == 0 {
        return;
    }
    let span = (radius * 2 + 1) as i32;
    for y in 0..height {
        line[..width].copy_from_slice(&plane[y * width..(y + 1) * width]);
        let mut sum = 0;
        for x in -(radius as i32)..=radius as i32 {
            sum += line[x.clamp(0, width as i32 - 1) as usize];
        }
        for x in 0..width {
            plane[y * width + x] = sum / span;
            sum += line[(x + radius + 1).min(width - 1)] - line[x.saturating_sub(radius)];
        }
    }
    for x in 0..width {
        for y in 0..height {
            line[y] = plane[y * width + x];
        }
        let mut sum = 0;
        for y in -(radius as i32)..=radius as i32 {
            sum += line[y.clamp(0, height as i32 - 1) as usize];
        }
        for y in 0..height {
            plane[y * width + x] = sum / span;
            sum += line[(y + radius + 1).min(height - 1)] - line[y.saturating_sub(radius)];
        }
    }
}
pub fn replace_file(from: &Path, to: &Path) -> Result<(), String> {
    unsafe {
        if MoveFileExW(
            wide(&from.to_string_lossy()).as_ptr(),
            wide(&to.to_string_lossy()).as_ptr(),
            1 | 8,
        ) == 0
        {
            Err(format!("MoveFileExW: {}", GetLastError()))
        } else {
            Ok(())
        }
    }
}
fn gdiplus() -> Result<(), String> {
    static INITIALIZED: OnceLock<Result<(), String>> = OnceLock::new();
    INITIALIZED
        .get_or_init(|| unsafe {
            let mut token = 0;
            let status = GdiplusStartup(
                &mut token,
                &GdiStartup {
                    version: 1,
                    callback: null(),
                    no_thread: 0,
                    no_codecs: 0,
                },
                null_mut(),
            );
            if status == 0 {
                Ok(())
            } else {
                Err(format!("GDI+ startup: {status}"))
            }
        })
        .clone()
}

pub struct SharedBitmap {
    id: u64,
    pub width: u32,
    pub height: u32,
    bitmap: *mut c_void,
    pixels: Box<[u8]>,
}
unsafe impl Send for SharedBitmap {}
unsafe impl Sync for SharedBitmap {}
impl SharedBitmap {
    pub fn from_bgra_premultiplied(
        width: u32,
        height: u32,
        pixels: Vec<u8>,
    ) -> Result<Self, String> {
        gdiplus()?;
        if width == 0 || height == 0 || width > 16384 || height > 16384 {
            return Err("Invalid shared bitmap size".into());
        }
        let expected = width as usize * height as usize * 4;
        if pixels.len() != expected {
            return Err("Invalid shared bitmap pixel length".into());
        }
        let mut pixels = pixels.into_boxed_slice();
        let mut bitmap = null_mut();
        let status = unsafe {
            GdipCreateBitmapFromScan0(
                width as i32,
                height as i32,
                width as i32 * 4,
                0x000e200b,
                pixels.as_mut_ptr(),
                &mut bitmap,
            )
        };
        if status != 0 {
            return Err(format!("Create shared GDI+ bitmap: {status}"));
        }
        Ok(Self {
            id: NEXT_CANVAS_ID.fetch_add(1, Ordering::Relaxed),
            width,
            height,
            bitmap,
            pixels,
        })
    }
    pub fn from_canvas(canvas: &Canvas) -> Result<Self, String> {
        canvas.flush();
        Self::from_bgra_premultiplied(canvas.width, canvas.height, canvas.pixels.clone())
    }
    pub fn id(&self) -> u64 {
        self.id
    }
    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }
}
impl Drop for SharedBitmap {
    fn drop(&mut self) {
        unsafe {
            if !self.bitmap.is_null() {
                GdipDisposeImage(self.bitmap);
                self.bitmap = null_mut();
            }
        }
    }
}

/// Immutable premultiplied BGRA buffer shared across threads without sharing a GDI+ `GpBitmap`.
pub struct SharedPixels {
    pub width: u32,
    pub height: u32,
    pixels: Box<[u8]>,
}
impl SharedPixels {
    pub fn load_photo(path: &Path) -> Result<std::sync::Arc<Self>, String> {
        let canvas = Canvas::load_photo(path)?;
        let width = canvas.width;
        let height = canvas.height;
        let pixels = canvas.into_pixels().into_boxed_slice();
        Ok(std::sync::Arc::new(Self {
            width,
            height,
            pixels,
        }))
    }
}

/// Thread-local zero-copy GDI+ `GpBitmap` header backed by `Arc<SharedPixels>`.
pub struct BitmapView {
    pub width: u32,
    pub height: u32,
    bitmap: *mut c_void,
    owner: std::sync::Arc<SharedPixels>,
}
impl BitmapView {
    pub fn new(owner: std::sync::Arc<SharedPixels>) -> Result<Self, String> {
        gdiplus()?;
        let mut bitmap = null_mut();
        let status = unsafe {
            GdipCreateBitmapFromScan0(
                owner.width as i32,
                owner.height as i32,
                owner.width as i32 * 4,
                0x000e200b,
                owner.pixels.as_ptr() as *mut u8,
                &mut bitmap,
            )
        };
        if status != 0 {
            return Err(format!("Create GDI+ bitmap view: {status}"));
        }
        Ok(Self {
            width: owner.width,
            height: owner.height,
            bitmap,
            owner,
        })
    }
    pub fn shares(&self, pixels: &std::sync::Arc<SharedPixels>) -> bool {
        std::sync::Arc::ptr_eq(&self.owner, pixels)
    }
}
impl Drop for BitmapView {
    fn drop(&mut self) {
        unsafe {
            if !self.bitmap.is_null() {
                GdipDisposeImage(self.bitmap);
                self.bitmap = null_mut();
            }
        }
    }
}

struct TypographicTextCache {
    fonts: Vec<((String, u32, bool), *mut c_void, *mut c_void)>,
    formats: Vec<((i32, i32, i32, i32), *mut c_void)>,
}
impl Default for TypographicTextCache {
    fn default() -> Self {
        Self {
            fonts: Vec::with_capacity(32),
            formats: Vec::with_capacity(16),
        }
    }
}
impl Drop for TypographicTextCache {
    fn drop(&mut self) {
        unsafe {
            for (_, family, font) in self.fonts.drain(..) {
                if !font.is_null() {
                    GdipDeleteFont(font);
                }
                if !family.is_null() {
                    GdipDeleteFontFamily(family);
                }
            }
            for (_, format) in self.formats.drain(..) {
                if !format.is_null() {
                    GdipDeleteStringFormat(format);
                }
            }
        }
    }
}
thread_local! {
    static TYPOGRAPHIC_TEXT_CACHE: std::cell::RefCell<TypographicTextCache> =
        std::cell::RefCell::new(TypographicTextCache::default());
}
fn with_cached_typographic_text<R>(
    family_name: &str,
    size: f32,
    bold: bool,
    flags: i32,
    halign: i32,
    valign: i32,
    trimming: i32,
    run: impl FnOnce(*mut c_void, *mut c_void) -> R,
) -> R {
    let _ = gdiplus();
    let size = size.max(1.0);
    let no_clip = if (flags & 4096) != 0 { 0x4000 } else { 0 };
    let fmt_flags = (flags & (4096 | 2048 | 8192)) | 0x0004 | no_clip;
    TYPOGRAPHIC_TEXT_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        let font = if let Some(pos) = cache.fonts.iter().position(|((name, bits, b), _, _)| {
            name == family_name && *bits == size.to_bits() && *b == bold
        }) {
            let entry = cache.fonts.remove(pos);
            let font = entry.2;
            cache.fonts.push(entry);
            font
        } else {
            unsafe {
                let (mut family, mut font) = (null_mut(), null_mut());
                if GdipCreateFontFamilyFromName(wide(family_name).as_ptr(), null_mut(), &mut family)
                    != 0
                {
                    GdipGetGenericFontFamilySansSerif(&mut family);
                }
                GdipCreateFont(family, size, if bold { 1 } else { 0 }, 2, &mut font);
                if cache.fonts.len() >= 32 {
                    let (_, old_family, old_font) = cache.fonts.remove(0);
                    if !old_font.is_null() {
                        GdipDeleteFont(old_font);
                    }
                    if !old_family.is_null() {
                        GdipDeleteFontFamily(old_family);
                    }
                }
                cache
                    .fonts
                    .push(((family_name.to_owned(), size.to_bits(), bold), family, font));
                font
            }
        };
        let fmt_key = (fmt_flags, halign, valign, trimming);
        let format = if let Some(pos) = cache.formats.iter().position(|(k, _)| *k == fmt_key) {
            let entry = cache.formats.remove(pos);
            let format = entry.1;
            cache.formats.push(entry);
            format
        } else {
            unsafe {
                let (mut generic, mut format) = (null_mut(), null_mut());
                if GdipStringFormatGetGenericTypographic(&mut generic) == 0 && !generic.is_null() {
                    GdipCloneStringFormat(generic, &mut format);
                }
                if format.is_null() {
                    GdipCreateStringFormat(fmt_flags, 0, &mut format);
                } else {
                    GdipSetStringFormatFlags(format, fmt_flags);
                }
                GdipSetStringFormatAlign(format, halign);
                GdipSetStringFormatLineAlign(format, valign);
                GdipSetStringFormatTrimming(format, trimming);
                if cache.formats.len() >= 16 {
                    let (_, old_format) = cache.formats.remove(0);
                    if !old_format.is_null() {
                        GdipDeleteStringFormat(old_format);
                    }
                }
                cache.formats.push((fmt_key, format));
                format
            }
        };
        run(font, format)
    })
}

pub struct Canvas {
    id: u64,
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
    bitmap: *mut c_void,
    graphics: *mut c_void,
    pen_unit: i32,
    /// Reused round-cap pen and solid brush for the per-call stroke/fill helpers.
    shared_pen: std::cell::Cell<(*mut c_void, i32)>,
    shared_brush: std::cell::Cell<*mut c_void>,
}
impl Canvas {
    pub(crate) fn id(&self) -> u64 {
        self.id
    }

    pub(crate) fn into_pixels(mut self) -> Vec<u8> {
        self.flush();
        // The returned allocation stays alive until the native bitmap is
        // disposed by Canvas::drop.
        std::mem::take(&mut self.pixels)
    }

    pub fn new(width: u32, height: u32) -> Result<Self, String> {
        gdiplus()?;
        if width == 0 || height == 0 || width > 16384 || height > 16384 {
            return Err("Invalid canvas size".into());
        }
        let mut pixels = vec![0; width as usize * height as usize * 4];
        let (mut bitmap, mut graphics) = (null_mut(), null_mut());
        unsafe {
            let status = GdipCreateBitmapFromScan0(
                width as i32,
                height as i32,
                width as i32 * 4,
                0x000e200b,
                pixels.as_mut_ptr(),
                &mut bitmap,
            );
            if status != 0 {
                return Err(format!("Create GDI+ bitmap: {status}"));
            }
            if GdipGetImageGraphicsContext(bitmap, &mut graphics) != 0 {
                GdipDisposeImage(bitmap);
                return Err("Create GDI+ graphics failed".into());
            }
            GdipSetSmoothingMode(graphics, 4);
            GdipSetPixelOffsetMode(graphics, 2);
            GdipSetTextRenderingHint(graphics, 4);
        }
        Ok(Self {
            id: NEXT_CANVAS_ID.fetch_add(1, Ordering::Relaxed),
            width,
            height,
            pixels,
            bitmap,
            graphics,
            pen_unit: 2,
            shared_pen: std::cell::Cell::new((null_mut(), 0)),
            shared_brush: std::cell::Cell::new(null_mut()),
        })
    }
    pub fn from_rgba(image: &image::RgbaImage) -> Result<Self, String> {
        let mut c = Self::new(image.width(), image.height())?;
        for (src, dst) in image
            .as_raw()
            .chunks_exact(4)
            .zip(c.pixels.chunks_exact_mut(4))
        {
            let a = src[3] as u16;
            dst.copy_from_slice(&[
                (src[2] as u16 * a / 255) as u8,
                (src[1] as u16 * a / 255) as u8,
                (src[0] as u16 * a / 255) as u8,
                src[3],
            ]);
        }
        Ok(c)
    }
    pub fn load(path: &Path) -> Result<Self, String> {
        Self::from_rgba(
            &image::open(path)
                .map_err(|e| format!("{}: {e}", path.display()))?
                .into_rgba8(),
        )
    }
    /// Source photo import: EXIF orientation, 3840px bound, opaque deep-space underlay.
    pub fn load_photo(path: &Path) -> Result<Self, String> {
        gdiplus()?;
        unsafe {
            let mut image = null_mut();
            let status = GdipLoadImageFromFile(wide(&path.to_string_lossy()).as_ptr(), &mut image);
            if status != 0 {
                return Err(format!("{}: GDI+ image decode {status}", path.display()));
            }
            Self::decoded(image, true, 3840, Some(0xff010306))
        }
    }
    pub fn from_icon(icon: Handle) -> Result<Self, String> {
        use windows::Win32::{
            Graphics::Gdi::{
                GetDC, GetDIBits, GetObjectW, ReleaseDC, BITMAP, BITMAPINFO, BITMAPINFOHEADER,
                DIB_RGB_COLORS, HGDIOBJ,
            },
            UI::WindowsAndMessaging::{GetIconInfo, HICON, ICONINFO},
        };
        gdiplus()?;
        // Extract full 8-bit alpha directly from 32bpp ARGB HICON bitmaps (`GdipCreateBitmapFromHICON`
        // discards 8-bit alpha and degrades modern icons to a jagged 1-bit monochrome mask).
        unsafe {
            let mut info = ICONINFO::default();
            if icon != 0 && GetIconInfo(HICON(icon as *mut c_void), &mut info).is_ok() {
                let color_bmp = info.hbmColor;
                let mask_bmp = info.hbmMask;
                let mut extracted: Option<Self> = None;
                if !color_bmp.is_invalid() {
                    let mut bm = BITMAP::default();
                    let got = GetObjectW(
                        HGDIOBJ(color_bmp.0),
                        std::mem::size_of::<BITMAP>() as i32,
                        Some((&mut bm as *mut BITMAP).cast()),
                    );
                    if got > 0
                        && bm.bmBitsPixel == 32
                        && bm.bmWidth > 0
                        && bm.bmHeight > 0
                        && bm.bmWidth <= 512
                        && bm.bmHeight <= 512
                    {
                        let w = bm.bmWidth as u32;
                        let h = bm.bmHeight as u32;
                        let mut raw = vec![0u8; (w * h * 4) as usize];
                        let mut bmi = BITMAPINFO {
                            bmiHeader: BITMAPINFOHEADER {
                                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                                biWidth: bm.bmWidth,
                                biHeight: -bm.bmHeight,
                                biPlanes: 1,
                                biBitCount: 32,
                                biCompression: 0,
                                ..Default::default()
                            },
                            ..Default::default()
                        };
                        let hdc = GetDC(None);
                        let lines = GetDIBits(
                            hdc,
                            color_bmp,
                            0,
                            h,
                            Some(raw.as_mut_ptr().cast()),
                            &mut bmi,
                            DIB_RGB_COLORS,
                        );
                        ReleaseDC(None, hdc);
                        if lines > 0 && raw.chunks_exact(4).any(|px| px[3] != 0) {
                            if let Ok(mut canvas) = Self::new(w, h) {
                                for (src, dst) in
                                    raw.chunks_exact(4).zip(canvas.pixels.chunks_exact_mut(4))
                                {
                                    let a = src[3] as u32;
                                    dst[0] = ((src[0] as u32 * a + 127) / 255).min(a) as u8;
                                    dst[1] = ((src[1] as u32 * a + 127) / 255).min(a) as u8;
                                    dst[2] = ((src[2] as u32 * a + 127) / 255).min(a) as u8;
                                    dst[3] = a as u8;
                                }
                                extracted = Some(canvas);
                            }
                        }
                    }
                }
                if !mask_bmp.is_invalid() {
                    DeleteObject(mask_bmp.0 as isize);
                }
                if !color_bmp.is_invalid() {
                    DeleteObject(color_bmp.0 as isize);
                }
                if let Some(canvas) = extracted {
                    return Ok(canvas);
                }
            }
            let mut image = null_mut();
            let status = GdipCreateBitmapFromHICON(icon, &mut image);
            if status != 0 {
                return Err(format!("GDI+ icon: {status}"));
            }
            Self::decoded(image, false, 256, None)
        }
    }
    pub fn decode_image(bytes: &[u8], maximum_side: u32) -> Result<Self, String> {
        use windows::core::Interface;
        gdiplus()?;
        if bytes.len() > u32::MAX as usize {
            return Err("Image stream too large".into());
        }
        let stream = unsafe { windows::Win32::UI::Shell::SHCreateMemStream(Some(bytes)) }
            .ok_or("Image stream allocation failed")?;
        unsafe {
            let mut image = null_mut();
            let status = GdipLoadImageFromStream(stream.as_raw(), &mut image);
            if status != 0 {
                return Err(format!("GDI+ image stream: {status}"));
            }
            Self::decoded(image, false, maximum_side, None)
        }
    }
    unsafe fn decoded(
        image: *mut c_void,
        orientation: bool,
        maximum_side: u32,
        background: Option<u32>,
    ) -> Result<Self, String> {
        struct Image(*mut c_void);
        impl Drop for Image {
            fn drop(&mut self) {
                unsafe {
                    GdipDisposeImage(self.0);
                }
            }
        }
        let _image = Image(image);
        if orientation {
            #[repr(C)]
            struct Property {
                id: u32,
                length: u32,
                kind: u16,
                value: *mut c_void,
            }
            let mut size = 0;
            if GdipGetPropertyItemSize(image, 0x112, &mut size) == 0
                && size >= std::mem::size_of::<Property>() as u32
            {
                let mut item = vec![0u64; (size as usize + 7) / 8];
                if GdipGetPropertyItem(image, 0x112, size, item.as_mut_ptr().cast()) == 0 {
                    let item = &*(item.as_ptr() as *const Property);
                    if item.length >= 2 && !item.value.is_null() {
                        let value = std::ptr::read_unaligned(item.value.cast::<u16>());
                        let kind = match value {
                            2 => 4,
                            3 => 2,
                            4 => 6,
                            5 => 5,
                            6 => 1,
                            7 => 7,
                            8 => 3,
                            _ => 0,
                        };
                        if kind != 0 {
                            GdipImageRotateFlip(image, kind);
                        }
                    }
                }
            }
        }
        let (mut width, mut height) = (0, 0);
        GdipGetImageWidth(image, &mut width);
        GdipGetImageHeight(image, &mut height);
        if width == 0 || height == 0 {
            return Err("Image has no pixels".into());
        }
        let ratio = (maximum_side as f64 / width.max(height) as f64).min(1.0);
        let mut result = Canvas::new(
            (width as f64 * ratio).round_ties_even().max(1.0) as u32,
            (height as f64 * ratio).round_ties_even().max(1.0) as u32,
        )?;
        if let Some(color) = background {
            result.clear(color)
        }
        GdipSetInterpolationMode(result.graphics, 7);
        let status = GdipDrawImageRect(
            result.graphics,
            image,
            0.0,
            0.0,
            result.width as f32,
            result.height as f32,
        );
        if status != 0 {
            return Err(format!("Image rasterization: {status}"));
        }
        result.flush();
        Ok(result)
    }
    pub fn radial_profile(
        &mut self,
        cx: f32,
        cy: f32,
        radius: f32,
        colors: &[u32],
        positions: &[f32],
    ) {
        if colors.len() < 2 || colors.len() != positions.len() {
            return;
        }
        unsafe {
            let (mut path, mut brush) = (null_mut(), null_mut());
            GdipCreatePath(0, &mut path);
            GdipAddPathEllipse(path, cx - radius, cy - radius, radius * 2.0, radius * 2.0);
            GdipCreatePathGradientFromPath(path, &mut brush);
            GdipSetPathGradientCenterPoint(brush, &FloatPoint { x: cx, y: cy });
            GdipSetPathGradientPresetBlend(
                brush,
                colors.as_ptr(),
                positions.as_ptr(),
                colors.len() as i32,
            );
            GdipFillPath(self.graphics, brush, path);
            GdipDeleteBrush(brush);
            GdipDeletePath(path);
        }
    }
    pub fn clear(&mut self, color: u32) {
        unsafe {
            GdipGraphicsClear(self.graphics, color);
        }
    }
    pub fn with_transform(
        &mut self,
        x: f32,
        y: f32,
        sx: f32,
        sy: f32,
        draw: impl FnOnce(&mut Self),
    ) {
        let mut state = 0;
        unsafe {
            GdipSaveGraphics(self.graphics, &mut state);
            GdipTranslateWorldTransform(self.graphics, x, y, 0);
            GdipScaleWorldTransform(self.graphics, sx, sy, 0);
        }
        draw(self);
        unsafe {
            GdipRestoreGraphics(self.graphics, state);
        }
    }
    pub fn with_matrix(&mut self, m: [f32; 6], draw: impl FnOnce(&mut Self)) {
        let mut state = 0;
        unsafe {
            let mut matrix = null_mut();
            GdipSaveGraphics(self.graphics, &mut state);
            GdipCreateMatrix2(m[0], m[1], m[2], m[3], m[4], m[5], &mut matrix);
            GdipMultiplyWorldTransform(self.graphics, matrix, 0);
            GdipDeleteMatrix(matrix);
        }
        draw(self);
        unsafe {
            GdipRestoreGraphics(self.graphics, state);
        }
    }
    pub fn set_text_hint(&mut self, hint: i32) {
        unsafe {
            GdipSetTextRenderingHint(self.graphics, hint);
        }
    }
    pub fn set_pen_unit(&mut self, unit: i32) {
        self.pen_unit = unit;
    }
    pub fn set_compositing_quality(&mut self, mode: i32) {
        unsafe {
            GdipSetCompositingQuality(self.graphics, mode);
        }
    }
    pub fn linear_gradient_rect(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        angle: f32,
        colors: &[u32],
        positions: &[f32],
    ) {
        if colors.len() < 2 || colors.len() != positions.len() || w <= 0.0 || h <= 0.0 {
            return;
        }
        unsafe {
            let mut brush = null_mut();
            let rect = FloatRect {
                x,
                y,
                width: w,
                height: h,
            };
            if GdipCreateLineBrushFromRectWithAngle(
                &rect,
                colors[0],
                *colors.last().unwrap(),
                angle,
                0,
                3,
                &mut brush,
            ) != 0
            {
                return;
            }
            GdipSetLinePresetBlend(
                brush,
                colors.as_ptr(),
                positions.as_ptr(),
                colors.len() as i32,
            );
            GdipFillRectangle(self.graphics, brush, x, y, w, h);
            GdipDeleteBrush(brush);
        }
    }
    pub fn matrix(&self) -> [f32; 6] {
        let mut m = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
        unsafe {
            let mut matrix = null_mut();
            GdipCreateMatrix2(1.0, 0.0, 0.0, 1.0, 0.0, 0.0, &mut matrix);
            GdipGetWorldTransform(self.graphics, matrix);
            GdipGetMatrixElements(matrix, m.as_mut_ptr());
            GdipDeleteMatrix(matrix);
        }
        m
    }
    pub fn clip_rect(&mut self, x: f32, y: f32, w: f32, h: f32) {
        unsafe {
            GdipSetClipRect(self.graphics, x, y, w, h, 0);
        }
    }
    pub fn clip_rect_i(&mut self, x: i32, y: i32, w: i32, h: i32, mode: i32) {
        unsafe {
            GdipSetClipRectI(self.graphics, x, y, w, h, mode);
        }
    }
    pub fn clip_rect_mode(&mut self, x: f32, y: f32, w: f32, h: f32, mode: i32) {
        unsafe {
            GdipSetClipRect(self.graphics, x, y, w, h, mode);
        }
    }
    pub fn reset_clip(&mut self) {
        unsafe {
            GdipResetClip(self.graphics);
        }
    }
    pub fn flush(&self) {
        unsafe {
            GdipFlush(self.graphics, 1);
        }
    }
    pub fn fill_rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: u32) {
        unsafe {
            let mut brush = null_mut();
            GdipCreateSolidFill(color, &mut brush);
            GdipFillRectangle(self.graphics, brush, x, y, w, h);
            GdipDeleteBrush(brush);
        }
    }
    pub fn line(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, color: u32, width: f32) {
        unsafe {
            GdipDrawLine(self.graphics, self.shared_pen(color, width), x1, y1, x2, y2);
        }
    }
    pub fn arc(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        start: f32,
        sweep: f32,
        color: u32,
        width: f32,
    ) {
        unsafe {
            GdipDrawArc(self.graphics, self.shared_pen(color, width), x, y, w, h, start, sweep);
        }
    }
    pub fn polyline(&mut self, points: &[(f32, f32)], color: u32, width: f32, round_caps: bool) {
        if points.len() < 2 {
            return;
        }
        unsafe {
            let mut path = null_mut();
            GdipCreatePath(0, &mut path);
            for pair in points.windows(2) {
                GdipAddPathLine(path, pair[0].0, pair[0].1, pair[1].0, pair[1].1);
            }
            let pen = self.pen(color, width);
            if !round_caps {
                GdipSetPenStartCap(pen, 0);
                GdipSetPenEndCap(pen, 0);
            }
            GdipDrawPath(self.graphics, pen, path);
            GdipDeletePen(pen);
            GdipDeletePath(path);
        }
    }
    unsafe fn shared_pen(&self, color: u32, width: f32) -> *mut c_void {
        let (pen, unit) = self.shared_pen.get();
        if !pen.is_null() && unit == self.pen_unit {
            GdipSetPenColor(pen, color);
            GdipSetPenWidth(pen, width);
            return pen;
        }
        if !pen.is_null() {
            GdipDeletePen(pen);
        }
        let pen = self.pen(color, width);
        self.shared_pen.set((pen, self.pen_unit));
        pen
    }
    unsafe fn shared_brush(&self, color: u32) -> *mut c_void {
        let brush = self.shared_brush.get();
        if !brush.is_null() {
            GdipSetSolidFillColor(brush, color);
            return brush;
        }
        let mut brush = null_mut();
        GdipCreateSolidFill(color, &mut brush);
        self.shared_brush.set(brush);
        brush
    }
    unsafe fn pen(&self, color: u32, width: f32) -> *mut c_void {
        let mut pen = null_mut();
        GdipCreatePen1(color, width, self.pen_unit, &mut pen);
        GdipSetPenLineJoin(pen, 2);
        GdipSetPenStartCap(pen, 2);
        GdipSetPenEndCap(pen, 2);
        pen
    }
    pub fn ellipse(&mut self, x: f32, y: f32, w: f32, h: f32, color: u32, stroke: Option<f32>) {
        unsafe {
            if let Some(width) = stroke {
                GdipDrawEllipse(self.graphics, self.shared_pen(color, width), x, y, w, h);
            } else {
                GdipFillEllipse(self.graphics, self.shared_brush(color), x, y, w, h);
            }
        }
    }
    pub fn polygon(&mut self, points: &[(f32, f32)], color: u32, stroke: Option<f32>) {
        self.polygon_with_fill(points, color, stroke, 0);
    }
    pub fn polygon_winding(&mut self, points: &[(f32, f32)], color: u32, stroke: Option<f32>) {
        self.polygon_with_fill(points, color, stroke, 1);
    }
    fn polygon_with_fill(
        &mut self,
        points: &[(f32, f32)],
        color: u32,
        stroke: Option<f32>,
        fill: i32,
    ) {
        if points.len() < 3 {
            return;
        }
        unsafe {
            let points: Vec<_> = points.iter().map(|&(x, y)| FloatPoint { x, y }).collect();
            let mut path = null_mut();
            GdipCreatePath(fill, &mut path);
            GdipAddPathPolygon(path, points.as_ptr(), points.len() as i32);
            self.paint_path(path, color, stroke);
            GdipDeletePath(path);
        }
    }
    pub fn polygon_path_mask(
        &self,
        polys: &[Vec<(f32, f32)>],
        alternate: bool,
    ) -> Result<Canvas, String> {
        let canvas = Canvas::new(self.width, self.height)?;
        unsafe {
            let mut path = null_mut();
            if GdipCreatePath(if alternate { 0 } else { 1 }, &mut path) != 0 {
                return Err("GDI+ mask path allocation failed".into());
            }
            for poly in polys.iter().filter(|p| p.len() >= 3) {
                let points: Vec<_> = poly.iter().map(|&(x, y)| FloatPoint { x, y }).collect();
                GdipStartPathFigure(path);
                GdipAddPathPolygon(path, points.as_ptr(), points.len() as i32);
            }
            canvas.paint_path(path, 0xffffffff, None);
            GdipDeletePath(path);
        }
        canvas.flush();
        Ok(canvas)
    }
    pub fn ellipses(&mut self, ellipses: &[(f32, f32, f32, f32)], color: u32, stroke: Option<f32>) {
        unsafe {
            let mut path = null_mut();
            GdipCreatePath(0, &mut path);
            for &(x, y, w, h) in ellipses {
                GdipStartPathFigure(path);
                GdipAddPathEllipse(path, x, y, w, h);
            }
            self.paint_path(path, color, stroke);
            GdipDeletePath(path);
        }
    }
    pub fn radial_ellipse(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        center: u32,
        edge: u32,
        focus: f32,
    ) {
        unsafe {
            let (mut path, mut brush) = (null_mut(), null_mut());
            GdipCreatePath(0, &mut path);
            GdipAddPathEllipse(path, x, y, w, h);
            GdipCreatePathGradientFromPath(path, &mut brush);
            GdipSetPathGradientCenterColor(brush, center);
            let mut count = 1;
            GdipSetPathGradientSurroundColorsWithCount(brush, &edge, &mut count);
            GdipSetPathGradientFocusScales(brush, focus, focus);
            GdipFillPath(self.graphics, brush, path);
            GdipDeleteBrush(brush);
            GdipDeletePath(path);
        }
    }
    unsafe fn paint_path(&self, path: *mut c_void, color: u32, stroke: Option<f32>) {
        if let Some(width) = stroke {
            let pen = self.pen(color, width);
            GdipDrawPath(self.graphics, pen, path);
            GdipDeletePen(pen);
        } else {
            let mut brush = null_mut();
            GdipCreateSolidFill(color, &mut brush);
            GdipFillPath(self.graphics, brush, path);
            GdipDeleteBrush(brush);
        }
    }
    unsafe fn path_handle(data: &[f32], x: f32, y: f32, scale: f32, fill_mode: i32) -> *mut c_void {
        let mut path = null_mut();
        GdipCreatePath(fill_mode, &mut path);
        let (mut i, mut px, mut py) = (0, 0.0, 0.0);
        while i < data.len() {
            let op = data[i] as i32;
            i += 1;
            match op {
                0 if i + 2 <= data.len() => {
                    GdipStartPathFigure(path);
                    px = x + data[i] * scale;
                    py = y + data[i + 1] * scale;
                    i += 2
                }
                1 if i + 2 <= data.len() => {
                    let nx = x + data[i] * scale;
                    let ny = y + data[i + 1] * scale;
                    GdipAddPathLine(path, px, py, nx, ny);
                    px = nx;
                    py = ny;
                    i += 2
                }
                2 if i + 6 <= data.len() => {
                    let nx = x + data[i + 4] * scale;
                    let ny = y + data[i + 5] * scale;
                    GdipAddPathBezier(
                        path,
                        px,
                        py,
                        x + data[i] * scale,
                        y + data[i + 1] * scale,
                        x + data[i + 2] * scale,
                        y + data[i + 3] * scale,
                        nx,
                        ny,
                    );
                    px = nx;
                    py = ny;
                    i += 6
                }
                3 => {
                    GdipClosePathFigure(path);
                }
                _ => break,
            }
        }
        path
    }
    /// Original Kit path encoding, also used to establish source GDI+ clipping.
    pub fn path(
        &mut self,
        data: &[f32],
        x: f32,
        y: f32,
        scale: f32,
        color: u32,
        stroke: Option<f32>,
    ) {
        unsafe {
            let path = Self::path_handle(data, x, y, scale, 0);
            self.paint_path(path, color, stroke.map(|w| w * scale));
            GdipDeletePath(path);
        }
    }
    /// SVG nonzero-winding, butt-cap path rendering for UI fills and segmented strokes.
    pub fn path_winding(
        &mut self,
        data: &[f32],
        x: f32,
        y: f32,
        scale: f32,
        color: u32,
        stroke: Option<f32>,
    ) {
        unsafe {
            let path = Self::path_handle(data, x, y, scale, 1);
            if let Some(width) = stroke {
                let pen = self.pen(color, width * scale);
                GdipSetPenStartCap(pen, 0);
                GdipSetPenEndCap(pen, 0);
                GdipDrawPath(self.graphics, pen, path);
                GdipDeletePen(pen);
            } else {
                self.paint_path(path, color, None);
            }
            GdipDeletePath(path);
        }
    }
    pub fn with_clip_path(
        &mut self,
        data: &[f32],
        x: f32,
        y: f32,
        scale: f32,
        draw: impl FnOnce(&mut Self),
    ) {
        let mut state = 0;
        unsafe {
            GdipSaveGraphics(self.graphics, &mut state);
            let path = Self::path_handle(data, x, y, scale, 0);
            GdipSetClipPath(self.graphics, path, 1);
            GdipDeletePath(path);
        }
        draw(self);
        unsafe {
            GdipRestoreGraphics(self.graphics, state);
        }
    }
    pub fn text(
        &mut self,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        text: &str,
        size: f32,
        color: u32,
        bold: bool,
    ) {
        self.text_aligned(x, y, width, height, text, size, color, bold, 0)
    }
    pub fn text_aligned(
        &mut self,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        text: &str,
        size: f32,
        color: u32,
        bold: bool,
        align: i32,
    ) {
        self.text_layout(
            x,
            y,
            width,
            height,
            text,
            size,
            color,
            bold,
            "Microsoft YaHei UI",
            4096,
            align,
            1,
            3,
        )
    }
    pub fn text_layout(
        &mut self,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        text: &str,
        size: f32,
        color: u32,
        bold: bool,
        family_name: &str,
        flags: i32,
        halign: i32,
        valign: i32,
        trimming: i32,
    ) {
        unsafe {
            let (mut family, mut font, mut format, mut brush) =
                (null_mut(), null_mut(), null_mut(), null_mut());
            if GdipCreateFontFamilyFromName(wide(family_name).as_ptr(), null_mut(), &mut family)
                != 0
            {
                GdipGetGenericFontFamilySansSerif(&mut family);
            }
            GdipCreateFont(family, size, if bold { 1 } else { 0 }, 2, &mut font);
            GdipCreateStringFormat(flags, 0, &mut format);
            GdipSetStringFormatAlign(format, halign);
            GdipSetStringFormatLineAlign(format, valign);
            GdipSetStringFormatTrimming(format, trimming);
            GdipCreateSolidFill(color, &mut brush);
            let chars: Vec<u16> = text.encode_utf16().collect();
            GdipDrawString(
                self.graphics,
                chars.as_ptr(),
                chars.len() as i32,
                font,
                &FloatRect {
                    x,
                    y,
                    width,
                    height,
                },
                format,
                brush,
            );
            GdipDeleteBrush(brush);
            GdipDeleteStringFormat(format);
            GdipDeleteFont(font);
            GdipDeleteFontFamily(family);
        }
    }
    pub fn measure_text(&self, text: &str, size: f32, bold: bool) -> f32 {
        unsafe {
            let (mut family, mut font, mut format) = (null_mut(), null_mut(), null_mut());
            if GdipCreateFontFamilyFromName(
                wide("Microsoft YaHei UI").as_ptr(),
                null_mut(),
                &mut family,
            ) != 0
            {
                GdipGetGenericFontFamilySansSerif(&mut family);
            }
            GdipCreateFont(family, size, if bold { 1 } else { 0 }, 2, &mut font);
            GdipCreateStringFormat(4096, 0, &mut format);
            let chars: Vec<_> = text.encode_utf16().collect();
            let mut bounds = FloatRect {
                x: 0.0,
                y: 0.0,
                width: 0.0,
                height: 0.0,
            };
            GdipMeasureString(
                self.graphics,
                chars.as_ptr(),
                chars.len() as i32,
                font,
                &FloatRect {
                    x: 0.0,
                    y: 0.0,
                    width: 10000.0,
                    height: 10000.0,
                },
                format,
                &mut bounds,
                null_mut(),
                null_mut(),
            );
            GdipDeleteStringFormat(format);
            GdipDeleteFont(font);
            GdipDeleteFontFamily(family);
            bounds.width
        }
    }
    pub fn blit(&mut self, source: &Canvas, x: i32, y: i32, width: u32, height: u32, opacity: u8) {
        source.flush();
        self.blit_bgra(
            &source.pixels,
            source.width,
            source.height,
            x,
            y,
            width,
            height,
            opacity,
        );
    }
    pub fn text_typographic(
        &mut self,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        text: &str,
        size: f32,
        color: u32,
        bold: bool,
        family_name: &str,
        flags: i32,
        halign: i32,
        valign: i32,
        trimming: i32,
    ) {
        if text.is_empty() || width <= 0.0 || height <= 0.0 {
            return;
        }
        let chars: Vec<u16> = text.encode_utf16().collect();
        with_cached_typographic_text(
            family_name,
            size,
            bold,
            flags,
            halign,
            valign,
            trimming,
            |font, format| unsafe {
                let brush = self.shared_brush(color);
                GdipDrawString(
                    self.graphics,
                    chars.as_ptr(),
                    chars.len() as i32,
                    font,
                    &FloatRect {
                        x,
                        y,
                        width,
                        height,
                    },
                    format,
                    brush,
                );
            },
        );
    }
    pub fn measure_text_typographic(
        &self,
        text: &str,
        size: f32,
        bold: bool,
        family_name: &str,
        flags: i32,
    ) -> (f32, f32, f32) {
        let chars: Vec<u16> = text.encode_utf16().collect();
        with_cached_typographic_text(
            family_name,
            size,
            bold,
            flags,
            0,
            0,
            0,
            |font, format| unsafe {
                let mut bounds = FloatRect {
                    x: 0.0,
                    y: 0.0,
                    width: 0.0,
                    height: 0.0,
                };
                if !chars.is_empty() {
                    GdipMeasureString(
                        self.graphics,
                        chars.as_ptr(),
                        chars.len() as i32,
                        font,
                        &FloatRect {
                            x: 0.0,
                            y: 0.0,
                            width: 100000.0,
                            height: 100000.0,
                        },
                        format,
                        &mut bounds,
                        null_mut(),
                        null_mut(),
                    );
                }
                let mut height = 0.0;
                GdipGetFontHeight(font, self.graphics, &mut height);
                (bounds.width, bounds.height, height)
            },
        )
    }
    pub fn draw_shared_bitmap(
        &mut self,
        source: &SharedBitmap,
        dst: (f32, f32, f32, f32),
        src: Option<(f32, f32, f32, f32)>,
        opacity: f32,
        interpolation: i32,
    ) {
        let (sx, sy, sw, sh) =
            src.unwrap_or((0.0, 0.0, source.width as f32, source.height as f32));
        if dst.2 <= 0.0 || dst.3 <= 0.0 || sw <= 0.0 || sh <= 0.0 || opacity <= 0.0 {
            return;
        }
        unsafe {
            let mut attributes = null_mut();
            if opacity < 1.0 {
                GdipCreateImageAttributes(&mut attributes);
                let mut matrix = [0.0f32; 25];
                for i in 0..5 {
                    matrix[i * 5 + i] = 1.0;
                }
                matrix[18] = opacity.clamp(0.0, 1.0);
                GdipSetImageAttributesColorMatrix(attributes, 1, 1, matrix.as_ptr(), null(), 0);
            }
            let mut previous = 0;
            GdipGetInterpolationMode(self.graphics, &mut previous);
            GdipSetInterpolationMode(self.graphics, interpolation);
            GdipDrawImageRectRect(
                self.graphics,
                source.bitmap,
                dst.0,
                dst.1,
                dst.2,
                dst.3,
                sx,
                sy,
                sw,
                sh,
                2,
                attributes,
                null(),
                null_mut(),
            );
            GdipSetInterpolationMode(self.graphics, previous);
            if !attributes.is_null() {
                GdipDisposeImageAttributes(attributes);
            }
        }
    }
    pub fn draw_bitmap_view(
        &mut self,
        source: &BitmapView,
        dst: (f32, f32, f32, f32),
        src: Option<(f32, f32, f32, f32)>,
        opacity: f32,
        interpolation: i32,
    ) {
        let (sx, sy, sw, sh) =
            src.unwrap_or((0.0, 0.0, source.width as f32, source.height as f32));
        if dst.2 <= 0.0 || dst.3 <= 0.0 || sw <= 0.0 || sh <= 0.0 || opacity <= 0.0 {
            return;
        }
        unsafe {
            let mut attributes = null_mut();
            if opacity < 1.0 {
                GdipCreateImageAttributes(&mut attributes);
                let mut matrix = [0.0f32; 25];
                for i in 0..5 {
                    matrix[i * 5 + i] = 1.0;
                }
                matrix[18] = opacity.clamp(0.0, 1.0);
                GdipSetImageAttributesColorMatrix(attributes, 1, 1, matrix.as_ptr(), null(), 0);
            }
            let mut previous = 0;
            GdipGetInterpolationMode(self.graphics, &mut previous);
            GdipSetInterpolationMode(self.graphics, interpolation);
            GdipDrawImageRectRect(
                self.graphics,
                source.bitmap,
                dst.0,
                dst.1,
                dst.2,
                dst.3,
                sx,
                sy,
                sw,
                sh,
                2,
                attributes,
                null(),
                null_mut(),
            );
            GdipSetInterpolationMode(self.graphics, previous);
            if !attributes.is_null() {
                GdipDisposeImageAttributes(attributes);
            }
        }
    }
    pub fn draw_image(
        &mut self,
        source: &Canvas,
        dst: (f32, f32, f32, f32),
        src: Option<(f32, f32, f32, f32)>,
        opacity: f32,
        interpolation: i32,
        wrap_flip: bool,
    ) {
        self.draw_image_tinted(source, dst, src, opacity, interpolation, wrap_flip, 1.0)
    }
    pub fn draw_image_integer(
        &mut self,
        source: &Canvas,
        dst: (i32, i32, i32, i32),
        src: Option<(i32, i32, i32, i32)>,
        interpolation: i32,
        wrap_flip: bool,
    ) {
        source.flush();
        let (sx, sy, sw, sh) = src.unwrap_or((0, 0, source.width as i32, source.height as i32));
        if dst.2 <= 0 || dst.3 <= 0 || sw <= 0 || sh <= 0 {
            return;
        }
        unsafe {
            let mut attributes = null_mut();
            if wrap_flip {
                GdipCreateImageAttributes(&mut attributes);
                GdipSetImageAttributesWrapMode(attributes, 3, 0, 0);
            }
            let mut previous = 0;
            GdipGetInterpolationMode(self.graphics, &mut previous);
            GdipSetInterpolationMode(self.graphics, interpolation);
            GdipDrawImageRectRectI(
                self.graphics,
                source.bitmap,
                dst.0,
                dst.1,
                dst.2,
                dst.3,
                sx,
                sy,
                sw,
                sh,
                2,
                attributes,
                null(),
                null_mut(),
            );
            GdipSetInterpolationMode(self.graphics, previous);
            if !attributes.is_null() {
                GdipDisposeImageAttributes(attributes);
            }
        }
    }
    pub fn draw_image_tinted(
        &mut self,
        source: &Canvas,
        dst: (f32, f32, f32, f32),
        src: Option<(f32, f32, f32, f32)>,
        opacity: f32,
        interpolation: i32,
        wrap_flip: bool,
        gain: f32,
    ) {
        source.flush();
        let (sx, sy, sw, sh) = src.unwrap_or((0.0, 0.0, source.width as f32, source.height as f32));
        if dst.2 <= 0.0 || dst.3 <= 0.0 || sw <= 0.0 || sh <= 0.0 {
            return;
        }
        unsafe {
            let mut attributes = null_mut();
            if opacity < 1.0 || wrap_flip || gain != 1.0 {
                GdipCreateImageAttributes(&mut attributes);
                if opacity < 1.0 || gain != 1.0 {
                    let mut matrix = [0.0f32; 25];
                    for i in 0..5 {
                        matrix[i * 5 + i] = 1.0;
                    }
                    matrix[0] = gain;
                    matrix[6] = gain;
                    matrix[12] = gain;
                    matrix[18] = opacity.clamp(0.0, 1.0);
                    GdipSetImageAttributesColorMatrix(attributes, 1, 1, matrix.as_ptr(), null(), 0);
                }
                if wrap_flip {
                    GdipSetImageAttributesWrapMode(attributes, 3, 0, 0);
                }
            }
            let mut previous = 0;
            GdipGetInterpolationMode(self.graphics, &mut previous);
            GdipSetInterpolationMode(self.graphics, interpolation);
            GdipDrawImageRectRect(
                self.graphics,
                source.bitmap,
                dst.0,
                dst.1,
                dst.2,
                dst.3,
                sx,
                sy,
                sw,
                sh,
                2,
                attributes,
                null(),
                null_mut(),
            );
            GdipSetInterpolationMode(self.graphics, previous);
            if !attributes.is_null() {
                GdipDisposeImageAttributes(attributes);
            }
        }
    }
    pub fn blit_bgra(
        &mut self,
        source: &[u8],
        sw: u32,
        sh: u32,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
        opacity: u8,
    ) {
        if sw == 0
            || sh == 0
            || width == 0
            || height == 0
            || source.len() < sw as usize * sh as usize * 4
        {
            return;
        }
        self.flush();
        for dy in 0..height as i32 {
            let ty = y + dy;
            if ty < 0 || ty >= self.height as i32 {
                continue;
            }
            for dx in 0..width as i32 {
                let tx = x + dx;
                if tx < 0 || tx >= self.width as i32 {
                    continue;
                }
                let si = ((dy as u64 * sh as u64 / height as u64 * sw as u64)
                    + (dx as u64 * sw as u64 / width as u64)) as usize
                    * 4;
                let di = (ty as usize * self.width as usize + tx as usize) * 4;
                let alpha = source[si + 3] as u32 * opacity as u32 / 255;
                for c in 0..4 {
                    self.pixels[di + c] = (source[si + c] as u32 * opacity as u32 / 255
                        + self.pixels[di + c] as u32 * (255 - alpha) / 255)
                        .min(255) as u8;
                }
            }
        }
    }
    pub fn save_png(&self, path: &Path) -> Result<(), String> {
        self.flush();
        let mut rgba = self.pixels.clone();
        for p in rgba.chunks_exact_mut(4) {
            let a = p[3] as u32;
            if a == 0 {
                p.fill(0);
                continue;
            }
            let b = p[0];
            p[0] = (p[2] as u32 * 255 / a).min(255) as u8;
            p[1] = (p[1] as u32 * 255 / a).min(255) as u8;
            p[2] = (b as u32 * 255 / a).min(255) as u8;
        }
        image::save_buffer(
            path,
            &rgba,
            self.width,
            self.height,
            image::ColorType::Rgba8,
        )
        .map_err(|e| e.to_string())
    }
}
impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            let (pen, _) = self.shared_pen.get();
            if !pen.is_null() {
                GdipDeletePen(pen);
            }
            let brush = self.shared_brush.get();
            if !brush.is_null() {
                GdipDeleteBrush(brush);
            }
            GdipDeleteGraphics(self.graphics);
            GdipDisposeImage(self.bitmap);
        }
    }
}

static TOPMOST_CEILING: AtomicIsize = AtomicIsize::new(0);

fn effective_prev(hwnd: Handle, anchor: Handle) -> Handle {
    use windows::Win32::{
        Foundation::HWND,
        System::Threading::GetCurrentProcessId,
        UI::WindowsAndMessaging::{
            GetWindow, GetWindowLongPtrW, GetWindowThreadProcessId, IsWindowVisible, GWL_EXSTYLE,
            GW_HWNDPREV, WS_EX_TRANSPARENT,
        },
    };
    let self_pid = unsafe { GetCurrentProcessId() };
    let mut current = hwnd;
    for _ in 0..64 {
        let prev = unsafe { GetWindow(HWND(current as _), GW_HWNDPREV) }
            .unwrap_or_default()
            .0 as Handle;
        if prev == 0 {
            return 0;
        }
        let visible = unsafe { IsWindowVisible(HWND(prev as _)).as_bool() };
        if !visible {
            current = prev;
            continue;
        }
        // The pointer itself can be the requested anchor, even though it is click-through.
        if prev == anchor {
            return prev;
        }
        let mut pid = 0u32;
        unsafe {
            GetWindowThreadProcessId(HWND(prev as _), Some(&mut pid));
        }
        let style = unsafe { GetWindowLongPtrW(HWND(prev as _), GWL_EXSTYLE) };
        if pid == self_pid && (style & WS_EX_TRANSPARENT.0 as isize) != 0 {
            // Skip own click-through pointer overlays (trail/lens/portal) sitting above menus.
            current = prev;
            continue;
        }
        return prev;
    }
    0
}

/// Keep a group of topmost windows in a stable front-to-back order. Raising
/// every sibling separately makes overlapping translucent surfaces alternate.
pub fn stack_topmost_windows<'a>(
    windows: impl IntoIterator<Item = &'a LayeredWindow>,
    mut anchor: Option<Handle>,
) -> usize {
    use windows::Win32::{
        Foundation::HWND,
        UI::WindowsAndMessaging::{GetWindowLongPtrW, GWL_EXSTYLE, WS_EX_TOPMOST},
    };
    let mut changed = 0;
    for window in windows {
        let upper = anchor.unwrap_or_else(|| window.topmost_anchor());
        let previous = effective_prev(window.hwnd, upper);
        let is_topmost =
            unsafe { GetWindowLongPtrW(HWND(window.hwnd as _), GWL_EXSTYLE) & WS_EX_TOPMOST.0 as isize }
                != 0;
        let already_in_place = if upper == -1 {
            is_topmost && (previous == 0 || previous == TOPMOST_CEILING.load(Ordering::Acquire))
        } else {
            previous == upper
        };
        if !already_in_place {
            unsafe {
                SetWindowPos(window.hwnd, upper, 0, 0, 0, 0, 1 | 2 | 0x10);
            }
            if upper == -1 {
                let after = effective_prev(window.hwnd, upper);
                if after != 0 && after == previous {
                    TOPMOST_CEILING.store(after, Ordering::Release);
                }
            }
            changed += 1;
        }
        anchor = Some(window.hwnd);
    }
    changed
}

pub struct LayeredWindow {
    pub hwnd: Handle,
    dc: Handle,
    bitmap: Handle,
    old: Handle,
    bits: *mut u8,
    presented_opacity: Option<u8>,
    width: u32,
    height: u32,
    pub x: i32,
    pub y: i32,
    pub visible: bool,
    topmost: bool,
    cloaked: bool,
}
impl LayeredWindow {
    pub(crate) fn register_pointer_overlay(&self) {
        POINTER_OVERLAY.store(self.hwnd, Ordering::Release);
    }
    fn topmost_anchor(&self) -> Handle {
        use windows::Win32::{
            Foundation::HWND,
            UI::WindowsAndMessaging::{
                GetWindowLongPtrW, IsWindowVisible, GWL_EXSTYLE, WS_EX_TOPMOST,
            },
        };
        let pointer = POINTER_OVERLAY.load(Ordering::Acquire);
        // Menus/widgets must stay below the pointer even when their UI thread
        // raises them between two presenter frames. Move only this window;
        // never synchronously reposition the other thread's pointer window.
        if pointer != 0
            && pointer != self.hwnd
            && unsafe {
                IsWindowVisible(HWND(pointer as _)).as_bool()
                    && GetWindowLongPtrW(HWND(pointer as _), GWL_EXSTYLE) & WS_EX_TOPMOST.0 as isize
                        != 0
            }
        {
            pointer
        } else {
            -1 // HWND_TOPMOST, including when the themed pointer is disabled.
        }
    }
    pub fn dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }
    pub fn set_cursor(&self, resource: u16) {
        unsafe {
            SetPropW(
                self.hwnd,
                wide("InterestingMouse.Rust.CursorResource").as_ptr(),
                resource as Handle,
            );
        }
    }
    pub fn new(title: &str, click_through: bool) -> Result<Self, String> {
        Self::with_proc(title, click_through, default_proc)
    }
    pub fn with_proc(
        title: &str,
        click_through: bool,
        proc: unsafe extern "system" fn(Handle, u32, usize, isize) -> isize,
    ) -> Result<Self, String> {
        unsafe {
            let class = wide(title);
            let instance = GetModuleHandleW(null());
            let wc = WindowClass {
                size: std::mem::size_of::<WindowClass>() as u32,
                style: 8,
                proc: Some(proc),
                extra: 0,
                window_extra: 0,
                instance,
                icon: 0,
                cursor: 0,
                background: 0,
                menu: null(),
                class: class.as_ptr(),
                small_icon: 0,
            };
            RegisterClassExW(&wc);
            let hwnd = CreateWindowExW(
                0x00080000 | 0x08000000 | 0x80 | 0x8 | if click_through { 0x20 } else { 0 },
                class.as_ptr(),
                class.as_ptr(),
                0x80000000,
                0,
                0,
                1,
                1,
                0,
                0,
                instance,
                null(),
            );
            if hwnd == 0 {
                return Err(format!("CreateWindowEx: {}", GetLastError()));
            }
            let dc = CreateCompatibleDC(0);
            if dc == 0 {
                DestroyWindow(hwnd);
                return Err("CreateCompatibleDC failed".into());
            }
            Ok(Self {
                hwnd,
                dc,
                bitmap: 0,
                old: 0,
                bits: null_mut(),
                presented_opacity: None,
                width: 0,
                height: 0,
                x: 0,
                y: 0,
                visible: false,
                topmost: true,
                cloaked: false,
            })
        }
    }
    pub fn present(
        &mut self,
        pixels: &[u8],
        width: u32,
        height: u32,
        x: i32,
        y: i32,
        opacity: u8,
    ) -> Result<(), String> {
        let len = Self::pixel_len(width, height)?;
        if pixels.len() < len {
            return Err("Invalid layered-window frame".into());
        }
        self.ensure_bitmap(width, height)?;
        unsafe { std::ptr::copy_nonoverlapping(pixels.as_ptr(), self.bits, len) };
        self.present_retained(x, y, opacity, FrameDamage::Full)
    }

    fn pixel_len(width: u32, height: u32) -> Result<usize, String> {
        if !(1..=16384).contains(&width) || !(1..=16384).contains(&height) {
            return Err("Invalid layered-window frame".into());
        }
        Ok(width as usize * height as usize * 4)
    }

    fn ensure_bitmap(&mut self, width: u32, height: u32) -> Result<bool, String> {
        if self.bitmap != 0 && (self.width, self.height) == (width, height) {
            return Ok(false);
        }
        unsafe {
            let info = BitmapInfo {
                size: 40,
                width: width as i32,
                height: -(height as i32),
                planes: 1,
                bits: 32,
                compression: 0,
                image_size: 0,
                x: 0,
                y: 0,
                used: 0,
                important: 0,
                colors: 0,
            };
            let mut bits = null_mut();
            let bitmap = CreateDIBSection(
                self.dc,
                (&info as *const BitmapInfo).cast(),
                0,
                &mut bits,
                0,
                0,
            );
            if bitmap == 0 || bits.is_null() {
                if bitmap != 0 {
                    DeleteObject(bitmap);
                }
                return Err("CreateDIBSection failed".into());
            }
            if self.bitmap != 0 {
                SelectObject(self.dc, self.old);
                DeleteObject(self.bitmap);
            }
            self.old = SelectObject(self.dc, bitmap);
            self.bitmap = bitmap;
            self.bits = bits.cast();
            self.width = width;
            self.height = height;
            self.presented_opacity = None;
        }
        Ok(true)
    }

    pub(crate) fn release_bitmap(&mut self) {
        if self.bitmap != 0 {
            unsafe {
                SelectObject(self.dc, self.old);
                DeleteObject(self.bitmap);
            }
            self.bitmap = 0;
            self.old = 0;
            self.bits = null_mut();
            self.width = 0;
            self.height = 0;
            self.presented_opacity = None;
        }
    }

    pub(crate) fn paint_retained(
        &mut self,
        width: u32,
        height: u32,
        x: i32,
        y: i32,
        opacity: u8,
        paint: impl FnOnce(&mut [u8], bool) -> Result<FrameDamage, String>,
    ) -> Result<(), String> {
        let len = Self::pixel_len(width, height)?;
        let recreated = self.ensure_bitmap(width, height)?;
        // The DIB owns this byte span until it is replaced. Initialize new storage
        // before making a slice and return the exclusive borrow before Win32 reads it.
        let pixels = unsafe {
            if recreated {
                self.bits.write_bytes(0, len);
            }
            std::slice::from_raw_parts_mut(self.bits, len)
        };
        let damage = paint(pixels, recreated)?;
        self.present_retained(x, y, opacity, damage)
    }

    pub(crate) fn present_retained(
        &mut self,
        x: i32,
        y: i32,
        opacity: u8,
        damage: FrameDamage,
    ) -> Result<(), String> {
        self.present_bitmap_region((self.width, self.height), (x, y), opacity, damage)
    }

    fn present_bitmap_region(
        &mut self,
        (width, height): (u32, u32),
        (x, y): (i32, i32),
        opacity: u8,
        damage: FrameDamage,
    ) -> Result<(), String> {
        if self.bitmap == 0 {
            return Err("Layered window has no frame to present".into());
        }
        // Size, position, visibility and blend changes require a complete submission.
        let dirty = if !self.visible
            || (self.x, self.y) != (x, y)
            || self.presented_opacity != Some(opacity)
        {
            None
        } else {
            match damage {
                FrameDamage::Unchanged => return Ok(()),
                FrameDamage::Partial(rect) => Some(rect),
                FrameDamage::Full => None,
            }
        };
        unsafe {
            let destination = Point { x, y };
            let window_size = Size {
                cx: width as i32,
                cy: height as i32,
            };
            let source_point = Point { x: 0, y: 0 };
            let blend = Blend {
                operation: 0,
                flags: 0,
                alpha: opacity,
                format: 1,
            };
            let error = {
                let _timing =
                    crate::diagnostics::Timing::start(crate::diagnostics::Metric::LayeredWindow);
                let partial = dirty.is_some_and(|rect| {
                    let info = LayerInfo {
                        size: std::mem::size_of::<LayerInfo>() as u32,
                        screen: 0,
                        destination: null(),
                        window_size: &window_size,
                        source: self.dc,
                        source_point: &source_point,
                        key: 0,
                        blend: &blend,
                        flags: 2 | 8, // ULW_ALPHA | ULW_EX_NORESIZE
                        dirty: &rect,
                    };
                    UpdateLayeredWindowIndirect(self.hwnd, &info) != 0
                });
                let updated = partial
                    || UpdateLayeredWindow(
                        self.hwnd,
                        0,
                        &destination,
                        &window_size,
                        self.dc,
                        &source_point,
                        0,
                        &blend,
                        2,
                    ) != 0;
                (!updated).then(|| GetLastError())
            };
            if let Some(error) = error {
                self.presented_opacity = None;
                return Err(format!("UpdateLayeredWindow: {error}"));
            }
            if !self.visible {
                SetWindowPos(
                    self.hwnd,
                    if self.topmost {
                        self.topmost_anchor()
                    } else {
                        -2
                    },
                    0,
                    0,
                    0,
                    0,
                    1 | 2 | 0x10 | 0x40,
                );
            }
            self.x = x;
            self.y = y;
            self.presented_opacity = Some(opacity);
            self.visible = true;
            Ok(())
        }
    }
    #[allow(dead_code)]
    pub fn present_canvas(&mut self, canvas: &Canvas, x: i32, y: i32) -> Result<(), String> {
        canvas.flush();
        self.present(&canvas.pixels, canvas.width, canvas.height, x, y, 255)
    }
    pub fn hide(&mut self) {
        if self.visible {
            unsafe {
                ShowWindow(self.hwnd, 0);
            }
            self.visible = false;
        }
    }
    pub fn set_activatable(&self, activatable: bool) {
        use windows::Win32::{
            Foundation::HWND,
            UI::WindowsAndMessaging::{GetWindowLongPtrW, SetWindowLongPtrW, GWL_EXSTYLE},
        };
        const WS_EX_NOACTIVATE: isize = 0x0800_0000;
        unsafe {
            let hwnd = HWND(self.hwnd as _);
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            let next = if activatable {
                ex & !WS_EX_NOACTIVATE
            } else {
                ex | WS_EX_NOACTIVATE
            };
            if next != ex {
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, next);
            }
        }
    }
    pub fn set_click_through(&self, click_through: bool) {
        use windows::Win32::{
            Foundation::HWND,
            UI::WindowsAndMessaging::{GetWindowLongPtrW, SetWindowLongPtrW, GWL_EXSTYLE},
        };
        const WS_EX_TRANSPARENT: isize = 0x0000_0020;
        unsafe {
            let hwnd = HWND(self.hwnd as _);
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            let next = if click_through {
                ex | WS_EX_TRANSPARENT
            } else {
                ex & !WS_EX_TRANSPARENT
            };
            if next != ex {
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, next);
            }
        }
    }
    pub fn focus(&self) {
        self.set_activatable(true);
        unsafe {
            SetForegroundWindow(self.hwnd);
            SetFocus(self.hwnd);
        }
    }
    pub fn blur(&self) {
        unsafe {
            if GetFocus() == self.hwnd {
                SetFocus(0);
            }
        }
    }
    pub fn is_focused(&self) -> bool {
        unsafe { GetFocus() == self.hwnd }
    }
    pub fn move_to(&mut self, x: i32, y: i32) {
        if unsafe { SetWindowPos(self.hwnd, 0, x, y, 0, 0, 1 | 4 | 0x10) } != 0 {
            self.x = x;
            self.y = y;
        }
    }
    pub fn set_topmost(&mut self, enabled: bool) {
        if self.topmost != enabled {
            unsafe {
                SetWindowPos(
                    self.hwnd,
                    if enabled { self.topmost_anchor() } else { -2 },
                    0,
                    0,
                    0,
                    0,
                    1 | 2 | 0x10,
                );
            }
            self.topmost = enabled;
        }
    }
    pub fn raise(&self) {
        if self.topmost {
            // Hidden owner windows can remain immediately above the pointer
            // even when a visible menu jumps in front of both.
            stack_topmost_windows([self], None);
        } else {
            unsafe {
                SetWindowPos(self.hwnd, -2, 0, 0, 0, 0, 1 | 2 | 0x10);
            }
        }
    }
    pub fn set_cloaked(&mut self, cloaked: bool) -> Result<(), String> {
        if self.cloaked == cloaked {
            return Ok(());
        }
        let value = if cloaked { 1i32 } else { 0 };
        unsafe {
            windows::Win32::Graphics::Dwm::DwmSetWindowAttribute(
                windows::Win32::Foundation::HWND(self.hwnd as *mut c_void),
                windows::Win32::Graphics::Dwm::DWMWA_CLOAK,
                (&value as *const i32).cast(),
                4,
            )
            .map_err(|e| e.to_string())?;
        }
        self.cloaked = cloaked;
        Ok(())
    }
}
impl Drop for LayeredWindow {
    fn drop(&mut self) {
        let _ = POINTER_OVERLAY.compare_exchange(self.hwnd, 0, Ordering::AcqRel, Ordering::Acquire);
        unsafe {
            DestroyWindow(self.hwnd);
            if self.bitmap != 0 {
                SelectObject(self.dc, self.old);
                DeleteObject(self.bitmap);
            }
            DeleteDC(self.dc);
        }
    }
}
pub unsafe extern "system" fn default_proc(
    hwnd: Handle,
    message: u32,
    wparam: usize,
    lparam: isize,
) -> isize {
    if message == 0x20 && lparam as u16 == 1 {
        let resource = GetPropW(hwnd, wide("InterestingMouse.Rust.CursorResource").as_ptr());
        let cursor = LoadCursorW(
            0,
            if resource == 0 {
                32512usize as *const u16
            } else {
                resource as *const u16
            },
        );
        if cursor != 0 {
            SetCursor(cursor);
            return 1;
        }
    }
    if message == 0x21 {
        return 3;
    }
    DefWindowProcW(hwnd, message, wparam, lparam)
}
pub fn cursor_position() -> (i32, i32) {
    let mut point = Point::default();
    unsafe {
        GetCursorPos(&mut point);
    }
    (point.x, point.y)
}
pub fn key_down(key: i32) -> bool {
    unsafe { GetAsyncKeyState(key) < 0 }
}
pub fn display_rectangles() -> Vec<Rect> {
    unsafe extern "system" fn visit(_: Handle, _: Handle, rect: *mut Rect, data: isize) -> i32 {
        if !rect.is_null() {
            (&mut *(data as *mut Vec<Rect>)).push(*rect);
        }
        1
    }
    let mut monitors = vec![];
    unsafe {
        EnumDisplayMonitors(
            0,
            null(),
            Some(visit),
            &mut monitors as *mut Vec<Rect> as isize,
        );
    }
    monitors
}

pub fn pump_messages() -> bool {
    unsafe {
        let mut message: Message = std::mem::zeroed();
        while PeekMessageW(&mut message, 0, 0, 0, 1) != 0 {
            if message.message == 0x12 {
                return false;
            }
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retained_layered_window_reuses_pixels_until_resized() {
        let mut window =
            LayeredWindow::new("InterestingMouse.Rust.Test.RetainedDib", true).unwrap();
        window
            .paint_retained(16, 16, -30000, -30000, 255, |pixels, recreated| {
                assert!(recreated);
                pixels.fill(0);
                pixels[..4].copy_from_slice(&[0, 0, 96, 128]);
                Ok(FrameDamage::Full)
            })
            .unwrap();
        window
            .paint_retained(16, 16, -30000, -30000, 255, |pixels, recreated| {
                assert!(!recreated);
                assert_eq!(&pixels[..4], &[0, 0, 96, 128]);
                pixels[4..8].copy_from_slice(&[0, 96, 0, 128]);
                Ok(FrameDamage::Partial(Rect {
                    left: 1,
                    top: 0,
                    right: 2,
                    bottom: 1,
                }))
            })
            .unwrap();
        window
            .present_retained(-30001, -30000, 128, FrameDamage::Unchanged)
            .unwrap();
        window
            .paint_retained(20, 16, -30001, -30000, 128, |pixels, recreated| {
                assert!(recreated);
                assert_eq!(pixels.len(), 20 * 16 * 4);
                pixels.fill(0);
                Ok(FrameDamage::Full)
            })
            .unwrap();
    }
    #[test]
    #[ignore = "Explicit overlapping own-window stack regression; no system cursor or input changes"]
    fn overlapping_widgets_keep_their_order_during_repaint() {
        use windows::Win32::{
            Foundation::HWND,
            UI::WindowsAndMessaging::{GetWindow, GW_HWNDPREV},
        };
        fn above(upper: Handle, lower: Handle) -> bool {
            let mut next = unsafe { GetWindow(HWND(lower as _), GW_HWNDPREV) }.unwrap_or_default();
            for _ in 0..512 {
                if next.0 as Handle == upper {
                    return true;
                }
                if next.0.is_null() {
                    break;
                }
                next = unsafe { GetWindow(next, GW_HWNDPREV) }.unwrap_or_default();
            }
            false
        }
        let mut pointer =
            LayeredWindow::new("InterestingMouse.Rust.Test.WidgetOrder.Pointer", true).unwrap();
        pointer.register_pointer_overlay();
        let mut player =
            LayeredWindow::new("InterestingMouse.Rust.Test.WidgetOrder.Player", false).unwrap();
        let mut cluster =
            LayeredWindow::new("InterestingMouse.Rust.Test.WidgetOrder.Cluster", false).unwrap();
        let mut standalone =
            LayeredWindow::new("InterestingMouse.Rust.Test.WidgetOrder.Audio", false).unwrap();
        let pixels = [127u8; 32 * 32 * 4];
        for window in [&mut pointer, &mut player, &mut cluster, &mut standalone] {
            window
                .present(&pixels, 32, 32, -30000, -30000, 255)
                .unwrap();
        }
        standalone.raise();
        assert!(above(standalone.hwnd, player.hwnd));
        // The old per-frame loop puts each sibling over the preceding one.
        player.raise();
        assert!(above(player.hwnd, standalone.hwnd));
        cluster.raise();
        assert!(above(cluster.hwnd, player.hwnd));
        standalone.raise();
        assert!(above(standalone.hwnd, cluster.hwnd));

        stack_topmost_windows([&standalone, &cluster, &player], None);
        let (audio_hwnd, cluster_hwnd, player_hwnd) = (standalone.hwnd, cluster.hwnd, player.hwnd);
        for i in 0..60 {
            let changing = [(80 + i) as u8; 32 * 32 * 4];
            for window in [&mut player, &mut cluster, &mut standalone] {
                window
                    .present(&changing, 32, 32, -30000, -30000, 255)
                    .unwrap();
                assert!(above(audio_hwnd, cluster_hwnd));
                assert!(above(cluster_hwnd, player_hwnd));
            }
            assert_eq!(
                stack_topmost_windows([&standalone, &cluster, &player], None),
                0
            );
        }
        let mut menu =
            LayeredWindow::new("InterestingMouse.Rust.Test.WidgetOrder.Menu", false).unwrap();
        menu.present(&pixels, 32, 32, -30000, -30000, 255).unwrap();
        stack_topmost_windows([&standalone, &cluster, &player], Some(menu.hwnd));
        assert!(above(pointer.hwnd, menu.hwnd));
        assert!(above(menu.hwnd, standalone.hwnd));
        // Hide/show and pin changes may need one repair, never a repaint race.
        standalone.hide();
        player.set_topmost(false);
        player.set_topmost(true);
        standalone
            .present(&pixels, 32, 32, -30000, -30000, 255)
            .unwrap();
        stack_topmost_windows([&standalone, &cluster, &player], Some(menu.hwnd));
        assert!(above(menu.hwnd, standalone.hwnd));
        assert!(above(standalone.hwnd, cluster.hwnd));
        assert!(above(cluster.hwnd, player.hwnd));
        assert_eq!(
            stack_topmost_windows([&standalone, &cluster, &player], Some(menu.hwnd)),
            0
        );
        menu.hide();
        pointer.hide();
        stack_topmost_windows([&standalone, &cluster, &player], None);
        assert!(above(standalone.hwnd, cluster.hwnd));
        assert!(above(cluster.hwnd, player.hwnd));
        println!("old sibling inversion reproduced; 180 overlapping repaints kept fixed order; 60 stable frames needed zero z-order changes; menu/pointer and pin/show transitions passed");
    }
    #[test]
    #[ignore = "Explicit own-window z-order regression; no system cursor or input changes"]
    fn menus_stay_below_pointer_between_presenter_ticks() {
        #[link(name = "user32")]
        extern "system" {
            fn GetWindow(hwnd: Handle, command: u32) -> Handle;
        }
        fn above(upper: Handle, lower: Handle) -> bool {
            let mut next = unsafe { GetWindow(lower, 3) };
            for _ in 0..512 {
                if next == upper {
                    return true;
                }
                if next == 0 {
                    break;
                }
                next = unsafe { GetWindow(next, 3) };
            }
            false
        }
        fn is_topmost(window: Handle) -> bool {
            use windows::Win32::{
                Foundation::HWND,
                UI::WindowsAndMessaging::{GetWindowLongPtrW, GWL_EXSTYLE, WS_EX_TOPMOST},
            };
            unsafe {
                GetWindowLongPtrW(HWND(window as _), GWL_EXSTYLE) & WS_EX_TOPMOST.0 as isize != 0
            }
        }
        let mut pointer =
            LayeredWindow::new("InterestingMouse.Rust.Test.PointerOrder", true).unwrap();
        pointer.register_pointer_overlay();
        let mut menu = LayeredWindow::new("InterestingMouse.Rust.Test.MenuOrder", false).unwrap();
        let pixels = [255u8; 8 * 8 * 4];
        pointer.present(&pixels, 8, 8, -30000, -30000, 255).unwrap();
        menu.present(&pixels, 8, 8, -30000, -29980, 255).unwrap();
        assert!(
            above(pointer.hwnd, menu.hwnd),
            "first menu show covered the pointer: pointer={} topmost={} menu={} topmost={} anchor={} pointer_prev={} menu_prev={}",
            pointer.hwnd, is_topmost(pointer.hwnd), menu.hwnd, is_topmost(menu.hwnd), menu.topmost_anchor(),
            unsafe { GetWindow(pointer.hwnd,3) }, unsafe { GetWindow(menu.hwnd,3) }
        );
        // Reproduce the previous native operation before checking the fix.
        unsafe {
            SetWindowPos(menu.hwnd, -1, 0, 0, 0, 0, 1 | 2 | 0x10);
        }
        assert!(
            above(menu.hwnd, pointer.hwnd),
            "old HWND_TOPMOST operation must reproduce the race"
        );
        for _ in 0..3 {
            pointer.raise();
            assert!(above(pointer.hwnd, menu.hwnd));
            unsafe {
                SetWindowPos(menu.hwnd, -1, 0, 0, 0, 0, 1 | 2 | 0x10);
            }
        }
        menu.raise();
        assert!(above(pointer.hwnd, menu.hwnd));
        menu.set_topmost(false);
        menu.set_topmost(true);
        assert!(
            is_topmost(menu.hwnd),
            "re-pinning must retain topmost style"
        );
        assert!(above(pointer.hwnd, menu.hwnd));
        let mut child = LayeredWindow::new("InterestingMouse.Rust.Test.ChildOrder", false).unwrap();
        child.present(&pixels, 8, 8, -29980, -29980, 255).unwrap();
        assert!(
            above(pointer.hwnd, child.hwnd),
            "first submenu show covered the pointer"
        );
        // Every possible presenter interleave within the main/submenu UI batch.
        for phase in 0..3 {
            for _ in 0..20 {
                if phase == 0 {
                    pointer.raise();
                }
                menu.raise();
                assert!(above(pointer.hwnd, menu.hwnd));
                if phase == 1 {
                    pointer.raise();
                }
                child.raise();
                assert!(above(pointer.hwnd, child.hwnd));
                assert!(above(child.hwnd, menu.hwnd));
                if phase == 2 {
                    pointer.raise();
                }
            }
        }
        pointer.hide();
        menu.raise();
        assert!(
            is_topmost(menu.hwnd),
            "disabled pointer must not demote menus"
        );
        pointer.present(&pixels, 8, 8, -30000, -30000, 255).unwrap();
        menu.hide();
        menu.present(&pixels, 8, 8, -30000, -29980, 255).unwrap();
        assert!(above(pointer.hwnd, menu.hwnd));
        drop(pointer);
        assert_eq!(POINTER_OVERLAY.load(Ordering::Acquire), 0);
        menu.raise();
        assert!(is_topmost(menu.hwnd));
    }
    #[test]
    fn gdiplus_produces_premultiplied_pixels() {
        let mut c = Canvas::new(16, 16).unwrap();
        c.fill_rect(0.0, 0.0, 16.0, 16.0, 0x80ff0000);
        c.flush();
        assert_eq!(c.pixels[3], 128);
        assert!((127..=128).contains(&c.pixels[2]));
        assert_eq!(c.pixels[0], 0);
    }
}
