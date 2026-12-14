//! The icons of Start read on a thread of their own: a slow icon (a shortcut on the network, an icon handler of
//! another program) no longer holds up the window. Start draws the sign of the item in the meantime and the icon
//! comes with a wake (2026-12-14: on a work laptop one turn of the wheel took 1 s and the list jumped).

use std::collections::HashSet;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use ui::{Pixels, Waker, shell_icon};

/// An icon asked for: its key in the cache, the file or app, its size.
struct Wanted {
    id: String,
    key: String,
    px: u32,
}

#[derive(Default)]
struct State {
    /// The newest last: what is on the screen now comes first.
    wanted: Vec<Wanted>,
    came: Vec<(String, Option<Pixels>)>,
    /// Counted up when the cache is emptied: icons read before it are not kept.
    round: u64,
    running: bool,
}

pub struct Loader {
    shared: Arc<(Mutex<State>, Condvar)>,
    /// Asked and not come yet (only on the thread of the window).
    asked: std::cell::RefCell<HashSet<String>>,
    waker: Waker,
}

/// At most so many waiting: older ones are not on the screen any more (a fast scroll through all apps).
const MOST_WAITING: usize = 120;

impl Loader {
    pub fn new(waker: Waker) -> Self {
        Self {
            shared: Arc::default(),
            asked: Default::default(),
            waker,
        }
    }

    /// The icon is read on the thread; true when it was not asked for yet.
    pub fn ask(&self, id: &str, key: &str, px: u32) -> bool {
        if !self.asked.borrow_mut().insert(id.to_string()) {
            return false;
        }
        let (lock, wait) = &*self.shared;
        let mut s = lock.lock().unwrap_or_else(PoisonError::into_inner);
        s.wanted.push(Wanted {
            id: id.into(),
            key: key.into(),
            px,
        });
        if s.wanted.len() > MOST_WAITING {
            let old = s.wanted.len() - MOST_WAITING;
            let gone: Vec<Wanted> = s.wanted.drain(..old).collect();
            let mut asked = self.asked.borrow_mut();
            for w in gone {
                asked.remove(&w.id);
            }
        }
        if !s.running {
            s.running = true;
            self.start();
        }
        wait.notify_one();
        true
    }

    /// The icons that came since the last time.
    pub fn take(&self) -> Vec<(String, Option<Pixels>)> {
        let came = std::mem::take(
            &mut self
                .shared
                .0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .came,
        );
        let mut asked = self.asked.borrow_mut();
        for (id, _) in &came {
            asked.remove(id);
        }
        came
    }

    /// The cache was emptied: what is still being read is not kept.
    pub fn forget(&self) {
        let mut s = self.shared.0.lock().unwrap_or_else(PoisonError::into_inner);
        s.round += 1;
        s.wanted.clear();
        s.came.clear();
        self.asked.borrow_mut().clear();
    }

    fn start(&self) {
        let (shared, waker) = (self.shared.clone(), self.waker);
        let started = std::thread::Builder::new()
            .name("start icons".into())
            .spawn(move || read_icons(&shared, &waker));
        if let Err(e) = started {
            crate::diag::error("start icons", &e.to_string());
            self.shared
                .0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .running = false;
        }
    }
}

fn read_icons(shared: &(Mutex<State>, Condvar), waker: &Waker) {
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
    // SAFETY: COM for this thread only (the shell icons need a single-threaded one).
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let (lock, wait) = shared;
    loop {
        let (next, round) = {
            let mut s = lock.lock().unwrap_or_else(PoisonError::into_inner);
            while s.wanted.is_empty() {
                s = wait.wait(s).unwrap_or_else(PoisonError::into_inner);
            }
            (s.wanted.pop(), s.round)
        };
        let Some(w) = next else { continue };
        let read = || {
            let own = crate::own_picture::load(&w.key, w.px);
            own.or_else(|| shell_icon(&w.key, w.px).ok())
        };
        let what = format!("the icon of {}", crate::diag::private(&w.key));
        let pixels = crate::diag::timed("Start", &what, 100, read);
        let mut s = lock.lock().unwrap_or_else(PoisonError::into_inner);
        if s.round == round {
            s.came.push((w.id, pixels));
            let first = s.came.len() == 1;
            drop(s);
            // one wake for many icons: the window takes all that came
            if first {
                waker.wake();
            }
        }
    }
}
