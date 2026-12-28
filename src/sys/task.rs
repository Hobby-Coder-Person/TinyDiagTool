//! Background work for the UI. Nothing slow may run on the UI thread, and a
//! collector that panics on an unusual machine must not take the app down.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

static WAKE: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();

/// Installs the callback that makes the UI repaint when background data arrives.
pub fn set_wake(f: impl Fn() + Send + Sync + 'static) {
    let _ = WAKE.set(Box::new(f));
}

pub fn wake() {
    if let Some(f) = WAKE.get() {
        f();
    }
}

struct Slot<T> {
    value: Option<Arc<T>>,
    running: bool,
    generation: u64,
    failed: bool,
    loaded_at: Option<Instant>,
}

/// Runs a collector on a worker thread and keeps its latest result.
pub struct Loader<T> {
    slot: Arc<Mutex<Slot<T>>>,
}

impl<T> Default for Loader<T> {
    fn default() -> Self {
        Loader { slot: Arc::new(Mutex::new(Slot { value: None, running: false, generation: 0, failed: false, loaded_at: None })) }
    }
}

impl<T: Send + Sync + 'static> Loader<T> {
    /// Starts `f` unless a run is already in progress.
    pub fn start(&self, f: impl FnOnce() -> T + Send + 'static) {
        let generation = {
            let mut s = self.slot.lock().unwrap();
            if s.running {
                return;
            }
            s.running = true;
            s.generation += 1;
            s.generation
        };
        let slot = self.slot.clone();
        std::thread::spawn(move || {
            let result = catch_unwind(AssertUnwindSafe(f));
            let mut s = slot.lock().unwrap();
            // reset() bumps the generation, which discards results of older runs.
            if s.generation == generation {
                s.running = false;
                s.failed = result.is_err();
                if let Ok(v) = result {
                    s.value = Some(Arc::new(v));
                }
                s.loaded_at = Some(Instant::now());
            }
            drop(s);
            wake();
        });
    }

    /// Starts `f` only when nothing was loaded yet.
    pub fn ensure(&self, f: impl FnOnce() -> T + Send + 'static) {
        let needed = {
            let s = self.slot.lock().unwrap();
            s.value.is_none() && !s.running && !s.failed
        };
        if needed {
            self.start(f);
        }
    }

    /// Reloads when the data is older than `max_age`.
    pub fn refresh_every(&self, max_age: Duration, f: impl FnOnce() -> T + Send + 'static) {
        let stale = {
            let s = self.slot.lock().unwrap();
            !s.running && s.loaded_at.is_none_or(|t| t.elapsed() >= max_age)
        };
        if stale {
            self.start(f);
        }
    }

    pub fn get(&self) -> Option<Arc<T>> {
        self.slot.lock().unwrap().value.clone()
    }

    pub fn busy(&self) -> bool {
        self.slot.lock().unwrap().running
    }

    pub fn failed(&self) -> bool {
        self.slot.lock().unwrap().failed
    }

    /// Forgets the value and any run in progress.
    pub fn reset(&self) {
        let mut s = self.slot.lock().unwrap();
        s.value = None;
        s.running = false;
        s.failed = false;
        s.loaded_at = None;
        s.generation += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wait<T: Send + Sync + 'static>(l: &Loader<T>) {
        let t = Instant::now();
        while l.busy() && t.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn loads_and_keeps_value() {
        let l = Loader::default();
        l.ensure(|| 7);
        wait(&l);
        assert_eq!(*l.get().unwrap(), 7);
        l.ensure(|| 8);
        assert_eq!(*l.get().unwrap(), 7);
    }

    #[test]
    fn panic_is_contained() {
        let l: Loader<i32> = Loader::default();
        l.start(|| panic!("collector failed"));
        wait(&l);
        assert!(l.failed() && l.get().is_none());
    }

    #[test]
    fn reset_discards_running_result() {
        let l = Loader::default();
        l.start(|| {
            std::thread::sleep(Duration::from_millis(40));
            1
        });
        l.reset();
        std::thread::sleep(Duration::from_millis(90));
        assert!(l.get().is_none() && !l.busy());
    }
}
