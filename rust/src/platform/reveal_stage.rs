#[cfg(test)]
use super::Handle;
use super::{display_rectangles, FrameDamage, LayeredWindow, Rect};
use std::time::{Duration, Instant};

struct StageLayer {
    monitor: Rect,
    window: LayeredWindow,
    /// Last drawn region in monitor-local coordinates.
    drawn: Option<Rect>,
}

impl StageLayer {
    fn new(monitor: Rect, title: &str) -> Result<Self, String> {
        Ok(Self {
            monitor,
            window: LayeredWindow::new(title, true)?,
            drawn: None,
        })
    }

    fn hide(&mut self) {
        self.drawn = None;
        self.window.hide();
        self.window.release_bitmap();
    }

    fn present(&mut self, frame: &crate::reveal::RevealFrame, rect: Rect) -> Result<(), String> {
        let monitor_width = (self.monitor.right - self.monitor.left) as u32;
        let monitor_height = (self.monitor.bottom - self.monitor.top) as u32;
        let len = LayeredWindow::pixel_len(monitor_width, monitor_height)?;
        let recreated = self.window.ensure_bitmap(monitor_width, monitor_height)?;
        if recreated {
            unsafe {
                self.window.bits.write_bytes(0, len);
            }
            self.drawn = None;
        }
        let current = Rect {
            left: rect.left - self.monitor.left,
            top: rect.top - self.monitor.top,
            right: rect.right - self.monitor.left,
            bottom: rect.bottom - self.monitor.top,
        };
        let stride = monitor_width as usize * 4;
        if let Some(previous) = self.drawn {
            for stale in uncovered(previous, current) {
                let row_bytes = (stale.right - stale.left) as usize * 4;
                for y in stale.top..stale.bottom {
                    let offset = y as usize * stride + stale.left as usize * 4;
                    unsafe {
                        self.window.bits.add(offset).write_bytes(0, row_bytes);
                    }
                }
            }
        }
        let source_stride = frame.width as usize * 4;
        let source_x = (rect.left - frame.x) as usize * 4;
        let source_y = (rect.top - frame.y) as usize;
        let row_bytes = (rect.right - rect.left) as usize * 4;
        for y in 0..(rect.bottom - rect.top) as usize {
            let from = (source_y + y) * source_stride + source_x;
            let to = (current.top as usize + y) * stride + current.left as usize * 4;
            unsafe {
                std::ptr::copy_nonoverlapping(
                    frame.pixels.as_ptr().add(from),
                    self.window.bits.add(to),
                    row_bytes,
                );
            }
        }
        let dirty = self
            .drawn
            .map_or(current, |previous| union(previous, current));
        self.window.present_retained(
            self.monitor.left,
            self.monitor.top,
            255,
            FrameDamage::Partial(dirty),
        )?;
        self.drawn = Some(current);
        Ok(())
    }
}

/// Keep one fixed full-monitor HWND per display so DWM never desyncs window
/// position from world-locked reveal pixels. Only the changed dirty rectangle
/// is submitted, and backing DIBs are released when hidden.
pub struct RevealStage {
    layers: Vec<StageLayer>,
    checked: Instant,
    last_revision: Option<u64>,
}
impl RevealStage {
    pub fn new() -> Result<Self, String> {
        let mut stage = Self {
            layers: vec![],
            checked: Instant::now(),
            last_revision: None,
        };
        stage.refresh()?;
        Ok(stage)
    }

    fn refresh(&mut self) -> Result<bool, String> {
        let monitors = display_rectangles();
        let changed = monitors.len() != self.layers.len()
            || monitors.iter().zip(&self.layers).any(|(a, b)| {
                (a.left, a.top, a.right, a.bottom)
                    != (
                        b.monitor.left,
                        b.monitor.top,
                        b.monitor.right,
                        b.monitor.bottom,
                    )
            });
        if changed {
            let layers = monitors
                .into_iter()
                .enumerate()
                .map(|(i, monitor)| {
                    StageLayer::new(
                        monitor,
                        &format!("InterestingMouse.Rust.Reveal.Monitor.{i}"),
                    )
                })
                .collect::<Result<_, _>>()?;
            self.layers = layers;
            self.last_revision = None;
        }
        self.checked = Instant::now();
        Ok(changed)
    }

    #[cfg(test)]
    pub(crate) fn windows(&self) -> Vec<Handle> {
        self.layers.iter().map(|layer| layer.window.hwnd).collect()
    }

    // Click-through layers are normally skipped while looking for pointer
    // overlays. Explicitly place each visible monitor behind the pinned
    // widgets, including on the first frame after the covers regroup.
    #[cfg(any(feature = "full", test))]
    pub(crate) fn stack_with_widgets<'a>(
        &'a self,
        widgets: impl IntoIterator<Item = &'a LayeredWindow>,
        menu: Option<super::Handle>,
    ) -> usize {
        let monitors = self
            .layers
            .iter()
            .filter(|l| l.window.visible)
            .map(|l| &l.window);
        super::stack_topmost_windows(widgets.into_iter().chain(monitors), menu)
    }

    pub fn hide(&mut self) {
        self.last_revision = None;
        for layer in &mut self.layers {
            layer.hide();
        }
    }

    #[cfg(test)]
    pub(crate) fn present(&mut self, frame: &crate::reveal::RevealFrame) -> Result<(), String> {
        self.present_frame(frame, None)
    }

    pub fn present_revision(
        &mut self,
        frame: &crate::reveal::RevealFrame,
        revision: u64,
    ) -> Result<(), String> {
        self.present_frame(frame, Some(revision))
    }

    fn present_frame(
        &mut self,
        frame: &crate::reveal::RevealFrame,
        revision: Option<u64>,
    ) -> Result<(), String> {
        let refreshed = if self.checked.elapsed() > Duration::from_millis(500) {
            self.refresh()?
        } else {
            false
        };
        if !refreshed && revision.is_some() && self.last_revision == revision {
            return Ok(());
        }
        if frame.pixels.len() < frame.width as usize * frame.height as usize * 4 {
            return Err("Truncated reveal frame".into());
        }
        let frame_rect = Rect {
            left: frame.x,
            top: frame.y,
            right: frame.x + frame.width as i32,
            bottom: frame.y + frame.height as i32,
        };
        let frame_rect = frame
            .active_bounds
            .map_or(frame_rect, |active| frame_rect.intersect(active));
        for layer in &mut self.layers {
            let rect = layer.monitor.intersect(frame_rect);
            if rect.is_empty() {
                layer.hide();
            } else {
                layer.present(frame, rect)?;
            }
        }
        self.last_revision = revision;
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn diagnostic_with_monitors(monitors: Vec<Rect>) -> Result<Self, String> {
        let layers = monitors
            .into_iter()
            .enumerate()
            .map(|(i, monitor)| {
                StageLayer::new(monitor, &format!("InterestingMouse.Rust.Test.Reveal.{i}"))
            })
            .collect::<Result<_, _>>()?;
        Ok(Self {
            layers,
            checked: Instant::now() + Duration::from_secs(3600),
            last_revision: None,
        })
    }

    #[cfg(test)]
    pub(crate) fn diagnostic_viewport(&self, hwnd: Handle) -> Option<Rect> {
        let layer = self.layers.iter().find(|layer| layer.window.hwnd == hwnd)?;
        let drawn = layer.drawn?;
        Some(Rect {
            left: drawn.left + layer.monitor.left,
            top: drawn.top + layer.monitor.top,
            right: drawn.right + layer.monitor.left,
            bottom: drawn.bottom + layer.monitor.top,
        })
    }

    #[cfg(test)]
    pub(crate) fn diagnostic_capacity(&self, hwnd: Handle) -> Option<(u32, u32)> {
        Some(
            self.layers
                .iter()
                .find(|layer| layer.window.hwnd == hwnd)?
                .window
                .dimensions(),
        )
    }

    #[cfg(test)]
    pub(crate) fn diagnostic_pixel(&self, hwnd: Handle, x: u32, y: u32) -> Option<[u8; 4]> {
        let layer = self.layers.iter().find(|layer| layer.window.hwnd == hwnd)?;
        if layer.drawn.is_none()
            || x >= layer.window.width
            || y >= layer.window.height
            || layer.window.bits.is_null()
        {
            return None;
        }
        let offset = (y as usize * layer.window.width as usize + x as usize) * 4;
        Some(
            unsafe { std::slice::from_raw_parts(layer.window.bits.add(offset), 4) }
                .try_into()
                .ok()?,
        )
    }
}
fn union(a: Rect, b: Rect) -> Rect {
    Rect {
        left: a.left.min(b.left),
        top: a.top.min(b.top),
        right: a.right.max(b.right),
        bottom: a.bottom.max(b.bottom),
    }
}

fn uncovered(area: Rect, cover: Rect) -> impl Iterator<Item = Rect> {
    let mut parts = [Rect::default(); 4];
    let mut count = 0;
    let inner = area.intersect(cover);
    if inner.is_empty() {
        if !area.is_empty() {
            parts[0] = area;
            count = 1;
        }
    } else {
        if inner.top > area.top {
            parts[count] = Rect {
                left: area.left,
                top: area.top,
                right: area.right,
                bottom: inner.top,
            };
            count += 1;
        }
        if inner.bottom < area.bottom {
            parts[count] = Rect {
                left: area.left,
                top: inner.bottom,
                right: area.right,
                bottom: area.bottom,
            };
            count += 1;
        }
        if inner.left > area.left {
            parts[count] = Rect {
                left: area.left,
                top: inner.top,
                right: inner.left,
                bottom: inner.bottom,
            };
            count += 1;
        }
        if inner.right < area.right {
            parts[count] = Rect {
                left: inner.right,
                top: inner.top,
                right: area.right,
                bottom: inner.bottom,
            };
            count += 1;
        }
    }
    parts.into_iter().take(count)
}
