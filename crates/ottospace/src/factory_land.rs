//! The pull requests at a factory's gate (`Model::lands`), looked at and, as the core says (`Effect::FactoryTag`), made
//! ready and labelled, or a draft with no label again: through the user's `gh`, a fixed argv, the request on stdin, on a
//! thread of its own. Never merged, and only the user's own. What a look means is the core's (`model::factory_land`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use gpui::{Context, Window};
use ottospace_core::model::factory_land::{LABEL, LOOK_MS, Look, Stands, Watched};
use ottospace_core::pr_links::Link;
use ottospace_core::prs::{self, Check, Checks, Pr};
use ottospace_core::{Action, Origin};
use serde_json::{Value, json};

use crate::review_post::ask;
use crate::{Workspace, now_ms};

const LOOK: &str = "query($owner:String!,$name:String!,$number:Int!,$label:String!){repository(owner:$owner,name:$name){\
label(name:$label){id} pullRequest(number:$number){id state isDraft headRefOid mergeable viewerDidAuthor baseRefName \
labels(first:100){nodes{id}} baseRef{target{... on Commit{statusCheckRollup{state}}}} \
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
}

/// The thread, and when each pull request was last asked for, as it was then. None: its answer has yet to come.
pub struct Lander {
    jobs: Sender<Job>,
    looks: Receiver<(Watched, Result<Look, String>)>,
    last: BTreeMap<(String, u64), (Watched, Option<u64>)>,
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
                    Some((Err(why), _)) => Err(why.to_string()),
                    None => Err(crate::prs::NO_GH.into()),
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
        self.last.insert((watched.file.clone(), watched.packet), (watched.clone(), None));
        let _ = self.jobs.send(Job { watched, tag });
    }
}

/// `owner`, `name` and number of `watched`'s pull request.
fn named(watched: &Watched) -> Result<(String, String, u32), String> {
    let link = Link::parse(&watched.pr).ok_or("its pull request has no number")?;
    let own = || {
        let mut git = crate::child::git_read(Path::new(&watched.repo));
        git.args(["remote", "get-url", "origin"]);
        let said = crate::child::run(git, Duration::from_secs(5), 4096).ok().filter(|said| said.ok)?;
        prs::slug(&said.out)
    };
    let slug = link.repo.or_else(own).ok_or("its repository is not on GitHub")?;
    let (owner, name) = slug.split_once('/').ok_or("its repository has no name")?;
    Ok((owner.into(), name.into(), link.number))
}

fn run(gh: &Path, job: &Job) -> Result<Look, String> {
    let (owner, name, number) = named(&job.watched)?;
    let here = job.watched.dir.as_ref().and_then(|dir| crate::child::git_head(Path::new(dir)));
    let look = || {
        let data = ask(gh, LOOK, json!({ "owner": owner, "name": name, "number": number, "label": LABEL }))?;
        let repo = data["repository"].clone();
        let seen = read(&repo, here.clone()).ok_or("GitHub's answer does not read")?;
        Ok::<_, String>((seen, repo))
    };
    let (seen, repo) = look()?;
    let Some((head, on)) = &job.tag else { return Ok(seen) };
    // Pushed to, or merged, since the core last saw it: that first.
    if seen.stands != Stands::Open || *on && (seen.head != *head || !seen.mine) {
        return Ok(seen);
    }
    let pr = &repo["pullRequest"]["id"];
    let label = &repo["label"]["id"];
    let draft = |query| ask(gh, query, json!({ "input": { "pullRequestId": pr } })).map(|_| ());
    let tag = |query| ask(gh, query, json!({ "input": { "labelableId": pr, "labelIds": [label] } })).map(|_| ());
    match on {
        true if label.is_null() => return Err(format!("the repository has no {LABEL} label")),
        true => {
            if seen.draft {
                draft(READY)?;
            }
            if !seen.labelled {
                tag(ADD)?;
            }
        }
        // The label first: it is what has it merged.
        false => {
            if seen.labelled {
                tag(REMOVE)?;
            }
            if !seen.draft {
                draft(DRAFT)?;
            }
        }
    }
    Ok(look()?.0)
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
        checks: state(rollup),
        failed: Pr { status_check_rollup: Some(checks), ..Pr::default() }.failed(),
        base_red: state(&pr["baseRef"]["target"]["statusCheckRollup"]) == Checks::Failing,
        base: pr["baseRefName"].as_str()?.into(),
    })
}

impl Workspace {
    /// What was seen to the core, and each pull request at a gate asked for that is due.
    pub(crate) fn tick_lands(&mut self, window: &Window, cx: &mut Context<Self>) {
        let now = now_ms();
        for (watched, look) in self.lander.looks.try_iter().collect::<Vec<_>>() {
            let (file, packet) = (watched.file.clone(), watched.packet);
            if let Some((_, came)) = self.lander.last.get_mut(&(file.clone(), packet)) {
                *came = Some(now);
            }
            self.dispatch(Action::FactoryLooked { file, packet, look }, Origin::System, window, cx);
            cx.notify();
        }
        let lands = self.model.lands();
        self.lander.last.retain(|key, (_, came)| {
            came.is_none() || lands.iter().any(|one| one.file == key.0 && one.packet == key.1)
        });
        for watched in lands {
            let due = match self.lander.last.get(&(watched.file.clone(), watched.packet)) {
                None => true,
                Some((_, None)) => false,
                Some((was, Some(at))) => *was != watched || now.saturating_sub(*at) >= self.lander.every,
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

    fn job(tag: Option<bool>) -> Job {
        let watched = Watched {
            file: "/f/a.yml".into(),
            packet: 1,
            pr: "o/r#7".into(),
            repo: "/none".into(),
            dir: None,
            landing: true,
            tag: Tag::Asked,
        };
        Job { watched, tag: tag.map(|on| ("abc".into(), on)) }
    }

    fn answer(draft: bool, labelled: bool, state: &str) -> String {
        let labels = if labelled { json!([{ "id": "L" }]) } else { json!([{ "id": "other" }]) };
        let checks = json!([{ "name": "a", "status": "COMPLETED", "conclusion": "FAILURE" }, { "context": "b", "state": "SUCCESS" }]);
        let rollup = json!({ "state": state, "contexts": { "nodes": checks } });
        json!({ "data": { "repository": { "label": { "id": "L" }, "pullRequest": {
            "id": "P", "state": "OPEN", "isDraft": draft, "headRefOid": "abc", "mergeable": "MERGEABLE",
            "viewerDidAuthor": true, "baseRefName": "main", "labels": { "nodes": labels },
            "baseRef": { "target": { "statusCheckRollup": { "state": "FAILURE" } } },
            "commits": { "nodes": [{ "commit": { "statusCheckRollup": rollup } }] },
        } } } })
        .to_string()
    }

    const TAKEN: &str = r#"{"data":{"ok":{}}}"#;

    #[test]
    fn a_look_says_what_github_has() {
        let (look, asked) = asking("land-look", &[&answer(true, false, "FAILURE")], |gh| run(gh, &job(None)));
        let look = look.unwrap();
        assert_eq!((look.checks, look.failed, look.base_red), (Checks::Failing, vec!["a".to_string()], true));
        assert_eq!((look.draft, look.labelled, look.conflicts, look.mine), (true, false, Some(false), true));
        assert_eq!(asked[0]["variables"], json!({ "owner": "o", "name": "r", "number": 7, "label": LABEL }));
    }

    #[test]
    fn it_is_made_ready_then_labelled_and_back() {
        let (off, on) = (answer(true, false, "SUCCESS"), answer(false, true, "SUCCESS"));
        let named = |asked: &[Value]| -> Vec<bool> {
            asked[1..3].iter().map(|one| one["query"].as_str().unwrap().contains("abel")).collect()
        };
        let (look, asked) = asking("land-on", &[&off, TAKEN, TAKEN, &on], |gh| run(gh, &job(Some(true))));
        assert!(look.unwrap().labelled && named(&asked) == [false, true], "{asked:?}");
        let (look, asked) = asking("land-off", &[&on, TAKEN, TAKEN, &off], |gh| run(gh, &job(Some(false))));
        assert!(look.unwrap().draft && named(&asked) == [true, false], "{asked:?}");
    }

    #[test]
    fn nothing_is_labelled_that_is_not_as_it_was_reviewed() {
        let pushed = answer(true, false, "SUCCESS").replace("abc", "def");
        let theirs = answer(true, false, "SUCCESS").replace("\"viewerDidAuthor\":true", "\"viewerDidAuthor\":false");
        for (name, said) in [("land-pushed", pushed), ("land-theirs", theirs)] {
            let (look, asked) = asking(name, &[&said], |gh| run(gh, &job(Some(true))));
            assert!(look.is_ok() && asked.len() == 1, "{name}");
        }
        let none = answer(true, false, "SUCCESS").replace("\"label\":{\"id\":\"L\"}", "\"label\":null");
        let (look, asked) = asking("land-none", &[&none], |gh| run(gh, &job(Some(true))));
        assert!(look.unwrap_err().contains("no ready-to-land label") && asked.len() == 1);
    }
}
