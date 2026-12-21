//! `ottospace-worker`: a remote worker (`docs/ai/remote-workers/plan.md`). It dials a paired main
//! (it opens no port), runs that main's jobs with the runner CLIs here, under a policy only this
//! machine's user changes. macOS and Windows.
//!
//! ```text
//! ottospace-worker pair <host:port>   make and show the code, pair with the main there
//! ottospace-worker run                dial every paired main and run their jobs
//! ottospace-worker status             mains and jobs
//! ottospace-worker stop <job> | --all end a job's every process
//! ottospace-worker forget <main>      remove a main (its name, or `fp:<fingerprint>` from `status`): its pin, jobs, approvals
//! ottospace-worker login <runner>     sign the runner in on its own (else jobs use the user's sign-in)
//! ottospace-worker policy [<file>]    show the policy, or replace it from a JSON file
//! ottospace-worker start-at-login [on|off]  start `run` at the user's login (a LaunchAgent), or say whether it does
//! ```

#[cfg(any(target_os = "macos", windows))]
mod autostart;
#[cfg(any(target_os = "macos", windows))]
mod client;
#[cfg(any(target_os = "macos", windows))]
mod control;
#[cfg(any(target_os = "macos", windows))]
mod convert;
#[cfg(target_os = "macos")]
mod guard;
#[cfg(any(target_os = "macos", windows))]
mod home;
#[cfg(any(target_os = "macos", windows))]
mod journal;
#[cfg(any(target_os = "macos", windows))]
mod keys;
#[cfg(any(target_os = "macos", windows))]
mod pair;
#[cfg(any(target_os = "macos", windows))]
mod paths;
#[cfg(windows)]
mod pipe;
#[cfg(any(target_os = "macos", windows))]
mod run;
#[cfg(any(target_os = "macos", windows))]
#[cfg_attr(windows, path = "screen_windows.rs")]
mod screen;
#[cfg(any(target_os = "macos", windows))]
mod signin;
#[cfg(target_os = "macos")]
mod tree;
#[cfg(windows)]
mod win;

#[cfg(any(target_os = "macos", windows))]
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args.as_slice() {
        #[cfg(target_os = "macos")]
        ["guard", "--", program, rest @ ..] => guard::guard(program, rest),
        ["pair", addr] => home::Home::find().and_then(|home| pair::pair(&home, addr)),
        ["run"] => home::Home::find().and_then(|home| run::run(&home)),
        ["status"] => home::Home::find().and_then(|home| control::status(&home)),
        ["stop", "--all"] => home::Home::find().and_then(|home| control::stop(&home, None)),
        ["stop", job] => home::Home::find().and_then(|home| control::stop(&home, Some(job))),
        ["login", name] => home::Home::find().and_then(|home| run::login(&home, name)),
        ["forget", main] => home::Home::find().and_then(|home| control::forget(&home, main)),
        ["policy"] => home::Home::find().and_then(|home| control::policy(&home, None)),
        ["policy", file] => home::Home::find().and_then(|home| control::policy(&home, Some(file))),
        ["start-at-login"] => home::Home::find().and_then(|home| autostart::command(&home, None)),
        ["start-at-login", on] => home::Home::find().and_then(|home| autostart::command(&home, Some(on))),
        _ => Err("usage: ottospace-worker pair <host:port> | run | status | stop <job>|--all | forget <name>|fp:<fingerprint> | login <runner> | policy [<file>] | start-at-login [on|off]".into()),
    };
    if let Err(why) = result {
        eprintln!("ottospace-worker: {why}");
        std::process::exit(2);
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
fn main() {
    eprintln!("ottospace-worker: macOS and Windows only for now");
    std::process::exit(2);
}
