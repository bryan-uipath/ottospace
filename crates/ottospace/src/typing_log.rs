//! Ordinary typing to the next workspace paint and the next observed GPU timestamp.
//! Neither proves the frame contains the echo.

use std::cell::Cell;
use std::time::{Duration, Instant};

use ottospace_core::typing::{Dist, frame_times};
use serde_json::{Value, json};

const PERIOD: Duration = Duration::from_secs(300);
const TIMEOUT: Duration = Duration::from_secs(1);

/// The first root child timestamps the start of prepaint and paint. The last ends the sample.
pub(crate) struct Frame {
    pub start: Instant,
    pub built: Cell<Instant>,
    pub prepaint: Cell<Instant>,
    pub paint: Cell<Instant>,
    pub panes_us: u64,
    pub sidebar_us: u64,
    pub drawer_us: u64,
}

#[derive(Clone, Copy, Default, serde::Serialize)]
pub(crate) struct Stages {
    build: u64,
    layout: u64,
    prepaint: u64,
    paint: u64,
    panes_build: u64,
    sidebar_build: u64,
    drawer_build: u64,
}

impl Frame {
    pub fn stages(&self, end: Instant) -> Stages {
        let us = |a: Instant, b: Instant| b.duration_since(a).as_micros() as u64;
        Stages {
            build: us(self.start, self.built.get()),
            layout: us(self.built.get(), self.prepaint.get()),
            prepaint: us(self.prepaint.get(), self.paint.get()),
            paint: us(self.paint.get(), end),
            panes_build: self.panes_us,
            sidebar_build: self.sidebar_us,
            drawer_build: self.drawer_us,
        }
    }
}

#[derive(Default)]
pub(crate) struct Log {
    pub terminal: Samples,
    pub compose: Samples,
}

#[derive(Default)]
pub(crate) struct Samples {
    since: Option<Instant>,
    pending: Option<Instant>,
    painted: Option<Instant>,
    n: usize,
    paint: Vec<u64>,
    render: Vec<u64>,
    stages: Vec<Stages>,
    shown: Vec<u64>,
}

impl Samples {
    /// Sample the first input while a frame is outstanding. Never store a key or its text.
    pub fn input(&mut self, now: Instant) {
        if self.pending.is_none() {
            self.since.get_or_insert(now);
            self.pending = Some(now);
            self.n += 1;
        }
    }

    fn paint(&mut self, now: Instant, render_us: u64, stages: Stages) {
        let Some(at) = self.pending else { return };
        if self.painted.is_none() && now.duration_since(at) < TIMEOUT {
            self.painted = Some(now);
            self.paint.push(now.duration_since(at).as_micros() as u64);
            self.render.push(render_us);
            self.stages.push(stages);
        }
    }

    fn observe(&mut self, now: Instant, shown: Option<Instant>) {
        let Some(at) = self.pending else { return };
        // GPUI truncates the callback time to milliseconds. An overlapping bucket can include paint.
        let elapsed = self.painted.zip(shown).and_then(|(paint, t)| {
            (paint.saturating_duration_since(t) < Duration::from_millis(1)).then(|| t.max(paint).duration_since(at))
        });
        if let Some(delay) = elapsed.filter(|&d| d < TIMEOUT) {
            self.shown.push(delay.as_micros() as u64);
        } else if now.duration_since(at) < TIMEOUT {
            return;
        }
        self.pending = None;
        self.painted = None;
    }

    fn summary(self, surface: &str) -> Value {
        let (shown, under_10, over_100) = frame_times(self.shown);
        let dist = |get: fn(&Stages) -> u64| Dist::of(self.stages.iter().map(get).collect());
        json!({
            "stages_ms": {
                "build": dist(|s| s.build), "layout": dist(|s| s.layout),
                "prepaint": dist(|s| s.prepaint), "paint": dist(|s| s.paint),
                "panes_build": dist(|s| s.panes_build), "sidebar_build": dist(|s| s.sidebar_build),
                "drawer_build": dist(|s| s.drawer_build),
            },
            "surface": surface, "samples": self.n, "missing": self.n - shown.n,
            "paint_ms": Dist::of(self.paint), "render_ms": Dist::of(self.render),
            "observed_ms": shown, "under_10": under_10, "over_100": over_100,
        })
    }
}

impl Log {
    pub fn paint(&mut self, now: Instant, render_us: u64, stages: Stages) {
        self.terminal.paint(now, render_us, stages);
        self.compose.paint(now, render_us, stages);
    }

    pub fn tick(&mut self, now: Instant, shown: Option<Instant>, quit: bool) {
        for (surface, batch) in [("terminal", &mut self.terminal), ("compose", &mut self.compose)] {
            if !quit {
                batch.observe(now, shown);
            }
            if batch.since.is_some_and(|start| quit || now.duration_since(start) >= PERIOD && batch.pending.is_none()) {
                crate::event_log::event("typing_frames", std::mem::take(batch).summary(surface));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_show_in_the_paint_millisecond_cannot_be_timed_before_paint() {
        let t = Instant::now();
        let mut s = Samples::default();
        s.input(t);
        s.paint(t + Duration::from_micros(6200), 1200, Stages::default());
        s.observe(t + Duration::from_millis(16), Some(t + Duration::from_millis(6)));
        assert_eq!(s.shown, [6200]);
    }

    #[test]
    fn first_paint_and_subsequent_gpu_time_only() {
        let t = Instant::now();
        let at = |ms| t + Duration::from_millis(ms);
        let mut s = Samples::default();
        s.input(t);
        s.input(at(3));
        s.paint(at(8), 2000, Stages { layout: 500, ..Stages::default() });
        s.paint(at(12), 3000, Stages::default());
        s.observe(at(15), Some(at(7)));
        s.observe(at(120), Some(at(112)));
        s.input(at(130));
        s.observe(at(1200), Some(at(1190)));
        let row = s.summary("terminal");
        assert_eq!(row["samples"], 2);
        assert_eq!(row["paint_ms"]["max"], 8.);
        assert_eq!(row["render_ms"]["max"], 2.);
        assert_eq!(row["stages_ms"]["layout"]["n"], 1);
        assert_eq!(row["stages_ms"]["layout"]["max"], 0.5);
        assert_eq!(row["observed_ms"]["max"], 112.);
        assert_eq!(row["over_100"], 1);
        assert_eq!(row["missing"], 1);
    }
}
