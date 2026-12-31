//! The app's notices, drawn as cards of the toast (`toast`): the window's bottom right, over the
//! panes, taking no room. Which notices show, in what order, their level and who may dismiss one
//! are the core's (`ottospace_core::notice`). While a live app's window is in front, over the
//! panes, each card is drawn in a floating panel of its own above it (`float_panel`), at the same
//! place: a click between two cards is the app's.

use std::cell::Cell;
use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, Bounds, ClickEvent, Context, Div, SharedString, Stateful, Window, div, point, prelude::*, px, size,
};
use ottospace_core::ax::Frame;
use ottospace_core::model::{Action, Origin};
use ottospace_core::motion::Anim;
use ottospace_core::notice::{self, Kind, Notice, Offer};
use ottospace_core::row_menu::MenuOf;

use ottospace_mac::recovery::to_frame;

use crate::motion::Ease;
use crate::{Mark, STATUS_BAR, Workspace, ax, calendar, float_panel, mark, on_screen, toast, ui};

/// A card's click handler.
type Click = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// The toast as it moves: in or gone, and how far it has got.
#[derive(Default)]
pub(crate) struct Toast {
    open: bool,
    going: Ease,
    /// How far in it is this frame: 0 gone, 1 at rest.
    shown: f32,
    /// Its cards and how many more. Kept while it goes: it still shows them.
    last: (Vec<Notice>, usize),
    /// Frames asked for because it moves (the state's `counts.toast_frames`, test runs).
    pub(crate) frames: u64,
    /// Where the window last placed it: `[bottom, right, room]` (`toast::places`).
    at: Cell<Option<[f32; 3]>>,
    /// The card the pointer is over: it shows its whole text.
    hover: Option<Notice>,
    /// The time each card has left; how much was left at the last look, and whether it runs (`Bar`);
    /// and when that look was.
    clocks: notice::Clocks,
    bars: Vec<Bar>,
    looked: Option<Instant>,
    /// A card came, or the pointer came on one or left it: their time is looked at now, so a bar
    /// starts, stops, or goes on, there.
    pub(crate) look_now: bool,
    /// Each card's place's.
    paces: [toast::Pace; notice::CARDS],
    /// What the floating panels last drew (the cards, how many more, the one pointed at), and
    /// where each lies in the window.
    in_panel: ((Vec<Notice>, usize), Option<Notice>, Vec<Bar>),
    panel_at: Vec<[f32; 4]>,
}

/// A card, how much of its time is left (1 to 0), and whether that runs.
type Bar = (Notice, f32, bool);

/// Whether `card` is the card that said `drawn`. A meeting's line ages ("started 1m ago")
/// between frames: its card is still the meeting's.
fn same(card: &Notice, drawn: &Notice) -> bool {
    card == drawn || (card.kind == Kind::Meeting && drawn.kind == Kind::Meeting)
}

/// The rect around `rects`, `[x, y, w, h]` each. None: there are none.
fn around(rects: impl IntoIterator<Item = [f64; 4]>) -> Option<[f64; 4]> {
    let join = |a: [f64; 4], b: [f64; 4]| {
        let (x, y) = (a[0].min(b[0]), a[1].min(b[1]));
        [x, y, (a[0] + a[2]).max(b[0] + b[2]) - x, (a[1] + a[3]).max(b[1] + b[3]) - y]
    };
    rects.into_iter().reduce(join)
}

/// ottospace's window is on the Space in front.
fn here(window: &Window) -> bool {
    // SAFETY: GPUI's own view, on the main thread.
    crate::ns_view(window).is_some_and(|view| unsafe { ottospace_mac::window::on_active_space(view) })
}

impl Toast {
    /// It is coming in or going: not at rest.
    pub(crate) fn moves(&self) -> bool {
        self.shown != if self.open { 1. } else { 0. }
    }

    /// Frames the bars asked for (the state's `counts.toast_bar_frames`, test runs).
    pub(crate) fn bar_frames(&self) -> u64 {
        self.paces.iter().map(|pace| pace.frames.get()).sum()
    }

    /// When a card's time is next looked at. None: none runs.
    pub(crate) fn next_look(&self) -> Option<Instant> {
        self.bars.iter().any(|(.., runs)| *runs).then(|| Instant::now() + Duration::from_millis(notice::BAR_MS))
    }
}

/// `settings.json`'s path, as an action says it.
fn settings_path() -> Option<String> {
    Some(crate::config::settings_path()?.to_string_lossy().into_owned())
}

impl Workspace {
    /// Every notice there is to show, newest and most pressing first: a meeting that started,
    /// `line` (the last step that failed), the user's `config.ts` failed or reloaded, what is not saved, starts refused, a workspace's change offered
    /// back, what a step did, the settings' line, a problem found at start, a key not registered, the editor's note.
    fn notices(&self, line: Option<Notice>) -> Vec<Notice> {
        let said = |kind: Kind, text: Option<String>| text.map(|text| Notice { kind, text });
        let unsaved = self.unsaved.clone().or(self.kept_marks.unsaved.clone());
        let unsaved = unsaved.or(self.kept_layout.unsaved.clone());
        let told = self.told.as_ref().map(|(text, _)| text.clone());
        // One line of all that was found at start: none hides another.
        let start = [&self.notice, &self.kept_marks.notice, &self.kept_layout.notice];
        let start: Vec<String> = start.into_iter().flatten().cloned().collect();
        let start = (!start.is_empty()).then(|| start.join(" · "));
        let meeting = self.model.calendar.banner_line(crate::now_ms()).map(|(_, line, _)| format!("Meeting: {line}"));
        let all = [
            said(Kind::Meeting, meeting),
            line,
            said(Kind::ConfigTs, self.config_ts.failure()),
            self.model.config_ts_reloaded().map(|(card, _)| card),
            said(Kind::Unsaved, unsaved),
            self.model.unstarted_notice(),
            self.model.workbooks.notice(),
            self.model.done_notice(),
            self.model.archived_notice(),
            said(Kind::Told, told),
            said(self.model.settings_kind(), self.model.settings_line()),
            said(Kind::Start, start),
            said(Kind::Keys, self.key_notice.clone()),
            said(Kind::Editor, self.model.editor_note().map(str::to_string)),
        ];
        all.into_iter().flatten().collect()
    }

    /// The notices not dismissed, each with which saying of it this is: a step's line by its count,
    /// what a step did, an Undo and the editor's note by when, a meeting's by its id. The others are one until
    /// they say something else.
    fn notices_said(&self) -> Vec<notice::Said> {
        let held = self.held_now();
        let told = self.told.as_ref().map_or(0, |(_, at)| BuildHasherDefault::<DefaultHasher>::default().hash_one(at));
        let all = self.notices(held.said).into_iter().filter(|notice| !self.model.notice_hidden.contains(notice));
        all.map(|notice| {
            let which = match notice.kind {
                Kind::Failed | Kind::Refused => held.count,
                Kind::Told => told,
                Kind::Undo | Kind::Editor => self.model.notice_which(&notice),
                Kind::ConfigTsReloaded => self.model.config_ts_reloaded().map_or(0, |(_, which)| which),
                Kind::Meeting => self.meeting_shown(&notice).map_or(0, |(id, _)| id),
                _ => 0,
            };
            (notice, which)
        })
        .collect()
    }

    /// Each `notice::BAR_MS`, and as the pointer comes on a card or leaves it: a card's time runs
    /// while it can be read (on show, not pointed at, ottospace or the live app in front on this
    /// Space, no Curtain); one whose time is up goes.
    pub(crate) fn run_notice_clocks(&mut self, window: &Window, cx: &mut Context<Self>) {
        let live = self.model.live.and_then(|pane| self.hosted.get(&pane));
        // A test run's window is never in front.
        let front = window.is_window_active()
            || live.is_some_and(|h| ax::is_active(h.pid)) && here(window)
            || std::env::var_os("OTTOSPACE_E2E").is_some();
        let front = front && self.model.curtain.is_none();
        self.log_notices();
        let (said, cards) = (self.notices_said(), self.notice_stack().0);
        let hover = self.toast.hover.clone();
        let runs =
            |notice: &Notice, cards: &[Notice]| front && hover.as_ref() != Some(notice) && cards.contains(notice);
        let at = crate::loop_ms();
        let over = self.toast.clocks.look(&said, |notice| runs(notice, &cards), at);
        let went = !over.is_empty();
        for Notice { kind, text } in over {
            self.dispatch(Action::NoticeDismiss { notice: kind, text }, Origin::System, window, cx);
        }
        let (cards, now) = (self.notice_stack().0, crate::now_ms());
        // One that takes a place now runs from now, as its bar does.
        if went {
            self.toast.clocks.look(&self.notices_said(), |notice| runs(notice, &cards), at);
        }
        let left = |card: &Notice| self.toast.clocks.left(card).or_else(|| self.model.undo_left(card, now));
        // An Undo's time runs whatever is in front.
        let bar = |card: &Notice| Some((card.clone(), left(card)?, card.kind == Kind::Undo || runs(card, &cards)));
        let mut bars: Vec<Bar> = cards.iter().filter_map(bar).collect();
        // A card on its way out keeps its bar as it is drawn.
        let looked = Instant::now();
        let going = self.toast.last.0.iter().filter(|card| !cards.contains(card));
        bars.extend(going.filter_map(|card| Some((card.clone(), self.bar(card)?.on(looked), false))));
        self.toast.looked = Some(looked);
        if bars != self.toast.bars {
            self.toast.bars = bars;
            cx.notify();
        }
    }

    /// The notices that came are logged: after each step, so one replaced at once is kept too, and at each look.
    pub(crate) fn log_notices(&mut self) {
        let said = self.notices_said();
        for notice in self.toast.clocks.came(&said) {
            self.toast.look_now = true;
            // Said again: its bar is whole again.
            self.toast.bars.retain(|(card, ..)| *card != notice);
            self.model.update(Action::NoticeSaid { notice, at: crate::now_ms() }.sent_by(Origin::System));
        }
    }

    /// The past notices' menu, over the bell. `keys`: from the palette, so the keys are on its first row.
    pub(crate) fn show_notices(&mut self, keys: bool, window: &Window, cx: &mut Context<Self>) {
        self.open_row_menu(MenuOf::Notices, keys, window, cx);
        cx.notify();
    }

    /// "+N more": a click opens the past notices, which hold those too.
    fn more(&self, more: usize, panel: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let show = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            // From a panel over a live app: the menu is ottospace's own, under the app until it is left.
            if panel {
                this.return_to_ottospace(window, cx);
            }
            this.show_notices(false, window, cx)
        };
        let label = (!panel).then(|| self.controls.mark("toast:more"));
        toast::more_label(more).children(label).on_click(self.card_click(panel, show, cx))
    }

    /// `card`'s time left, as its bar shows it. None: it does not go by itself.
    fn bar(&self, card: &Notice) -> Option<toast::Left> {
        let whole = Duration::from_millis(card.kind.bar_ms()?);
        let seen = self.toast.bars.iter().find(|(held, ..)| held == card);
        // Whole until first looked at.
        let (share, runs) = seen.map_or((1., false), |(_, left, runs)| (*left, *runs));
        // Under Reduce Motion it moves only at a look.
        let over = (runs && !crate::dial::calm()).then_some(whole);
        Some(toast::Left { share, at: self.toast.looked.unwrap_or_else(Instant::now), over })
    }

    /// The toast's top card, if any. Of the last step's line, what the toast holds: a
    /// client's answer is not on it, also mid-request, before `swap_origin` settles it.
    pub(crate) fn notice_shown(&self) -> Option<Notice> {
        notice::shown(&self.toast_notices(), &self.model.notice_hidden)
    }

    /// The last step's line, whoever's: why a move did nothing (`Effect::Notice`) is a warning, any other failure
    /// an error.
    pub(crate) fn error_line(&self) -> Option<Notice> {
        let refused = self.error.is_some() && self.error == self.refused;
        let kind = if refused { Kind::Refused } else { Kind::Failed };
        self.error.clone().map(|text| Notice { kind, text })
    }

    /// The reply's `notice`: as the top card's, but with the last step's line whoever's it was, so
    /// a client reads why its own request did nothing.
    pub(crate) fn notice_replied(&self) -> Option<Notice> {
        let line = self.error_line();
        // A meeting does not cover a line the toast does not hold (why a client's step did nothing);
        // over the toast's own line it stands, as on the toast. Nor do starts refused before, or a config.ts that failed.
        let theirs = line.is_some() && line != self.held_now().said;
        let mut all = self.notices(line);
        all.retain(|n| {
            !theirs || !matches!(n.kind, Kind::Meeting | Kind::Unstarted | Kind::ConfigTs | Kind::ConfigTsReloaded)
        });
        notice::shown(&all, &self.model.notice_hidden)
    }

    /// The user dismissed a notice of `kind`: the slot that held it is empty.
    pub(crate) fn notice_dismissed(&mut self, kind: Kind) {
        match kind {
            Kind::Failed | Kind::Refused => {
                (self.error, self.error_seen, self.bar_line) = (None, (None, None), notice::Held::default());
            }
            Kind::Told => self.told = None,
            Kind::ConfigTs => self.config_ts.failed.clear(),
            // Said again by the next save that fails.
            Kind::Unsaved => {
                self.unsaved = None;
                self.kept_marks.unsaved = None;
                self.kept_layout.unsaved = None;
            }
            Kind::Keys => self.key_notice = None,
            _ => {}
        }
    }

    /// The toast's cards now, and how many more (`notice::stack`).
    pub(crate) fn notice_stack(&self) -> (Vec<Notice>, usize) {
        notice::stack(&self.toast_notices(), &self.model.notice_hidden)
    }

    /// The notices the toast takes: in zen, not those that wait.
    fn toast_notices(&self) -> Vec<Notice> {
        let mut all = self.notices(self.held_now().said);
        all.retain(|notice| self.model.zen.is_none() || !notice.kind.waits_in_zen());
        all
    }

    /// Esc: the top card goes. The core takes it from the user alone. False: no notice shows.
    pub(crate) fn dismiss_notice(&mut self, window: &Window, cx: &mut Context<Self>) -> bool {
        let Some(shown) = self.notice_shown() else { return false };
        self.dismiss_card(&shown, window, cx);
        true
    }

    /// × on the card that said `drawn`, if it is still there. A meeting's is the calendar's Dismiss.
    pub(crate) fn dismiss_card(&mut self, drawn: &Notice, window: &Window, cx: &mut Context<Self>) {
        if !self.card_there(drawn) {
            return;
        }
        let action = match self.meeting_shown(drawn) {
            Some((id, _)) => Action::CalendarDismiss { id },
            None => Action::NoticeDismiss { notice: drawn.kind, text: drawn.text.clone() },
        };
        self.dispatch(action, self.input, window, cx);
        // A closed workspace's offer ended: it goes now, not at the next tick.
        if drawn.kind == Kind::Undo {
            self.dispatch(Action::Tick { now: crate::now_ms() }, Origin::System, window, cx);
        }
        cx.notify();
    }

    /// Whether the card that said `drawn` is still in the toast.
    fn card_there(&self, drawn: &Notice) -> bool {
        self.notice_stack().0.iter().any(|card| same(card, drawn))
    }

    /// The meeting `shown` is about, if it is one: its id, and whether it has a link to join.
    fn meeting_shown(&self, shown: &Notice) -> Option<(u64, bool)> {
        let (id, _, link) = self.model.calendar.banner_line(crate::now_ms()).filter(|_| shown.kind == Kind::Meeting)?;
        Some((id, link))
    }

    /// Whether `card` is "Done · <task>" with its New task here: the task's workspace stays.
    pub(crate) fn offers_new_task(&self, card: &Notice) -> bool {
        self.model.done_notice().as_ref() == Some(card) && self.model.done_here()
    }

    /// What `shown` offers beside its text, and the action it takes: Join only for a link.
    pub(crate) fn notice_offer(&self, shown: &Notice) -> Option<(Offer, Action)> {
        match shown.kind.offer()? {
            Offer::OpenSettings => Some((Offer::OpenSettings, Action::EditSettings { file: settings_path()? })),
            // "Done · <task>"'s, else a workspace's.
            Offer::Undo if self.model.done_notice().as_ref() == Some(shown) => Some((Offer::Undo, Action::DoneUndo)),
            Offer::Undo if self.model.archived_notice().as_ref() == Some(shown) => {
                Some((Offer::Undo, Action::NoteUndo))
            }
            Offer::Undo if shown.kind == Kind::ConfigTsReloaded => {
                let undo = ottospace_core::model::config_ts::Step::Undo;
                Some((Offer::Undo, Action::ConfigTs(undo)))
            }
            Offer::Undo => Some((Offer::Undo, Action::WorkbookUndo)),
            Offer::Join => {
                let (id, link) = self.meeting_shown(shown)?;
                link.then_some((Offer::Join, Action::CalendarJoin { id }))
            }
        }
    }

    /// A click or label on `drawn`'s offer: taken only while that card is still there and offers
    /// it. An undo whose time is up takes nothing back, nor one that came since in its place.
    pub(crate) fn take_notice_offer(&mut self, drawn: &Notice, offer: Offer, window: &Window, cx: &mut Context<Self>) {
        self.tick_now();
        let there = self.card_there(drawn);
        let still = self.notice_offer(drawn).filter(|(now, _)| there && *now == offer);
        match still {
            // As ⌘,: the file is made first if it went meanwhile.
            Some((Offer::OpenSettings, _)) => self.edit_settings(window, cx),
            Some((_, action)) => drop(self.dispatch(action, self.input, window, cx)),
            None => {}
        }
        cx.notify();
    }

    /// "Dispatch to worker" on `drawn`, a settings problem still there: a task whose agent fixes the file.
    pub(crate) fn dispatch_settings(&mut self, drawn: &Notice, window: &Window, cx: &mut Context<Self>) {
        if drawn.kind != Kind::SettingsProblem || !self.card_there(drawn) {
            return;
        }
        if let Some(file) = settings_path() {
            self.dispatch(Action::SettingsDispatch { file }, self.input, window, cx);
        }
        cx.notify();
    }

    /// Whether the toast must be drawn again: a notice came, went, or says something else.
    pub(crate) fn notice_changed(&self) -> bool {
        let stack = self.notice_stack();
        !stack.0.is_empty() != self.toast.open || (!stack.0.is_empty() && stack != self.toast.last)
    }

    /// Once a frame, before it is drawn: how far in the toast is. It slides in and out, and asks
    /// for the next frame only while it moves; under Reduce Motion it is there at once.
    pub(crate) fn move_toast(&mut self, window: &Window) {
        let stack = self.notice_stack();
        let (open, toast) = (!stack.0.is_empty(), &mut self.toast);
        // A card that went is pointed at no more: no leave is told of it.
        toast.hover.take_if(|hover| !stack.0.iter().any(|card| same(card, hover)));
        if open != toast.open {
            toast.open = open;
            toast.going.go(Anim::Toast, toast.shown, notice::OPEN_MS);
        }
        let (shown, moves) = toast.going.frame(if open { 1. } else { 0. }, window);
        toast.shown = shown;
        toast.frames += u64::from(moves);
        if open {
            toast.last = stack;
        } else if toast.shown == 0. {
            toast.last = (Vec::new(), 0);
        }
    }

    /// The toast's cards: each a level glyph, the text (whole while pointed at), what it offers,
    /// and ×. `panel`: for the floating panels, whose clicks act in the main window, each card
    /// noted in its own panel's marks.
    fn toast_cards(&self, panel: bool, cx: &mut Context<Self>) -> Option<(Vec<toast::Card>, usize)> {
        let (shown, more) = self.toast.last.clone();
        // The panel shows them at rest; the window as far in as they are.
        if shown.is_empty() || (!panel && self.toast.shown == 0.) {
            return None;
        }
        let label = |id: String| (!panel).then(|| self.controls.mark(id));
        let cards = shown.into_iter().enumerate().map(|(at, notice)| {
            let marks = if panel { &self.toast_panels[at].marks } else { &self.marks };
            let offer = self.notice_offer(&notice).map(|(offer, _)| {
                let drawn = notice.clone();
                let take = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                    this.take_notice_offer(&drawn, offer, window, cx)
                };
                toast::button(("toast-offer", at), ui::Button::Secondary(offer.label().into()))
                    .child(mark(marks, Mark::ToastOffer(at)))
                    .children(label(format!("toast:{at}:offer")))
                    .on_click(self.card_click(panel, take, cx))
            });
            // "Done · <task>": a new task in its workspace, which stays.
            let new_task = self.offers_new_task(&notice).then(|| {
                let open =
                    |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| this.new_task_here(window, cx);
                toast::button(("toast-new-task", at), ui::Button::Secondary("New task here ⌘N".into()))
                    .child(mark(marks, Mark::ToastNewTask(at)))
                    .children(label(format!("toast:{at}:new-task")))
                    .on_click(self.card_click(panel, open, cx))
            });
            // Not on a card too narrow for both buttons and ×.
            let wide = self.toast.at.get().is_none_or(|[.., room]| toast::width(room) >= toast::TWO);
            let send = (notice.kind == Kind::SettingsProblem && wide).then(|| {
                let drawn = notice.clone();
                let send = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                    this.dispatch_settings(&drawn, window, cx)
                };
                toast::button(("toast-dispatch", at), ui::Button::Secondary("Dispatch to worker".into()))
                    .child(mark(marks, Mark::ToastDispatch(at)))
                    .children(label(format!("toast:{at}:dispatch")))
                    .on_click(self.card_click(panel, send, cx))
            });
            let drawn = notice.clone();
            let dismiss = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                this.dismiss_card(&drawn, window, cx)
            };
            let close = toast::button(("toast-close", at), ui::Button::Ghost(ui::Face::Label("×".into())))
                .child(mark(marks, Mark::ToastClose(at)))
                .children(label(format!("toast:{at}:close")))
                .on_click(self.card_click(panel, dismiss, cx));
            let over = notice.clone();
            let on_hover = cx.listener(move |this, hovered: &bool, window, cx| {
                let was = this.toast.hover.take();
                let now = if *hovered { Some(over.clone()) } else { was.clone().filter(|hover| !same(hover, &over)) };
                this.toast.hover = now;
                // Its own window draws it again: the panel's, or the main one.
                if this.toast.hover != was {
                    this.toast.look_now = true;
                    window.refresh();
                    cx.notify();
                }
            });
            toast::Card {
                level: notice.level(),
                glyph: notice.glyph(),
                title: None,
                text: SharedString::from(notice.text.clone()),
                open: self.toast.hover.as_ref().is_some_and(|hover| same(hover, &notice)),
                on_hover: Rc::new(on_hover),
                bar: self.bar(&notice),
                pace: self.toast.paces[at].clone(),
                over: send.is_some(),
                actions: offer.into_iter().chain(new_task).chain(send).collect(),
                close,
                marks: vec![mark(marks, Mark::ToastCard(at)).into_any_element()],
            }
        });
        Some((cards.collect(), more))
    }

    /// A card's click: `act`, in the main window. From the panel it is carried there, after the
    /// event: what it asks of hosted windows is measured against the main window.
    fn card_click(
        &self,
        panel: bool,
        act: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> Click {
        if !panel {
            return Box::new(cx.listener(move |this, _, window, cx| act(this, window, cx)));
        }
        let (ws, main, act) = (cx.entity().downgrade(), self.main_window, Rc::new(act));
        Box::new(move |_, _, cx: &mut App| {
            let (ws, act) = (ws.clone(), act.clone());
            cx.defer(move |cx| drop(main.update(cx, |_, window, cx| ws.update(cx, |ws, cx| act(ws, window, cx)))));
        })
    }

    /// The toast in the window, over the panes' bottom right, a gap over the status bar and the
    /// timeline's band: `right` points from the window's edge, clear of the drawer and its rail;
    /// `room`, the panes' width. None while the panels show it.
    pub(crate) fn render_toast(&self, right: f32, room: f32, cx: &mut Context<Self>) -> Option<Div> {
        let band = self.model.calendar.band_shows() != ottospace_core::calendar::BandShows::Absent;
        let at = [STATUS_BAR + if band { calendar::BAND } else { 0. } + 8., right, room];
        self.toast.at.set(Some(at));
        if self.toast_floats().is_some() {
            return None;
        }
        let (cards, more) = self.toast_cards(false, cx)?;
        let more = (more > 0).then(|| self.more(more, false, cx));
        Some(toast::stack(at, cards, more, self.toast.shown, mark(&self.marks, Mark::Toast)))
    }

    /// The content of floating panel `at`: its card, or "+N more" over the last, at rest.
    fn draw_toast_panel(&mut self, at: usize, _: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let marks = self.toast_panels[at].marks.clone();
        marks.borrow_mut().clear();
        let Some((cards, more)) = self.toast_cards(true, cx) else { return div().into_any_element() };
        let count = cards.len();
        match cards.into_iter().nth(at) {
            Some(card) => toast::piece(card).into_any_element(),
            None if at == count && more > 0 => {
                toast::more_piece(self.more(more, true, cx), mark(&marks, Mark::Toast)).into_any_element()
            }
            None => div().into_any_element(),
        }
    }

    /// The floating panels' frame together on the screens, once each has drawn its piece. None:
    /// the window draws the toast.
    fn toast_floats(&self) -> Option<Frame> {
        let wanted = self.toast_panels.iter().filter(|panel| panel.frame().is_some());
        let drawn: Option<Vec<Frame>> = wanted.map(float_panel::Panel::drawn).collect();
        let [x, y, w, h] = around(drawn?.into_iter().map(|f| [f.x, f.y, f.w, f.h]))?;
        Some(Frame::new(x, y, w, h))
    }

    /// Each tick: the toast floats in its panels while a live app's window lies over its place and
    /// that app is in front, ottospace's window on the Space shown; else the window draws it. Its
    /// cards come from here then: the window under the app may draw no frame.
    pub(crate) fn sync_toast_panel(&mut self, window: &Window, cx: &mut Context<Self>) {
        let stack = self.notice_stack();
        let (cards, more) = (stack.0.len(), stack.1 > 0);
        // Each piece as tall as its panel drew it (a card pointed at is taller), else as at rest.
        let height = |at: usize| {
            let (key, rest) =
                if at < cards { (Mark::ToastCard(at), toast::rest(false)) } else { (Mark::Toast, toast::MORE) };
            let panel = &self.toast_panels[at];
            let drawn = panel.drawn().and_then(|_| panel.marks.borrow().get(&key).map(|b| f32::from(b.size.height)));
            drawn.unwrap_or(rest)
        };
        let heights: Vec<f32> = (0..cards + usize::from(more)).map(height).collect();
        let view = window.viewport_size();
        let view = [f32::from(view.width), f32::from(view.height)];
        let places = self.toast.at.get().map(|at| toast::places(at, view, &heights, more)).unwrap_or_default();
        let screen = |[x, y, w, h]: [f32; 4]| {
            to_frame(on_screen(Bounds { origin: point(px(x), px(y)), size: size(px(w), px(h)) }, window, cx))
        };
        let frames: Vec<Frame> = places.iter().copied().map(screen).collect();
        let live = self.model.live.and_then(|pane| self.hosted.get(&pane));
        let over = |f: [f64; 4]| {
            let a = live.map(|h| h.placed).unwrap_or_default();
            a.origin.x < f[0] + f[2]
                && f[0] < a.origin.x + a.size.width
                && a.origin.y < f[1] + f[3]
                && f[1] < a.origin.y + a.size.height
        };
        let front = live.is_some_and(|h| ax::is_active(h.pid)) && here(window);
        let floats = front && around(frames.iter().map(|f| [f.x, f.y, f.w, f.h])).is_some_and(over);
        if floats {
            self.toast.panel_at.clone_from(&places);
            self.toast.last.clone_from(&stack);
        }
        let now = (self.toast.last.clone(), self.toast.hover.clone(), self.toast.bars.clone());
        let redraw = self.toast.in_panel != now;
        self.toast.in_panel = now;
        let was = self.toast_panels.iter().any(|panel| panel.frame().is_some());
        for at in 0..toast::PIECES {
            let want = frames.get(at).copied().filter(|_| floats);
            let slot: float_panel::Slot = |ws, at| &mut ws.toast_panels[at];
            self.toast_panels[at].sync(want, redraw, at, Self::draw_toast_panel, slot, cx);
        }
        // The window draws it again, or stops. A panel that goes tells of no pointer leaving it.
        if was != floats {
            self.toast.hover = None;
            cx.notify();
        }
    }

    /// Where the toast's part `mark` is, in the window's points: its panel's, while the panels
    /// draw them, moved by where that lies in the window. The stack: around all of them.
    fn toast_rect(&self, mark: Mark) -> Option<[f32; 4]> {
        if self.toast_floats().is_none() {
            return self.marks.borrow().get(&mark).copied().map(crate::rect);
        }
        let at = match mark {
            Mark::ToastCard(at)
            | Mark::ToastClose(at)
            | Mark::ToastOffer(at)
            | Mark::ToastNewTask(at)
            | Mark::ToastDispatch(at) => at,
            _ => {
                let all = around(self.toast.panel_at.iter().map(|place| place.map(f64::from)))?;
                return Some(all.map(|v| v as f32));
            }
        };
        let [x, y, ..] = *self.toast.panel_at.get(at)?;
        let [mx, my, w, h] = self.toast_panels.get(at)?.marks.borrow().get(&mark).copied().map(crate::rect)?;
        Some([x + mx, y + my, w, h])
    }

    /// The toast in the state: null while it shows nothing.
    pub(crate) fn toast_snapshot(&self) -> serde_json::Value {
        let (shown, more) = &self.toast.last;
        let panel = self.toast_floats();
        if shown.is_empty() || (self.toast.shown == 0. && panel.is_none()) {
            return serde_json::Value::Null;
        }
        let drawn = |mark: Mark| self.toast_rect(mark);
        let cards: Vec<serde_json::Value> = shown
            .iter()
            .enumerate()
            .map(|(at, notice)| {
                let offer = self.notice_offer(notice).map(|(offer, _)| offer);
                serde_json::json!({
                    "kind": notice.kind,
                    "level": notice.level(),
                    // A meeting's title is never here: "Meeting started".
                    "text": notice.public_text(),
                    // What it offers beside the text (`open_settings`, `join`, `undo`), and where; null: nothing.
                    "offer": offer,
                    "offer_rect": offer.and_then(|_| drawn(Mark::ToastOffer(at))),
                    "close": drawn(Mark::ToastClose(at)),
                    // "Done · <task>"'s New task here (⌘N): where, or null.
                    "new_task": drawn(Mark::ToastNewTask(at)).filter(|_| self.offers_new_task(notice)),
                    // A settings problem's Dispatch to worker: where, or null.
                    "dispatch": drawn(Mark::ToastDispatch(at)).filter(|_| notice.kind == Kind::SettingsProblem),
                    "rect": drawn(Mark::ToastCard(at)),
                    // How much of its time is left, 1 to 0, as its bar shows; null: it stays.
                    "left": self.bar(notice).map(|left| left.on(Instant::now())),
                })
            })
            .collect();
        serde_json::json!({
            // The cards, the top one first: what Esc dismisses.
            "cards": cards,
            // How many more notices there are than cards.
            "more": more,
            // Where the stack is drawn, and how far in it is: less than 1 while it moves.
            "rect": drawn(Mark::Toast),
            // The floating panels it is drawn in over a live app's window (one a card), around all
            // of them: `[x, y, w, h]` on the screens (Accessibility's coordinates), or null: in
            // ottospace's window. Its top left is `rect`'s.
            "panel": panel.map(|f| [f.x, f.y, f.w, f.h]),
            "shown": self.toast.shown,
        })
    }
}

impl Workspace {
    /// The calendar's banner in the state: where its Join and Dismiss are, while a card shows
    /// the meeting.
    pub(crate) fn meeting_controls(&self) -> (Option<[f32; 4]>, Option<[f32; 4]>) {
        let shown = self.toast.shown > 0. || self.toast_floats().is_some();
        let at = self.toast.last.0.iter().position(|n| n.kind == Kind::Meeting).filter(|_| shown);
        let Some(at) = at else { return (None, None) };
        let drawn = |mark: Mark| self.toast_rect(mark);
        let join = self.notice_offer(&self.toast.last.0[at]).and_then(|_| drawn(Mark::ToastOffer(at)));
        (join, drawn(Mark::ToastClose(at)))
    }
}
