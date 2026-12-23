//! A pane opened or closed: the edge between them slides (`layout::Cover`). The panes are laid out as
//! they stay from the first frame, so text wraps once, a page is not stretched and the next key
//! works; what the edge has not passed is covered, drawn only.

use std::time::{Duration, Instant};

use gpui::{Div, Window, div, prelude::*, px, relative, rgb};
use ottospace_core::Kind;
use ottospace_core::layout::{Cover, Dir, Node, PANE_SLIDE_MS, Rect};
use ottospace_core::model::overlay::slide;
use ottospace_core::motion::Anim;

use crate::motion::Clock;
use crate::{Workspace, theme};

#[derive(Default)]
pub(crate) struct PaneSlide {
    /// The tab last drawn and its panes: another tab's never slide.
    drawn: Option<(u32, Node)>,
    now: Option<(Cover, Clock)>,
}

impl Workspace {
    /// Once a frame, over the panes: what the sliding edge has not passed. `away`: no panes are drawn.
    pub(crate) fn pane_cover(&mut self, away: bool, window: &Window) -> Option<Div> {
        let tab = self.model.tabs.get(self.model.active)?.id;
        let tree = self.model.layout.as_ref().filter(|_| !away);
        let was = self.pane_slide.drawn.as_ref();
        if was.map(|(tab, tree)| (*tab, tree)) != tree.map(|tree| (tab, tree)) {
            let cover = was.zip(tree).filter(|((of, _), _)| *of == tab).and_then(|((_, was), now)| now.slid_from(was));
            // A hosted window moves by itself, above ours: nothing slides beside it.
            let cover = cover.filter(|cover| !tree.is_some_and(|tree| self.hosts_under(tree, cover.rect)));
            self.pane_slide.drawn = tree.map(|tree| (tab, tree.clone()));
            self.pane_slide.now = cover.map(|cover| {
                let mut clock = Clock::new(Anim::PaneSlide, None, Duration::from_secs_f32(PANE_SLIDE_MS / 1000.));
                clock.begin(Instant::now());
                (cover, clock)
            });
        }
        let (cover, clock) = self.pane_slide.now.as_mut()?;
        let Some(share) = clock.frame(window) else {
            self.pane_slide.now = None;
            return None;
        };
        let share = slide(share, 1.);
        let Rect { x, y, w, h } = cover.at(share);
        // The edge that moves, lit: fading as it comes to rest.
        let edge = div().absolute().bg(rgb(theme::PRIMARY)).opacity(1. - share);
        let edge = match cover.onto {
            Dir::Left => edge.right_0().top_0().h_full().w(px(2.)),
            Dir::Right => edge.left_0().top_0().h_full().w(px(2.)),
            Dir::Up => edge.bottom_0().left_0().w_full().h(px(2.)),
            Dir::Down => edge.top_0().left_0().w_full().h(px(2.)),
        };
        let cover = div().absolute().left(relative(x)).top(relative(y)).w(relative(w)).h(relative(h));
        Some(cover.bg(rgb(theme::BACKGROUND)).child(edge))
    }

    /// Whether a pane of an app's window lies in `rect` of the tab.
    fn hosts_under(&self, tree: &Node, rect: Rect) -> bool {
        let whole = Rect { x: 0., y: 0., w: 1., h: 1. };
        let over = |r: Rect| {
            r.x < rect.x + rect.w - 0.001
                && rect.x < r.x + r.w - 0.001
                && r.y < rect.y + rect.h - 0.001
                && rect.y < r.y + r.h - 0.001
        };
        let app = |id| self.model.pane(id).is_some_and(|pane| matches!(pane.kind, Kind::App { .. }));
        tree.rects(whole).into_iter().any(|(id, r)| over(r) && app(id))
    }
}
