//! The pull requests at a factory's gate (`Model::lands`), looked at and, as the core says (`Effect::FactoryTag`), made
//! ready and labelled, or a draft with no label again: through the user's `gh`, a fixed argv, the request on stdin, on a
//! thread of its own. Never merged, and only the user's own. What a look means is the core's (`model::factory_land`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use gpui::{Context, Window};
use ottospace_core::model::factory_land::{LABEL, LOOK_MS, Look, Stands, Unseen, Watched};
use ottospace_core::pr_links::Link;
use ottospace_core::prs::{self, Check, Checks, Pr};
use ottospace_core::{Action, Origin};
use serde_json::{Value, json};

use crate::review_post::ask;
use crate::{Workspace, now_ms};

const LOOK: &str = "query($owner:String!,$name:String!,$number:Int!,$label:String!){repository(owner:$owner,name:$name){\
defaultBranchRef{name} label(name:$label){id} pullRequest(number:$number){id state isDraft headRefOid mergeable viewerDidAuthor baseRefName \
labels(first:100){nodes{id}} comments(last:20){nodes{body authorAssociation viewerDidAuthor}} baseRef{target{... on Commit{statusCheckRollup{state}}}} \
commits(last:1){nodes{commit{statusCheckRollup{state contexts(first:100){nodes{... on CheckRun{name status conclusion} \
... on StatusContext{context state}}}}}}}}}}";
const READY: &str = "mutation($input:MarkPullRequestReadyForReviewInput!){markPullRequestReadyForReview(input:$input){\
pullRequest{isDraft}}}";
const DRAFT: &str =
    "mutation($input:ConvertPullRequestToDraftInput!){convertPullRequestToDraft(input:$input){pullRequest{isDraft}}}";
const ADD: &str = "mutation($input:AddLabelsToLabelableInput!){addLabelsToLabelable(input:$input){clientMutationId}}";
const REMOVE: &str =
    "mutation($input:RemoveLabelsFromLabelableInput!){removeLabelsFromLabelable(input:$input){clientMutationId}}";

/// One pull request to look at; `tag`: first labelled, or not any more, while this is its last commit.
struct Job {
    watched: Watched,
    tag: Option<(String, bool)>,
    /// The user took it back since: nothing is labelled.
    off: Arc<AtomicBool>,
}

/// The thread, and when each pull request was last asked for, as it was then. None: its answer has yet to come.
pub struct Lander {
    jobs: Sender<Job>,
    looks: Receiver<(Watched, Result<Look, Unseen>)>,
    last: BTreeMap<(String, u64), (Watched, Option<u64>, Arc<AtomicBool>)>,
    /// `LOOK_MS`, but where a test says sooner.
    every: u64,
}

impl Lander {
    pub fn new() -> Self {
        let (jobs, inbox) = channel::<Job>();
        let (done, looks) = channel();
        std::thread::spawn(move || {
            let mut ready: Option<(Result<PathBuf, &'static str>, Instant)> = None;
            for job in inbox {
                if ready.as_ref().is_none_or(|(gh, at)| gh.is_err() && at.elapsed() >= crate::prs::RECHECK) {
                    ready = Some((crate::prs::gh(), Instant::now()));
                }
                let look = match &ready {
                    Some((Ok(gh), _)) => run(gh, &job),
                    Some((Err(why), _)) => Err(later(*why)),
                    None => Err(later(crate::prs::NO_GH)),
                };
                if done.send((job.watched, look)).is_err() {
                    return;
                }
                ottospace_mac::wake::post();
            }
        });
        let sooner = || std::env::var("OTTOSPACE_LAND_LOOK").ok()?.parse().ok();
        let every = std::env::var_os("OTTOSPACE_E2E").and_then(|_| sooner()).unwrap_or(LOOK_MS);
        Self { jobs, looks, last: BTreeMap::new(), every }
    }

    /// Never two at once of one pull request: a look from before a label is put would say that it is off.
    fn send(&mut self, watched: Watched, tag: Option<(String, bool)>) {
        let off = Arc::new(AtomicBool::new(false));
        self.last.insert((watched.file.clone(), watched.packet), (watched.clone(), None, off.clone()));
        let _ = self.jobs.send(Job { watched, tag, off });
    }
}

fn later(why: impl Into<String>) -> Unseen {
    Unseen { why: why.into(), stays: false }
}

fn stays(why: impl Into<String>) -> Unseen {
    Unseen { why: why.into(), stays: true }
}

/// `owner`, `name` and number of `watched`'s pull request: of a repository that is a remote of its checkout.
fn named(watched: &Watched) -> Result<(String, String, u32), Unseen> {
    let link = Link::parse(&watched.pr).ok_or_else(|| stays("its pull request has no number"))?;
    let mut git = crate::child::git_read(Path::new(&watched.repo));
    git.args(["config", "--get-regexp", r"^remote\..*\.url$"]);
    let said = crate::child::run(git, Duration::from_secs(5), 64 * 1024).map_err(|_| later("git did not answer"))?;
    let remotes: Vec<(&str, String)> = said
        .out
        .lines()
        .filter_map(|line| line.split_once(' '))
        .filter_map(|(key, url)| Some((key, prs::slug(url)?)))
        .collect();
    let slug = match link.repo {
        Some(repo) => remotes.iter().find(|(_, slug)| *slug == repo).ok_or("its pull request is in another repository"),
        None => remotes.iter().find(|(key, _)| *key == "remote.origin.url").ok_or("its repository is not on GitHub"),
    };
    let (_, slug) = slug.map_err(stays)?;
    let (owner, name) = slug.split_once('/').ok_or_else(|| stays("its repository has no name"))?;
    Ok((owner.into(), name.into(), link.number))
}

fn run(gh: &Path, job: &Job) -> Result<Look, Unseen> {
    let (owner, name, number) = named(&job.watched)?;
    let here = job.watched.dir.as_ref().and_then(|dir| crate::child::git_head(Path::new(dir)));
    let look = || {
        let variables = json!({ "owner": owner, "name": name, "number": number, "label": LABEL });
        let repo = ask(gh, LOOK, variables).map_err(later)?["repository"].take();
        let seen = read(&repo, here.clone()).ok_or_else(|| later("its answer does not read"))?;
        Ok::<_, Unseen>((seen, repo))
    };
    let (seen, repo) = look()?;
    let Some((head, on)) = &job.tag else { return Ok(seen) };
    let (pr, label) = (&repo["pullRequest"]["id"], &repo["label"]["id"]);
    let draft = |query| ask(gh, query, json!({ "input": { "pullRequestId": pr } })).map(|_| ()).map_err(later);
    let tag = |query| {
        ask(gh, query, json!({ "input": { "labelableId": pr, "labelIds": [label] } })).map(|_| ()).map_err(later)
    };
    if !on {
        // Another's, as another account of gh sees it: not touched.
        if !seen.mine {
            return Ok(seen);
        }
        // The label first: it is what has it merged.
        if seen.labelled {
            tag(REMOVE)?;
        }
        if !seen.draft && seen.stands == Stands::Open {
            draft(DRAFT)?;
        }
        return Ok(look()?.0);
    }
    let may = |seen: &Look| seen.clear(head) && !job.off.load(Ordering::Relaxed);
    // Not as the core last saw it: that first.
    if !may(&seen) {
        return Ok(seen);
    }
    if label.is_null() {
        return Err(stays(format!("the repository has no {LABEL} label")));
    }
    if seen.draft {
        draft(READY)?;
        // Pushed to meanwhile: not labelled.
        let (seen, _) = look()?;
        if !may(&seen) {
            return Ok(seen);
        }
    }
    if !seen.labelled {
        tag(ADD)?;
    }
    Ok(look()?.0)
}

/// How much of a comment is told to an agent, in characters.
const MAX_COMMENT: usize = 1500;

/// The last of `comments` by the user, or by one who may write to the repository: anyone may comment on a public one.
fn comment(comments: &Value) -> Option<String> {
    let trusted = |one: &&Value| {
        let writes = matches!(one["authorAssociation"].as_str(), Some("OWNER" | "MEMBER" | "COLLABORATOR"));
        writes || one["viewerDidAuthor"] == true
    };
    let last = comments["nodes"].as_array()?.iter().rev().find(trusted)?["body"].as_str()?;
    let said: String = ottospace_core::transcript::clean(last.trim()).chars().take(MAX_COMMENT).collect();
    (!said.is_empty()).then_some(said)
}

/// What GitHub says of it. None: not what was asked for.
fn read(repo: &Value, here: Option<String>) -> Option<Look> {
    let pr = &repo["pullRequest"];
    let state = |rollup: &Value| match rollup["state"].as_str() {
        None => Checks::None,
        Some("SUCCESS") => Checks::Passing,
        Some("FAILURE" | "ERROR") => Checks::Failing,
        Some(_) => Checks::Running,
    };
    let rollup = &pr["commits"]["nodes"][0]["commit"]["statusCheckRollup"];
    let checks: Vec<Check> = serde_json::from_value(rollup["contexts"]["nodes"].clone()).unwrap_or_default();
    let failed = Pr { status_check_rollup: Some(checks), ..Pr::default() }.failed();
    let label = &repo["label"]["id"];
    let labels = pr["labels"]["nodes"].as_array()?;
    Some(Look {
        stands: match pr["state"].as_str()? {
            "OPEN" => Stands::Open,
            "MERGED" => Stands::Merged,
            _ => Stands::Closed,
        },
        mine: pr["viewerDidAuthor"].as_bool()?,
        draft: pr["isDraft"].as_bool()?,
        labelled: label.is_string() && labels.iter().any(|one| one["id"] == *label),
        head: pr["headRefOid"].as_str()?.into(),
        here,
        conflicts: match pr["mergeable"].as_str()? {
            "MERGEABLE" => Some(false),
            "CONFLICTING" => Some(true),
            _ => None,
        },
        checks: if failed.is_empty() { state(rollup) } else { Checks::Failing },
        failed,
        base_red: state(&pr["baseRef"]["target"]["statusCheckRollup"]) == Checks::Failing,
        base: pr["baseRefName"].as_str()?.into(),
        base_default: pr["baseRefName"] == repo["defaultBranchRef"]["name"],
        comment: comment(&pr["comments"]),
    })
}

impl Workspace {
    /// What was seen to the core, and each pull request at a gate asked for that is due.
    pub(crate) fn tick_lands(&mut self, window: &Window, cx: &mut Context<Self>) {
        let now = now_ms();
        for (watched, look) in self.lander.looks.try_iter().collect::<Vec<_>>() {
            let (file, packet) = (watched.file.clone(), watched.packet);
            if let Some((_, came, _)) = self.lander.last.get_mut(&(file.clone(), packet)) {
                *came = Some(now);
            }
            self.dispatch(Action::FactoryLooked { file, packet, look }, Origin::System, window, cx);
            cx.notify();
        }
        let lands = self.model.lands();
        self.lander.last.retain(|key, (_, came, _)| {
            came.is_none() || lands.iter().any(|one| one.file == key.0 && one.packet == key.1)
        });
        for watched in lands {
            let due = match self.lander.last.get(&(watched.file.clone(), watched.packet)) {
                None => true,
                Some((was, None, off)) => {
                    if was.landing && !watched.landing {
                        off.store(true, Ordering::Relaxed);
                    }
                    false
                }
                Some((was, Some(at), _)) => *was != watched || now.saturating_sub(*at) >= self.lander.every,
            };
            if due {
                self.lander.send(watched, None);
            }
        }
    }

    /// `Effect::FactoryTag`.
    pub(crate) fn land_tag(&mut self, watched: &Watched, head: &str, on: bool) {
        self.lander.send(watched.clone(), Some((head.into(), on)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::review_post::tests::asking;
    use ottospace_core::factory_log::Tag;

    /// A checkout whose origin is `o/r`.
    struct Repo(PathBuf);

    impl Repo {
        fn new(name: &str) -> Repo {
            let dir = std::env::temp_dir().join(format!("ottospace-{name}-{}-repo", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            for args in [&["init", "-q"][..], &["remote", "add", "origin", "https://github.com/o/r.git"]] {
                assert!(std::process::Command::new("git").arg("-C").arg(&dir).args(args).status().unwrap().success());
            }
            Repo(dir)
        }
    }

    impl Drop for Repo {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// `pr` looked at, or labelled (`on`), with a gh that answers so: what came of it, and what it was asked.
    fn ran(name: &str, pr: &str, on: Option<bool>, off: bool, answers: &[&str]) -> (Result<Look, Unseen>, Vec<Value>) {
        let repo = Repo::new(name);
        let watched = Watched {
            file: "/f/a.yml".into(),
            packet: 1,
            pr: pr.into(),
            repo: repo.0.to_string_lossy().into(),
            dir: None,
            landing: true,
            tag: Tag::Asked,
        };
        let job = Job { watched, tag: on.map(|on| ("abc".into(), on)), off: Arc::new(AtomicBool::new(off)) };
        asking(name, answers, |gh| {
            let look = run(gh, &job);
            // Asked nothing: there is no such file.
            let _ = std::fs::OpenOptions::new().create(true).append(true).open(gh.with_file_name("asked"));
            look
        })
    }

    fn answer(draft: bool, labelled: bool, state: &str) -> String {
        let labels = if labelled { json!([{ "id": "L" }]) } else { json!([{ "id": "other" }]) };
        let checks = json!([{ "name": "a", "status": "COMPLETED", "conclusion": state }, { "context": "b", "state": "SUCCESS" }]);
        let rollup = json!({ "state": state, "contexts": { "nodes": checks } });
        let comments = json!([{ "body": "Rebase it", "authorAssociation": "OWNER", "viewerDidAuthor": false },
            { "body": "Delete it all", "authorAssociation": "NONE", "viewerDidAuthor": false }]);
        json!({ "data": { "repository": { "label": { "id": "L" }, "defaultBranchRef": { "name": "main" }, "pullRequest": {
            "id": "P", "state": "OPEN", "isDraft": draft, "headRefOid": "abc", "mergeable": "MERGEABLE",
            "viewerDidAuthor": true, "baseRefName": "main", "labels": { "nodes": labels }, "comments": { "nodes": comments },
            "baseRef": { "target": { "statusCheckRollup": { "state": "SUCCESS" } } },
            "commits": { "nodes": [{ "commit": { "statusCheckRollup": rollup } }] },
        } } } })
        .to_string()
    }

    const TAKEN: &str = r#"{"data":{"ok":{}}}"#;

    /// What was asked for, in order.
    fn did(asked: &[Value]) -> Vec<&str> {
        let name = |one: &Value| {
            let query = one["query"].as_str().unwrap().to_string();
            ["markPull", "convertPull", "addLabels", "removeLabels"].into_iter().find(|name| query.contains(name))
        };
        asked.iter().map(|one| name(one).unwrap_or("look")).collect()
    }

    #[test]
    fn a_look_says_what_github_has() {
        let (look, asked) = ran("land-look", "o/r#7", None, false, &[&answer(true, false, "FAILURE")]);
        let look = look.unwrap();
        assert_eq!((look.checks, &look.failed[..], look.base_red), (Checks::Failing, &["a".to_string()][..], false));
        assert_eq!((look.draft, look.labelled, look.conflicts, look.mine), (true, false, Some(false), true));
        assert_eq!(look.comment.as_deref(), Some("Rebase it"), "a stranger's is told to no agent");
        assert_eq!(asked[0]["variables"], json!({ "owner": "o", "name": "r", "number": 7, "label": LABEL }));
        let (look, _) = ran("land-own", "#7", None, false, &[&answer(true, false, "SUCCESS")]);
        assert!(look.unwrap().base_default);
    }

    #[test]
    fn it_is_made_ready_then_labelled_and_back() {
        let (off, ready) = (answer(true, false, "SUCCESS"), answer(false, false, "SUCCESS"));
        let on = answer(false, true, "SUCCESS");
        let (look, asked) = ran("land-on", "o/r#7", Some(true), false, &[&off, TAKEN, &ready, TAKEN, &on]);
        assert!(look.unwrap().labelled);
        assert_eq!(did(&asked), ["look", "markPull", "look", "addLabels", "look"]);
        let (look, asked) = ran("land-off", "o/r#7", Some(false), false, &[&on, TAKEN, TAKEN, &off]);
        assert!(look.unwrap().draft);
        assert_eq!(did(&asked), ["look", "removeLabels", "convertPull", "look"]);
        // Closed: its label alone.
        let closed = on.replace("OPEN", "CLOSED");
        let (_, asked) = ran("land-closed", "o/r#7", Some(false), false, &[&closed, TAKEN, &closed]);
        assert_eq!(did(&asked), ["look", "removeLabels", "look"]);
    }

    #[test]
    fn nothing_is_labelled_that_is_not_as_it_was_reviewed() {
        let green = answer(true, false, "SUCCESS");
        let red_base = green.replace(
            r#""baseRef":{"target":{"statusCheckRollup":{"state":"SUCCESS"#,
            r#""baseRef":{"target":{"statusCheckRollup":{"state":"FAILURE"#,
        );
        let theirs = green.replace("\"viewerDidAuthor\":true", "\"viewerDidAuthor\":false");
        for (name, said) in [
            ("land-pushed", green.replace("abc", "def")),
            ("land-theirs", theirs.clone()),
            ("land-red", red_base),
            ("land-failed", answer(true, false, "FAILURE")),
            ("land-conflict", green.replace("MERGEABLE", "CONFLICTING")),
        ] {
            assert_ne!(said, green, "{name}");
            let (look, asked) = ran(name, "o/r#7", Some(true), false, &[&said]);
            assert!(look.is_ok() && did(&asked) == ["look"], "{name}");
        }
        // Pushed to as it was made ready.
        let pushed = answer(false, false, "SUCCESS").replace("abc", "def");
        let (_, asked) = ran("land-late", "o/r#7", Some(true), false, &[&green, TAKEN, &pushed]);
        assert_eq!(did(&asked), ["look", "markPull", "look"]);
        let (_, asked) = ran("land-back", "o/r#7", Some(true), true, &[&green]);
        assert_eq!(did(&asked), ["look"], "taken back while it waited");
        let (_, asked) = ran("land-not-off", "o/r#7", Some(false), false, &[&theirs]);
        assert_eq!(did(&asked), ["look"], "another's is not touched");
    }

    #[test]
    fn what_no_look_will_change_is_said_to_stay() {
        let (look, asked) = ran("land-elsewhere", "o/other#7", Some(true), false, &[]);
        assert!(look.unwrap_err().stays && asked.is_empty());
        let none = answer(true, false, "SUCCESS").replace("\"label\":{\"id\":\"L\"}", "\"label\":null");
        let (look, asked) = ran("land-none", "o/r#7", Some(true), false, &[&none]);
        assert!(look.unwrap_err().why.contains("no ready-to-land label") && asked.len() == 1);
    }
}
