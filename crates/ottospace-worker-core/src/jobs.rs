//! The job table (`plan.md` §1, "Jobs"): what the worker accepted, keyed `(main key, job)`, as
//! its journal replays it. Each change is a `Record` the worker journals before it acts: a job is
//! accepted before it is launched, an `op` before it is applied. The same job again gets its
//! status; the same id with other content is refused; a finished job leaves a tombstone.

use std::collections::BTreeMap;

use ottospace_link::msg::{JobId, Work};
use serde::{Deserialize, Serialize};

use ottospace_link::Key;

/// What a `Start` asked: the same job again must ask the same.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Spec {
    pub runner: String,
    pub model: Option<String>,
    pub alias: String,
    pub mode: Option<String>,
    pub prompt: String,
    pub policy_rev: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// Kept for a resume too: the CLI saves no system prompt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub told: Option<String>,
    /// A moved task's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work: Option<Work>,
    /// Names the branch and worktree made for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub own: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum State {
    /// Journalled; launched, or about to be.
    Accepted,
    /// A tombstone.
    Exited { code: Option<i32>, signal: Option<i32> },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Job {
    pub main: Key,
    pub id: JobId,
    pub spec: Spec,
    /// The alias, resolved when it was accepted.
    pub path: String,
    /// Its own worktree, from `path`.
    pub dir: Option<String>,
    /// The runner's session, bound to the job: `Resume` names the job, never this.
    pub session: String,
    /// Marks every process of the job (its environment): what a stop looks for.
    pub token: String,
    /// The last `op` applied: none yet.
    pub op: Option<u64>,
    pub state: State,
    /// When it was accepted, then when it exited.
    pub at: u64,
}

impl Job {
    /// Where its agent works: the shared folder, or its own worktree in it.
    pub fn cwd(&self) -> String {
        let Some(dir) = &self.dir else { return self.path.clone() };
        let at = dir.split('/').fold(std::path::PathBuf::from(&self.path), |at, part| at.join(part));
        at.to_string_lossy().into_owned()
    }
}

/// One line of the journal.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Record {
    Accepted {
        main: Key,
        job: JobId,
        spec: Spec,
        path: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        dir: Option<String>,
        session: String,
        token: String,
        at: u64,
    },
    Op {
        main: Key,
        job: JobId,
        op: u64,
    },
    Exited {
        main: Key,
        job: JobId,
        code: Option<i32>,
        signal: Option<i32>,
        at: u64,
    },
    /// The session its runner named itself (Codex), in place of the one chosen for it.
    Session {
        main: Key,
        job: JobId,
        session: String,
    },
    /// An exited job goes on with its session (`Resume`).
    Resumed {
        main: Key,
        job: JobId,
        at: u64,
    },
    /// The main was removed: its jobs and tombstones go.
    Forgot {
        main: Key,
        at: u64,
    },
}

/// What a `Start` gets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Start {
    /// Journal this, apply it, then launch.
    New(Box<Record>),
    /// The same job again: its status.
    Again(State),
    /// The same id with other content: refused.
    Conflict,
}

/// A new job's bindings, made by the worker before it asks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bind {
    pub path: String,
    pub dir: Option<String>,
    pub session: String,
    pub token: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Jobs {
    jobs: BTreeMap<(Key, JobId), Job>,
}

impl Jobs {
    pub fn replay<'a>(records: impl IntoIterator<Item = &'a Record>) -> Self {
        let mut jobs = Self::default();
        records.into_iter().for_each(|r| jobs.apply(r));
        jobs
    }

    pub fn get(&self, main: &Key, job: &JobId) -> Option<&Job> {
        self.jobs.get(&(*main, job.clone()))
    }

    /// The job last accepted, or ended, in `path`'s own worktree `dir`.
    pub fn last_in(&self, path: &str, dir: &str) -> Option<&Job> {
        self.jobs.values().filter(|j| j.path == path && j.dir.as_deref() == Some(dir)).max_by_key(|j| j.at)
    }

    /// Each worktree of its own a job got in `path`, gone or not.
    pub fn dirs(&self, path: &str) -> Vec<String> {
        self.jobs.values().filter(|j| j.path == path).filter_map(|j| j.dir.clone()).collect()
    }

    /// Jobs not yet exited.
    pub fn running(&self) -> impl Iterator<Item = &Job> {
        self.jobs.values().filter(|j| j.state == State::Accepted)
    }

    /// Changes nothing: the caller journals a `New` record, then `apply`s it.
    pub fn start(&self, main: Key, job: JobId, spec: Spec, bind: Bind, now: u64) -> Start {
        match self.get(&main, &job) {
            Some(j) if j.spec == spec => Start::Again(j.state),
            Some(_) => Start::Conflict,
            None => {
                let Bind { path, dir, session, token } = bind;
                Start::New(Box::new(Record::Accepted { main, job, spec, path, dir, session, token, at: now }))
            }
        }
    }

    /// `Some` the first time an `op` comes: journal and apply it, then carry it out (at most
    /// once: a crash between the two loses it, never repeats it). A retry after a reconnect (an
    /// `op` at or below the last) gets `None`, as does a job not running. A main numbers a job's
    /// ops upwards, from any number, and resends them in order.
    pub fn op(&self, main: Key, job: JobId, op: u64) -> Option<Record> {
        let j = self.get(&main, &job)?;
        (j.state == State::Accepted && j.op.is_none_or(|last| op > last)).then_some(Record::Op { main, job, op })
    }

    /// `None` for a job not running.
    pub fn exited(&self, main: Key, job: JobId, code: Option<i32>, signal: Option<i32>, now: u64) -> Option<Record> {
        let j = self.get(&main, &job)?;
        (j.state == State::Accepted).then_some(Record::Exited { main, job, code, signal, at: now })
    }

    /// `Some` for an exited job: journal and apply it, then launch its session again.
    pub fn resume(&self, main: Key, job: JobId, now: u64) -> Option<Record> {
        let j = self.get(&main, &job)?;
        matches!(j.state, State::Exited { .. }).then_some(Record::Resumed { main, job, at: now })
    }

    /// The main's running jobs, to end, and the record that forgets them all. Journal it once
    /// they have ended: replayed, it drops their tokens, which a sweep after a crash needs.
    pub fn forget(&self, main: Key, now: u64) -> (Vec<JobId>, Record) {
        let running = self.running().filter(|j| j.main == main).map(|j| j.id.clone()).collect();
        (running, Record::Forgot { main, at: now })
    }

    /// Replays one record. Idempotent: a record seen twice changes nothing more.
    pub fn apply(&mut self, record: &Record) {
        match record {
            Record::Accepted { main, job, spec, path, dir, session, token, at } => {
                self.jobs.entry((*main, job.clone())).or_insert_with(|| Job {
                    main: *main,
                    id: job.clone(),
                    spec: spec.clone(),
                    path: path.clone(),
                    dir: dir.clone(),
                    session: session.clone(),
                    token: token.clone(),
                    op: None,
                    state: State::Accepted,
                    at: *at,
                });
            }
            Record::Op { main, job, op } => {
                if let Some(j) = self.jobs.get_mut(&(*main, job.clone())) {
                    j.op = j.op.max(Some(*op));
                }
            }
            Record::Session { main, job, session } => {
                if let Some(j) = self.jobs.get_mut(&(*main, job.clone())) {
                    j.session = session.clone();
                }
            }
            Record::Exited { main, job, code, signal, at } => {
                if let Some(j) = self.jobs.get_mut(&(*main, job.clone()))
                    && j.state == State::Accepted
                {
                    j.state = State::Exited { code: *code, signal: *signal };
                    j.at = *at;
                }
            }
            Record::Resumed { main, job, at } => {
                if let Some(j) = self.jobs.get_mut(&(*main, job.clone())) {
                    j.state = State::Accepted;
                    j.at = *at;
                }
            }
            Record::Forgot { main, .. } => self.jobs.retain(|(m, _), _| m != main),
        }
    }

    /// The journal rewritten: every job, tombstones too, as few records. A tombstone goes only
    /// with its main (`Forgot`): a retry of a finished job must never run it again.
    pub fn compact(&self) -> Vec<Record> {
        let mut out = Vec::new();
        for j in self.jobs.values() {
            let (main, job) = (j.main, j.id.clone());
            out.push(Record::Accepted {
                main,
                job: job.clone(),
                spec: j.spec.clone(),
                path: j.path.clone(),
                dir: j.dir.clone(),
                session: j.session.clone(),
                token: j.token.clone(),
                at: j.at,
            });
            if let Some(op) = j.op {
                out.push(Record::Op { main, job: job.clone(), op });
            }
            if let State::Exited { code, signal } = j.state {
                out.push(Record::Exited { main, job, code, signal, at: j.at });
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rng::{Rng, seeds};

    const A: Key = [1; 32];
    const B: Key = [2; 32];

    fn spec(prompt: &str) -> Spec {
        Spec {
            runner: "claude".into(),
            model: None,
            alias: "app".into(),
            mode: None,
            prompt: prompt.into(),
            policy_rev: 1,
            effort: None,
            told: None,
            work: None,
            own: None,
        }
    }

    fn bind(n: u64) -> Bind {
        Bind { path: "/code/app".into(), dir: None, session: format!("s{n}"), token: format!("t{n}") }
    }

    fn id(s: &str) -> JobId {
        JobId(s.into())
    }

    /// Starts and journals, as the worker does.
    fn started(jobs: &mut Jobs, journal: &mut Vec<Record>, main: Key, job: &str, prompt: &str) -> Start {
        let start = jobs.start(main, id(job), spec(prompt), bind(journal.len() as u64), 10);
        if let Start::New(r) = &start {
            journal.push((**r).clone());
            jobs.apply(r);
        }
        start
    }

    #[test]
    fn the_same_job_again_gets_its_status_and_other_content_is_refused() {
        let (mut jobs, mut journal) = (Jobs::default(), Vec::new());
        assert!(matches!(started(&mut jobs, &mut journal, A, "j", "hi"), Start::New(_)));
        assert_eq!(started(&mut jobs, &mut journal, A, "j", "hi"), Start::Again(State::Accepted));
        assert_eq!(started(&mut jobs, &mut journal, A, "j", "other"), Start::Conflict);
        assert!(matches!(started(&mut jobs, &mut journal, B, "j", "other"), Start::New(_)), "another main's");
    }

    #[test]
    fn a_finished_job_leaves_a_tombstone() {
        let (mut jobs, mut journal) = (Jobs::default(), Vec::new());
        started(&mut jobs, &mut journal, A, "j", "hi");
        let exit = jobs.exited(A, id("j"), Some(0), None, 20).unwrap();
        jobs.apply(&exit);
        assert_eq!(jobs.exited(A, id("j"), Some(0), None, 21), None);
        let done = State::Exited { code: Some(0), signal: None };
        assert_eq!(started(&mut jobs, &mut journal, A, "j", "hi"), Start::Again(done));
        assert_eq!(jobs.running().count(), 0);
    }

    #[test]
    fn only_an_exited_job_resumes() {
        let (mut jobs, mut journal) = (Jobs::default(), Vec::new());
        started(&mut jobs, &mut journal, A, "j", "hi");
        assert_eq!(jobs.resume(A, id("j"), 11), None, "still running");
        jobs.apply(&jobs.exited(A, id("j"), Some(0), None, 12).unwrap());
        let r = jobs.resume(A, id("j"), 13).unwrap();
        jobs.apply(&r);
        assert_eq!(jobs.get(&A, &id("j")).map(|j| (j.state, j.session.as_str())), Some((State::Accepted, "s0")));
    }

    #[test]
    fn an_op_is_applied_once() {
        let (mut jobs, mut journal) = (Jobs::default(), Vec::new());
        started(&mut jobs, &mut journal, A, "j", "hi");
        let op = jobs.op(A, id("j"), 0).unwrap();
        jobs.apply(&op);
        assert_eq!(jobs.op(A, id("j"), 0), None, "a retry of the first, numbered 0");
        jobs.apply(&jobs.op(A, id("j"), 1).unwrap());
        assert_eq!(jobs.op(A, id("j"), 1), None, "a retry");
        assert!(jobs.op(A, id("j"), 2).is_some());
        assert_eq!(jobs.op(A, id("x"), 1), None, "no such job");
    }

    #[test]
    fn forgetting_a_main_ends_its_jobs_only() {
        let (mut jobs, mut journal) = (Jobs::default(), Vec::new());
        started(&mut jobs, &mut journal, A, "1", "a");
        started(&mut jobs, &mut journal, B, "2", "b");
        let (ending, r) = jobs.forget(A, 30);
        assert_eq!(ending, vec![id("1")]);
        jobs.apply(&r);
        assert_eq!(jobs.running().map(|j| j.id.clone()).collect::<Vec<_>>(), vec![id("2")]);
    }

    #[test]
    fn compaction_keeps_the_table_and_its_tombstones() {
        let (mut jobs, mut journal) = (Jobs::default(), Vec::new());
        started(&mut jobs, &mut journal, A, "old", "a");
        started(&mut jobs, &mut journal, A, "new", "b");
        let op = jobs.op(A, id("new"), 4).unwrap();
        jobs.apply(&op);
        jobs.apply(&jobs.exited(A, id("old"), None, Some(9), 0).unwrap());
        assert_eq!(Jobs::replay(&jobs.compact()), jobs);
        assert_eq!(jobs.compact().len(), 4, "two accepts, an op, a tombstone");
    }

    #[test]
    fn records_round_trip_as_json() {
        let r = Record::Accepted {
            main: A,
            job: id("j"),
            spec: spec("p"),
            path: "/p".into(),
            dir: None,
            session: "s".into(),
            token: "t".into(),
            at: 1,
        };
        let line = serde_json::to_string(&r).unwrap();
        assert_eq!(serde_json::from_str::<Record>(&line).unwrap(), r);
    }

    /// Random starts, ops, exits and forgets, journalled as the worker does: the journal replays
    /// to the same table after every step, and compacted too; each op is applied once.
    #[test]
    fn random_journals_replay_to_the_table() {
        for seed in seeds(300) {
            let mut r = Rng::new(seed);
            let (mut jobs, mut journal) = (Jobs::default(), Vec::new());
            let mut applied: BTreeMap<(Key, String), Vec<u64>> = BTreeMap::new();
            for step in 0..100 {
                let main = [r.below(2) as u8; 32];
                let job = ["a", "b", "c"][r.below(3) as usize];
                let mut record = None;
                match r.below(6) {
                    5 => record = jobs.resume(main, id(job), step),
                    0 | 1 => {
                        let before = jobs.get(&main, &id(job)).cloned();
                        let prompt = ["x", "y"][r.below(2) as usize];
                        match started(&mut jobs, &mut journal, main, job, prompt) {
                            Start::New(_) => assert!(before.is_none(), "seed {seed} step {step}"),
                            Start::Again(s) => assert_eq!(before.map(|j| (j.state, j.spec)), Some((s, spec(prompt)))),
                            Start::Conflict => assert!(before.is_some_and(|j| j.spec != spec(prompt))),
                        }
                    }
                    2 => {
                        let op = r.below(5);
                        record = jobs.op(main, id(job), op);
                        if record.is_some() {
                            let seen = applied.entry((main, job.into())).or_default();
                            assert!(!seen.contains(&op), "seed {seed} step {step}: op {op} twice");
                            seen.push(op);
                        }
                    }
                    3 => record = jobs.exited(main, id(job), Some(0), None, step),
                    _ => {
                        let (_, f) = jobs.forget(main, step);
                        applied.retain(|(m, _), _| *m != main);
                        record = Some(f);
                    }
                }
                if let Some(rec) = record {
                    journal.push(rec.clone());
                    jobs.apply(&rec);
                }
                assert_eq!(Jobs::replay(&journal), jobs, "seed {seed} step {step}");
                assert_eq!(Jobs::replay(&jobs.compact()), jobs, "seed {seed} step {step}");
                let doubled: Vec<Record> = journal.iter().flat_map(|r| [r.clone(), r.clone()]).collect();
                assert_eq!(Jobs::replay(&doubled), jobs, "seed {seed} step {step}: replay is idempotent");
            }
        }
    }
}
