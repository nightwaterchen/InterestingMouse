use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
static HIGH: AtomicBool = AtomicBool::new(false);
static BACKGROUND: AtomicU32 = AtomicU32::new(0xfffbf9f4);
static TEXT: AtomicU32 = AtomicU32::new(0xff1e1e1e);
static MUTED: AtomicU32 = AtomicU32::new(0xff56564f);
static HIGHLIGHT: AtomicU32 = AtomicU32::new(0xffffe15c);
static PICKED: AtomicU32 = AtomicU32::new(0xff1e1e1e);
#[repr(C)]
struct HighContrast {
    size: u32,
    flags: u32,
    scheme: *mut u16,
}
#[link(name = "user32")]
extern "system" {
    fn SystemParametersInfoW(
        action: u32,
        param: u32,
        data: *mut std::ffi::c_void,
        flags: u32,
    ) -> i32;
    fn GetSysColor(index: i32) -> u32;
}
fn system(index: i32) -> u32 {
    let c = unsafe { GetSysColor(index) };
    0xff000000 | ((c & 255) << 16) | (c & 0xff00) | ((c >> 16) & 255)
}
pub(super) fn refresh() -> bool {
    let mut hc = HighContrast {
        size: std::mem::size_of::<HighContrast>() as u32,
        flags: 0,
        scheme: std::ptr::null_mut(),
    };
    unsafe {
        SystemParametersInfoW(0x42, hc.size, (&mut hc as *mut HighContrast).cast(), 0);
    }
    let high = hc.flags & 1 != 0;
    let mut changed = HIGH.swap(high, Ordering::Relaxed) != high;
    for (cell, value) in [
        (&BACKGROUND, if high { system(4) } else { 0xfffbf9f4 }),
        (&TEXT, if high { system(7) } else { 0xff1e1e1e }),
        (&MUTED, if high { system(17) } else { 0xff56564f }),
        (&HIGHLIGHT, if high { system(13) } else { 0xffffe15c }),
        (&PICKED, if high { system(14) } else { 0xff1e1e1e }),
    ] {
        changed |= cell.swap(value, Ordering::Relaxed) != value;
    }
    changed
}
pub(super) fn high() -> bool {
    HIGH.load(Ordering::Relaxed)
}
pub(super) fn background() -> u32 {
    BACKGROUND.load(Ordering::Relaxed)
}
pub(super) fn ink() -> u32 {
    TEXT.load(Ordering::Relaxed)
}
pub(super) fn muted() -> u32 {
    MUTED.load(Ordering::Relaxed)
}
pub(super) fn highlight() -> u32 {
    HIGHLIGHT.load(Ordering::Relaxed)
}
pub(super) fn picked() -> u32 {
    PICKED.load(Ordering::Relaxed)
}
