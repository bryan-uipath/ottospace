//! Stay awake, carried out (`docs/ai/awake.md`): the core's hold as power assertions, the power
//! source read for it, the user's pick written to settings. A test run holds none and reads
//! `OTTOSPACE_POWER` for the power source.

use gpui::{Context, Window};
use ottospace_core::awake::{Hold, Power, Saved};
use ottospace_core::settings::Settings;
use ottospace_core::{Action, Origin};

use crate::{Workspace, config};

/// What a test run says powers the Mac: `OTTOSPACE_POWER` (`{"source":"battery","level":15}`), else
/// the adapter and no battery.
fn test_power() -> (Power, Option<u8>) {
    #[derive(serde::Deserialize)]
    struct Fixture {
        source: Power,
        #[serde(default)]
        level: Option<u8>,
    }
    let read = std::env::var("OTTOSPACE_POWER").ok();
    read.and_then(|text| serde_json::from_str::<Fixture>(&text).ok())
        .map_or((Power::Adapter, None), |f| (f.source, f.level))
}

/// The settings' pick, for the core: what differs from what it holds. A timed On is kept while
/// the file still says Auto.
pub fn from_settings(settings: &Settings, awake: &ottospace_core::awake::Awake) -> Vec<Action> {
    let (mode, unlocked) = Saved::read(settings.awake, settings.awake_unlocked);
    let mut actions = Vec::new();
    if mode.saved() != awake.mode.saved() {
        actions.push(Action::Awake { mode });
    }
    if unlocked != awake.unlocked {
        actions.push(Action::AwakeUnlocked { on: unlocked });
    }
    actions
}

/// The power source at launch: a battery until it is read (`read_power`), so Auto holds nothing
/// before; in a test run, what `OTTOSPACE_POWER` says.
pub fn launch_power() -> (Power, Option<u8>) {
    match std::env::var_os("OTTOSPACE_E2E") {
        Some(_) => test_power(),
        None => (Power::Battery, None),
    }
}

impl Workspace {
    /// The model's hold carried out, if it differs from the one made: on `Effect::KeepAwake`, and
    /// about every 2 s, so a hold a step's dropped effects held, or IOKit refused, is made still.
    /// A test run holds none: it counts each.
    pub fn keep_awake(&mut self) {
        let want = self.model.awake.held;
        if want == self.awake_held {
            return;
        }
        if std::env::var_os("OTTOSPACE_E2E").is_some() {
            self.awake_holds += u64::from(want != Hold::None);
            self.awake_held = want;
            return;
        }
        self.awake = ottospace_mac::power::Keeper::hold(want);
        self.awake_held = self.awake.held();
    }

    /// `Effect::SaveAwake`: the user's pick, in the settings file.
    pub fn save_awake(&mut self, mode: Saved, unlocked: bool) {
        let saved = config::save_value("awake", &serde_json::json!(mode))
            .and_then(|()| config::save_value("awake_unlocked", &serde_json::json!(unlocked)));
        if let Err(why) = saved {
            self.broke(format!("{}{why}", Self::NOT_WRITTEN));
        }
    }

    /// The power source and the battery's charge, told to the core when `UsageReader` read a change.
    pub fn read_power(&mut self, window: &Window, cx: &mut Context<Self>) {
        let read = self.usage_reader.as_ref().and_then(|reader| reader.power.try_iter().last());
        if let Some((power, battery)) = read {
            drop(self.dispatch(Action::SetPower { power, battery }, Origin::System, window, cx));
        }
    }
}
