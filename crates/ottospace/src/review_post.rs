//! Posts the user's review (`Effect::ReviewPost`) through their `gh`: a fixed argv, the request on
//! stdin. Made pending first, which its author alone sees, given each answer, then submitted: a
//! failure part way takes it back whole. What it may do is the core's (`model::pr_post`).

use std::path::Path;
use std::time::Duration;

use ottospace_core::model::pr_post::{Left, Outcome, Submission};
use serde_json::{Value, json};

/// How long gh may take for one request.
const TIMEOUT: Duration = Duration::from_secs(20);
const MAX_ANSWER: u64 = 1 << 20;

const LOOK: &str = "query($owner:String!,$name:String!,$number:Int!){repository(owner:$owner,name:$name){\
pullRequest(number:$number){id headRefOid reviews(first:1,states:PENDING){nodes{id}}}}}";
const STATE: &str = "query($id:ID!){node(id:$id){... on PullRequestReview{state}}}";
const ADD: &str = "mutation($input:AddPullRequestReviewInput!){addPullRequestReview(input:$input){\
pullRequestReview{id comments(first:1){totalCount}}}}";
const REPLY: &str = "mutation($input:AddPullRequestReviewThreadReplyInput!){\
addPullRequestReviewThreadReply(input:$input){comment{id}}}";
const SUBMIT: &str = "mutation($input:SubmitPullRequestReviewInput!){submitPullRequestReview(input:$input){\
pullRequestReview{state}}}";
const DELETE: &str = "mutation($input:DeletePullRequestReviewInput!){deletePullRequestReview(input:$input){\
pullRequestReview{id}}}";

/// What a review of ours is on GitHub.
enum State {
    Pending,
    Submitted,
    Gone,
}

/// Posts `submission`; `left` first, so nothing is posted twice.
pub fn post(gh: &Path, submission: &Submission, left: Option<&Left>) -> Outcome {
    let failed = |why: String, left: Option<&str>| Outcome::Failed { why, left: left.map(String::from) };
    if let Some(left) = left {
        match take_back(gh, &left.review) {
            Ok(State::Submitted) => return Outcome::Earlier,
            Ok(_) => {}
            Err(why) => return failed(why, Some(&left.review)),
        }
    }
    let of = &submission.of;
    let Some((owner, name)) = of.slug.split_once('/') else { return failed("its repository has no name".into(), None) };
    let look = match ask(gh, LOOK, json!({ "owner": owner, "name": name, "number": of.number })) {
        Ok(data) => data["repository"]["pullRequest"].clone(),
        Err(why) => return failed(why, None),
    };
    if look["headRefOid"] != of.head.as_str() {
        return failed("it has new commits. Look at its diff again, then submit".into(), None);
    }
    // One of theirs, begun elsewhere: GitHub holds one at a time, and theirs is not ours to submit.
    if look["reviews"]["nodes"].as_array().is_none_or(|had| !had.is_empty()) {
        return failed("a review of yours is unfinished on GitHub. Submit or discard it there first".into(), None);
    }
    let threads: Vec<Value> = submission.fresh.iter().map(thread).collect();
    let mut input = json!({ "pullRequestId": look["id"], "commitOID": of.head });
    if !threads.is_empty() {
        input["threads"] = json!(threads);
    }
    let made = match ask(gh, ADD, json!({ "input": input })) {
        Ok(data) => data["addPullRequestReview"]["pullRequestReview"].clone(),
        Err(why) => return failed(why, None),
    };
    let Some(review) = made["id"].as_str() else { return failed("GitHub made no review".into(), None) };
    // Taken back whole, unless it went through all the same.
    let back = |why: String| match take_back(gh, review) {
        Ok(State::Submitted) => Outcome::Posted,
        Ok(_) => failed(why, None),
        Err(_) => failed(why, Some(review)),
    };
    if made["comments"]["totalCount"].as_u64() != Some(threads.len() as u64) {
        return back("GitHub did not take every comment's lines".into());
    }
    for reply in &submission.replies {
        let input = json!({
            "pullRequestReviewId": review, "pullRequestReviewThreadId": reply.thread, "body": reply.words
        });
        if let Err(why) = ask(gh, REPLY, json!({ "input": input })) {
            return back(why);
        }
    }
    match ask(gh, SUBMIT, json!({ "input": { "pullRequestReviewId": review, "event": "COMMENT" } })) {
        Ok(_) => Outcome::Posted,
        Err(why) => back(why),
    }
}

/// A new comment as GitHub takes it: its last line, and its first where there are more.
fn thread(c: &ottospace_core::model::pr_post::Fresh) -> Value {
    let [first, last] = c.lines;
    let mut thread = json!({ "path": c.path, "body": c.words, "line": last.1, "side": last.0 });
    if first != last {
        (thread["startLine"], thread["startSide"]) = (json!(first.1), json!(first.0));
    }
    thread
}

/// Review `id` of ours deleted if it is still pending. What it was.
fn take_back(gh: &Path, id: &str) -> Result<State, String> {
    let state = ask(gh, STATE, json!({ "id": id }));
    let state = match &state {
        Ok(data) => data["node"]["state"].as_str(),
        Err(why) if why == NOT_FOUND => None,
        Err(why) => return Err(why.clone()),
    };
    match state {
        None => Ok(State::Gone),
        Some("PENDING") => ask(gh, DELETE, json!({ "input": { "pullRequestReviewId": id } })).map(|_| State::Pending),
        Some(_) => Ok(State::Submitted),
    }
}

const NOT_FOUND: &str = "GitHub does not find it";

/// gh's answer to `query`: its data, or why there is none.
fn ask(gh: &Path, query: &str, variables: Value) -> Result<Value, String> {
    let mut command = crate::prs::command(gh);
    command.args(["api", "graphql", "--hostname", "github.com", "--input", "-"]);
    let input = json!({ "query": query, "variables": variables }).to_string();
    let said = crate::child::run_with(command, input, TIMEOUT, MAX_ANSWER)?;
    let mut answer: Value = serde_json::from_str(&said.out).unwrap_or_default();
    if let Some(error) = answer["errors"].get(0) {
        if error["type"] == "NOT_FOUND" {
            return Err(NOT_FOUND.into());
        }
        let why = error["message"].as_str().unwrap_or("it refused").chars().take(200).collect::<String>();
        return Err(format!("GitHub says: {}", why.trim_end_matches('.')));
    }
    match answer["data"].take() {
        data @ Value::Object(_) if said.ok => Ok(data),
        _ => Err("GitHub did not answer".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ottospace_core::model::pr_comments::Of;
    use ottospace_core::model::pr_post::Fresh;
    use ottospace_core::pr_threads::Side;

    struct Dir(std::path::PathBuf);
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn review() -> Submission {
        let of = Of { root: "/r".into(), number: 7, slug: "o/r".into(), head: "abc".into() };
        let lines = [(Side::Left, 3), (Side::Right, 4)];
        let fresh = vec![Fresh { id: 1, path: "a.rs".into(), lines, words: "why \"this\"?".into() }];
        Submission { of, fresh, replies: Vec::new() }
    }

    /// Posts against a gh that answers each request with the next of `answers`: what came of it, and
    /// what was asked.
    fn posted(name: &str, left: bool, answers: &[&str]) -> (Outcome, Vec<Value>) {
        let dir = Dir(std::env::temp_dir().join(format!("ottospace-review-post-{name}-{}", std::process::id())));
        std::fs::create_dir_all(&dir.0).unwrap();
        for (n, answer) in answers.iter().enumerate() {
            std::fs::write(dir.0.join(format!("{}", n + 1)), answer).unwrap();
        }
        let gh = dir.0.join("gh");
        let script = "#!/bin/sh\ncd \"$(dirname \"$0\")\"\ncat >> asked; echo >> asked\n\
                      a=$(cat \"$(wc -l < asked | tr -d ' ')\"); echo \"$a\"\ncase \"$a\" in *errors*|'') exit 1;; esac\n";
        std::fs::write(&gh, script).unwrap();
        std::fs::set_permissions(&gh, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        let left = left.then(|| Left { review: "OLD".into(), submission: review() });
        let outcome = post(&gh, &review(), left.as_ref());
        let asked = std::fs::read_to_string(dir.0.join("asked")).unwrap();
        (outcome, asked.lines().map(|line| serde_json::from_str(line).unwrap()).collect())
    }

    const LOOKED: &str =
        r#"{"data":{"repository":{"pullRequest":{"id":"P","headRefOid":"abc","reviews":{"nodes":[]}}}}}"#;
    const MADE: &str =
        r#"{"data":{"addPullRequestReview":{"pullRequestReview":{"id":"R","comments":{"totalCount":1}}}}}"#;
    const DONE: &str = r#"{"data":{"submitPullRequestReview":{"pullRequestReview":{"state":"COMMENTED"}}}}"#;
    const PENDING: &str = r#"{"data":{"node":{"state":"PENDING"}}}"#;
    const THERE: &str = r#"{"data":{"node":{"state":"COMMENTED"}}}"#;
    const GONE: &str = r#"{"data":{"node":null},"errors":[{"type":"NOT_FOUND","message":"no"}]}"#;
    const DELETED: &str = r#"{"data":{"deletePullRequestReview":{"pullRequestReview":{"id":"R"}}}}"#;

    #[test]
    fn a_review_is_made_pending_then_submitted() {
        let (outcome, asked) = posted("made", false, &[LOOKED, MADE, DONE]);
        assert_eq!((outcome, asked.len()), (Outcome::Posted, 3));
        let input = &asked[1]["variables"]["input"];
        let thread = json!({ "path": "a.rs", "body": "why \"this\"?", "line": 4, "side": "RIGHT",
            "startLine": 3, "startSide": "LEFT" });
        assert_eq!(
            (&input["threads"], &input["commitOID"], input.get("event")),
            (&json!([thread]), &json!("abc"), None)
        );
    }

    #[test]
    fn a_submit_with_no_answer_is_looked_at_never_sent_again() {
        // It went through all the same.
        let (outcome, asked) = posted("through", false, &[LOOKED, MADE, "", THERE]);
        assert_eq!((outcome, asked.len()), (Outcome::Posted, 4));
        // Still pending: deleted. Nor is that known: it is left to look at first next time.
        let (outcome, _) = posted("back", false, &[LOOKED, MADE, "", PENDING, DELETED]);
        assert!(matches!(outcome, Outcome::Failed { left: None, .. }), "{outcome:?}");
        let (outcome, _) = posted("unknown", false, &[LOOKED, MADE, "", ""]);
        assert!(matches!(&outcome, Outcome::Failed { left: Some(left), .. } if left == "R"), "{outcome:?}");
    }

    #[test]
    fn what_was_left_is_settled_before_another_is_posted() {
        let (outcome, asked) = posted("earlier", true, &[THERE]);
        assert_eq!((outcome, asked.len()), (Outcome::Earlier, 1));
        assert_eq!(posted("deleted", true, &[PENDING, DELETED, LOOKED, MADE, DONE]).0, Outcome::Posted);
        assert_eq!(posted("gone", true, &[GONE, LOOKED, MADE, DONE]).0, Outcome::Posted);
        let (outcome, asked) = posted("silent", true, &[""]);
        assert!(matches!(&outcome, Outcome::Failed { left: Some(left), .. } if left == "OLD"), "{outcome:?}");
        assert_eq!(asked.len(), 1);
    }

    #[test]
    fn new_commits_an_unfinished_review_or_lines_not_taken_post_nothing() {
        let failed = |name, answers: &[&str], says: &str| {
            let (outcome, asked) = posted(name, false, answers);
            assert!(matches!(&outcome, Outcome::Failed { why, left: None } if why.contains(says)), "{outcome:?}");
            assert!(asked.iter().all(|asked| !asked.to_string().contains("submitPullRequestReview")));
        };
        failed("head", &[&LOOKED.replace("abc", "def")], "new commits");
        failed("theirs", &[&LOOKED.replace("[]", r#"[{"id":"T"}]"#)], "unfinished on GitHub");
        failed("lines", &[LOOKED, &MADE.replace(":1}", ":0}"), PENDING, DELETED], "every comment's lines");
        failed("refused", &[LOOKED, r#"{"errors":[{"type":"X","message":"No."}]}"#], "GitHub says: No");
    }
}
