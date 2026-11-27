//! When a pane's grid follows its view size during a window or split resize.
//!
//! Reflowing the scrollback costs about 7 ms at 10,000 lines and 70 ms at 100,000, so it must
//! not run on every frame of a drag (owner decision of 2026-11-27). A size change that comes
//! after a quiet period applies at once (a maximize, a restore, a split); changes that follow it
//! closer than the settle delay wait, and once the size has been stable for the delay the last
//! one applies: one reflow and one SIGWINCH on release. Meanwhile the view cuts or pads rows.

use std::time::{Duration, Instant};

/// How long the size must stay the same before a drag counts as released.
pub const SETTLE_DELAY: Duration = Duration::from_millis(100);

/// What the pane does with the size its view has in this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Resize the grid and the PTY to this size now.
    Apply(u16, u16),
    /// Keep the grid as it is and look again after this long.
    Wait(Duration),
    /// Nothing to do.
    Idle,
}

#[derive(Debug)]
pub struct ResizeSettle {
    delay: Duration,
    /// The view size seen last and when it last changed (or when the last resize finished).
    seen: Option<((u16, u16), Instant)>,
}

impl ResizeSettle {
    pub const fn new(delay: Duration) -> Self {
        Self { delay, seen: None }
    }

    /// Called on every frame with the view's size and the grid's current size.
    pub fn observe(&mut self, view: (u16, u16), grid: (u16, u16), now: Instant) -> Step {
        let quiet = match self.seen {
            Some((seen, changed)) if seen == view => {
                if view == grid {
                    return Step::Idle;
                }
                let waited = now.saturating_duration_since(changed);
                if waited < self.delay {
                    return Step::Wait(self.delay.saturating_sub(waited));
                }
                true
            }
            Some((_, changed)) => now.saturating_duration_since(changed) >= self.delay,
            None => true,
        };
        if self.seen.is_none_or(|(seen, _)| seen != view) {
            self.seen = Some((view, now));
        }
        if !quiet {
            return Step::Wait(self.delay);
        }
        if view == grid {
            Step::Idle
        } else {
            Step::Apply(view.0, view.1)
        }
    }
    /// Called when a resize the last `observe` asked for has finished: the quiet period starts
    /// from here, so a slow reflow does not make the next frame of a drag look like a pause.
    pub fn resized(&mut self, done: Instant) {
        if let Some((_, changed)) = &mut self.seen {
            *changed = done.max(*changed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DELAY: Duration = Duration::from_millis(100);
    const GRID: (u16, u16) = (148, 38);

    fn at(start: Instant, ms: u64) -> Instant {
        start + Duration::from_millis(ms)
    }

    #[test]
    fn same_size_does_nothing() {
        let mut settle = ResizeSettle::new(DELAY);
        let start = Instant::now();
        assert_eq!(settle.observe(GRID, GRID, start), Step::Idle);
        assert_eq!(settle.observe(GRID, GRID, at(start, 500)), Step::Idle);
    }

    #[test]
    fn a_single_change_applies_at_once() {
        let mut settle = ResizeSettle::new(DELAY);
        let start = Instant::now();
        assert_eq!(settle.observe(GRID, GRID, start), Step::Idle);
        // A maximize after a quiet period.
        assert_eq!(
            settle.observe((186, 48), GRID, at(start, 2000)),
            Step::Apply(186, 48)
        );
        assert_eq!(
            settle.observe((186, 48), (186, 48), at(start, 2016)),
            Step::Idle
        );
        // And the restore, again after a quiet period.
        assert_eq!(
            settle.observe(GRID, (186, 48), at(start, 4000)),
            Step::Apply(148, 38)
        );
    }

    #[test]
    fn the_first_size_applies_at_once() {
        let mut settle = ResizeSettle::new(DELAY);
        assert_eq!(
            settle.observe(GRID, (120, 36), Instant::now()),
            Step::Apply(148, 38)
        );
    }

    #[test]
    fn a_drag_does_not_resize_until_it_settles() {
        let mut settle = ResizeSettle::new(DELAY);
        let start = Instant::now();
        assert_eq!(settle.observe(GRID, GRID, start), Step::Idle);
        // The drag starts: the first step after a quiet period applies.
        assert_eq!(
            settle.observe((140, 38), GRID, at(start, 1000)),
            Step::Apply(140, 38)
        );
        let grid = (140, 38);
        // Then every frame brings a new size, closer than the delay: no reflow, no SIGWINCH.
        for i in 1..30u16 {
            let step = settle.observe(
                (140 - i, 38 - i / 3),
                grid,
                at(start, 1000 + u64::from(i) * 16),
            );
            assert!(matches!(step, Step::Wait(_)), "frame {i}: {step:?}");
        }
        let last = (111, 29);
        // Still within the delay of the last change: keep waiting, for the rest of the delay.
        assert_eq!(
            settle.observe(last, grid, at(start, 1000 + 29 * 16 + 40)),
            Step::Wait(Duration::from_millis(60))
        );
        // Stable for the delay: one resize to the final size.
        assert_eq!(
            settle.observe(last, grid, at(start, 1000 + 29 * 16 + 100)),
            Step::Apply(111, 29)
        );
        assert_eq!(
            settle.observe(last, last, at(start, 1000 + 29 * 16 + 116)),
            Step::Idle
        );
    }

    #[test]
    fn a_slow_resize_does_not_make_the_drag_look_quiet() {
        let mut settle = ResizeSettle::new(DELAY);
        let start = Instant::now();
        assert_eq!(settle.observe(GRID, GRID, start), Step::Idle);
        assert_eq!(
            settle.observe((140, 38), GRID, at(start, 1000)),
            Step::Apply(140, 38)
        );
        // The reflow of a long scrollback took 200 ms; the next frame of the drag follows it.
        settle.resized(at(start, 1200));
        assert_eq!(
            settle.observe((130, 38), (140, 38), at(start, 1216)),
            Step::Wait(DELAY)
        );
        assert_eq!(
            settle.observe((130, 38), (140, 38), at(start, 1316)),
            Step::Apply(130, 38)
        );
    }

    #[test]
    fn a_drag_back_to_the_grid_size_needs_no_resize() {
        let mut settle = ResizeSettle::new(DELAY);
        let start = Instant::now();
        assert_eq!(settle.observe(GRID, GRID, start), Step::Idle);
        assert_eq!(
            settle.observe((140, 38), GRID, at(start, 1000)),
            Step::Apply(140, 38)
        );
        let grid = (140, 38);
        assert!(matches!(
            settle.observe((130, 38), grid, at(start, 1016)),
            Step::Wait(_)
        ));
        assert!(matches!(
            settle.observe(grid, grid, at(start, 1032)),
            Step::Wait(_)
        ));
        assert_eq!(settle.observe(grid, grid, at(start, 1200)), Step::Idle);
    }

    #[test]
    fn a_change_after_a_drag_settled_applies_at_once() {
        let mut settle = ResizeSettle::new(DELAY);
        let start = Instant::now();
        assert_eq!(settle.observe(GRID, GRID, start), Step::Idle);
        let _ = settle.observe((140, 38), GRID, at(start, 1000));
        let _ = settle.observe((130, 38), (140, 38), at(start, 1016));
        assert_eq!(
            settle.observe((130, 38), (140, 38), at(start, 1116)),
            Step::Apply(130, 38)
        );
        assert_eq!(
            settle.observe(GRID, (130, 38), at(start, 3000)),
            Step::Apply(148, 38)
        );
    }
}
