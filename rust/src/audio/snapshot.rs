use super::AudioSnapshot;
use std::{
    cell::UnsafeCell,
    hint::spin_loop,
    sync::atomic::{
        AtomicUsize,
        Ordering::{Acquire, Relaxed, Release},
    },
};

const WRITING: usize = usize::MAX;

#[derive(Default)]
struct Slot {
    readers: AtomicUsize,
    value: UnsafeCell<AudioSnapshot>,
}

// Only the writer may mutate a slot marked WRITING. A reader holds a pin
// until it has cloned the snapshot. These states cannot overlap.
unsafe impl Sync for Slot {}

#[derive(Default)]
pub(super) struct Snapshots {
    published: AtomicUsize,
    slots: [Slot; 3],
}

impl Snapshots {
    pub(super) fn publish(&self, value: &AudioSnapshot) {
        let active = self.published.load(Relaxed);
        for (index, slot) in self.slots.iter().enumerate() {
            if index == active
                || slot
                    .readers
                    .compare_exchange(0, WRITING, Acquire, Relaxed)
                    .is_err()
            {
                continue;
            }
            // The exclusive pin pairs with the last reader's release.
            unsafe { *slot.value.get() = value.clone() };
            slot.readers.store(0, Release);
            self.published.store(index, Release);
            return;
        }
        // Both spare slots are still being read. Keep the previous publication
        // visible and try again on the next capture or maintenance wake.
    }

    pub(super) fn read(&self) -> AudioSnapshot {
        loop {
            let index = self.published.load(Acquire);
            let slot = &self.slots[index];
            let readers = slot.readers.load(Relaxed);
            if readers == WRITING
                || slot
                    .readers
                    .compare_exchange_weak(readers, readers + 1, Acquire, Relaxed)
                    .is_err()
            {
                spin_loop();
                continue;
            }
            if self.published.load(Acquire) == index {
                // Copy fixed-size data and retain the shared device string while
                // the pin prevents this slot from being reused.
                let value = unsafe { (&*slot.value.get()).clone() };
                slot.readers.fetch_sub(1, Release);
                return value;
            }
            slot.readers.fetch_sub(1, Release);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn readers_observe_complete_audio_snapshots_under_concurrent_publication() {
        let shared = Snapshots::default();
        let running = std::sync::atomic::AtomicBool::new(true);
        std::thread::scope(|scope| {
            for _ in 0..2 {
                scope.spawn(|| {
                    while running.load(Acquire) {
                        let value = shared.read();
                        assert_eq!(value.frames, value.pulse_revision);
                        assert_eq!(value.peak, value.levels[0]);
                        assert_eq!(value.peak, value.hits[17]);
                        if value.frames > 0 {
                            assert_eq!(value.device.as_ref(), "device");
                        }
                    }
                });
            }
            let device = Arc::from("device");
            for revision in 1..10_000 {
                let mut value = AudioSnapshot {
                    frames: revision,
                    pulse_revision: revision,
                    peak: revision as f32,
                    device: Arc::clone(&device),
                    ..Default::default()
                };
                value.levels[0] = value.peak;
                value.hits[17] = value.peak;
                shared.publish(&value);
            }
            running.store(false, Release);
        });
        let value = shared.read();
        assert_eq!(value.frames, value.pulse_revision);
        assert_eq!(value.device.as_ref(), "device");
    }
}
