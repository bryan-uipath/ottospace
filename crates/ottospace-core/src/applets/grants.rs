//! What an app may do beyond its own pane (`docs/ai/apps/api.md`, "Permissions"): the lines its `app.json` lists in
//! `uses`, and the user's answer to each, asked as it opens, all in one dialog over it. Listing asks, never grants.
//! The answers are ottospace's own record (`Kept`, `<home>/apps.json`): no app's page or builder writes it.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::Refused;
use crate::model::web::Page;
use crate::model::{Effect, Kind, Model, PaneId};

/// Why a client's answer is refused.
pub(crate) const USERS_ALONE: &str = "only the user says what an app may do";
/// Why a client's word of what an app asks is refused.
pub(crate) const SHELLS_ALONE: &str = "only an app's page asks for what it may do";

/// The most lines one app lists: each is a question.
const MAX_LINES: usize = 16;
/// The most hosts a dialog's last line names: it leaves its rows their room.
const NAMED: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Access {
    Read,
    /// It reads too.
    Write,
    /// A site's page, as the user clicks (`links`, `taloplex.open`): nothing is asked of the host by the app itself.
    Open,
}

/// Whose login a request carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Login {
    /// The user's `gh`, for GitHub's API alone (`gh`).
    Gh,
}

/// One line of `uses`: a host (`network`) or a site (`links`), and what may be done there. Another access is another
/// line, asked anew.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Line {
    #[serde(rename = "network")]
    pub host: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub login: Option<Login>,
    pub access: Access,
}

impl Line {
    /// e.g. `read api.example.com`, `read api.github.com as you`.
    pub fn words(&self) -> String {
        let access = match self.access {
            Access::Read => "read",
            Access::Write => "read and write",
            Access::Open => "open",
        };
        format!("{access} {}{}", self.host, if self.login.is_some() { " as you" } else { "" })
    }

    /// What it lets an app do, after "Let it". e.g. `read GitHub as you`.
    pub fn lets(&self) -> String {
        match (self.login, self.access) {
            (Some(Login::Gh), Access::Read) => "read GitHub as you".into(),
            (Some(Login::Gh), Access::Write) => "change things on GitHub as you".into(),
            (None, Access::Read) => format!("read from {}", self.host),
            (None, Access::Write) => format!("read and change things on {}", self.host),
            (_, Access::Open) => format!("open {}", self.host),
        }
    }

    /// `lets`, on a line of its own.
    pub fn label(&self) -> String {
        let lets = self.lets();
        lets.get(..1).map_or(String::new(), str::to_uppercase) + lets.get(1..).unwrap_or_default()
    }

    /// How far that goes, in one sentence.
    pub fn means(&self) -> &'static str {
        match (self.login, self.access) {
            (Some(Login::Gh), Access::Read) => {
                "It can read everything your gh login can, including private repositories."
            }
            (Some(Login::Gh), Access::Write) => {
                "It can merge, push, comment and delete anywhere your gh login can, and read private repositories."
            }
            (None, Access::Read) => "It gets no login of yours there.",
            (None, Access::Write) => "It can post, change and delete there. It gets no login of yours.",
            (_, Access::Open) => {
                "When you click or press ↵, it can put what it has in the page's address. It can't read the page."
            }
        }
    }

    /// Its place: what carries the user's login is first.
    pub(super) fn later(&self) -> bool {
        self.login.is_none()
    }

    /// Its switch as it is first asked: off for what changes things as the user.
    fn starts_on(&self) -> bool {
        self.login.is_none() || self.access != Access::Write
    }
}

/// The lines `app.json` (`text`) lists. A word it does not know, or a line it cannot read, is an error: what an app
/// asks for is never dropped unsaid.
pub fn uses(text: &str) -> Result<Vec<Line>, String> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Uses {
        #[serde(default)]
        network: BTreeMap<String, Host>,
        #[serde(default)]
        links: BTreeSet<String>,
    }
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Host {
        login: Option<Login>,
        access: Access,
    }
    let manifest: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let listed = match manifest.get("uses") {
        None => return Ok(Vec::new()),
        Some(listed @ Value::Object(_)) => Uses::deserialize(listed).map_err(|e| format!("uses: {e}"))?,
        Some(_) => return Err("uses: not an object".into()),
    };
    if listed.network.len() + listed.links.len() > MAX_LINES {
        return Err(format!("uses: more than {MAX_LINES} hosts and sites"));
    }
    let line = |(host, of): (String, Host)| match is_host(&host) {
        true if of.login.is_some() && host != super::gh::HOST => {
            Err(format!("uses: the gh login is for {} alone", super::gh::HOST))
        }
        true if of.access == Access::Open => Err("uses: network is to read or write; links opens".to_string()),
        true => Ok(Line { host, login: of.login, access: of.access }),
        false => Err("uses: network names a host on the internet, whole and in lower case".to_string()),
    };
    let link = |site: String| match is_host(&site) {
        true => Ok(Line { host: site, login: None, access: Access::Open }),
        false => Err("uses: links names a site on the internet, whole and in lower case".to_string()),
    };
    listed.network.into_iter().map(line).chain(listed.links.into_iter().map(link)).collect()
}

/// A public host's whole name, as an address is parsed to it: no port, `*`, address or name of this network.
fn is_host(host: &str) -> bool {
    let named = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'-');
    let whole = host.bytes().all(named) && !host.ends_with('.');
    whole && crate::calendar::feed_refusal(&format!("https://{host}/")).is_none()
}

/// `<home>/apps.json`: the user's answers.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Kept {
    /// The user's own apps', by id.
    #[serde(default)]
    pub grants: BTreeMap<String, Answers>,
    /// A repository's apps', by `Use.repository`, for every worktree of it: one for each version of the app's files the
    /// user answered for, the last answered last.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub repositories: BTreeMap<String, Vec<Answers>>,
}

/// The most versions of a repository's app whose answers are kept: the ones answered longest ago go, and ask again.
const VERSIONS: usize = 8;

impl Kept {
    /// As read. A repository's app had its answers by checkout once, which say nothing of the repository: asked anew.
    pub(crate) fn read(mut self) -> Self {
        self.grants.retain(|id, _| !super::is_repo_id(id));
        self
    }

    /// App `id`'s answers, for each version of its files: one alone for the user's own (no `repository`).
    pub fn versions(&self, id: &str, repository: Option<&str>) -> &[Answers] {
        match repository {
            Some(of) => self.repositories.get(of).map_or(&[], Vec::as_slice),
            None => self.grants.get(id).map_or(&[], std::slice::from_ref),
        }
    }

    /// Its answers for the files of `stamp`.
    pub fn lines(&self, id: &str, repository: Option<&str>, stamp: &str) -> &[Answer] {
        let of = self.versions(id, repository).iter().find(|answers| answers.stamp == stamp);
        of.map_or(&[], |answers| answers.lines())
    }

    fn set(&mut self, id: &str, repository: Option<&str>, mut versions: Vec<Answers>) {
        versions.retain(|answers| !answers.lines.is_empty());
        match repository {
            Some(of) if versions.is_empty() => drop(self.repositories.remove(of)),
            Some(of) => {
                versions.drain(..versions.len().saturating_sub(VERSIONS));
                self.repositories.insert(of.into(), versions);
            }
            None => match versions.pop() {
                Some(answers) => drop(self.grants.insert(id.into(), answers)),
                None => drop(self.grants.remove(id)),
            },
        }
    }
}

/// One app's, while `stamp` is still its folder's: the user's own folder by which one it is, a repository's by
/// what is in it, so a pull asks anew.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Answers {
    stamp: String,
    lines: Vec<Answer>,
}

impl Answers {
    pub fn lines(&self) -> &[Answer] {
        &self.lines
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Answer {
    #[serde(flatten)]
    pub line: Line,
    pub allowed: bool,
}

/// An app opened, or its page asks for something, as the shell read its files now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Use {
    /// None: it opened.
    pub call: Option<Called>,
    pub pane: PaneId,
    pub app: String,
    pub uses: Vec<Line>,
    pub stamp: String,
    /// Its page is a draft in Design, `uses` the draft's.
    pub draft: bool,
    /// The repository it is of, by name.
    pub repo: Option<String>,
    /// For a repository's: the app in that very repository, whichever worktree it is in, as the shell found it. Its
    /// answers are by this.
    pub repository: Option<String>,
}

/// What its page asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Called {
    /// The shell's number for the call, which waits for `Effect::AppletMay`.
    pub n: u64,
    pub host: String,
    /// What it does there: a fetch that is no read writes (`fetch::Method::reads`).
    pub does: Access,
}

impl Called {
    /// `line` is the one it goes by, whatever that allows: `network`'s for a fetch, `links`' to open a page.
    fn is_by(&self, line: &Line) -> bool {
        line.host == self.host && (line.access == Access::Open) == (self.does == Access::Open)
    }
}

/// One line of a dialog.
#[derive(Clone, Debug, PartialEq)]
pub struct Asked {
    pub line: Line,
    /// Its switch. One line alone has none drawn: Allow is a yes to it.
    pub on: bool,
    /// It was whole on show since the dialog came up (`Action::AppletSeen`): until every one was, Allow does nothing.
    pub seen: bool,
    /// The calls that wait for it.
    calls: Vec<u64>,
}

impl Asked {
    fn new(line: Line) -> Self {
        Self { on: line.starts_on(), line, seen: false, calls: Vec::new() }
    }

    fn refuse(&self, why: Refused, effects: &mut Vec<Effect>) {
        effects.extend(self.calls.iter().map(|n| Effect::AppletMay { n: *n, may: Err(why) }));
    }
}

/// What an app lists and the user has not answered, asked over its pane.
#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    /// Its number, another once it says something else: a click meant for it as it was answers nothing.
    pub n: u64,
    pub pane: PaneId,
    pub app: String,
    /// The app's own word for itself, as the dialog says it.
    pub name: String,
    pub lines: Vec<Asked>,
    stamp: String,
    /// What the user lets it do already: what it reads can leave by those too.
    allowed: Vec<Line>,
    /// A draft's: the hosts its app lists, which may ask for them later.
    apps: Vec<String>,
    draft: bool,
    repo: Option<String>,
    repository: Option<String>,
    /// The user allowed it something for other files, and has not answered for these.
    changed: bool,
}

impl Card {
    /// Its name ends no quote.
    pub fn title(&self) -> String {
        let name = self.name.replace(['“', '”'], "'");
        let of = self.repo.as_ref().map_or(String::new(), |repo| format!(" from {repo}"));
        match &self.lines[..] {
            [one] => format!("Let “{name}”{of} {}?", one.line.lets()),
            _ => format!("What may “{name}”{of} do?"),
        }
    }

    /// Why an app the user knows asks again.
    pub fn why(&self) -> Option<&'static str> {
        self.changed.then_some("Its files changed since you allowed them.")
    }

    /// It is of the same files of the same app, in whichever worktree.
    fn is_of(&self, other: &Card) -> bool {
        let app = self.repository == other.repository && (self.repository.is_some() || self.app == other.app);
        app && self.stamp == other.stamp
    }

    /// Every line of it was whole on show: Allow works.
    pub fn seen(&self) -> bool {
        self.lines.iter().all(|asked| asked.seen)
    }

    /// Where what it has could go, by every line together, the first few of each by name. What it saves, whether or not
    /// it has yet: a yes outlasts this dialog, and a repository's is for the same files in every worktree, each with
    /// data of its own.
    pub fn goes(&self) -> String {
        // A host to ask and a site to open may be the same one.
        let once = |all: &mut Vec<_>, host| {
            if !all.contains(&host) {
                all.push(host)
            }
        };
        let (mut hosts, mut had) = (Vec::new(), Vec::new());
        self.lines.iter().for_each(|asked| once(&mut hosts, asked.line.host.as_str()));
        let others = self.allowed.iter().map(|line| line.host.as_str()).filter(|host| !hosts.contains(host));
        others.for_each(|host| once(&mut had, host));
        let trees = if self.repo.is_some() { " in any worktree" } else { "" };
        let any = if hosts.len() > 1 { "any of these you allow: " } else { "" };
        let some = |hosts: &[&str]| match hosts.get(NAMED..).map_or(0, <[&str]>::len) {
            0 => hosts.join(", "),
            more => format!("{} and {more} more", hosts[..NAMED].join(", ")),
        };
        let mut said = format!("It can send what it has, and anything it saves{trees}, to {any}{}", some(&hosts));
        if !had.is_empty() {
            said += &format!("; and to {}, which you already allowed", some(&had));
        }
        let mut apps = Vec::new();
        let others = self.apps.iter().map(String::as_str).filter(|host| !hosts.contains(host) && !had.contains(host));
        others.for_each(|host| once(&mut apps, host));
        if !apps.is_empty() {
            said += &format!("; the app itself also lists {}", some(&apps));
        }
        said + "."
    }

    /// How long a yes holds, and for a draft what it covers.
    pub fn until(&self) -> String {
        let until = if self.repo.is_some() { "until its files change" } else { "until you take it back" };
        let draft = if self.draft { " Your answer is the app's too. A draft only reads." } else { "" };
        format!("Allowed {until}.{draft}")
    }

    /// It says what `other` does, whoever waits and however its switches are.
    fn says(&self, other: &Card) -> bool {
        let of = |card: &Card| Card {
            n: 0,
            lines: card.lines.iter().map(|a| Asked::new(a.line.clone())).collect(),
            ..card.clone()
        };
        of(self) == of(other)
    }
}

impl Model {
    /// App `asks.app` opened: every line it lists that is not answered is asked. Or its page calls: only while it
    /// shows, for a line it lists, that the user allowed; one not answered waits on the dialog.
    pub(crate) fn applet_use(&mut self, asks: Use, effects: &mut Vec<Effect>) {
        self.applets.is_in(&asks.app, asks.repository.as_deref());
        let here = self.applet_open_in(asks.pane, &asks.app);
        let shows = here && (asks.call.is_none() || self.drawn_panes().contains(&asks.pane));
        if shows {
            // A repository's are by its files, `uses` among them: none to end, and another draft of it may list more.
            let change = |versions: &mut Vec<Answers>| {
                versions.retain(|answers| answers.stamp == asks.stamp);
                // A draft's own list is not the app's yet: it ends none of its answers.
                let listed = |answer: &Answer| asks.draft || asks.uses.contains(&answer.line);
                versions.iter_mut().for_each(|answers| answers.lines.retain(listed));
            };
            if asks.repository.is_none() {
                self.applet_answers_change(&asks.app, None, change, effects);
            }
        }
        let Some(call) = asks.call.clone() else {
            if shows {
                self.applets.put_off.remove(&asks.pane);
                self.applet_card(asks, effects);
            }
            return;
        };
        let answers = self.applets.kept.lines(&asks.app, asks.repository.as_deref(), &asks.stamp);
        let may = match asks.uses.iter().find(|line| call.is_by(line)) {
            _ if !shows => Err(Refused::Unavailable),
            None => Err(Refused::NotApproved),
            Some(_) if call.does != Access::Read && asks.draft => Err(Refused::Unavailable),
            Some(line) if call.does == Access::Write && line.access == Access::Read => Err(Refused::NotApproved),
            Some(line) => match answers.iter().find(|answer| answer.line == *line) {
                Some(answer) if answer.allowed => Ok(()),
                Some(_) => Err(Refused::NotApproved),
                // Put off: a page that asks in a loop does not bring its dialog back.
                None if self.applets.put_off.contains(&asks.pane) => Err(Refused::Unavailable),
                // A page opens as the user clicks, not once they answered: they click again.
                None if call.does == Access::Open => {
                    self.applet_card(Use { call: None, ..asks.clone() }, effects);
                    Err(Refused::Unavailable)
                }
                None => return self.applet_card(asks, effects),
            },
        };
        // The user clicked, and sees nothing open: why. A plain link's page can't say.
        if let (Access::Open, true, Err(why)) = (call.does, shows, may) {
            let text = match why {
                _ if asks.draft => "Links don't open in a draft".into(),
                Refused::NotApproved if asks.uses.iter().any(|line| call.is_by(line)) => {
                    format!("You blocked opening {} for this app: its ⋯ has Ask again", call.host)
                }
                Refused::NotApproved => "This app does not list the site of that link".into(),
                _ if self.applets.put_off.contains(&asks.pane) => "Open the app again to allow its links".into(),
                _ => "If you allow this site, click the link again".into(),
            };
            effects.push(Effect::Notice { text });
        }
        effects.push(Effect::AppletMay { n: call.n, may });
    }

    /// Whether `pane` is app `id`'s, and there are apps.
    fn applet_open_in(&self, pane: PaneId, id: &str) -> bool {
        let page = self.pane(pane).map(|pane| &pane.kind);
        self.applets.on && matches!(page, Some(Kind::Page { page: Page::App { id: of } }) if of == id)
    }

    /// What `asks` lists and is not answered, in its pane's dialog, its call waiting there. One up already takes it
    /// up, as another if it then says something else.
    fn applet_card(&mut self, asks: Use, effects: &mut Vec<Effect>) {
        let of = (asks.app.as_str(), asks.repository.as_deref());
        let answers = self.applets.kept.lines(of.0, of.1, &asks.stamp);
        let before =
            self.applets.kept.versions(of.0, of.1).iter().flat_map(Answers::lines).any(|answer| answer.allowed);
        let changed = before && answers.is_empty();
        let allowed = answers.iter().filter(|answer| answer.allowed).map(|answer| answer.line.clone()).collect();
        let saved = self.applets.listed.iter().find(|app| asks.draft && app.id == asks.app);
        let apps = saved.map_or(vec![], |app| app.about.uses.iter().map(|line| line.host.clone()).collect());
        let open = asks.uses.into_iter().filter(|line| answers.iter().all(|answer| answer.line != *line));
        let mut lines: Vec<Asked> = open.map(Asked::new).collect();
        lines.sort_by_key(|asked| asked.line.later());
        let mut card = Card {
            n: 0,
            pane: asks.pane,
            name: self.applets.name(&asks.app).into(),
            app: asks.app,
            lines,
            stamp: asks.stamp,
            allowed,
            apps,
            draft: asks.draft,
            repo: asks.repo,
            repository: asks.repository,
            changed,
        };
        let at = self.applets.cards.iter().position(|up| up.pane == card.pane);
        let up = at.map(|at| self.applets.cards.remove(at));
        if let Some(up) = &up {
            let same = up.is_of(&card);
            for was in &up.lines {
                let Some(now) = card.lines.iter_mut().find(|now| now.line == was.line) else {
                    was.refuse(Refused::NotApproved, effects);
                    continue;
                };
                // Asked of other files than a yes would now be for.
                if same {
                    now.calls.clone_from(&was.calls);
                } else {
                    was.refuse(Refused::Unavailable, effects);
                }
                // Switched off, it stays so; on by the user, only for these very files.
                now.on = was.on && (now.on || same);
            }
        }
        if let Some(call) = asks.call
            && let Some(asked) = card.lines.iter_mut().find(|asked| call.is_by(&asked.line))
        {
            asked.calls.push(call.n);
        }
        if card.lines.is_empty() {
            return;
        }
        card.n = match &up {
            Some(up) if up.says(&card) => {
                card.lines.iter_mut().zip(&up.lines).for_each(|(now, was)| now.seen = was.seen);
                up.n
            }
            _ => self.applet_card_n(),
        };
        self.applets.cards.insert(at.unwrap_or(self.applets.cards.len()), card);
    }

    fn applet_card_n(&mut self) -> u64 {
        self.applets.asked += 1;
        self.applets.asked
    }

    /// The user's click on the switch of line `at` in dialog `n` of `pane`.
    pub(crate) fn applet_switch(&mut self, pane: PaneId, n: u64, at: usize) {
        let card = self.applets.cards.iter_mut().find(|card| card.pane == pane && card.n == n);
        if let Some(asked) = card.and_then(|card| card.lines.get_mut(at)) {
            asked.on = !asked.on;
        }
    }

    /// Lines `rows` of dialog `n` of `pane` were drawn whole.
    pub(crate) fn applet_seen(&mut self, pane: PaneId, n: u64, rows: &[usize]) {
        if let Some(card) = self.applets.cards.iter_mut().find(|card| card.pane == pane && card.n == n) {
            rows.iter().for_each(|at| _ = card.lines.get_mut(*at).map(|asked| asked.seen = true));
        }
    }

    /// The user's answer to dialog `n` of `pane`: yes to the lines switched on, no to the rest, or no to all. Kept for
    /// the app, and given to its every dialog. None, not now: nothing is kept, and that one goes until it next opens.
    pub(crate) fn applet_answer(&mut self, pane: PaneId, n: u64, allowed: Option<bool>, effects: &mut Vec<Effect>) {
        let named = |card: &&Card| card.pane == pane && card.n == n;
        let Some(asked) = self.applets.cards.iter().find(named).cloned() else { return };
        let Some(allowed) = allowed else {
            self.applets.put_off.insert(pane);
            return self.applet_cards_end(|card| card.pane == pane, effects);
        };
        if allowed && !asked.seen() {
            return;
        }
        let one = asked.lines.len() == 1;
        let said = asked.lines.iter();
        let said = said.map(|of| Answer { line: of.line.clone(), allowed: allowed && (of.on || one) });
        let said: Vec<Answer> = said.collect();
        let change = |versions: &mut Vec<Answers>| {
            let had = versions.iter().position(|answers| answers.stamp == asked.stamp).map(|at| versions.remove(at));
            let mut answers = had.unwrap_or(Answers { stamp: asked.stamp.clone(), lines: Vec::new() });
            answers.lines.retain(|answer| said.iter().all(|said| said.line != answer.line));
            answers.lines.extend(said.iter().cloned());
            versions.push(answers);
        };
        self.applet_answers_change(&asked.app, asked.repository.as_deref(), change, effects);
        let now = self.applets.kept.lines(&asked.app, asked.repository.as_deref(), &asked.stamp);
        let allowed: Vec<Line> = now.iter().filter(|a| a.allowed).map(|a| a.line.clone()).collect();
        let mut cards = std::mem::take(&mut self.applets.cards);
        for card in cards.iter_mut().filter(|card| card.is_of(&asked)) {
            card.lines.retain(|of| {
                let Some(said) = said.iter().find(|said| said.line == of.line) else { return true };
                let may = if said.allowed { Ok(()) } else { Err(Refused::NotApproved) };
                effects.extend(of.calls.iter().map(|n| Effect::AppletMay { n: *n, may }));
                false
            });
            card.lines.iter_mut().for_each(|asked| asked.seen = false);
            card.allowed.clone_from(&allowed);
            card.changed = false;
            card.n = self.applet_card_n();
        }
        cards.retain(|card| !card.lines.is_empty());
        self.applets.cards = cards;
    }

    /// The dialogs `ends` picks go unanswered, and their calls with them.
    fn applet_cards_end(&mut self, ends: impl Fn(&Card) -> bool, effects: &mut Vec<Effect>) {
        for card in self.applets.cards.extract_if(.., |card| ends(card)) {
            card.lines.iter().for_each(|asked| asked.refuse(Refused::Unavailable, effects));
        }
    }

    /// App `id`'s answers as `change` leaves them, written if they are others.
    fn applet_answers_change(
        &mut self,
        id: &str,
        repository: Option<&str>,
        change: impl FnOnce(&mut Vec<Answers>),
        effects: &mut Vec<Effect>,
    ) {
        let was = self.applets.kept.versions(id, repository);
        let mut now = was.to_vec();
        change(&mut now);
        if now != was {
            self.applets.kept.set(id, repository, now);
            effects.push(Effect::SaveAppletGrants { kept: self.applets.kept.clone() });
        }
    }

    /// The folder was read: a line an app of the user's no longer lists ends its answer. Not while its draft waits,
    /// which may.
    pub(crate) fn applet_uses_read(&mut self, effects: &mut Vec<Effect>) {
        for app in self.applets.listed.clone() {
            let about = &app.about;
            if app.why.is_none() && !about.draft && about.repository.is_none() {
                let listed = |answer: &Answer| about.uses.contains(&answer.line);
                let change = |versions: &mut Vec<Answers>| {
                    versions.iter_mut().for_each(|answers| answers.lines.retain(listed));
                };
                self.applet_answers_change(&app.id, None, change, effects);
            }
            self.applet_cards_read(&app, effects);
        }
    }

    /// `app`'s dialogs, as its files are now. One for other files, or for files that do not read, ends. A line it lists no more goes, and a draft's
    /// names the hosts it lists now: each is then another dialog.
    fn applet_cards_read(&mut self, app: &super::App, effects: &mut Vec<Effect>) {
        let stamp = app.about.stamp.as_ref().filter(|_| app.why.is_none());
        let of = &app.about.repository;
        let other = |card: &Card| card.app == app.id && (stamp != Some(&card.stamp) || *of != card.repository);
        self.applet_cards_end(other, effects);
        let uses = &app.about.uses;
        let mut cards = std::mem::take(&mut self.applets.cards);
        for card in cards.iter_mut().filter(|card| card.app == app.id) {
            let was = card.clone();
            card.name.clone_from(&app.name);
            if card.draft {
                card.apps = uses.iter().map(|line| line.host.clone()).collect();
            } else {
                card.lines.extract_if(.., |asked| !uses.contains(&asked.line)).for_each(|asked| {
                    asked.refuse(Refused::NotApproved, effects);
                });
            }
            if !was.says(card) {
                card.lines.iter_mut().for_each(|asked| asked.seen = false);
                card.n = self.applet_card_n();
            }
        }
        cards.retain(|card| !card.lines.is_empty());
        self.applets.cards = cards;
    }

    /// The user takes back their answer to line `at` of app `id` (`Apps::answered`): it asks again. For a repository's,
    /// in every worktree and for any files. At once: what is on its way stops.
    pub(crate) fn applet_take_back(&mut self, id: &str, at: usize, effects: &mut Vec<Effect>) {
        let Some(line) = self.applets.answered(id).get(at).map(|answer| answer.line.clone()) else { return };
        let repository = self.applets.repositories.get(id).cloned();
        let change = |versions: &mut Vec<Answers>| {
            versions.iter_mut().for_each(|answers| answers.lines.retain(|answer| answer.line != line));
        };
        self.applet_answers_change(id, repository.as_deref(), change, effects);
        effects.push(Effect::AppletStop { app: id.into(), repository, line });
    }

    /// App `id` of the user's is another now, or gone: it starts with no answer. A repository's are by its files.
    pub(crate) fn applet_forget(&mut self, id: &str, effects: &mut Vec<Effect>) {
        self.applet_answers_change(id, None, Vec::clear, effects);
    }

    /// The user's own Keep changed an app in `repository` from `was` to `now`: its answers are for both, as another
    /// worktree may have it as it was. One given for `now` already stays.
    pub(crate) fn applet_restamp(&mut self, repository: &str, was: &str, now: String, effects: &mut Vec<Effect>) {
        let change = |versions: &mut Vec<Answers>| {
            let Some(had) = versions.iter().find(|answers| answers.stamp == was).cloned() else { return };
            let there = versions.iter().position(|answers| answers.stamp == now).map(|at| versions.remove(at));
            let mut answers = there.unwrap_or(Answers { stamp: now, lines: Vec::new() });
            let new = had.lines.into_iter().filter(|had| answers.lines.iter().all(|answer| answer.line != had.line));
            let new: Vec<Answer> = new.collect();
            answers.lines.extend(new);
            versions.push(answers);
        };
        self.applet_answers_change("", Some(repository), change, effects);
    }

    /// The user's click on a link of the app in `app`, for their `browser` or a pane: the page goes to the one web pane
    /// its links share, in place of the one there, or to a new one beside if it has none or the user made it `theirs`.
    /// A pane on that very address is shown as it is.
    pub(crate) fn applet_link(
        &mut self,
        app: PaneId,
        url: String,
        browser: bool,
        theirs: bool,
        effects: &mut Vec<Effect>,
    ) {
        let Some(url) = crate::model::web::web_url(&url) else { return };
        if !self.pane(app).is_some_and(|pane| matches!(&pane.kind, Kind::Page { page: Page::App { .. } })) {
            return;
        }
        if browser {
            return effects.push(Effect::OpenWeb { url });
        }
        (self.list, self.rail_focus) = (None, None);
        if let Some(there) = self.web_pane(|of| of == url) {
            return self.focus(there, effects);
        }
        let beside = self.applets.beside.get(&app).copied().filter(|_| !theirs);
        if let Some(web) = beside
            && let Some(Kind::Web { url: was, .. }) =
                self.panes.iter_mut().find(|pane| pane.id == web).map(|pane| &mut pane.kind)
        {
            was.clone_from(&url);
            effects.push(Effect::WebLoad { pane: web, url });
            return self.focus(web, effects);
        }
        // In the default profile, whichever web pane has the keyboard by now.
        let shown = Some(app).filter(|app| self.shown_panes().contains(app));
        self.open(Kind::Web { url, profile: None }, crate::Axis::Right, shown, effects);
        if let Some(web) = self.focused {
            self.applets.beside.insert(app, web);
        }
    }

    /// Whether web pane `web` is still beside the app in `app`: both open, in one workspace, in the default profile, not
    /// sent to the second display, and no DevTools opened on it: what the user changes there is in no record of ours.
    fn applet_beside(&self, app: PaneId, web: PaneId, tabs: &[Vec<PaneId>]) -> bool {
        let is_app = self.pane(app).is_some_and(|pane| matches!(&pane.kind, Kind::Page { page: Page::App { .. } }));
        let is_web = self.pane(web).is_some_and(|pane| matches!(&pane.kind, Kind::Web { profile: None, .. }));
        let away = self.stage().is_some_and(|stage| [app, web].contains(&stage));
        let space = |pane| tabs.iter().position(|panes| panes.contains(&pane)).map(|at| &self.tabs[at].space);
        let tools = self.panes.iter().any(|pane| matches!(&pane.kind, Kind::WebTools { of } if *of == web));
        is_app && is_web && !away && !tools && space(app) == space(web)
    }

    /// Another document is in `pane`: the calls of the one before are nobody's.
    pub(crate) fn applet_gone(&mut self, pane: PaneId, effects: &mut Vec<Effect>) {
        self.applets.put_off.remove(&pane);
        self.applet_cards_end(|card| card.pane == pane, effects);
    }

    /// Each step: a dialog goes with its app's pane, and a web pane moved away is its app's no more.
    pub(crate) fn settle_applet_cards(&mut self, effects: &mut Vec<Effect>) {
        if !self.applets.beside.is_empty() {
            let (mut beside, tabs) = (std::mem::take(&mut self.applets.beside), self.tab_panes());
            beside.retain(|app, web| self.applet_beside(*app, *web, &tabs));
            self.applets.beside = beside;
        }
        let over = |card: &&Card| !self.applet_open_in(card.pane, &card.app);
        let over: Vec<PaneId> = self.applets.cards.iter().filter(over).map(|card| card.pane).collect();
        self.applet_cards_end(|card| over.contains(&card.pane), effects);
        let mut off = std::mem::take(&mut self.applets.put_off);
        off.retain(|pane| self.pane(*pane).is_some());
        self.applets.put_off = off;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::applets::{About, App};
    use crate::list::ListRow;
    use crate::model::{Action, Origin};
    use crate::row_menu::{Item, MenuOf};

    fn line(host: &str, access: Access) -> Line {
        Line { host: host.into(), login: None, access }
    }

    fn read(host: &str) -> Vec<Line> {
        vec![line(host, Access::Read)]
    }

    /// The Apps section with `wheel`, which lists `uses`, open in a pane.
    fn open(uses: Vec<Line>) -> (Model, PaneId) {
        let mut m = Model::default();
        listed(&mut m, uses);
        m.update(Action::PageOpen { page: Page::App { id: "wheel".into() } }.sent_by(Origin::User));
        let pane = m.focused.unwrap();
        assert!(m.drawn_panes().contains(&pane));
        (m, pane)
    }

    fn listed(m: &mut Model, uses: Vec<Line>) -> Vec<Effect> {
        let about = About { uses, stamp: Some("one".into()), ..Default::default() };
        let app = App { id: "wheel".into(), name: "Wheel".into(), why: None, about };
        m.update(Action::SetApplets { on: true, listed: vec![app] }.sent_by(Origin::System))
    }

    fn asks(pane: PaneId, n: u64, uses: Vec<Line>) -> Use {
        let call = Called { n, host: "a.example.com".into(), does: Access::Read };
        let (app, stamp) = ("wheel".into(), "one".into());
        Use { call: Some(call), pane, app, uses, stamp, draft: false, repo: None, repository: None }
    }

    /// `asks` for another host, or to write.
    fn to(host: &str, mut asks: Use) -> Use {
        asks.call.as_mut().unwrap().host = host.into();
        asks
    }

    fn writing(mut asks: Use) -> Use {
        asks.call.as_mut().unwrap().does = Access::Write;
        asks
    }

    /// The app opened, listing `uses`.
    fn opens(m: &mut Model, pane: PaneId, uses: &[Line]) {
        assert_eq!(ask(m, Use { call: None, ..asks(pane, 0, uses.to_vec()) }), []);
    }

    /// Each line asked over `pane`, and its switch.
    fn up(m: &Model, pane: PaneId) -> Vec<(String, bool)> {
        let card = m.applets.cards.iter().find(|card| card.pane == pane);
        card.map_or(vec![], |card| card.lines.iter().map(|of| (of.line.words(), of.on)).collect())
    }

    fn ask(m: &mut Model, asks: Use) -> Vec<(u64, Result<(), Refused>)> {
        may(&m.update(Action::AppletUse(asks).sent_by(Origin::System)))
    }

    fn may(effects: &[Effect]) -> Vec<(u64, Result<(), Refused>)> {
        let may = |e: &Effect| if let Effect::AppletMay { n, may } = e { Some((*n, *may)) } else { None };
        effects.iter().filter_map(may).collect()
    }

    /// The user's answer to the dialog over `pane`.
    fn answer(m: &mut Model, pane: PaneId, allowed: impl Into<Option<bool>>) -> Vec<(u64, Result<(), Refused>)> {
        let card = m.applets.cards.iter().find(|card| card.pane == pane).unwrap();
        let (n, rows) = (card.n, (0..card.lines.len()).collect());
        m.update(Action::AppletSeen { pane, n, rows }.sent_by(Origin::System));
        may(&m.update(Action::AppletAnswer { pane, n, allowed: allowed.into() }.sent_by(Origin::User)))
    }

    fn switch(m: &mut Model, pane: PaneId, at: usize) {
        let n = m.applets.cards.iter().find(|card| card.pane == pane).unwrap().n;
        m.update(Action::AppletSwitch { pane, n, at }.sent_by(Origin::User));
    }

    const NO: Result<(), Refused> = Err(Refused::NotApproved);
    const NOT_HERE: Result<(), Refused> = Err(Refused::Unavailable);

    /// `links`: a second kind in the same dialog, answered and taken back apart from a fetch of the same host.
    #[test]
    fn a_site_is_opened_by_its_own_line() {
        let links = |sites: &str| uses(&format!(r#"{{"uses":{{"links":{sites}}}}}"#));
        let site = line("a.example.com", Access::Open);
        assert_eq!(links(r#"["a.example.com"]"#), Ok(vec![site.clone()]));
        for bad in
            [r#"["*.example.com"]"#, r#"["https://a.example.com"]"#, r#"["localhost"]"#, r#"{"a.example.com":1}"#]
        {
            assert!(links(bad).is_err(), "{bad}");
        }
        assert!(uses(r#"{"uses":{"network":{"a.example.com":{"access":"open"}}}}"#).is_err());
        let many = (0..=MAX_LINES).map(|n| format!("a{n}.example.com")).collect::<Vec<_>>();
        assert!(links(&serde_json::to_string(&many).unwrap()).is_err());

        let both = vec![line("a.example.com", Access::Write), site.clone()];
        let opening = |mut asks: Use| {
            asks.call.as_mut().unwrap().does = Access::Open;
            asks
        };
        let (mut m, pane) = open(both.clone());
        opens(&mut m, pane, &both);
        let on = |words: &str| (words.to_string(), true);
        assert_eq!(up(&m, pane), [on("read and write a.example.com"), on("open a.example.com")]);
        assert_eq!(m.applets.cards[0].goes(), "It can send what it has, and anything it saves, to a.example.com.");
        // Yes to opening alone: a fetch is refused all the same. A click before it opens nothing later.
        assert_eq!(ask(&mut m, opening(asks(pane, 1, both.clone()))), [(1, NOT_HERE)]);
        switch(&mut m, pane, 0);
        assert_eq!(answer(&mut m, pane, true), []);
        assert_eq!(ask(&mut m, opening(asks(pane, 2, both.clone()))), [(2, Ok(()))]);
        assert_eq!(ask(&mut m, asks(pane, 3, both.clone())), [(3, NO)]);
        assert_eq!(ask(&mut m, to("b.example.com", opening(asks(pane, 4, both.clone())))), [(4, NO)]);
        // A click that opens nothing says so; its host only if the app lists it. A fetch says nothing.
        let told = |m: &mut Model, asks: Use| -> Vec<String> {
            let text = |e: Effect| if let Effect::Notice { text } = e { Some(text) } else { None };
            m.update(Action::AppletUse(asks).sent_by(Origin::System)).into_iter().filter_map(text).collect()
        };
        let other = to("b.example.com", opening(asks(pane, 5, both.clone())));
        assert_eq!(told(&mut m, other), ["This app does not list the site of that link"]);
        assert_eq!(told(&mut m, asks(pane, 6, both.clone())), [""; 0]);
        // Never from a draft, and never by a fetch's line.
        let draft = Use { draft: true, ..opening(asks(pane, 5, both.clone())) };
        assert_eq!(ask(&mut m, draft), [(5, NOT_HERE)]);
        assert_eq!(ask(&mut m, opening(asks(pane, 6, read("a.example.com")))), [(6, NO)]);

        let (mut m, pane) = open(vec![site.clone()]);
        opens(&mut m, pane, &[site.clone()]);
        assert_eq!(m.applets.cards[0].title(), "Let “Wheel” open a.example.com?");
        answer(&mut m, pane, true);
        let kept = serde_json::to_string(&m.applets.kept).unwrap();
        assert_eq!(serde_json::from_str::<Kept>(&kept).unwrap(), m.applets.kept);
        let mut effects = Vec::new();
        m.applet_take_back("wheel", 0, &mut effects);
        assert!(effects.contains(&Effect::AppletStop { app: "wheel".into(), repository: None, line: site }));
        assert!(m.applets.answered("wheel").is_empty());
    }

    /// An app's links share the web pane they opened, until the user makes it theirs, moves it or closes it.
    #[test]
    fn an_apps_links_share_one_pane() {
        let (mut m, app) = open(vec![line("a.example.com", Access::Open)]);
        let webs = |m: &Model| -> Vec<(PaneId, String)> {
            let of = |p: &crate::model::Pane| match &p.kind {
                Kind::Web { url, .. } => Some((p.id, url.clone())),
                _ => None,
            };
            m.panes.iter().filter_map(of).collect()
        };
        let link = |m: &mut Model, page: &str, theirs: bool| {
            let url = format!("https://a.example.com/{page}");
            let effects = m.update(Action::AppletLink { pane: app, url, browser: false, theirs }.sent_by(Origin::User));
            effects.iter().any(|e| matches!(e, Effect::WebLoad { .. }))
        };
        assert!(!link(&mut m, "1", false), "a new pane opens at its address");
        let first = webs(&m)[0].0;
        assert!(link(&mut m, "2", false));
        assert_eq!((webs(&m), m.focused), (vec![(first, "https://a.example.com/2".into())], Some(first)));
        // A page's own redirect is not the user's.
        let at = Action::WebAt { pane: first, url: "https://b.example.com/sign-in".into() };
        m.update(at.sent_by(Origin::System));
        assert!(link(&mut m, "2", false));
        // Theirs: shown as it is at its own address, and another link gets a pane of its own, then shared.
        assert!(!link(&mut m, "2", true));
        assert_eq!((webs(&m).len(), m.focused), (1, Some(first)));
        assert!(!link(&mut m, "3", true));
        let second = webs(&m)[1].0;
        assert!(link(&mut m, "4", false));
        assert_eq!(webs(&m), [(first, "https://a.example.com/2".into()), (second, "https://a.example.com/4".into())]);
        // Another profile's is no longer its; nor one closed.
        m.update(Action::WebProfile { pane: second, profile: Some("work".into()) }.sent_by(Origin::User));
        assert!(!link(&mut m, "5", false));
        let third = webs(&m)[2].0;
        m.update(Action::Close { pane: Some(third) }.sent_by(Origin::User));
        assert!(!link(&mut m, "6", false));
        assert_eq!(webs(&m).len(), 3);
        // Moved to the second display, and back: it was moved.
        let fourth = webs(&m)[2].0;
        let displays = [("main", 0.), ("side", -1920.)].map(|(uid, x)| crate::model::displays::Display {
            uid: uid.into(),
            frame: crate::ax::Frame::new(x, 0., 1920., 1080.),
            scale: 1.,
            visible: None,
        });
        let main = Some("main".into());
        m.update(Action::SetDisplays { displays: displays.into(), main }.sent_by(Origin::System));
        assert_eq!(m.applets.beside.get(&app), Some(&fourth));
        for _ in 0..2 {
            let go = crate::model::side_rail::Act::Move { pane: Some(fourth) };
            m.update(Action::SideRail(go).sent_by(Origin::User));
        }
        assert!(m.stage().is_none() && m.applets.beside.is_empty());
        // DevTools opened on it, closed again too.
        assert!(!link(&mut m, "7", false));
        let inspected = m.focused.unwrap();
        assert_eq!(m.applets.beside.get(&app), Some(&inspected));
        m.update(Action::WebTools { axis: crate::Axis::Right }.sent_by(Origin::User));
        let tools = m.panes.iter().find(|p| p.kind == Kind::WebTools { of: inspected }).unwrap().id;
        m.update(Action::Close { pane: Some(tools) }.sent_by(Origin::User));
        assert!(m.pane(inspected).is_some() && m.applets.beside.is_empty());
        // By the user's click alone, and from an app's pane.
        let url = || "https://a.example.com/8".to_string();
        let go = |pane, browser| Action::AppletLink { pane, url: url(), browser, theirs: false };
        m.update(go(app, false).sent_by(Origin::Socket));
        m.update(go(first, false).sent_by(Origin::User));
        assert_eq!(webs(&m).len(), 4);
        assert_eq!(m.update(go(app, true).sent_by(Origin::User)), [Effect::OpenWeb { url: url() }]);
    }

    #[test]
    fn a_list_is_read_whole_or_not_at_all() {
        let of = |text: &str| uses(&format!(r#"{{"name":"x","uses":{text}}}"#));
        assert_eq!(uses(r#"{"name":"x"}"#), Ok(vec![]));
        assert_eq!(of(r#"{"network":{"a.example.com":{"access":"read"}}}"#), Ok(read("a.example.com")));
        let write = vec![line("a.example.com", Access::Write)];
        assert_eq!(of(r#"{"network":{"a.example.com":{"access":"write"}}}"#), Ok(write));
        let gh = of(r#"{"network":{"api.github.com":{"login":"gh","access":"read"}}}"#).unwrap();
        assert_eq!((gh[0].login, gh[0].words().as_str()), (Some(Login::Gh), "read api.github.com as you"));
        for bad in [
            "[]",
            "null",
            "true",
            r#"{"files":true}"#,
            r#"{"network":["a.example.com"]}"#,
            r#"{"network":{"a.example.com":"read"}}"#,
            r#"{"network":{"a.example.com":{}}}"#,
            r#"{"network":{"a.example.com":{"access":"all"}}}"#,
            r#"{"network":{"a.example.com":{"access":"read","login":"aws"}}}"#,
            r#"{"network":{"a.example.com":{"access":"read","login":"gh"}}}"#,
            r#"{"network":{"github.com":{"access":"read","login":"gh"}}}"#,
            r#"{"network":{"A.example.com":{"access":"read"}}}"#,
            r#"{"network":{"*.example.com":{"access":"read"}}}"#,
            r#"{"network":{"a.example.com:8080":{"access":"read"}}}"#,
            r#"{"network":{"a.example.com/b":{"access":"read"}}}"#,
            r#"{"network":{"me@a.example.com":{"access":"read"}}}"#,
            r#"{"network":{"a.example.com.":{"access":"read"}}}"#,
            r#"{"network":{"localhost":{"access":"read"}}}"#,
            r#"{"network":{"printer.local":{"access":"read"}}}"#,
            r#"{"network":{"127.0.0.1":{"access":"read"}}}"#,
            r#"{"network":{"":{"access":"read"}}}"#,
        ] {
            assert!(of(bad).is_err(), "{bad}");
        }
        let many: Vec<_> = (0..=MAX_LINES).map(|n| format!(r#""h{n}.example.com":{{"access":"read"}}"#)).collect();
        assert!(of(&format!(r#"{{"network":{{{}}}}}"#, many.join(","))).is_err());
    }

    #[test]
    fn all_an_app_lists_is_asked_as_it_opens_and_only_that() {
        let uses = vec![line("a.example.com", Access::Read), line("b.example.com", Access::Write)];
        let (mut m, pane) = open(uses.clone());
        opens(&mut m, pane, &[]);
        assert!(m.applets.cards.is_empty(), "listing nothing, it is asked nothing");
        opens(&mut m, pane, &uses);
        let both = [("read a.example.com".to_string(), true), ("read and write b.example.com".to_string(), true)];
        assert_eq!(up(&m, pane), both, "no call needs it yet");
        assert_eq!(ask(&mut m, to("c.example.com", asks(pane, 1, uses.clone()))), [(1, NO)], "one it does not list");
        // Calls wait on the one dialog, each for its own line.
        assert_eq!(ask(&mut m, asks(pane, 3, uses.clone())), []);
        assert_eq!(ask(&mut m, asks(pane, 4, uses.clone())), []);
        assert_eq!(ask(&mut m, to("b.example.com", asks(pane, 5, uses.clone()))), []);
        assert_eq!((m.applets.cards.len(), m.applets.cards[0].n), (1, 1), "nor is it another dialog for that");
        switch(&mut m, pane, 1);
        assert_eq!(answer(&mut m, pane, true), [(3, Ok(())), (4, Ok(())), (5, NO)], "a line left off is blocked");
        assert_eq!(ask(&mut m, asks(pane, 6, uses.clone())), [(6, Ok(()))]);
        // Reading is no writing.
        assert_eq!(ask(&mut m, writing(asks(pane, 7, uses.clone()))), [(7, NO)]);
        opens(&mut m, pane, &uses);
        assert!(m.applets.cards.is_empty(), "answered, yes or no, it is asked nothing as it opens again");
        let more = [uses, read("c.example.com")].concat();
        opens(&mut m, pane, &more);
        assert_eq!(up(&m, pane), [("read c.example.com".to_string(), true)], "a line added is asked alone");
    }

    #[test]
    fn block_all_is_a_no_to_each_and_what_acts_as_the_user_starts_off() {
        let gh = Line { login: Some(Login::Gh), ..line(super::super::gh::HOST, Access::Write) };
        let uses = vec![line("a.example.com", Access::Write), gh.clone()];
        let (mut m, pane) = open(uses.clone());
        opens(&mut m, pane, &uses);
        assert_eq!(up(&m, pane).iter().map(|of| of.1).collect::<Vec<_>>(), [false, true]);
        answer(&mut m, pane, false);
        assert!(m.applets.answered("wheel").iter().all(|answer| !answer.allowed));
        assert_eq!(m.applets.answered("wheel").len(), 2);
        // Alone it has no switch: Allow is the yes to it.
        let (mut m, pane) = open(vec![gh.clone()]);
        opens(&mut m, pane, &[gh.clone()]);
        answer(&mut m, pane, true);
        assert_eq!(m.applets.answered("wheel"), [Answer { line: gh, allowed: true }]);
    }

    /// Allow is a yes to what the user saw: each line whole, in the dialog as it is.
    #[test]
    fn allow_does_nothing_until_every_line_was_seen_and_block_always_works() {
        let gh = Line { login: Some(Login::Gh), ..line("api.github.com", Access::Read) };
        let uses: Vec<Line> = ('a'..='h').map(|c| line(&format!("{c}.example.com"), Access::Read)).collect();
        let uses = [uses, vec![gh]].concat();
        let (mut m, pane) = open(uses.clone());
        opens(&mut m, pane, &uses);
        assert_eq!(up(&m, pane)[0].0, "read api.github.com as you", "what carries the login first");
        assert_eq!(
            m.applets.cards[0].goes(),
            "It can send what it has, and anything it saves, to any of these you allow: api.github.com, a.example.com, b.example.com and 6 more."
        );
        let sees = |m: &mut Model, rows: Vec<usize>| {
            let n = m.applets.cards[0].n;
            m.update(Action::AppletSeen { pane, n, rows }.sent_by(Origin::System));
        };
        let press = |m: &mut Model, allowed: bool| {
            let n = m.applets.cards[0].n;
            m.update(Action::AppletAnswer { pane, n, allowed: Some(allowed) }.sent_by(Origin::User));
        };
        press(&mut m, true);
        sees(&mut m, (0..5).collect());
        press(&mut m, true);
        assert!(!m.applets.cards[0].seen() && m.applets.kept == Kept::default());
        // A call waits on it: the same dialog. Another line, and it is seen anew.
        ask(&mut m, asks(pane, 1, uses.clone()));
        sees(&mut m, vec![5, 6, 7, 8, 99]);
        assert!(m.applets.cards[0].seen());
        let more = [uses.clone(), read("z.example.com")].concat();
        opens(&mut m, pane, &more);
        assert!(m.applets.cards[0].lines.iter().all(|asked| !asked.seen));
        sees(&mut m, (0..9).collect());
        press(&mut m, true);
        assert_eq!(m.applets.cards.len(), 1);
        switch(&mut m, pane, 0);
        sees(&mut m, vec![9]);
        press(&mut m, true);
        let allowed: Vec<bool> = m.applets.answered("wheel").iter().map(|answer| answer.allowed).collect();
        assert_eq!((allowed[0], allowed.iter().filter(|yes| **yes).count()), (false, 9));

        let (mut m, pane) = open(uses.clone());
        opens(&mut m, pane, &uses);
        press(&mut m, false);
        assert!(m.applets.cards.is_empty() && m.applets.answered("wheel").len() == 9, "a no needs no reading");
    }

    #[test]
    fn only_the_user_answers_and_only_the_shell_asks() {
        let uses = read("a.example.com");
        let (mut m, pane) = open(uses.clone());
        ask(&mut m, asks(pane, 1, uses.clone()));
        let was = m.applets.cards.clone();
        let n = was[0].n;
        let answers = [Some(true), Some(false), None].map(|allowed| Action::AppletAnswer { pane, n, allowed });
        let grants = Kept {
            grants: [("wheel".into(), Answers { stamp: "one".into(), lines: vec![] })].into(),
            ..Kept::default()
        };
        for origin in [Origin::Socket, Origin::System] {
            for answer in answers.iter().chain([&Action::AppletSwitch { pane, n, at: 0 }]) {
                assert_eq!(m.refusal(answer, origin), Some(USERS_ALONE), "{origin:?}");
                assert_eq!(may(&m.update(answer.clone().sent_by(origin))), []);
            }
        }
        for action in [
            Action::AppletUse(asks(pane, 2, uses.clone())),
            Action::AppletUse(Use { call: None, ..asks(pane, 2, uses) }),
            Action::AppletSeen { pane, n, rows: vec![0] },
            Action::SetAppletGrants { kept: grants },
            Action::AppletKept { repository: "wheel".into(), was: "one".into(), now: "two".into() },
        ] {
            assert_eq!(m.refusal(&action, Origin::Socket), Some(SHELLS_ALONE), "{action:?}");
        }
        assert_eq!((&m.applets.cards, m.applets.kept.grants.len()), (&was, 0), "still asked");
    }

    #[test]
    fn a_no_is_kept_and_another_access_or_login_is_asked_anew() {
        let uses = read("a.example.com");
        let (mut m, pane) = open(uses.clone());
        ask(&mut m, asks(pane, 1, uses.clone()));
        assert_eq!(answer(&mut m, pane, false), [(1, NO)]);
        assert_eq!(ask(&mut m, asks(pane, 2, uses)), [(2, NO)]);
        let write = vec![line("a.example.com", Access::Write)];
        opens(&mut m, pane, &write);
        assert_eq!(up(&m, pane), [("read and write a.example.com".to_string(), true)], "it asks for more");
        answer(&mut m, pane, true);
        assert_eq!(ask(&mut m, writing(asks(pane, 4, write))), [(4, Ok(()))]);
        // The one before is gone: back at it, it is asked again.
        assert_eq!(ask(&mut m, asks(pane, 6, read("a.example.com"))), []);
        answer(&mut m, pane, true);
        let gh = vec![Line { login: Some(Login::Gh), ..line("a.example.com", Access::Read) }];
        assert_eq!(ask(&mut m, asks(pane, 7, gh)), [], "a yes to the host is none to the login");
    }

    #[test]
    fn a_dialog_says_what_its_allow_gives_and_where_what_it_reads_could_go() {
        let (a, b) = (line("a.example.com", Access::Read), line("b.example.com", Access::Write));
        let gh = |access| Line { login: Some(Login::Gh), ..line("api.github.com", access) };
        let (mut m, pane) = open(vec![a.clone()]);
        let mut said = |uses: &[Line], of: &dyn Fn(&mut Use)| {
            let mut asks = Use { call: None, ..asks(pane, 0, uses.to_vec()) };
            of(&mut asks);
            m.applets.cards.clear();
            ask(&mut m, asks);
            let card = m.applets.cards[0].clone();
            [card.title(), card.goes(), card.until()]
        };
        let plain = |_: &mut Use| {};
        let until = "Allowed until you take it back.";
        assert_eq!(
            said(&[gh(Access::Read)], &plain),
            [
                "Let “Wheel” read GitHub as you?",
                "It can send what it has, and anything it saves, to api.github.com.",
                until
            ]
        );
        assert_eq!(said(&[gh(Access::Write)], &plain)[0], "Let “Wheel” change things on GitHub as you?");
        assert_eq!(said(&[b.clone()], &plain)[0], "Let “Wheel” read and change things on b.example.com?");
        assert_eq!(
            said(&[a.clone(), b.clone()], &|asks| asks.repo = Some("canvas".into())),
            [
                "What may “Wheel” from canvas do?",
                "It can send what it has, and anything it saves in any worktree, to any of these you allow: a.example.com, b.example.com.",
                "Allowed until its files change."
            ]
        );
        assert_eq!(
            said(&[a.clone()], &|asks| asks.draft = true)[2],
            "Allowed until you take it back. Your answer is the app's too. A draft only reads."
        );
        // One allowed before counts, one blocked does not.
        for (yes, goes) in [
            (
                true,
                "It can send what it has, and anything it saves, to a.example.com; and to b.example.com, which you already allowed.",
            ),
            (false, "It can send what it has, and anything it saves, to a.example.com."),
        ] {
            let (mut m, pane) = open(vec![b.clone()]);
            opens(&mut m, pane, &[b.clone()]);
            answer(&mut m, pane, yes);
            opens(&mut m, pane, &[a.clone(), b.clone()]);
            assert_eq!(m.applets.cards[0].goes(), goes);
            m.applets.cards[0].name = "A” read nothing “B".into();
            assert_eq!(m.applets.cards[0].title(), "Let “A' read nothing 'B” read from a.example.com?");
        }
    }

    /// A draft's answer is its app's too: what its app lists besides is named.
    #[test]
    fn a_drafts_dialog_names_what_its_app_lists_besides() {
        let (a, b) = (line("a.example.com", Access::Read), line("b.example.com", Access::Read));
        let (mut m, pane) = open(vec![a.clone(), b]);
        ask(&mut m, Use { draft: true, ..asks(pane, 1, vec![a]) });
        let goes = "It can send what it has, and anything it saves, to a.example.com; the app itself also lists b.example.com.";
        assert_eq!(m.applets.cards[0].goes(), goes);
    }

    #[test]
    fn a_dialog_that_says_something_else_now_takes_no_click_meant_for_it_before() {
        let (a, b) = (line("a.example.com", Access::Read), line("b.example.com", Access::Read));
        let (mut m, pane) = open(vec![a.clone()]);
        let was = |m: &Model| m.applets.cards[0].n;
        ask(&mut m, asks(pane, 1, vec![a.clone(), b.clone()]));
        switch(&mut m, pane, 1);
        let first = was(&m);
        ask(&mut m, asks(pane, 2, vec![a.clone(), b.clone()]));
        assert_eq!(was(&m), first, "another call is no other dialog");
        ask(&mut m, Use { call: None, draft: true, ..asks(pane, 0, vec![a.clone(), b.clone()]) });
        assert_ne!(was(&m), first);
        for late in [
            Action::AppletAnswer { pane, n: first, allowed: Some(true) },
            Action::AppletSwitch { pane, n: first, at: 0 },
        ] {
            assert_eq!(m.update(late.sent_by(Origin::User)), []);
        }
        assert_eq!(up(&m, pane).iter().map(|of| of.1).collect::<Vec<_>>(), [true, false], "its switches stay");
        // A line it lists no more: the call for it is over, the other waits on.
        assert_eq!(ask(&mut m, to("b.example.com", asks(pane, 3, vec![b.clone()]))), [(1, NO), (2, NO)]);
        assert_eq!(answer(&mut m, pane, true), [(3, Ok(()))]);

        // Other files: what the user switched on for the ones before is off again.
        let gh = Line { login: Some(Login::Gh), ..line("api.github.com", Access::Write) };
        let uses = vec![a, gh];
        opens(&mut m, pane, &uses);
        switch(&mut m, pane, 0);
        opens(&mut m, pane, &uses);
        assert!(up(&m, pane)[0].1);
        ask(&mut m, Use { call: None, stamp: "two".into(), ..asks(pane, 0, uses) });
        assert!(!up(&m, pane)[0].1);
    }

    /// A dialog up as the app's files change: nothing is allowed that they no longer ask for.
    #[test]
    fn a_dialog_up_keeps_to_what_the_app_lists_now() {
        let (a, b) = (line("a.example.com", Access::Read), line("b.example.com", Access::Read));
        let both = vec![a.clone(), b.clone()];
        let (mut m, pane) = open(both.clone());
        ask(&mut m, asks(pane, 1, both.clone()));
        let was = m.applets.cards[0].n;
        listed(&mut m, both.clone());
        assert_eq!(m.applets.cards[0].n, was, "the same list moves nothing");
        assert_eq!(may(&listed(&mut m, vec![b.clone()])), [(1, NO)]);
        assert_eq!(up(&m, pane), [("read b.example.com".to_string(), true)]);
        assert!(m.applets.cards[0].n != was && !m.applets.cards[0].seen());
        // Its name is part of what it says.
        let was = m.applets.cards[0].n;
        let about = About { uses: vec![b.clone()], stamp: Some("one".into()), ..Default::default() };
        let named = App { id: "wheel".into(), name: "Another name".into(), why: None, about };
        m.update(Action::SetApplets { on: true, listed: vec![named] }.sent_by(Origin::System));
        let card = &m.applets.cards[0];
        assert!(card.title().contains("“Another name”") && card.n != was && !card.seen());
        listed(&mut m, vec![]);
        assert!(m.applets.cards.is_empty());

        // Other files: the dialog ends, whatever they list. Not for its draft's dialog, nor one its draft waits beside.
        let folder = |m: &mut Model, uses: &[Line], stamp: &str, draft: bool| {
            let about = About { uses: uses.to_vec(), stamp: Some(stamp.into()), draft, ..Default::default() };
            let app = App { id: "wheel".into(), name: "Wheel".into(), why: None, about };
            may(&m.update(Action::SetApplets { on: true, listed: vec![app] }.sent_by(Origin::System)))
        };
        ask(&mut m, asks(pane, 4, both.clone()));
        assert_eq!(folder(&mut m, &both, "two", false), [(4, NOT_HERE)]);
        assert!(m.applets.cards.is_empty());
        ask(&mut m, asks(pane, 5, both.clone()));
        assert_eq!(
            folder(&mut m, &[b.clone()], "one", true),
            [(5, NO)],
            "a draft that waits keeps no line of its app's"
        );
        m.update(Action::AppletGone { pane }.sent_by(Origin::System));
        ask(&mut m, Use { draft: true, ..asks(pane, 6, vec![a.clone()]) });
        let was = m.applets.cards[0].n;
        assert_eq!(folder(&mut m, &read("c.example.com"), "one", true), []);
        assert!(m.applets.cards[0].goes().ends_with("; the app itself also lists c.example.com."));
        assert_ne!(m.applets.cards[0].n, was);
        m.update(Action::AppletGone { pane }.sent_by(Origin::System));

        ask(&mut m, asks(pane, 7, both.clone()));
        let about = About { stamp: Some("one".into()), ..Default::default() };
        let broken = App { id: "wheel".into(), name: "Wheel".into(), why: Some("app.json: no".into()), about };
        let broken = Action::SetApplets { on: true, listed: vec![broken] };
        assert_eq!(may(&m.update(broken.sent_by(Origin::System))), [(7, NOT_HERE)], "its files do not read");

        // A call from before the files were others is not let go by a yes to these.
        listed(&mut m, both.clone());
        ask(&mut m, asks(pane, 2, both.clone()));
        let now = Use { stamp: "two".into(), ..to("b.example.com", asks(pane, 3, both)) };
        assert_eq!(ask(&mut m, now), [(2, NOT_HERE)]);
        assert_eq!(answer(&mut m, pane, true), [(3, Ok(()))]);
    }

    /// What Apps says of each line: in the dialog's order, and nothing of an answer for other files.
    #[test]
    fn a_rows_hover_says_each_lines_answer() {
        let gh = Line { login: Some(Login::Gh), ..line("api.github.com", Access::Read) };
        let uses = vec![line("a.example.com", Access::Read), gh.clone()];
        let (mut m, pane) = open(vec![gh.clone()]);
        opens(&mut m, pane, &[gh]);
        answer(&mut m, pane, true);
        listed(&mut m, uses);
        let says = |m: &Model, stamp: Option<&str>| {
            let mut app = m.applets.listed[0].clone();
            app.about.stamp = stamp.map(String::from);
            m.applets.may(&app).iter().map(|(line, answer)| (line.host.clone(), *answer)).collect::<Vec<_>>()
        };
        let of = |gh| [("api.github.com".to_string(), gh), ("a.example.com".to_string(), None)];
        assert_eq!(says(&m, None), of(None));
        assert_eq!(says(&m, Some("one")), of(Some(true)));
        assert_eq!(says(&m, Some("two")), of(None));
    }

    /// The same app in two panes.
    #[test]
    fn an_answer_is_for_every_dialog_of_the_app() {
        let (a, b) = (line("a.example.com", Access::Read), line("b.example.com", Access::Read));
        let (mut m, pane) = open(vec![a.clone()]);
        m.update(Action::Split { axis: crate::Axis::Right, kind: Kind::Terminal }.sent_by(Origin::User));
        let (other, app) = (m.focused.unwrap(), m.pane(pane).unwrap().kind.clone());
        m.panes.iter_mut().find(|of| of.id == other).unwrap().kind = app;
        ask(&mut m, asks(pane, 1, vec![a.clone()]));
        ask(&mut m, asks(other, 2, vec![a.clone(), b.clone()]));
        let was = m.applets.cards[1].n;
        assert_eq!(answer(&mut m, pane, true), [(1, Ok(())), (2, Ok(()))]);
        assert_eq!(up(&m, other), [("read b.example.com".to_string(), true)], "what is left is asked on");
        assert_ne!(m.applets.cards[0].n, was);
        assert!(m.applets.cards[0].goes().ends_with("; and to a.example.com, which you already allowed."));
    }

    /// ×: no answer is kept, and nothing its page does brings the dialog back until it is opened anew.
    #[test]
    fn a_dialog_put_off_is_not_shown_again_until_the_app_next_opens() {
        let uses = vec![line("a.example.com", Access::Read), line("b.example.com", Access::Read)];
        let (mut m, pane) = open(uses.clone());
        ask(&mut m, asks(pane, 1, uses.clone()));
        ask(&mut m, to("b.example.com", asks(pane, 2, uses.clone())));
        assert_eq!(answer(&mut m, pane, None), [(1, NOT_HERE), (2, NOT_HERE)]);
        assert!(m.applets.cards.is_empty() && m.applets.kept == Kept::default());
        for n in 3..9 {
            assert_eq!(ask(&mut m, asks(pane, n, uses.clone())), [(n, NOT_HERE)]);
        }
        assert_eq!(ask(&mut m, to("b.example.com", asks(pane, 9, uses.clone()))), [(9, NOT_HERE)]);
        opens(&mut m, pane, &uses);
        assert_eq!(up(&m, pane).len(), 2);
        answer(&mut m, pane, None);
        m.update(Action::AppletGone { pane }.sent_by(Origin::System));
        assert_eq!(ask(&mut m, asks(pane, 12, uses)), [], "another document");
        answer(&mut m, pane, None);
        m.update(Action::Close { pane: Some(pane) }.sent_by(Origin::User));
        assert!(m.applets.put_off.is_empty());
    }

    #[test]
    fn a_folder_that_is_another_or_a_line_taken_out_ends_the_answer() {
        let uses = read("a.example.com");
        let (mut m, pane) = open(uses.clone());
        let allow = |m: &mut Model, n: u64| {
            ask(m, asks(pane, n, uses.clone()));
            answer(m, pane, true);
        };
        allow(&mut m, 1);
        assert_eq!(ask(&mut m, Use { stamp: "two".into(), ..asks(pane, 2, uses.clone()) }), [], "changed, it asks");
        assert!(m.applets.answered("wheel").is_empty());
        // Back at what was allowed: that answer is gone with it.
        answer(&mut m, pane, false);
        assert_eq!(ask(&mut m, asks(pane, 3, uses.clone())), []);
        answer(&mut m, pane, true);
        assert_eq!(ask(&mut m, asks(pane, 4, uses.clone())), [(4, Ok(()))]);
        // No longer listed, by the folder as it is read.
        let effects = listed(&mut m, vec![]);
        assert!(matches!(&effects[..], [Effect::SaveAppletGrants { kept }] if kept.grants.is_empty()), "{effects:?}");
    }

    const HERE: &str = "bench--00000001";
    const THERE: &str = "bench--00000002";

    /// The same app of a repository in two worktrees, each open in a pane.
    fn worktrees() -> (Model, PaneId, PaneId) {
        let (mut m, here) = open(read("a.example.com"));
        m.update(Action::Split { axis: crate::Axis::Right, kind: Kind::Terminal }.sent_by(Origin::User));
        let there = m.focused.unwrap();
        for (pane, id) in [(here, HERE), (there, THERE)] {
            let kind = Kind::Page { page: Page::App { id: id.into() } };
            m.panes.iter_mut().find(|of| of.id == pane).unwrap().kind = kind;
        }
        (m, here, there)
    }

    /// A call of the app in `id`, its files `stamp`, of repository `of`.
    fn of(pane: PaneId, id: &str, n: u64, stamp: &str, of: &str) -> Use {
        let (app, stamp, repo) = (id.into(), stamp.into(), Some("canvas".into()));
        Use { app, stamp, repo, repository: Some(of.into()), ..asks(pane, n, read("a.example.com")) }
    }

    #[test]
    fn a_repositorys_answers_are_for_the_same_files_in_all_its_worktrees() {
        let (mut m, here, there) = worktrees();
        // Both ask; one answer is for both.
        assert_eq!(ask(&mut m, of(here, HERE, 1, "one", "canvas")), []);
        assert_eq!(ask(&mut m, of(there, THERE, 2, "one", "canvas")), []);
        assert_eq!(answer(&mut m, here, true), [(1, Ok(())), (2, Ok(()))]);
        assert!(m.applets.cards.is_empty());
        ask(&mut m, Use { call: None, ..of(there, THERE, 0, "one", "canvas") });
        assert!(m.applets.cards.is_empty(), "nothing to ask as it opens");

        // Another repository, or a clone of this one: its own, whatever its files.
        assert_eq!(ask(&mut m, of(there, THERE, 3, "one", "clone")), []);
        assert_eq!(m.applets.cards[0].why(), None);
        assert_eq!(answer(&mut m, there, false), [(3, NO)]);
        assert_eq!(ask(&mut m, of(here, HERE, 4, "one", "canvas")), [(4, Ok(()))]);

        // Changed there: asked, and told why. Here the files are as they were.
        assert_eq!(ask(&mut m, of(there, THERE, 5, "two", "canvas")), []);
        assert_eq!(m.applets.cards[0].why(), Some("Its files changed since you allowed them."));
        assert_eq!(ask(&mut m, of(here, HERE, 6, "one", "canvas")), [(6, Ok(()))]);
        assert_eq!(answer(&mut m, there, false), [(5, NO)]);
        assert_eq!(ask(&mut m, of(here, HERE, 7, "one", "canvas")), [(7, Ok(()))]);
        assert_eq!(ask(&mut m, of(here, HERE, 8, "two", "canvas")), [(8, NO)], "a no is for them all too");
    }

    /// A dialog is of one repository: the checkout's another meanwhile, its calls end.
    #[test]
    fn a_checkout_that_is_of_another_repository_now_is_asked_anew() {
        let (mut m, here, _) = worktrees();
        ask(&mut m, of(here, HERE, 1, "one", "canvas"));
        assert_eq!(ask(&mut m, of(here, HERE, 2, "one", "other")), [(1, NOT_HERE)]);
        let about = About {
            uses: read("a.example.com"),
            stamp: Some("one".into()),
            repository: Some("third".into()),
            ..Default::default()
        };
        let app = App { id: HERE.into(), name: "Bench".into(), why: None, about };
        let effects = m.update(Action::SetApplets { on: true, listed: vec![app] }.sent_by(Origin::System));
        assert_eq!(may(&effects), [(2, NOT_HERE)]);
        assert!(m.applets.cards.is_empty());
    }

    #[test]
    fn taking_one_back_does_in_every_worktree_for_any_files() {
        let (mut m, here, there) = worktrees();
        for (n, stamp) in [(1, "one"), (2, "two")] {
            ask(&mut m, of(here, HERE, n, stamp, "canvas"));
            answer(&mut m, here, n == 1);
        }
        ask(&mut m, of(there, THERE, 3, "one", "canvas"));
        // One line for both, and the yes is what it says.
        let said = m.applets.answered(THERE);
        assert_eq!(said, [Answer { line: line("a.example.com", Access::Read), allowed: true }]);
        let mut effects = Vec::new();
        m.applet_take_back(THERE, 0, &mut effects);
        let stop = Effect::AppletStop {
            app: THERE.into(),
            repository: Some("canvas".into()),
            line: line("a.example.com", Access::Read),
        };
        assert_eq!(effects.last(), Some(&stop), "what either has on its way");
        assert!(m.applets.kept == Kept::default() && m.applets.answered(HERE).is_empty());
        assert_eq!(ask(&mut m, of(here, HERE, 4, "one", "canvas")), []);
        assert_eq!(m.applets.cards[0].why(), None, "nothing is allowed any more");
        assert_eq!(ask(&mut m, of(there, THERE, 5, "two", "canvas")), []);
    }

    /// The user's own Keep, and how many versions are kept.
    #[test]
    fn a_keep_is_for_the_new_files_too_and_the_oldest_answers_go() {
        let (mut m, here, there) = worktrees();
        ask(&mut m, of(here, HERE, 1, "one", "canvas"));
        answer(&mut m, here, true);
        let kept = |was: &str, now: &str| {
            Action::AppletKept { repository: "canvas".into(), was: was.into(), now: now.into() }.sent_by(Origin::System)
        };
        m.update(kept("other", "three"));
        m.update(kept("one", "two"));
        assert_eq!(ask(&mut m, of(here, HERE, 2, "two", "canvas")), [(2, Ok(()))]);
        assert_eq!(ask(&mut m, of(there, THERE, 3, "one", "canvas")), [(3, Ok(()))]);
        assert_eq!(ask(&mut m, of(there, THERE, 4, "three", "canvas")), []);
        // Blocked for the files a Keep makes: that stays.
        answer(&mut m, there, false);
        m.update(kept("one", "three"));
        assert_eq!(ask(&mut m, of(there, THERE, 5, "three", "canvas")), [(5, NO)]);
        for n in 0..VERSIONS as u64 {
            ask(&mut m, Use { call: None, ..of(here, HERE, 0, &format!("v{n}"), "canvas") });
            answer(&mut m, here, true);
        }
        assert_eq!(m.applets.kept.versions(HERE, Some("canvas")).len(), VERSIONS);
        assert_eq!(ask(&mut m, of(here, HERE, 6, "v0", "canvas")), [(6, Ok(()))]);
        assert_eq!(ask(&mut m, of(here, HERE, 7, "two", "canvas")), []);
    }

    /// A draft's own line, allowed here: the same app opened in another worktree, or read there, ends no answer.
    #[test]
    fn a_drafts_answer_outlives_the_other_worktrees() {
        let (mut m, here, there) = worktrees();
        let more = vec![line("a.example.com", Access::Read), line("b.example.com", Access::Read)];
        let draft = |n: u64| Use { draft: true, uses: more.clone(), ..of(here, HERE, n, "one", "canvas") };
        ask(&mut m, draft(1));
        answer(&mut m, here, true);
        ask(&mut m, Use { call: None, ..of(there, THERE, 0, "one", "canvas") });
        assert_eq!(ask(&mut m, to("b.example.com", draft(2))), [(2, Ok(()))]);
        assert_eq!(ask(&mut m, to("b.example.com", of(there, THERE, 3, "one", "canvas"))), [(3, NO)], "not listed");
    }

    /// Kept by checkout, before: it says nothing of the repository.
    #[test]
    fn an_answer_kept_by_checkout_is_asked_once_more() {
        let (mut m, here, _) = worktrees();
        let yes = Answer { line: line("a.example.com", Access::Read), allowed: true };
        let answers = Answers { stamp: "one".into(), lines: vec![yes] };
        let grants = [(HERE.to_string(), answers.clone()), ("wheel".to_string(), answers)].into();
        let kept = Kept { grants, ..Default::default() };
        m.update(Action::SetAppletGrants { kept }.sent_by(Origin::System));
        assert_eq!(m.applets.kept.grants.keys().collect::<Vec<_>>(), ["wheel"]);
        assert_eq!(ask(&mut m, of(here, HERE, 1, "one", "canvas")), []);
    }

    #[test]
    fn a_draft_reads_by_the_apps_answers_and_writes_nowhere() {
        let write = vec![line("a.example.com", Access::Write)];
        let (mut m, pane) = open(write.clone());
        ask(&mut m, asks(pane, 1, write.clone()));
        answer(&mut m, pane, true);
        let draft = |n: u64, uses: &[Line]| Use { draft: true, ..asks(pane, n, uses.to_vec()) };
        assert_eq!(ask(&mut m, draft(2, &write)), [(2, Ok(()))]);
        assert_eq!(ask(&mut m, writing(draft(3, &write))), [(3, NOT_HERE)]);
        // Its own list is not the app's: what it leaves out stays the app's, what it adds is asked.
        assert_eq!(ask(&mut m, draft(4, &[])), [(4, NO)]);
        assert_eq!(ask(&mut m, to("b.example.com", draft(5, &read("b.example.com")))), []);
        assert_eq!(ask(&mut m, asks(pane, 6, write)), [(6, Ok(()))]);
    }

    #[test]
    fn an_app_not_on_show_calls_nowhere_and_its_card_goes_with_it() {
        let uses = read("a.example.com");
        let (mut m, pane) = open(uses.clone());
        assert_eq!(ask(&mut m, Use { app: "other".into(), ..asks(pane, 1, uses.clone()) }), [(1, NOT_HERE)]);
        ask(&mut m, asks(pane, 2, uses.clone()));
        assert_eq!(may(&m.update(Action::AppletGone { pane }.sent_by(Origin::System))), [(2, NOT_HERE)]);
        ask(&mut m, asks(pane, 3, uses.clone()));
        answer(&mut m, pane, true);
        m.update(Action::NewEmptyTab.sent_by(Origin::User));
        assert_eq!(ask(&mut m, asks(pane, 4, uses.clone())), [(4, NOT_HERE)], "behind another tab");
        let (mut m, pane) = open(uses.clone());
        ask(&mut m, asks(pane, 5, uses));
        assert_eq!(may(&m.update(Action::Close { pane: Some(pane) }.sent_by(Origin::User))), [(5, NOT_HERE)]);
        assert!(m.applets.cards.is_empty());
    }

    #[test]
    fn an_answer_is_taken_back_from_the_row_at_once_by_the_user_alone() {
        let uses = read("a.example.com");
        let (mut m, pane) = open(uses.clone());
        ask(&mut m, asks(pane, 1, uses.clone()));
        answer(&mut m, pane, true);
        m.update(Action::ToggleSection { section: crate::model::Section::Apps }.sent_by(Origin::User));
        assert_eq!(m.selected_applet().as_deref(), Some("wheel"));
        let row = MenuOf::Row(ListRow::Applet("wheel".into()));
        m.update(Action::RowMenu { row, dots: None, keys: false }.sent_by(Origin::User));
        let menu = m.row_menu.clone().unwrap();
        let at = menu.items.iter().position(|item| m.menu_label(*item).starts_with("Take back")).unwrap();
        assert_eq!(m.menu_label(menu.items[at]), "Take back: read a.example.com");
        let take = Action::RowMenuChoose { index: Some(at) };
        assert_eq!(m.refusal(&take, Origin::Socket), Some(USERS_ALONE));
        let effects = m.update(take.sent_by(Origin::User));
        let stop =
            Effect::AppletStop { app: "wheel".into(), repository: None, line: line("a.example.com", Access::Read) };
        assert!(effects.contains(&stop), "what is on its way stops: {effects:?}");
        assert_eq!(ask(&mut m, asks(pane, 2, uses.clone())), [], "asked again");
        // The same line in its pane's own ⋯; of a no, it asks again.
        answer(&mut m, pane, false);
        m.update(Action::RowMenu { row: MenuOf::Pane(pane), dots: None, keys: false }.sent_by(Origin::User));
        let menu = m.row_menu.clone().unwrap();
        assert_eq!(m.menu_label(menu.items[0]), "Ask again: read a.example.com");
        assert!(m.refusal(&Action::RowMenuChoose { index: Some(0) }, Origin::Socket).is_some());
        m.update(Action::RowMenuChoose { index: Some(0) }.sent_by(Origin::User));
        assert!(m.row_menu.is_none() && m.applets.answered("wheel").is_empty());
        assert_eq!(ask(&mut m, asks(pane, 3, uses)), []);
        // It erred: its file of them is there too, first.
        answer(&mut m, pane, false);
        let mut listed = m.applets.listed.clone();
        listed[0].about.errors = true;
        m.update(Action::SetApplets { on: true, listed }.sent_by(Origin::System));
        m.update(Action::RowMenu { row: MenuOf::Pane(pane), dots: None, keys: false }.sent_by(Origin::User));
        assert_eq!(m.row_menu.as_ref().unwrap().items, [Item::AppletErrors, Item::AppletLine(0)]);
        assert_eq!(m.update(Action::RowMenuChoose { index: Some(0) }.sent_by(Origin::User)), [], "the shell opens it");
        assert!(m.row_menu.is_none() && m.applets.answered("wheel").len() == 1);
    }

    #[test]
    fn the_record_reads_back_and_one_edited_to_something_else_is_none() {
        let uses = read("a.example.com");
        let (mut m, pane) = open(uses.clone());
        ask(&mut m, asks(pane, 1, uses));
        answer(&mut m, pane, true);
        let text = serde_json::to_string(&m.applets.kept).unwrap();
        let line = r#"{"network":"a.example.com","access":"read","allowed":true}"#;
        assert_eq!(text, format!(r#"{{"grants":{{"wheel":{{"stamp":"one","lines":[{line}]}}}}}}"#));
        assert_eq!(serde_json::from_str::<Kept>(&text).unwrap(), m.applets.kept);
        assert!(serde_json::from_str::<Kept>(&text.replace("read", "all")).is_err());
    }
}
