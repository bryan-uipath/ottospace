//! The quit question: ⌘Q asks before it ends a running program or agent, or loses a draft. And
//! the other questions the dialog asks (dismiss, unlist, close, delete a worktree).

use gpui::{Context, Keystroke, SharedString, Window, div, prelude::*, px};
use ottospace_core::factories::Station;
use ottospace_core::keys::Mods;
use ottospace_core::model::pr_post::counted;
use ottospace_core::model::{Confirm, Look, Owner, Running, quit};
use ottospace_core::routine_board::Stage;
use ottospace_core::{Action, Effect, Kind, Origin, theme};

use crate::look::rgb;
use crate::{Workspace, dialog, ui};

impl Workspace {
    /// ⌘Q, Quit in the menu or the window's close button: the core quits, or asks if a terminal
    /// runs something.
    /// Whether it quits at once.
    pub fn ask_quit(&mut self, window: &Window, cx: &mut Context<Self>) -> bool {
        self.save_ideas(|this, action| drop(this.dispatch(action, Origin::System, window, cx)));
        // Written first: what it does not keep is asked about.
        self.store_layout(true);
        let running = self.running();
        let quits = self.dispatch(Action::QuitAsked { running }, self.input, window, cx).contains(&Effect::Quit);
        // Asked from the menu while minimised or behind: the question must be seen. Not in a
        // test run, which never comes forward.
        if self.model.confirm.is_some() && self.hosting {
            cx.activate(true);
            window.activate_window();
        }
        quits
    }

    /// Relaunch: a quit, asked about as any, after which the app opens again (`opens_again`).
    pub(crate) fn relaunch(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.input != Origin::User {
            return;
        }
        // From the side rail's box: asked in ottospace's window, whose answer says whether it opens again.
        if self.side_rail_box_window(window) {
            let (main, ws) = (self.main_window, cx.entity());
            cx.defer(move |cx| {
                let _ = main.update(cx, |_, window, cx| ws.update(cx, |ws, cx| ws.relaunch(window, cx)));
            });
            return;
        }
        self.reopens = self.ask_quit(window, cx);
        self.relaunch = !self.reopens;
    }

    /// At the end of a Relaunch's quit: a shell that waits for this process to end, then opens the
    /// app's bundle. A test run opens nothing.
    pub(crate) fn opens_again(&self) {
        if !self.reopens || std::env::var_os("OTTOSPACE_E2E").is_some() {
            return;
        }
        let bundle = ottospace_mac::icon::bundle_of(std::process::id() as i32);
        let Some(bundle) = bundle.filter(|path| path.extension().is_some_and(|ext| ext == "app")) else { return };
        // `-n`: another instance of the bundle may run, and `open` alone would only bring it forward.
        let wait = r#"while kill -0 "$1" 2>/dev/null; do sleep 0.2; done; exec /usr/bin/open -n "$2""#;
        let pid = std::process::id().to_string();
        let opened = std::process::Command::new("/bin/sh").args(["-c", wait, "sh", &pid]).arg(bundle).spawn();
        if let Err(err) = opened {
            eprintln!("could not relaunch: {err}");
        }
    }

    /// The terminals with a program in front of their shell, or a job of it, now.
    pub(crate) fn running(&self) -> Vec<Running> {
        let running = |pane: &ottospace_core::Pane| {
            let work = self.terminals.get(&pane.id)?.running()?;
            Some(Running { pane: pane.id, program: work.program, background: work.background })
        };
        self.model.panes.iter().filter_map(running).collect()
    }

    /// × or ⌘⌃W on the space at `index` (default: the selected one): the core asks first if it
    /// is a workspace whose terminals run something.
    pub fn hide_space(&mut self, index: Option<usize>, window: &Window, cx: &mut Context<Self>) {
        let running = self.running();
        self.dispatch(Action::SpaceHideAsked { index, running }, self.input, window, cx);
    }

    /// ⌘⇧W, a tab's × or its label on the tab at `index` (default: the one on show): the core asks
    /// first if it is the last tab of a workspace whose terminals run something.
    pub fn ask_close_tab(&mut self, index: Option<usize>, window: &Window, cx: &mut Context<Self>) {
        let running = self.running();
        self.dispatch(Action::CloseTabAsked { index, running }, self.input, window, cx);
    }

    /// What `key` from `origin` answers the question with, as the core says (`Confirm::answer`).
    /// `None`: the question is not up, or the key is a socket client's and not an answer.
    pub fn confirm_answer(&self, key: &Keystroke, origin: Origin) -> Option<Action> {
        let confirm = self.model.confirm.as_ref()?;
        let m = key.modifiers;
        // Fn counts as a modifier the core has no name for: with it no key is a yes.
        let mods = Mods { shift: m.shift || m.function, ..crate::mods(m) };
        match () {
            _ if let Some(other) = confirm.other()
                && origin == Origin::User
                && key.key == "enter"
                && mods == (Mods { cmd: true, shift: true, ..Mods::default() }) =>
            {
                Some(other.action)
            }
            _ if confirm.deliberate() => Confirm::answer_delete(&key.key, mods, origin),
            _ => Confirm::answer(&key.key, mods, origin),
        }
    }

    /// Before any binding or key handler runs. While the question is up it takes every key: it
    /// answers or it does nothing, e.g. ⌘V pastes nothing. `false`: no question, the key goes on.
    pub fn confirm_intercepts(&mut self, key: &Keystroke, window: &Window, cx: &mut Context<Self>) -> bool {
        if self.model.confirm.is_none() {
            return false;
        }
        // The user's held key answers nothing: neither the ⌘Q that asked nor ↵ held from the
        // terminal. (A client's key is no event of the keyboard's.)
        let held = self.input == Origin::User && ottospace_mac::window::key_repeating();
        if let Some(answer) = self.confirm_answer(key, self.input).filter(|_| !held) {
            self.confirm_answered(answer, window, cx);
        }
        true
    }

    /// Where the quit question's draft rows are drawn, in its list's order. Empty: no such question.
    pub fn quit_rows(&self) -> Vec<[f32; 4]> {
        let rows = self.model.confirm.as_ref().filter(|c| c.quits()).map_or(0, |c| c.unsent.len());
        let marks = self.marks.borrow();
        (0..rows).filter_map(|at| marks.get(&crate::Mark::QuitRow(at)).copied().map(crate::rect)).collect()
    }

    /// Where the question's buttons are drawn: its way out, its yes, its ×, its yes to less. Empty: no question.
    pub fn confirm_buttons(&self) -> Vec<[f32; 4]> {
        let marks = self.marks.borrow();
        let drawn = |at| marks.get(&crate::Mark::ConfirmButton(at)).copied().map(crate::rect);
        if self.model.confirm.is_none() { Vec::new() } else { (0..4).filter_map(drawn).collect() }
    }

    /// The question, centred over the workspace (`ui::dialog`): its title, one sentence, what it
    /// acts on, then its answers as buttons, the core's (`Confirm::answers`). × , Esc and a click
    /// outside it cancel.
    pub fn render_confirm(&self, confirm: &Confirm, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let muted = || {
            div().flex().flex_col().gap(px(theme::SPACE_1)).text_size(px(theme::TEXT_XS)).text_color(rgb(theme::MUTED))
        };
        let (title, purpose, body): (String, &str, Option<gpui::Div>) = if confirm.dismiss.is_some() {
            // "Stop its agent and dismiss?": the task.
            let task = confirm.dismiss.and_then(|id| self.model.tasks.get(id)).map(|task| task.title.clone());
            (confirm.title(), "Its agent is still working.", task.map(|task| muted().child(task)))
        } else if let Some(pane) = confirm.edited {
            // "Close <title>?": an owned window whose app says it has unsaved changes.
            let title = match self.model.pane(pane).map(|pane| &pane.kind) {
                Some(Kind::App { title, .. }) if !title.is_empty() => title.clone(),
                Some(Kind::App { name, .. }) => format!("this {name} window"),
                // A file viewer's unsaved text.
                Some(Kind::File { path }) => crate::viewer::name_and_dir(path).0,
                _ => "this window".into(),
            };
            (format!("Close {title}?"), "It has unsaved changes.", None)
        } else if let Some(path) = &confirm.unlist {
            // "Unlist <repo>?": that a task works there, and that no file goes.
            let name = ottospace_core::repos::name_of(path);
            (format!("Unlist {name}?"), "A task works in it. It leaves the Repos list; nothing on disk changes.", None)
        } else if let Some(path) = &confirm.delete {
            // "Delete the <branch> worktree?": its full path, and that nothing brings it back.
            let branch = self.model.linked_worktree(path).and_then(|(_, w)| w.branch.clone());
            let title = branch.map_or_else(|| confirm.title(), |branch| format!("Delete the {branch} worktree?"));
            let path = div()
                .px(px(9.))
                .py(px(7.))
                .rounded(px(dialog::INNER_RADIUS))
                .bg(rgb(theme::WELL))
                .border_1()
                .border_color(rgb(theme::BORDER))
                .text_size(px(theme::TEXT_XS))
                .font_family(crate::terminal::font_family())
                .child(path.clone());
            (
                title,
                "Its folder goes for good. The branch stays, and git refuses if it has changes.",
                Some(div().child(path)),
            )
        } else if let Some((name, _)) = &confirm.routine {
            // "Delete <routine>?": its file, and that the Trash keeps it.
            let routine = self.model.routines.listed.iter().find(|r| r.name == *name);
            let label = routine.map_or(name.as_str(), |r| r.label());
            let file = routine.map(|r| crate::routines::short(&r.file, &crate::config::user_home()));
            let body = file.map(|file| muted().font_family(crate::terminal::font_family()).child(file));
            (format!("Delete {label}?"), "Its file moves to the Trash: put it back from there to restore it.", body)
        } else if let Some((name, notes)) = &confirm.board {
            // "Delete all 3 notes?": the routine they are for, and how many of them no run handled.
            let board = self.model.routines.board_of(name);
            let left = board.iter().filter(|note| notes.contains(&note.id));
            let (all, open) =
                left.fold((0, 0), |(all, open), note| (all + 1, open + usize::from(note.stage != Stage::Handled)));
            let routine = self.model.routines.listed.iter().find(|r| r.name == *name);
            let label = routine.map_or(name.as_str(), |r| r.label());
            let title = if all == 1 { "Delete this note?".into() } else { format!("Delete all {all} notes?") };
            let body = muted().child(format!("{label} · {open} not handled yet"));
            (title, "Gone for good: no run is given those not handled yet.", Some(body))
        } else if let Some(id) = confirm.audit {
            // "Delete this task's record?": whose.
            let says = "Its steps and their pictures go for good, those in the conversation too. Its words stay.";
            (
                confirm.title(),
                says,
                Some(muted().child(self.model.tasks.get(id).map_or(String::new(), |task| task.title.clone()))),
            )
        } else if let Some(path) = &confirm.note {
            // "Delete <name>?": its place in the notes, and the open tasks that keep its name.
            let name = path.rsplit('/').next().unwrap_or(path);
            let place = crate::config::notes_dir().and_then(|(dir, _)| crate::projects::place(&dir, path.as_ref()));
            let place = place.map(|place| place.display().to_string());
            let open = match self.model.project_tasks(path).len() {
                0 => None,
                1 => Some("1 open task keeps its name".to_string()),
                n => Some(format!("{n} open tasks keep its name")),
            };
            let body = muted()
                .children(place.map(|place| div().font_family(crate::terminal::font_family()).child(place)))
                .children(open.map(|open| div().child(open)));
            let says = "It moves to the Trash, with all it holds: put it back from there to restore it.";
            (format!("Delete {name}?"), says, Some(body))
        } else if let Some(id) = &confirm.applet {
            // "Delete <app>?": its file, and that a draft goes with it.
            let draft = self.model.applets.listed.iter().any(|app| app.id == *id && app.about.draft);
            let body = muted()
                .child(div().font_family(crate::terminal::font_family()).child(self.applet_file(id)))
                .children(draft.then(|| div().child("It has a draft you have not kept")));
            let says = "It moves to the Trash, with its versions and what it keeps. Its panes close.";
            (format!("Delete {}?", self.model.applets.name(id)), says, Some(body))
        } else if confirm.config_ts.is_some() {
            // "Turn on config.ts?": its file, that it changed since it was on, and what each yes is to.
            let changed = self.model.config_ts_status() == ottospace_core::model::config_ts::Status::Changed;
            let body = muted()
                .child(div().font_family(crate::terminal::font_family()).child("~/.ottospace/config.ts"))
                .children(changed.then(|| div().child("It changed since you turned it on")))
                .child("Reload on save: each save runs at once, so any agent or program that can edit the file can run code as you.")
                .child("This version only: once the file changes, it is off until you turn it on again.")
                .child("Status bar items and lists of tags also run by themselves: on a timer while they are on show, items also as the Mac's load changes, and lists as Taloplex starts. A tagged task's list may send its agent more as it starts.");
            let says = "It runs as you, with your files and network, and can read your windows' titles.";
            (confirm.title(), says, Some(body))
        } else if let Some((folder, _)) = &confirm.checkout {
            // "Run this checkout's built-ins?": which checkout, and what each yes is to.
            let body = muted()
                .child(
                    div()
                        .font_family(crate::terminal::font_family())
                        .child(crate::routines::short(folder, &crate::config::user_home())),
                )
                .child("This version only: a later save waits until you ask for it here again.")
                .child("Each save too: any agent or program that can edit the checkout can run code as you.")
                .child("What runs now stays until the new ones have run without an error.");
            let says = "config.builtins.ts of the checkout runs in place of the app's own. It runs as you, with your files and network.";
            (confirm.title(), says, Some(body))
        } else if confirm.config_ts_items.is_some() {
            // "Let these run by themselves?": each item of the status bar that waits, and how often.
            let item = |own: &ottospace_core::model::own_status::OwnStatus| {
                div().child(format!("{}, {}", own.title, own.when()))
            };
            let body = muted().children(self.model.items_waiting().into_iter().map(item));
            let says = if confirm.config_ts_items.as_ref().is_some_and(|ids| ids.len() == 1) {
                "A status bar item of your config.ts. It runs as you, by itself, while the bar is on show."
            } else {
                "Status bar items of your config.ts. They run as you, by themselves, while the bar is on show."
            };
            (confirm.title(), says, Some(body))
        } else if let Some((file, _)) = &confirm.factory {
            // "Turn on <factory>?": which of its agents ask nothing, and what changed since it was on.
            let factory = self.model.factories.listed.iter().find(|factory| factory.file == *file);
            let unasked = |station: &&Station| station.agent().is_some_and(|agent| agent.unasked);
            let unasked = factory.into_iter().flat_map(|factory| factory.stations.iter().filter(unasked));
            let mut unasked: Vec<&str> = unasked.map(|station| station.id.as_str()).collect();
            unasked.extend(factory.into_iter().flat_map(|factory| self.model.factory_routines_unasked(factory)));
            let changed = factory.and_then(|factory| self.model.factory_changed(factory));
            // The queues that send by themselves, and how much a day.
            let sends = factory.map(|factory| factory.releases()).unwrap_or_default();
            let most = factory.and_then(|factory| factory.limits.runs_per_day);
            let most = most.map_or("no daily limit".to_string(), |most| format!("at most {most} a day"));
            let warn = |said: String| div().text_color(rgb(theme::WARNING)).child(said);
            let body = muted()
                .child(
                    div()
                        .font_family(crate::terminal::font_family())
                        .child(crate::routines::short(file, &crate::config::user_home())),
                )
                .children(changed.map(|what| warn(format!("Changed since you turned it on: {what}"))))
                .children((!sends.is_empty()).then(|| warn(format!("By itself: {}, {most}", sends.join(", ")))))
                .children(
                    (!unasked.is_empty()).then(|| warn(format!("Without permission prompts: {}", unasked.join(", ")))),
                );
            let name = factory.map_or("this factory", |factory| &factory.name);
            // From a queue of its own accord, not only on from an agent.
            let auto = factory.is_some_and(|factory| factory.auto_queues().next().is_some());
            let says = match auto {
                false => {
                    "What its routines find waits in its queue. You send each packet on from there. If its file or an agent changes, it is off until you turn it on again."
                }
                true => {
                    "What its routines find goes to its agents by itself; what others wrote waits for you. If its file or an agent changes, it is off until you turn it on again."
                }
            };
            (format!("Turn on {name}?"), says, Some(body))
        } else if !confirm.review.is_empty() {
            // "Submit review to PR #7?": each comment's place and first line, those of several pull requests
            // under each one's number.
            let line = |at: String, words: &str| {
                let words = words.lines().next().unwrap_or_default().to_string();
                div().flex().gap_2().child(div().flex_none().child(at)).child(crate::cut_text(words))
            };
            let name = |path: &str| path.rsplit('/').next().unwrap_or(path).to_string();
            let going = confirm.reviews();
            let several = going.len() > 1;
            let each = going.into_iter().map(|review| {
                let fresh = review.fresh.iter().map(|c| line(format!("{}:{}", name(&c.path), c.lines[1].1), &c.words));
                let replies = review.replies.iter().map(|r| line(format!("Reply · {}", name(&r.path)), &r.words));
                let head = format!("PR #{} · {}", review.of.number, review.counted());
                let head = div().pt(px(theme::SPACE_1)).text_color(rgb(theme::TEXT)).child(head);
                div().flex().flex_col().children(several.then_some(head)).children(fresh.chain(replies))
            });
            // A long list scrolls; the buttons stay in reach under it.
            let list = div().id("review-sections").flex().flex_col().max_h(px(320.)).overflow_y_scroll().children(each);
            (confirm.title(), "", Some(muted().child(list)))
        } else if !confirm.delete_all.is_empty() {
            // "Delete N done worktrees?": each one's branch, at most 8.
            let branch = |path: &String| {
                let tree = self.model.linked_worktree(path).map(|(_, w)| w.label().to_string());
                div().child(tree.unwrap_or_else(|| path.clone()))
            };
            let more = confirm.delete_all.len().saturating_sub(8);
            let rows = confirm.delete_all.iter().take(8).map(branch);
            let body = muted()
                .font_family(crate::terminal::font_family())
                .children(rows)
                .children((more > 0).then(|| div().child(format!("and {more} more"))));
            (
                confirm.title(),
                "Each one's pull request merged at its commit, or its task is done. Their folders go for good; \
                 the branches stay, and git keeps any with changes.",
                Some(body),
            )
        } else if let Some(discard) = &confirm.discard {
            // "Remove the <branch> worktree?": its changes go with it, for good.
            let made = self.model.tasks.get(discard.task).and_then(|task| task.made.as_ref());
            let title = made.map_or_else(|| confirm.title(), |made| format!("Remove the {} worktree?", made.branch));
            let changes = match discard.changes {
                1 => "1 uncommitted change".to_string(),
                n => format!("{n} uncommitted changes"),
            };
            (title, "Its task is done. Its changes go for good; the branch stays.", Some(muted().child(changes)))
        } else if let Some(id) = confirm.done {
            // "Done, and close <task>'s workspace?": the terminals that end with it.
            let task = self.model.tasks.get(id).map(|task| task.title.clone()).unwrap_or_default();
            let lines = confirm.lines().into_iter().map(|line| div().child(line));
            (
                format!("Done, and close {task}'s workspace?"),
                "Its workspace closes with it, and ends these:",
                Some(muted().children(lines)),
            )
        } else if let Some(id) = confirm.close {
            // "Close <workspace>?": the terminals that end once its Undo runs out.
            let name = self.model.space_title(&Owner::Workbook { id });
            let lines = confirm.lines().into_iter().map(|line| div().child(line));
            (
                format!("Close {name}?"),
                "It is not kept. Once its Undo runs out, closing ends these:",
                Some(muted().children(lines)),
            )
        } else {
            // What quitting ends, then the drafts it loses: a section only with rows. A draft's
            // row cancels and goes to it.
            let head = |head: &'static str, count: usize| {
                let head = format!("{head} · {count}");
                div()
                    .pt(px(theme::SPACE_1))
                    .text_size(px(theme::TEXT_2XS))
                    .text_color(rgb(theme::MUTED))
                    .child(head.to_uppercase())
            };
            let sections = confirm.sections().into_iter().map(|(name, rows)| {
                let drafts = name == quit::NOT_SENT;
                // All of them, not the rows: five and "and 3 more" end eight.
                let count = if drafts { confirm.unsent.len() } else { confirm.running.len() + confirm.agents.len() };
                let row = |(at, line): (usize, String)| match drafts {
                    // A list row, its words in line with the section's.
                    true => ui::list_row(("quit-row", at), ui::Row::Normal, ui::State::Rest)
                        .mx(px(-theme::SPACE_2))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.dispatch(Action::QuitGo { row: at }, this.input, window, cx);
                        }))
                        .child(crate::mark(&self.marks, crate::Mark::QuitRow(at)))
                        .child(crate::cut_text(line).flex_1())
                        .into_any_element(),
                    // One line each: a long task title is cut, not wrapped.
                    false => div()
                        .flex()
                        .text_size(px(theme::TEXT_XS))
                        .child(crate::cut_text(line).flex_1())
                        .into_any_element(),
                };
                div()
                    .flex()
                    .flex_col()
                    .gap(px(theme::SPACE_1))
                    .child(head(name, count))
                    .children(rows.into_iter().enumerate().map(row))
            });
            // A long list scrolls; the buttons stay in reach under it.
            let list =
                div().id("quit-sections").flex().flex_col().max_h(px(320.)).overflow_y_scroll().children(sections);
            // No sentence: the section heads say it.
            (confirm.title(), "", Some(div().child(list)))
        };
        let purpose: SharedString = match &confirm.review[..] {
            all @ [first, ..] => {
                let count = all.iter().map(|review| review.count()).sum();
                let (what, them) = if count == 1 { ("goes", "it") } else { ("go", "them") };
                let (n, slug) = (counted(count), &first.of.slug);
                let how = match confirm.reviews().len() {
                    1 => "one review".to_string(),
                    n => format!("{n} reviews"),
                };
                let mut said =
                    format!("{n} {what} to {slug} as {how}, under your GitHub account. Others see {them} at once.");
                for (review, file) in all.iter().filter_map(|review| Some((review, review.stays.first()?))) {
                    let (stay, n) = (review.stays.len(), review.of.number);
                    let where_ = if stay == 1 { format!("on {file} stays") } else { "stay".into() };
                    said += &format!(" {stay} more {where_} a draft: PR #{n} no longer has its lines or thread.");
                }
                said.into()
            }
            [] => purpose.into(),
        };
        // Three buttons take a form's width.
        let width = if confirm.other().is_some() { ui::dialog::FORM } else { ui::dialog::QUESTION };
        let [no, yes] = confirm.answers();
        let answers = [
            Some((0, "confirm:no", no)),
            confirm.other().map(|other| (3, "confirm:other", other)),
            Some((1, "confirm:yes", yes)),
        ];
        let answers = answers.into_iter().flatten().map(|(at, id, answer)| {
            let kind = match answer.look {
                Look::Cancel => ui::Button::Secondary(answer.label.into()),
                Look::Primary => ui::Button::Primary(answer.label.into()),
                Look::Destroys => ui::Button::DangerPrimary(answer.label.into()),
            };
            let action = answer.action;
            ui::dialog::action(id, kind, answer.keys, ui::State::Rest)
                .child(self.controls.mark(id.to_string()))
                .child(crate::mark(&self.marks, crate::Mark::ConfirmButton(at)))
                .on_click(cx.listener(move |this, _, window, cx| this.confirm_answered(action.clone(), window, cx)))
                .into_any_element()
        });
        let close = ui::dialog::close("confirm:close", ui::State::Rest)
            .child(self.controls.mark("confirm:close".to_string()))
            .child(crate::mark(&self.marks, crate::Mark::ConfirmButton(2)))
            .on_click(cx.listener(|this, _, window, cx| this.confirm_answered(Action::QuitCancel, window, cx)));
        let panel = ui::dialog::frame(
            width,
            title,
            (!purpose.is_empty()).then_some(purpose),
            close,
            body,
            ui::dialog::actions(None, None, answers.collect()),
        );
        dialog::backdrop("confirm-backdrop", ui::dialog::DIM, Action::QuitCancel, cx)
            .flex()
            .items_center()
            .justify_center()
            .child(panel)
    }

    /// The question answered, by a key or a button. Where each shell is now, first, for a delete:
    /// the core keeps a worktree a terminal went into since.
    fn confirm_answered(&mut self, answer: Action, window: &Window, cx: &mut Context<Self>) {
        if self.model.confirm.as_ref().is_some_and(|c| c.destroys() || c.done.is_some()) {
            // Its time from now: the question's yes waits until it has been seen.
            self.dispatch(Action::Tick { now: crate::now_ms() }, Origin::System, window, cx);
            self.tell_terminals();
        }
        self.dispatch(answer, self.input, window, cx);
    }
}
