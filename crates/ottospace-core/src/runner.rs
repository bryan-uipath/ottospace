//! The agent runners ottospace knows (Claude Code, Codex), and one description of each: what the
//! rest of the code asks of a runner instead of matching on its name. A closed set: a runner is
//! added here, never registered at run time. Pure data. Design: `docs/ai/agent-runners.md`.
//!
//! On the wire (task files, the socket, the settings) a runner is its `name`, a string, read
//! with `RunnerId::named`.

/// One runner.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum RunnerId {
    Claude,
    Codex,
}

impl RunnerId {
    /// Every runner, in the order the `@` menu offers them.
    pub const ALL: [RunnerId; 2] = [RunnerId::Claude, RunnerId::Codex];

    /// The agent started when neither the task nor the settings name one.
    pub const DEFAULT: RunnerId = RunnerId::Claude;

    pub fn spec(self) -> &'static RunnerSpec {
        match self {
            RunnerId::Claude => &CLAUDE,
            RunnerId::Codex => &CODEX,
        }
    }

    /// As typed in an `@agent` tag and kept on the wire: `claude`.
    pub fn name(self) -> &'static str {
        self.spec().name
    }

    /// The runner of a name as kept on the wire: exactly its `name`, small letters.
    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|id| id.name() == name)
    }

    /// The runner whose program a process runs, by its first argument's last part:
    /// `/opt/bin/claude` → Claude. A wrapper's (`node`) is none.
    pub fn of_program(arg0: &str) -> Option<Self> {
        let name = arg0.rsplit('/').next().unwrap_or(arg0);
        Self::ALL.into_iter().find(|id| id.spec().terminal.program == name)
    }
}

/// Everything the core and the shell need to know of a runner.
#[derive(Debug, PartialEq)]
pub struct RunnerSpec {
    pub id: RunnerId,
    /// As typed in an `@agent` tag, and the start of a tag that names a model: `codex-gpt-6-astra`.
    pub name: &'static str,
    /// As a person reads it: `Claude Code`.
    pub display: &'static str,
    /// One character for its kind, at the centre of its conversation's dial.
    pub glyph: &'static str,
    /// The same as a picture (an asset's path): what the dial turns while the model thinks.
    pub icon: &'static str,
    /// The models offered when the settings name none, as its CLI takes them.
    pub models: &'static [&'static str],
    /// Its model ids start with its name, so a tag is the id itself: `claude-opus-5-5`.
    pub ids_named: bool,
    /// How a run is given an effort level (`agents::effort_args`). `None`: it takes none.
    pub effort: Option<Effort>,
    pub terminal: Terminal,
    pub structured: Structured,
    pub disk: Disk,
    pub attach: Attach,
    pub introduced: Introduced,
    /// How a task's agent is given ottospace's MCP server for its run, never through its config
    /// files (`agents::mcp_args`). None: not given; its guidance goes where `introduced` says.
    pub mcp: Option<McpAttach>,
    /// Where a saved agent's instructions go for a run (`agents::run_args`).
    pub instructions: Instructions,
    /// The skills folders it loads (`skills::Group`): what `$skill` offers for it.
    pub skills: &'static [crate::skills::Group],
    /// How its structured mode starts on the caller's settings alone: none of the folder's or the
    /// user's allow rules, MCP servers, hooks, skills or commands, every tool asked. A remote
    /// worker runs only a runner that has it (plan §5). `None`: not known, so not run there.
    pub confined: Option<Confined>,
    /// It runs the dispatcher by threads of its app server: Ask, and a say with no tools, in an isolated
    /// one (no tool but the look-ups given, no instructions, MCP server or hook); the jobs with tools as a
    /// task's agent, its settings held to a floor of ours. `None`: by print mode (`no_tools`).
    pub asked: Option<Asked>,
    /// Its print mode runs with no tools by a flag: the briefer's jobs.
    pub no_tools: bool,
}

/// `RunnerSpec::asked`: what it runs where the file names none, right on plain asks at the least wait (2026-12-27).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Asked {
    pub model: &'static str,
    pub effort: &'static str,
}

/// `RunnerSpec::effort`: its argument and the levels offered where its CLI listed none for a model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Effort {
    pub arg: EffortArg,
    pub levels: &'static [&'static str],
}

/// How a run takes its effort level.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EffortArg {
    /// `<flag> <level>`.
    Flag(&'static str),
    /// A config override: `<flag> <key>="<level>"`.
    Config { flag: &'static str, key: &'static str },
}

/// `RunnerSpec::confined`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Confined {
    /// The environment variable naming its config folder: set to one the caller owns, so the
    /// user's (their settings, plugins, skills, login) is not read. Logged in there on its own.
    pub config_env: &'static str,
    pub sign_in: SignIn,
    /// Its flags. `None`: its wire pins them as it opens its thread (`ottospace_agents::codex::Codex::pinned`).
    pub flags: Option<Flags>,
}

/// `Confined::flags`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Flags {
    pub args: &'static [&'static str],
    /// With `args`: every tool is asked.
    pub ask: &'static [&'static str],
    /// With `args`, in place of `ask`: its own auto mode, which asks only what it does not judge safe. `None`:
    /// it has none, or none known to hold so confined.
    pub auto: Option<&'static [&'static str]>,
    /// With `args`, in place of `ask`: nothing is asked, what is not allowed is refused, but commands that only read. For
    /// `reader_args`. `None`: none known to hold so.
    pub read: Option<&'static [&'static str]>,
    /// The flag that names the only built-in tools it has (`--tools Read,Edit`): any other (a
    /// sub-agent, a scheduler, one added by a later version) is not there to ask about.
    pub tools_flag: &'static str,
    /// Its tools by what the caller checks them as: files (by their paths), questions to the
    /// user, the network, the shell.
    pub files: &'static [&'static str],
    pub asks: &'static [&'static str],
    pub web: &'static [&'static str],
    pub shell: &'static [&'static str],
}

impl Confined {
    /// It may be given `Access::Auto`: its own mode, or its sandbox, holds so confined.
    pub fn has_auto(&self) -> bool {
        self.flags.is_none_or(|f| f.auto.is_some())
    }
}

/// A runner's sign-in, and how a worker makes one of its own (`ottospace-worker login`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SignIn {
    /// Its arguments to sign in, and to say whether it is.
    pub login: &'static [&'static str],
    pub status: &'static [&'static str],
    /// The user's config folder, `~/<config_dir>` unless `config_env` names another, and the file there
    /// that holds the sign-in.
    pub config_dir: &'static str,
    pub file: &'static str,
    /// Variables that carry a sign-in: removed from what a worker runs, so none reaches a tool.
    pub env: &'static [&'static str],
    /// The user's own, where a worker's jobs may use it. `None`: the worker's own alone.
    pub lent: Option<Lent>,
}

/// The user's stored sign-in, lent to a worker's jobs. A worker copies its access token alone into `file` in a config
/// folder of its own, which the CLI reads itself (no variable a tool's process would inherit):
/// never the refresh token (a copy that refreshed would sign the user out) nor the store's other
/// entries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lent {
    /// macOS: the Keychain item (generic password, the user's login name as its account). Elsewhere it is
    /// `SignIn::file`.
    pub keychain_service: &'static str,
    /// The store's JSON: `{<key>: {"accessToken": "...", "expiresAt": <ms>}}`.
    pub key: &'static str,
}

/// How a runner takes an MCP server for one run, and lets its read-only tools run unasked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum McpAttach {
    /// A config as JSON in argv (`--mcp-config`); the tools named in `--allowedTools`.
    ConfigJson,
    /// `-c key=value` overrides of its config (`mcp_servers.<name>.*`); tools not marked read-only
    /// still asked (`default_tools_approval_mode = "writes"`): all of ottospace's are read-only.
    Overrides,
}

/// Where a task's agent is told of ottospace (`agents::guidance`) when it has no MCP server, whose
/// instructions carry it otherwise. Never its first message: that is the user's task alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Introduced {
    /// Appended to its system prompt for the run: `<flag> <text>`.
    SystemPrompt { flag: &'static str },
    /// Nowhere but the server's instructions: it has no per-run place that adds to the user's own.
    /// Without the server (a path that is not text) it is told nothing.
    ServerOnly,
}

/// Where a run takes a saved agent's instructions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Instructions {
    /// Appended to its system prompt: `<flag>=<text>`.
    SystemPrompt { flag: &'static str },
    /// A config override: `<flag> <key>="<text>"`, the text a TOML string.
    Config { flag: &'static str, key: &'static str },
}

/// Its TUI in a terminal pane (stage 1). Read from the CLI's `--help`.
#[derive(Debug, PartialEq)]
pub struct Terminal {
    pub program: &'static str,
    /// Before the model's id.
    pub model_flag: &'static str,
    pub session: SessionId,
    /// Before the id of a session to go on with: a flag (`--resume`) or a subcommand (`resume`).
    pub resume: &'static str,
    /// What a run that asks nothing is started with: an armed routine's `bypassPermissions`.
    pub bypass: &'static [&'static str],
    /// What starts it in each permission mode, in `agents::Permission::ALL`'s order.
    pub modes: [&'static [&'static str]; 4],
}

/// How a new session's id is known.
#[derive(Debug, PartialEq)]
pub enum SessionId {
    /// We choose it and pass it after `flag`: the task's session is known from the start.
    Chosen { flag: &'static str },
    /// The CLI names its session itself: it is found afterwards.
    Found { how: Finding },
}

/// How a session the CLI named is found.
#[derive(Debug, PartialEq)]
pub enum Finding {
    /// The one new session in the agent's folder after it started (`agents::find_sessions`).
    NewInFolder,
}

/// Its structured mode, driven by `ottospace-agents`.
#[derive(Debug, PartialEq)]
pub struct Structured {
    pub status: Status,
    /// The answers a permission request may get. Never a session grant: see the design note.
    pub answers: &'static [Reply],
    /// A running turn can be stopped with the session kept.
    pub interrupt: bool,
    pub deny_note: bool,
    /// How the agent asks the user questions with choices: Claude's tool, Codex's async
    /// message. Each is a question card, answered with the user's picks (`ask`). `None`: none known.
    pub asks: Option<&'static str>,
    /// A side question ("btw") to the running agent: answered from its context, with no tools,
    /// never written to the session and never in the main conversation.
    pub side_question: bool,
    /// A message sent while a turn runs reaches the agent in that turn. False: "send now" stops
    /// the turn first (`Action::TalkSendNow`).
    pub mid_turn: bool,
    /// The model can change while its process runs: from the next model call on.
    pub set_model: bool,
    /// When a permission mode picked while its process runs is the one it is in.
    pub set_mode: SetMode,
    /// A message may carry images: Claude Code as base64 image blocks in its stream-json user
    /// message, Codex as data URLs in `turn/start` (its `localImage` is a path read later, maybe gone by then).
    pub images: bool,
    /// The failure codes of a turn its account's usage limit refused: a new process may go on
    /// with the session on another account (`Action::TalkRestart`).
    pub limited: &'static [&'static str],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetMode {
    /// At once, also mid-turn.
    Now,
    /// A turn that runs ends in the mode it began in.
    NextTurn,
}

/// How far a structured mode is known to work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// Documented, and its approval and interrupt paths seen in a probe of the real CLI.
    Verified,
    /// The CLI calls it experimental; probed in part.
    Experimental,
    /// No structured mode.
    None,
}

/// An answer to a permission request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reply {
    /// This one request, exactly as displayed.
    AllowOnce,
    Deny,
}

/// What its session files on disk say.
#[derive(Debug, PartialEq)]
pub struct Disk {
    /// It records which live process holds a session: `sessions::Found::held` can be true.
    pub held: bool,
    /// A session's file records the folder it started in.
    pub cwd: bool,
    /// Its records say where the agent works now, and the agent itself moves it (a `cd`, a
    /// worktree it entered): a task follows its agent into a worktree it made.
    pub cwd_moves: bool,
    /// Its record of a live process says when that session waits on the user, and why:
    /// `sessions::InPane::waits_for` is known at once, not only after the session goes quiet.
    pub waits: bool,
    /// Its records say the model's context window; else it is estimated from the most used.
    pub window: bool,
}

/// What can be done with a session started elsewhere. Stated even where the answer is no, so the
/// UI asks instead of assuming. Only `take_over_when_idle` is built.
#[derive(Debug, PartialEq)]
pub struct Attach {
    /// Its transcript can be followed read-only, live, from the session file.
    pub watch: Support,
    /// An idle session can be gone on with here (`resume`).
    pub take_over_when_idle: Support,
    pub attach_live: AttachLive,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Support {
    Yes,
    No,
}

/// How a session another program is running could be joined while it runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AttachLive {
    No,
    /// Only in the terminal that runs it: a pane of ours if we started it.
    ViaOwnTerminal,
    /// Through the runner's shared daemon.
    ViaDaemon,
}

impl RunnerSpec {
    /// True if a new session's id is chosen here: only then is the task's session known from the start.
    pub fn chooses_session(&self) -> bool {
        matches!(self.terminal.session, SessionId::Chosen { .. })
    }
}

const CLAUDE: RunnerSpec = RunnerSpec {
    id: RunnerId::Claude,
    name: "claude",
    display: "Claude Code",
    glyph: "✳",
    icon: "icons/runner-claude.svg",
    models: &["claude-fable-5-2", "claude-opus-5-5", "claude-sonnet-5-5", "claude-haiku-5-5"],
    ids_named: true,
    // `claude --help` (2.1.354): `--effort <level>`; `initialize` lists each model's levels.
    effort: Some(Effort { arg: EffortArg::Flag("--effort"), levels: &["low", "medium", "high", "xhigh", "max"] }),
    terminal: Terminal {
        program: "claude",
        model_flag: "--model",
        session: SessionId::Chosen { flag: "--session-id" },
        resume: "--resume",
        bypass: &["--permission-mode", "bypassPermissions"],
        modes: [
            &["--permission-mode", "manual"],
            &["--permission-mode", "acceptEdits"],
            &["--permission-mode", "plan"],
            &["--permission-mode", "auto"],
        ],
    },
    structured: Structured {
        status: Status::Verified,
        answers: &[Reply::AllowOnce, Reply::Deny],
        interrupt: true,
        deny_note: true,
        // Probe 2026-11-18 (2.1.327): allowed with `updatedInput.answers`, question → label.
        asks: Some("AskUserQuestion"),
        // Probe 2026-11-18 (2.1.327): `control_request` `side_question`, mid-turn and while a
        // `can_use_tool` waits; no tools, nothing written to the session. Undocumented.
        side_question: true,
        // Probe 2026-11-25 (2.1.332): a user line sent mid-turn reaches the model at the next tool
        // boundary, one `result` for both; with no call left it is a turn of its own after.
        mid_turn: true,
        // Probe 2026-12-01 (2.1.333): `control_request` `set_model`, also mid-turn: the next
        // model call uses it, and each turn's `system/init` names it.
        set_model: true,
        // Probe 2026-12-21 (2.1.354): `control_request` `set_permission_mode` answers the mode it is
        // in now, and a `system/status` record says each change; `bypassPermissions` is refused.
        set_mode: SetMode::Now,
        images: true,
        // The headless docs' error code: "You've hit your 5-hour limit".
        limited: &["rate_limit"],
    },
    // `sessions/<pid>.json` names the process; each record carries the `cwd` the agent is in.
    disk: Disk { held: true, cwd: true, cwd_moves: true, waits: true, window: false },
    attach: Attach {
        watch: Support::Yes,
        take_over_when_idle: Support::Yes,
        // Probe 2026-11-13: `--resume` of a live interactive or `-p` session is not refused, it
        // branches the same file. Only a `--bg` session is joined, by `claude attach <id>` (a TUI).
        attach_live: AttachLive::ViaOwnTerminal,
    },
    // `claude --help` (2.1.331): `--append-system-prompt <prompt>`, "to the end of the default".
    introduced: Introduced::SystemPrompt { flag: "--append-system-prompt" },
    // Read from `claude --help` (2.1.331): `--mcp-config <configs...>` "JSON files or strings".
    mcp: Some(McpAttach::ConfigJson),
    instructions: Instructions::SystemPrompt { flag: "--append-system-prompt" },
    asked: None,
    no_tools: true,
    // `.claude/skills` and its plugins' skills; not `.agents/skills`.
    skills: &[crate::skills::Group::Claude, crate::skills::Group::Plugins],
    // `claude --help` (2.1.353): `--setting-sources` (empty: no user, project or local settings,
    // so no allow rules, hooks or enabled plugins of theirs), `--strict-mcp-config` with no
    // `--mcp-config` (no servers), `--settings` the caller's own (hooks off),
    // `--disable-slash-commands` ("all skills and commands"). Probed 2026-12-18 with a folder
    // holding all of those and an agent: its `init` listed none, and no hook ran.
    confined: Some(Confined {
        config_env: "CLAUDE_CONFIG_DIR",
        // Probed 2026-12-19 (2.1.353, macOS): the Keychain item `Claude Code-credentials`, account
        // the login name, holds `claudeAiOauth` (and MCP servers' tokens); a config folder holding
        // only `.credentials.json` with `claudeAiOauth.accessToken`: `auth status` says `loggedIn`,
        // writes no Keychain item. Not probed on Windows.
        sign_in: SignIn {
            login: &["auth", "login"],
            status: &["auth", "status", "--json"],
            config_dir: ".claude",
            file: ".credentials.json",
            env: &[
                "CLAUDE_CODE_OAUTH_TOKEN",
                "CLAUDE_CODE_OAUTH_REFRESH_TOKEN",
                "ANTHROPIC_API_KEY",
                "ANTHROPIC_AUTH_TOKEN",
            ],
            lent: Some(Lent { keychain_service: "Claude Code-credentials", key: "claudeAiOauth" }),
        },
        flags: Some(Flags {
            args: &["--setting-sources", "", "--strict-mcp-config", "--disable-slash-commands"],
            ask: &[
                "--permission-mode",
                "default",
                "--settings",
                // `ask` on Bash: `default` mode otherwise runs a command it judges read-only unasked,
                // past the worker's shell decision and path checks; on the web tools: a fetch of a
                // host it preapproves (documentation sites) likewise, past the main's network approval.
                r#"{"disableAllHooks":true,"permissions":{"ask":["Bash","WebFetch","WebSearch"]}}"#,
            ],
            // Probed 2026-12-29 (2.1.358): so started, `init` says `auto`, and a command it judges safe runs
            // unasked, outside its folder too. With `ask`'s rules in the settings each is asked all the same.
            auto: Some(&["--permission-mode", "auto", "--settings", r#"{"disableAllHooks":true}"#]),
            // Probed 2026-12-28 (2.1.358) with `--tools Read,Grep,Glob,Bash`: `git diff` runs, each write tried by
            // Edit or the shell (a redirect, `touch`, a branch, `git diff --output`, a socket) was refused. A
            // `Bash(git diff *)` rule beside it let `--output` write: add none.
            read: Some(&["--permission-mode", "dontAsk", "--settings", r#"{"disableAllHooks":true}"#]),
            // `--tools <tools...>` "built-in tools to make available" (2.1.353); probed: its `init`
            // then lists those alone.
            tools_flag: "--tools",
            files: &["Read", "Write", "Edit", "NotebookEdit"],
            asks: &["AskUserQuestion"],
            web: &["WebFetch", "WebSearch"],
            shell: &["Bash"],
        }),
    }),
};

/// Codex writes nothing unasked.
const CODEX_ASKS: &[&str] = &[
    "-c",
    r#"approval_policy="on-request""#,
    "-c",
    r#"approvals_reviewer="user""#,
    "-c",
    r#"sandbox_mode="read-only""#,
];
/// It writes in its folder; what its sandbox stops, it asks.
const CODEX_EDITS: &[&str] = &[
    "-c",
    r#"approval_policy="on-request""#,
    "-c",
    r#"approvals_reviewer="user""#,
    "-c",
    r#"sandbox_mode="workspace-write""#,
];
/// As `CODEX_EDITS`, its own reviewer answering in the user's place.
const CODEX_AUTO: &[&str] = &[
    "-c",
    r#"approval_policy="on-request""#,
    "-c",
    r#"approvals_reviewer="auto_review""#,
    "-c",
    r#"sandbox_mode="workspace-write""#,
];

const CODEX: RunnerSpec = RunnerSpec {
    id: RunnerId::Codex,
    name: "codex",
    display: "Codex",
    glyph: "◇",
    icon: "icons/runner-codex.svg",
    // Codex's `/model` list (its `models_cache.json`, `visibility: list`), in its order.
    models: &[
        "gpt-6.3-astra",
        "gpt-6.2-astra",
        "gpt-6.2-sol",
        "gpt-6.1-terra",
        "gpt-6.1-sol",
        "gpt-6-astra",
        "gpt-6-sol",
        "gpt-6-luna",
    ],
    ids_named: false,
    // `-c model_reasoning_effort=…` (the TUI and `app-server`); `model/list` gives each model's levels.
    effort: Some(Effort {
        arg: EffortArg::Config { flag: "-c", key: "model_reasoning_effort" },
        levels: &["low", "medium", "high"],
    }),
    terminal: Terminal {
        program: "codex",
        model_flag: "--model",
        session: SessionId::Found { how: Finding::NewInFolder },
        resume: "resume",
        // Config overrides: the TUI and `app-server` both take them.
        bypass: &["-c", r#"approval_policy="never""#, "-c", r#"sandbox_mode="danger-full-access""#],
        // Its plan mode proper has no config key: its TUI starts read-only, asking (⇧⇥ there for Plan).
        modes: [CODEX_ASKS, CODEX_EDITS, CODEX_ASKS, CODEX_AUTO],
    },
    // Its `item/tool/requestUserInput` is not read: 0.179 never sent it (probe, 2026-12-18).
    structured: Structured {
        status: Status::Verified,
        answers: &[Reply::AllowOnce, Reply::Deny],
        interrupt: true,
        deny_note: false,
        // An `agentMessage` with `delivery: "async"` and `questions` (0.179), answered by `turn/steer`.
        asks: Some("async questions"),
        // None yet: `thread/fork`, read-only and ephemeral, is the possible route.
        side_question: false,
        // `turn/steer` (`threadId`, `input`, `expectedTurnId`) in the app-server's protocol.
        mid_turn: true,
        // `turn/start` takes a `model` for its turn: not sent yet.
        set_model: false,
        // Probe 2027-01-01 (0.179.0-alpha.3): `turn/start`'s own, for its turn and those after; one set mid-turn
        // (`thread/settings/update`) left that turn as it was.
        set_mode: SetMode::NextTurn,
        images: true,
        // `CodexErrorInfo` (0.166 schema): the plan's limit, not a throttle (`rateLimitExceeded`).
        limited: &["usageLimitExceeded"],
    },
    // No process is recorded; `session_meta` carries `cwd`. A `turn_context`'s `cwd` is the
    // client's choice for the turn, never the agent's: ottospace sets none, so it never moves.
    disk: Disk { held: false, cwd: true, cwd_moves: false, waits: false, window: true },
    attach: Attach {
        // Probe 2026-11-13: the rollout grows per item; a call's start is on disk before it ends.
        watch: Support::Yes,
        // Once the holder is gone. A daemon-held thread stays refused to a private `app-server` for
        // minutes after its clients leave; the TUI's `codex resume` goes through the daemon.
        take_over_when_idle: Support::Yes,
        // Probe 2026-11-13: a second client of the shared daemon (`codex app-server proxy`) resumed a
        // running thread and got its live events. A private `codex app-server` refuses it.
        attach_live: AttachLive::ViaDaemon,
    },
    // `developer_instructions` is its documented key, but `-c` would replace the user's own.
    introduced: Introduced::ServerOnly,
    // `-c` overrides any config key (`codex --help`); `codex -c 'mcp_servers.x.command=..' mcp
    // list` lists it (0.171.0, 2026-11-23). A run with it is not probed.
    mcp: Some(McpAttach::Overrides),
    // `-c developer_instructions="…"`: added to the model's developer message (codex-cli 0.173.0's
    // config key; `codex app-server` takes `-c` too).
    instructions: Instructions::Config { flag: "-c", key: "developer_instructions" },
    // `isolatedDynamicTools` (0.179), checked in its answer: an older one is refused.
    asked: Some(Asked { model: "gpt-6.1-terra", effort: "low" }),
    // `codex exec` has no such flag: its sandbox reads any file.
    no_tools: false,
    // `$CODEX_HOME/skills` and the shared `.agents/skills`.
    skills: &[crate::skills::Group::Codex, crate::skills::Group::Agents],
    // Probed 2026-12-29 (0.179.0-alpha.3, a made-up model): `thread/start`'s own `approvalPolicy`, `sandbox` and
    // `config` stand over a hostile project's `.codex` once the folder is named untrusted there, and its rules,
    // hooks and MCP servers stay off. Unnamed, `workspace-write` marks the folder trusted by itself and loads them.
    confined: Some(Confined {
        config_env: "CODEX_HOME",
        sign_in: SignIn {
            // A code typed in any browser: the machine may have none.
            login: &["login", "--device-auth"],
            status: &["login", "status"],
            config_dir: ".codex",
            file: "auth.json",
            env: &["OPENAI_API_KEY", "CODEX_API_KEY", "CODEX_ACCESS_TOKEN"],
            // Not known to run on its access token alone, and a copied refresh token would sign the user out.
            lent: None,
        },
        flags: None,
    }),
};

#[cfg(test)]
mod tests {
    use super::*;

    /// Confined: no settings file of the folder's or user's, no MCP servers, every tool asked.
    #[test]
    fn a_confined_claude_loads_no_settings_servers_or_hooks() {
        let confined = RunnerId::Claude.spec().confined.unwrap();
        assert_eq!(confined.config_env, "CLAUDE_CONFIG_DIR");
        let confined = confined.flags.unwrap();
        let flags = [confined.args, confined.ask].concat();
        assert!(flags.contains(&"--disable-slash-commands"));
        let after = |f: &str| flags.iter().position(|x| *x == f).map(|i| flags[i + 1]);
        assert_eq!(after("--setting-sources"), Some(""));
        assert_eq!(after("--permission-mode"), Some("default"));
        assert!(flags.contains(&"--strict-mcp-config") && !flags.contains(&"--mcp-config"));
        let settings: serde_json::Value = serde_json::from_str(after("--settings").unwrap()).unwrap();
        assert_eq!(settings["disableAllHooks"], true);
        let asked = serde_json::json!(["Bash", "WebFetch", "WebSearch"]);
        assert_eq!(settings["permissions"]["ask"], asked, "no command or fetch unasked");
        // Auto: the same, but for its mode and those rules.
        let auto = confined.auto.unwrap();
        assert_eq!(auto[..2], ["--permission-mode", "auto"]);
        assert_eq!(auto[3], r#"{"disableAllHooks":true}"#);
        let codex = RunnerId::Codex.spec().confined.unwrap();
        assert!(codex.flags.is_none() && codex.has_auto(), "pinned by its wire");
    }

    #[test]
    fn a_process_is_a_runners_by_its_programs_name() {
        assert_eq!(RunnerId::of_program("claude"), Some(RunnerId::Claude));
        assert_eq!(RunnerId::of_program("/opt/homebrew/bin/codex"), Some(RunnerId::Codex));
        for none in ["node", "claude-x", "", "/claude/sh", "Claude"] {
            assert_eq!(RunnerId::of_program(none), None, "{none:?}");
        }
    }

    #[test]
    fn each_runner_is_its_spec_and_its_name() {
        for id in RunnerId::ALL {
            assert_eq!((id.spec().id, RunnerId::named(id.name())), (id, Some(id)));
            assert_eq!(id.spec().terminal.program, id.name(), "the program is the tag's name");
            assert!(id.spec().models.iter().all(|model| crate::agents::is_name(model)));
        }
        assert_eq!(RunnerId::ALL.map(RunnerId::name), ["claude", "codex"]);
        for other in ["Claude", "CODEX", "gemini", "", "claude "] {
            assert_eq!(RunnerId::named(other), None, "{other:?}");
        }
    }

    /// The table in `docs/ai/agent-runners.md`, written from the specs: every capability of every
    /// runner is stated there, and changes with the code.
    #[test]
    fn the_design_note_states_every_capability_of_every_runner() {
        let row = |what: &str, of: &dyn Fn(&RunnerSpec) -> String| {
            let cells: Vec<String> = RunnerId::ALL.iter().map(|id| of(id.spec())).collect();
            format!("| {what} | {} |\n", cells.join(" | "))
        };
        let session = |spec: &RunnerSpec| match &spec.terminal.session {
            SessionId::Chosen { flag } => format!("chosen (`{flag}`)"),
            SessionId::Found { how: Finding::NewInFolder } => "found: new in its folder".into(),
        };
        let answers = |spec: &RunnerSpec| format!("{:?}", spec.structured.answers);
        let mut table = row("", &|spec| spec.display.into());
        table += &row("---", &|_| "---".into());
        table += &row("name", &|spec| format!("`{}`", spec.name));
        table += &row("model ids carry the name", &|spec| spec.ids_named.to_string());
        table += &row("session id at start", &session);
        table += &row("resume", &|spec| format!("`{} {} <id>`", spec.terminal.program, spec.terminal.resume));
        table += &row("structured mode", &|spec| format!("{:?}", spec.structured.status));
        table += &row("permission answers", &answers);
        table += &row("interrupt", &|spec| spec.structured.interrupt.to_string());
        table += &row("asks the user", &|spec| format!("{:?}", spec.structured.asks));
        table += &row("side question (btw)", &|spec| spec.structured.side_question.to_string());
        table += &row("model set mid-flight", &|spec| spec.structured.set_model.to_string());
        table += &row("permission mode set mid-flight", &|spec| format!("{:?}", spec.structured.set_mode));
        table += &row("effort", &|spec| format!("{:?}", spec.effort.map(|effort| effort.arg)));
        table += &row("held (live holder on disk)", &|spec| spec.disk.held.to_string());
        table += &row("cwd on disk", &|spec| spec.disk.cwd.to_string());
        table += &row("cwd moves with the agent", &|spec| spec.disk.cwd_moves.to_string());
        table += &row("watch", &|spec| format!("{:?}", spec.attach.watch));
        table += &row("take over when idle", &|spec| format!("{:?}", spec.attach.take_over_when_idle));
        table += &row("attach live", &|spec| format!("{:?}", spec.attach.attach_live));
        table += &row("told of Taloplex", &|spec| format!("{:?}", spec.introduced));
        table += &row("Taloplex's MCP server", &|spec| format!("{:?}", spec.mcp));
        let note = include_str!("../../../docs/ai/agent-runners.md");
        assert!(note.contains(&table), "docs/ai/agent-runners.md must hold:\n{table}");
    }
}
