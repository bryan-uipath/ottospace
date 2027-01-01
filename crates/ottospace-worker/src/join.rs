//! `join` and `carry`: a main that made this machine (a provider's VM, plan §9) and reaches it over SSH as
//! its user. SSH proved both ends, so no code or digits: `join` writes the main's pin and prints this
//! worker's key; `carry` says where that main listens for as long as its SSH session lasts. Each
//! reads one JSON line on its stdin, never an argument.

use std::collections::BTreeMap;
use std::io::{BufRead, Read};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use ottospace_core::workers::{Access, HOME_ALIAS};
use ottospace_link::Key;
use ottospace_link::pairing::{Pin, PinState};
use ottospace_worker_core::policy::{Folder, Policy, alias_for, hex};
use serde::Deserialize;

use crate::control;
use crate::home::{self, Home, Main};
use crate::keys::Store;

/// The most folders shared: a hello's (`MAX_ALIASES`).
pub(crate) const MOST: usize = 64;

#[derive(Deserialize)]
struct Join {
    main: Key,
    name: String,
    /// A new pairing's id, the main's own random bytes: both pins hold it.
    pairing: Key,
}

#[derive(Deserialize)]
struct Carry {
    main: Key,
    /// The SSH forward's end here: loopback alone.
    addr: SocketAddr,
}

pub(crate) fn line<T: serde::de::DeserializeOwned>(from: &mut impl BufRead) -> Result<T, String> {
    let mut line = String::new();
    from.take(4096).read_line(&mut line).map_err(|e| e.to_string())?;
    serde_json::from_str(&line).map_err(|e| format!("not what a main sends: {e}"))
}

/// Pins the main, shares this user's repositories, and prints `{"key", "pairing", "os",
/// "arch"}`. Again (an update, a new repository): the same key and pairing.
pub(crate) fn join(home: &Home) -> Result<(), String> {
    let ask: Join = line(&mut std::io::stdin().lock())?;
    let keys = Store::of(home).load(true)?;
    // Its service is started again next: a job would end.
    if let Some(state) = control::state(home)
        && state.jobs.iter().any(|j| j.running)
    {
        return Err("a task runs there: set it up again once it is done".into());
    }
    share(home)?;
    // This user's own SSH: this main may start a task with more than its runner has here. Said not to: still not.
    raise(home, |raises| {
        raises.entry(hex(&ask.main)).or_insert(true);
    })?;
    let mut pairing = ask.pairing;
    home.edit_mains(|mains| {
        // Paired already: that pairing stays, as a running worker may dial with it at any time and the
        // main would refuse another.
        if let Some(m) = mains.iter_mut().find(|m| m.pin.peer == ask.main) {
            m.pin.state = PinState::Active;
            pairing = m.pin.pairing;
            return Ok(());
        }
        let name = free_name(&ask.name, mains)?;
        let pin = Pin { peer: ask.main, pairing: ask.pairing, state: PinState::Active, written: home::now() };
        // Until `carry` says where: nothing listens at port 0.
        mains.push(Main { name, addr: "127.0.0.1:0".into(), others: Vec::new(), pin });
        Ok(())
    })?;
    let said = serde_json::json!({
        "key": keys.public(),
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "pairing": pairing,
    });
    println!("{said}");
    Ok(())
}

/// `name`, else `name-2`…: two mains on one Mac (a test's beside the user's) share its host name.
fn free_name(name: &str, mains: &[Main]) -> Result<String, String> {
    if !home::name_ok(name) {
        return Err(format!("the main's name {name:?} could read as a key"));
    }
    let free = |n: &String| !mains.iter().any(|m| m.name == *n);
    let names = std::iter::once(name.to_string()).chain((2..).map(|n| format!("{name}-{n}")));
    names.take(MOST).find(free).ok_or_else(|| "too many mains of that name".into())
}

/// Where the main listens, until stdin ends: its SSH session's end. A running worker dials it.
pub(crate) fn carry(home: &Home) -> Result<(), String> {
    let mut stdin = std::io::stdin().lock();
    let ask: Carry = line(&mut stdin)?;
    if !ask.addr.ip().is_loopback() {
        return Err(format!("{}: only an address of this machine's own", ask.addr));
    }
    home.edit_mains(|mains| match mains.iter_mut().find(|m| m.pin.peer == ask.main) {
        Some(m) => {
            m.addr = ask.addr.to_string();
            Ok(())
        }
        None => Err("this main is not paired here".into()),
    })?;
    println!("carrying");
    std::io::copy(&mut stdin, &mut std::io::sink()).map(drop).map_err(|e| e.to_string())
}

/// This user's own home folder: all *Full access* names.
pub(crate) fn whole() -> Result<Folder, String> {
    let path = std::env::home_dir().and_then(|d| crate::paths::folder(d.to_str()?));
    let path = path.ok_or("this user's home folder is unknown")?;
    Ok(Folder { alias: HOME_ALIAS.into(), path, write: true, bypass: false })
}

/// What the runner `name` does here unasked: `ask` (nothing), `auto` (what it judges safe) or `full` (what this
/// user can).
pub(crate) fn access(home: &Home, to: &str, name: &str) -> Result<(), String> {
    let level = Access::named(to).ok_or("access is ask, auto or full")?;
    let runner = crate::run::runner(name).ok_or_else(|| format!("{name}: not a runner the worker can confine"))?;
    if level == Access::Auto && runner.spec().confined.is_none_or(|c| !c.has_auto()) {
        return Err(format!("{name} has no auto mode here"));
    }
    let mut policy = control::current(home)?;
    if policy.level(name) == level {
        return Ok(());
    }
    let rev = policy.rev;
    policy.set_level(name, level, whole()?);
    control::replace(home, policy, Some(rev)).map(drop)
}

/// `access tasks on|off`: whether the mains paired here may give a job more than its runner's level.
pub(crate) fn tasks(home: &Home, on: bool) -> Result<(), String> {
    let mains: Vec<Key> = home.mains()?.iter().map(|m| m.pin.peer).collect();
    if mains.is_empty() {
        return Err("no Mac is paired here".into());
    }
    raise(home, |raises| raises.extend(mains.iter().map(|main| (hex(main), on))))
}

/// `Policy::raises` changed.
pub(crate) fn raise(home: &Home, edit: impl FnOnce(&mut BTreeMap<String, bool>)) -> Result<(), String> {
    let mut policy = control::current(home)?;
    // The file's: an older worker still running does not say them, a main said not to among them.
    let (rev, was, saved) = (policy.rev, std::mem::take(&mut policy.raises), home.policy()?.raises);
    let mut raises = saved.clone();
    edit(&mut raises);
    if raises == was && raises == saved {
        return Ok(());
    }
    policy.raises = raises.clone();
    control::replace(home, policy, Some(rev))?;
    // An older worker, running until it is started again next, saves what it knows alone.
    let mut kept = home.policy()?;
    if kept.raises != raises {
        kept.raises = raises;
        home.save_policy(&kept)?;
    }
    Ok(())
}

/// This user's repositories added to the policy.
fn share(home: &Home) -> Result<(), String> {
    widen(home, std::env::home_dir().map(|dir| repositories(&dir)).unwrap_or_default()).map(drop)
}

/// One more, just cloned: what the user took out of the policy stays out.
pub(crate) fn grant(home: &Home, path: String) -> Result<(), String> {
    // Another change may come between its reading and its writing: again.
    let more = || widen(home, vec![path.clone()]);
    let policy = more().or_else(|_| more()).or_else(|_| more())?;
    policy.folders.iter().any(|f| f.path == path).then_some(()).ok_or_else(|| "no room in its policy".into())
}

fn widen(home: &Home, found: Vec<String>) -> Result<Policy, String> {
    let mut policy = control::current(home)?;
    let (before, rev) = (policy.folders.clone(), policy.rev);
    // One gone since: a policy naming it is refused, and its alias is free.
    policy.folders.retain(|f| Path::new(&f.path).is_dir());
    add(&mut policy, found.into_iter().filter(|p| home.may_grant(p)));
    if policy.folders != before {
        control::replace(home, policy.clone(), Some(rev))?;
    }
    Ok(policy)
}

fn add(policy: &mut Policy, found: impl Iterator<Item = String>) {
    for path in found {
        if policy.folders.len() < MOST && !policy.folders.iter().any(|f| f.path == path) {
            let alias = alias_for(Path::new(&path), &policy.folders);
            policy.folders.push(Folder { alias, path, write: true, bypass: false });
        }
    }
}

/// The git repositories in `dir` and in its folders (`~/app`, `~/workspace/app`), hidden ones and
/// links aside, by name.
fn repositories(dir: &Path) -> Vec<String> {
    let folders = |dir: &Path| -> Vec<PathBuf> {
        let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()) && !e.file_name().to_string_lossy().starts_with('.'))
            .map(|e| e.path())
            .collect();
        found.sort();
        found
    };
    let is_repo = |p: &PathBuf| p.join(".git").exists();
    let (mut repos, others): (Vec<PathBuf>, Vec<PathBuf>) = folders(dir).into_iter().partition(is_repo);
    repos.extend(others.iter().flat_map(|p| folders(p)).filter(is_repo));
    repos.iter().filter_map(|p| crate::paths::folder(p.to_str()?)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_repositories_shared_are_the_users_own_each_by_its_name() {
        let dir =
            crate::paths::Scratch(std::env::temp_dir().join(format!("ottospace-worker-join-{}", std::process::id())));
        for repo in ["app", "workspace/web", "workspace/app", ".hidden/secret", "a/b/deep"] {
            std::fs::create_dir_all(dir.0.join(repo).join(".git")).unwrap();
        }
        std::fs::create_dir_all(dir.0.join("Documents")).unwrap();
        let mut policy = Policy::default();
        add(&mut policy, repositories(&dir.0).into_iter());
        let aliases = |p: &Policy| p.folders.iter().map(|f| f.alias.clone()).collect::<Vec<_>>();
        assert_eq!(aliases(&policy), ["app", "app-2", "web"]);
        assert!(policy.folders.iter().all(|f| f.write && !f.bypass));
        add(&mut policy, repositories(&dir.0).into_iter());
        assert_eq!(policy.folders.len(), 3, "again: none twice");
    }

    #[test]
    fn a_second_main_of_one_name_is_told_apart() {
        let pin = Pin { peer: [1; 32], pairing: [2; 32], state: PinState::Active, written: 0 };
        let mains = [Main { name: "mac".into(), addr: String::new(), others: Vec::new(), pin }];
        assert_eq!(free_name("mac", &mains).as_deref(), Ok("mac-2"));
        assert_eq!(free_name("mini", &mains).as_deref(), Ok("mini"));
        assert!(free_name("fp:00", &[]).is_err());
    }
}
