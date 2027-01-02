//! Posts the user's review (`Effect::ReviewPost`) through their `gh`: a fixed argv, the request on
//! stdin. Made pending first, which its author alone sees, given each answer, then submitted: a
//! failure part way takes it back whole. What it may do is the core's (`model::pr_post`).

use std::path::Path;
use std::time::Duration;

use ottospace_core::model::diff_comments::MAX_COMMENT;
use ottospace_core::model::pr_post::{Fresh, Left, Outcome, Submission};
use ottospace_core::pr_threads::hunk_end;
use serde_json::{Value, json};

/// How long gh may take for one request.
const TIMEOUT: Duration = Duration::from_secs(20);
const MAX_ANSWER: u64 = 1 << 20;

/// The most comments one review takes here: what one look at it reads.
const MOST: usize = 100;

const LOOK: &str = "query($owner:String!,$name:String!,$number:Int!){repository(owner:$owner,name:$name){\
pullRequest(number:$number){id headRefOid reviews(first:1,states:PENDING){nodes{id body commit{oid} \
comments(first:100){totalCount nodes{path body}}}}}}}";
const STATE: &str = "query($id:ID!){node(id:$id){... on PullRequestReview{state pullRequest{headRefOid} \
comments(first:100){nodes{path body}}}}}";
const ADD: &str = "mutation($input:AddPullRequestReviewInput!){addPullRequestReview(input:$input){\
pullRequestReview{id comments(first:100){totalCount nodes{path body diffHunk}}}}}";
const REPLY: &str = "mutation($input:AddPullRequestReviewThreadReplyInput!){\
addPullRequestReviewThreadReply(input:$input){comment{id}}}";
const SUBMIT: &str = "mutation($input:SubmitPullRequestReviewInput!){submitPullRequestReview(input:$input){\
pullRequestReview{state}}}";
const DELETE: &str = "mutation($input:DeletePullRequestReviewInput!){deletePullRequestReview(input:$input){\
pullRequestReview{id}}}";

const NEW_COMMITS: &str = "it has new commits. Look at its diff again, then submit";

/// What a review of ours is on GitHub.
enum State {
    /// It was: deleted now.
    Pending,
    /// With what of it is there.
    Submitted(Submission),
    Gone,
}

/// Posts `submission`; `left` first, so nothing is posted twice.
pub fn post(gh: &Path, submission: &Submission, left: Option<&Left>) -> Outcome {
    let failed = |why: &str, left: Option<&str>| Outcome::Failed { why: why.into(), left: left.map(String::from) };
    if let Some(left) = left {
        match take_back(gh, &left.review, &left.submission) {
            Ok(State::Submitted(there)) => return Outcome::Posted(there),
            Ok(_) => {}
            Err(why) => return failed(&why, Some(&left.review)),
        }
    }
    if submission.count() > MOST {
        return failed("a review takes at most 100 comments", None);
    }
    let of = &submission.of;
    let Some((owner, name)) = of.slug.split_once('/') else { return failed("its repository has no name", None) };
    let look = || {
        let data = ask(gh, LOOK, json!({ "owner": owner, "name": name, "number": of.number }))?;
        Ok::<Value, String>(data["repository"]["pullRequest"].clone())
    };
    let looked = match look() {
        Ok(looked) => looked,
        Err(why) => return failed(&why, None),
    };
    if looked["headRefOid"] != of.head.as_str() {
        return failed(NEW_COMMITS, None);
    }
    let pending = &looked["reviews"]["nodes"];
    match pending.get(0) {
        None if pending.is_array() => {}
        // One of ours whose making was never heard of.
        Some(had) if !submission.fresh.is_empty() && ours(had, submission) => {
            let id = had["id"].as_str().unwrap_or_default();
            match take_back(gh, id, submission) {
                Ok(State::Submitted(there)) => return Outcome::Posted(there),
                Ok(_) => {}
                Err(why) => return failed(&why, Some(id)),
            }
        }
        // One of theirs, begun elsewhere: GitHub holds one at a time, and theirs is not ours to submit.
        _ => return failed("a review of yours is unfinished on GitHub. Submit or discard it there first", None),
    }
    let threads: Vec<Value> = submission.fresh.iter().map(thread).collect();
    let mut input = json!({ "pullRequestId": looked["id"], "commitOID": of.head });
    if !threads.is_empty() {
        input["threads"] = json!(threads);
    }
    // Taken back whole, unless it went through all the same.
    let back = |review: &str, why: &str| match take_back(gh, review, submission) {
        Ok(State::Submitted(there)) => Outcome::Posted(there),
        Ok(_) => failed(why, None),
        Err(_) => failed(why, Some(review)),
    };
    let made =
        ask(gh, ADD, json!({ "input": input })).map(|data| data["addPullRequestReview"]["pullRequestReview"].clone());
    let made = match made {
        Ok(made) if made["id"].is_string() => made,
        // Made all the same, its answer lost: there was none before.
        said => {
            let mut why = said.err().unwrap_or("GitHub made no review".into());
            if why == REFUSED && !threads.is_empty() {
                why += ": a comment may be on a line its diff does not have";
            }
            let had = look().ok().map(|looked| looked["reviews"]["nodes"][0].clone());
            return match had.filter(|had| ours(had, submission)).as_ref().and_then(|had| had["id"].as_str()) {
                Some(review) => back(review, &why),
                None => failed(&why, None),
            };
        }
    };
    let review = made["id"].as_str().unwrap_or_default();
    if made["comments"]["totalCount"].as_u64() != Some(threads.len() as u64) {
        return back(review, "GitHub did not take every comment's lines");
    }
    if !submission.fresh.iter().all(|c| on_its_line(c, &made["comments"]["nodes"])) {
        return back(
            review,
            "its lines on GitHub are not those here. Fetch its base branch, then look at its diff again",
        );
    }
    for reply in &submission.replies {
        let input = json!({
            "pullRequestReviewId": review, "pullRequestReviewThreadId": reply.thread, "body": reply.words
        });
        match ask(gh, REPLY, json!({ "input": input })) {
            Ok(data) if data["addPullRequestReviewThreadReply"]["comment"]["id"].is_string() => {}
            Ok(_) => return back(review, "GitHub did not take a reply"),
            Err(why) if why == NOT_FOUND => {
                return back(review, "a thread you replied to is gone. Open the diff, then submit again");
            }
            Err(why) => return back(review, &why),
        }
    }
    // Pushed to meanwhile: the lines may be others now.
    match ask(gh, STATE, json!({ "id": review })) {
        Ok(data) if data["node"]["pullRequest"]["headRefOid"] == of.head.as_str() => {}
        Ok(_) => return back(review, NEW_COMMITS),
        Err(why) => return back(review, &why),
    }
    match ask(gh, SUBMIT, json!({ "input": { "pullRequestReviewId": review, "event": "COMMENT" } })) {
        Ok(data) if data["submitPullRequestReview"]["pullRequestReview"]["state"] == "COMMENTED" => {
            Outcome::Posted(submission.clone())
        }
        Ok(_) => back(review, "GitHub did not submit it"),
        Err(why) => back(review, &why),
    }
}

/// `Effect::ThreadResolve`: thread `id` resolved, or reopened. Whether the user may turn it back, or
/// why it is not.
pub fn resolve(gh: &Path, id: &str, resolved: bool) -> Result<bool, String> {
    let (name, input) = match resolved {
        true => ("resolveReviewThread", "ResolveReviewThreadInput"),
        false => ("unresolveReviewThread", "UnresolveReviewThreadInput"),
    };
    let query = format!(
        "mutation($input:{input}!){{{name}(input:$input){{thread{{isResolved viewerCanResolve viewerCanUnresolve}}}}}}"
    );
    let data = ask(gh, &query, json!({ "input": { "threadId": id } }))?;
    let thread = &data[name]["thread"];
    if thread["isResolved"] != resolved {
        return Err("GitHub did not take it".into());
    }
    Ok(thread[if resolved { "viewerCanUnresolve" } else { "viewerCanResolve" }] == true)
}

/// A comment GitHub has of `path` with `words`.
fn is(node: &Value, path: &str, words: &str) -> bool {
    node["path"] == path && node["body"].as_str().is_some_and(|body| body.trim() == words.trim())
}

/// Pending review `had` is `submission`'s, just made: its new comments and nothing else.
fn ours(had: &Value, submission: &Submission) -> bool {
    let nodes = had["comments"]["nodes"].as_array().map_or(&[][..], Vec::as_slice);
    had["body"].as_str().is_none_or(str::is_empty)
        && had["commit"]["oid"] == submission.of.head.as_str()
        && had["comments"]["totalCount"].as_u64() == Some(submission.fresh.len() as u64)
        && submission.fresh.iter().all(|c| nodes.iter().any(|node| is(node, &c.path, &c.words)))
}

/// GitHub put `c` on the text it was written on: its hunk ends there. The numbers alone could be
/// another line's where the base here is not GitHub's.
fn on_its_line(c: &Fresh, nodes: &Value) -> bool {
    let mut ends = (nodes.as_array().into_iter().flatten())
        .filter(|node| is(node, &c.path, &c.words))
        .filter_map(|node| hunk_end(node["diffHunk"].as_str()?))
        .peekable();
    // As much of a row as a comment quotes.
    let same = |end: String| end.chars().take(MAX_COMMENT - 1).eq(c.text.chars());
    ends.peek().is_none() || ends.any(same)
}

/// A new comment as GitHub takes it: its last line, and its first where there are more.
fn thread(c: &Fresh) -> Value {
    let [first, last] = c.lines;
    let mut thread = json!({ "path": c.path, "body": c.words, "line": last.1, "side": last.0 });
    if first != last {
        (thread["startLine"], thread["startSide"]) = (json!(first.1), json!(first.0));
    }
    thread
}

/// Review `id`, `submission`'s, deleted if it is still pending. What it was.
fn take_back(gh: &Path, id: &str, submission: &Submission) -> Result<State, String> {
    let node = match ask(gh, STATE, json!({ "id": id })) {
        Ok(data) => data["node"].clone(),
        Err(why) if why == NOT_FOUND => return Ok(State::Gone),
        Err(why) => return Err(why),
    };
    let nodes = node["comments"]["nodes"].as_array().map_or(&[][..], Vec::as_slice);
    let has = |node: &Value| {
        let fresh = submission.fresh.iter().map(|c| (&c.path, &c.words));
        fresh.chain(submission.replies.iter().map(|r| (&r.path, &r.words))).any(|(path, words)| is(node, path, words))
    };
    match node["state"].as_str() {
        None => Ok(State::Gone),
        // The user wrote in it there: theirs to keep.
        Some("PENDING") if !nodes.iter().all(has) => {
            Err("its unfinished review on GitHub has more in it now. Submit or discard it there".into())
        }
        Some("PENDING") => {
            let data = ask(gh, DELETE, json!({ "input": { "pullRequestReviewId": id } }))?;
            let gone = data["deletePullRequestReview"]["pullRequestReview"]["id"].is_string();
            gone.then_some(State::Pending).ok_or("GitHub did not answer".into())
        }
        // Submitted by the user there, maybe before each reply was in it.
        Some(_) => {
            let there = |path: &str, words: &str| nodes.iter().any(|node| is(node, path, words));
            let mut had = submission.clone();
            had.fresh.retain(|c| there(&c.path, &c.words));
            had.replies.retain(|reply| there(&reply.path, &reply.words));
            Ok(State::Submitted(had))
        }
    }
}

const NOT_FOUND: &str = "GitHub does not find it";
const REFUSED: &str = "GitHub refused it";

/// gh's answer to `query`: its data, or why there is none. GitHub's own words are never said: they
/// may quote the user's.
pub(crate) fn ask(gh: &Path, query: &str, variables: Value) -> Result<Value, String> {
    let mut command = crate::prs::command(gh);
    command.args(["api", "graphql", "--hostname", "github.com", "--input", "-"]);
    let input = json!({ "query": query, "variables": variables }).to_string();
    let said = crate::child::run_with(command, input, TIMEOUT, MAX_ANSWER).map_err(|_| "gh did not answer")?;
    let mut answer: Value = serde_json::from_str(&said.out).unwrap_or_default();
    if let Some(error) = answer["errors"].get(0) {
        return Err(match error["type"].as_str() {
            Some("NOT_FOUND") => NOT_FOUND,
            Some("FORBIDDEN") => "GitHub does not let you do that",
            Some("RATE_LIMITED") => "GitHub asks to wait: too many requests",
            _ => REFUSED,
        }
        .into());
    }
    match answer["data"].take() {
        data @ Value::Object(_) if said.ok => Ok(data),
        _ => Err("GitHub did not answer".into()),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use ottospace_core::model::pr_comments::Of;
    use ottospace_core::model::pr_post::Reply;
    use ottospace_core::pr_threads::Side;

    struct Dir(std::path::PathBuf);
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const WORDS: &str = "why \"this\"?";

    fn review() -> Submission {
        let of = Of { root: "/r".into(), number: 7, slug: "o/r".into(), head: "abc".into() };
        let lines = [(Side::Left, 3), (Side::Right, 4)];
        let fresh = vec![Fresh { id: 1, path: "a.rs".into(), lines, text: "x".into(), words: WORDS.into() }];
        Submission::new(of, fresh, Vec::new())
    }

    /// Posts against a gh that answers each request with the next of `answers`: what came of it, and
    /// what was asked.
    fn posted(name: &str, left: bool, answers: &[&str]) -> (Outcome, Vec<Value>) {
        posting(name, &review(), left, answers)
    }

    fn posting(name: &str, review: &Submission, left: bool, answers: &[&str]) -> (Outcome, Vec<Value>) {
        let left = left.then(|| Left { review: "OLD".into(), submission: review.clone() });
        asking(name, answers, |gh| post(gh, review, left.as_ref()))
    }

    pub(crate) fn asking<T>(name: &str, answers: &[&str], run: impl FnOnce(&Path) -> T) -> (T, Vec<Value>) {
        let dir = Dir(std::env::temp_dir().join(format!("ottospace-review-post-{name}-{}", std::process::id())));
        std::fs::create_dir_all(&dir.0).unwrap();
        for (n, answer) in answers.iter().enumerate() {
            std::fs::write(dir.0.join(format!("{}", n + 1)), answer).unwrap();
        }
        let gh = dir.0.join("gh");
        let script = "#!/bin/sh\ncd \"$(dirname \"$0\")\"\ncat >> asked; echo >> asked\n\
                      a=$(cat \"$(wc -l < asked | tr -d ' ')\"); printf '%s\\n' \"$a\"\ncase \"$a\" in *errors*|'') exit 1;; esac\n";
        std::fs::write(&gh, script).unwrap();
        std::fs::set_permissions(&gh, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        let outcome = run(&gh);
        let asked = std::fs::read_to_string(dir.0.join("asked")).unwrap();
        (outcome, asked.lines().map(|line| serde_json::from_str(line).unwrap()).collect())
    }

    const LOOKED: &str =
        r#"{"data":{"repository":{"pullRequest":{"id":"P","headRefOid":"abc","reviews":{"nodes":[]}}}}}"#;
    const MADE: &str = r#"{"data":{"addPullRequestReview":{"pullRequestReview":{"id":"R","comments":{"totalCount":1,"nodes":[{"path":"a.rs","body":"why \"this\"?","diffHunk":"@@ -1 +1 @@\n-w\n+x"}]}}}}}"#;
    const DONE: &str = r#"{"data":{"submitPullRequestReview":{"pullRequestReview":{"state":"COMMENTED"}}}}"#;
    const PENDING: &str = r#"{"data":{"node":{"state":"PENDING","pullRequest":{"headRefOid":"abc"}}}}"#;
    const THERE: &str =
        r#"{"data":{"node":{"state":"COMMENTED","comments":{"nodes":[{"path":"a.rs","body":"why \"this\"?"}]}}}}"#;
    const GONE: &str = r#"{"data":{"node":null},"errors":[{"type":"NOT_FOUND","message":"no"}]}"#;
    const DELETED: &str = r#"{"data":{"deletePullRequestReview":{"pullRequestReview":{"id":"R"}}}}"#;

    #[test]
    fn a_review_is_made_pending_then_submitted() {
        let (outcome, asked) = posted("made", false, &[LOOKED, MADE, PENDING, DONE]);
        assert_eq!((outcome, asked.len()), (Outcome::Posted(review()), 4));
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
        let (outcome, asked) = posted("through", false, &[LOOKED, MADE, PENDING, "", THERE]);
        assert_eq!((outcome, asked.len()), (Outcome::Posted(review()), 5));
        // Still pending: deleted. Nor is that known: it is left to look at first next time.
        let (outcome, _) = posted("back", false, &[LOOKED, MADE, PENDING, "", PENDING, DELETED]);
        assert!(matches!(outcome, Outcome::Failed { left: None, .. }), "{outcome:?}");
        let (outcome, _) = posted("unknown", false, &[LOOKED, MADE, PENDING, "", ""]);
        assert!(matches!(&outcome, Outcome::Failed { left: Some(left), .. } if left == "R"), "{outcome:?}");
    }

    #[test]
    fn what_was_left_is_settled_before_another_is_posted() {
        let (outcome, asked) = posted("earlier", true, &[THERE]);
        assert_eq!((outcome, asked.len()), (Outcome::Posted(review()), 1));
        assert_eq!(
            posted("deleted", true, &[PENDING, DELETED, LOOKED, MADE, PENDING, DONE]).0,
            Outcome::Posted(review())
        );
        assert_eq!(posted("gone", true, &[GONE, LOOKED, MADE, PENDING, DONE]).0, Outcome::Posted(review()));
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
        failed("lines", &[LOOKED, &MADE.replace("Count\":1", "Count\":0"), PENDING, DELETED], "every comment's lines");
        // Never GitHub's own words.
        failed("refused", &[LOOKED, r#"{"errors":[{"type":"X","message":"No."}]}"#, LOOKED], "GitHub refused it");
        failed("elsewhere", &[LOOKED, &MADE.replace("+x", "+y"), PENDING, DELETED], "not those here");
        failed("pushed", &[LOOKED, MADE, &PENDING.replace("abc", "def"), PENDING, DELETED], "new commits");
    }

    #[test]
    fn a_review_made_with_its_answer_lost_is_taken_back() {
        let node = r#"[{"id":"R","body":"","commit":{"oid":"abc"},"comments":{"totalCount":1,"nodes":[{"path":"a.rs","body":"why \"this\"?"}]}}]"#;
        let had = LOOKED.replace("[]", node);
        let (outcome, asked) = posted("lost", false, &[LOOKED, "", &had, PENDING, DELETED]);
        assert!(matches!(outcome, Outcome::Failed { left: None, .. }), "{outcome:?}");
        assert!(asked[4].to_string().contains("deletePullRequestReview"));
        // Found only on the next try: ours, so it goes, and this one is posted.
        let (outcome, _) = posted("found", false, &[&had, PENDING, DELETED, MADE, PENDING, DONE]);
        assert_eq!(outcome, Outcome::Posted(review()));
        // Another's words: theirs, left alone.
        let (_, asked) = posted("other", false, &[&had.replace("why", "how")]);
        assert_eq!(asked.len(), 1);
    }

    #[test]
    fn a_thread_is_resolved_only_if_github_says_it_is() {
        let resolved = |name, to, answer: &str| asking(name, &[answer], |gh| resolve(gh, "T", to));
        let done = r#"{"data":{"resolveReviewThread":{"thread":{"isResolved":true,"viewerCanUnresolve":false,"viewerCanResolve":true}}}}"#;
        let (said, asked) = resolved("resolve", true, done);
        assert_eq!((said, &asked[0]["variables"]["input"]), (Ok(false), &json!({ "threadId": "T" })));
        assert!(resolved("unresolve", false, r#"{"data":{"unresolveReviewThread":{"thread":null}}}"#).0.is_err());
        let refused = |kind: &str| format!(r#"{{"errors":[{{"type":"{kind}","message":"No."}}]}}"#);
        assert_eq!(resolved("no", true, &refused("FORBIDDEN")).0, Err("GitHub does not let you do that".into()));
        assert_eq!(resolved("odd", true, &refused("UNPROCESSABLE")).0, Err(REFUSED.into()));
    }

    #[test]
    fn a_review_the_user_wrote_in_on_github_is_never_deleted() {
        let more = THERE.replace("COMMENTED", "PENDING").replace("why", "mine: why");
        let (outcome, asked) = posted("more", true, &[&more]);
        assert!(matches!(&outcome, Outcome::Failed { left: Some(left), .. } if left == "OLD"), "{outcome:?}");
        assert_eq!(asked.len(), 1);
    }

    #[test]
    fn a_reply_not_taken_is_never_said_to_be_there() {
        let of = review().of;
        let reply = Reply::new(of, "a.rs", "T", "because");
        let review = Submission { replies: vec![reply], ..review() };
        // An answer with no comment: taken back.
        let none = r#"{"data":{"addPullRequestReviewThreadReply":{"comment":null}}}"#;
        let (outcome, _) = posting("no-comment", &review, false, &[LOOKED, MADE, none, PENDING, DELETED]);
        assert!(matches!(outcome, Outcome::Failed { left: None, .. }), "{outcome:?}");
        // Submitted on GitHub before the reply was in it: that one stays the user's.
        let (outcome, _) = posting("part", &review, false, &[LOOKED, MADE, "", THERE]);
        assert_eq!(outcome, Outcome::Posted(Submission { replies: Vec::new(), ..review }));
    }
}
