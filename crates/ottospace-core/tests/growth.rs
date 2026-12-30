//! How the cost of one key grows with what the user has. Each list alone made `TIMES` as long: a key may
//! cost as many times more, never its square (270 workspaces once made each key 8 ms). A ratio, not a time,
//! so a slow machine passes. A binary of its own: no other test runs beside it.
//!
//! `cargo test -p ottospace-core --test growth -- --nocapture` prints the table.

use std::time::{Duration, Instant};

use ottospace_core::compose::{Names, SkillName};
use ottospace_core::edit::Edit;
use ottospace_core::repos::{Repo, RepoDirs, Worktree};
use ottospace_core::skills::Group;
use ottospace_core::tasks::State;
use ottospace_core::{Action, Model, Origin};

/// How much longer each list is made, and how many times more a key may then cost: between the
/// list's growth (4) and its square (16).
const TIMES: usize = 4;
const LIMIT: f64 = 8.;

#[derive(Clone, Copy)]
struct Size {
    workspaces: usize,
    done: usize,
    worktrees: usize,
    skills: usize,
    tabs: usize,
}

type List = fn(&mut Size, usize);

const FEW: Size = Size { workspaces: 4, done: 4, worktrees: 4, skills: 4, tabs: 4 };

fn user(m: &mut Model, action: Action) {
    m.update(action.sent_by(Origin::User));
}

/// What the shell read.
fn system(m: &mut Model, action: Action) {
    m.update(action.sent_by(Origin::System));
}

fn model(size: Size) -> Model {
    let mut m = Model::default();
    system(&mut m, Action::SetRepoDirs { dirs: RepoDirs { worktrees: Some("/trees".into()), ..Default::default() } });
    let tree = |n| Worktree {
        name: format!("tree-{n}"),
        path: format!("/trees/tree-{n}"),
        branch: Some(format!("branch-{n}")),
        locked: false,
    };
    let worktrees = (0..size.worktrees).map(tree).collect();
    let app = Repo { name: "app".into(), path: "/code/app".into(), branch: Some("main".into()), worktrees };
    system(&mut m, Action::SetRepos { repos: vec![app] });
    for n in 0..size.done {
        m.tasks.add(format!("done {n}"), 3, State::Done);
    }
    for _ in 0..size.tabs {
        user(&mut m, Action::NewEmptyTab);
    }
    for n in 0..size.workspaces {
        let id = m.tasks.add(format!("task {n}"), 3, State::NeedsYou);
        user(&mut m, Action::TaskTalk { id });
    }
    let skills = (0..size.skills).map(|n| SkillName { name: format!("skill-{n}"), runner: Group::Claude }).collect();
    let names = Some(Names { agents: vec![], skills });
    system(&mut m, Action::SetKnown { line: String::new(), typing: None, names, paths: vec![], entries: vec![] });
    user(&mut m, Action::OpenCompose { text: ">app typing is slow".into() });
    assert!(
        m.compose_worktree().is_some() && m.tab_panes().iter().flatten().count() >= size.tabs,
        "nothing to measure"
    );
    m
}

/// The new-task box as its page asks for it (`box_foot`, the shell's), each draw.
fn draw(m: &Model) {
    let read = m.box_read();
    std::hint::black_box((read.compose_shown(), read.compose_choices(), read.compose_tip(), read.compose_call()));
    std::hint::black_box((m.compose_spans(), m.compose_attached(), m.compose_asks(), m.compose_space()));
}

/// The least of several runs: what else the machine does only adds.
fn least(mut run: impl FnMut()) -> Duration {
    let time = |_| {
        let start = Instant::now();
        run();
        start.elapsed()
    };
    (0..15).map(time).min().unwrap_or_default()
}

/// One key typed in the box, one draw of it, and one with the menu of a `$skill` open.
fn costs(size: Size) -> [Duration; 3] {
    let mut m = model(size);
    let key = least(|| {
        user(&mut m, Action::FieldEdit { edit: Edit::Insert("a".into()) });
    });
    let plain = least(|| draw(&m));
    user(&mut m, Action::FieldEdit { edit: Edit::Insert(" $s".into()) });
    assert!(m.dropdown().is_some(), "no menu");
    [key, plain, least(|| draw(&m))]
}

#[test]
fn a_keys_cost_grows_no_faster_than_what_the_user_has() {
    let lists: [(&str, usize, List); 6] = [
        ("workspaces", 100, |s, n| s.workspaces = n),
        ("done tasks", 2000, |s, n| s.done = n),
        // A task looked up by walking them all, once a workspace: neither alone shows it.
        ("workspaces, 40 done tasks each", 50, |s, n| (s.workspaces, s.done) = (n, 40 * n)),
        ("worktrees", 100, |s, n| s.worktrees = n),
        ("skills", 500, |s, n| s.skills = n),
        ("tabs", 100, |s, n| s.tabs = n),
    ];
    let mut over = Vec::new();
    for (list, n, of) in lists {
        let sized = |n| {
            let mut size = FEW;
            of(&mut size, n);
            size
        };
        // Over the limit, measured again: a busy moment passes, a square stays.
        let mut slow = Vec::new();
        for _ in 0..3 {
            slow.clear();
            let (was, now) = (costs(sized(n)), costs(sized(n * TIMES)));
            for (what, (was, now)) in ["key", "draw", "draw with a menu"].into_iter().zip(was.into_iter().zip(now)) {
                let ratio = now.as_secs_f64() / was.as_secs_f64();
                let line = format!("{list}, {n} to {}: a {what} {was:.2?} to {now:.2?}, {ratio:.1} times", n * TIMES);
                println!("{line}");
                if ratio > LIMIT {
                    slow.push(line);
                }
            }
            if slow.is_empty() {
                break;
            }
        }
        over.extend(slow);
    }
    assert!(over.is_empty(), "a key's cost grows faster than what the user has:\n{}", over.join("\n"));
}
