//! Source AstraDesktopBackground: shell-only, change-driven and frozen widgets.
//! A bounded existing capture worker performs PrintWindow; no foreground pixels.
use crate::{
    media::widgets::{self, WidgetFrame},
    platform::Canvas,
    reveal::{
        capture::{CaptureWorker, Captured, Request},
        desktop_changes::DesktopChanges,
        native, Rect,
    },
};
use std::sync::Arc;
pub(super) struct DesktopBackground {
    worker: Option<CaptureWorker>,
    snapshot: Option<Captured>,
    widgets: Vec<Arc<WidgetFrame>>,
    changes: Option<DesktopChanges>,
    window: native::Handle,
    bounds: Rect,
    generation: u64,
    pending: Option<u64>,
    next: u64,
    last: u64,
    next_widget: u64,
    widget_revision: u64,
    preferences: u64,
    pub failure: Option<String>,
    revision: u64,
}
impl Default for DesktopBackground {
    fn default() -> Self {
        Self {
            worker: None,
            snapshot: None,
            widgets: vec![],
            changes: None,
            window: 0,
            bounds: Rect::default(),
            generation: 0,
            pending: None,
            next: 0,
            last: 0,
            next_widget: 0,
            widget_revision: 0,
            preferences: 0,
            failure: None,
            revision: 0,
        }
    }
}
impl DesktopBackground {
    pub fn reset(&mut self) {
        self.revision = self.revision.wrapping_add(1);
        self.generation = self.generation.wrapping_add(1);
        self.snapshot = None;
        self.widgets.clear();
        self.changes = None;
        self.window = 0;
        self.bounds = Rect::default();
        self.next = 0;
        self.last = 0;
        self.next_widget = 0;
        self.failure = None;
        if self.pending.is_none() {
            if let Some(worker) = &self.worker {
                worker.release_all();
            }
        }
    }
    pub fn update(&mut self, enabled: bool) {
        let now = native::tick();
        while let Some(response) = self.worker.as_ref().and_then(CaptureWorker::next_response) {
            if response.generation != self.generation {
                continue;
            }
            self.pending = None;
            if enabled {
                if let Some(frame) = response
                    .desktop
                    .filter(|d| !d.is_patch && d.window == self.window && d.bounds == self.bounds)
                    .and_then(|d| d.capture)
                {
                    if frame.failure.is_none()
                        && frame.pixels.len()
                            == frame.bounds.width() as usize * frame.bounds.height() as usize * 4
                    {
                        self.snapshot = Some(frame);
                        self.revision = self.revision.wrapping_add(1);
                        self.widgets = widgets::desktop_widget_snapshot().unwrap_or_default();
                        self.failure = None;
                        self.next = now + 1_800_000;
                    } else {
                        self.failure = frame
                            .failure
                            .or_else(|| Some("Desktop capture failed".into()));
                    }
                }
            }
            if let Some(worker) = &self.worker {
                worker.release_all();
            }
        }
        if !enabled {
            if self.window != 0 || self.snapshot.is_some() || self.changes.is_some() {
                self.reset()
            }
            return;
        }
        let window = unsafe { native::GetShellWindow() };
        let Some(bounds) = native::raw_bounds(window).filter(|r| !r.is_empty()) else {
            self.failure = Some("Desktop is unavailable".into());
            self.next = now + 1_800_000;
            return;
        };
        if self.window != window || self.bounds != bounds {
            self.reset();
            self.window = window;
            self.bounds = bounds;
        }
        if self.changes.is_none() {
            self.changes = Some(DesktopChanges::new(window));
        }
        let preferences = crate::native::desktop_revision();
        if self.preferences != preferences {
            self.preferences = preferences;
            if let Some(changes) = &self.changes {
                changes.changed();
            }
        }
        if now >= self.next_widget {
            self.next_widget = now + 1000;
            let (revision, _) = widgets::desktop_widget_geometry();
            if revision != self.widget_revision {
                self.widget_revision = revision;
                if let Some(changes) = &self.changes {
                    changes.changed();
                }
            }
        }
        if self.pending.is_some()
            || now < self.next
                && !(self
                    .changes
                    .as_ref()
                    .is_some_and(|c| c.is_due_after(now, 1000))
                    && now.saturating_sub(self.last) >= 5000)
        {
            return;
        }
        if self.worker.is_none() {
            match CaptureWorker::new() {
                Ok(worker) => self.worker = Some(worker),
                Err(error) => {
                    self.failure = Some(error);
                    self.next = now + 1_800_000;
                    return;
                }
            }
        }
        if let Some(changes) = &self.changes {
            changes.acknowledge();
        }
        widgets::request_desktop_widget_snapshot();
        self.last = now;
        self.next = now + 1_800_000;
        self.pending = Some(self.generation);
        self.worker.as_ref().unwrap().request(Request {
            desktop: window,
            desktop_bounds: bounds,
            windows: vec![],
            generation: self.generation,
            capture_desktop: true,
            requested_at: now,
            desktop_update: None,
        });
    }
    pub fn revision(&self) -> u64 {
        self.revision
    }
    pub fn tile(
        &self,
        left: i32,
        top: i32,
        width: u32,
        height: u32,
    ) -> Result<Option<Canvas>, String> {
        let Some(snapshot) = &self.snapshot else {
            return Ok(None);
        };
        let mut tile = Canvas::new(width, height)?;
        let bounds = snapshot.bounds;
        for y in 0..height as i32 {
            let screen_y = top + y;
            if screen_y < bounds.top || screen_y >= bounds.bottom {
                continue;
            }
            for x in 0..width as i32 {
                let screen_x = left + x;
                if screen_x < bounds.left || screen_x >= bounds.right {
                    continue;
                }
                let src = (((screen_y - bounds.top) * bounds.width() + screen_x - bounds.left) * 4)
                    as usize;
                let dst = ((y as u32 * width + x as u32) * 4) as usize;
                tile.pixels[dst..dst + 3].copy_from_slice(&snapshot.pixels[src..src + 3]);
                tile.pixels[dst + 3] = 255;
            }
        }
        for widget in &self.widgets {
            for y in 0..height as i32 {
                let sy = top + y - widget.y;
                if sy < 0 || sy >= widget.height as i32 {
                    continue;
                }
                for x in 0..width as i32 {
                    let sx = left + x - widget.x;
                    if sx < 0 || sx >= widget.width as i32 {
                        continue;
                    }
                    let si = ((sy as u32 * widget.width + sx as u32) * 4) as usize;
                    let di = ((y as u32 * width + x as u32) * 4) as usize;
                    let alpha = widget.pixels[si + 3] as u32;
                    for k in 0..4 {
                        tile.pixels[di + k] = (widget.pixels[si + k] as u32
                            + tile.pixels[di + k] as u32 * (255 - alpha) / 255)
                            .min(255) as u8;
                    }
                }
            }
        }
        Ok(Some(tile))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn desktop_tile_uses_virtual_coordinates_and_frozen_widget_alpha() {
        let mut desktop = DesktopBackground::default();
        desktop.snapshot = Some(Captured {
            window: 1,
            pid: 1,
            bounds: Rect {
                left: -2,
                top: 4,
                right: 1,
                bottom: 6,
            },
            pixels: Arc::new([20u8, 30, 40, 0].repeat(6)),
            revision: 1,
            failure: None,
            premultiplied: false,
        });
        desktop.widgets = vec![Arc::new(WidgetFrame {
            width: 1,
            height: 1,
            pixels: Arc::new(vec![50, 0, 0, 128]),
            x: -1,
            y: 5,
            topmost: false,
            reveal_only: false,
            kind: widgets::WidgetKind::MusicPlayer,
        })];
        let tile = desktop.tile(-2, 4, 3, 2).unwrap().unwrap();
        assert_eq!(&tile.pixels[..4], &[20, 30, 40, 255]);
        assert_eq!(&tile.pixels[16..20], &[59, 14, 19, 255]);
    }
}
