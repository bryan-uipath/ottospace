//! The macOS menu bar: the same actions the keys run, findable by name.

use gpui::{Action, Menu, MenuItem, OsAction, SystemMenuType};

use crate::*;

fn item(name: &'static str, action: impl Action) -> MenuItem {
    MenuItem::action(name, action)
}

/// The menu bar.
pub fn app_menus() -> Vec<Menu> {
    let transcribe = [
        MenuItem::separator(),
        item("Start or Stop Transcribing", listen::Transcribe),
        item("Pause or Resume Transcribing", listen::PauseTranscribing),
    ];
    let agent = [
        MenuItem::separator(),
        item("Agent Mode…", agent_mode::AgentMenuKey),
        item("Agent Mode: Off", agent_mode::AgentOff),
        item("Agent Mode: See", agent_mode::AgentSee),
        item("Agent Mode: See and Act", agent_mode::AgentAct),
    ];
    vec![
        Menu {
            name: "Taloplex".into(),
            items: vec![
                item("About Taloplex", About),
                MenuItem::separator(),
                item("Open Settings", commands::EditSettings),
                item("Turn config.ts On or Off", commands::ConfigTs),
                item("What Runs…", commands::WhatRuns),
                MenuItem::separator(),
                MenuItem::os_submenu("Services", SystemMenuType::Services),
                MenuItem::separator(),
                item("Features…", features::ShowFeatures),
                item("Color Theme…", themes::ShowThemes),
                MenuItem::separator(),
                item("Draw the Curtain", commands::DrawCurtain),
                item("Hide Taloplex", Hide),
                MenuItem::separator(),
                item("Quit Taloplex", Quit),
            ],
        },
        Menu {
            name: "File".into(),
            items: vec![
                item("New Tab", NewTab),
                item("Rename Tab", crate::commands::RenameTab),
                item("Move Tab to…", MoveTabToTask),
                MenuItem::separator(),
                item("Add Folder to Repos", AddToRepos),
                item("Delete Done Worktrees…", DeleteDoneWorktrees),
                MenuItem::separator(),
                item("Start Fresh", StartFresh),
                MenuItem::separator(),
                item("Close Pane", ClosePane),
                item("Close Tab", CloseTab),
            ],
        },
        Menu {
            name: "Edit".into(),
            items: vec![
                MenuItem::os_action("Undo", Undo, OsAction::Undo),
                MenuItem::os_action("Redo", Redo, OsAction::Redo),
                MenuItem::separator(),
                MenuItem::os_action("Cut", Cut, OsAction::Cut),
                MenuItem::os_action("Copy", CopySelection, OsAction::Copy),
                MenuItem::os_action("Paste", PasteText, OsAction::Paste),
                MenuItem::os_action("Select All", SelectAll, OsAction::SelectAll),
                MenuItem::separator(),
                item("Select with the Keyboard", VisualMode),
            ],
        },
        Menu {
            name: "View".into(),
            items: [
                item("Open or Collapse the Sidebar", SidebarToggle),
                item("Pin or Float the Sidebar", SidebarPin),
                item("Drive the Bar with the Keyboard", ListMode),
                item("Label the Controls", SneakMode),
                item("Fill the Whole Display", FillDisplay),
                item("Zen", crate::Zen),
                item("Command Palette…", commands::CommandPalette),
                item("Go to Place or File…", commands::GoToPlace),
                item("File Explorer", commands::FileExplorer),
                item("Code City", commands::CodeCity),
                item("File Explorer Below", commands::FileExplorerBelow),
                item("Review Changes", commands::ReviewChanges),
                MenuItem::separator(),
                item("Previous Day in Calendar", commands::CalendarBack),
                item("Next Day in Calendar", commands::CalendarForward),
                item("Today in Calendar", commands::CalendarToday),
            ]
            .into_iter()
            .chain(transcribe)
            .chain([item("Pause or Resume Routines", commands::PauseRoutines)])
            .chain([item("Show Changes", commands::ShowChanges), item("Show Code", commands::ShowCode)])
            .chain([item("Move Pane to Display Two", commands::MovePane)])
            .chain([item("Past Notices", commands::ShowNotices)])
            .chain(agent)
            .chain([
                MenuItem::separator(),
                item("Next Tab", NextTab),
                item("Previous Tab", PrevTab),
                item("Zoom Out or In", zoom::ZoomToggle),
            ])
            .chain([
                MenuItem::separator(),
                item("Go to Welcome", GoHome),
                item("Go Back", GoBack),
                item("Go Forward", GoForward),
            ])
            .chain([
                item("Next in the Drawer's Rail", NextChat),
                item("Previous in the Drawer's Rail", PrevChat),
                item("Hide", HideSpace),
            ])
            .collect(),
        },
        Menu {
            name: "Pane".into(),
            items: [
                item("Terminal Right", SplitRight),
                item("Terminal Below", SplitDown),
                item("New Pane…", PickPane),
                item("New Pane Below…", PickPaneDown),
            ]
            .into_iter()
            .chain([
                item("New Web Page", crate::commands::NewWebPage),
                item("New Web Page Below", crate::commands::NewWebPageBelow),
                item("Inspect Page", crate::commands::WebTools),
                item("Inspect Page Below", crate::commands::WebToolsBelow),
            ])
            .chain([
                MenuItem::separator(),
                item("Focus Left", FocusLeft),
                item("Focus Right", FocusRight),
                item("Focus Up", FocusUp),
                item("Focus Down", FocusDown),
                item("Next Pane", FocusNext),
                item("Previous Pane", FocusPrev),
                MenuItem::separator(),
                item("Resize Left", ResizeLeft),
                item("Resize Right", ResizeRight),
                item("Resize Up", ResizeUp),
                item("Resize Down", ResizeDown),
                item("Even Out the Splits", Equalize),
                item("Fit to the App's Window", FitPane),
                MenuItem::separator(),
                item("Swap Left", SwapLeft),
                item("Swap Right", SwapRight),
                item("Swap Up", SwapUp),
                item("Swap Down", SwapDown),
            ])
            .collect(),
        },
        Menu {
            name: "Tasks".into(),
            items: [item("New Task", NewTask), item("Next Task", NextTask)]
                .into_iter()
                .chain([
                    item("Quick Note", QuickNote),
                    item("New Idea", NewIdea),
                    item("New Idea Below", NewIdeaBelow),
                    item("New Idea in a Workspace", NewIdeaWorkspace),
                    item("New Project", NewProject),
                    item("New To-Do", NewTodo),
                    item("This Week's Focus…", crate::week_focus::WeekFocus),
                    item("Capture the Pane", CapturePane),
                    item("Comment on Any Window", crate::comment::CommentAnywhere),
                ])
                .chain([
                    MenuItem::separator(),
                    // The conversation in the drawer.
                    item("Type in the Conversation", TalkFocus),
                    item("Edit Message in Editor", EditMessage),
                    item("Open or Collapse the Drawer", TalkToggle),
                ])
                .chain([item("Pull the Drawer Out or Back", TalkWide)])
                .chain([item("Stop the Agent", StopAgent), item("Toggle Agent Dial", DialToggle)])
                .chain([item("Recheck Models", commands::RecheckModels)])
                .collect(),
        },
        Menu {
            name: "Developer".into(),
            items: vec![
                item("Accessibility Overlay", AxOverlay),
                item("Accessibility Inspector", commands::AxInspector),
                item("Filter the Accessibility Inspector", commands::InspectorFilter),
                item("Read the Inspected App Again", commands::InspectorRefresh),
                item("Copy State as JSON", commands::CopyState),
                item("Built-ins From This Checkout…", commands::CheckoutBuiltIns),
                item("Built-ins From the App", commands::AppBuiltIns),
                item("Spin the City and Time Its Frames", commands::CitySpin),
                item("Compare Speech Engines", commands::CompareSpeech),
                item("Time Typing in This Terminal", commands::TypingTime),
                item("Open the Settings File", commands::OpenSettings),
                item("Open the Taloplex Folder", commands::OpenFolder),
                item("Bring All Windows Back", commands::BringBack),
            ],
        },
        // Named "Window": AppKit lists the open windows in it.
        Menu { name: "Window".into(), items: vec![item("Zoom", ZoomWindow)] },
        Menu {
            name: "Help".into(),
            items: vec![item("Keys", ShowKeys), item("Reset Key Counts", commands::ResetKeyCounts)],
        },
    ]
}
