//! A surge in the shell: over the side rail's display, round each window a saved layout kept; and round a
//! window in no pane as a task's agent takes it, in the task's colour.
//! Where each part is at a moment is the core's (`ottospace_core::surge`). It takes no click.

use std::time::{Duration, Instant};

use gpui::{AnyElement, Bounds, Hsla, PathBuilder, Pixels, Point, Window, canvas, fill, point, prelude::*, px, size};
use ottospace_core::ax::Frame;
use ottospace_core::motion::Anim;
use ottospace_core::surge::{self, END_MS};
use ottospace_core::theme;

use crate::dial::{colour, stroke};
use crate::motion::Clock;

/// Its panel opens meanwhile.
const OPENS: Duration = Duration::from_millis(60);
/// The border is drawn this far in: a window at the display's edge shows it too.
const IN: f32 = 3.;

pub(crate) struct Surge {
    /// The display it is drawn over.
    pub(crate) over: Frame,
    /// Each window's left, top, width and height, as shares of that.
    windows: Vec<[f32; 4]>,
    clock: Clock,
    hue: Hsla,
}

impl Surge {
    pub(crate) fn new(over: Frame, windows: &[Frame], hue: Hsla) -> Self {
        let mut clock = Clock::new(Anim::Surge, None, Duration::from_secs_f32(END_MS / 1000.)).fades();
        clock.begin(Instant::now() + OPENS);
        Surge { over, windows: windows.iter().map(|f| f.share(over)).collect(), clock, hue }
    }

    /// It has played, drawn or not.
    pub(crate) fn over(&mut self) -> bool {
        self.clock.step(Instant::now(), crate::dial::calm()).is_none()
    }

    /// Its frame now; asks for the next.
    pub(crate) fn view(&mut self, window: &Window) -> Option<AnyElement> {
        let t = self.clock.frame(window)? * END_MS;
        let (windows, calm, hue) = (self.windows.clone(), crate::dial::calm(), self.hue);
        let paint = move |bounds: Bounds<Pixels>, _: (), window: &mut Window, _: &mut gpui::App| {
            for [x, y, w, h] in &windows {
                let (across, down) = (bounds.size.width, bounds.size.height);
                let at = bounds.origin + point(across * *x + px(IN), down * *y + px(IN));
                let (w, h) = (f32::from(across * *w) - 2. * IN, f32::from(down * *h) - 2. * IN);
                if let Some(frame) = surge::frame(t, (w, h), calm) {
                    paint_surge(&frame, Bounds::new(at, size(px(w), px(h))), hue, window);
                }
            }
        };
        Some(canvas(|_, _, _| {}, paint).absolute().size_full().into_any_element())
    }
}

fn line(width: f32, from: Point<Pixels>, points: &[surge::Point]) -> PathBuilder {
    let mut path = PathBuilder::stroke(px(width));
    for (i, (x, y)) in points.iter().enumerate() {
        let to = from + point(px(*x), px(*y));
        if i == 0 { path.move_to(to) } else { path.line_to(to) }
    }
    path
}

fn paint_surge(frame: &surge::Frame, at: Bounds<Pixels>, hue: Hsla, window: &mut Window) {
    let white = colour(theme::TEXT);
    window.paint_quad(fill(at, hue.opacity(0.16 * frame.flash)));
    // Its glow, widest and faintest first, then the line itself.
    for (width, alpha) in [(22., 0.08), (12., 0.16), (6., 0.3), (2.5, 1.)] {
        for lit in &frame.lit {
            stroke(window, line(width, at.origin, lit), hue.opacity(alpha * frame.alpha));
        }
    }
    for lit in frame.lit.iter().filter(|_| frame.flash > 0.) {
        stroke(window, line(3., at.origin, lit), white.opacity(0.9 * frame.flash));
    }
    for bolt in frame.bolts.iter().filter(|bolt| bolt.len() > 1) {
        stroke(window, line(6., at.origin, bolt), hue.opacity(0.45));
        stroke(window, line(1.75, at.origin, bolt), white.opacity(0.95));
    }
}
