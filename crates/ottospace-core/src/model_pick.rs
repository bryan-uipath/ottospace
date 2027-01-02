//! Which of a routine's models a run starts on: by the usage each runner's account has left
//! (`Usage`), at random, or the first; under the cutoff, `model_low`. Picked once, as a run is filed.
//! `docs/ai/routines.md`, "Picking a model".

use std::collections::BTreeMap;

use crate::runner::RunnerId;

/// Percent left under which a model is passed over (`model_cutoff`).
pub const CUTOFF: u8 = 15;
/// A reading this old is asked for again before a run picks by it.
pub const FRESH_MS: u64 = 10 * 60_000;
/// A reading older than this says nothing.
const KNOWN_MS: u64 = 30 * 60_000;
/// How long a scheduled run waits for a reading; then it picks without.
pub const WAIT_MS: u64 = 40_000;
/// Why a client's `UsageRead` is refused.
pub const SHELLS: &str = "only Taloplex reads an account's usage";

/// `model_pick`: how a run takes one of the models with room.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum By {
    #[default]
    MostLeft,
    Random,
    First,
}

impl By {
    pub fn named(name: &str) -> Option<By> {
        match name {
            "most_left" => Some(By::MostLeft),
            "random" => Some(By::Random),
            "first" => Some(By::First),
            _ => None,
        }
    }
}

/// What a file says of picking, its models apart.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rule {
    pub take: By,
    /// `model_low`: as `model`, for when every model is under the cutoff.
    pub low: Option<String>,
    /// `model_cutoff`. None: the setting's.
    pub cutoff: Option<u8>,
}

/// The model picked, as its file writes it (`codex/gpt-6-astra@high`), and why, for the user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pick {
    pub model: String,
    pub why: String,
}

/// A `model:` text's candidates: `a | b`.
fn list(models: &str) -> impl Iterator<Item = &str> {
    models.split('|').map(str::trim).filter(|one| !one.is_empty())
}

impl Rule {
    /// Whether `models` with this rule leave a choice.
    pub fn chooses(&self, models: Option<&str>) -> bool {
        models.is_some_and(|models| list(models).count() + usize::from(self.low.is_some()) > 1)
    }

    /// Every candidate, `model_low`'s too.
    pub fn candidates<'a>(&'a self, models: &'a str) -> impl Iterator<Item = &'a str> {
        list(models).chain(self.low.as_deref().into_iter().flat_map(list))
    }

    /// The rule in words, a hover's: `agent picked at each run: most usage left; under 15% left, claude/opus`.
    pub fn said(&self, models: &str, cutoff: u8) -> String {
        let cutoff = self.cutoff.unwrap_or(cutoff);
        let low = self.low.as_deref().map(|low| format!("; under {cutoff}% left, {}", low.replace(" | ", " or ")));
        let first = match (list(models).count(), self.take) {
            (..=1, _) => format!("agent {models}"),
            (_, By::MostLeft) => "agent picked at each run: most usage left".into(),
            (_, By::Random) => format!("agent picked at each run: at random, of those with {cutoff}% left or more"),
            (_, By::First) => format!("agent picked at each run: the first with {cutoff}% left or more"),
        };
        first + &low.unwrap_or_default()
    }

    /// The one of `models` to start. `runner`: a candidate's; one with none is passed over. `left`:
    /// percent left of a runner's account, none if not known: never under the cutoff, and behind
    /// any known. With no room anywhere and no `low`, the most left all the same. `seed`: chance's.
    pub fn pick(
        &self,
        models: &str,
        cutoff: u8,
        runner: impl Fn(&str) -> Option<RunnerId>,
        left: impl Fn(RunnerId) -> Option<u8>,
        seed: u64,
    ) -> Option<Pick> {
        let cutoff = self.cutoff.unwrap_or(cutoff);
        let read = |models: &str| -> Vec<(String, RunnerId, Option<u8>)> {
            let one = |one: &str| runner(one).map(|runner| (one.to_string(), runner, left(runner)));
            list(models).filter_map(one).collect()
        };
        let all = read(models);
        // None of them names a runner (an alias): no step down from it, the file runs as with no rule.
        if all.is_empty() {
            return None;
        }
        let roomy: Vec<_> = all.iter().filter(|(_, _, left)| left.is_none_or(|left| left >= cutoff)).cloned().collect();
        let low = self.low.as_deref().map(read).unwrap_or_default();
        let (from, by, note) = match (roomy.is_empty(), low.is_empty()) {
            (false, _) => {
                let note = match self.take {
                    _ if all.len() == 1 => "the file's own, not known to be under its cutoff".to_string(),
                    By::MostLeft if roomy.iter().all(|(_, _, left)| left.is_none()) => "the first of them".into(),
                    By::MostLeft => "most usage left".into(),
                    By::Random => "at random".into(),
                    By::First => format!("the first not under {cutoff}% left"),
                };
                (roomy, self.take, note)
            }
            (true, false) => (low, By::MostLeft, format!("model_low, the others under {cutoff}% left")),
            (true, true) => (all.clone(), By::MostLeft, format!("most usage left, all under {cutoff}%")),
        };
        let at = match by {
            By::First => 0,
            By::Random => (crate::repos::splitmix(seed) % from.len() as u64) as usize,
            // The first of equals.
            By::MostLeft => (0..from.len()).rev().max_by_key(|at| from[*at].2)?,
        };
        let (model, ..) = from.get(at)?;
        // Each runner once: `claude 12% left, codex 72%`.
        let mut seen = BTreeMap::new();
        for (_, runner, left) in all.iter().chain(&from) {
            seen.insert(runner.name(), left.map_or("usage not known".to_string(), |left| format!("{left}% left")));
        }
        let usage: Vec<String> = seen.into_iter().map(|(name, left)| format!("{name} {left}")).collect();
        Some(Pick { model: model.clone(), why: format!("{note} ({})", usage.join(", ")) })
    }
}

/// What to do of a runner's reading before a run picks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Fresh, or asked for in vain: pick.
    Ready,
    Ask,
    /// Asked for: no longer than until then.
    Wait(u64),
}

/// A runner's account: what was read of it, and what is asked.
#[derive(Clone, Debug, Default, PartialEq)]
struct Account {
    /// Percent left in its fullest window, when it was read, and when a window starts again.
    read: Option<(u8, u64, Option<u64>)>,
    /// The ask still to be answered, and when it was sent.
    pending: Option<(u64, u64)>,
    /// When to ask again.
    next: u64,
}

/// Each runner's account as last read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Usage {
    of: BTreeMap<RunnerId, Account>,
    /// The last ask's number.
    pub ask: u64,
}

impl Usage {
    /// Percent left. None: not read lately, or a window started again since.
    pub fn left(&self, runner: RunnerId, now: u64) -> Option<u8> {
        let (left, at, resets) = self.of.get(&runner)?.read?;
        (now.saturating_sub(at) < KNOWN_MS && resets.is_none_or(|at| now < at)).then_some(left)
    }

    pub fn step(&self, runner: RunnerId, now: u64) -> Step {
        let Some(account) = self.of.get(&runner) else { return Step::Ask };
        let until = account.pending.map(|(_, at)| at.saturating_add(WAIT_MS)).filter(|until| now < *until);
        match until {
            Some(until) => Step::Wait(until),
            None if now >= account.next => Step::Ask,
            None => Step::Ready,
        }
    }

    /// When `runner` is asked again.
    pub fn next(&self, runner: RunnerId) -> u64 {
        self.of.get(&runner).map_or(0, |account| account.next)
    }

    /// `runners` are asked at `now`: the ask's number.
    pub fn asking(&mut self, runners: &[RunnerId], now: u64) -> u64 {
        self.ask += 1;
        for runner in runners {
            let account = self.of.entry(*runner).or_default();
            (account.pending, account.next) = (Some((self.ask, now)), now.saturating_add(FRESH_MS));
        }
        self.ask
    }

    /// Ask `ask`'s answer: percent left, and when a window starts again. A runner it does not name keeps its
    /// last reading.
    pub fn answered(&mut self, ask: u64, left: Vec<(RunnerId, u8, Option<u64>)>, now: u64) {
        for (runner, account) in &mut self.of {
            if account.pending.take_if(|(of, _)| *of == ask).is_none() {
                continue;
            }
            if let Some((_, left, resets)) = left.iter().find(|(of, ..)| of == runner) {
                let resets = resets.filter(|at| *at > now);
                account.read = Some(((*left).min(100), now, resets));
                account.next = resets.unwrap_or(u64::MAX).min(now.saturating_add(FRESH_MS));
            }
        }
    }

    /// What says it changed (a command, the account): nothing read or asked before counts.
    pub fn forget(&mut self) {
        self.of.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use RunnerId::{Claude, Codex};

    const BOTH: &str = "claude/claude-opus-5-6@high | codex/gpt-6.3-astra@high";

    fn runner(model: &str) -> Option<RunnerId> {
        RunnerId::named(model.split('/').next()?)
    }

    fn pick(rule: &Rule, models: &str, claude: Option<u8>, codex: Option<u8>, seed: u64) -> (String, String) {
        let left = |runner| if runner == Claude { claude } else { codex };
        let pick = rule.pick(models, CUTOFF, runner, left, seed).unwrap();
        (pick.model.split('/').next().unwrap().to_string(), pick.why)
    }

    #[test]
    fn the_most_left_wins_the_first_of_equals_and_a_known_one_over_an_unknown() {
        let by = |claude, codex| pick(&Rule::default(), BOTH, claude, codex, 0).0;
        assert_eq!(
            [by(Some(20), Some(90)), by(Some(90), Some(20)), by(Some(50), Some(50))],
            ["codex", "claude", "claude"]
        );
        assert_eq!([by(None, Some(20)), by(None, None)], ["codex", "claude"]);
        assert_eq!(by(None, Some(3)), "claude", "an unknown one is not under the cutoff");
        let why = pick(&Rule::default(), BOTH, Some(12), Some(72), 0).1;
        assert_eq!(why, "most usage left (claude 12% left, codex 72% left)");
    }

    #[test]
    fn under_the_cutoff_the_low_model_runs_and_with_none_the_most_left() {
        let low = Rule { low: Some("claude/claude-sonnet-5-6".into()), ..Rule::default() };
        let opus = "claude/claude-opus-5-6";
        let model = |rule: &Rule, left| rule.pick(opus, CUTOFF, runner, |_| Some(left), 0).unwrap().model;
        assert_eq!([model(&low, 15), model(&low, 14)], [opus, "claude/claude-sonnet-5-6"]);
        let own = Rule { cutoff: Some(40), ..low.clone() };
        assert_eq!([model(&own, 40), model(&own, 39)], [opus, "claude/claude-sonnet-5-6"], "its own cutoff");
        assert_eq!(pick(&Rule::default(), BOTH, Some(3), Some(9), 0).0, "codex");
        assert_eq!(low.said(opus, 20), "agent claude/claude-opus-5-6; under 20% left, claude/claude-sonnet-5-6");
        let random = Rule { take: By::Random, low: Some("claude/a | codex/b".into()), cutoff: None };
        let said =
            "agent picked at each run: at random, of those with 15% left or more; under 15% left, claude/a or codex/b";
        assert_eq!(random.said(BOTH, 15), said);
        assert!(low.chooses(Some(opus)) && !Rule::default().chooses(Some(opus)) && !low.chooses(None));
    }

    #[test]
    fn at_random_each_with_room_runs_about_as_often_and_none_under_the_cutoff() {
        let rule = Rule { take: By::Random, ..Rule::default() };
        // Seeds as a cron's: whole minutes.
        let claude = (0..1_000).filter(|n| pick(&rule, BOTH, Some(20), Some(90), n * 60_000).0 == "claude").count();
        assert!((400..600).contains(&claude), "{claude}");
        assert!((0..100).all(|seed| pick(&rule, BOTH, Some(14), Some(90), seed).0 == "codex"));
        let first = Rule { take: By::First, ..Rule::default() };
        assert_eq!(pick(&first, BOTH, Some(15), Some(90), 0).0, "claude");
        assert_eq!(pick(&first, BOTH, Some(14), Some(90), 0).0, "codex");
    }

    #[test]
    fn a_candidate_no_runner_takes_is_passed_over() {
        let left = |_| Some(50);
        let pick = |models| Rule::default().pick(models, CUTOFF, runner, left, 0).map(|pick| pick.model);
        assert_eq!(pick("investigate | codex/gpt-6-astra").as_deref(), Some("codex/gpt-6-astra"));
        assert_eq!(pick("investigate | nope"), None);
        let low = Rule { low: Some("claude/claude-sonnet-5-6".into()), ..Rule::default() };
        assert_eq!(low.pick("investigate", CUTOFF, runner, left, 0), None, "no step down from no model");
    }

    #[test]
    fn a_reading_is_asked_for_waited_for_and_kept_a_while() {
        let mut usage = Usage::default();
        assert_eq!(usage.step(Codex, 5), Step::Ask);
        let ask = usage.asking(&[Codex], 5);
        assert_eq!(usage.step(Codex, 6), Step::Wait(5 + WAIT_MS));
        assert_eq!(usage.step(Codex, 5 + WAIT_MS), Step::Ready, "in vain: no more waiting");
        assert_eq!(usage.step(Claude, 6), Step::Ask, "each runner its own");
        usage.answered(ask + 1, vec![(Codex, 1, None)], 7);
        assert_eq!(usage.left(Codex, 7), None, "another ask's");
        usage.answered(ask, vec![(Codex, 72, None), (Claude, 9, None)], 7);
        assert_eq!([usage.left(Codex, 8), usage.left(Claude, 8)], [Some(72), None], "one not asked");
        let stale = 7 + FRESH_MS;
        assert_eq!([usage.step(Codex, 8), usage.step(Codex, stale)], [Step::Ready, Step::Ask]);
        // A read that fails keeps the last one, for a while.
        let ask = usage.asking(&[Codex], stale);
        usage.answered(ask, Vec::new(), stale + 1);
        assert_eq!((usage.step(Codex, stale + 1), usage.left(Codex, stale + 1)), (Step::Ready, Some(72)));
        assert_eq!(usage.left(Codex, 7 + KNOWN_MS), None);
    }

    #[test]
    fn a_reading_ends_as_its_window_starts_again_and_with_what_said_it() {
        let mut usage = Usage::default();
        let ask = usage.asking(&[Claude], 0);
        usage.answered(ask, vec![(Claude, 3, Some(500))], 1);
        assert_eq!((usage.step(Claude, 499), usage.left(Claude, 499)), (Step::Ready, Some(3)));
        assert_eq!((usage.step(Claude, 500), usage.left(Claude, 500)), (Step::Ask, None));
        let ask = usage.asking(&[Claude], 600);
        usage.forget();
        usage.answered(ask, vec![(Claude, 90, None)], 601);
        assert_eq!((usage.step(Claude, 602), usage.left(Claude, 602)), (Step::Ask, None), "the old command's");
    }
}
