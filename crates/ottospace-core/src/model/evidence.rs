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
                (task, self.evidence.add(*proof))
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
                self.evidence.list = kept;
                return;
            }
            _ => return,
        };
        effects.push(Effect::SaveEvidence { task, kept: self.evidence.of(task).cloned().collect(), gone });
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
        assert_eq!(effects, [Effect::SaveEvidence { task: id, kept, gone: Vec::new() }]);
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
    }
}
