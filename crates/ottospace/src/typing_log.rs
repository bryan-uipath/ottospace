//! Workspace frame costs by sidebar and ordinary typing to the next workspace paint and the next observed GPU timestamp.
//! Neither proves the frame contains the echo.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use ottospace_core::Section;
use ottospace_core::typing::{Dist, frame_times};
use serde_json::{Value, json};

const PERIOD: Duration = Duration::from_secs(300);
const TIMEOUT: Duration = Duration::from_secs(1);

/// The first root child timestamps the start of prepaint and paint. The last ends the sample.
pub(crate) struct Frame {
    pub sidebar: Option<Section>,
    pub start: Instant,
    pub built: Cell<Instant>,
    pub prepaint: Cell<Instant>,
    pub paint: Cell<Instant>,
    pub trace_us: u64,
    pub web_us: u64,
    pub chat_us: u64,
    pub compose_us: u64,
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
    trace_start: u64,
    web_sync: u64,
    chat_sync: u64,
    compose_sync: u64,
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
            trace_start: self.trace_us,
            web_sync: self.web_us,
            chat_sync: self.chat_us,
            compose_sync: self.compose_us,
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
    since: Option<Instant>,
    frames: BTreeMap<&'static str, Frames>,
    writer: Option<crate::event_log::writer::Writer<Report>>,
}

/// Bounded even when an animation runs for the entire five minutes.
#[derive(Default)]
struct Frames {
    n: u64,
    total: u64,
    layout: u64,
    layout_max: u64,
    max: u64,
    slowest: Stages,
    over_10: u64,
    over_16: u64,
    over_33: u64,
    over_100: u64,
}

impl Frames {
    fn add(&mut self, us: u64, stages: Stages) {
        self.n += 1;
        self.total += us;
        self.layout += stages.layout;
        self.layout_max = self.layout_max.max(stages.layout);
        if us > self.max {
            self.max = us;
            self.slowest = stages;
        }
        self.over_10 += u64::from(us > 10_000);
        self.over_16 += u64::from(us > 16_000);
        self.over_33 += u64::from(us > 33_000);
        self.over_100 += u64::from(us > 100_000);
    }

    fn summary(&self, sidebar: &str) -> Value {
        let ms = |us: u64| us as f64 / 1000.;
        json!({
            "sidebar": sidebar, "frames": self.n,
            "mean_ms": ms(self.total) / self.n as f64, "max_ms": ms(self.max),
            "layout_mean_ms": ms(self.layout) / self.n as f64, "layout_max_ms": ms(self.layout_max),
            "over_10": self.over_10, "over_16": self.over_16, "over_33": self.over_33, "over_100": self.over_100,
            "slowest_us": self.slowest,
        })
    }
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
                "trace_start": dist(|s| s.trace_start), "web_sync": dist(|s| s.web_sync),
                "chat_sync": dist(|s| s.chat_sync), "compose_sync": dist(|s| s.compose_sync),
                "panes_build": dist(|s| s.panes_build), "sidebar_build": dist(|s| s.sidebar_build),
                "drawer_build": dist(|s| s.drawer_build),
            },
            "surface": surface, "samples": self.n, "missing": self.n - shown.n,
            "paint_ms": Dist::of(self.paint), "render_ms": Dist::of(self.render),
            "observed_ms": shown, "under_10": under_10, "over_100": over_100,
        })
    }
}

enum Report {
    Workspace(&'static str, Frames),
    Typing(&'static str, Samples),
}

impl Report {
    fn write(self) -> std::io::Result<()> {
        match self {
            Self::Workspace(sidebar, frames) => crate::event_log::event("workspace_frames", frames.summary(sidebar)),
            Self::Typing(surface, batch) => crate::event_log::event("typing_frames", batch.summary(surface)),
        }
        Ok(())
    }
}

impl Log {
    pub fn paint(&mut self, now: Instant, render_us: u64, stages: Stages, sidebar: Option<Section>) {
        self.since.get_or_insert(now);
        self.frames.entry(sidebar.map_or("closed", Section::name)).or_default().add(render_us, stages);
        self.terminal.paint(now, render_us, stages);
        self.compose.paint(now, render_us, stages);
    }

    pub fn tick(&mut self, now: Instant, shown: Option<Instant>, quit: bool) {
        let mut report = |row| {
            self.writer
                .get_or_insert_with(|| crate::event_log::writer::Writer::start("frame metrics", 64, Report::write))
                .push(row);
        };
        if self.since.is_some_and(|start| quit || now.duration_since(start) >= PERIOD) {
            self.since = None;
            for (sidebar, frames) in std::mem::take(&mut self.frames) {
                report(Report::Workspace(sidebar, frames));
            }
        }
        for (surface, batch) in [("terminal", &mut self.terminal), ("compose", &mut self.compose)] {
            if !quit {
                batch.observe(now, shown);
            }
            if batch.since.is_some_and(|start| quit || now.duration_since(start) >= PERIOD && batch.pending.is_none()) {
                report(Report::Typing(surface, std::mem::take(batch)));
            }
        }
        if quit && self.writer.as_ref().is_some_and(|writer| !writer.drain(Duration::from_secs(1))) {
            eprintln!("frame metrics did not drain on quit");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn periodic_reports_run_off_thread_and_quit_drains_partial_batches() {
        use std::sync::mpsc;
        let (tx, rx) = mpsc::channel();
        let caller = std::thread::current().id();
        let writer = crate::event_log::writer::Writer::start("test", 4, move |report| {
            assert_ne!(std::thread::current().id(), caller);
            if let Report::Workspace(sidebar, frames) = report {
                tx.send((sidebar, frames.n)).unwrap();
            }
            Ok(())
        });
        let mut log = Log { writer: Some(writer), ..Log::default() };
        let now = Instant::now();
        log.paint(now, 100, Stages::default(), None);
        log.tick(now + PERIOD, None, false);
        assert_eq!(rx.recv_timeout(Duration::from_secs(1)).unwrap(), ("closed", 1));
        log.paint(now + PERIOD, 200, Stages::default(), Some(Section::Tasks));
        log.tick(now + PERIOD, None, true);
        assert_eq!(rx.try_recv().unwrap(), ("tasks", 1));
    }

    #[test]
    fn frames_without_typing_keep_the_slowest_breakdown_per_sidebar() {
        let mut log = Log::default();
        let now = Instant::now();
        let tasks = Some(Section::Tasks);
        log.paint(now, 110_000, Stages { layout: 5_000, ..Stages::default() }, tasks);
        log.paint(now, 10_000, Stages { layout: 7_000, ..Stages::default() }, tasks);
        log.paint(now, 800, Stages::default(), None);
        let summary = log.frames["tasks"].summary("tasks");
        assert_eq!(summary["mean_ms"], 60.);
        assert_eq!(summary["layout_mean_ms"], 6.);
        assert_eq!(summary["layout_max_ms"], 7.);
        assert_eq!(summary["slowest_us"]["layout"], 5000);
        for field in ["over_10", "over_16", "over_33", "over_100"] {
            assert_eq!(summary[field], 1);
        }
        assert_eq!(log.frames["closed"].n, 1);
        assert_eq!(log.terminal.n, 0);
    }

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
