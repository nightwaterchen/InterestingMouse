use std::{
    fs,
    path::{Path, PathBuf},
};
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, PartialEq)]
#[serde(rename_all = "PascalCase")]
pub struct PlayerLaunch {
    #[serde(alias = "source")]
    pub source: String,
    #[serde(alias = "target")]
    pub target: String,
    #[serde(default, alias = "shellApp")]
    pub shell_app: bool,
}
impl PlayerLaunch {
    fn matches_player(&self) -> bool {
        let Some(player) = super::music_player(&self.source) else {
            return false;
        };
        if self.shell_app {
            self.source.eq_ignore_ascii_case(&self.target)
        } else {
            Path::new(&self.target).is_absolute()
                && super::music_player(&self.target) == Some(player)
        }
    }
    pub fn available(&self) -> bool {
        !self.source.trim().is_empty()
            && !self.target.trim().is_empty()
            && (self.shell_app
                || (Path::new(&self.target).is_absolute()
                    && self.target.to_ascii_lowercase().ends_with(".exe")
                    && Path::new(&self.target).is_file()))
    }
    pub fn is_running(&self) -> bool {
        processes().iter().any(|p| {
            if self.shell_app {
                p.app_id.eq_ignore_ascii_case(&self.target)
            } else {
                p.path.eq_ignore_ascii_case(&self.target)
            }
        })
    }
    pub fn start(&self) -> bool {
        if !self.available() {
            return false;
        }
        let target = if self.shell_app {
            format!("shell:AppsFolder\\{}", self.target)
        } else {
            self.target.clone()
        };
        let directory = (!self.shell_app)
            .then(|| Path::new(&self.target).parent())
            .flatten();
        crate::reveal::desktop_icons::shell_execute(&target, directory)
    }
}
pub struct PlayerResume {
    pub last: Option<PlayerLaunch>,
    path: PathBuf,
    observed: String,
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn legacy_resume_cache_accepts_only_allowed_player_and_matching_target() {
        let folder = std::env::temp_dir().join(format!(
            "interestingmouse-resume-filter-{}",
            std::process::id()
        ));
        fs::create_dir_all(&folder).unwrap();
        for (source, target, shell_app, allowed) in [
            ("chrome.exe", r"C:\Chrome\chrome.exe", false, false),
            ("QQ.exe", r"C:\QQ\QQ.exe", false, false),
            ("Spotify.exe", r"C:\Chrome\chrome.exe", false, false),
            ("Amazon.Music", "other.application", true, false),
            (
                "cloudmusic.exe",
                r"D:\CloudMusic\cloudmusic.exe",
                false,
                true,
            ),
            ("kugou", r"D:\KGMusic\KuGou.exe", false, true),
            (
                "AppleInc.AppleMusicWin_nzyj5cx40ttqa!App",
                "AppleInc.AppleMusicWin_nzyj5cx40ttqa!App",
                true,
                true,
            ),
        ] {
            let launch = PlayerLaunch {
                source: source.into(),
                target: target.into(),
                shell_app,
            };
            fs::write(
                folder.join("last-music-player.json"),
                serde_json::to_vec(&launch).unwrap(),
            )
            .unwrap();
            assert_eq!(
                PlayerResume::new(&folder).last.is_some(),
                allowed,
                "{source} -> {target}"
            );
        }
        fs::remove_dir_all(folder).unwrap();
    }
}
impl PlayerResume {
    pub fn new(data: &Path) -> Self {
        let path = data.join("last-music-player.json");
        let last = fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice::<PlayerLaunch>(super::strip_bom(&b)).ok())
            .filter(PlayerLaunch::matches_player);
        Self {
            last,
            path,
            observed: String::new(),
        }
    }
    pub fn available(&self) -> bool {
        self.last.as_ref().is_some_and(PlayerLaunch::available)
    }
    pub fn remember(&mut self, source: &str) {
        if source.is_empty() || self.observed == source {
            return;
        }
        self.observed = source.to_owned();
        let running = processes();
        let mut matches: Vec<_> = running
            .iter()
            .filter(|p| {
                !p.path.is_empty()
                    && (p.path.eq_ignore_ascii_case(source)
                        || Path::new(&p.path)
                            .file_name()
                            .is_some_and(|s| s.to_string_lossy().eq_ignore_ascii_case(source))
                        || Path::new(&p.path)
                            .file_stem()
                            .is_some_and(|s| s.to_string_lossy().eq_ignore_ascii_case(source)))
            })
            .map(|p| p.path.clone())
            .collect();
        // Custom Win32 AppUserModelIDs are window properties rather than package process IDs.
        if matches.is_empty() {
            for (pid, id) in window_app_ids() {
                if id.eq_ignore_ascii_case(source) {
                    if let Some(process) =
                        running.iter().find(|p| p.pid == pid && !p.path.is_empty())
                    {
                        matches.push(process.path.clone());
                    }
                }
            }
        }
        matches.sort();
        matches.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
        // The Store updates Apple Music into versioned WindowsApps directories.
        // Remember its registered application ID so relaunch survives an update.
        let apple_package = source.eq_ignore_ascii_case("AppleInc.AppleMusicWin_nzyj5cx40ttqa!App");
        let launch = if matches.len() == 1 && !apple_package {
            Some(PlayerLaunch {
                source: source.into(),
                target: matches.remove(0),
                shell_app: false,
            })
        } else if running
            .iter()
            .any(|p| !p.app_id.is_empty() && p.app_id.eq_ignore_ascii_case(source))
            || shell_entry_exists(source)
        {
            Some(PlayerLaunch {
                source: source.into(),
                target: source.into(),
                shell_app: true,
            })
        } else {
            None
        };
        if launch == self.last {
            return;
        }
        self.last = launch;
        if let Some(parent) = self.path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let temp = self.path.with_extension("json.tmp");
        if fs::write(&temp, serde_json::to_vec(&self.last).unwrap_or_default()).is_ok() {
            let _ = crate::platform::replace_file(&temp, &self.path);
        }
    }
}
struct Process {
    pid: u32,
    path: String,
    app_id: String,
}
fn processes() -> Vec<Process> {
    unsafe {
        let mut pids = vec![0u32; 16384];
        let mut needed = 0;
        let mut out = vec![];
        if K32EnumProcesses(pids.as_mut_ptr(), (pids.len() * 4) as u32, &mut needed) == 0 {
            return out;
        }
        pids.truncate((needed as usize / 4).min(pids.len()));
        for pid in pids {
            if pid == 0 {
                continue;
            }
            let handle = OpenProcess(0x1000, 0, pid);
            if handle == 0 {
                continue;
            }
            let mut path = vec![0u16; 32768];
            let mut len = path.len() as u32;
            let path = if QueryFullProcessImageNameW(handle, 0, path.as_mut_ptr(), &mut len) != 0 {
                String::from_utf16_lossy(&path[..len as usize])
            } else {
                String::new()
            };
            let mut id = vec![0u16; 1024];
            let mut length = id.len() as u32;
            let app_id = if GetApplicationUserModelId(handle, &mut length, id.as_mut_ptr()) == 0 {
                String::from_utf16_lossy(&id[..(length as usize).saturating_sub(1)])
            } else {
                String::new()
            };
            CloseHandle(handle);
            out.push(Process { pid, path, app_id });
        }
        out
    }
}
#[link(name = "kernel32")]
unsafe extern "system" {
    fn K32EnumProcesses(pids: *mut u32, size: u32, needed: *mut u32) -> i32;
    fn OpenProcess(access: u32, inherit: i32, id: u32) -> isize;
    fn CloseHandle(handle: isize) -> i32;
    fn QueryFullProcessImageNameW(handle: isize, flags: u32, name: *mut u16, size: *mut u32)
        -> i32;
    fn GetApplicationUserModelId(handle: isize, length: *mut u32, id: *mut u16) -> i32;
}
#[repr(C)]
struct PropertyKey {
    fmtid: windows::core::GUID,
    pid: u32,
}
#[repr(C)]
struct Variant {
    vt: u16,
    a: u16,
    b: u16,
    c: u16,
    value: [usize; 2],
}
#[link(name = "shell32")]
unsafe extern "system" {
    fn SHParseDisplayName(
        name: *const u16,
        context: *mut std::ffi::c_void,
        pidl: *mut *mut std::ffi::c_void,
        attrs: u32,
        outattrs: *mut u32,
    ) -> i32;
    fn SHGetPropertyStoreForWindow(
        window: isize,
        iid: *const windows::core::GUID,
        store: *mut *mut std::ffi::c_void,
    ) -> i32;
}
#[link(name = "ole32")]
unsafe extern "system" {
    fn CoTaskMemFree(ptr: *mut std::ffi::c_void);
    fn PropVariantClear(value: *mut Variant) -> i32;
}
#[link(name = "user32")]
unsafe extern "system" {
    fn EnumWindows(
        callback: Option<unsafe extern "system" fn(isize, isize) -> i32>,
        param: isize,
    ) -> i32;
    fn GetWindowThreadProcessId(window: isize, pid: *mut u32) -> u32;
}
fn shell_entry_exists(source: &str) -> bool {
    let text: Vec<u16> = format!("shell:AppsFolder\\{source}\0")
        .encode_utf16()
        .collect();
    unsafe {
        let mut pidl = std::ptr::null_mut();
        let mut attrs = 0;
        let hr = SHParseDisplayName(
            text.as_ptr(),
            std::ptr::null_mut(),
            &mut pidl,
            0,
            &mut attrs,
        );
        let found = hr >= 0 && !pidl.is_null();
        if !pidl.is_null() {
            CoTaskMemFree(pidl);
        }
        found
    }
}
fn window_app_ids() -> Vec<(u32, String)> {
    let mut result = vec![];
    unsafe {
        EnumWindows(
            Some(window_id),
            (&mut result as *mut Vec<(u32, String)>) as isize,
        );
    }
    result
}
unsafe extern "system" fn window_id(window: isize, param: isize) -> i32 {
    unsafe {
        let mut store = std::ptr::null_mut();
        let iid = windows::core::GUID::from_u128(0x886d8eeb_8cf2_4446_8d02_cdba1dbdcf99);
        if SHGetPropertyStoreForWindow(window, &iid, &mut store) < 0 || store.is_null() {
            return 1;
        }
        let vtable = *(store as *const *const usize);
        let get_value: unsafe extern "system" fn(
            *mut std::ffi::c_void,
            *const PropertyKey,
            *mut Variant,
        ) -> i32 = std::mem::transmute(*vtable.add(5));
        let release: unsafe extern "system" fn(*mut std::ffi::c_void) -> u32 =
            std::mem::transmute(*vtable.add(2));
        let key = PropertyKey {
            fmtid: windows::core::GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3),
            pid: 5,
        };
        let mut variant = Variant {
            vt: 0,
            a: 0,
            b: 0,
            c: 0,
            value: [0; 2],
        };
        if get_value(store, &key, &mut variant) >= 0 && variant.vt == 31 && variant.value[0] != 0 {
            let ptr = variant.value[0] as *const u16;
            let mut len = 0;
            while len < 32768 && *ptr.add(len) != 0 {
                len += 1
            }
            if len > 0 {
                let mut pid = 0;
                GetWindowThreadProcessId(window, &mut pid);
                (*(param as *mut Vec<(u32, String)>)).push((
                    pid,
                    String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len)),
                ));
            }
        }
        PropVariantClear(&mut variant);
        release(store);
        1
    }
}
