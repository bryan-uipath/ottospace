//! UI colours by name (`Token`) and their values (`Theme`): the apollo-ui future-dark scheme, plus one
//! accent per key mode.

use crate::activity::{Level, Pulse, Station};
use crate::model::Mode;
use crate::tasks::Group;

/// Lists every token once, with its value in the dark theme.
macro_rules! tokens {
    ($($name:ident = $dark:literal,)*) => {
        /// A colour by what it is for: the core names it, a `Theme` gives it its value.
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
        pub enum Token { #[default] $($name,)* }

        const COUNT: usize = [$(Token::$name),*].len();
        /// Every token.
        pub const ALL: [Token; COUNT] = [$(Token::$name),*];

        impl Theme {
            /// ottospace's own colours.
            pub const DARK: Theme = Theme { ink: [$($dark),*], ansi: DARK_ANSI };
        }
    };
}

tokens! {
    Background = 0x09090b,
    Raised = 0x18181b,
    Well = 0x101013,
    Selected = 0x27272a,
    Border = 0x27272a,
    BorderStrong = 0x3f3f46,
    ScrollThumbHover = 0x52525b,
    ScrollThumbHeld = 0x71717a,
    Text = 0xfafafa,
    TextSoft = 0xd4d4d8,
    Muted = 0x9f9fa9,
    Subtle = 0x52525b,
    Primary = 0x00b8db,
    Sleeping = 0x155e75,
    App = 0xff8904,
    Pick = 0x00d492,
    Armed = 0x7bf1a8,
    Visual = 0xa684ff,
    Compose = 0x9ae600,
    List = 0xfb64b6,
    Confirm = 0xff6467,
    Mark = 0x51a2ff,
    Command = 0xed6aff,
    Inspect = 0x8ec5ff,
    Error = 0xff8484,
    Recording = 0xff6467,
    Selection = 0x155e75,
    Sneak = 0xffb900,
    Captured = 0x71717a,
    OnHold = 0x52525c,
    Seal = 0x34c38f,
    OnlyMe = 0xe0b040,
    Info = 0x00d3f2,
    MeetingAway = 0x7c86a2,
    IdentityRed = 0xf87171,
    IdentityIndigo = 0x818cf8,
    IdentityOrange = 0xfb923c,
    IdentityPink = 0xf472b6,
    IdentityLime = 0xbef264,
    IdentityPurple = 0xc084fc,
    IdentityTan = 0xd6a77a,
    IdentityTeal = 0x5eead4,
    OnAccent = 0x09090b,
    AgentSee = 0x00b8db,
    SpeakerThem = 0x00b8db,
    SpeakerMe = 0x00d492,
    NeedsYou = 0xffb900,
    Warning = 0xffb900,
    Running = 0x00b8db,
    Done = 0x00d492,
    ModeNormal = 0x00b8db,
    Added = 0x00d492,
    Removed = 0xff8484,
    Modified = 0xffb900,
    Meeting = 0xffb900,
    MeetingFocus = 0x00d492,
    StationModel = 0xa684ff,
    StationFiles = 0x00d492,
    StationShell = 0xff8904,
    StationNetwork = 0x00b8db,
    StationMcp = 0x8ec5ff,
    StationApps = 0x00b8db,
    StationAgents = 0xed6aff,
    StationSkills = 0x9ae600,
    StationMemory = 0xfb64b6,
    SyntaxKeyword = 0xa684ff,
    SyntaxType = 0x8ec5ff,
    SyntaxString = 0x00d492,
    SyntaxNumber = 0xff8904,
    SyntaxComment = 0x9f9fa9,
    SyntaxKey = 0x00b8db,
    SyntaxFunction = 0xffb900,
    SyntaxPunctuation = 0xd4d4d8,
    SyntaxHunk = 0x51a2ff,
    SkylineGrew = 0x3ecf96,
    SkylineShrank = 0xf45c80,
    SkylineEven = 0x686e96,
    SkylineOld = 0xcd5caa,
    SkylineNew = 0x54aade,
    SkylineCommits = 0x3c326e,
    SkylineMark = 0xa77bea,
    CityTenanted = 0x1a1830,
}

/// A value, `0xRRGGBB`, for every token. Design: `docs/ai/theming.md`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Theme {
    ink: [u32; COUNT],
    /// A terminal's 16 colours: black, red, green, yellow, blue, magenta, cyan, white, then bright.
    pub ansi: [u32; 16],
}

const DARK_ANSI: [u32; 16] = [
    0x3f3f46, 0xff6467, 0x00d492, 0xffb900, 0x51a2ff, 0xc27aff, 0x00d3f2, 0xd4d4d8, //
    0x71717b, 0xff8484, 0x5ee9b5, 0xffd230, 0x8ec5ff, 0xdab2ff, 0x53eafd, 0xfafafa,
];

impl Theme {
    pub const fn hex(&self, token: Token) -> u32 {
        self.ink[token as usize]
    }

    /// `token`'s colour as a ground words in `TEXT` read on (4.5:1), its hue kept: a ghost cursor's tag.
    pub fn under_text(&self, token: Token) -> u32 {
        let colour = self.hex(token);
        crate::theme_vscode::readable(colour, &[self.hex(TEXT)], 4.5).unwrap_or(colour)
    }

    pub(crate) fn set(&mut self, token: Token, hex: u32) {
        self.ink[token as usize] = hex;
    }
}

pub const BACKGROUND: Token = Token::Background;
/// Bars, pane headers, the secondary bar.
pub const RAISED: Token = Token::Raised;
/// An open sidebar group's well: halfway from `RAISED` (the sidebar) to `BACKGROUND`, a subtle dip.
pub const WELL: Token = Token::Well;
/// Selected rows and hovered controls.
pub const SELECTED: Token = Token::Selected;
pub const BORDER: Token = Token::Border;
pub const BORDER_STRONG: Token = Token::BorderStrong;
/// A scrollbar's thumb: at rest, under the pointer, held. The track is clear.
pub const SCROLL_THUMB: Token = BORDER_STRONG;
pub const SCROLL_THUMB_HOVER: Token = Token::ScrollThumbHover;
pub const SCROLL_THUMB_HELD: Token = Token::ScrollThumbHeld;
pub const TEXT: Token = Token::Text;
pub const MUTED: Token = Token::Muted;
/// The accent: the primary button, links, what is picked. Never a state: a theme may make it amber.
pub const PRIMARY: Token = Token::Primary;
/// Words on a filled button, pill or label.
pub const ON_ACCENT: Token = Token::OnAccent;
/// It waits for the person: a task, a question, a permission.
pub const NEEDS_YOU: Token = Token::NeedsYou;
/// Something is off, or not there yet; nothing waits for the person.
pub const WARNING: Token = Token::Warning;
pub const RUNNING: Token = Token::Running;
/// Finished, or well: a passed check, an answered question, a machine online.
pub const DONE: Token = Token::Done;
/// A change's lines and files, in lists and diffs. The city has brighter ones (`review::Status::colour`).
pub const ADDED: Token = Token::Added;
pub const REMOVED: Token = Token::Removed;
pub const MODIFIED: Token = Token::Modified;
/// `RUNNING` dimmed: an agent asleep until its own wake.
pub const SLEEPING: Token = Token::Sleeping;
pub const APP: Token = Token::App;
pub const PICK: Token = Token::Pick;
/// A routine armed to fire by itself: a light green beside running's cyan, apart from done's.
pub const ARMED: Token = Token::Armed;
pub const VISUAL: Token = Token::Visual;
/// A merged pull request's mark: GitHub's violet.
pub const MERGED: Token = VISUAL;
/// The new-task box is open.
pub const COMPOSE: Token = Token::Compose;
/// List mode: the secondary bar has the keyboard.
pub const LIST: Token = Token::List;
/// The quit question is up.
pub const CONFIRM: Token = Token::Confirm;
/// A mark has the keyboard.
pub const MARK: Token = Token::Mark;
/// The command palette is open.
pub const COMMAND: Token = Token::Command;
/// The accessibility inspector's filter has the keyboard.
pub const INSPECT: Token = Token::Inspect;
pub const ERROR: Token = Token::Error;
/// A transcript is on: its dot and time.
pub const RECORDING: Token = Token::Recording;
/// Agent mode at See: cyan. At See and act: the needs-you amber. The pane's header
/// line takes the level's colour.
pub const AGENT_SEE: Token = Token::AgentSee;
pub const AGENT_ACT: Token = NEEDS_YOU;
/// Selected terminal text: a muted cyan, dark enough for light text on it.
pub const SELECTION: Token = Token::Selection;
/// Sneak labels: a solid amber pill with dark text, readable over any app.
pub const SNEAK: Token = Token::Sneak;

/// Spacing in points: GPUI's steps (`p_0p5` … `p_3`) at its 16-point rem. The shell's
/// components (`ui`) take these, not GPUI's names.
pub const SPACE_0_5: f32 = 2.;
pub const SPACE_1: f32 = 4.;
pub const SPACE_1_5: f32 = 6.;
pub const SPACE_2: f32 = 8.;
pub const SPACE_3: f32 = 12.;
pub const SPACE_4: f32 = 16.;
/// Type sizes in points: a small key cap, `text_xs`, a sidebar row, a dialog's title.
pub const TEXT_2XS: f32 = 10.;
pub const TEXT_XS: f32 = 12.;
pub const TEXT_ROW: f32 = 13.;
pub const TEXT_SM: f32 = 14.;
/// Corner radii in points: `rounded_sm`, `rounded_md`.
pub const RADIUS_SM: f32 = 4.;
pub const RADIUS_MD: f32 = 6.;
/// A labelled button's height, and icon sizes, in points.
pub const CONTROL: f32 = 22.;
pub const ICON_SM: f32 = 14.;
pub const ICON: f32 = 20.;

/// A notice's level: its toast card's left edge and glyph; the card and its words are neutral. A
/// meeting's is a warning's amber, told apart by its glyph.
pub fn notice(level: crate::notice::Level) -> Token {
    match level {
        crate::notice::Level::Error => ERROR,
        crate::notice::Level::Meeting => MEETING,
        crate::notice::Level::Warning => WARNING,
        crate::notice::Level::Info => Token::Info,
    }
}

/// A task's colour by its inbox heading: its node on the home screen.
pub fn task(group: Group) -> Token {
    match group {
        Group::NeedsYou => NEEDS_YOU,
        Group::Running => RUNNING,
        Group::Sleeping => SLEEPING,
        Group::Captured => Token::Captured,
        Group::OnHold => Token::OnHold,
        Group::Done => DONE,
    }
}

/// A dial's centre, as a task of that state: idle as captured, ended as on hold.
pub fn pulse(pulse: Pulse) -> Token {
    match pulse {
        Pulse::Running => task(Group::Running),
        Pulse::NeedsYou => task(Group::NeedsYou),
        Pulse::Idle => task(Group::Captured),
        Pulse::Ended => task(Group::OnHold),
        Pulse::Error => ERROR,
    }
}

/// A dial's context ring: muted, then amber, then red.
pub fn level(level: Level) -> Token {
    match level {
        Level::Calm => MUTED,
        Level::Amber => WARNING,
        Level::Red => ERROR,
    }
}

/// A core's dot: grey while idle, green at work, amber busy, red pegged.
pub fn heat(heat: crate::load::Heat) -> Token {
    match heat {
        crate::load::Heat::Idle => BORDER_STRONG,
        crate::load::Heat::Working => DONE,
        crate::load::Heat::Busy => WARNING,
        crate::load::Heat::Pegged => ERROR,
    }
}

/// A dial's stations, each its own hue; the ones that are not tools grey.
pub fn station(station: Station) -> Token {
    match station {
        Station::You => TEXT,
        Station::Model => Token::StationModel,
        Station::Files => Token::StationFiles,
        Station::Shell => Token::StationShell,
        Station::Network => Token::StationNetwork,
        Station::Mcp => Token::StationMcp,
        Station::Apps => Token::StationApps,
        Station::Agents => Token::StationAgents,
        Station::Skills => Token::StationSkills,
        Station::Memory => Token::StationMemory,
        Station::Hooks | Station::Other => MUTED,
    }
}

/// Tasks' identity colours (`Task::colour`): their badges and the underline of their tabs. Hues
/// apart from each other and from the state colours above.
pub const IDENTITY: [Token; crate::tasks::COLOURS as usize] =
    // Neighbours in the order given are far apart: the first tasks look the most different.
    [
        Token::IdentityRed,
        Token::IdentityIndigo,
        Token::IdentityOrange,
        Token::IdentityPink,
        Token::IdentityLime,
        Token::IdentityPurple,
        Token::IdentityTan,
        Token::IdentityTeal,
    ];

/// The names of `IDENTITY`'s colours, in its order: what `calendar_colors` may name.
pub const IDENTITY_NAMES: [&str; crate::tasks::COLOURS as usize] =
    ["red", "indigo", "orange", "pink", "lime", "purple", "tan", "teal"];

/// The place in `IDENTITY` of a colour named as `IDENTITY_NAMES` names it, case and spaces ignored.
pub fn identity_named(name: &str) -> Option<u8> {
    IDENTITY_NAMES.iter().position(|n| n.eq_ignore_ascii_case(name.trim())).map(|at| at as u8)
}

/// A meeting with a call link, on the band and in the Calendar section.
pub const MEETING: Token = Token::Meeting;
/// A meeting with no call link: time held, drawn under the calls.
pub const MEETING_BLOCK: Token = MUTED;
/// A focus block (`calendar::focus`): green, apart from a call's amber and a block's grey.
pub const MEETING_FOCUS: Token = Token::MeetingFocus;
/// Out of office.
pub const MEETING_AWAY: Token = Token::MeetingAway;

/// A task's identity colour; with none, the muted grey.
pub fn identity(colour: Option<u8>) -> Token {
    colour.and_then(|at| IDENTITY.get(usize::from(at))).copied().unwrap_or(MUTED)
}

/// The one colour that changes with the mode. It marks the status pill and the focused pane.
pub fn accent(mode: Mode) -> Token {
    match mode {
        Mode::Normal => Token::ModeNormal,
        Mode::App => APP,
        Mode::Pick => PICK,
        Mode::Palette | Mode::Clone => COMMAND,
        Mode::Inspect => INSPECT,
        Mode::Visual => VISUAL,
        Mode::List => LIST,
        Mode::Compose => COMPOSE,
        Mode::Sneak => SNEAK,
        Mode::Confirm => CONFIRM,
        Mode::Mark => MARK,
        // The amber of what is drawn. Sneak mode, the other amber, is never on with it.
        Mode::Annotate => SNEAK,
        // Keys go to another program, as in an app pane.
        Mode::Talk => APP,
    }
}

/// Height of the focused pane's line along its header's foot, in points: a window's title bar
/// separator, not an outline.
pub const FOCUS_LINE: f32 = 2.0;

/// The colour of that line: the mode's accent on the focused pane; none while the keyboard is in
/// the bar or the drawer (list mode, a conversation, the new-task box, the inspector).
pub fn focus_line(focused: bool, mode: Mode) -> Option<Token> {
    match mode {
        _ if !focused => None,
        Mode::List | Mode::Talk | Mode::Compose | Mode::Inspect => None,
        mode => Some(accent(mode)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_focused_pane_has_a_line_and_only_while_the_workspace_has_the_keyboard() {
        assert_eq!(focus_line(true, Mode::Normal), Some(Token::ModeNormal));
        assert_eq!(focus_line(true, Mode::App), Some(APP));
        assert_eq!(focus_line(true, Mode::Sneak), Some(SNEAK));
        assert_eq!(focus_line(false, Mode::Normal), None);
        for mode in [Mode::List, Mode::Talk, Mode::Compose, Mode::Inspect] {
            assert_eq!(focus_line(true, mode), None, "{mode:?}");
        }
    }

    #[test]
    fn identity_colours_are_apart_from_each_other_and_from_the_state_colours() {
        // By value: two names are always apart.
        let hex = |token| Theme::DARK.hex(token);
        let states = [Group::NeedsYou, Group::Running, Group::Sleeping, Group::Captured, Group::OnHold, Group::Done];
        let states = states.map(task).map(hex);
        for (at, colour) in IDENTITY.map(hex).iter().enumerate() {
            assert!(!IDENTITY[..at].iter().any(|t| hex(*t) == *colour) && !states.contains(colour), "{colour:06x}");
        }
        assert_eq!((identity(Some(1)), identity(Some(200)), identity(None)), (IDENTITY[1], MUTED, MUTED));
    }

    #[test]
    fn words_read_on_each_identity_colour_as_a_ground() {
        let grounds = IDENTITY.map(|token| Theme::DARK.under_text(token));
        for (at, ground) in grounds.iter().enumerate() {
            assert!(crate::theme_vscode::contrast(*ground, Theme::DARK.hex(TEXT)) >= 4.5, "{ground:06x}");
            assert!(!grounds[..at].contains(ground), "{ground:06x} twice");
        }
    }

    #[test]
    fn each_mode_has_its_own_accent() {
        // By value, as above.
        let accent = |mode| Theme::DARK.hex(accent(mode));
        assert_ne!(accent(Mode::Normal), accent(Mode::App));
        assert_ne!(accent(Mode::Normal), accent(Mode::Pick));
        assert_ne!(accent(Mode::App), accent(Mode::Pick));
        let others = [Mode::Normal, Mode::App, Mode::Pick].map(accent);
        assert!(!others.contains(&accent(Mode::Visual)));
    }
}
