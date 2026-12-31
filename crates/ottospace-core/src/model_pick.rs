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

    fn said(self) -> &'static str {
        match self {
            By::MostLeft => "most usage left",
            By::Random => "at random",
            By::First => "first with room",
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

    /// The rule in words, a hover's: `most usage left; under 15% left, claude/claude-sonnet-5-6`.
    pub fn said(&self, cutoff: u8) -> String {
        let cutoff = self.cutoff.unwrap_or(cutoff);
        let low = self.low.as_deref().map(|low| format!("; under {cutoff}% left, {low}"));
        format!("{}{}", self.take.said(), low.unwrap_or_default())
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
        let roomy: Vec<_> = all.iter().filter(|(_, _, left)| left.is_none_or(|left| left >= cutoff)).cloned().collect();
        let low = self.low.as_deref().map(read).unwrap_or_default();
        let (from, by, note) = match (roomy.is_empty(), low.is_empty()) {
            (false, _) => (roomy, self.take, self.take.said().to_string()),
            (true, false) => (low, By::MostLeft, format!("model_low, the others under {cutoff}% left")),
            (true, true) => (all.clone(), By::MostLeft, format!("most usage left, all under {cutoff}%")),
        };
        let at = match by {
            By::First => 0,
            By::Random => (mix(seed) % from.len().max(1) as u64) as usize,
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

/// `seed` spread over all its bits (splitmix64): times a minute apart are no pattern.
fn mix(seed: u64) -> u64 {
    let z = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    let z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// What to do of the reading before a run picks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Fresh, or asked for in vain: pick.
    Ready,
    Ask,
    Wait,
}

/// Percent left of each runner's account, its fullest window's, as last read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Usage {
    left: BTreeMap<RunnerId, u8>,
    read: Option<u64>,
    asked: Option<u64>,
    /// The last ask's number: only its answer counts.
    pub ask: u64,
}

impl Usage {
    pub fn left(&self, runner: RunnerId, now: u64) -> Option<u8> {
        self.read.filter(|at| now.saturating_sub(*at) < KNOWN_MS)?;
        self.left.get(&runner).copied()
    }

    pub fn step(&self, now: u64) -> Step {
        let within = |at: Option<u64>, ms: u64| at.is_some_and(|at| now.saturating_sub(at) < ms);
        match () {
            _ if within(self.read, FRESH_MS) => Step::Ready,
            _ if within(self.asked, WAIT_MS) => Step::Wait,
            _ if within(self.asked, FRESH_MS) => Step::Ready,
            _ => Step::Ask,
        }
    }

    /// When `step` says `Ask` next, if nothing is read or asked before.
    pub fn stale_at(&self) -> u64 {
        self.read.max(self.asked).map_or(0, |at| at.saturating_add(FRESH_MS))
    }

    pub fn asking(&mut self, now: u64) -> u64 {
        self.asked = Some(now);
        self.ask += 1;
        self.ask
    }

    /// Ask `ask`'s answer; a runner with none is not known.
    pub fn answered(&mut self, ask: u64, left: Vec<(RunnerId, Option<u8>)>, now: u64) {
        if ask == self.ask && self.asked.is_some() {
            self.left = left.into_iter().filter_map(|(runner, left)| Some((runner, left?.min(100)))).collect();
            self.read = Some(now);
        }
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
        assert_eq!(low.said(20), "most usage left; under 20% left, claude/claude-sonnet-5-6");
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
    }

    #[test]
    fn a_reading_is_asked_for_waited_for_and_kept_a_while() {
        let mut usage = Usage::default();
        assert_eq!(usage.step(5), Step::Ask);
        let ask = usage.asking(5);
        assert_eq!([usage.step(6), usage.step(5 + WAIT_MS)], [Step::Wait, Step::Ready], "in vain: no more waiting");
        usage.answered(ask + 1, vec![(Codex, Some(1))], 7);
        assert_eq!(usage.left(Codex, 7), None, "another ask's");
        usage.answered(ask, vec![(Codex, Some(72)), (Claude, None)], 7);
        assert_eq!([usage.left(Codex, 8), usage.left(Claude, 8)], [Some(72), None]);
        assert_eq!([usage.step(8), usage.step(7 + FRESH_MS)], [Step::Ready, Step::Ask]);
        assert_eq!((usage.stale_at(), usage.left(Codex, 7 + KNOWN_MS)), (7 + FRESH_MS, None));
    }
}
