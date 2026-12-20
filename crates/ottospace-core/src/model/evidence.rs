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
            _ => return,
        };
        effects.push(Effect::SaveEvidence { task, kept: self.evidence.of(task).cloned().collect(), gone });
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
        // The code moved on: nothing current, a count of the stale.
        let effects = m.update(Action::Tick { now: 9 }.sent_by(Origin::System));
        assert!(!effects.iter().any(|e| matches!(e, Effect::CheckEvidence { .. })), "checked once is enough");
        let ask = Action::EvidenceChecked { task: id, check: 4, tree: Some("new".into()), gone: vec![4] };
        m.update(ask.sent_by(Origin::System));
        let shelf = crate::chat_page::brief_shelf(&m, id).expect("a count");
        assert!(shelf.tiles.is_empty() && shelf.snippet.is_none());
        assert_eq!((shelf.stale, shelf.glyphs.as_str()), (2, "◌2"));
    }
}
