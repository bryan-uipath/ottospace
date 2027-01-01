//! `ottospace-worker`: a remote worker (`docs/ai/remote-workers/plan.md`). It dials a paired main
//! (it opens no port), runs that main's jobs with the runner CLIs here, under a policy only this
//! machine's user changes. macOS, Windows and Linux.
//!
//! ```text
//! ottospace-worker pair <host:port>   make and show the code, pair with the main there
//! ottospace-worker run                dial every paired main and run their jobs
//! ottospace-worker status             mains and jobs
//! ottospace-worker stop <job> | --all end a job's every process
//! ottospace-worker forget <main>      remove a main (its name, or `fp:<fingerprint>` from `status`): its pin, jobs, approvals
//! ottospace-worker address add|remove <main> <host:port>  where else a main is found: its address on another network
//! ottospace-worker login <runner>     sign the runner in on its own (else jobs use the user's sign-in)
//! ottospace-worker signed-in <runner> whether a job of it would start signed in: `signed-in:yes` or `signed-in:no`
//! ottospace-worker policy [<file>]    show the policy, or replace it from a JSON file
//! ottospace-worker access ask|auto|full [<runner>]  what a runner (Claude) does here unasked: nothing, what it judges safe, anything
//! ottospace-worker access tasks on|off    whether a paired Mac may start one task with more than its runner has here
//! ottospace-worker apps               the windows open here, and whether tasks may read their app (Windows)
//! ottospace-worker apps read <window> [<query>]  its controls, as a task's agent reads them
//! ottospace-worker apps allow|remove <app>  let tasks read an app (`uipath.studio.exe`), or no longer
//! ottospace-worker variables          the names of the variables every task here gets, never a value
//! ottospace-worker variables set      add or replace some: `NAME=value` lines (a `.env` file) on its stdin
//! ottospace-worker variables remove <name>... | --all
//! ottospace-worker join | carry        what a main that reaches this machine over SSH runs here (`join.rs`)
//! ottospace-worker start-at-login [on|off]  start `run` at the user's login (a LaunchAgent; Linux: a systemd user unit), or say whether it does
//! ```

mod apps;
mod attach;
mod autostart;
mod client;
mod clone;
mod control;
mod convert;
#[cfg(unix)]
mod guard;
mod home;
mod join;
mod journal;
mod keys;
mod load;
#[cfg(windows)]
mod look;
mod moves;
mod pair;
mod paths;
mod pictures;
#[cfg(windows)]
mod pipe;
mod query;
mod run;
#[cfg_attr(windows, path = "screen_windows.rs")]
#[cfg_attr(target_os = "linux", path = "screen_linux.rs")]
mod screen;
mod signin;
#[cfg(unix)]
mod tree;
#[cfg(windows)]
mod uia;
mod variables;
#[cfg(windows)]
mod win;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args.as_slice() {
        #[cfg(unix)]
        ["guard", "--", program, rest @ ..] => guard::guard(program, rest),
        ["pair", addr] => home::Home::find().and_then(|home| pair::pair(&home, addr)),
        ["join"] => home::Home::find().and_then(|home| join::join(&home)),
        ["clone"] => home::Home::find().and_then(|home| clone::clone(&home)),
        ["access", to] => home::Home::find().and_then(|home| join::access(&home, to, "claude")),
        ["access", "tasks", on @ ("on" | "off")] => {
            home::Home::find().and_then(|home| join::tasks(&home, *on == "on"))
        }
        ["access", to, runner] => home::Home::find().and_then(|home| join::access(&home, to, runner)),
        ["variables"] => home::Home::find().and_then(|home| variables::list(&home)),
        ["variables", "set"] => home::Home::find().and_then(|home| variables::set(&home)),
        ["variables", "remove", names @ ..] if !names.is_empty() => {
            home::Home::find().and_then(|home| variables::remove(&home, names))
        }
        ["carry"] => home::Home::find().and_then(|home| join::carry(&home)),
        ["run"] => home::Home::find().and_then(|home| run::run(&home)),
        ["status"] => home::Home::find().and_then(|home| control::status(&home)),
        ["stop", "--all"] => home::Home::find().and_then(|home| control::stop(&home, None)),
        ["stop", job] => home::Home::find().and_then(|home| control::stop(&home, Some(job))),
        ["address", verb @ ("add" | "remove"), main, addr] => {
            home::Home::find().and_then(|home| control::address(&home, main, addr, *verb == "add"))
        }
        ["login", name] => home::Home::find().and_then(|home| run::login(&home, name)),
        ["signed-in", name] => home::Home::find().and_then(|home| run::signed_in(&home, name)),
        ["forget", main] => home::Home::find().and_then(|home| control::forget(&home, main)),
        ["policy"] => home::Home::find().and_then(|home| control::policy(&home, None)),
        ["policy", file] => home::Home::find().and_then(|home| control::policy(&home, Some(file))),
        ["apps", args @ ..] => home::Home::find().and_then(|home| apps::command(&home, args)),
        ["start-at-login"] => home::Home::find().and_then(|home| autostart::command(&home, None)),
        ["start-at-login", on] => home::Home::find().and_then(|home| autostart::command(&home, Some(on))),
        _ => Err("usage: ottospace-worker pair <host:port> | run | status | stop <job>|--all | forget <name>|fp:<fingerprint> | address add|remove <main> <host:port> | login <runner> | signed-in <runner> | policy [<file>] | access ask|auto|full [<runner>] | access tasks on|off | apps [read <window> [<query>] | look <window> <file> [<query>] | allow <app> | remove <app>] | variables [set | remove <name>...|--all] | start-at-login [on|off]".into()),
    };
    if let Err(why) = result {
        eprintln!("ottospace-worker: {why}");
        std::process::exit(2);
    }
}
