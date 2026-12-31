//! Tasks' verification evidence (`task_evidence`): kept per task, saved when it changes. The
//! record and its rules: `crate::evidence`.

use super::{Action, Effect, Model};
use crate::evidence::refusal;

/// Past any task's real count: a kept number this high was changed on disk, and the next would overflow.
const MAX_N: u32 = 1 << 24;

impl Model {
    pub(super) fn evidence_act(&mut self, action: Action, effects: &mut Vec<Effect>) {
        let (task, gone) = match action {
            Action::EvidenceAdd { mut proof } => {
                let task = proof.task;
                let Some(created) = self.tasks.get(task).map(|t| t.created) else { return };
                if refusal(proof.kind, &proof.name, &proof.summary, proof.subject.as_deref(), proof.role).is_some() {
                    return;
                }
                proof.created = created;
                let gone = self.evidence.add(*proof);
                self.evidence_check(task, effects);
                (task, gone)
            }
            Action::RestoreEvidence { kept } => {
                // A record of a task not there (or another of its id: another tasks folder's), one
                // that breaks the rules or numbered past any real count (changed on disk), is left out.
                let ok = |p: &crate::evidence::Proof| {
                    self.tasks.get(p.task).is_some_and(|t| t.created == p.created)
                        && refusal(p.kind, &p.name, &p.summary, p.subject.as_deref(), p.role).is_none()
                        && p.n < MAX_N
                };
                let kept: Vec<_> = kept.into_iter().filter(ok).collect();
                // Checked at the next tick (`evidence_tick`): what start does with effects is not this.
                self.evidence = crate::evidence::Evidence { list: kept, ..Default::default() };
                return;
            }
            // A task's own, of a task with evidence: the rest is nothing to keep.
            Action::EvidenceChecked { task, check, tree, gone } => {
                let latest = self.evidence.asked.iter().any(|at| *at == (task, check));
                if latest && self.evidence.of(task).next().is_some() {
                    self.evidence.checked.retain(|(t, _)| *t != task);
                    self.evidence.checked.push((task, crate::evidence::Checked { tree, gone }));
                }
                return;
            }
            // A kept piece of the task, any place on its shelf: the row said it was attached.
            Action::EvidenceOpen { task, n } => {
                // Its copy gone, a viewer would open on nothing.
                let gone = self
                    .evidence
                    .statuses(task)
                    .is_some_and(|all| all.iter().any(|(p, s)| p.n == n && *s == crate::evidence::Status::Missing));
                if !gone && self.evidence.of(task).any(|p| p.n == n) {
                    effects.push(Effect::OpenEvidence { task, n });
                }
                return;
            }
            _ => return,
        };
        effects.push(Effect::SaveEvidence { task, kept: self.evidence.of(task).cloned().collect(), gone });
    }

    /// Task `task`'s question, with the pieces of evidence it turns on (`task_decision`'s `proof`):
    /// at most `MAX_ON_CARD`, each a piece it kept, its copy there. An error names the number.
    pub fn proof_question(
        &self,
        task: crate::tasks::TaskId,
        mut question: crate::ask::TaskQuestion,
        proof: Vec<u32>,
    ) -> Result<crate::ask::TaskQuestion, String> {
        use crate::evidence::{MAX_ON_CARD, Status};
        if let Some((_, n)) = proof.iter().enumerate().find(|(i, n)| proof[..*i].contains(n)) {
            return Err(format!("proof: piece {n} named twice"));
        }
        if proof.len() > MAX_ON_CARD {
            return Err(format!("proof: {} named, at most {MAX_ON_CARD}", proof.len()));
        }
        let gone = |n: u32| {
            let statuses = self.evidence.statuses(task);
            statuses.is_some_and(|all| all.iter().any(|(p, s)| p.n == n && *s == Status::Missing))
        };
        if let Some(n) = proof.iter().find(|&&n| gone(n) || !self.evidence.of(task).any(|p| p.n == n)) {
            return Err(format!("proof: task {task} keeps no piece {n} (task_evidence lists them)"));
        }
        question.proof = proof;
        Ok(question)
    }

    /// Asks the shell to look at task `task`'s evidence again; only this check's answer is taken.
    pub(super) fn evidence_check(&mut self, task: crate::tasks::TaskId, effects: &mut Vec<Effect>) {
        self.evidence.checks += 1;
        let check = self.evidence.checks;
        self.evidence.asked.retain(|(t, _)| *t != task);
        self.evidence.asked.push((task, check));
        effects.push(Effect::CheckEvidence { task, check });
    }

    /// Each task with evidence never checked (restored at start): checked once.
    pub(super) fn evidence_tick(&mut self, effects: &mut Vec<Effect>) {
        let asked = |t: &crate::tasks::TaskId| self.evidence.asked.iter().any(|(a, _)| a == t);
        let mut tasks: Vec<_> = self.evidence.list.iter().map(|p| p.task).filter(|t| !asked(t)).collect();
        tasks.sort_unstable();
        tasks.dedup();
        for task in tasks {
            self.evidence_check(task, effects);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::evidence::{Kind, Proof};
    use crate::model::{Action, Effect, Model, Origin};
    use crate::tasks::TaskId;

    fn task(m: &mut Model) -> TaskId {
        m.update(Action::TaskAdd {
            title: "flicker".into(),
            priority: 2,
            state: crate::tasks::State::Captured,
            tab: None,
            assign: crate::tasks::Assign::default(),
        });
        m.tasks.list.last().map_or(0, |t| t.id)
    }

    fn proof(task: TaskId, summary: &str) -> Box<Proof> {
        Box::new(Proof {
            task,
            n: 0,
            kind: Kind::Screenshot,
            summary: summary.into(),
            name: "after.png".into(),
            file: "1-after.png".into(),
            commit: Some("abc".into()),
            dirty: false,
            tree: Some("def".into()),
            at: 5,
            created: None,
            subject: None,
            role: None,
            verdict: None,
            text: None,
        })
    }

    #[test]
    fn an_agent_attaches_evidence_and_it_is_saved() {
        let mut m = Model::default();
        let id = task(&mut m);
        let effects = m.update(Action::EvidenceAdd { proof: proof(id, "after: no flicker") }.sent_by(Origin::Socket));
        let kept = m.evidence.list.clone();
        assert_eq!((kept.len(), kept[0].n), (1, 1));
        assert_eq!(kept[0].created, m.tasks.get(id).and_then(|t| t.created), "its task's, set by the core");
        assert_eq!(
            effects,
            [Effect::CheckEvidence { task: id, check: 1 }, Effect::SaveEvidence { task: id, kept, gone: Vec::new() }]
        );
    }

    #[test]
    fn evidence_for_no_task_or_against_the_rules_is_refused() {
        let mut m = Model::default();
        let id = task(&mut m);
        assert!(m.update(Action::EvidenceAdd { proof: proof(id + 1, "x") }.sent_by(Origin::Socket)).is_empty());
        assert!(m.update(Action::EvidenceAdd { proof: proof(id, "a\nb") }.sent_by(Origin::Socket)).is_empty());
        assert!(m.evidence.list.is_empty());
    }

    #[test]
    fn kept_evidence_of_a_task_not_there_is_left_out() {
        let mut m = Model::default();
        let id = task(&mut m);
        let created = m.tasks.get(id).and_then(|t| t.created);
        let mut theirs = *proof(id + 1, "x");
        theirs.n = 1;
        let mut ours = *proof(id, "after");
        (ours.n, ours.created) = (1, created);
        // Another tasks folder's task of this id, and a number changed on disk.
        let other = Proof { created: created.map(|at| at + 1).or(Some(1)), ..ours.clone() };
        let huge = Proof { n: u32::MAX, ..ours.clone() };
        let kept = vec![theirs, ours.clone(), other, huge];
        assert!(m.update(Action::RestoreEvidence { kept: kept.clone() }.sent_by(Origin::Socket)).is_empty());
        assert!(m.evidence.list.is_empty(), "a client's is refused");
        m.update(Action::RestoreEvidence { kept }.sent_by(Origin::System));
        assert_eq!(m.evidence.list, [ours]);
        // Checked at the next tick: start does nothing with a restore's effects.
        let effects = m.update(Action::Tick { now: 9 }.sent_by(Origin::System));
        assert!(effects.contains(&Effect::CheckEvidence { task: id, check: 1 }), "{effects:?}");
    }

    #[test]
    fn the_brief_shows_the_shelf_once_checked_and_the_users_click_opens_a_piece_on_it() {
        use crate::evidence::{Role, Verdict};
        use crate::summary::Act;
        let mut m = Model::default();
        let id = task(&mut m);
        let add =
            |m: &mut Model, p: Proof| m.update(Action::EvidenceAdd { proof: Box::new(p) }.sent_by(Origin::Socket));
        let shot = |role, tree: &str| Proof {
            subject: Some("chart".into()),
            role: Some(role),
            tree: Some(tree.into()),
            ..*proof(id, "the chart")
        };
        // The before is of the code before the edit; the after, and a failing run, of the code now.
        add(&mut m, shot(Role::Before, "old"));
        add(&mut m, shot(Role::After, "def"));
        let tests = Proof {
            kind: Kind::Tests,
            name: "t.log".into(),
            verdict: Some(Verdict { passed: 809, failed: 3 }),
            ..*proof(id, "cargo test")
        };
        add(&mut m, tests);
        let snippet = Proof {
            kind: Kind::Snippet,
            name: "snippet.txt".into(),
            text: Some("a\nb".into()),
            ..*proof(id, "the fix")
        };
        add(&mut m, snippet);
        assert_eq!(crate::chat_page::brief_shelf(&m, id), None, "not checked yet: no shelf");
        let checked = |check| Action::EvidenceChecked { task: id, check, tree: Some("def".into()), gone: Vec::new() };
        assert!(m.update(checked(4).sent_by(Origin::Socket)).is_empty(), "a client's is refused");
        // An older check's answer, come late: dropped.
        m.update(checked(3).sent_by(Origin::System));
        assert_eq!(crate::chat_page::brief_shelf(&m, id), None);
        m.update(checked(4).sent_by(Origin::System));
        let shelf = crate::chat_page::brief_shelf(&m, id).expect("a shelf");
        let tiles: Vec<_> = shelf.tiles.iter().map(|t| (t.n, t.before, t.glyph.as_str())).collect();
        assert_eq!(tiles, [(3, None, "✗3"), (2, Some(1), "◧")], "the failing run leads");
        assert_eq!(shelf.tiles[0].verdict.as_deref(), Some("✗ 3 of 812"));
        assert_eq!(shelf.snippet.as_ref().map(|s| (s.n, s.text.as_str())), Some((4, "a\nb")));
        assert_eq!(shelf.glyphs, "✗3 ◧");
        // Only the user's click opens, and only a piece on the shelf.
        let open = |m: &mut Model, n, origin| m.update(Action::Brief { id, does: Act::Proof(n) }.sent_by(origin));
        assert!(open(&mut m, 2, Origin::Socket).is_empty());
        assert!(open(&mut m, 9, Origin::User).is_empty());
        assert_eq!(open(&mut m, 2, Origin::User), [Effect::OpenEvidence { task: id, n: 2 }]);
        // The code moved on: nothing current; the stale named, newest first, each still opening its copy.
        let effects = m.update(Action::Tick { now: 9 }.sent_by(Origin::System));
        assert!(!effects.iter().any(|e| matches!(e, Effect::CheckEvidence { .. })), "checked once is enough");
        let ask = Action::EvidenceChecked { task: id, check: 4, tree: Some("new".into()), gone: vec![4] };
        m.update(ask.sent_by(Origin::System));
        let shelf = crate::chat_page::brief_shelf(&m, id).expect("the stale");
        assert!(shelf.tiles.is_empty() && shelf.snippet.is_none());
        let stale: Vec<_> = shelf.stale.iter().map(|s| (s.n, s.glyph.as_str(), s.label.as_str())).collect();
        assert_eq!(stale, [(3, "✗3", "cargo test"), (2, "▣", "the chart")]);
        assert_eq!(shelf.stale[1].commit.as_deref(), Some("abc"));
        assert_eq!(shelf.glyphs, "◌2");
        // Folded to a count, until the user unfolds them.
        assert!(!shelf.stale_open && !shelf.opens(2));
        let fold = |m: &mut Model, origin| {
            m.update(Action::Brief { id, does: Act::OldProof }.sent_by(origin));
            crate::chat_page::brief_shelf(m, id).expect("the stale")
        };
        assert!(!fold(&mut m, Origin::Socket).stale_open, "a client's is refused");
        let shelf = fold(&mut m, Origin::User);
        assert!(shelf.opens(2) && !shelf.opens(1) && !shelf.opens(4), "the named alone");
        assert!(!fold(&mut m, Origin::User).stale_open, "folded again");
        assert!(open(&mut m, 2, Origin::Socket).is_empty());
        assert!(open(&mut m, 4, Origin::User).is_empty(), "its copy gone");
        assert_eq!(open(&mut m, 2, Origin::User), [Effect::OpenEvidence { task: id, n: 2 }]);
        // The snippet's copy there again: named as text, not a picture.
        let back = Action::EvidenceChecked { task: id, check: 4, tree: Some("new".into()), gone: Vec::new() };
        m.update(back.sent_by(Origin::System));
        let shelf = crate::chat_page::brief_shelf(&m, id).expect("the stale");
        assert_eq!((shelf.stale[0].n, shelf.stale[0].glyph.as_str()), (4, "❝"));
    }

    /// Each `task_evidence` call is a proof row of the piece it attached, by what it named, the
    /// newest call the newest piece; a failed call or another tool's is not. Never folded in a
    /// run of calls. Only the user's click on a row opens its piece, wherever it is on the shelf.
    #[test]
    fn a_task_evidence_call_is_a_proof_row_of_its_piece_and_the_users_click_opens_it() {
        use crate::evidence::{Place, Role, TOOL};
        use crate::transcript::{Event, Text, Transcript};
        let mut m = Model::default();
        let id = task(&mut m);
        let add =
            |m: &mut Model, p: Proof| m.update(Action::EvidenceAdd { proof: Box::new(p) }.sent_by(Origin::Socket));
        let shot =
            |role, summary: &str| Proof { subject: Some("chart".into()), role: Some(role), ..*proof(id, summary) };
        add(&mut m, shot(Role::After, "the first try"));
        add(&mut m, shot(Role::After, "the chart, fixed"));
        let snippet =
            Proof { kind: Kind::Snippet, name: "snippet.txt".into(), text: Some("a\nb".into()), ..*proof(id, "fix") };
        add(&mut m, snippet);
        let mut t = Transcript::default();
        let call = |t: &mut Transcript, id: &str, tool: &str, detail: &str, failed: bool| {
            let detail = Text::new(detail);
            let start = Event::ToolStart {
                id: id.into(),
                parent: None,
                tool: tool.into(),
                station: crate::activity::Station::Other,
                label: tool.into(),
                detail,
                diff: None,
                gist: None,
            };
            t.fold(start, 1);
            t.fold(Event::ToolEnd { id: id.into(), failed, output: None }, 2);
        };
        call(&mut t, "a", TOOL, "/w/out/after.png", false);
        call(&mut t, "b", "Bash", "ls", false);
        call(&mut t, "c", TOOL, r#"{"path":"out/after.png","kind":"screenshot"}"#, false);
        call(&mut t, "d", TOOL, r#"{"kind":"snippet","text":"a\nb"}"#, false);
        call(&mut t, "e", TOOL, "/w/out/after.png", true);
        let ids: Vec<u64> = t.items().map(|item| item.id).collect();
        let rows = crate::chat_page::proof_rows(&m, id, &t);
        let got: Vec<_> = rows.iter().map(|(item, row)| (*item, row.n, row.place)).collect();
        assert_eq!(got, [(ids[0], 1, None), (ids[2], 2, None), (ids[3], 3, None)], "unchecked: no place yet");
        assert_eq!(rows[2].1.snippet.as_deref(), Some("a"));
        m.update(
            Action::EvidenceChecked { task: id, check: m.evidence.checks, tree: Some("def".into()), gone: vec![] }
                .sent_by(Origin::System),
        );
        let places: Vec<_> = crate::chat_page::proof_rows(&m, id, &t).into_iter().map(|(_, row)| row.place).collect();
        assert_eq!(places, [Some(Place::Hidden), Some(Place::Shown), Some(Place::Shown)], "the first try, replaced");
        let said: Vec<_> =
            crate::chat_page::proof_rows(&m, id, &t).into_iter().map(|(_, row)| (row.lead, row.said)).collect();
        assert_eq!(said[0], ("▣".into(), "at abc · not on the brief".into()));
        assert_eq!(said[2], ("❝".into(), "at abc · on the brief".into()));
        // A proof call between two others: three rows, no group.
        let groups = crate::transcript::groups(&t.items().collect::<Vec<_>>(), |_| false);
        assert!(groups.iter().all(|g| !g.items.contains(&2) && !g.items.contains(&0)), "{groups:?}");
        // The user's click opens a piece off the shelf too; a client's, or a number not kept, nothing.
        let open = |m: &mut Model, n, origin| m.update(Action::EvidenceOpen { task: id, n }.sent_by(origin));
        assert!(open(&mut m, 1, Origin::Socket).is_empty());
        assert!(open(&mut m, 9, Origin::User).is_empty());
        assert_eq!(open(&mut m, 1, Origin::User), [Effect::OpenEvidence { task: id, n: 1 }]);
        // Its copy gone: nothing to open.
        m.update(
            Action::EvidenceChecked { task: id, check: m.evidence.checks, tree: Some("def".into()), gone: vec![1] }
                .sent_by(Origin::System),
        );
        assert!(open(&mut m, 1, Origin::User).is_empty());
    }

    /// A call's reply names its piece: a piece of the same file attached another way (a client's
    /// `task_evidence`) or a retake replacing another never takes its row.
    #[test]
    fn a_proof_rows_piece_is_the_one_its_reply_named() {
        use crate::evidence::{Role, TOOL};
        use crate::transcript::{Event, Text, Transcript};
        let mut m = Model::default();
        let id = task(&mut m);
        let add =
            |m: &mut Model, p: Proof| m.update(Action::EvidenceAdd { proof: Box::new(p) }.sent_by(Origin::Socket));
        let named = |p: Box<Proof>| Proof { name: "shot.png".into(), ..*p };
        let shot = |role| Proof { subject: Some("chart".into()), role: Some(role), ..named(proof(id, "shot")) };
        // All three named /tmp/shot.png: a before, an after, and the after retaken (2 replaced).
        add(&mut m, shot(Role::Before));
        add(&mut m, shot(Role::After));
        add(&mut m, shot(Role::After));
        // And one a client attached, of the same name.
        add(&mut m, named(proof(id, "by hand")));
        let mut t = Transcript::default();
        let mut call = |id: &str, reply: Option<String>| {
            let start = Event::ToolStart {
                id: id.into(),
                parent: None,
                tool: TOOL.into(),
                station: crate::activity::Station::Other,
                label: TOOL.into(),
                detail: Text::new("/tmp/shot.png"),
                diff: None,
                gist: None,
            };
            t.fold(start, 1);
            t.fold(Event::ToolEnd { id: id.into(), failed: false, output: reply.as_deref().map(Text::new) }, 2);
        };
        let reply =
            |n: u32| Some(format!(r#"[{{"type":"text","text":"{{\"ok\":true,\"evidence\":{{\"n\":{n}}}}}"}}]"#));
        call("a", reply(1));
        call("b", reply(2));
        call("c", reply(3));
        let rows: Vec<u32> = crate::chat_page::proof_rows(&m, id, &t).into_iter().map(|(_, row)| row.n).collect();
        assert_eq!(rows, [1, 2, 3], "each its own, never the client's 4");
        // With no reply kept (a file read again), by name: the newest piece no other call took.
        let mut t2 = Transcript::default();
        for id in ["a", "b"] {
            let start = Event::ToolStart {
                id: id.into(),
                parent: None,
                tool: TOOL.into(),
                station: crate::activity::Station::Other,
                label: TOOL.into(),
                detail: Text::new("/tmp/shot.png"),
                diff: None,
                gist: None,
            };
            t2.fold(start, 1);
            t2.fold(Event::ToolEnd { id: id.into(), failed: false, output: None }, 2);
        }
        let rows: Vec<u32> = crate::chat_page::proof_rows(&m, id, &t2).into_iter().map(|(_, row)| row.n).collect();
        assert_eq!(rows, [3, 4]);
    }

    /// A machine's reply shows what its agent attached by that path, as it was when the reply was made.
    #[test]
    fn a_reply_shows_the_piece_attached_by_its_path() {
        use crate::chat_page::attached_as;
        let all = [(1, "out/a.png".to_string(), 1), (2, "/w/b.png".to_string(), 2), (5, "./out/a.png".to_string(), 3)];
        let shown = |raw: &str, reply| attached_as(&all, raw, reply);
        assert_eq!((shown("out/a.png", 3), shown("out/a.png", 6)), (Some(1), Some(3)), "before, then after");
        assert_eq!((shown("./out/a.png", 3), shown("/w/out/a.png", 3)), (Some(1), Some(1)));
        assert_eq!((shown("b.png", 3), shown("file:///w/b.png", 3)), (Some(2), Some(2)));
        assert_eq!(shown("b.png", 1), Some(2), "attached after it was named");
        for raw in ["a.png", "/w/a.png", "other/b.png", "https://example.com/out/a.png", "../b.png"] {
            assert_eq!(shown(raw, 6), None, "{raw}");
        }
    }
}
