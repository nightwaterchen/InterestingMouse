//! UIA scroll providers stay on an MTA worker, with the original 200 ms timeouts.
use super::{
    native::{self, Handle},
    Point, Rect,
};
use std::{
    ffi::c_void,
    mem::transmute,
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver, Sender},
        Arc, Mutex,
    },
    thread,
};
use windows::core::GUID;
#[repr(C)]
struct Variant {
    kind: u16,
    reserved: [u16; 3],
    value: isize,
    extra: isize,
}
#[link(name = "ole32")]
unsafe extern "system" {
    fn CoInitializeEx(reserved: *const c_void, flags: u32) -> i32;
    fn CoUninitialize();
    fn CoCreateInstance(
        class: *const GUID,
        outer: *const c_void,
        context: u32,
        iid: *const GUID,
        result: *mut *mut c_void,
    ) -> i32;
}
struct Com(*mut c_void);
impl Com {
    fn empty() -> Self {
        Self(std::ptr::null_mut())
    }
    fn out(&mut self) -> *mut *mut c_void {
        &mut self.0
    }
    unsafe fn slot(&self, index: usize) -> *const c_void {
        unsafe { *(*(self.0 as *const *const *const c_void)).add(index) }
    }
    fn valid(&self) -> bool {
        !self.0.is_null()
    }
}
impl Drop for Com {
    fn drop(&mut self) {
        if self.valid() {
            unsafe {
                let release: unsafe extern "system" fn(*mut c_void) -> u32 =
                    transmute(self.slot(2));
                release(self.0);
            }
        }
    }
}
fn check(hr: i32) -> Result<(), ()> {
    if hr < 0 {
        Err(())
    } else {
        Ok(())
    }
}
#[derive(Clone, Copy)]
struct Area {
    bounds: Rect,
    bar: bool,
}
#[derive(Clone)]
struct Request {
    root: Handle,
    pid: u32,
    bounds: Rect,
    child: Handle,
    wps: bool,
    point: Point,
    detents: i32,
    generation: u64,
}
struct Response {
    request: Request,
    resolved: Option<bool>,
}
pub struct UiaScroller {
    pending: Arc<Mutex<Option<Request>>>,
    tx: Sender<()>,
    rx: Receiver<Response>,
    generation: Arc<AtomicU64>,
}
impl UiaScroller {
    pub fn new() -> Result<Self, String> {
        let (tx, commands) = mpsc::channel();
        let (response, rx) = mpsc::channel();
        let pending: Arc<Mutex<Option<Request>>> = Arc::new(Mutex::new(None));
        let requests = pending.clone();
        let generation = Arc::new(AtomicU64::new(0));
        let token = generation.clone();
        thread::Builder::new()
            .name("Rust reveal UIA scroll".into())
            .spawn(move || {
                while commands.recv().is_ok() {
                    let request = requests.lock().ok().and_then(|mut p| p.take());
                    let Some(request) = request else { continue };
                    if token.load(Ordering::Acquire) != request.generation {
                        continue;
                    }
                    let resolved = read_and_scroll(&request, &token).ok();
                    if response.send(Response { request, resolved }).is_err() {
                        break;
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            pending,
            tx,
            rx,
            generation,
        })
    }
    pub fn request(
        &self,
        root: Handle,
        pid: u32,
        bounds: Rect,
        child: Handle,
        wps: bool,
        point: Point,
        detents: i32,
    ) {
        let generation = self.generation.load(Ordering::Acquire);
        if let Ok(mut p) = self.pending.lock() {
            if let Some(previous) = p
                .as_mut()
                .filter(|p| p.root == root && p.point == point && p.generation == generation)
            {
                previous.detents = previous.detents.saturating_add(detents);
                return;
            }
            let wake = p.is_none();
            *p = Some(Request {
                root,
                pid,
                bounds,
                child,
                wps,
                point,
                detents,
                generation,
            });
            if wake {
                let _ = self.tx.send(());
            }
        }
    }
    pub fn take_resizes(&self) -> Vec<i32> {
        let generation = self.generation.load(Ordering::Acquire);
        let mut values = Vec::new();
        while let Ok(r) = self.rx.try_recv() {
            if r.resolved == Some(false)
                && r.request.generation == generation
                && native::process_id(r.request.root) == r.request.pid
                && native::bounds(r.request.root) == Some(r.request.bounds)
            {
                values.push(r.request.detents);
            }
        }
        values
    }
    pub fn cancel(&self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
        if let Ok(mut p) = self.pending.lock() {
            *p = None;
        }
    }
}
impl Drop for UiaScroller {
    fn drop(&mut self) {
        self.cancel();
    }
}
fn read_and_scroll(request: &Request, generation: &AtomicU64) -> Result<bool, ()> {
    unsafe {
        if CoInitializeEx(std::ptr::null(), 0) < 0 {
            return Err(());
        }
        struct Apartment;
        impl Drop for Apartment {
            fn drop(&mut self) {
                unsafe {
                    CoUninitialize();
                }
            }
        }
        let _apartment = Apartment;
        let mut automation = Com::empty();
        check(CoCreateInstance(
            &GUID::from_u128(0xe22ad333_b25f_460c_83d0_0581107395c9),
            std::ptr::null(),
            1,
            &GUID::from_u128(0x34723aff_0c9d_49d0_9896_7ab52df8cd8a),
            automation.out(),
        ))?;
        let timeout: unsafe extern "system" fn(*mut c_void, u32) -> i32 =
            transmute(automation.slot(61));
        check(timeout(automation.0, 200))?;
        let timeout: unsafe extern "system" fn(*mut c_void, u32) -> i32 =
            transmute(automation.slot(63));
        check(timeout(automation.0, 200))?;
        let mut root = Com::empty();
        let element_from_handle: unsafe extern "system" fn(
            *mut c_void,
            Handle,
            *mut *mut c_void,
        ) -> i32 = transmute(automation.slot(6));
        check(element_from_handle(automation.0, request.root, root.out()))?;
        let mut scroll_condition = Com::empty();
        let property: unsafe extern "system" fn(
            *mut c_void,
            i32,
            Variant,
            *mut *mut c_void,
        ) -> i32 = transmute(automation.slot(23));
        check(property(
            automation.0,
            30058,
            Variant {
                kind: 11,
                reserved: [0; 3],
                value: -1,
                extra: 0,
            },
            scroll_condition.out(),
        ))?;
        let mut bar_condition = Com::empty();
        check(property(
            automation.0,
            30003,
            Variant {
                kind: 3,
                reserved: [0; 3],
                value: 50014,
                extra: 0,
            },
            bar_condition.out(),
        ))?;
        let mut condition = Com::empty();
        let or_condition: unsafe extern "system" fn(
            *mut c_void,
            *mut c_void,
            *mut c_void,
            *mut *mut c_void,
        ) -> i32 = transmute(automation.slot(28));
        check(or_condition(
            automation.0,
            scroll_condition.0,
            bar_condition.0,
            condition.out(),
        ))?;
        let mut elements = Com::empty();
        let find: unsafe extern "system" fn(
            *mut c_void,
            i32,
            *mut c_void,
            *mut *mut c_void,
        ) -> i32 = transmute(root.slot(6));
        check(find(root.0, 5, condition.0, elements.out()))?;
        let mut count = 0;
        let length: unsafe extern "system" fn(*mut c_void, *mut i32) -> i32 =
            transmute(elements.slot(3));
        check(length(elements.0, &mut count))?;
        let mut selected = Com::empty();
        let mut selected_area = None;
        let mut smallest = i64::MAX;
        let get: unsafe extern "system" fn(*mut c_void, i32, *mut *mut c_void) -> i32 =
            transmute(elements.slot(4));
        for i in 0..count {
            let mut element = Com::empty();
            check(get(elements.0, i, element.out()))?;
            let mut bounds = Rect::default();
            let rect: unsafe extern "system" fn(*mut c_void, *mut Rect) -> i32 =
                transmute(element.slot(43));
            check(rect(element.0, &mut bounds))?;
            let mut kind = 0;
            let control: unsafe extern "system" fn(*mut c_void, *mut i32) -> i32 =
                transmute(element.slot(21));
            check(control(element.0, &mut kind))?;
            let area = if kind == 50014 {
                scrollbar_owner(&automation, &element, bounds)?
            } else if !bounds.is_empty() {
                Some(Area { bounds, bar: false })
            } else {
                None
            };
            if let Some(area) = area {
                let size = area.bounds.width() as i64 * area.bounds.height() as i64;
                if area.bounds.contains(request.point)
                    && (if area.bar {
                        size < smallest
                    } else {
                        size <= smallest
                    })
                {
                    selected = element;
                    selected_area = Some(area);
                    smallest = size;
                }
            }
        }
        let Some(area) = selected_area else {
            return Ok(false);
        };
        if generation.load(Ordering::Acquire) != request.generation
            || native::process_id(request.root) != request.pid
            || native::bounds(request.root) != Some(request.bounds)
        {
            return Ok(true);
        }
        if request.wps && area.bar {
            native::post(
                request.child,
                0x20a,
                ((request.detents.wrapping_mul(120) as u16 as u32) << 16) as usize,
                native::pack(request.point),
            );
            return Ok(true);
        }
        let lines = wheel_lines();
        if lines == 0 || request.detents == 0 {
            return Ok(true);
        }
        let pattern = pattern(&selected, if area.bar { 10003 } else { 10004 })?;
        if area.bar {
            let read = |slot: usize| -> Result<f64, ()> {
                let call: unsafe extern "system" fn(*mut c_void, *mut f64) -> i32 =
                    transmute(pattern.slot(slot));
                let mut result = 0.0;
                check(call(pattern.0, &mut result))?;
                Ok(result)
            };
            let value = read(4)?;
            let maximum = read(6)?;
            let minimum = read(7)?;
            let step = read(if lines < 0 { 8 } else { 9 })?;
            if step > 0.0 && generation.load(Ordering::Acquire) == request.generation {
                let next = (value
                    - request.detents as f64 * step * if lines < 0 { 1.0 } else { lines as f64 })
                .clamp(minimum, maximum);
                let set: unsafe extern "system" fn(*mut c_void, f64) -> i32 =
                    transmute(pattern.slot(3));
                check(set(pattern.0, next))?;
            }
        } else {
            let amount = if request.detents > 0 {
                if lines < 0 {
                    0
                } else {
                    1
                }
            } else if lines < 0 {
                3
            } else {
                4
            };
            let count = request.detents.unsigned_abs().saturating_mul(if lines < 0 {
                1
            } else {
                lines as u32
            });
            let scroll: unsafe extern "system" fn(*mut c_void, i32, i32) -> i32 =
                transmute(pattern.slot(3));
            for _ in 0..count {
                if generation.load(Ordering::Acquire) != request.generation {
                    break;
                }
                check(scroll(pattern.0, 2, amount))?;
            }
        }
        Ok(true)
    }
}
unsafe fn pattern(element: &Com, id: i32) -> Result<Com, ()> {
    unsafe {
        let mut p = Com::empty();
        let get: unsafe extern "system" fn(*mut c_void, i32, *mut *mut c_void) -> i32 =
            transmute(element.slot(16));
        check(get(element.0, id, p.out()))?;
        if p.valid() {
            Ok(p)
        } else {
            Err(())
        }
    }
}
unsafe fn scrollbar_owner(automation: &Com, bar: &Com, bounds: Rect) -> Result<Option<Area>, ()> {
    unsafe {
        let width = bounds.width();
        if width <= 0 || bounds.height() <= width {
            return Ok(None);
        }
        let mut enabled = 0;
        let get: unsafe extern "system" fn(*mut c_void, *mut i32) -> i32 = transmute(bar.slot(28));
        check(get(bar.0, &mut enabled))?;
        if enabled == 0 {
            return Ok(None);
        }
        let Ok(range) = pattern(bar, 10003) else {
            return Ok(None);
        };
        let read = |slot: usize| -> Result<f64, ()> {
            let call: unsafe extern "system" fn(*mut c_void, *mut f64) -> i32 =
                transmute(range.slot(slot));
            let mut value = 0.0;
            check(call(range.0, &mut value))?;
            Ok(value)
        };
        if read(6)? <= read(7)? {
            return Ok(None);
        }
        let mut walker = Com::empty();
        let walk: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> i32 =
            transmute(automation.slot(14));
        check(walk(automation.0, walker.out()))?;
        let parent: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut *mut c_void) -> i32 =
            transmute(walker.slot(3));
        let mut current = bar.0;
        let mut owners = Vec::new();
        for _ in 0..4 {
            let mut owner = Com::empty();
            check(parent(walker.0, current, owner.out()))?;
            if !owner.valid() {
                return Ok(None);
            }
            let mut r = Rect::default();
            let rect: unsafe extern "system" fn(*mut c_void, *mut Rect) -> i32 =
                transmute(owner.slot(43));
            check(rect(owner.0, &mut r))?;
            if r.width() > width && r.height() > 0 {
                return Ok(Some(Area {
                    bounds: r,
                    bar: true,
                }));
            }
            current = owner.0;
            owners.push(owner);
        }
        Ok(None)
    }
}
fn wheel_lines() -> i32 {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn SystemParametersInfoW(action: u32, param: u32, value: *mut c_void, flags: u32) -> i32;
    }
    let mut lines = 3u32;
    unsafe { SystemParametersInfoW(0x68, 0, &mut lines as *mut _ as _, 0) };
    lines as i32
}
