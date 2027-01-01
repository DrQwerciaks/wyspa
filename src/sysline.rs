//! CPU, memory and network speed for the closed island with nothing going on.

use std::cell::RefCell;
use std::time::{Duration, Instant};

use crate::taskbar::{per_second, speed_lines};
use crate::taskmgr::sys;

/// How often the numbers are read again, while they are on show.
pub const EVERY_MS: u32 = 1500;
/// A reading older than this says nothing about now: start again.
const STALE: Duration = Duration::from_secs(10);

struct Reading {
    at: Instant,
    times: Option<(u64, u64)>,
    net: (u64, u64),
    words: Vec<String>,
}

thread_local! {
    static LAST: RefCell<Option<Reading>> = const { RefCell::new(None) };
}

/// What to show, most wanted first: processor, memory, down, up.
pub fn words() -> Vec<String> {
    LAST.with_borrow_mut(|last| {
        let now = Instant::now();
        // The timer may come a little early.
        let fresh = last.as_ref().is_some_and(|l| now.duration_since(l.at) < Duration::from_millis(u64::from(EVERY_MS) - 100));
        if !fresh {
            let times = sys::system_times();
            let net = sys::net_octets_each_way();
            let before = last.as_ref().filter(|l| now.duration_since(l.at) < STALE);
            let cpu = before.and_then(|b| Some(sys::system_cpu(b.times?, times?)));
            let rates = before.map(|b| {
                let secs = now.duration_since(b.at).as_secs_f64();
                (per_second(b.net.0, net.0, secs), per_second(b.net.1, net.1, secs))
            });
            let words = format_words(cpu, sys::memory(), rates);
            *last = Some(Reading { at: now, times, net, words });
        }
        last.as_ref().map(|l| l.words.clone()).unwrap_or_default()
    })
}

/// Processor and network need two readings; until then a dash, and no speeds.
fn format_words(cpu: Option<f32>, (used, total): (u64, u64), rates: Option<(f64, f64)>) -> Vec<String> {
    let mut words = vec![cpu.map_or_else(|| "CPU \u{2013}".to_string(), |c| format!("CPU {c:.0}%"))];
    if total > 0 {
        words.push(format!("RAM {:.0}%", used as f64 * 100.0 / total as f64));
    }
    if let Some(r) = rates {
        let (down, up) = speed_lines(r);
        words.push(down);
        words.push(up);
    }
    words
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_first_reading_has_no_speeds_and_the_next_one_all_four() {
        assert_eq!(format_words(None, (1, 4), None), ["CPU \u{2013}", "RAM 25%"]);
        let all = format_words(Some(7.4), (3, 4), Some((125_000.0, 0.0)));
        assert_eq!(all, ["CPU 7%", "RAM 75%", "\u{2193} 1.0M", "\u{2191} 0K"]);
    }
}
