use super::{
    native::{self, Handle},
    Point,
};
use std::collections::HashMap;
pub struct Hover {
    target: Handle,
    group: Handle,
    pid: u32,
    point: Point,
    origin: Point,
    hover_at: u64,
    sent: bool,
    deferred: HashMap<Handle, u32>,
    width: i32,
    height: i32,
    time: u32,
}
impl Default for Hover {
    fn default() -> Self {
        Self {
            target: 0,
            group: 0,
            pid: 0,
            point: Point::default(),
            origin: Point::default(),
            hover_at: 0,
            sent: false,
            deferred: HashMap::new(),
            width: native::system_parameter(0x62, 4) as i32,
            height: native::system_parameter(0x64, 4) as i32,
            time: native::system_parameter(0x66, 400),
        }
    }
}
impl Hover {
    pub fn update(&mut self, target: Handle, group: Handle, point: Point) -> bool {
        let changed = target != self.target;
        let mut content_changed = changed;
        if changed {
            if target == 0 {
                self.clear();
                return true;
            }
            let pid = native::process_id(target);
            if pid == 0 {
                self.clear();
                return true;
            }
            if self.target != 0 {
                if pid == self.pid && group != self.group {
                    self.deferred.insert(self.target, self.pid);
                } else {
                    leave(self.target, self.pid);
                }
            }
            if pid != self.pid {
                for (w, pid) in self.deferred.drain() {
                    leave(w, pid);
                }
            }
            self.deferred.remove(&target);
            self.target = target;
            self.group = group;
            self.pid = pid;
        }
        if changed
            || (point.x - self.origin.x).abs() >= self.width.max(2) / 2
            || (point.y - self.origin.y).abs() >= self.height.max(2) / 2
        {
            self.origin = point;
            self.hover_at = native::tick() + self.time as u64;
            self.sent = false;
        }
        let moved = changed || point != self.point;
        self.point = point;
        if moved {
            self.send(0x200, point);
        }
        if !self.sent && native::tick() >= self.hover_at {
            self.send(0x2a1, point);
            self.sent = true;
            content_changed = true;
        }
        content_changed
    }
    pub fn clear(&mut self) -> bool {
        let changed = self.target != 0 || !self.deferred.is_empty();
        leave(self.target, self.pid);
        for (w, pid) in self.deferred.drain() {
            leave(w, pid);
        }
        self.target = 0;
        self.group = 0;
        self.pid = 0;
        self.sent = false;
        changed
    }
    fn send(&self, message: u32, point: Point) {
        if native::process_id(self.target) != self.pid {
            return;
        }
        let local = native::client_point(self.target, point);
        native::post(self.target, message, 0, native::pack(local));
    }
}
fn leave(w: Handle, pid: u32) {
    if w != 0 && native::process_id(w) == pid {
        native::post(w, 0x2a3, 0, 0);
    }
}
