//! A notification is not an app-wide switch. Drive the production state machine from an
//! independent bounded table of synthetic task/owned window lifetimes and compare externally
//! observable button state after each transition, including when open windows share a button.
use smooth_core::attention::{Attention, Window};
use std::time::{Duration, Instant};

const TASKS: usize = 12;
const SOURCES: usize = 4;

/// The task (0) and three ordinary owned popups are in the same process; peers in a group of
/// three share that process and a taskbar app ID, but each task keeps its own lifetime.
fn stamp(task: usize, source: usize, generation: u32) -> Window {
    Window { hwnd: (10 + task * SOURCES + source) as isize, pid: 100 + (task / 3) as u32, tid: 10 + generation }
}

#[test]
fn long_run_matches_separate_task_and_source_lifetimes() {
    let (mut truth, mut generations) = ([[false; SOURCES]; TASKS], [[1u32; SOURCES]; TASKS]);
    let mut actual = Attention::default();
    let start = Instant::now();
    let mut random = 19u64;
    for tick in 0..25_000 {
        random = random.wrapping_mul(6364136223846793005).wrapping_add(1);
        let bits = random >> 24;
        let (task, source, other) = ((bits as usize) % TASKS, (bits >> 9) as usize % SOURCES, (bits >> 15) as usize % TASKS);
        let task_w = stamp(task, 0, generations[task][0]);
        let src = stamp(task, source, generations[task][source]);
        let other_w = stamp(other, 0, generations[other][0]);
        let now = start + Duration::from_millis(tick * 47);
        match (bits >> 20) % 11 {
            0..=5 => {
                if task != other {
                    truth[task][source] = true;
                }
                actual.request(src, task_w, Some(other_w.hwnd), now);
                let stamp_before_duplicates = actual.since(&[task_w.hwnd]);
                for offset in [1, 8, 21, 40] {
                    actual.request(src, task_w, Some(other_w.hwnd), now + Duration::from_millis(offset));
                }
                assert_eq!(actual.since(&[task_w.hwnd]), stamp_before_duplicates, "duplicate re-armed animation at {tick}");
            }
            6 | 7 => {
                truth[other].fill(false);
                actual.activated(other_w.hwnd);
            }
            _ => {
                if source == 0 {
                    truth[task].fill(false);
                } else {
                    truth[task][source] = false;
                }
                actual.gone(src.hwnd);
                // Same numeric value is reused in a new lifetime on a different thread;
                // neither it nor another same-ID window inherits the old request.
                generations[task][source] += 1;
            }
        }
        for (i, row) in truth.iter().enumerate() {
            let h = stamp(i, 0, generations[i][0]).hwnd;
            assert_eq!(actual.since(&[h]).is_some(), row.iter().any(|&v| v), "task={i} at {tick}");
        }
        for g in (0..TASKS).step_by(3) {
            let handles = [g, g + 1, g + 2].map(|i| stamp(i, 0, generations[i][0]).hwnd);
            assert_eq!(actual.since(&handles).is_some(), truth[g..g + 3].iter().flatten().any(|&v| v), "group={g} at {tick}");
        }
    }
}
