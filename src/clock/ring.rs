//! The sound of an alarm or a timer that ran out: Windows' own alarm sounds,
//! over and over. (Also heard while Windows is on "do not disturb".)

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use windows::Win32::Media::Audio::{PlaySoundW, SND_ALIAS, SND_ASYNC, SND_FLAGS, SND_LOOP};
use windows::core::{PCWSTR, w};

use super::News;
use crate::events::{AppEvent, EventSender};

/// Nobody is there: silent after this long.
pub const LONGEST_MS: u64 = 5 * 60_000;

/// Counts starts and stops: the end of an earlier ringing is ignored.
static RUN: AtomicU64 = AtomicU64::new(0);

/// Rings until `stop`, or `LONGEST_MS` later, when `News::RingOver` comes.
pub fn start(timer: bool, tx: &EventSender) {
    let run = RUN.fetch_add(1, Ordering::Relaxed) + 1;
    let sound = if timer { w!("Notification.Looping.Alarm2") } else { w!("Notification.Looping.Alarm") };
    unsafe {
        let _ = PlaySoundW(sound, None, SND_ALIAS | SND_ASYNC | SND_LOOP);
    }
    let tx = tx.clone();
    crate::net::spawn("alarm", move || {
        std::thread::sleep(Duration::from_millis(LONGEST_MS));
        tx.send(AppEvent::Clock(News::RingOver(run)));
    });
}

pub fn stop() {
    RUN.fetch_add(1, Ordering::Relaxed);
    unsafe {
        let _ = PlaySoundW(PCWSTR::null(), None, SND_FLAGS(0));
    }
}

/// Whether `run` is the ringing heard now.
pub fn is_now(run: u64) -> bool {
    RUN.load(Ordering::Relaxed) == run
}
