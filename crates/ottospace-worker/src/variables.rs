//! `variables`: what this machine's user gives every task here in its environment (a feed's token, a tool's
//! sign-in). Values come on stdin and are kept as the worker's key is (`keys::Store`): in no argument, log,
//! journal or message to a main. A task started or resumed after a change has it; its agent can read them all.

use std::io::Read;

use ottospace_worker_core::variables::{self, MOST, Variable, same};

use crate::home::Home;
use crate::keys::Store;

/// Two changes at once: neither undoes the other.
const LOCK: &str = "variables.lock";

pub(crate) fn load(home: &Home) -> Result<Vec<Variable>, String> {
    match Store::variables(home).get()? {
        // Never the parser's own words: they could quote a value.
        Some(kept) => serde_json::from_slice(&kept)
            .map_err(|_| "what is kept cannot be read: `variables remove --all`, then set them again".into()),
        None => Ok(Vec::new()),
    }
}

fn save(home: &Home, all: &[Variable]) -> Result<(), String> {
    let kept = serde_json::to_vec(all).map_err(|_| "they could not be written".to_string())?;
    Store::variables(home).set(&kept)?;
    say(all);
    Ok(())
}

/// The names, one a line, marked: a login shell may say something first.
fn say(all: &[Variable]) {
    all.iter().for_each(|v| println!("variable:{}", v.name));
}

pub(crate) fn list(home: &Home) -> Result<(), String> {
    say(&load(home)?);
    Ok(())
}

pub(crate) fn set(home: &Home) -> Result<(), String> {
    let mut text = String::new();
    // Names, quotes and comments apart, no more than is kept.
    let most = 4 * MOST as u64;
    std::io::stdin().lock().take(most + 1).read_to_string(&mut text).map_err(|_| "its text could not be read")?;
    if text.len() as u64 > most {
        return Err("the text is too long".into());
    }
    let new = variables::parse(&text)?;
    if new.is_empty() {
        return Err("no NAME=value in it".into());
    }
    let _held = home.hold(LOCK)?;
    save(home, &variables::merge(load(home)?, new)?)
}

pub(crate) fn remove(home: &Home, names: &[&str]) -> Result<(), String> {
    let _held = home.hold(LOCK)?;
    // Also what can no longer be read.
    if names == ["--all"] {
        return save(home, &[]);
    }
    let mut all = load(home)?;
    if let Some(none) = names.iter().find(|name| !all.iter().any(|v| same(&v.name, name))) {
        return Err(format!("no variable {none} here"));
    }
    all.retain(|v| !names.iter().any(|name| same(&v.name, name)));
    save(home, &all)
}
