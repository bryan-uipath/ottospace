//! Taloplex's own file (`config.builtins.ts`) from a checkout of Taloplex in place of the app's, so a change to it is
//! tried with no build and no restart. It runs as the user, so only on their yes: to its text as it is, or to each
//! save too. What ran before stays until the new text has registered without an error. Design:
//! `docs/ai/config-ts/foundation.md`.

use super::config_ts::{Registered, Step, changes, counted};
use super::{Confirm, Effect, Model};
use crate::ax::truncate;
use crate::spoken::one_line;

/// Where a checkout has it.
pub const FOLDER: &str = "crates/ottospace/assets/config-ts";
/// Whose failure a card says: not the app's own file's.
pub const FAILED: &str = "config.builtins.ts of a checkout";

/// The one the user turned on, as last read. A hash is of all its files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checkout {
    pub folder: String,
    /// Its text as it is; none: it went, or cannot be read.
    pub now: Option<String>,
    /// The text kept: the one they said yes to or, with `each_save`, the last that ran.
    pub on: String,
    pub each_save: bool,
}

impl Checkout {
    /// The text that should run.
    fn wants(&self) -> &str {
        self.now.as_deref().filter(|_| self.each_save).unwrap_or(&self.on)
    }
}

#[derive(Debug, Default)]
pub(crate) struct OwnCheckout {
    pub(super) read: Option<Checkout>,
    /// The user's last choice was not read back yet: until then nothing is tried.
    unread: bool,
    /// The text whose commands are there; none: the app's own.
    pub(super) runs: Option<String>,
    /// The one that runs now for what it registers: what any other says is dropped.
    waits: Option<Option<String>>,
    /// The one last given to run: once, until a save.
    tried: Option<Option<String>>,
    /// The text kept was given to run since the yes, or since Taloplex started.
    kept_tried: bool,
    /// The user has just said yes: what comes of it is told.
    asked: bool,
    /// It was told that the checkout's text is another than the one on.
    told: bool,
}

impl OwnCheckout {
    /// The user chose anew: what was read or runs of the choice before counts no more. What is there stays until the new one runs.
    fn forget(&mut self) {
        *self = Self { runs: self.runs.take(), unread: true, ..Self::default() };
    }

    fn wants(&self) -> Option<&str> {
        self.read.as_ref().map(Checkout::wants)
    }

    /// Whether the user's yes is to the text `of`, or it is the app's own.
    pub(super) fn lets(&self, of: Option<&str>) -> bool {
        of.is_none() || self.wants() == of || self.read.as_ref().is_some_and(|read| Some(read.on.as_str()) == of)
    }

    /// The text to run now, if another than what does: the one kept first, as the save since may fail.
    fn next(&mut self) -> Option<Option<String>> {
        if self.unread || self.waits.is_some() {
            return None;
        }
        let kept = self.read.as_ref().filter(|_| self.runs.is_none() && !self.kept_tried).map(|read| read.on.clone());
        self.kept_tried |= kept.is_some();
        let next = kept.or_else(|| self.wants().map(String::from));
        (next != self.runs && self.tried.as_ref() != Some(&next)).then_some(next)
    }
}

impl Model {
    /// Whether each save runs, and whether the checkout's text, as last read, is what runs. None: the app's own does.
    pub fn own_checkout(&self) -> Option<(bool, bool)> {
        let own = &self.own_checkout;
        own.read.as_ref().map(|of| (of.each_save, of.now.is_some() && of.now == own.runs))
    }

    pub(super) fn checkout_step(&mut self, step: Step, effects: &mut Vec<Effect>) {
        match step {
            Step::CheckoutAsk { folder, hash } => {
                // The question is ottospace's own UI: a live window would cover it.
                self.leave(effects);
                self.confirm = Some(Confirm { checkout: Some((folder, hash)), ..Confirm::default() });
            }
            Step::CheckoutEachSave => self.checkout_yes(true, effects),
            Step::CheckoutOff => {
                // Also of a yes not read back yet: what runs of it is heard no more.
                self.own_checkout.forget();
                effects.push(Effect::ConfigTsCheckoutOff);
                effects.push(Effect::Notice { text: "Taloplex's own built-ins are on".into() });
            }
            Step::CheckoutRead { checkout, saved } => {
                let own = &mut self.own_checkout;
                (own.read, own.unread) = (checkout, false);
                own.tried.take_if(|_| saved);
                let other = own
                    .read
                    .as_ref()
                    .is_some_and(|of| !of.each_save && of.now.as_ref().is_some_and(|now| *now != of.on));
                if other && !own.told {
                    let text = "The checkout's built-ins changed: run them from ⌘⇧P, Built-ins From This Checkout";
                    effects.push(Effect::Told { text: text.into() });
                }
                own.told = other;
                self.checkout_try(effects);
            }
            _ => {}
        }
    }

    /// Yes to "Run the built-ins of this checkout?".
    pub(super) fn checkout_yes(&mut self, each_save: bool, effects: &mut Vec<Effect>) {
        if let Some((folder, hash)) = self.confirm.take_if(|c| c.checkout.is_some()).and_then(|c| c.checkout) {
            self.own_checkout.forget();
            self.own_checkout.asked = true;
            effects.push(Effect::ConfigTsCheckoutOn { folder, hash, each_save });
        }
    }

    /// Runs what is wanted and was not tried yet.
    pub(super) fn checkout_try(&mut self, effects: &mut Vec<Effect>) {
        if let Some(hash) = self.own_checkout.next() {
            (self.own_checkout.tried, self.own_checkout.waits) = (Some(hash.clone()), Some(hash.clone()));
            effects.push(Effect::ConfigTsCheckoutRun { hash });
        }
    }

    /// Whether what the text `of` said still counts: one turned off or saved over since does not, nor the app's own,
    /// read as Taloplex starts, once a checkout's runs.
    pub(super) fn checkout_hears(&mut self, of: Option<&str>) -> bool {
        let own = &mut self.own_checkout;
        let waited = own.waits.take_if(|waits| waits.as_deref() == of).is_some();
        match of {
            Some(_) => waited && own.lets(of),
            None => own.read.is_none() || own.runs.is_none(),
        }
    }

    /// The text `of` registered `all`, in place of `was`.
    pub(super) fn checkout_runs(
        &mut self,
        of: Option<String>,
        was: &Registered,
        all: &Registered,
        effects: &mut Vec<Effect>,
    ) {
        let own = &mut self.own_checkout;
        if of.is_none() && own.runs.is_none() {
            return;
        }
        let asked = std::mem::take(&mut own.asked);
        if of.is_some() && asked {
            effects.push(Effect::Told { text: format!("The checkout's built-ins run: {}", counted(all)) });
        } else if of.is_some() && own.runs.is_some() {
            effects.push(Effect::Told { text: format!("Built-ins reloaded: {}", changes(was, all)) });
        }
        own.runs = of.clone();
        effects.push(Effect::ConfigTsCheckoutRuns { hash: of });
        // What the text before gave stays up until this one's is read.
        self.own_again(effects);
        self.items_again();
        self.own_layers_again(effects);
    }

    pub(super) fn checkout_failed(&mut self, why: &str, effects: &mut Vec<Effect>) {
        self.own_checkout.asked = false;
        let why = truncate(&one_line(why), super::config_ts::ERROR);
        let text = format!("The checkout's built-ins failed, those before still run: {why}");
        effects.push(Effect::ConfigTsFailed { title: Some(FAILED.into()), text });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::{Feature, Features};
    use crate::model::config_ts::{Own, USERS_ALONE};
    use crate::model::{Action, Origin};

    fn system(m: &mut Model, step: Step) -> Vec<Effect> {
        m.update(Action::ConfigTs(step).sent_by(Origin::System))
    }

    fn user(m: &mut Model, step: Step) -> Vec<Effect> {
        m.update(Action::ConfigTs(step).sent_by(Origin::User))
    }

    fn read(m: &mut Model, now: Option<&str>, on: &str, each_save: bool) -> Vec<Effect> {
        let checkout = Checkout { folder: "/code/app".into(), now: now.map(String::from), on: on.into(), each_save };
        system(m, Step::CheckoutRead { checkout: Some(checkout), saved: true })
    }

    fn said(m: &mut Model, of: Option<&str>, titles: Result<&[&str], &str>) -> Vec<Effect> {
        let own = |title: &&str| Own { title: title.to_string(), key: None };
        let said = titles.map(|all| Registered::from(all.iter().map(own).collect::<Vec<_>>()));
        system(m, Step::BuiltIn { of: of.map(String::from), said: said.map_err(String::from) })
    }

    fn titles(m: &Model) -> Vec<&str> {
        m.config_ts_built_in().map(|own| own.title.as_str()).collect()
    }

    fn run(hash: Option<&str>) -> Effect {
        Effect::ConfigTsCheckoutRun { hash: hash.map(String::from) }
    }

    fn runs(hash: Option<&str>) -> Effect {
        Effect::ConfigTsCheckoutRuns { hash: hash.map(String::from) }
    }

    fn ask() -> Step {
        Step::CheckoutAsk { folder: "/code/app".into(), hash: "a".into() }
    }

    #[test]
    fn a_checkouts_text_runs_on_the_users_yes_alone_and_as_it_was_then() {
        let mut m = Model::default();
        said(&mut m, None, Ok(&["Dock"]));
        for origin in [Origin::Socket, Origin::System] {
            for step in [ask(), Step::CheckoutEachSave, Step::CheckoutOff] {
                assert_eq!(m.refusal(&Action::ConfigTs(step), origin), Some(USERS_ALONE), "{origin:?}");
            }
        }
        user(&mut m, ask());
        assert_eq!(m.confirm.as_ref().map(|c| c.title()).as_deref(), Some("Run this checkout's built-ins?"));
        m.update(Action::QuitConfirm.sent_by(Origin::Socket));
        assert!(m.confirm.is_some(), "a client's yes is none");
        let on = Effect::ConfigTsCheckoutOn { folder: "/code/app".into(), hash: "a".into(), each_save: false };
        assert!(m.update(Action::QuitConfirm.sent_by(Origin::User)).contains(&on), "the least is the default");
        assert!(read(&mut m, Some("a"), "a", false).contains(&run(Some("a"))));
        assert_eq!(titles(&m), ["Dock"], "until it has run");
        assert!(said(&mut m, Some("a"), Ok(&["Dock", "New"])).contains(&runs(Some("a"))));
        assert_eq!((titles(&m), m.own_checkout()), (vec!["Dock", "New"], Some((false, true))));
        // Saved since: told once, and not run.
        let told = read(&mut m, Some("b"), "a", false);
        assert!(matches!(&told[..], [Effect::Told { .. }]), "{told:?}");
        assert_eq!(read(&mut m, Some("c"), "a", false), []);
        assert_eq!(m.own_checkout(), Some((false, false)));
        // The checkout went: what they said yes to goes on.
        assert_eq!(read(&mut m, None, "a", false), []);
    }

    #[test]
    fn each_save_runs_where_they_chose_it_and_one_that_fails_leaves_the_one_before() {
        let mut m = Model::default();
        said(&mut m, None, Ok(&["Dock"]));
        user(&mut m, ask());
        let on = Effect::ConfigTsCheckoutOn { folder: "/code/app".into(), hash: "a".into(), each_save: true };
        assert!(user(&mut m, Step::CheckoutEachSave).contains(&on) && m.confirm.is_none());
        read(&mut m, Some("a"), "a", true);
        said(&mut m, Some("a"), Ok(&["One"]));
        assert_eq!(read(&mut m, Some("b"), "a", true), [run(Some("b"))]);
        let failed = said(&mut m, Some("b"), Err("line 3: no"));
        assert!(matches!(&failed[..], [Effect::ConfigTsFailed { title: Some(of), .. }] if of == FAILED), "{failed:?}");
        assert_eq!((titles(&m), m.own_checkout()), (vec!["One"], Some((true, false))));
        // Saved twice: what the first says is dropped, and then the second runs.
        assert_eq!(read(&mut m, Some("c"), "a", true), [run(Some("c"))]);
        assert_eq!(read(&mut m, Some("d"), "a", true), [], "one at a time");
        assert_eq!(said(&mut m, Some("c"), Ok(&["C"])), [run(Some("d"))]);
        assert!(said(&mut m, Some("d"), Ok(&["D"])).contains(&runs(Some("d"))));
        assert_eq!(titles(&m), ["D"]);
        // Gone for a moment, as git changes branch: the last that ran stays.
        assert_eq!(read(&mut m, None, "d", true), []);
    }

    #[test]
    fn a_start_runs_the_text_kept_before_a_save_that_may_fail() {
        let mut m = Model::default();
        assert_eq!(read(&mut m, Some("broken"), "a", true), [run(Some("a"))]);
        let first = said(&mut m, Some("a"), Ok(&["One"]));
        assert!(first.contains(&runs(Some("a"))) && first.contains(&run(Some("broken"))), "{first:?}");
        said(&mut m, Some("broken"), Err("no"));
        assert_eq!(titles(&m), ["One"]);
        assert_eq!(read(&mut m, Some("broken"), "a", true), [run(Some("broken"))], "saved again");
    }

    #[test]
    fn a_slow_run_of_the_checkout_before_changes_nothing_once_another_has_the_yes() {
        let mut m = Model::default();
        read(&mut m, Some("a"), "a", true);
        said(&mut m, Some("a"), Ok(&["One"]));
        read(&mut m, Some("slow"), "a", true);
        user(&mut m, Step::CheckoutAsk { folder: "/code/b".into(), hash: "b".into() });
        m.update(Action::QuitConfirm.sent_by(Origin::User));
        assert_eq!(said(&mut m, Some("slow"), Ok(&["Slow"])), []);
        assert_eq!((titles(&m), m.own_checkout()), (vec!["One"], None), "until the new yes is read back");
        assert_eq!(read(&mut m, Some("b"), "b", false), [run(Some("b"))]);
    }

    #[test]
    fn off_or_the_flag_off_is_the_apps_own_again_and_a_late_start_changes_nothing() {
        let mut m = Model::default();
        // The app's own, slow to start, after the checkout's.
        read(&mut m, Some("a"), "a", true);
        said(&mut m, Some("a"), Ok(&["One"]));
        assert_eq!(said(&mut m, None, Ok(&["Dock"])), []);
        assert_eq!(titles(&m), ["One"]);
        assert!(user(&mut m, Step::CheckoutOff).contains(&Effect::ConfigTsCheckoutOff));
        assert_eq!(system(&mut m, Step::CheckoutRead { checkout: None, saved: false }), [run(None)]);
        assert!(said(&mut m, None, Ok(&["Dock"])).contains(&runs(None)));
        assert_eq!((titles(&m), m.own_checkout()), (vec!["Dock"], None));
        // Off before the yes was read back: it is taken back, and what runs of it changes nothing.
        user(&mut m, ask());
        m.update(Action::QuitConfirm.sent_by(Origin::User));
        assert!(user(&mut m, Step::CheckoutOff).contains(&Effect::ConfigTsCheckoutOff));
        assert_eq!(system(&mut m, Step::CheckoutRead { checkout: None, saved: false }), []);

        read(&mut m, Some("a"), "a", true);
        said(&mut m, Some("a"), Ok(&["One"]));
        let off = Features::default().with(Feature::ConfigTs, false);
        m.update(Action::SetFeatures { features: off }.sent_by(Origin::System));
        said(&mut m, None, Ok(&["Dock"]));
        assert_eq!(m.own_checkout(), None);
        m.update(
            Action::SetFeatures { features: Features::default().with(Feature::ConfigTs, true) }.sent_by(Origin::System),
        );
        assert_eq!(titles(&m), ["Dock"], "its text is the checkout's only once it is read again");
    }
}
