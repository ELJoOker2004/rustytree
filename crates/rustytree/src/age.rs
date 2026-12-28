//! Which scan something belongs to. The numbers of the entries mean others in every scan, so a click on the picture of an old one, the
//! answer to a question about it, or a scan from before a delete must not be taken for something of the one shown now.

/// What the window counts.
#[derive(Default)]
pub struct Age {
    /// How many scans were put in the window so far.
    placed: u64,
    /// Which of them the picture on the screen is of.
    painted: u64,
    /// How often something was sent to the bin.
    sent: u64,
}

/// A moment, kept with something that takes its time.
#[derive(Clone, Copy)]
pub struct Moment {
    placed: u64,
    sent: u64,
}

impl Age {
    pub fn now(&self) -> Moment {
        Moment { placed: self.placed, sent: self.sent }
    }

    /// Another scan takes the place of the one shown.
    pub fn place(&mut self) {
        self.placed += 1;
    }

    /// The window is drawn with the scan that is there.
    pub fn paint(&mut self) {
        self.painted = self.placed;
    }

    /// Something is sent to the bin.
    pub fn send(&mut self) {
        self.sent += 1;
    }

    /// Whether a click means an entry of this scan: not until it is on the screen.
    pub fn takes_clicks(&self) -> bool {
        self.painted == self.placed
    }

    /// Whether the answer to a question asked then is about an entry of this scan.
    pub fn takes_answer(&self, asked: Moment) -> bool {
        asked.placed == self.placed
    }

    /// Whether a scan begun then can be shown: one from before a delete may still have what is gone.
    pub fn takes_scan(&self, begun: Moment) -> bool {
        begun.placed == self.placed && begun.sent == self.sent
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_click_counts_once_the_new_scan_is_on_the_screen() {
        let mut a = Age::default();
        assert!(a.takes_clicks());
        a.place();
        assert!(!a.takes_clicks());
        a.paint();
        assert!(a.takes_clicks());
        // two exchanged before one picture
        a.place();
        a.place();
        assert!(!a.takes_clicks());
        a.paint();
        assert!(a.takes_clicks());
    }

    #[test]
    fn an_answer_about_another_scan_is_none() {
        let mut a = Age::default();
        let asked = a.now();
        a.paint();
        a.send();
        assert!(a.takes_answer(asked));
        a.place();
        a.paint();
        assert!(!a.takes_answer(asked) && a.takes_answer(a.now()));
    }

    #[test]
    fn a_scan_from_before_a_delete_is_not_shown() {
        let mut a = Age::default();
        let begun = a.now();
        assert!(a.takes_scan(begun));
        a.send();
        assert!(!a.takes_scan(begun));
        let begun = a.now();
        a.place();
        assert!(!a.takes_scan(begun) && a.takes_scan(a.now()));
    }
}
