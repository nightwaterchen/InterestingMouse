//! Read-only NetEase zero-timeline fallback. Unique PE instruction and writable-data bounds are verified.
use std::{
    collections::HashSet,
    ffi::c_void,
    path::Path,
    time::{Duration, Instant},
};
type Handle = isize;
#[repr(C)]
struct ModuleInfo {
    base: *mut c_void,
    size: u32,
    entry: *mut c_void,
}
#[link(name = "kernel32")]
unsafe extern "system" {
    fn K32EnumProcesses(pids: *mut u32, size: u32, needed: *mut u32) -> i32;
    fn OpenProcess(access: u32, inherit: i32, id: u32) -> Handle;
    fn CloseHandle(handle: Handle) -> i32;
    fn QueryFullProcessImageNameW(
        handle: Handle,
        flags: u32,
        name: *mut u16,
        size: *mut u32,
    ) -> i32;
    fn K32EnumProcessModulesEx(
        process: Handle,
        modules: *mut Handle,
        size: u32,
        needed: *mut u32,
        filter: u32,
    ) -> i32;
    fn K32GetModuleFileNameExW(process: Handle, module: Handle, name: *mut u16, size: u32) -> u32;
    fn K32GetModuleInformation(
        process: Handle,
        module: Handle,
        info: *mut ModuleInfo,
        size: u32,
    ) -> i32;
    fn ReadProcessMemory(
        process: Handle,
        address: *const c_void,
        buffer: *mut c_void,
        size: usize,
        read: *mut usize,
    ) -> i32;
    fn GetExitCodeProcess(process: Handle, code: *mut u32) -> i32;
    fn GetProcessTimes(
        process: Handle,
        created: *mut u64,
        exited: *mut u64,
        kernel: *mut u64,
        user: *mut u64,
    ) -> i32;
}
#[link(name = "user32")]
unsafe extern "system" {
    fn EnumWindows(
        callback: Option<unsafe extern "system" fn(Handle, isize) -> i32>,
        param: isize,
    ) -> i32;
    fn IsWindowVisible(window: Handle) -> i32;
    fn GetWindowThreadProcessId(window: Handle, pid: *mut u32) -> u32;
}
struct WindowSearch {
    pid: u32,
    found: bool,
}
unsafe extern "system" fn has_window(window: Handle, param: isize) -> i32 {
    unsafe {
        let search = &mut *(param as *mut WindowSearch);
        let mut pid = 0;
        GetWindowThreadProcessId(window, &mut pid);
        if pid == search.pid && IsWindowVisible(window) != 0 {
            search.found = true;
            return 0;
        }
        1
    }
}
#[derive(Debug, PartialEq)]
pub struct Location {
    pub instruction_rva: usize,
    pub position_rva: usize,
    pub instruction: [u8; 16],
}
fn u16_at(b: &[u8], p: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(p..p + 2)?.try_into().ok()?))
}
fn u32_at(b: &[u8], p: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(p..p + 4)?.try_into().ok()?))
}
/// Accept only AMD64 images and one exact MOVSD pair, with its target wholly inside non-executable writable data.
pub fn locate(image: &[u8], loaded_size: u32) -> Option<Location> {
    if image.get(..2)? != b"MZ" {
        return None;
    }
    let pe = u32_at(image, 0x3c)? as usize;
    if image.get(pe..pe + 4)? != b"PE\0\0" || u16_at(image, pe + 4)? != 0x8664 {
        return None;
    }
    let count = u16_at(image, pe + 6)? as usize;
    let optional = pe + 24;
    let opt_size = u16_at(image, pe + 20)? as usize;
    if u16_at(image, optional)? != 0x20b || u32_at(image, optional + 56)? != loaded_size {
        return None;
    }
    let table = optional + opt_size;
    let mut sections = vec![];
    for index in 0..count {
        let p = table + index * 40;
        sections.push((
            u32_at(image, p + 12)? as usize,
            u32_at(image, p + 8)? as usize,
            u32_at(image, p + 20)? as usize,
            u32_at(image, p + 16)? as usize,
            u32_at(image, p + 36)?,
        ));
    }
    let mut result = None;
    for &(rva, _, raw, size, flags) in &sections {
        if flags & 0x20000000 == 0 {
            continue;
        }
        let end = raw.checked_add(size)?;
        if end > image.len() {
            return None;
        }
        if size < 16 {
            continue;
        }
        for at in raw..=end - 16 {
            let b = &image[at..at + 16];
            if b[..4] != [0xf2, 0x0f, 0x11, 0x3d] || b[8..12] != [0xf2, 0x0f, 0x11, 0x35] {
                continue;
            }
            if result.is_some() {
                return None;
            }
            let instruction = rva.checked_add(at - raw)?;
            let displacement = i32::from_le_bytes(b[4..8].try_into().ok()?) as i64;
            let target = instruction as i64 + 8 + displacement;
            if target < 0 || target + 8 > loaded_size as i64 {
                return None;
            }
            let target = target as usize;
            if !sections.iter().any(|&(rva, size, _, _, flags)| {
                flags & 0x80000000 != 0
                    && flags & 0x20000000 == 0
                    && target >= rva
                    && target + 8 <= rva + size
            }) {
                return None;
            }
            result = Some(Location {
                instruction_rva: instruction,
                position_rva: target,
                instruction: b.try_into().ok()?,
            });
        }
    }
    result
}
pub struct NativePosition {
    process: Handle,
    address: usize,
    attempted: HashSet<(u32, u64)>,
    next: Instant,
}
impl Default for NativePosition {
    fn default() -> Self {
        Self {
            process: 0,
            address: 0,
            attempted: HashSet::new(),
            next: Instant::now(),
        }
    }
}
impl Drop for NativePosition {
    fn drop(&mut self) {
        self.close()
    }
}
impl NativePosition {
    fn close(&mut self) {
        if !(self.process == 0) {
            unsafe {
                CloseHandle(self.process);
            }
        }
        self.process = 0;
        self.address = 0;
    }
    pub fn read(&mut self, duration: f64) -> Option<f64> {
        unsafe {
            if !duration.is_finite() || duration <= 0.0 {
                return None;
            }
            if !(self.process == 0) {
                let mut code = 0;
                if GetExitCodeProcess(self.process, &mut code) == 0 || code != 259 {
                    self.close();
                }
            }
            if (self.process == 0) && !self.connect() {
                return None;
            }
            let mut value = 0f64;
            let mut read = 0;
            if ReadProcessMemory(
                self.process,
                self.address as *const c_void,
                (&mut value as *mut f64).cast(),
                8,
                &mut read,
            ) == 0
                || read != 8
            {
                self.close();
                return None;
            }
            (value.is_finite() && value >= 0.0 && value <= duration).then_some(value)
        }
    }
    unsafe fn connect(&mut self) -> bool {
        unsafe {
            if Instant::now() < self.next {
                return false;
            }
            self.next = Instant::now() + Duration::from_secs(5);
            let mut pids = vec![0u32; 16384];
            let mut needed = 0;
            if K32EnumProcesses(pids.as_mut_ptr(), (pids.len() * 4) as u32, &mut needed) == 0 {
                return false;
            }
            pids.truncate((needed as usize / 4).min(pids.len()));
            for pid in pids {
                let handle = OpenProcess(0x410, 0, pid);
                if handle == 0 {
                    continue;
                }
                let keep = self.try_process(handle, pid);
                if keep {
                    return true;
                }
                CloseHandle(handle);
            }
            false
        }
    }
    unsafe fn try_process(&mut self, handle: Handle, pid: u32) -> bool {
        unsafe {
            let mut path = vec![0u16; 32768];
            let mut length = path.len() as u32;
            if QueryFullProcessImageNameW(handle, 0, path.as_mut_ptr(), &mut length) == 0 {
                return false;
            }
            let path = String::from_utf16_lossy(&path[..length as usize]);
            if !Path::new(&path)
                .file_name()
                .is_some_and(|s| s.to_string_lossy().eq_ignore_ascii_case("cloudmusic.exe"))
            {
                return false;
            }
            // The tray can hide every window while the main player keeps playing.
            let main = crate::platform::FindWindowW(
                crate::platform::wide("OrpheusBrowserHost").as_ptr(),
                std::ptr::null(),
            );
            if main != 0 {
                let mut owner = 0;
                GetWindowThreadProcessId(main, &mut owner);
                if owner != pid {
                    return false;
                }
            } else {
                let mut search = WindowSearch { pid, found: false };
                EnumWindows(
                    Some(has_window),
                    (&mut search as *mut WindowSearch) as isize,
                );
                if !search.found {
                    return false;
                }
            }
            let (mut created, mut exited, mut kernel, mut user) = (0, 0, 0, 0);
            if GetProcessTimes(handle, &mut created, &mut exited, &mut kernel, &mut user) == 0
                || !self.attempted.insert((pid, created))
            {
                return false;
            }
            let Some(parent) = Path::new(&path).parent() else {
                return false;
            };
            let expected = parent.join("cloudmusic.dll");
            let Ok(meta) = std::fs::metadata(&expected) else {
                return false;
            };
            if meta.len() > 64 * 1024 * 1024 {
                return false;
            }
            let Ok(image) = std::fs::read(&expected) else {
                return false;
            };
            let mut modules = vec![0isize; 4096];
            let mut needed = 0;
            if K32EnumProcessModulesEx(
                handle,
                modules.as_mut_ptr(),
                (modules.len() * std::mem::size_of::<Handle>()) as u32,
                &mut needed,
                3,
            ) == 0
            {
                return false;
            }
            modules.truncate((needed as usize / std::mem::size_of::<Handle>()).min(modules.len()));
            for module in modules {
                let mut name = vec![0u16; 32768];
                let n =
                    K32GetModuleFileNameExW(handle, module, name.as_mut_ptr(), name.len() as u32);
                if n == 0
                    || !String::from_utf16_lossy(&name[..n as usize])
                        .eq_ignore_ascii_case(&expected.to_string_lossy())
                {
                    continue;
                }
                let mut info = ModuleInfo {
                    base: std::ptr::null_mut(),
                    size: 0,
                    entry: std::ptr::null_mut(),
                };
                if K32GetModuleInformation(
                    handle,
                    module,
                    &mut info,
                    std::mem::size_of::<ModuleInfo>() as u32,
                ) == 0
                {
                    return false;
                }
                let Some(location) = locate(&image, info.size) else {
                    return false;
                };
                let mut loaded = [0u8; 16];
                let mut read = 0;
                if ReadProcessMemory(
                    handle,
                    (info.base as usize + location.instruction_rva) as *const c_void,
                    loaded.as_mut_ptr().cast(),
                    16,
                    &mut read,
                ) == 0
                    || read != 16
                    || loaded != location.instruction
                {
                    return false;
                }
                self.process = handle;
                self.address = info.base as usize + location.position_rva;
                return true;
            }
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn pe() -> Vec<u8> {
        let mut p = vec![0; 1024];
        p[..2].copy_from_slice(b"MZ");
        p[0x3c..0x40].copy_from_slice(&128u32.to_le_bytes());
        p[128..132].copy_from_slice(b"PE\0\0");
        p[132..134].copy_from_slice(&0x8664u16.to_le_bytes());
        p[134..136].copy_from_slice(&2u16.to_le_bytes());
        p[148..150].copy_from_slice(&240u16.to_le_bytes());
        p[152..154].copy_from_slice(&0x20bu16.to_le_bytes());
        p[208..212].copy_from_slice(&12288u32.to_le_bytes());
        for (at, rva, raw, flags) in [
            (392, 4096u32, 512u32, 0x60000020u32),
            (432, 8192, 640, 0xc0000040),
        ] {
            p[at + 8..at + 12].copy_from_slice(&128u32.to_le_bytes());
            p[at + 12..at + 16].copy_from_slice(&rva.to_le_bytes());
            p[at + 16..at + 20].copy_from_slice(&128u32.to_le_bytes());
            p[at + 20..at + 24].copy_from_slice(&raw.to_le_bytes());
            p[at + 36..at + 40].copy_from_slice(&flags.to_le_bytes());
        }
        p[512..516].copy_from_slice(&[0xf2, 0x0f, 0x11, 0x3d]);
        p[516..520].copy_from_slice(&4088i32.to_le_bytes());
        p[520..524].copy_from_slice(&[0xf2, 0x0f, 0x11, 0x35]);
        p
    }
    #[test]
    fn native_progress_accepts_unique_amd64_writable_target_only() {
        let mut p = pe();
        let found = locate(&p, 12288).unwrap();
        assert_eq!((found.instruction_rva, found.position_rva), (4096, 8192));
        p[468..472].copy_from_slice(&0xe0000040u32.to_le_bytes());
        assert!(locate(&p, 12288).is_none());
        let mut p = pe();
        let instruction = p[512..528].to_vec();
        p[544..560].copy_from_slice(&instruction);
        assert!(locate(&p, 12288).is_none());
        assert!(locate(&pe()[..500], 12288).is_none());
    }
}
