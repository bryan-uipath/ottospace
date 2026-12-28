//! `dictation.pause_media`: what plays on this Mac paused while dictation's mic is open, then played
//! again. MediaRemote answers only Apple's own programs since macOS 15.4, so `/usr/bin/osascript` asks
//! it: no permission needed. Off, or in a test run with no stand-in (`OTTOSPACE_MEDIA`): nothing is asked.

use std::process::{Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::Duration;

/// A mic closed sooner paused nothing: Right ⌥ in a chord (⌥B) opens it for a moment.
const AFTER: Duration = Duration::from_millis(300);

/// Pauses only what plays, then waits for its stdin's end: the mic's close, or ottospace gone. Plays
/// it again only while the same app is still the one paused. Commands: 0 play, 1 pause, never the toggle (2).
const SCRIPT: &str = r#"
ObjC.import('Foundation');
function run() {
  if (!$.NSBundle.bundleWithPath('/System/Library/PrivateFrameworks/MediaRemote.framework').load) return;
  ObjC.bindFunction('MRMediaRemoteSendCommand', ['bool', ['int', 'id']]);
  const now = $.NSClassFromString('MRNowPlayingRequest');
  const playing = () => {
    const path = now.localNowPlayingPlayerPath;
    return { app: path.isNil() ? null : ObjC.unwrap(path.client.bundleIdentifier), on: now.localIsPlaying };
  };
  const was = playing();
  if (!was.on || !was.app || !$.MRMediaRemoteSendCommand(1, $())) return;
  let paused = false;
  for (let tries = 0; tries < 40 && !paused; tries++) {
    delay(0.05);
    paused = !playing().on;
  }
  $.NSFileHandle.fileHandleWithStandardInput.readDataToEndOfFile;
  const is = playing();
  if (paused && !is.on && is.app === was.app) $.MRMediaRemoteSendCommand(0, $());
}
"#;

/// Held while the mic is open; dropped, what it paused plays again.
pub(crate) struct Paused {
    _open: Sender<()>,
}

impl Paused {
    /// As the setting says; `None`: off, or a test run with no stand-in.
    pub(crate) fn start() -> Option<Self> {
        let on = crate::config::live().dictation.as_ref().is_some_and(|dictation| dictation.pause_media);
        on.then(player).flatten().map(|player| Self::after(AFTER, player))
    }

    fn after(wait: Duration, mut player: Command) -> Self {
        let (open, closed) = mpsc::channel::<()>();
        std::thread::spawn(move || {
            if closed.recv_timeout(wait) != Err(RecvTimeoutError::Timeout) {
                return;
            }
            let Ok(mut child) = player.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() else {
                return;
            };
            let _ = closed.recv();
            // `wait` closes its stdin first: the word to play again.
            let _ = child.wait();
        });
        Self { _open: open }
    }
}

fn player() -> Option<Command> {
    if std::env::var_os("OTTOSPACE_E2E").is_some() {
        return std::env::var_os("OTTOSPACE_MEDIA").map(Command::new);
    }
    let mut command = Command::new("/usr/bin/osascript");
    command.args(["-l", "JavaScript", "-e", SCRIPT]);
    Some(command)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;
    use std::time::Instant;

    /// A stand-in that writes `paused`, then `played` at its stdin's end, into `log`.
    fn stand_in(log: &std::path::Path) -> Command {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", r#"echo paused >> "$0"; cat > /dev/null; echo played >> "$0""#]).arg(log);
        command
    }

    fn read_until(log: &std::path::Path, want: &str) {
        let until = Instant::now() + Duration::from_secs(5);
        while std::fs::read_to_string(log).unwrap_or_default() != want {
            assert!(Instant::now() < until, "{:?}, not {want:?}", std::fs::read_to_string(log));
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn paused_while_held_and_played_again_when_dropped() {
        let file = Scratch::path(&format!("ottospace-dictate-media-held-{}", std::process::id()));
        let log = file.as_ref();
        let held = Paused::after(Duration::ZERO, stand_in(log));
        read_until(log, "paused\n");
        std::thread::sleep(Duration::from_millis(100));
        read_until(log, "paused\n");
        drop(held);
        read_until(log, "paused\nplayed\n");
    }

    #[test]
    fn a_mic_open_for_a_moment_pauses_nothing() {
        let file = Scratch::path(&format!("ottospace-dictate-media-moment-{}", std::process::id()));
        let log = file.as_ref();
        drop(Paused::after(Duration::from_millis(200), stand_in(log)));
        std::thread::sleep(Duration::from_millis(400));
        assert!(!log.exists());
    }
}
