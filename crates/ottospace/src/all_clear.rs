//! "All clear": the user's answer left nothing that needs them (`Wins::clears`). One neon sweep
//! crosses the status bar, which then says so for a moment. Under Reduce Motion the words alone.

use std::time::Duration;

use gpui::{Div, Window, div, linear_color_stop, linear_gradient, prelude::*, px, relative};
use ottospace_core::model::overlay::slide;
use ottospace_core::motion::Anim;
use ottospace_core::theme;

use crate::look::rgb;
use crate::motion::Clock;
use crate::{Workspace, dial};

/// The whole, then its sweep and its words' way in and out, in milliseconds.
const LASTS: f32 = 2400.;
const SWEEP: f32 = 650.;
const IN: (f32, f32) = (160., 320.);
const OUT: f32 = 400.;
/// The sweep's tail, a share of the bar, and its colours from the tail to the head.
const TAIL: f32 = 0.4;
const NEON: [u32; 3] = [0xa45cff, 0xff2e97, 0xffb03a];
const INK: u32 = 0x22e6ff;

#[derive(Default)]
pub(crate) struct AllClear {
    /// The last of `Wins::clears` shown.
    seen: u64,
    clock: Option<Clock>,
    /// Milliseconds in, this frame. `None`: not playing.
    at: Option<f32>,
}

impl AllClear {
    /// How far the words show, 0 to 1. `None`: not said.
    fn words(&self) -> Option<f32> {
        let at = self.at?;
        Some(((at - IN.0) / (IN.1 - IN.0)).min((LASTS - at) / OUT).clamp(0., 1.))
    }
}

impl Workspace {
    /// Once a frame, before the status bar.
    pub(crate) fn all_clear_step(&mut self, window: &Window) {
        let clears = self.model.wins.clears;
        if self.all_clear.seen != clears {
            self.all_clear.seen = clears;
            let mut clock = Clock::new(Anim::AllClear, None, Duration::from_secs_f32(LASTS / 1000.)).fades();
            clock.begin(std::time::Instant::now());
            self.all_clear.clock = Some(clock);
        }
        // Something needs the user again: it is not.
        if self.all_clear.clock.is_some() && self.model.waiting_on_user() > 0 {
            self.all_clear.clock = None;
        }
        self.all_clear.at = self.all_clear.clock.as_mut().and_then(|clock| clock.frame(window)).map(|s| s * LASTS);
        if self.all_clear.at.is_none() {
            self.all_clear.clock = None;
        }
    }

    /// `✓ all clear`, over the agents' count and no wider a segment: nothing on the bar moves for it.
    pub(crate) fn all_clear_words(&self) -> Option<Div> {
        let alpha = self.all_clear.words()?;
        // At least as wide as the count, so none of it shows beside the words.
        let over = div().absolute().right_0().min_w_full().flex().justify_end().whitespace_nowrap().pl(px(6.));
        // The neon is not read on a light ground.
        let ink = if crate::look::theme().is_light() { crate::look::hex(theme::PRIMARY) } else { INK };
        let over = over.bg(rgb(theme::BACKGROUND)).text_color(rgb(ink)).opacity(alpha);
        Some(over.child("✓ all clear"))
    }

    /// The sweep over the bar, left to right, its top edge the brightest.
    pub(crate) fn all_clear_sweep(&self) -> Option<Div> {
        let share = self.all_clear.at.filter(|_| !dial::calm()).map(|at| at / SWEEP).filter(|share| *share < 1.)?;
        let head = slide(share, 1.) * (1. + TAIL);
        let fade = ((1. - share) / 0.2).min(1.);
        let part = |from: f32, wide: f32, a: gpui::Hsla, b: gpui::Hsla| {
            let bg = linear_gradient(90., linear_color_stop(a, 0.), linear_color_stop(b, 1.));
            div().absolute().top_0().h_full().left(relative(head - TAIL + from * TAIL)).w(relative(wide * TAIL)).bg(bg)
        };
        let band = |alpha: f32| {
            let [tail, middle, front] = NEON.map(|hue| gpui::Hsla::from(rgb(hue)).opacity(alpha));
            div()
                .absolute()
                .left_0()
                .right_0()
                .top_0()
                .child(part(0., 0.5, tail.opacity(0.), tail))
                .child(part(0.5, 0.3, tail, middle))
                .child(part(0.8, 0.2, middle, front))
        };
        let sweep = div().absolute().inset_0().overflow_hidden();
        Some(sweep.child(band(0.22 * fade).h_full()).child(band(fade).h(px(2.))))
    }
}
