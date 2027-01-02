//! Keep awake (macOS): an asleep Mac takes no tasks, so while the worker runs and the Mac is on its
//! power adapter it does not sleep; its screen may still turn off and lock. On unless turned off
//! (`<home>/keep-awake`: `on` or `off`).

use std::process::{Child, Command, Stdio};
use std::time::Duration;

use crate::home::{self, Home};

const FILE: &str = "keep-awake";
/// How soon a running worker follows a change.
const EVERY: Duration = Duration::from_secs(2);

fn on(file: &std::path::Path) -> bool {
    std::fs::read_to_string(file).map_or(true, |choice| choice.trim() != "off")
}

/// `keep-awake [on|off]`: sets it, or prints which.
pub(crate) fn command(home: &Home, choice: Option<&str>) -> Result<(), String> {
    match choice {
        None => println!("{}", if on(&home.path(FILE)) { "on" } else { "off" }),
        Some(to @ ("on" | "off")) => {
            home::write_private(&home.path(FILE), to.as_bytes()).map_err(|e| e.to_string())?;
        }
        Some(other) => return Err(format!("keep-awake {other}: on or off")),
    }
    Ok(())
}

/// Holds it as chosen, on a thread, while this process lives.
pub(crate) fn keep(home: &Home) {
    // A test run keeps no one's Mac awake: only a stand-in it names.
    let program = match Home::test_run() {
        true => std::env::var_os("OTTOSPACE_CAFFEINATE"),
        false => Some("/usr/bin/caffeinate".into()),
    };
    let Some(program) = program else { return };
    let file = home.path(FILE);
    std::thread::spawn(move || {
        let (mut held, mut told) = (None::<Child>, false);
        loop {
            // Ended by itself (killed, say): held again.
            if held.as_mut().is_some_and(|child| !matches!(child.try_wait(), Ok(None))) {
                held = None;
            }
            match on(&file) {
                true if held.is_none() => {
                    // `-s`: no sleep, on the adapter alone. `-w`: over as the worker ends, however it does.
                    let mut caffeinate = Command::new(&program);
                    caffeinate.args(["-s", "-w", &std::process::id().to_string()]);
                    caffeinate.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
                    match caffeinate.spawn() {
                        Ok(child) => held = Some(child),
                        // Tried again each time, said once.
                        Err(e) if !told => {
                            told = true;
                            eprintln!("keep awake: {e}");
                        }
                        Err(_) => {}
                    }
                }
                true => {}
                false => {
                    if let Some(mut child) = held.take() {
                        let _ = child.kill();
                        let _ = child.wait();
                    }
                }
            }
            std::thread::sleep(EVERY);
        }
    });
}
