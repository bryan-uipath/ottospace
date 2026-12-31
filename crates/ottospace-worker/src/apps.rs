//! Other apps' windows as an agent reads them (`ottospace_agents::apps`), and the console's `apps`. What may be
//! read is `Policy::apps`: a program's file name on Windows (`uipath.studio.exe`), a bundle id on macOS.
//! Reading is Windows' alone as yet (`uia.rs`).

use ottospace_agents::apps::Ask;
use ottospace_worker_core::policy::Policy;

use crate::control;
use crate::home::Home;

/// A window open now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Window {
    pub(crate) id: u64,
    /// Its program's file name, lower case.
    pub(crate) app: String,
    pub(crate) title: String,
}

/// A control, with the ones in it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Control {
    pub(crate) kind: String,
    pub(crate) name: String,
    pub(crate) id: String,
    /// Its class, for one with no name: a web page's says what it is (`react-flow__node`).
    pub(crate) class: String,
    pub(crate) value: Option<String>,
    pub(crate) can: Vec<&'static str>,
    pub(crate) disabled: bool,
    pub(crate) offscreen: bool,
    pub(crate) children: Vec<Control>,
}

/// The most characters of one text, and lines of one window.
const MOST_TEXT: usize = 120;
const MOST_LINES: usize = 1_500;

/// Whether this machine can be read.
pub(crate) const CAN: bool = cfg!(windows);

#[cfg(windows)]
pub(crate) use crate::uia::{read, windows};

#[cfg(not(windows))]
pub(crate) fn windows() -> Result<Vec<Window>, String> {
    Err("reading apps is Windows only for now".into())
}

#[cfg(not(windows))]
pub(crate) fn read(_: u64) -> Result<Control, String> {
    Err("reading apps is Windows only for now".into())
}

/// `ask`'s answer, of the windows whose app `may` lets. Blocking: an app may be slow to say.
pub(crate) fn answer(ask: &Ask, may: &dyn Fn(&str) -> Result<(), String>) -> Result<String, String> {
    let open = windows()?;
    match ask {
        Ask::Windows => {
            let lines: Vec<String> = open.iter().filter(|w| may(&w.app).is_ok()).map(line).collect();
            match lines.is_empty() {
                true => Ok("no window of an app you may read is open".into()),
                false => Ok(lines.join("\n")),
            }
        }
        Ask::Read { window, query } => {
            let none = || format!("no window {window} you may read: windows lists them");
            let found = open.into_iter().find(|w| w.id == *window).ok_or_else(none)?;
            // An app not allowed is not told from none.
            may(&found.app).map_err(|_| none())?;
            outline(&read(*window)?, query.as_deref())
        }
    }
}

fn line(w: &Window) -> String {
    format!("{} {} {:?}", w.id, w.app, cut(&w.title))
}

fn cut(text: &str) -> String {
    ottospace_core::ax::truncate(&text.split_whitespace().collect::<Vec<_>>().join(" "), MOST_TEXT)
}

/// The first of `root`'s controls, in reading order, whose name has `query` in it, in any case.
fn find<'a>(root: &'a Control, query: &str) -> Option<&'a Control> {
    if root.name.to_lowercase().contains(query) {
        return Some(root);
    }
    root.children.iter().find_map(|child| find(child, query))
}

/// `root` as lines, each control under the one it is in. One that says nothing is left out, what is in it kept.
pub(crate) fn outline(root: &Control, query: Option<&str>) -> Result<String, String> {
    let root = match query {
        None => root,
        Some(query) => find(root, &query.to_lowercase()).ok_or("no control's name has the query in it")?,
    };
    let mut lines = Vec::new();
    write(root, 0, &mut lines);
    if lines.len() > MOST_LINES {
        lines.truncate(MOST_LINES);
        lines.push("… more: read a part of it with query".into());
    }
    Ok(lines.join("\n"))
}

fn write(control: &Control, deep: usize, lines: &mut Vec<String>) {
    // One line over: enough to know there is more.
    if lines.len() > MOST_LINES {
        return;
    }
    let says = !control.name.is_empty() || control.value.is_some() || !control.id.is_empty() || !control.can.is_empty();
    if says {
        let mut line = format!("{}{}", "  ".repeat(deep), control.kind);
        if !control.name.is_empty() {
            line += &format!(" {:?}", cut(&control.name));
        } else if !control.class.is_empty() {
            line += &format!(" .{}", ottospace_core::ax::truncate(&control.class, 60));
        }
        if !control.id.is_empty() {
            line += &format!(" #{}", cut(&control.id));
        }
        if let Some(value) = &control.value {
            line += &format!(" = {:?}", cut(value));
        }
        if !control.can.is_empty() {
            line += &format!(" [{}]", control.can.join(" "));
        }
        for (on, word) in [(control.disabled, " disabled"), (control.offscreen, " offscreen")] {
            line += if on { word } else { "" };
        }
        lines.push(line);
    }
    let deep = deep + usize::from(says);
    control.children.iter().for_each(|child| write(child, deep, lines));
}

/// `ottospace-worker apps …`: this machine's user, at its console.
pub(crate) fn command(home: &Home, args: &[&str]) -> Result<(), String> {
    match args {
        [] => {
            let policy = control::current(home)?;
            for w in windows()? {
                let level = if policy.sees(&w.app) { "allowed" } else { "off" };
                println!("{level:7} {}", line(&w));
            }
            Ok(())
        }
        ["read", window, query @ ..] if query.len() < 2 => {
            let window = window.parse().map_err(|_| "a window's id is a number: `apps` lists them")?;
            let query = query.first().map(|query| query.to_string());
            println!("{}", answer(&Ask::Read { window, query }, &|_| Ok(()))?);
            Ok(())
        }
        [change @ ("allow" | "remove"), app] => {
            let was = control::current(home)?;
            let (base, mut apps) = (Some(was.rev), was.apps.clone());
            apps.retain(|a| !a.eq_ignore_ascii_case(app));
            if *change == "allow" {
                apps.push(app.to_ascii_lowercase());
            }
            println!("{}", control::replace(home, Policy { apps, ..was }, base)?);
            Ok(())
        }
        _ => Err("usage: ottospace-worker apps [read <window> [<query>] | allow <app> | remove <app>]".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn control(kind: &str, name: &str, children: Vec<Control>) -> Control {
        Control { kind: kind.into(), name: name.into(), children, ..Control::default() }
    }

    #[test]
    fn an_outline_drops_what_says_nothing_and_keeps_what_is_in_it() {
        let node = Control {
            class: "react-flow__node".into(),
            can: vec!["press"],
            ..control("Group", "", vec![control("Text", "Manual\n trigger", vec![])])
        };
        let field =
            Control { value: Some("a b".into()), id: "Name".into(), disabled: true, ..control("Edit", "", vec![]) };
        let root = control("Window", "Studio", vec![control("Pane", "", vec![node, field])]);
        let want = "Window \"Studio\"\n  Group .react-flow__node [press]\n    Text \"Manual trigger\"\n  Edit #Name = \"a b\" disabled";
        assert_eq!(outline(&root, None).unwrap(), want);
        assert_eq!(outline(&root, Some("MANUAL")).unwrap(), "Text \"Manual\\n trigger\"".replace("\\n ", " "));
        assert!(outline(&root, Some("absent")).is_err());
    }

    #[test]
    fn a_long_window_is_cut_and_says_so() {
        let many = (0..MOST_LINES + 50).map(|n| control("Text", &n.to_string(), vec![])).collect();
        let said = outline(&control("Window", "w", many), None).unwrap();
        assert_eq!(said.lines().count(), MOST_LINES + 1);
        assert!(said.ends_with("read a part of it with query"));
    }
}
