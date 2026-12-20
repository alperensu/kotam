//! Last-value-wins coalescing of high-rate window events. A slot lets at most one
//! marker event wait in the channel; the newest value is kept beside it and read
//! when the marker is handled.

pub struct Slots<const N: usize> {
    queued: [bool; N],
    latest: [(usize, isize); N],
}

impl<const N: usize> Slots<N> {
    pub const fn new() -> Self {
        Self {
            queued: [false; N],
            latest: [(0, 0); N],
        }
    }
    /// Records the newest event of `slot` (`sum` adds values while one is still
    /// pending, for wheel deltas); true when the caller must queue the marker.
    pub fn push(&mut self, slot: usize, code: usize, value: isize, sum: bool) -> bool {
        let pending = self.queued[slot];
        let value = if sum && pending {
            self.latest[slot].1.saturating_add(value)
        } else {
            value
        };
        self.latest[slot] = (code, value);
        self.queued[slot] = true;
        !pending
    }
    /// The marker arrived: returns the newest event and reopens the slot.
    pub fn take(&mut self, slot: usize) -> (usize, isize) {
        self.queued[slot] = false;
        self.latest[slot]
    }
    /// The marker could not be queued.
    pub fn cancel(&mut self, slot: usize) {
        self.queued[slot] = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_first_event_of_a_burst_is_queued_and_the_last_value_wins() {
        let mut slots = Slots::<2>::new();
        assert!(slots.push(0, 4, 10, false));
        assert!(!slots.push(0, 4, 11, false));
        // A later "leave" replaces the pending "move" instead of queueing again.
        assert!(!slots.push(0, 5, 0, false));
        assert!(slots.push(1, 9, 1, false));
        assert_eq!(slots.take(0), (5, 0));
        // The slot is open again after the marker was taken.
        assert!(slots.push(0, 4, 12, false));
        assert_eq!(slots.take(0), (4, 12));
        slots.cancel(1);
        assert!(slots.push(1, 9, 2, false));
    }

    #[test]
    fn wheel_deltas_add_up_while_pending() {
        let mut slots = Slots::<1>::new();
        assert!(slots.push(0, 3, 120, true));
        assert!(!slots.push(0, 3, 120, true));
        assert!(!slots.push(0, 3, -240, true));
        assert!(!slots.push(0, 3, 360, true));
        assert_eq!(slots.take(0), (3, 360));
        assert!(slots.push(0, 3, -120, true));
        assert_eq!(slots.take(0), (3, -120));
    }
}
