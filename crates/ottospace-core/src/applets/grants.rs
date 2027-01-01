//! What an app may do beyond its own pane (`docs/ai/apps/api.md`, "Permissions"): the lines its `app.json` lists in
//! `uses`, and the user's answer to each, asked at its first use on a card over the app. Listing asks, never grants.
//! The answers are ottospace's own record (`Kept`, `<home>/apps.json`): no app's page or builder writes it.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::Refused;
use crate::model::web::Page;
use crate::model::{Effect, Kind, Model, PaneId};

/// Why a client's answer is refused.
pub(crate) const USERS_ALONE: &str = "only the user says what an app may do";
/// Why a client's word of what an app asks is refused.
pub(crate) const SHELLS_ALONE: &str = "only an app's page asks for what it may do";

/// The most lines one app lists: each is a card.
const MAX_LINES: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Access {
    Read,
    /// It reads too.
    Write,
}

/// Whose login a request carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Login {
    /// The user's `gh`, for GitHub's API alone (`gh`).
    Gh,
}

/// One line of `uses`: a host, and what may be done there. Another access is another line, asked anew.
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
        let access = if self.access == Access::Read { "read" } else { "read and write" };
        format!("{access} {}{}", self.host, if self.login.is_some() { " as you" } else { "" })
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
    if listed.network.len() > MAX_LINES {
        return Err(format!("uses: more than {MAX_LINES} hosts"));
    }
    let line = |(host, of): (String, Host)| match is_host(&host) {
        true if of.login.is_some() && host != super::gh::HOST => {
            Err(format!("uses: the gh login is for {} alone", super::gh::HOST))
        }
        true => Ok(Line { host, login: of.login, access: of.access }),
        false => Err("uses: network names a host on the internet, whole and in lower case".to_string()),
    };
    listed.network.into_iter().map(line).collect()
}

/// A public host's whole name, as an address is parsed to it: no port, `*`, address or name of this network.
fn is_host(host: &str) -> bool {
    let named = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'-');
    let whole = host.bytes().all(named) && !host.ends_with('.');
    whole && crate::calendar::feed_refusal(&format!("https://{host}/")).is_none()
}

/// `<home>/apps.json`: the user's answers, by app.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Kept {
    #[serde(default)]
    pub grants: BTreeMap<String, Answers>,
}

/// One app's, while `stamp` is still its folder's: the user's own folder by which one it is, a repository's by
/// what is in it, so a pull ends them.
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

/// An app's page asks to use a host, as the shell read its files now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Use {
    /// The shell's number for the call, which waits for `Effect::AppletMay`.
    pub n: u64,
    pub pane: PaneId,
    pub app: String,
    pub host: String,
    /// The call is no read (`fetch::Method::reads`).
    pub writes: bool,
    pub uses: Vec<Line>,
    pub stamp: String,
    /// Its page is a draft in Design, `uses` the draft's.
    pub draft: bool,
    /// It keeps something already.
    pub keeps: bool,
    /// The repository it is of.
    pub repo: Option<String>,
}

/// A line asked of the user, over its pane.
#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    /// The calls that wait for it, the first names it.
    pub calls: Vec<u64>,
    pub pane: PaneId,
    pub app: String,
    pub line: Line,
    stamp: String,
    /// All the app lists: what it reads can leave by any of them.
    all: Vec<Line>,
    draft: bool,
    keeps: bool,
    repo: Option<String>,
}

impl Card {
    pub fn title(&self, name: &str) -> String {
        let host = &self.line.host;
        let login = if self.line.login.is_some() { " as you, with your gh login" } else { "" };
        match self.line.access {
            Access::Read => format!("{name} wants to read from {host}{login}"),
            Access::Write => format!("{name} wants to read from {host} and change things there{login}"),
        }
    }

    /// What Allow gives, in one sentence; one more for where what it reads could go besides.
    pub fn consequence(&self) -> String {
        let gh = self.line.login.is_some();
        let (reads, writes, then) = if gh {
            (
                "read there all your gh can, private repositories too",
                "read, merge, comment, push and delete there as you, all your gh can, private repositories too",
                ",",
            )
        } else {
            ("read there", "read, post, change and delete there", "")
        };
        let does = match (self.line.access, self.draft) {
            (Access::Read, false) => format!("it {reads}{then} and send there anything it has"),
            (Access::Read, true) => format!("the app and its draft {reads}{then} and send there anything they have"),
            (Access::Write, false) => format!("it {writes}{then} and send there anything it has"),
            // A draft writes nowhere.
            (Access::Write, true) => {
                format!("the app {writes}, its draft {reads}, and both send there anything they have")
            }
        };
        let keeps = match (self.keeps, self.draft) {
            (false, _) => "",
            (true, false) => " or already keeps",
            (true, true) => " or already keep",
        };
        let until = match &self.repo {
            Some(repo) => format!("until its files in the repository {repo} change other than by your Keep"),
            None => "from now on".into(),
        };
        let said = format!("Allow lets {does}{keeps}, unasked {until}.");
        let others: Vec<&str> = self.all.iter().map(|l| l.host.as_str()).filter(|h| *h != self.line.host).collect();
        if others.is_empty() {
            return said;
        }
        format!("{said} What it reads there can go to any other host you allow it: {}.", others.join(", "))
    }
}

impl Model {
    /// App `use.app` calls out. Only while it shows, for a line it lists, that the user allowed; one not asked yet
    /// waits on a card.
    pub(crate) fn applet_use(&mut self, asks: Use, effects: &mut Vec<Effect>) {
        let may = if !self.applet_open_in(asks.pane, &asks.app) || !self.drawn_panes().contains(&asks.pane) {
            Some(Err(Refused::Unavailable))
        } else {
            self.applet_lines_end(
                &asks.app,
                |answers| {
                    // A draft's own list is not the app's yet: it ends none of its answers.
                    let same = answers.stamp == asks.stamp;
                    answers.lines.retain(|answer| same && (asks.draft || asks.uses.contains(&answer.line)));
                },
                effects,
            );
            match asks.uses.iter().find(|line| line.host == asks.host) {
                None => Some(Err(Refused::NotApproved)),
                Some(_) if asks.writes && asks.draft => Some(Err(Refused::Unavailable)),
                Some(line) if asks.writes && line.access == Access::Read => Some(Err(Refused::NotApproved)),
                Some(line) => {
                    let answer = self.applets.kept.grants.get(&asks.app);
                    let answer = answer.and_then(|answers| answers.lines.iter().find(|a| a.line == *line));
                    match answer {
                        Some(answer) if answer.allowed => Some(Ok(())),
                        Some(_) => Some(Err(Refused::NotApproved)),
                        // Put off: a page that asks in a loop does not bring its card back.
                        None if self.applets.put_off.iter().any(|(pane, off)| *pane == asks.pane && off == line) => {
                            Some(Err(Refused::Unavailable))
                        }
                        None => {
                            let line = line.clone();
                            self.applet_card(asks.clone(), line);
                            None
                        }
                    }
                }
            }
        };
        if let Some(may) = may {
            effects.push(Effect::AppletMay { n: asks.n, may });
        }
    }

    /// Whether `pane` is app `id`'s, and there are apps.
    fn applet_open_in(&self, pane: PaneId, id: &str) -> bool {
        let page = self.pane(pane).map(|pane| &pane.kind);
        self.applets.on && matches!(page, Some(Kind::Page { page: Page::App { id: of } }) if of == id)
    }

    /// The call waits on its line's card: one there already, or a new one.
    fn applet_card(&mut self, asks: Use, line: Line) {
        let same = |card: &&mut Card| card.pane == asks.pane && card.line == line && card.stamp == asks.stamp;
        let mut all = asks.uses;
        // A draft's answer is its app's too, which may send what it reads to hosts of its own.
        if let Some(app) = self.applets.listed.iter().find(|app| asks.draft && app.id == asks.app) {
            all.extend(
                app.about
                    .uses
                    .iter()
                    .filter(|line| all.iter().all(|had| had.host != line.host))
                    .cloned()
                    .collect::<Vec<_>>(),
            );
        }
        let mut card = Card {
            calls: vec![asks.n],
            pane: asks.pane,
            app: asks.app,
            line: line.clone(),
            stamp: asks.stamp.clone(),
            all,
            draft: asks.draft,
            keeps: asks.keeps,
            repo: asks.repo,
        };
        match self.applets.cards.iter_mut().find(same) {
            Some(up) if up.consequence() == card.consequence() => up.calls.push(asks.n),
            // Its files changed as it waited: it says so, a card just come (named by this call), so a click on the
            // way answers nothing.
            Some(up) => {
                card.calls.append(&mut up.calls);
                *up = card;
            }
            None => self.applets.cards.push(card),
        }
    }

    /// The user's answer to the card call `n` made on `pane`: kept for the app, given to every card of that line.
    /// None, not now: nothing is kept, and that card alone goes (`Apps::put_off`).
    pub(crate) fn applet_answer(&mut self, pane: PaneId, n: u64, allowed: Option<bool>, effects: &mut Vec<Effect>) {
        let named = |card: &&Card| card.pane == pane && card.calls.first() == Some(&n);
        let Some(asked) = self.applets.cards.iter().find(named).cloned() else { return };
        let Some(allowed) = allowed else {
            self.applets.put_off.push((pane, asked.line.clone()));
            let this = |card: &Card| card.pane == pane && card.line == asked.line;
            return self.applet_cards_end(this, Err(Refused::Unavailable), effects);
        };
        let had = self.applets.kept.grants.remove(&asked.app).filter(|had| had.stamp == asked.stamp);
        let mut answers = had.unwrap_or(Answers { stamp: asked.stamp.clone(), lines: Vec::new() });
        answers.lines.retain(|answer| answer.line != asked.line);
        answers.lines.push(Answer { line: asked.line.clone(), allowed });
        self.applets.kept.grants.insert(asked.app.clone(), answers);
        effects.push(Effect::SaveAppletGrants { kept: self.applets.kept.clone() });
        let may = if allowed { Ok(()) } else { Err(Refused::NotApproved) };
        self.applet_cards_end(
            |card| card.app == asked.app && card.line == asked.line && card.stamp == asked.stamp,
            may,
            effects,
        );
    }

    /// The cards `ends` picks go, their calls answered `may`.
    fn applet_cards_end(&mut self, ends: impl Fn(&Card) -> bool, may: Result<(), Refused>, effects: &mut Vec<Effect>) {
        self.applets.cards.retain(|card| {
            let ends = ends(card);
            if ends {
                effects.extend(card.calls.iter().map(|n| Effect::AppletMay { n: *n, may }));
            }
            !ends
        });
    }

    /// App `id`'s answers as `keep` leaves them, gone with no line; written if they are others.
    fn applet_lines_end(&mut self, id: &str, keep: impl FnOnce(&mut Answers), effects: &mut Vec<Effect>) {
        let Some(mut answers) = self.applets.kept.grants.remove(id) else { return };
        let was = answers.clone();
        keep(&mut answers);
        if !answers.lines.is_empty() {
            self.applets.kept.grants.insert(id.into(), answers);
        }
        if self.applets.kept.grants.get(id) != Some(&was) {
            effects.push(Effect::SaveAppletGrants { kept: self.applets.kept.clone() });
        }
    }

    /// The folder was read: a line an app no longer lists ends its answer. Not while its draft waits, which may.
    pub(crate) fn applet_uses_read(&mut self, effects: &mut Vec<Effect>) {
        for app in self.applets.listed.clone() {
            if app.why.is_none() && !app.about.draft {
                let listed = |answer: &Answer| app.about.uses.contains(&answer.line);
                self.applet_lines_end(&app.id, |answers| answers.lines.retain(listed), effects);
            }
        }
    }

    /// The user takes back their answer to line `at` of app `id`: it asks again. At once: what is on its way stops.
    pub(crate) fn applet_take_back(&mut self, id: &str, at: usize, effects: &mut Vec<Effect>) {
        let Some(line) = self.applets.answered(id).get(at).map(|answer| answer.line.clone()) else { return };
        self.applet_lines_end(id, |answers| drop(answers.lines.remove(at)), effects);
        effects.push(Effect::AppletStop { app: id.into(), host: line.host });
    }

    /// App `id` is another now, or gone: it starts with no answer.
    pub(crate) fn applet_forget(&mut self, id: &str, effects: &mut Vec<Effect>) {
        self.applet_lines_end(id, |answers| answers.lines.clear(), effects);
    }

    /// The user's own Keep changed a repository's app from `was` to `now`: its answers stay.
    pub(crate) fn applet_restamp(&mut self, id: &str, was: &str, now: String, effects: &mut Vec<Effect>) {
        self.applet_lines_end(
            id,
            |answers| {
                if answers.stamp == was {
                    answers.stamp = now;
                }
            },
            effects,
        );
    }

    /// The user clicked in `pane`'s app: what they put off there may be asked again.
    pub(crate) fn applet_clicked(&mut self, pane: PaneId) {
        self.applets.put_off.retain(|(of, _)| *of != pane);
    }

    /// Another document is in `pane`: the calls of the one before are nobody's.
    pub(crate) fn applet_gone(&mut self, pane: PaneId, effects: &mut Vec<Effect>) {
        self.applet_clicked(pane);
        self.applet_cards_end(|card| card.pane == pane, Err(Refused::Unavailable), effects);
    }

    /// Each step: a card goes with its app's pane.
    pub(crate) fn settle_applet_cards(&mut self, effects: &mut Vec<Effect>) {
        let over = |card: &&Card| !self.applet_open_in(card.pane, &card.app);
        let over: Vec<PaneId> = self.applets.cards.iter().filter(over).map(|card| card.pane).collect();
        self.applet_cards_end(|card| over.contains(&card.pane), Err(Refused::Unavailable), effects);
        let mut off = std::mem::take(&mut self.applets.put_off);
        off.retain(|(pane, _)| self.pane(*pane).is_some());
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
        let about = About { uses, ..Default::default() };
        let app = App { id: "wheel".into(), name: "Wheel".into(), why: None, about };
        m.update(Action::SetApplets { on: true, listed: vec![app] }.sent_by(Origin::System))
    }

    fn asks(pane: PaneId, n: u64, uses: Vec<Line>) -> Use {
        let (app, host, stamp) = ("wheel".into(), "a.example.com".into(), "one".into());
        Use { n, pane, app, host, writes: false, uses, stamp, draft: false, keeps: false, repo: None }
    }

    fn ask(m: &mut Model, asks: Use) -> Vec<(u64, Result<(), Refused>)> {
        may(&m.update(Action::AppletUse(asks).sent_by(Origin::System)))
    }

    fn may(effects: &[Effect]) -> Vec<(u64, Result<(), Refused>)> {
        let may = |e: &Effect| if let Effect::AppletMay { n, may } = e { Some((*n, *may)) } else { None };
        effects.iter().filter_map(may).collect()
    }

    fn answer(m: &mut Model, pane: PaneId, n: u64, allowed: bool) -> Vec<(u64, Result<(), Refused>)> {
        may(&m.update(Action::AppletAnswer { pane, n, allowed: Some(allowed) }.sent_by(Origin::User)))
    }

    const NO: Result<(), Refused> = Err(Refused::NotApproved);
    const NOT_HERE: Result<(), Refused> = Err(Refused::Unavailable);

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
    fn a_host_is_asked_once_and_only_one_it_lists() {
        let uses = read("a.example.com");
        let (mut m, pane) = open(uses.clone());
        assert_eq!(ask(&mut m, Use { host: "b.example.com".into(), ..asks(pane, 1, uses.clone()) }), [(1, NO)]);
        assert_eq!(ask(&mut m, asks(pane, 2, vec![])), [(2, NO)], "listing nothing, it has nothing");
        assert!(m.applets.cards.is_empty());
        // Two calls wait on one card.
        assert_eq!(ask(&mut m, asks(pane, 3, uses.clone())), []);
        assert_eq!(ask(&mut m, asks(pane, 4, uses.clone())), []);
        assert_eq!(m.applets.cards.len(), 1);
        assert_eq!(answer(&mut m, pane, 3, true), [(3, Ok(())), (4, Ok(()))]);
        assert_eq!(ask(&mut m, asks(pane, 5, uses.clone())), [(5, Ok(()))]);
        // Reading is no writing.
        assert_eq!(ask(&mut m, Use { writes: true, ..asks(pane, 6, uses) }), [(6, NO)]);
        assert!(m.applets.cards.is_empty());
    }

    #[test]
    fn only_the_user_answers_and_only_the_shell_asks() {
        let uses = read("a.example.com");
        let (mut m, pane) = open(uses.clone());
        ask(&mut m, asks(pane, 1, uses.clone()));
        let answers = [Some(true), Some(false), None].map(|allowed| Action::AppletAnswer { pane, n: 1, allowed });
        let grants = Kept { grants: [("wheel".into(), Answers { stamp: "one".into(), lines: vec![] })].into() };
        for origin in [Origin::Socket, Origin::System] {
            for answer in answers.iter().chain([&Action::AppletClicked { pane }]) {
                assert_eq!(m.refusal(answer, origin), Some(USERS_ALONE), "{origin:?}");
                assert_eq!(may(&m.update(answer.clone().sent_by(origin))), []);
            }
        }
        for action in [
            Action::AppletUse(asks(pane, 2, uses)),
            Action::SetAppletGrants { kept: grants },
            Action::AppletKept { id: "wheel".into(), was: "one".into(), now: "two".into() },
        ] {
            assert_eq!(m.refusal(&action, Origin::Socket), Some(SHELLS_ALONE), "{action:?}");
        }
        assert_eq!((m.applets.cards.len(), m.applets.kept.grants.len()), (1, 0), "still asked");
    }

    #[test]
    fn a_no_is_kept_and_another_access_or_line_is_asked_anew() {
        let uses = read("a.example.com");
        let (mut m, pane) = open(uses.clone());
        ask(&mut m, asks(pane, 1, uses.clone()));
        assert_eq!(answer(&mut m, pane, 1, false), [(1, NO)]);
        assert_eq!(ask(&mut m, asks(pane, 2, uses)), [(2, NO)]);
        let write = vec![line("a.example.com", Access::Write), line("b.example.com", Access::Read)];
        assert_eq!(ask(&mut m, asks(pane, 3, write.clone())), [], "it asks for more");
        let card = m.applets.cards[0].clone();
        assert_eq!(card.title("Wheel"), "Wheel wants to read from a.example.com and change things there");
        assert_eq!(
            card.consequence(),
            "Allow lets it read, post, change and delete there and send there anything it has, unasked from now on. \
             What it reads there can go to any other host you allow it: b.example.com."
        );
        answer(&mut m, pane, 3, true);
        assert_eq!(ask(&mut m, Use { writes: true, ..asks(pane, 4, write.clone()) }), [(4, Ok(()))]);
        assert_eq!(ask(&mut m, Use { host: "b.example.com".into(), ..asks(pane, 5, write) }), [], "a new line asks");
        // The one before is gone: back at it, it is asked again.
        m.update(Action::AppletGone { pane }.sent_by(Origin::System));
        assert_eq!(ask(&mut m, asks(pane, 6, read("a.example.com"))), []);
    }

    /// The login is another line: a yes to the host without it is none to it.
    #[test]
    fn a_login_is_asked_by_itself_and_says_whose_it_is() {
        let plain = read("a.example.com");
        let (mut m, pane) = open(plain.clone());
        ask(&mut m, asks(pane, 1, plain.clone()));
        answer(&mut m, pane, 1, true);
        let gh = |access: Access| vec![Line { login: Some(Login::Gh), ..line("a.example.com", access) }];
        assert_eq!(ask(&mut m, asks(pane, 2, gh(Access::Read))), []);
        let card = &m.applets.cards[0];
        assert_eq!(card.title("Wheel"), "Wheel wants to read from a.example.com as you, with your gh login");
        assert!(card.consequence().contains("private repositories too"));
        answer(&mut m, pane, 2, true);
        assert_eq!(ask(&mut m, Use { writes: true, ..asks(pane, 3, gh(Access::Read)) }), [(3, NO)]);
        assert_eq!(ask(&mut m, asks(pane, 4, gh(Access::Write))), []);
        assert!(
            m.applets.cards[0].consequence().contains("merge, comment, push and delete there as you, all your gh can")
        );
    }

    #[test]
    fn a_card_says_in_one_sentence_all_that_its_allow_gives() {
        let (mut m, pane) = open(read("a.example.com"));
        let mut said = |asks: Use| {
            m.applets.cards.clear();
            ask(&mut m, asks);
            m.applets.cards[0].consequence()
        };
        let plain = asks(pane, 1, read("a.example.com"));
        assert_eq!(
            said(plain.clone()),
            "Allow lets it read there and send there anything it has, unasked from now on."
        );
        assert_eq!(
            said(Use { keeps: true, repo: Some("canvas".into()), ..plain.clone() }),
            "Allow lets it read there and send there anything it has or already keeps, unasked until its files in the \
             repository canvas change other than by your Keep."
        );
        assert_eq!(
            said(Use { keeps: true, draft: true, ..plain.clone() }),
            "Allow lets the app and its draft read there and send there anything they have or already keep, unasked \
             from now on."
        );
        // A draft's writes are refused whatever is allowed.
        assert_eq!(
            said(Use { draft: true, uses: vec![line("a.example.com", Access::Write)], ..plain }),
            "Allow lets the app read, post, change and delete there, its draft read there, and both send there anything \
             they have, unasked from now on."
        );
    }

    #[test]
    fn a_waiting_card_says_what_its_app_lists_now_and_a_drafts_what_its_app_does() {
        let (a, b) = (line("a.example.com", Access::Read), line("b.example.com", Access::Read));
        let other = "What it reads there can go to any other host you allow it: b.example.com.";
        let (mut m, pane) = open(vec![a.clone()]);
        ask(&mut m, asks(pane, 1, vec![a.clone()]));
        ask(&mut m, asks(pane, 2, vec![a.clone(), b.clone()]));
        assert_eq!(m.applets.cards.len(), 1);
        assert!(m.applets.cards[0].consequence().ends_with(other));
        assert_eq!(answer(&mut m, pane, 1, true), [], "a click on the card as it was");
        assert_eq!(answer(&mut m, pane, 2, true), [(2, Ok(())), (1, Ok(()))]);

        let (mut m, pane) = open(vec![a.clone(), b]);
        ask(&mut m, Use { draft: true, ..asks(pane, 1, vec![a]) });
        assert!(m.applets.cards[0].consequence().ends_with(other), "the app keeps what its draft reads");
    }

    /// ×: no answer is kept, and a page that asks in a loop gets no card until the user's click in it.
    #[test]
    fn a_line_put_off_is_not_asked_again_until_the_user_is_back_at_the_app() {
        let uses = vec![line("a.example.com", Access::Read), line("b.example.com", Access::Read)];
        let (mut m, pane) = open(uses.clone());
        let later =
            |m: &mut Model, n: u64| m.update(Action::AppletAnswer { pane, n, allowed: None }.sent_by(Origin::User));
        ask(&mut m, asks(pane, 1, uses.clone()));
        ask(&mut m, asks(pane, 2, uses.clone()));
        let effects = later(&mut m, 1);
        assert_eq!(may(&effects), [(1, NOT_HERE), (2, NOT_HERE)]);
        assert!(!effects.iter().any(|e| matches!(e, Effect::SaveAppletGrants { .. })), "{effects:?}");
        assert!(m.applets.cards.is_empty() && m.applets.kept == Kept::default());
        for n in 3..9 {
            assert_eq!(ask(&mut m, asks(pane, n, uses.clone())), [(n, NOT_HERE)]);
        }
        assert_eq!(
            ask(&mut m, Use { host: "b.example.com".into(), ..asks(pane, 9, uses.clone()) }),
            [],
            "another line"
        );
        m.update(Action::AppletClicked { pane: pane + 1 }.sent_by(Origin::User));
        assert_eq!(ask(&mut m, asks(pane, 10, uses.clone())), [(10, NOT_HERE)], "a click elsewhere");
        m.update(Action::AppletClicked { pane }.sent_by(Origin::User));
        assert_eq!(ask(&mut m, asks(pane, 11, uses.clone())), []);
        later(&mut m, 11);
        m.update(Action::AppletGone { pane }.sent_by(Origin::System));
        assert_eq!(ask(&mut m, asks(pane, 12, uses)), [], "opened anew");
        later(&mut m, 12);
        assert!(m.applets.put_off(pane));
        m.update(Action::Close { pane: Some(pane) }.sent_by(Origin::User));
        assert!(m.applets.put_off.is_empty());
    }

    #[test]
    fn a_folder_that_is_another_or_a_line_taken_out_ends_the_answer() {
        let uses = read("a.example.com");
        let (mut m, pane) = open(uses.clone());
        let allow = |m: &mut Model, n: u64| {
            ask(m, asks(pane, n, uses.clone()));
            answer(m, pane, n, true);
        };
        allow(&mut m, 1);
        assert_eq!(ask(&mut m, Use { stamp: "two".into(), ..asks(pane, 2, uses.clone()) }), [], "changed, it asks");
        assert!(m.applets.answered("wheel").is_empty());
        // Back at what was allowed: that answer is gone with it.
        answer(&mut m, pane, 2, false);
        assert_eq!(ask(&mut m, asks(pane, 3, uses.clone())), []);
        answer(&mut m, pane, 3, true);
        // The user's own Keep of a repository's.
        let kept = |was: &str, now: &str| {
            Action::AppletKept { id: "wheel".into(), was: was.into(), now: now.into() }.sent_by(Origin::System)
        };
        m.update(kept("other", "two"));
        assert_eq!(ask(&mut m, asks(pane, 4, uses.clone())), [(4, Ok(()))]);
        m.update(kept("one", "two"));
        assert_eq!(ask(&mut m, Use { stamp: "two".into(), ..asks(pane, 5, uses.clone()) }), [(5, Ok(()))]);
        // No longer listed, by the folder as it is read.
        let effects = listed(&mut m, vec![]);
        assert!(matches!(&effects[..], [Effect::SaveAppletGrants { kept }] if kept.grants.is_empty()), "{effects:?}");
    }

    #[test]
    fn a_draft_reads_by_the_apps_answers_and_writes_nowhere() {
        let write = vec![line("a.example.com", Access::Write)];
        let (mut m, pane) = open(write.clone());
        ask(&mut m, asks(pane, 1, write.clone()));
        answer(&mut m, pane, 1, true);
        let draft = |n: u64, uses: &[Line]| Use { draft: true, ..asks(pane, n, uses.to_vec()) };
        assert_eq!(ask(&mut m, draft(2, &write)), [(2, Ok(()))]);
        assert_eq!(ask(&mut m, Use { writes: true, ..draft(3, &write) }), [(3, NOT_HERE)]);
        // Its own list is not the app's: what it leaves out stays the app's, what it adds is asked.
        assert_eq!(ask(&mut m, draft(4, &[])), [(4, NO)]);
        assert_eq!(ask(&mut m, Use { host: "b.example.com".into(), ..draft(5, &read("b.example.com")) }), []);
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
        answer(&mut m, pane, 3, true);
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
        answer(&mut m, pane, 1, true);
        m.update(Action::ToggleSection { section: crate::model::Section::Apps }.sent_by(Origin::User));
        let row = MenuOf::Row(ListRow::Applet("wheel".into()));
        m.update(Action::RowMenu { row, dots: None, keys: false }.sent_by(Origin::User));
        let menu = m.row_menu.clone().unwrap();
        let at = menu.items.iter().position(|item| m.menu_label(*item).starts_with("Take back")).unwrap();
        assert_eq!(m.menu_label(menu.items[at]), "Take back: read a.example.com");
        let take = Action::RowMenuChoose { index: Some(at) };
        assert_eq!(m.refusal(&take, Origin::Socket), Some(USERS_ALONE));
        let effects = m.update(take.sent_by(Origin::User));
        let stop = Effect::AppletStop { app: "wheel".into(), host: "a.example.com".into() };
        assert!(effects.contains(&stop), "what is on its way stops: {effects:?}");
        assert_eq!(ask(&mut m, asks(pane, 2, uses.clone())), [], "asked again");
        // The same line in its pane's own ⋯; of a no, it asks again.
        answer(&mut m, pane, 2, false);
        m.update(Action::RowMenu { row: MenuOf::Pane(pane), dots: None, keys: false }.sent_by(Origin::User));
        let menu = m.row_menu.clone().unwrap();
        assert_eq!(m.menu_label(menu.items[0]), "Ask again: read a.example.com");
        assert!(m.refusal(&Action::RowMenuChoose { index: Some(0) }, Origin::Socket).is_some());
        m.update(Action::RowMenuChoose { index: Some(0) }.sent_by(Origin::User));
        assert!(m.row_menu.is_none() && m.applets.answered("wheel").is_empty());
        assert_eq!(ask(&mut m, asks(pane, 3, uses)), []);
        // It erred: its file of them is there too, first.
        answer(&mut m, pane, 3, false);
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
        answer(&mut m, pane, 1, true);
        let text = serde_json::to_string(&m.applets.kept).unwrap();
        let line = r#"{"network":"a.example.com","access":"read","allowed":true}"#;
        assert_eq!(text, format!(r#"{{"grants":{{"wheel":{{"stamp":"one","lines":[{line}]}}}}}}"#));
        assert_eq!(serde_json::from_str::<Kept>(&text).unwrap(), m.applets.kept);
        assert!(serde_json::from_str::<Kept>(&text.replace("read", "all")).is_err());
    }
}
