//! The Curtain on a worker: every display covered while its user is away, the city of the repository at work on the
//! first, its agents counted, none of their words. Windows Hello lifts it, or signing in after a lock. Not a lock:
//! Ctrl+Alt+Del gets past it, and it goes with this process (`docs/ai/curtain/proposals.md`; the Mac's is the app's).

use std::time::{Duration, Instant};

use gpui::{
    App, Bounds, Context, Div, Entity, FocusHandle, Global, KeyDownEvent, MouseButton, PromptLevel, Window,
    WindowBounds, WindowHandle, WindowKind, WindowOptions, div, prelude::*, px, rgb,
};
use ottospace_core::curtain;

use super::cover::{self, Answer};
use super::dash::Dash;
use super::{awake, look};

/// How often its covers are put back over all and the session looked at.
const TICK: Duration = Duration::from_millis(500);
/// How long it says, once drawn, what it is not.
const NOTE: Duration = Duration::from_secs(10);
/// The city turns, as the Mac's does (`turn::SPIN`), a step this often; on battery so seldom, and nothing burns in.
const STEP: Duration = Duration::from_millis(50);
const STEP_ON_BATTERY: Duration = Duration::from_secs(10);
const TRIAL: Duration = Duration::from_secs(30);

/// How it is drawn: over the displays, or as a test's, which covers nothing, takes no key and
/// minds no lock.
#[derive(Clone, Copy, PartialEq, Eq)]
enum How {
    Over,
    Behind,
}

/// The one up, if any.
struct Up(#[expect(dead_code, reason = "held: it lives while it is up")] Entity<Curtain>);
impl Global for Up {}

struct Curtain {
    how: How,
    since: Instant,
    /// It lifts itself then: a first try.
    until: Option<Instant>,
    /// Each display's window, its handle, and the display's place.
    covers: Vec<(WindowHandle<Cover>, isize, [i32; 4])>,
    dash: Entity<Dash>,
    keys: Option<cover::Keys>,
    asking: bool,
    /// Its answer was yes.
    lifted: bool,
    locked: bool,
    held: bool,
}

/// What a tick finds, and what it is to do.
#[derive(Debug, PartialEq, Eq)]
enum Next {
    Lift,
    Stay,
}

/// Lifted by a sign-in (locked before, not now), or as it is over: Hello said yes, or its trial ended.
fn next(was_locked: bool, locked: bool, over: bool) -> Next {
    if (was_locked && !locked) || over { Next::Lift } else { Next::Stay }
}

/// Its agents as they are counted there; nothing of what they do.
fn counts(working: usize, waiting: usize) -> String {
    match (working, waiting) {
        (0, 0) => "no agent at work".into(),
        (n, 0) => format!("{n} working"),
        (0, n) => format!("{n} waiting on your Mac"),
        (n, m) => format!("{n} working · {m} waiting on your Mac"),
    }
}

/// The user's own button. It is drawn only where Hello can lift it.
pub(super) fn ask_draw(window: &mut Window, cx: &mut App) {
    let ready = cx.background_executor().spawn(async { cover::can_ask() });
    window
        .spawn(cx, async move |cx| {
            let ready = ready.await;
            let _ = cx.update(|window, cx| match ready {
                Ok(()) => draw(false, cx),
                Err(why) => {
                    let title = "The Curtain was not drawn";
                    drop(window.prompt(PromptLevel::Info, title, Some(&why), &["OK"], cx));
                }
            });
        })
        .detach();
}

/// `--curtain-trial`: it lifts itself after half a minute.
pub(super) fn draw(trial: bool, cx: &mut App) {
    if cx.has_global::<Up>() {
        return;
    }
    let how = match std::env::var_os("OTTOSPACE_WORKER_WINDOW_CURTAIN").is_some_and(|how| how == "behind") {
        true => How::Behind,
        false => How::Over,
    };
    let (dash, now) = (cx.new(|cx| Dash::new(cx).with_open(cx)), Instant::now());
    let curtain = cx.new(|_| Curtain {
        how,
        since: now,
        until: trial.then(|| now + TRIAL),
        covers: Vec::new(),
        dash,
        keys: (how == How::Over).then(cover::Keys::take).flatten(),
        asking: false,
        lifted: false,
        locked: how == How::Over && cover::locked(),
        held: false,
    });
    cx.set_global(Up(curtain.clone()));
    let spun = curtain.downgrade();
    cx.spawn(async move |cx| {
        let mut turned = Instant::now();
        loop {
            let step = if cover::on_battery() { STEP_ON_BATTERY } else { STEP };
            cx.background_executor().timer(step).await;
            let by = turned.elapsed().as_secs_f32() * curtain::turn::SPIN;
            turned = Instant::now();
            // Under a lock nobody sees it.
            let turn = |this: &mut Curtain, cx: &mut Context<Curtain>| match this.locked {
                true => (),
                false => this.dash.update(cx, |dash, cx| dash.turn(by, cx)),
            };
            if !cx.has_global::<Up>().unwrap_or(false) || spun.update(cx, turn).is_err() {
                break;
            }
        }
    })
    .detach();
    // Windows are moved and raised between GPUI's updates, never in one: each calls back into it at once.
    cx.spawn(async move |cx| {
        while let Ok(Next::Stay) = cx.update(|cx| tick(&curtain, cx)) {
            let Ok((how, asking, locked, was)) = curtain.read_with(cx, |c, _| {
                let was: Vec<_> = c.covers.iter().map(|(_, window, at)| (*window, *at)).collect();
                (c.how, c.asking, c.locked, was)
            }) else {
                break;
            };
            // Not under Hello's own window, nor where there is no screen of ours to cover.
            if !asking && !locked {
                let displays = cover::displays();
                if was.iter().map(|(_, at)| *at).ne(displays.iter().copied()) {
                    let Ok(Some((new, old))) = cx.update(|cx| open(&curtain, &displays, cx)) else { break };
                    new.iter().for_each(|(window, at)| cover::place(*window, *at, how == How::Over));
                    // Those before let go of once these are up.
                    let _ = cx.update(|cx| close(old, cx));
                    cover::front(new.first().filter(|_| how == How::Over).map(|(window, _)| *window));
                } else if how == How::Over {
                    was.iter().for_each(|(window, _)| cover::raise(*window));
                    if !was.iter().any(|(window, _)| cover::in_front(*window)) {
                        cover::front(was.first().map(|(window, _)| *window));
                    }
                }
            }
            // An answer is acted on soon, though the next look at the displays is not.
            for _ in 0..5 {
                cx.background_executor().timer(TICK / 5).await;
                if curtain.read_with(cx, |c, _| c.lifted).unwrap_or(true) {
                    break;
                }
            }
        }
        let _ = cx.update(|cx| lift(&curtain, cx));
    })
    .detach();
}

type Covers = Vec<WindowHandle<Cover>>;

/// A window for each display, not shown yet, in place of those before. None: one display has none, and the Curtain
/// lifts, as it hides nothing.
fn open(curtain: &Entity<Curtain>, displays: &[[i32; 4]], cx: &mut App) -> Option<(Vec<(isize, [i32; 4])>, Covers)> {
    let mut made = Vec::new();
    for (nth, at) in displays.iter().enumerate() {
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, gpui::size(px(400.), px(300.)), cx))),
            titlebar: None,
            kind: WindowKind::PopUp,
            is_movable: false,
            is_resizable: false,
            focus: false,
            show: false,
            ..Default::default()
        };
        let (curtain, mut handle) = (curtain.clone(), 0);
        let opened = cx.open_window(options, |window, cx| {
            handle = cover::handle(window);
            cx.new(|cx| Cover::new(curtain, nth == 0, window, cx))
        });
        match opened {
            Ok(window) => made.push((window, handle, *at)),
            Err(e) => {
                eprintln!("ottospace-worker-window: no Curtain, a display cannot be covered: {e}");
                close(made.into_iter().map(|(window, ..)| window).collect(), cx);
                return None;
            }
        }
    }
    let new = made.iter().map(|(_, window, at)| (*window, *at)).collect();
    let old = curtain.update(cx, |curtain, _| std::mem::replace(&mut curtain.covers, made));
    Some((new, old.into_iter().map(|(window, ..)| window).collect()))
}

fn close(covers: Covers, cx: &mut App) {
    for window in covers {
        let _ = window.update(cx, |_, window, _| window.remove_window());
    }
}

fn tick(curtain: &Entity<Curtain>, cx: &mut App) -> Next {
    curtain.update(cx, |this, cx| {
        let (was, locked) = (this.locked, this.how == How::Over && cover::locked());
        this.locked = locked;
        // Locked, or on a battery running out, the machine may sleep.
        let hold = !locked && !cover::low_battery();
        if hold != this.held {
            this.held = awake::hold(hold) && hold;
        }
        cx.notify();
        let over = this.lifted || this.until.is_some_and(|until| Instant::now() >= until);
        next(was, locked, over)
    })
}

fn lift(curtain: &Entity<Curtain>, cx: &mut App) {
    // First: its covers may close now.
    if cx.has_global::<Up>() {
        cx.remove_global::<Up>();
    }
    let covers = curtain.update(cx, |this, _| {
        this.keys = None;
        if std::mem::take(&mut this.held) {
            awake::hold(false);
        }
        std::mem::take(&mut this.covers)
    });
    close(covers.into_iter().map(|(window, ..)| window).collect(), cx);
    if cx.windows().is_empty() {
        cx.quit();
    }
}

impl Curtain {
    /// A key or a click: Hello asks, over the covers, one ask at a time.
    fn ask(&mut self, owner: isize, cx: &mut Context<Self>) {
        if self.asking || self.lifted || self.how == How::Behind {
            return;
        }
        self.asking = true;
        let answer = cx.background_executor().spawn(async move { cover::ask(owner) });
        cx.spawn(async move |this, cx| {
            let answer = answer.await;
            let _ = this.update(cx, |this: &mut Curtain, cx| {
                (this.asking, this.lifted) = (false, answer == Answer::Yes);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

/// One display's.
struct Cover {
    curtain: Entity<Curtain>,
    /// It has the city; the others the counts alone.
    first: bool,
    focus: FocusHandle,
}

impl Cover {
    fn new(curtain: Entity<Curtain>, first: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe(&curtain, |_, _, cx| cx.notify()).detach();
        let dash = curtain.read(cx).dash.clone();
        cx.observe(&dash, |_, _, cx| cx.notify()).detach();
        // Alt+F4 or a stray close: it stays.
        window.on_window_should_close(cx, |_, cx| !cx.has_global::<Up>());
        let focus = cx.focus_handle();
        window.focus(&focus);
        Self { curtain, first, focus }
    }

    fn ask(&self, window: &Window, cx: &mut Context<Self>) {
        let owner = cover::handle(window);
        self.curtain.update(cx, |curtain, cx| curtain.ask(owner, cx));
    }
}

impl Render for Cover {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (dash, asking, up, trial) = {
            let curtain = self.curtain.read(cx);
            (curtain.dash.clone(), curtain.asking, curtain.since.elapsed(), curtain.until.is_some())
        };
        let (city, name, (working, waiting)) = dash.update(cx, |dash, cx| {
            let city = self.first.then(|| dash.render_quiet(window, cx)).flatten();
            (city, dash.shown_name(), dash.counted())
        });
        let (across, down) = curtain::drift(0, up.as_millis() as u64, false);
        let line = |size: f32, colour: u32, text: String| -> Div {
            div().text_size(px(size)).text_color(rgb(colour)).child(text)
        };
        let words = div()
            .absolute()
            .left(px(72. + across + 40.))
            .bottom(px(72. - down))
            .flex()
            .flex_col()
            .gap(px(6.))
            .children(city.is_some().then_some(name).flatten().map(|name| line(44., look::TEXT, name)))
            .child(line(20., if waiting > 0 { look::WARN } else { look::MUTED }, counts(working, waiting)));
        let note = match (asking, trial) {
            (true, _) => Some("Windows Hello lifts it"),
            (_, true) => Some("A trial: it lifts itself after 30 seconds"),
            _ if up < NOTE => Some("Not a lock: Ctrl+Alt+Del gets past it. Win+L locks this PC. Any key asks for you"),
            _ => None,
        };
        div()
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(rgb(look::BACKGROUND))
            .children(city.map(|city| div().absolute().top_0().left_0().size_full().flex().child(city)))
            .child(words)
            .children(note.map(|note| {
                div().absolute().top(px(40.)).w_full().flex().justify_center().child(line(
                    15.,
                    look::MUTED,
                    note.into(),
                ))
            }))
            // Over all of it: the city under it takes no drag.
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .occlude()
                    .track_focus(&self.focus)
                    .on_key_down(cx.listener(|this, _: &KeyDownEvent, window, cx| this.ask(window, cx)))
                    .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| this.ask(window, cx)))
                    .on_mouse_down(MouseButton::Right, cx.listener(|this, _, window, cx| this.ask(window, cx))),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sign_in_or_a_trials_end_lifts_it() {
        assert_eq!(next(false, false, false), Next::Stay);
        assert_eq!(next(false, true, false), Next::Stay, "locked: it waits under the lock");
        assert_eq!(next(true, true, false), Next::Stay);
        assert_eq!(next(true, false, false), Next::Lift, "signed in");
        assert_eq!(next(false, false, true), Next::Lift, "Hello's yes, or a trial's end");
    }

    #[test]
    fn it_counts_agents_and_names_none() {
        assert_eq!(counts(0, 0), "no agent at work");
        assert_eq!(counts(3, 1), "3 working · 1 waiting on your Mac");
        assert_eq!([counts(2, 0), counts(0, 1)], ["2 working", "1 waiting on your Mac"]);
    }
}
