//! The command palette, drawn: a box over the workspace, a filter and the commands it matches.
//! Running one dispatches its menu item's action, so it does what that key or menu item does.

use gpui::{
    Context, FontWeight, HighlightStyle, InteractiveElement, IntoElement, KeyDownEvent, Keymap, Keystroke,
    ParentElement, SharedString, Styled, StyledText, Window, actions, div, px,
};
use ottospace_core::calendar::DayStep;
use ottospace_core::changes::short_path;
use ottospace_core::commands::{
    BUILT_IN_ABOUT, Command, FeatureChoice, OWN_ABOUT, OWN_GROUP, Palette, Row, TaskChoice, ThemeChoice, View,
};
use ottospace_core::features::Stage;
use ottospace_core::goto::{FileRow, Files, GoTo, Place, PlaceRow, file_heading};
use ottospace_core::keys::FilterKey;
use ottospace_core::model::references::{References, typed_in};
use ottospace_core::model::what_runs;
use ottospace_core::tasks::{Group, age};
use ottospace_core::{Action, theme};

use crate::config_ts::OwnCommand;
use crate::look::rgb;
use crate::*;

thread_local! {
    /// The list (commands, tasks or flags), query and highlighted row last drawn.
    static SHOWN: std::cell::RefCell<Option<(View, String, usize)>> = const { std::cell::RefCell::new(None) };
}

// ⌘⇧P, ⌘P (go to a place or file), and the Developer menu's own.
actions!(
    ottospace,
    [
        CommandPalette,
        GoToPlace,
        RenameTab,
        FileExplorer,
        CodeCity,
        FileExplorerBelow,
        NewWebPage,
        NewWebPageBelow,
        WebTools,
        WebToolsBelow,
        ReviewChanges,
        ShowChanges,
        ShowCode,
        MovePane,
        CopyState,
        CitySpin,
        CompareSpeech,
        TypingTime,
        OpenSettings,
        EditSettings,
        ConfigTs,
        WhatRuns,
        CheckoutBuiltIns,
        AppBuiltIns,
        OpenFolder,
        AxInspector,
        InspectorFilter,
        InspectorRefresh,
        BringBack,
        ResetKeyCounts,
        CalendarBack,
        CalendarForward,
        CalendarToday,
        PauseRoutines,
        DrawCurtain,
        ShowNotices,
        RecheckModels
    ]
);

/// The action a command's menu item dispatches. A new command must name one here.
pub fn action(command: Command) -> Box<dyn gpui::Action> {
    match command {
        Command::SplitRight => Box::new(SplitRight),
        Command::SplitDown => Box::new(SplitDown),
        Command::PickPane => Box::new(PickPane),
        Command::PickPaneDown => Box::new(PickPaneDown),
        Command::ClosePane => Box::new(ClosePane),
        Command::FocusLeft => Box::new(FocusLeft),
        Command::FocusRight => Box::new(FocusRight),
        Command::FocusUp => Box::new(FocusUp),
        Command::FocusDown => Box::new(FocusDown),
        Command::FocusNext => Box::new(FocusNext),
        Command::FocusPrev => Box::new(FocusPrev),
        Command::ResizeLeft => Box::new(ResizeLeft),
        Command::ResizeRight => Box::new(ResizeRight),
        Command::ResizeUp => Box::new(ResizeUp),
        Command::ResizeDown => Box::new(ResizeDown),
        Command::Equalize => Box::new(Equalize),
        Command::FitPane => Box::new(FitPane),
        Command::SwapLeft => Box::new(SwapLeft),
        Command::SwapRight => Box::new(SwapRight),
        Command::SwapUp => Box::new(SwapUp),
        Command::SwapDown => Box::new(SwapDown),
        Command::NewTab => Box::new(NewTab),
        Command::MoveTabToTask => Box::new(MoveTabToTask),
        Command::NextTab => Box::new(NextTab),
        Command::NextChat => Box::new(NextChat),
        Command::PrevChat => Box::new(PrevChat),
        Command::HideSpace => Box::new(HideSpace),
        Command::GoHome => Box::new(GoHome),
        Command::GoBack => Box::new(GoBack),
        Command::GoForward => Box::new(GoForward),
        Command::PrevTab => Box::new(PrevTab),
        Command::CloseTab => Box::new(CloseTab),
        Command::RenameTab => Box::new(RenameTab),
        Command::FileExplorer => Box::new(FileExplorer),
        Command::CodeCity => Box::new(CodeCity),
        Command::FileExplorerBelow => Box::new(FileExplorerBelow),
        Command::NewWebPage => Box::new(NewWebPage),
        Command::NewWebPageBelow => Box::new(NewWebPageBelow),
        Command::WebTools => Box::new(WebTools),
        Command::WebToolsBelow => Box::new(WebToolsBelow),
        Command::ReviewChanges => Box::new(ReviewChanges),
        Command::ShowChanges => Box::new(ShowChanges),
        Command::ShowCode => Box::new(ShowCode),
        Command::MovePane => Box::new(MovePane),
        Command::ZoomOut => Box::new(crate::zoom::ZoomToggle),
        Command::NewTask => Box::new(NewTask),
        Command::QuickNote => Box::new(QuickNote),
        Command::NewIdea => Box::new(NewIdea),
        Command::NewIdeaBelow => Box::new(NewIdeaBelow),
        Command::NewIdeaWorkspace => Box::new(NewIdeaWorkspace),
        Command::NewProject => Box::new(NewProject),
        Command::NewTodo => Box::new(NewTodo),
        Command::NextNeedsYou => Box::new(NextTask),
        Command::WeekFocus => Box::new(crate::week_focus::WeekFocus),
        Command::CapturePane => Box::new(CapturePane),
        Command::CommentAnywhere => Box::new(crate::comment::CommentAnywhere),
        Command::TalkFocus => Box::new(TalkFocus),
        Command::EditMessage => Box::new(EditMessage),
        Command::DrawerToggle => Box::new(TalkToggle),
        Command::DrawerWide => Box::new(TalkWide),
        Command::SidebarToggle => Box::new(SidebarToggle),
        Command::SidebarPin => Box::new(SidebarPin),
        Command::StopAgent => Box::new(StopAgent),
        Command::DialToggle => Box::new(DialToggle),
        Command::RecheckModels => Box::new(RecheckModels),
        Command::AddToRepos => Box::new(AddToRepos),
        Command::DeleteDoneWorktrees => Box::new(DeleteDoneWorktrees),
        Command::StartFresh => Box::new(StartFresh),
        Command::Features => Box::new(features::ShowFeatures),
        Command::ColorTheme => Box::new(themes::ShowThemes),
        Command::ListMode => Box::new(ListMode),
        Command::SneakMode => Box::new(SneakMode),
        Command::VisualMode => Box::new(VisualMode),
        Command::FillDisplay => Box::new(FillDisplay),
        Command::Zen => Box::new(crate::Zen),
        Command::ShowKeys => Box::new(ShowKeys),
        Command::ResetKeyCounts => Box::new(ResetKeyCounts),
        Command::AxOverlay => Box::new(AxOverlay),
        Command::AxInspector => Box::new(AxInspector),
        Command::InspectorFilter => Box::new(InspectorFilter),
        Command::InspectorRefresh => Box::new(InspectorRefresh),
        Command::CopyState => Box::new(CopyState),
        Command::CitySpin => Box::new(CitySpin),
        Command::CompareSpeech => Box::new(CompareSpeech),
        Command::TypingTime => Box::new(TypingTime),
        Command::CalendarBack => Box::new(CalendarBack),
        Command::CalendarForward => Box::new(CalendarForward),
        Command::CalendarToday => Box::new(CalendarToday),
        Command::Transcribe => Box::new(crate::listen::Transcribe),
        Command::AgentMenu => Box::new(crate::agent_mode::AgentMenuKey),
        Command::AgentOff => Box::new(crate::agent_mode::AgentOff),
        Command::AgentSee => Box::new(crate::agent_mode::AgentSee),
        Command::AgentAct => Box::new(crate::agent_mode::AgentAct),
        Command::PauseTranscript => Box::new(crate::listen::PauseTranscribing),
        Command::PauseRoutines => Box::new(PauseRoutines),
        Command::DrawCurtain => Box::new(DrawCurtain),
        Command::ShowNotices => Box::new(ShowNotices),
        Command::OpenSettings => Box::new(OpenSettings),
        Command::OpenFolder => Box::new(OpenFolder),
        Command::BringBack => Box::new(BringBack),
        Command::EditSettings => Box::new(EditSettings),
        Command::ConfigTs => Box::new(ConfigTs),
        Command::WhatRuns => Box::new(WhatRuns),
        Command::CheckoutBuiltIns => Box::new(CheckoutBuiltIns),
        Command::AppBuiltIns => Box::new(AppBuiltIns),
        Command::About => Box::new(About),
        Command::Hide => Box::new(Hide),
        Command::Quit => Box::new(Quit),
    }
}

/// The first key bound to a command, as the docs write it: "⌘⇧D", "⌘⌥←". None: no key.
pub fn key_of(keymap: &Keymap, command: Command) -> Option<String> {
    action_key(keymap, action(command).as_ref())
}

/// The first key bound to `action`, as `key_of` writes it.
pub fn action_key(keymap: &Keymap, action: &dyn gpui::Action) -> Option<String> {
    let binding = keymap.bindings_for_action(action).next()?;
    let strokes: Vec<String> = binding.keystrokes().iter().map(|stroke| key_text(stroke.inner())).collect();
    Some(strokes.join(" "))
}

pub(crate) fn key_text(stroke: &Keystroke) -> String {
    let (mods, key) = key_parts(stroke);
    mods + &key
}

/// A keystroke's modifiers and key, as the docs write them: ("⌘⌥", "←").
pub fn key_parts(stroke: &Keystroke) -> (String, String) {
    let m = stroke.modifiers;
    let mods = [(m.platform, "⌘"), (m.control, "⌃"), (m.alt, "⌥"), (m.shift, "⇧")];
    let text: String = mods.iter().filter(|(on, _)| *on).map(|(_, sign)| *sign).collect();
    let key = match stroke.key.as_str() {
        "left" => "←".to_string(),
        "right" => "→".to_string(),
        "up" => "↑".to_string(),
        "down" => "↓".to_string(),
        "tab" => "Tab".to_string(),
        "enter" => "↵".to_string(),
        "space" => "Space".to_string(),
        key => key.to_uppercase(),
    };
    (text, key)
}

impl Workspace {
    /// The Calendar's day, from the palette or the View menu.
    fn calendar_step(&mut self, step: DayStep, window: &Window, cx: &mut Context<Self>) {
        self.dispatch(Action::CalendarDay { step }, self.input, window, cx);
    }

    /// The palette's actions and the Developer menu's, on the workspace's root element.
    pub fn command_actions<E: InteractiveElement>(&self, root: E, cx: &mut Context<Self>) -> E {
        root.on_action(cx.listener(|this, _: &CommandPalette, window, cx| this.toggle_palette(window, cx)))
            .on_action(cx.listener(|this, _: &GoToPlace, window, cx| {
                // Over go-to: its files, else closed (`Model::goto_again`). Over another list: closed.
                let other = this.model.palette.as_ref().is_some_and(|palette| palette.goto.is_none());
                let action = if other { Action::ClosePalette } else { Action::PaletteGoTo };
                this.dispatch(action, this.input, window, cx);
            }))
            .on_action(cx.listener(|this, _: &CopyState, window, cx| {
                let state = this.snapshot(window, cx);
                this.copy_text(state, None, ottospace_core::clip::Verb::Copied, cx);
            }))
            .on_action(cx.listener(|this, _: &CitySpin, window, cx| this.city_spin_start(this.input, window, cx)))
            .on_action(cx.listener(|this, _: &CompareSpeech, window, cx| this.speech_compare_open(window, cx)))
            .on_action(cx.listener(|this, _: &PauseRoutines, window, cx| this.routines_pause(window, cx)))
            .on_action(cx.listener(|this, _: &ShowNotices, window, cx| this.show_notices(true, window, cx)))
            .on_action(cx.listener(|this, _: &DrawCurtain, window, cx| {
                drop(this.dispatch(
                    Action::CurtainDraw { now: now_ms(), seed: crate::curtain::seed() },
                    this.input,
                    window,
                    cx,
                ))
            }))
            .on_action(
                cx.listener(|this, _: &TypingTime, window, cx| {
                    this.typing_start(this.input, (false, false), window, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &OpenSettings, _, cx| {
                this.error = open_in_user_folder(Some("settings.json")).err();
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &features::ShowFeatures, window, cx| {
                this.dispatch(Action::PaletteFeatures, this.input, window, cx);
            }))
            .on_action(cx.listener(|this, _: &themes::ShowThemes, window, cx| {
                this.dispatch(Action::PaletteThemes, this.input, window, cx);
            }))
            .on_action(cx.listener(|this, _: &EditSettings, window, cx| this.edit_settings(window, cx)))
            .on_action(cx.listener(|this, _: &WhatRuns, window, cx| {
                if this.config_ts_flagged_off(cx) {
                    return;
                }
                let Some(folder) = crate::config::settings_dir() else { return };
                let folder = folder.to_string_lossy().into_owned();
                this.dispatch(Action::PaletteRuns { folder }, this.input, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ConfigTs, window, cx| {
                if this.config_ts_flagged_off(cx) {
                    return;
                }
                let toggle = ottospace_core::model::config_ts::Step::Toggle;
                this.dispatch(Action::ConfigTs(toggle), this.input, window, cx);
            }))
            .on_action(cx.listener(|this, _: &CheckoutBuiltIns, window, cx| {
                if !this.config_ts_flagged_off(cx) {
                    this.checkout_ask(window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &AppBuiltIns, window, cx| {
                if !this.config_ts_flagged_off(cx) {
                    let off = ottospace_core::model::config_ts::Step::CheckoutOff;
                    this.dispatch(Action::ConfigTs(off), this.input, window, cx);
                }
            }))
            .on_action(cx.listener(|this, own: &OwnCommand, window, cx| {
                // Held, it would run again and again.
                if this.input != Origin::User || !ottospace_mac::window::key_repeating() {
                    let OwnCommand { title, built_in } = own.clone();
                    let key = ottospace_core::model::config_ts::Step::Key { title, built_in };
                    this.dispatch(Action::ConfigTs(key), this.input, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ResetKeyCounts, window, cx| this.reset_key_use(window, cx)))
            .on_action(cx.listener(|this, _: &RecheckModels, window, cx| {
                this.dispatch(Action::RecheckModels { told: true }, this.input, window, cx);
            }))
            .on_action(cx.listener(|this, _: &CalendarBack, window, cx| this.calendar_step(DayStep::Back, window, cx)))
            .on_action(
                cx.listener(|this, _: &CalendarForward, window, cx| this.calendar_step(DayStep::Forward, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &CalendarToday, window, cx| this.calendar_step(DayStep::Today, window, cx)),
            )
            .on_action(cx.listener(|this, _: &AxInspector, window, cx| this.toggle_inspector(window, cx)))
            .on_action(
                cx.listener(|this, _: &InspectorFilter, window, cx| this.inspector_command("filter", window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &InspectorRefresh, window, cx| this.inspector_command("refresh", window, cx)),
            )
            .on_action(cx.listener(|this, _: &OpenFolder, _, cx| {
                this.error = open_in_user_folder(None).err();
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &BringBack, _, cx| {
                this.error = Some(this.bring_back());
                cx.notify();
            }))
    }

    /// Bring All Windows Back: the user's alone (menu, palette), never a client's. A test run
    /// moves its canary's windows only, and with hosting off none.
    fn bring_back(&self) -> String {
        if self.input != Origin::User {
            return "only the user brings windows back".into();
        }
        if !self.hosting {
            return "window hosting is off: no window moved".into();
        }
        let hosted: Vec<u32> = self.hosted.values().map(|h| h.window_id).collect();
        match crate::give_back::rescue(self.host_only, &hosted) {
            1 => "moved 1 window back on screen".into(),
            n => format!("moved {n} windows back on screen"),
        }
    }

    /// ⌘⇧P: open the palette, or close it.
    fn toggle_palette(&mut self, window: &Window, cx: &mut Context<Self>) {
        let action = if self.model.palette.is_some() { Action::ClosePalette } else { Action::PaletteOpen };
        self.dispatch(action, self.input, window, cx);
    }

    /// While the palette is open it takes every key: text edits the filter, ↑↓ move, ↵ runs.
    /// ⌘ shortcuts the filter does not use still reach their bindings, and wait behind it.
    pub fn palette_key(&mut self, event: &KeyDownEvent, window: &Window, cx: &mut Context<Self>) {
        // Go to: Tab goes into a place's files; Esc, or ⌫ with nothing typed, comes back out.
        let view = self.model.palette.as_ref().map(|palette| (palette.view(), palette.query.text().is_empty()));
        let plain = !event.keystroke.modifiers.modified();
        // Features… stays open: a held key turns a flag once.
        let turns = matches!(event.keystroke.key.as_str(), "space" | "enter");
        if event.is_held && turns && matches!(view, Some((View::Features, _))) {
            return cx.stop_propagation();
        }
        let goto = match (view, event.keystroke.key.as_str()) {
            (Some((View::Places, _)), "tab") if plain => Some(Action::GoToDrill),
            (Some((View::Files, _)), "escape") => Some(Action::GoToBack),
            (Some((View::Files, true)), "backspace") if plain => Some(Action::GoToBack),
            // Features…: turned as a box is ticked. The filter needs no space: matching skips them.
            (Some((View::Features, _)), "space") if plain => Some(Action::PaletteChoose { index: None }),
            _ => None,
        };
        if let Some(action) = goto {
            self.dispatch(action, self.input, window, cx);
            return cx.stop_propagation();
        }
        let action = |key| match key {
            FilterKey::Close => Action::ClosePalette,
            FilterKey::Choose => Action::PaletteChoose { index: None },
            FilterKey::Move(delta) => Action::PaletteMove { delta },
        };
        self.filtered_list_key(event, action, window, cx);
    }

    /// Says where the flag is, while it is off.
    fn config_ts_flagged_off(&mut self, cx: &mut Context<Self>) -> bool {
        let off = !self.model.features.on(ottospace_core::features::Feature::ConfigTs);
        if off {
            self.error = Some("config.ts is behind a flag: turn on Your own commands in Features…".into());
            cx.notify();
        }
        off
    }

    /// The command chosen: its menu item's action, dispatched as a key's binding would be.
    pub fn run_command(&mut self, command: Command, window: &Window, cx: &mut Context<Self>) {
        window.defer(cx, move |window, cx| window.dispatch_action(action(command), cx));
    }

    /// The rows as drawn, for the state snapshot: each command's id, name, group and key. While
    /// it lists spaces: Move Tab to…'s id, the space's title, "Move to" and no key. A flag's row
    /// adds its stage and whether it is on; it and a command's, a description. `rect`, `group_rect` (null: no group
    /// column), `stage_rect` (null: no stage icon) and `text_rect` (a command's or flag's title over
    /// its description; null otherwise): where they were drawn. Null while it lists places or files, and
    /// outside a test run themes: one may be a file of the user's.
    pub fn palette_rows(&self, cx: &App) -> Option<serde_json::Value> {
        let palette = self.model.palette.as_ref()?;
        match palette.view() {
            View::Places | View::Files => return None,
            View::Themes | View::Runs => drop(std::env::var_os("OTTOSPACE_E2E")?),
            _ => {}
        }
        let keymap = cx.key_bindings();
        let drawn =
            |part: &str, at: usize| DRAWN.with_borrow(|drawn| drawn.get(&format!("{part}:{at}")).map(|b| rect(*b)));
        let commands = palette.view() == View::Commands;
        let row = |(at, item): (usize, Item)| {
            let flag = item.flag.as_ref();
            serde_json::json!({
                "command": item.command,
                // Their own command's title is the user's words.
                "name": (item.group != OWN_GROUP).then_some(&item.name),
                "group": item.group,
                "key": item.key,
                "description": flag.map(|choice| choice.feature.description()).or(commands.then(|| about(&item))),
                "stage": flag.map(|choice| choice.feature.stage().label()),
                "on": flag.map(|choice| choice.on),
                "rect": drawn("row", at),
                "group_rect": drawn("group", at),
                "stage_rect": drawn("stage", at),
                "text_rect": drawn("text", at),
            })
        };
        Some(palette_items(palette, &keymap.borrow()).into_iter().enumerate().map(row).collect())
    }

    /// Go to's rows as listed, for a test run's state: each place's kind, name and detail, or each
    /// file. Null outside a test run (a file's path is in no other state) and while it lists commands.
    pub fn goto_rows(&self) -> Option<serde_json::Value> {
        std::env::var_os("OTTOSPACE_E2E")?;
        let palette = self.model.palette.as_ref()?;
        let goto = palette.goto.as_ref().filter(|_| matches!(palette.view(), View::Places | View::Files))?;
        let rows: Vec<serde_json::Value> = match &goto.drill {
            Some(_) => {
                let query = palette.query.text();
                let row = |(at, file): (usize, &FileRow)| {
                    let kind = ottospace_core::city_kinds::kind(&file.path).map(|kind| kind.name());
                    let (heading, hits) = (file_heading(&goto.rows, at, query), &file.hits);
                    serde_json::json!({ "place": null, "name": null, "detail": null, "file": file.path, "hits": hits, "kind": kind, "heading": heading, "why": null })
                };
                goto.rows.iter().enumerate().map(row).collect()
            }
            None => {
                let query = palette.query.text();
                let row = |row: &PlaceRow| {
                    let lit = row.lit(query);
                    let why = lit.why.map(|why| serde_json::json!({ "label": why.label, "text": why.text }));
                    serde_json::json!({ "place": kind(&row.place).0, "name": row.name, "detail": row.detail, "file": null, "hits": lit.name, "kind": null, "heading": null, "why": why })
                };
                goto.place_matches(query).into_iter().map(row).collect()
            }
        };
        Some(rows.into())
    }

    /// The palette: a box near the top, over the dimmed workspace. A click outside closes it.
    pub fn render_palette(&self, palette: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        // The highlighted row comes into view when it or the query changes (↑↓, typing, a paste).
        let now = (palette.view(), palette.query.text().to_string(), palette.selected);
        if SHOWN.replace(Some(now.clone())) != Some(now) {
            // The first row: the top. Scrolling it into view measures against the list's last
            // height (one row, or none), which cut a two-line first row (Features…).
            match palette.selected {
                0 => self.bars.step("palette", ottospace_core::scrollbar::Step::Top),
                at => self.bars.scroll_to_item("palette", at),
            }
        }
        DRAWN.with_borrow_mut(|drawn| drawn.clear());
        if let (View::Places | View::Files, Some(goto)) = (palette.view(), &palette.goto) {
            return self.render_goto(palette, goto, cx).into_any_element();
        }
        if let (View::References, Some(list)) = (palette.view(), &palette.references) {
            return self.render_references(palette, list, cx).into_any_element();
        }
        let commands = palette.view() == View::Commands;
        let items = palette_items(palette, &cx.key_bindings().borrow());
        let rows = items.into_iter().enumerate().map(|(i, item)| {
            let row = finder_row(("command", i), i == palette.selected).relative().child(note("row", i));
            let small = || div().flex_none().text_xs().text_color(rgb(theme::MUTED));
            let row = match &item.flag {
                Some(choice) => flag_row(row, i, choice),
                None if palette.runs.is_some() => run_row(row, i, palette.run_matches()[i]),
                // A command: what it does under its name, its group and its key each in a column.
                None if commands => {
                    let about = about(&item);
                    let text = ui::two_lines(crate::cut_text(item.name), about).flex_1();
                    let group = small().relative().w(px(64.)).child(item.group).child(note("group", i));
                    let key = small().w(px(56.)).text_right().children(item.key);
                    row.h_auto()
                        .py(px(theme::SPACE_1_5))
                        .child(text.relative().child(note("text", i)))
                        .child(group)
                        .child(key)
                }
                None => row.child(crate::cut_text(item.name).flex_1()).children(item.key.map(|key| small().child(key))),
            };
            row.on_click(cx.listener(move |this, _, window, cx| {
                this.dispatch(Action::PaletteChoose { index: Some(i) }, this.input, window, cx);
            }))
            .into_any_element()
        });
        let rows = rows.collect();
        let view = palette.view();
        let (scope, hint, empty, does) = match view {
            View::Tasks => (Some("Move tab to"), "Find a task", "No task matches", "move"),
            View::Features => (Some("Features"), "Find a feature", "No feature matches", "turn on or off"),
            View::Themes => (Some("Color theme"), "Find a theme", "No theme matches", "keep"),
            View::Runs => {
                (Some("What runs"), "Find a command, section, item or layer", "Nothing here runs", "open its source")
            }
            _ => (None, "Find a command", "No command matches", "run"),
        };
        let back = palette.goto.is_some().then_some(("⌫", "tasks"));
        let show = (view == View::Themes).then_some(("↑↓", "show"));
        // Features… stays open, for more than one: space turns each (↵ too), Esc is the way out.
        let features = view == View::Features;
        let done = features.then_some(("esc", "done"));
        let foot = finder_foot(
            [show, Some((if features { "space" } else { "↵" }, does)), done, back].into_iter().flatten(),
            None,
        );
        let field = self.finder_field(scope.map(Into::into), hint, cx);
        let panel = self.finder(field, rows, empty, foot);
        // A theme is shown on the workspace: not dimmed.
        let dim = if view == View::Themes { 0. } else { crate::ui::dialog::DIM };
        palette_box(panel, dim, cx).into_any_element()
    }

    /// Go to: the places (each with its state's mark or its kind's icon, its name, where it is,
    /// a task's number and age), or the files of the place gone into.
    fn render_goto(&self, palette: &Palette, goto: &GoTo, cx: &mut Context<Self>) -> impl IntoElement {
        let listen: &Context<Self> = cx;
        let choose = move |i: usize| {
            listen.listener(move |this: &mut Self, _: &gpui::ClickEvent, window, cx| {
                this.dispatch(Action::PaletteChoose { index: Some(i) }, this.input, window, cx);
            })
        };
        let (query, selected) = (palette.query.text(), palette.selected);
        let (scope, hint, empty, rows, foot): (Option<SharedString>, _, _, Vec<gpui::AnyElement>, _) = match &goto.drill
        {
            None => {
                let places = goto.place_matches(query);
                let folder = places.get(selected).is_some_and(|row| row.folder.is_some());
                // A task done or dismissed: ↵ reads it, ⌘↵ takes it up again.
                let row = places.get(selected);
                let reads = row
                    .is_some_and(|row| matches!(row.place, Place::Task(id) if self.model.past_session(id).is_some()));
                let enter = match row.is_some_and(|row| row.past()) {
                    true if reads => "read",
                    true => "reopen",
                    false => "open",
                };
                let keys = [
                    row.map(|_| ("↵", enter)),
                    reads.then_some(("⌘↵", "resume")),
                    folder.then_some(("⇥", "its files")),
                    self.model.goto_checkout().map(|_| ("⌘P", "files here")),
                ];
                let now = self.model.now();
                let rows = places.into_iter().enumerate().map(|(i, row)| {
                    let row = place_row(finder_row(("place", i), i == selected), row, query, now).on_click(choose(i));
                    match i == 0 && query.trim().is_empty() {
                        true => div().child(goto_heading("Recent")).child(row).into_any_element(),
                        false => row.into_any_element(),
                    }
                });
                let empty = if query.trim().is_empty() {
                    "Type to find a task, workspace or checkout"
                } else {
                    "Nothing matches"
                };
                let rows = rows.collect();
                (
                    None,
                    "Find a task, PR, prompt, repo, open page…",
                    empty,
                    rows,
                    finder_foot(keys.into_iter().flatten(), Some((">", "commands".into()))),
                )
            }
            Some(drill) => {
                let files = drill.row.folder.as_deref().and_then(|folder| goto.files_of(folder));
                let (empty, cut) = match files {
                    Some(Files::Read { paths, cut }) => {
                        ("No file matches", cut.then(|| ("", format!("first {} files", paths.len()))))
                    }
                    Some(Files::Unread(why)) => (*why, None),
                    _ => ("reading files…", None),
                };
                let rows = goto.rows.iter().enumerate().map(|(i, file)| {
                    let row = file_row(finder_row(("file", i), i == selected), file).on_click(choose(i));
                    match file_heading(&goto.rows, i, query) {
                        Some(heading) => {
                            let words = if heading == "recent" { "Recently opened" } else { "Files" };
                            div().child(goto_heading(words)).child(row).into_any_element()
                        }
                        None => row.into_any_element(),
                    }
                });
                let foot = finder_foot([("↵", "open"), ("⌘↵", "open below"), ("⌫", "tasks")], cut);
                (Some(drill.row.name.clone().into()), "Find a file", empty, rows.collect(), foot)
            }
        };
        let field = self.finder_field(scope, hint, cx);
        // Over a city it lights (`city_goto`): no dim, so its matches show.
        let dim = if self.model.goto_over_city() { 0. } else { crate::ui::dialog::DIM };
        palette_box(self.finder(field, rows, empty, foot), dim, cx)
    }

    /// Where a name is used: each line of code, the name in it bold, then its file and line.
    fn render_references(&self, palette: &Palette, list: &References, cx: &mut Context<Self>) -> impl IntoElement {
        let (rows, all) = list.matches(palette.query.text());
        let shown = rows.len();
        let rows = rows.into_iter().enumerate().map(|(i, row)| {
            let code =
                lit_text(&row.text, &row.lit, None).flex_1().text_xs().font_family(crate::terminal::font_family());
            let place = short_path(&row.place, PLACE);
            let hits = typed_in(&place, palette.query.text());
            let place = lit_text(&place, &hits, Some(theme::TEXT)).flex_none().text_xs().text_color(rgb(theme::MUTED));
            finder_row(("reference", i), i == palette.selected)
                .child(code)
                .child(place)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.dispatch(Action::PaletteChoose { index: Some(i) }, this.input, window, cx);
                }))
                .into_any_element()
        });
        let rows = rows.collect();
        let most = if list.more { " or more" } else { "" };
        let count = if shown < all { format!("first {shown} of {all}{most}") } else { format!("{all}{most}") };
        let foot = finder_foot([("↵", "open")], Some(("", count)));
        let field = self.finder_field(
            Some(format!("Where {} is used", if list.word.is_empty() { "it" } else { &list.word }).into()),
            "Find a file or code",
            cx,
        );
        palette_box(self.finder(field, rows, "Nothing matches", foot), crate::ui::dialog::DIM, cx)
    }

    /// The palette's field: a magnifier, what it is in (`scope`), the words typed.
    fn finder_field(&self, scope: Option<SharedString>, hint: &'static str, cx: &mut Context<Self>) -> gpui::Div {
        let icon = gpui::svg().path("icons/search.svg").size(px(16.)).flex_none().text_color(rgb(theme::MUTED));
        let scope = scope.map(|scope| {
            let chip = div().flex_none().max_w(px(220.)).px(px(theme::SPACE_2)).py(px(theme::SPACE_0_5));
            chip.rounded(px(theme::RADIUS_SM)).bg(rgb(theme::SELECTED)).text_xs().child(crate::cut_text(scope))
        });
        let field = div().flex_1().min_w_0().flex().text_size(px(16.)).child(self.render_field(hint, cx));
        let line = div().h(px(48.)).flex_none().px(px(theme::SPACE_4)).flex().items_center().gap(px(theme::SPACE_3));
        line.border_b_1().border_color(rgb(theme::BORDER)).child(icon).children(scope).child(field)
    }

    /// The palette's panel: its field, its rows scrolling, its keys.
    fn finder(&self, field: gpui::Div, rows: Vec<gpui::AnyElement>, empty: &'static str, foot: gpui::Div) -> gpui::Div {
        let none = rows.is_empty().then(|| {
            div().px(px(theme::SPACE_4)).py(px(theme::SPACE_4)).text_xs().text_color(rgb(theme::MUTED)).child(empty)
        });
        let list = div().id("palette-rows").flex_1().min_h_0().overflow_y_scroll().p(px(theme::SPACE_1_5));
        let list = self.bars.area("palette", list.children(rows), theme::RAISED);
        let panel = dialog::floating(720.).max_w_full().max_h(px(520.)).overflow_hidden().child(field);
        panel.children(none.is_none().then_some(list)).children(none).child(foot)
    }
}

/// A row of the palette: a fill inset in the list while `selected` or under the pointer.
fn finder_row(id: impl Into<gpui::ElementId>, selected: bool) -> gpui::Stateful<gpui::Div> {
    dialog::filter_row(id, selected).h(px(34.)).px(px(10.)).gap(px(10.)).rounded(px(theme::RADIUS_MD))
}

/// The palette's foot: what each key does now, and a note or a last key at its right end.
fn finder_foot(
    keys: impl IntoIterator<Item = (&'static str, &'static str)>,
    end: Option<(&'static str, String)>,
) -> gpui::Div {
    let key = |key: &'static str, does: SharedString| {
        let cap = (!key.is_empty()).then(|| div().text_color(rgb(theme::TEXT)).child(key));
        div().flex_none().flex().gap(px(5.)).children(cap).child(does)
    };
    let foot = div().h(px(32.)).flex_none().px(px(theme::SPACE_4)).flex().items_center().gap(px(theme::SPACE_4));
    foot.border_t_1()
        .border_color(rgb(theme::BORDER))
        .text_xs()
        .text_color(rgb(theme::MUTED))
        .children(keys.into_iter().map(|(cap, does)| key(cap, does.into())))
        .child(div().flex_1())
        .children(end.map(|(cap, does)| key(cap, does.into())))
}

/// A place's row: its mark, its name, where it is, a task's number and age, each in its column;
/// under them the words it was found by, if the row does not show them.
fn place_row(row: gpui::Stateful<gpui::Div>, place: &PlaceRow, query: &str, now: u64) -> gpui::Stateful<gpui::Div> {
    let lit = place.lit(query);
    let small = || div().flex_none().w(px(34.)).text_xs().text_color(rgb(theme::MUTED)).text_right();
    // A workspace or a checkout has neither: its folder takes the room.
    let task = if let Place::Task(id) = place.place { Some(id.to_string()) } else { None };
    let when = task.is_some().then(|| place.at.map(|at| age(at, now)).unwrap_or_default());
    let line = div()
        .h(px(34.))
        .w_full()
        .flex()
        .items_center()
        .gap(px(10.))
        .child(div().w(px(theme::ICON_SM)).flex_none().flex().justify_center().child(place_mark(place)))
        .child(lit_text(&place.name, &lit.name, None).flex_1())
        .child(
            lit_text(&place.detail, &lit.detail, Some(theme::TEXT))
                .max_w(px(280.))
                .text_xs()
                .text_color(rgb(theme::MUTED)),
        )
        .children(task.is_some().then(|| {
            // A stack's newest, and how many more.
            let words = place.pr().map(|(number, more)| match more {
                0 => format!("PR #{number}"),
                more => format!("PR #{number} +{more}"),
            });
            let line = small().w_auto().min_w(px(76.)).whitespace_nowrap().children(words);
            line.when(lit.pr, |d| d.text_color(rgb(theme::TEXT)).font_weight(FontWeight::BOLD))
        }))
        .children([task, when].into_iter().flatten().map(|words| small().child(words)));
    let why = lit.why.map(|why| {
        let words = lit_text(&why.text, &why.hits, Some(theme::TEXT)).flex_1();
        let line = div().pl(px(theme::ICON_SM + 10.)).pb(px(theme::SPACE_2)).mt(px(-4.)).w_full().flex();
        line.gap(px(theme::SPACE_2)).text_xs().text_color(rgb(theme::MUTED)).child(why.label).child(words)
    });
    row.h_auto().flex_col().gap_0().child(line).children(why)
}

/// A task's state as a mark: a dot in its colour, a ring while nothing is under way. Another
/// place's kind.
fn place_mark(place: &PlaceRow) -> gpui::AnyElement {
    match place.state {
        Some(state @ (Group::Captured | Group::OnHold)) => {
            let ring = div().size(px(8.)).rounded_full().border_1();
            ring.border_color(rgb(theme::task(state))).into_any_element()
        }
        Some(state) => crate::home::dot(theme::task(state)).into_any_element(),
        None => {
            let icon = gpui::svg().path(kind(&place.place).1).size(px(theme::ICON_SM));
            icon.text_color(rgb(theme::MUTED)).into_any_element()
        }
    }
}

/// `text` on one line, cut to its room, its chars at `hits` bold (and in `colour`).
pub(crate) fn lit_text(text: &str, hits: &[usize], colour: Option<theme::Token>) -> gpui::Div {
    // Drawn bold, the unlit runs set back to normal: `cut_text`'s room measures it bold, never short.
    let style = HighlightStyle {
        font_weight: Some(FontWeight::BOLD),
        color: colour.map(|c| rgb(c).into()),
        ..Default::default()
    };
    let plain = HighlightStyle { font_weight: Some(FontWeight::NORMAL), ..Default::default() };
    let mut runs = Vec::new();
    let mut end = 0;
    for range in lit_ranges(text, hits.iter().copied()) {
        runs.extend((end < range.start).then(|| (end..range.start, plain)));
        end = range.end;
        runs.push((range, style));
    }
    runs.extend((end < text.len()).then(|| (end..text.len(), plain)));
    // One line, as `cut_text`: a newline is one byte, as the space, so the runs stay put.
    let text = SharedString::from(text.replace('\n', " "));
    crate::cut_over(text.clone(), StyledText::new(text).with_highlights(runs)).font_weight(FontWeight::BOLD)
}

/// A file's row, as VS Code's quick open: its kind's swatch (`city_kinds`' colours), its name,
/// then its folder muted and cut first; the letters the query matched in bold.
fn file_row(row: gpui::Stateful<gpui::Div>, file: &FileRow) -> gpui::Stateful<gpui::Div> {
    let kind = ottospace_core::city_kinds::kind(&file.path);
    let swatch = div()
        .size(px(8.))
        .flex_none()
        .rounded(px(2.))
        .bg(rgb(kind.map_or(crate::look::hex(theme::BORDER_STRONG), |k| crate::look::by_day(k.colour()))));
    let (folder, name) = file.path.rsplit_once('/').unwrap_or(("", &file.path));
    let skip = file.path.chars().count() - name.chars().count();
    let lit = |text: &str, from: usize, colour: Option<theme::Token>| {
        let hits: Vec<usize> = file.hits.iter().filter_map(|at| at.checked_sub(from)).collect();
        lit_text(text, &hits, colour)
    };
    let name = lit(name, skip, None).flex_shrink_0().max_w_full();
    let folder = (!folder.is_empty())
        .then(|| lit(folder, 0, Some(theme::TEXT)).flex_1().text_xs().text_color(rgb(theme::MUTED)));
    let words = div().flex_1().min_w_0().flex().items_baseline().gap_2().child(name).children(folder);
    row.child(swatch).child(words)
}

/// The byte ranges of `text` over its chars at `hits`, each run of them one range.
fn lit_ranges(text: &str, hits: impl Iterator<Item = usize>) -> Vec<std::ops::Range<usize>> {
    let hits: std::collections::BTreeSet<usize> = hits.collect();
    let mut ranges: Vec<std::ops::Range<usize>> = Vec::new();
    for (_, (byte, c)) in text.char_indices().enumerate().filter(|(at, _)| hits.contains(at)) {
        match ranges.last_mut() {
            Some(last) if last.end == byte => last.end = byte + c.len_utf8(),
            _ => ranges.push(byte..byte + c.len_utf8()),
        }
    }
    ranges
}

/// A heading over go-to's rows.
fn goto_heading(words: &'static str) -> gpui::Div {
    div().h(px(24.)).px(px(10.)).flex().items_center().text_xs().text_color(rgb(theme::MUTED)).child(words)
}

/// The most characters of a reference's place.
const PLACE: usize = 48;

/// The palette's box near the top, over the workspace dimmed by `dim`. A click outside closes it.
fn palette_box(panel: gpui::Div, dim: f32, cx: &mut Context<Workspace>) -> gpui::Stateful<gpui::Div> {
    dialog::backdrop("palette-backdrop", dim, Action::ClosePalette, cx)
        .pt(px(72.))
        .px_4()
        .flex()
        .flex_col()
        .items_center()
        .child(panel)
}

/// A place's kind, as the state names it, and its section's icon.
fn kind(place: &Place) -> (&'static str, &'static str) {
    match place {
        Place::Workspace(_) => ("workspace", "icons/workbook.svg"),
        Place::Checkout(_) => ("checkout", "icons/repos.svg"),
        Place::Task(_) => ("task", "icons/tasks.svg"),
    }
}

thread_local! {
    /// Where each part of a palette row was last drawn, by `<part>:<row>`: for the state.
    static DRAWN: std::cell::RefCell<std::collections::BTreeMap<String, gpui::Bounds<gpui::Pixels>>> =
        std::cell::RefCell::default();
}

/// An invisible layer over its parent that notes where it shows, as `<part>:<row>`: none for a
/// part scrolled out of the list.
fn note(part: &str, row: usize) -> gpui::AnyElement {
    let key = format!("{part}:{row}");
    let note = move |bounds: gpui::Bounds<gpui::Pixels>, window: &mut Window, _: &mut App| {
        let shown = bounds.intersect(&window.content_mask().bounds);
        if shown.size.width > px(1.) && shown.size.height > px(1.) {
            DRAWN.with_borrow_mut(|drawn| drawn.insert(key, shown));
        }
    };
    gpui::canvas(note, |_, _, _, _| {}).absolute().top_0().left_0().size_full().into_any_element()
}

/// A flag's row: the stage's icon, its title, id and key over its description, then On or Off.
pub(crate) fn flag_row(row: gpui::Stateful<gpui::Div>, i: usize, choice: &FeatureChoice) -> gpui::Stateful<gpui::Div> {
    let feature = choice.feature;
    let title = div()
        .flex()
        .items_center()
        .gap(px(theme::SPACE_1_5))
        .child(div().flex_none().child(feature.title()))
        .child(div().flex_none().text_xs().text_color(rgb(theme::MUTED)).child(feature.name()))
        .children(feature.key().map(|key| ui::pill(key, ui::Pill::Key { lit: false, small: true }).flex_none()));
    let (state, colour) = if choice.on { ("On", theme::PRIMARY) } else { ("Off", theme::MUTED) };
    // The title's line: the icon and On or Off sit level with it.
    let line = || div().h(px(ui::TITLE_LINE)).flex_none().flex().items_center();
    // As tall as its lines, padded alike above and below: a one-line description, a shorter row.
    let text = ui::two_lines(title, feature.description()).flex_1().relative().child(note("text", i));
    row.h_auto()
        .py(px(theme::SPACE_1_5))
        .items_start()
        .child(line().w(px(theme::ICON_SM)).children(stage_icon(i, feature.stage())))
        .child(text)
        .child(line().w(px(24.)).justify_end().text_xs().text_color(rgb(colour)).child(state))
}

/// A row of What Runs…: its title over what sets it off and where it is, or why it failed; then how it stands.
fn run_row(row: gpui::Stateful<gpui::Div>, i: usize, run: &what_runs::Row) -> gpui::Stateful<gpui::Div> {
    let says = run.note(|ms| ottospace_core::calendar::clock(ms, crate::calendar::zone_offset(ms)));
    let colour = match (run.failed(), run.state) {
        (Some(_), _) => theme::ERROR,
        (None, what_runs::State::Waits) => theme::WARNING,
        _ => theme::MUTED,
    };
    let why = run.failed().map(String::from);
    // What it is first: a long failure is cut, and whole in the hover.
    let under = why.iter().fold(run.about(), |about, why| format!("{about} · {why}"));
    let text = ui::two_lines(crate::cut_text(run.title.clone()), under).flex_1().relative().child(note("text", i));
    row.h_auto()
        .py(px(theme::SPACE_1_5))
        .when(run.state == what_runs::State::Replaced, |row| row.opacity(0.55))
        .child(text)
        .child(div().flex_none().text_xs().text_color(rgb(colour)).child(says))
        .when_some(why, |row, why| {
            row.tooltip(move |_, cx| gpui::AnyView::from(cx.new(|_| Tooltip(why.clone().into()))))
        })
}

/// A flask for an Experimental flag, its stage on hover; a Preview one has none.
fn stage_icon(i: usize, stage: Stage) -> Option<gpui::Stateful<gpui::Div>> {
    let icon = ui::stage_icon(stage)?;
    let tip = move |_: &mut Window, cx: &mut App| gpui::AnyView::from(cx.new(|_| Tooltip(stage.label().into())));
    Some(div().id(("stage", i)).relative().child(icon).child(note("stage", i)).tooltip(tip))
}

/// What is under a command's name.
fn about(item: &Item) -> &'static str {
    match item.command {
        Some(command) => command.description(),
        None if item.group == OWN_GROUP => OWN_ABOUT,
        None => BUILT_IN_ABOUT,
    }
}

/// A palette row: its command (none: the user's own, or one of `config.builtins.ts`), group and name, its key, and the flag it turns while it lists flags.
struct Item {
    command: Option<Command>,
    group: &'static str,
    name: String,
    key: Option<String>,
    flag: Option<FeatureChoice>,
}

/// The palette's rows. While it lists tasks, each task is a row of Move Tab to…, under "Move to";
/// while it lists flags, each a row of Features…; while it lists themes, each a row of Color Theme….
fn palette_items(palette: &Palette, keymap: &Keymap) -> Vec<Item> {
    let item = |command, group, name, key, flag| Item { command, group, name, key, flag };
    if palette.tasks.is_some() {
        let task =
            |choice: &TaskChoice| item(Some(Command::MoveTabToTask), "Move to", choice.title.clone(), None, None);
        return palette.task_matches().into_iter().map(task).collect();
    }
    if palette.features.is_some() {
        let flag = |choice: &FeatureChoice| {
            let (title, key) = (choice.feature.title().to_string(), choice.feature.key().map(String::from));
            item(Some(Command::Features), "Features", title, key, Some(choice.clone()))
        };
        return palette.feature_matches().into_iter().map(flag).collect();
    }
    if palette.themes.is_some() {
        let theme = |choice: &ThemeChoice| {
            let note = match choice {
                _ if choice.broken => Some("cannot be used".to_string()),
                _ if choice.on => Some("in use".to_string()),
                _ => choice.from.clone(),
            };
            item(Some(Command::ColorTheme), "Theme", choice.name.clone(), note, None)
        };
        return palette.theme_matches().into_iter().map(theme).collect();
    }
    if palette.runs.is_some() {
        let run = |row: &what_runs::Row| item(Some(Command::WhatRuns), "Runs", row.title.clone(), None, None);
        return palette.run_matches().into_iter().map(run).collect();
    }
    let own_key = |title: &String, built_in| action_key(keymap, &OwnCommand { title: title.clone(), built_in });
    let command = |row: Row| match row {
        Row::Command(c) => item(Some(c), c.group().label(), c.name().to_string(), key_of(keymap, c), None),
        Row::Own(title) => {
            let key = own_key(&title, false);
            item(None, OWN_GROUP, title, key, None)
        }
        Row::BuiltIn(title) => {
            let key = own_key(&title, true);
            item(None, ottospace_core::commands::Group::App.label(), title, key, None)
        }
    };
    palette.matches().into_iter().map(command).collect()
}

/// Opens the user's folder, or a file in it, as Finder would. A test run that named no folder has none.
fn open_in_user_folder(file: Option<&str>) -> Result<(), String> {
    let Some(home) = config::get().home.as_ref() else { return Err("no Taloplex folder in this run".into()) };
    let path = file.map_or_else(|| home.clone(), |file| home.join(file));
    if !path.exists() {
        return Err(format!("{} does not exist yet", path.display()));
    }
    // `-t`: a text file opens in the text editor, not in whatever claims `.json`.
    let mut open = std::process::Command::new("open");
    open.args(file.map(|_| "-t")).arg(&path);
    open.spawn().map(drop).map_err(|err| format!("open: {err}"))
}

#[cfg(test)]
mod tests {
    use gpui::{KeyBinding, MenuItem};
    use ottospace_core::commands::ALL;

    use super::*;

    /// Every menu item that is no text-field edit, by name and the action it dispatches.
    fn walk(items: &[MenuItem], out: &mut Vec<(String, &'static str)>) {
        for item in items {
            match item {
                MenuItem::Action { name, action, os_action: None } => out.push((name.to_string(), action.name())),
                MenuItem::Submenu(menu) => walk(&menu.items, out),
                _ => {}
            }
        }
    }

    fn menu_items() -> Vec<(String, &'static str)> {
        let mut out = Vec::new();
        for menu in menus::app_menus() {
            walk(&menu.items, &mut out);
        }
        out
    }

    /// The palette lists the menu bar: a menu item with no command, or a command in no menu, fails.
    #[test]
    fn every_menu_item_is_a_command_of_the_same_name() {
        let mut items = menu_items();
        // The palette's own items open it: they are no rows of it.
        items.retain(|(_, action)| {
            *action != gpui::Action::name(&CommandPalette) && *action != gpui::Action::name(&GoToPlace)
        });
        // Window ▸ Zoom is the green button's: the palette has Fill the Whole Display.
        items.retain(|(_, action)| *action != gpui::Action::name(&ZoomWindow));
        let commands: Vec<(String, &'static str)> =
            ALL.iter().map(|c| (c.name().to_string(), action(*c).name())).collect();
        for item in &items {
            assert!(commands.contains(item), "menu item {item:?} is no command");
        }
        for command in &commands {
            assert!(items.contains(command), "command {command:?} is in no menu");
        }
    }

    #[test]
    fn a_command_shows_its_first_key() {
        let keymap = Keymap::new(vec![
            KeyBinding::new("cmd-alt-left", FocusLeft, None),
            KeyBinding::new("cmd-alt-h", FocusLeft, None),
            KeyBinding::new("cmd-shift-d", SplitDown, None),
            KeyBinding::new("cmd-ctrl-a", AxOverlay, None),
        ]);
        assert_eq!(key_of(&keymap, Command::FocusLeft).as_deref(), Some("⌘⌥←"));
        assert_eq!(key_of(&keymap, Command::SplitDown).as_deref(), Some("⌘⇧D"));
        assert_eq!(key_of(&keymap, Command::AxOverlay).as_deref(), Some("⌘⌃A"));
        assert_eq!(key_of(&keymap, Command::Quit), None);
    }
}
