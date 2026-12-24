//! A pane opened or closed: the edge between them slides (`layout::Cover`). The panes are laid out as
//! they stay from the first frame, so text wraps once, a page is not stretched and the next key
//! works; what the edge has not passed is not painted yet.

use gpui::{
    AnyElement, App, Bounds, ContentMask, Div, Element, ElementId, GlobalElementId, InspectorElementId, IntoElement,
    LayoutId, Pixels, Window, div, point, prelude::*, px, relative, size,
};
use ottospace_core::layout::{Cover, Dir, Node, PANE_SLIDE_MS, Rect};
use ottospace_core::motion::Anim;
use ottospace_core::{Kind, PaneId};

use crate::look::rgb;
use crate::motion::Ease;
use crate::{Workspace, theme};

#[derive(Default)]
pub(crate) struct PaneSlide {
    /// The tab last drawn, its panes, and whether they slide: another tab's never do.
    drawn: Option<(u32, Node, bool)>,
    now: Option<Sliding>,
}

struct Sliding {
    cover: Cover,
    pane: u32,
    /// As last drawn.
    share: f32,
    ease: Ease,
}

impl Workspace {
    /// Once a frame, before the panes: the sliding edge's line, over them. `away`: no panes are drawn.
    pub(crate) fn pane_edge(&mut self, away: bool, window: &Window) -> Option<Div> {
        let tree = self.model.layout.as_ref().filter(|_| !away);
        let tab = self.model.tabs.get(self.model.active).map(|tab| tab.id);
        let slides = tree.is_some_and(|tree| self.panes_slide(tree));
        let was = self.pane_slide.drawn.as_ref();
        if was.map(|(tab, tree, slides)| (*tab, tree, *slides)) != tab.zip(tree).map(|(tab, tree)| (tab, tree, slides))
        {
            let slid = was.zip(tree).filter(|((of, _, slid), _)| Some(*of) == tab && *slid && slides);
            let slid = slid.and_then(|((_, was, _), now)| now.slid_from(was).map(|slid| (slid, now)));
            // Gone from view but not closed: dropped into another's stack.
            let slid = slid.filter(|((_, id), now)| now.leaves().contains(id) || self.model.pane(*id).is_none());
            let next = slid.map(|((cover, pane), _)| {
                // The same pane closed as it opens: the edge goes back from where it is.
                let turned = self.pane_slide.now.take().filter(|now| now.pane == pane && now.cover.rect == cover.rect);
                let (from, mut ease) = turned.map_or_else(Default::default, |now| (1. - now.share, now.ease));
                ease.go(Anim::PaneSlide, from, PANE_SLIDE_MS);
                Sliding { cover, pane, share: from, ease }
            });
            self.pane_slide.drawn = tab.zip(tree).map(|(tab, tree)| (tab, tree.clone(), slides));
            self.pane_slide.now = next;
        }
        let now = self.pane_slide.now.as_mut()?;
        let (share, moves) = now.ease.frame(1., window);
        if !moves {
            self.pane_slide.now = None;
            return None;
        }
        now.share = share;
        // The edge that moves, lit: fading as it comes to rest.
        let Rect { x, y, w, h } = now.cover.at(share);
        let edge = div().absolute().bg(rgb(theme::PRIMARY)).opacity(1. - share);
        Some(match now.cover.onto {
            Dir::Left => edge.left(relative(x + w)).top(relative(y)).h(relative(h)).w(px(2.)),
            Dir::Right => edge.left(relative(x)).top(relative(y)).h(relative(h)).w(px(2.)),
            Dir::Up => edge.top(relative(y + h)).left(relative(x)).w(relative(w)).h(px(2.)),
            Dir::Down => edge.top(relative(y)).left(relative(x)).w(relative(w)).h(px(2.)),
        })
    }

    /// Pane `id`, drawn as far as the edge has passed: past it, what lies behind the panes (the city).
    pub(crate) fn pane_revealed(&self, id: PaneId, pane: AnyElement) -> AnyElement {
        let whole = Rect { x: 0., y: 0., w: 1., h: 1. };
        let at = || self.model.layout.as_ref()?.rects(whole).into_iter().find(|(leaf, _)| *leaf == id);
        let Some((now, (_, r))) = self.pane_slide.now.as_ref().and_then(|now| Some((now, at()?))) else { return pane };
        let shows = now.cover.leaves(r, now.share);
        if shows == r || r.w <= 0. || r.h <= 0. {
            return pane;
        }
        let shows = Rect { x: (shows.x - r.x) / r.w, y: (shows.y - r.y) / r.h, w: shows.w / r.w, h: shows.h / r.h };
        Revealed { pane, shows }.into_any_element()
    }

    /// Whether this tab's panes slide: not beside an app's window, which macOS moves at once, nor
    /// zoomed out.
    fn panes_slide(&self, tree: &Node) -> bool {
        let app = |id| self.model.pane(id).is_some_and(|pane| matches!(pane.kind, Kind::App { .. }));
        self.model.zoom.is_none() && !tree.leaves().into_iter().any(app)
    }
}

/// `pane` at its own size, only `shows` of it (shares of it) painted: it takes clicks as if whole.
struct Revealed {
    pane: AnyElement,
    shows: Rect,
}

impl IntoElement for Revealed {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for Revealed {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.pane.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.pane.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let Rect { x, y, w, h } = self.shows;
        let origin = bounds.origin + point(bounds.size.width * x, bounds.size.height * y);
        let bounds = Bounds { origin, size: size(bounds.size.width * w, bounds.size.height * h) };
        window.with_content_mask(Some(ContentMask { bounds }), |window| self.pane.paint(window, cx));
    }
}
