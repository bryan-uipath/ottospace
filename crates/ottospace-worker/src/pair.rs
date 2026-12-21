//! `ottospace-worker pair <host:port>` (plan §3), at the worker's own console: makes the code and
//! prints it (typed on the main), dials the main until its window takes the handshake, shows the
//! main's name and the six digits, and asks this console to Allow. The pin is written pending,
//! and active once the main says paired.

use std::io::{BufRead, Read, Write};
use std::net::TcpStream;
use std::time::Duration;

use ottospace_link::code::PairingCode;
use ottospace_link::frame::Decoder;
use ottospace_link::msg::WorkerHello;
use ottospace_link::pairing::{Notice, PinState, Step, WINDOW_MS, WorkerPairing};

use ottospace_worker_core::policy::{SHELL_BY_MAIN, SHELL_HERE};

use crate::home::{self, Home, Main};
use crate::keys::Store;

pub(crate) fn pair(home: &Home, addr: &str) -> Result<(), String> {
    let keys = Store::of(home).load(true)?;
    let policy = home.policy()?;
    let code = PairingCode::from_random(home::random());
    let made = home::now();
    println!("Pairing code: {code}");
    println!("Type it on the main (Add worker). This worker will allow:");
    for line in policy.lines() {
        println!("  {line}");
    }
    let _ = std::io::stdout().flush();
    let hello = WorkerHello {
        // A test run's made-up name: never the machine's in a picture.
        name: if Home::test_run() { "atlas".into() } else { hostname() },
        os: std::env::consts::OS.into(),
        arch: std::env::consts::ARCH.into(),
        policy: policy.lines(),
    };
    let stdin = std::io::stdin();
    while home::now() < made + WINDOW_MS {
        let Ok(mut stream) = TcpStream::connect(addr) else {
            std::thread::sleep(Duration::from_millis(300));
            continue;
        };
        let _ = stream.set_read_timeout(Some(Duration::from_millis(WINDOW_MS)));
        let (mut pairing, msg1) =
            WorkerPairing::start(&keys, &code, home::random(), home::random(), hello.clone(), made)
                .map_err(|e| format!("{e:?}"))?;
        if stream.write_all(&msg1).is_err() {
            continue;
        }
        match talk(&mut pairing, &mut stream, &mut stdin.lock(), home, addr, &hello.policy) {
            // The main had no window yet, or closed this try before the handshake passed.
            Ok(false) => std::thread::sleep(Duration::from_millis(300)),
            Ok(true) => return Ok(()),
            Err(why) => return Err(why),
        }
    }
    Err("the pairing window ran out: the code is spent, pair again".into())
}

/// Ok(true): paired. Ok(false): the connection ended before the handshake passed (try again).
fn talk(
    pairing: &mut WorkerPairing,
    stream: &mut TcpStream,
    console: &mut impl BufRead,
    home: &Home,
    addr: &str,
    shown: &[String],
) -> Result<bool, String> {
    let mut decoder = Decoder::default();
    let mut buf = vec![0u8; 65_536];
    let (mut shook, mut main_name) = (false, String::new());
    loop {
        let n = match stream.read(&mut buf) {
            Ok(0) | Err(_) if !shook => return Ok(false),
            Ok(0) | Err(_) => return Err("the main closed the pairing".into()),
            Ok(n) => n,
        };
        for frame in decoder.push(&buf[..n]).map_err(|e| format!("{e:?}"))? {
            let step = pairing.read(&frame, home::now()).map_err(|e| format!("pairing failed: {e:?}"))?;
            shook = true;
            let mut steps = vec![step];
            while let Some(Step { send, notice }) = steps.pop() {
                stream.write_all(&send).map_err(|e| e.to_string())?;
                match notice {
                    None => {}
                    Some(Notice::Main { digits, name }) => {
                        // Names are how a person picks a main: one each, never like a key.
                        if !home::name_ok(&name) {
                            let _ = stream.write_all(&pairing.reject());
                            return Err(format!(
                                "the main's name {name:?} could read as a key (`:`, or hex of a key's length): rename it; the code is spent"
                            ));
                        }
                        if let Some(m) = home.mains()?.into_iter().find(|m| m.name == name) {
                            let _ = stream.write_all(&pairing.reject());
                            let print = home::fingerprint(&m.pin.peer);
                            return Err(format!(
                                "a main named {name} is paired already ({print}): forget it first, or rename this one; the code is spent"
                            ));
                        }
                        println!("Main: {name}");
                        println!("Digits: {digits}  (the main shows the same six?)");
                        print!("Allow? [y/N] ");
                        let _ = std::io::stdout().flush();
                        let mut answer = String::new();
                        console.read_line(&mut answer).map_err(|e| e.to_string())?;
                        if !answer.trim().eq_ignore_ascii_case("y") {
                            let _ = stream.write_all(&pairing.reject());
                            return Err("rejected: the code is spent".into());
                        }
                        if !agreed(&home.policy()?.lines(), shown) {
                            let _ = stream.write_all(&pairing.reject());
                            return Err("the policy changed while pairing: pair again; the code is spent".into());
                        }
                        main_name = name;
                        steps.push(pairing.allow(home::now()).map_err(|e| format!("{e:?}"))?);
                    }
                    Some(Notice::Commit(pin)) => {
                        // Checked again under the lock: a main of this name paired meanwhile.
                        let entry = Main { name: main_name.clone(), addr: addr.into(), pin };
                        let saved = home.edit_mains(|mains| {
                            if mains.iter().any(|m| m.name == entry.name && m.pin.peer != entry.pin.peer) {
                                return Err(format!("a main named {} paired meanwhile", entry.name));
                            }
                            mains.retain(|m| m.pin.peer != entry.pin.peer);
                            mains.push(entry);
                            Ok(())
                        });
                        if let Err(e) = saved {
                            let _ = stream.write_all(&pairing.reject());
                            return Err(format!("{e}; the code is spent"));
                        }
                        steps.push(pairing.committed().map_err(|e| format!("{e:?}"))?);
                    }
                    Some(Notice::Paired) => {
                        // The main's pin is active: so is ours, never lapsing as an unfinished pairing.
                        let saved = home.edit_mains(|mains| {
                            mains
                                .iter_mut()
                                .filter(|m| m.name == main_name)
                                .for_each(|m| m.pin.state = PinState::Active);
                            Ok(())
                        });
                        if let Err(e) = saved {
                            eprintln!("mains.json: {e}: the first run makes it active");
                        }
                        println!("Paired with {main_name}. A running worker dials it now; else: ottospace-worker run");
                        return Ok(true);
                    }
                    Some(Notice::Worker { .. } | Notice::Allowed) => return Err("a main's notice on the worker".into()),
                }
            }
        }
    }
}

#[cfg(windows)]
fn hostname() -> String {
    std::env::var("COMPUTERNAME").ok().filter(|n| !n.is_empty()).unwrap_or_else(|| "worker".into())
}

#[cfg(unix)]
fn hostname() -> String {
    let mut buf = [0u8; 256];
    // SAFETY: the buffer and its length.
    let ok = unsafe { libc::gethostname(buf.as_mut_ptr().cast(), buf.len()) } == 0;
    let end = buf.iter().position(|b| *b == 0).unwrap_or(0);
    if ok { String::from_utf8_lossy(&buf[..end]).into_owned() } else { "worker".into() }
}

/// Allowed under the lines shown: a policy widened since is not what was agreed. The box
/// unchecked at Allow (the main no longer approves commands) is narrower, not wider.
fn agreed(now: &[String], shown: &[String]) -> bool {
    let unchecked = |l: &String| l == SHELL_HERE && shown.iter().any(|s| s == SHELL_BY_MAIN);
    now.iter().all(|l| shown.contains(l) || unchecked(l))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allow_takes_the_policy_shown_or_the_box_unchecked() {
        let shown: Vec<String> = ["no folders", SHELL_BY_MAIN, "network: on"].map(String::from).into();
        assert!(agreed(&shown, &shown));
        let here: Vec<String> = ["no folders", SHELL_HERE, "network: on"].map(String::from).into();
        assert!(agreed(&here, &shown), "unchecked: narrower");
        assert!(!agreed(&shown, &here), "checked since: wider");
        let wider: Vec<String> = ["folder app: /a (read and write)", SHELL_BY_MAIN].map(String::from).into();
        assert!(!agreed(&wider, &shown));
    }
}
