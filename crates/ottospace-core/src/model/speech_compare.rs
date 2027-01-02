//! Compare Speech Engines (`speech_compare::Compare`) in the model: who has the microphone, and when it ends.

use super::{Effect, Model};
use crate::speech_compare::{Act, Compare, DICTATING, Do};

impl Model {
    pub(crate) fn speech_compare_act(&mut self, act: Act, effects: &mut Vec<Effect>) {
        match (act, &mut self.speech_compare) {
            (Act::Open { rows }, None) => {
                self.leave(effects);
                self.speech_compare = Some(Compare::new(rows));
            }
            (Act::Close, Some(_)) => {
                self.speech_compare = None;
                effects.push(Effect::SpeechCompare(Do::End));
            }
            (Act::Talk { .. }, Some(on)) if self.dictation.is_some() && on.mic == crate::speech_compare::Mic::Off => {
                effects.push(Effect::Notice { text: DICTATING.into() });
            }
            (act, Some(on)) => effects.extend(on.act(act).map(Effect::SpeechCompare)),
            (_, None) => {}
        }
    }

    /// After each step: dictation started takes the microphone, and the Curtain closes it.
    pub(super) fn settle_speech_compare(&mut self, effects: &mut Vec<Effect>) {
        if self.curtain.is_some() {
            self.speech_compare_act(Act::Close, effects);
        }
        if self.dictation.is_some()
            && let Some(on) = &mut self.speech_compare
        {
            effects.extend(on.stop().map(Effect::SpeechCompare));
        }
    }
}
