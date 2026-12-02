//! Which rows of a long scrolled list are drawn in full: those near what shows, the last few, and
//! any not measured yet. The rest stand in as blank rows of their last height, so the list keeps
//! its length and its scroll, and a frame lays out only what is seen (a long transcript's).

/// A row as last laid out: its top and height, in points from the list's own top. `None`: not
/// measured yet.
pub type Laid = Option<(f32, f32)>;

/// Each row drawn in full (true) or standing in (false). `view`: the list's part on show, its top
/// and height in the same points; a screen's height each way of it is drawn too, so a wheel's
/// next frames find their rows drawn. `last`: the last rows, always drawn (a reply growing).
pub fn shown(rows: &[Laid], view: (f32, f32), last: usize) -> Vec<bool> {
    let (top, height) = view;
    let (from, to) = (top - height, top + 2. * height);
    let tail = rows.len().saturating_sub(last);
    let near = |row: &Laid| row.is_none_or(|(at, tall)| at + tall >= from && at <= to);
    rows.iter().enumerate().map(|(n, row)| n >= tail || near(row)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `n` rows 100 points tall, 10 apart.
    fn rows(n: usize) -> Vec<Laid> {
        (0..n).map(|i| Some((i as f32 * 110., 100.))).collect()
    }

    fn drawn(shown: &[bool]) -> Vec<usize> {
        shown.iter().enumerate().filter(|(_, s)| **s).map(|(n, _)| n).collect()
    }

    #[test]
    fn rows_near_the_view_and_the_last_are_drawn_the_rest_stand_in() {
        // On show: 2200 to 2500 (rows 20 to 22); a screen each way: 1900 to 2800 (rows 17 to 25).
        let shown = shown(&rows(100), (2200., 300.), 2);
        assert_eq!(drawn(&shown), vec![17, 18, 19, 20, 21, 22, 23, 24, 25, 98, 99]);
    }

    #[test]
    fn a_row_not_measured_is_drawn() {
        let mut laid = rows(50);
        laid[3] = None;
        assert!(shown(&laid, (4000., 300.), 1)[3]);
    }

    #[test]
    fn a_short_list_is_drawn_whole() {
        assert!(shown(&rows(3), (0., 600.), 0).iter().all(|s| *s));
        assert!(shown(&[], (0., 600.), 2).is_empty());
    }
}
