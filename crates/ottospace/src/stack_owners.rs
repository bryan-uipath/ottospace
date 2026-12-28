//! Which pull request each changed line of a whole stack's diff comes from: the file's change in each of them, by
//! git, local objects only, read into `layers::owners`. Design: `docs/ai/review/stacks.md`.

use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

use ottospace_core::layers::{Layer, owners};
use ottospace_core::review::{Base, Patch, commit_id, parse_all};

const TIME: Duration = Duration::from_secs(5);
const MOST: u64 = 16 * 1024 * 1024;

/// A step from the stack's base to its top: whose it is, and the commits it goes between.
type Step = (Option<u32>, [String; 2]);

fn git(top: &Path, args: &[&str], input: Option<String>) -> Option<String> {
    let mut git = crate::stack_fetch::read(top);
    git.args(["-c", "core.quotePath=false"]).args(args);
    let said = match input {
        Some(input) => crate::child::run_with(git, input, TIME, MOST),
        None => crate::child::run(git, TIME, MOST),
    };
    said.ok().filter(|said| said.ok && (said.out.len() as u64) < MOST).map(|said| said.out)
}

/// The steps from the merge base of `base` and `head` to `head`, through `layers`. One pull request's is from where
/// it left the one under it, as GitHub's. Another step, no one's, joins two that do not meet: commits not pushed at
/// the top, or a stack out of step.
fn steps(top: &Path, base: &str, head: &str, layers: &[(u32, String)]) -> Option<Vec<Step>> {
    let meet = |a: &str, b: &str| {
        let said = git(top, &["merge-base", "--end-of-options", a, b], None)?;
        said.lines().next().filter(|id| commit_id(id)).map(str::to_string)
    };
    // From the top down: where each left the one under it, as that one is there.
    let mut points: Vec<(u32, [String; 2])> = Vec::new();
    let mut end = layers.last()?.1.clone();
    for (at, (number, _)) in layers.iter().enumerate().rev() {
        let under = at.checked_sub(1).map_or(base, |at| layers[at].1.as_str());
        let from = meet(under, &end)?;
        points.push((*number, [from.clone(), std::mem::replace(&mut end, from)]));
    }
    let ends = |from: String, to: String| (None, [from, to]);
    let low = ends(meet(base, head)?, end);
    let high = ends(layers.last()?.1.clone(), head.to_string());
    let theirs = points.into_iter().rev().map(|(number, ends)| (Some(number), ends));
    Some([low].into_iter().chain(theirs).chain([high]).filter(|(_, [a, b])| a != b).collect())
}

/// The last stack's steps, kept: every file of it asks for them. By the checkout, the base's commit, the top and the
/// stack's own commits, which never change.
type Kept = Option<((String, String, String, Vec<(u32, String)>), Vec<Step>)>;
static KEPT: Mutex<Kept> = Mutex::new(None);

fn steps_kept(top: &str, base: &str, head: &str, layers: &[(u32, String)]) -> Option<Vec<Step>> {
    let base =
        git(Path::new(top), &["rev-parse", "--verify", "--end-of-options", &format!("{base}^{{commit}}")], None)?;
    let of = (top.to_string(), base.trim().to_string(), head.to_string(), layers.to_vec());
    let kept = || KEPT.lock().unwrap_or_else(|held| held.into_inner());
    if let Some((_, steps)) = kept().as_ref().filter(|(had, _)| *had == of) {
        return Some(steps.clone());
    }
    let steps = steps(Path::new(top), &of.1, head, layers)?;
    *kept() = Some((of, steps.clone()));
    Some(steps)
}

/// `git diff-tree` of every step with `args`: what it said of each.
fn each(top: &Path, steps: &[Step], args: &[&str], paths: &[String]) -> Option<Vec<String>> {
    // A commit, then what it is read from in place of its parent; `--always`: named also where nothing changed.
    let input: String = steps.iter().map(|(_, [from, to])| format!("{to} {from}\n")).collect();
    let mut all = vec!["--literal-pathspecs", "diff-tree", "--stdin", "--always", "-r", "-M", "--no-color"];
    all.extend(["--no-ext-diff", "--no-textconv", "--src-prefix=a/", "--dst-prefix=b/"]);
    all.extend(args);
    all.push("--");
    all.extend(paths.iter().map(String::as_str));
    let said = git(top, &all, Some(input))?;
    // Each commit is said before its own.
    let mut parts = vec![String::new(); steps.len()];
    let mut at = None;
    for line in said.split_inclusive('\n') {
        let next = at.map_or(0, |at| at + 1);
        if steps.get(next).is_some_and(|(_, [_, to])| line.trim_end_matches('\n') == to) {
            at = Some(next);
        } else if let Some(at) = at {
            parts[at].push_str(line);
        }
    }
    (at == steps.len().checked_sub(1)).then_some(parts)
}

/// Each row of `patch`'s pull request, and the file's change in each step: the diff of the file at `rel` in checkout `top` from `base` to `head`. None: git
/// could not say.
pub(crate) fn of(
    top: &str,
    base: &Base,
    head: &str,
    rel: &str,
    patch: &Patch,
) -> Option<(Vec<Option<u32>>, Vec<Layer>)> {
    // One not here (`Model::layers_here`).
    if !base.layers.iter().all(|(_, oid)| commit_id(oid)) {
        return None;
    }
    let steps = steps_kept(top, &base.base, head, &base.layers)?;
    let top = Path::new(top);
    // As `git diff` reads the whole: `diff-tree` does not ask the user's setting.
    let how = git(top, &["config", "--get", "--default", "default", "diff.algorithm"], None)?;
    let how = format!("--diff-algorithm={}", how.trim());
    let lines = ["-p", "-U0", how.as_str()];
    let mut said = each(top, &steps, &lines, &[rel.to_string()])?;
    // Its name in each step, renamed on the way or not: from the top down, a removed file's from the base up.
    let mut names: Vec<String> = vec![rel.to_string(); steps.len()];
    let mark = if patch.gone { "\ndeleted file mode " } else { "\nnew file mode " };
    if said.iter().any(|said| said.contains(mark)) {
        let renames = each(top, &steps, &["--diff-filter=R", "--name-status"], &[])?;
        let renamed = |at: usize, name: &str| {
            let two = |line: &str| {
                let (from, to) = line.strip_prefix('R')?.split_once('\t')?.1.split_once('\t')?;
                Some((from.to_string(), to.to_string()))
            };
            renames[at].lines().filter_map(two).find(|(from, to)| if patch.gone { from == name } else { to == name })
        };
        let (mut name, mut paths) = (rel.to_string(), vec![rel.to_string()]);
        for step in 0..steps.len() {
            let at = if patch.gone { step } else { steps.len() - 1 - step };
            let two = renamed(at, &name);
            // A step's file is by its new name.
            names[at] = two.as_ref().map_or(name.clone(), |(_, to)| to.clone());
            name = two.map_or(name, |(from, to)| if patch.gone { to } else { from });
            paths.push(name.clone());
        }
        if paths.iter().any(|path| path != rel) {
            said = each(top, &steps, &lines, &paths)?;
        }
    }
    let mut layers = Vec::new();
    for (at, (number, [_, to])) in steps.iter().enumerate() {
        // As bytes in one of them: no line can be carried through.
        if said[at].contains("\nBinary files ") {
            return None;
        }
        let file = parse_all(&format!("\n{}", said[at])).into_iter().rfind(|(path, _)| *path == names[at]);
        let patch = file.map(|(_, patch)| patch).unwrap_or_default();
        if patch.cut {
            return None;
        }
        // Less than its pull request's: another left it before its last commit.
        let whole = base.layers.iter().any(|(of, oid)| Some(*of) == *number && oid == to);
        let head = whole.then(|| to.clone());
        layers.push(Layer { number: *number, patch, path: names[at].clone(), head });
    }
    Some((owners(&patch.rows, &layers), layers))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stack of three, a file renamed in it, with a commit not pushed; then out of step.
    #[test]
    fn each_line_is_its_pull_requests_across_a_rename_and_out_of_step() {
        let dir = crate::scratch::Scratch::dir(&format!("ottospace-stack-owners-{}", std::process::id()));
        std::fs::create_dir_all(&*dir).unwrap();
        let run = |args: &[&str]| {
            let mut git = crate::child::git(&dir);
            git.args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false"]).args(args);
            let said = crate::child::run(git, TIME, MOST).unwrap();
            assert!(said.ok, "git {args:?}: {}", said.err);
            said.out.trim().to_string()
        };
        let lines = |edits: &[(usize, &str)]| {
            let mut all: Vec<String> = (1..=20).map(|n| format!("made-up {n}")).collect();
            edits.iter().for_each(|(at, to)| all[*at] = to.to_string());
            all.join("\n") + "\n"
        };
        let commit = |file: &str, text: String| {
            std::fs::write(dir.join(file), text).unwrap();
            run(&["add", "-A"]);
            run(&["commit", "-q", "-m", file]);
            run(&["rev-parse", "HEAD"])
        };
        run(&["init", "-q", "-b", "main"]);
        commit("old.rs", lines(&[]));
        run(&["checkout", "-q", "-b", "one"]);
        let one = commit("old.rs", lines(&[(1, "one"), (9, "one")]));
        run(&["checkout", "-q", "-b", "two"]);
        run(&["mv", "old.rs", "new.rs"]);
        let two = commit("new.rs", lines(&[(1, "one"), (9, "two")]));
        run(&["checkout", "-q", "-b", "three"]);
        let three = commit("new.rs", lines(&[(1, "one"), (9, "two"), (15, "three")]));
        let mine = commit("new.rs", lines(&[(1, "one"), (9, "two"), (15, "three"), (18, "mine")]));
        let top = dir.to_str().unwrap();
        // Each changed line, where its pull request has it: the same text, in that one's file.
        let here = |patch: &Patch, owners: &[Option<u32>], layers: &[Layer]| {
            for (at, owner) in owners.iter().enumerate() {
                let places = ottospace_core::layers::places(&patch.rows, [at as u32; 2], layers);
                let whole = layers.iter().any(|layer| layer.number == *owner && layer.head.is_some());
                let Some(number) = owner.filter(|_| whole) else { continue };
                let on = &places[0];
                assert_eq!(on.number, number);
                if on.lines[1].0 == ottospace_core::pr_threads::Side::Right {
                    let file = run(&["show", &format!("{}:{}", ["one", "two", "three"][number as usize - 1], on.path)]);
                    assert_eq!(file.lines().nth(on.lines[1].1 as usize - 1), Some(on.text.as_str()));
                }
            }
        };
        let said = |layers: Vec<(u32, String)>, head: &str, rel: &str| {
            let whole = run(&["diff", "-M", "main", head, "--", "old.rs", "new.rs"]);
            let patch = ottospace_core::review::parse(&whole);
            let base = Base { root: top.into(), base: "main".into(), layers, ..Default::default() };
            let (owners, layers) = of(top, &base, head, rel, &patch).unwrap_or_default();
            here(&patch, &owners, &layers);
            let mut said = Vec::new();
            for (row, owner) in patch.rows.iter().zip(owners) {
                if let ottospace_core::review::Row::Line { text, .. } = row
                    && row.changed()
                {
                    said.push((text.clone(), owner));
                }
            }
            said
        };
        let all = |last| {
            let of = |text: &str, owner| (text.to_string(), owner);
            [
                of("made-up 2", Some(1)),
                of("one", Some(1)),
                of("made-up 10", Some(1)),
                of("two", Some(2)),
                of("made-up 16", Some(3)),
                of("three", Some(3)),
                of("made-up 19", last),
                of("mine", last),
            ]
        };
        let stack = |one: &str| vec![(1, one.to_string()), (2, two.clone()), (3, three.clone())];
        assert_eq!(said(stack(&one), &mine, "new.rs"), all(None));
        // #1 moved on without the others: theirs are still theirs.
        run(&["checkout", "-q", "one"]);
        let moved = commit("old.rs", lines(&[(1, "one again"), (9, "one")]));
        assert_eq!(said(stack(&moved), &mine, "new.rs"), all(None));
        // Renamed by #2, removed by #4: each line is who last had it go, never the rename's.
        run(&["checkout", "-q", "three"]);
        run(&["rm", "-q", "new.rs"]);
        run(&["commit", "-qm", "four"]);
        let four = run(&["rev-parse", "HEAD"]);
        let gone = [stack(&one), vec![(4, four.clone())]].concat();
        let owners: Vec<_> = said(gone, &four, "old.rs").into_iter().map(|(_, owner)| owner).collect();
        assert_eq!((owners.len(), owners[0], owners[1], owners[9]), (20, Some(4), Some(1), Some(1)));
        assert_eq!(said(vec![(1, one), (2, "0".repeat(40))], &two, "new.rs"), [], "not here");
    }
}
