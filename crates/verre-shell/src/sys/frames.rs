use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dwm::DwmFlush;

use super::window::post_frame;

const FALLBACK: Duration = Duration::from_millis(15);
const MAX_EARLY: u32 = 3;

#[derive(Default)]
struct Shared {
    stop: AtomicBool,
    pending: AtomicBool,
}

// Sends a timer event with every picture the desktop shows. Window timers only fire every 15.6 ms, out of step with the display
pub struct FrameClock(Arc<Shared>);

impl FrameClock {
    pub fn start(hwnd: HWND, timer: usize) -> std::io::Result<Self> {
        let shared = Arc::new(Shared::default());
        let hwnd = hwnd.0 as isize;
        let clock = Self(shared.clone());
        thread::Builder::new()
            .stack_size(64 * 1024)
            .spawn(move || {
                let mut early = 0;
                while !shared.stop.load(Ordering::Acquire) {
                    let start = Instant::now();
                    // SAFETY: only waits for the next composition.
                    let synced = unsafe { DwmFlush() }.is_ok();
                    // It returns at once without a running display, but also now and then just before a picture
                    let at_once = !synced || start.elapsed() < Duration::from_millis(1);
                    early = if at_once { early + 1 } else { 0 };
                    if early > MAX_EARLY {
                        thread::sleep(FALLBACK);
                    }
                    if !shared.pending.swap(true, Ordering::AcqRel) {
                        post_frame(hwnd, timer);
                    }
                }
            })?;
        Ok(clock)
    }

    // The next frame is only sent after this, so a slow one never piles up others
    pub fn frame_done(&self) {
        self.0.pending.store(false, Ordering::Release);
    }
}

impl Drop for FrameClock {
    fn drop(&mut self) {
        self.0.stop.store(true, Ordering::Release);
    }
}
