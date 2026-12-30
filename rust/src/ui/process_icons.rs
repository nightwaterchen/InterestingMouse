use super::*;
use std::{
    collections::HashSet,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use windows::{
    core::PCWSTR,
    Win32::{
        System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED},
        UI::{
            Shell::{SHGetFileInfoW, SHFILEINFOW, SHGFI_ICON},
            WindowsAndMessaging::{DestroyIcon, LoadIconW, IDI_APPLICATION},
        },
    },
};

type IconJobResult = (String, Option<(u32, u32, Vec<u8>)>);

pub(super) struct Icons {
    paths: HashMap<String, crate::frontend::Image>,
    names: HashMap<String, String>,
    pending: HashSet<String>,
    failed: HashSet<String>,
    worker: Option<(mpsc::Sender<String>, mpsc::Receiver<IconJobResult>)>,
    last_refresh: Option<Instant>,
    generic: crate::frontend::Image,
}
impl Icons {
    pub fn new() -> Result<Self, String> {
        let icon = unsafe { LoadIconW(None, IDI_APPLICATION) }.map_err(|e| e.to_string())?;
        Ok(Self {
            paths: HashMap::new(),
            names: HashMap::new(),
            pending: HashSet::new(),
            failed: HashSet::new(),
            worker: None,
            last_refresh: None,
            generic: crate::frontend::image(&Canvas::from_icon(icon.0 as isize)?),
        })
    }
    pub fn poll(&mut self) -> bool {
        let mut results = Vec::new();
        if let Some((_, rx)) = &self.worker {
            while let Ok(item) = rx.try_recv() {
                results.push(item);
            }
        }
        let mut updated = false;
        for (path, decoded) in results {
            self.pending.remove(&path);
            match decoded.and_then(|(w, h, px)| {
                crate::frontend::Image::from_bgra_premultiplied(w, h, px).ok()
            }) {
                Some(image) => {
                    self.paths.insert(path, image);
                    updated = true;
                }
                None => {
                    self.failed.insert(path);
                }
            }
        }
        updated
    }
    fn ensure_worker(&mut self) -> Option<&mpsc::Sender<String>> {
        if self.worker.is_none() {
            let (tx, rx) = mpsc::channel::<String>();
            let (res_tx, res_rx) = mpsc::channel::<IconJobResult>();
            if thread::Builder::new()
                .name("InterestingMouse process icon extractor".into())
                .spawn(move || {
                    struct StaGuard(bool);
                    impl Drop for StaGuard {
                        fn drop(&mut self) {
                            if self.0 {
                                unsafe { CoUninitialize() };
                            }
                        }
                    }
                    let _sta = StaGuard(unsafe {
                        CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok()
                    });
                    while let Ok(path) = rx.recv() {
                        let decoded = unsafe {
                            let mut info = SHFILEINFOW::default();
                            if SHGetFileInfoW(
                                PCWSTR(platform::wide(&path).as_ptr()),
                                windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES(0),
                                Some(&mut info),
                                std::mem::size_of::<SHFILEINFOW>() as u32,
                                SHGFI_ICON,
                            ) != 0
                                && !info.hIcon.is_invalid()
                            {
                                let picture = Canvas::from_icon(info.hIcon.0 as isize);
                                DestroyIcon(info.hIcon).ok();
                                picture.ok().map(|c| {
                                    let w = c.width;
                                    let h = c.height;
                                    (w, h, c.into_pixels())
                                })
                            } else {
                                None
                            }
                        };
                        if res_tx.send((path, decoded)).is_err() {
                            break;
                        }
                        crate::platform::scheduling::Target::Ui.notify();
                    }
                })
                .is_ok()
            {
                self.worker = Some((tx, res_rx));
            }
        }
        self.worker.as_ref().map(|(tx, _)| tx)
    }
    pub fn refresh(&mut self) {
        self.poll();
        let now = Instant::now();
        if self
            .last_refresh
            .is_some_and(|t| now.duration_since(t) < Duration::from_millis(1200))
        {
            return;
        }
        self.last_refresh = Some(now);
        let apps = crate::native::running_applications();
        if self.paths.len() > 128 {
            let active: HashSet<&str> = apps.iter().map(|(_, p)| p.as_str()).collect();
            self.paths.retain(|p, _| active.contains(p.as_str()));
            self.failed.retain(|p| active.contains(p.as_str()));
            self.names
                .retain(|_, p| self.paths.contains_key(p.as_str()) || self.pending.contains(p));
        }
        for (_, path) in apps {
            self.remember_path(&path);
        }
    }
    pub fn remember_path(&mut self, path: &str) {
        let key = crate::reveal::normalize_executable_path(path);
        if key.is_empty() {
            return;
        }
        self.names.insert(key, path.to_owned());
        if self.paths.contains_key(path)
            || self.pending.contains(path)
            || self.failed.contains(path)
        {
            return;
        }
        let owned = path.to_owned();
        if let Some(tx) = self.ensure_worker() {
            if tx.send(owned.clone()).is_ok() {
                self.pending.insert(owned);
            }
        }
    }
    pub fn draw(
        &self,
        canvas: &mut crate::frontend::Canvas,
        name: &str,
        cx: f32,
        cy: f32,
        scale: f32,
    ) {
        let image = self
            .names
            .get(&crate::reveal::normalize_name(name))
            .and_then(|p| self.paths.get(p))
            .unwrap_or(&self.generic);
        canvas.draw_cached_image(
            image.clone(),
            (
                (cx - 8.0 * scale).round(),
                (cy - 8.0 * scale).round(),
                (16.0 * scale).round(),
                (16.0 * scale).round(),
            ),
            None,
            1.0,
        );
    }
}
