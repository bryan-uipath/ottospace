//! Other apps' windows as an agent reads them (`ottospace_agents::apps`), and the console's `apps`. What may be
//! read is `Policy::apps`: a program's file name on Windows (`uipath.studio.exe`), a bundle id on macOS.
//! Windows alone as yet (`uia.rs`).

use ottospace_agents::apps::{Act, Ask, Said};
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
    /// UI Automation's own id for it, the same while it lives.
    pub(crate) key: Vec<i32>,
    pub(crate) kind: String,
    pub(crate) name: String,
    pub(crate) id: String,
    /// Its class, for one with no name: a web page's says what it is (`react-flow__node`).
    pub(crate) class: String,
    pub(crate) value: Option<String>,
    pub(crate) can: Vec<&'static str>,
    pub(crate) disabled: bool,
    pub(crate) offscreen: bool,
    /// Left, top, right, bottom, on the screen.
    pub(crate) at: [i32; 4],
    pub(crate) children: Vec<Control>,
}

/// A control a read numbered (from 1), as an act must find it again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Mark {
    pub(crate) key: Vec<i32>,
    pub(crate) called: String,
}

/// What a read of a window numbered: the window, and its controls.
pub(crate) type Marks = (u64, Vec<Mark>);

/// The most characters of one text, and lines of one window.
const MOST_TEXT: usize = 120;
const MOST_LINES: usize = 1_500;

/// Whether this machine can be read.
pub(crate) const CAN: bool = cfg!(windows);

#[cfg(windows)]
pub(crate) use crate::look::look;
#[cfg(windows)]
pub(crate) use crate::uia::{act, read, windows};

#[cfg(not(windows))]
pub(crate) fn windows() -> Result<Vec<Window>, String> {
    Err("listing windows is Windows only for now".into())
}

#[cfg(not(windows))]
pub(crate) fn read(_: u64) -> Result<Control, String> {
    Err("reading apps is Windows only for now".into())
}

#[cfg(not(windows))]
pub(crate) fn act(_: u64, _: &Mark, _: Option<&str>) -> Result<(), String> {
    Err("acting in apps is Windows only for now".into())
}

#[cfg(not(windows))]
pub(crate) fn look(_: u64, _: Option<&str>) -> Result<Said, String> {
    Err("looking at apps is Windows only for now".into())
}

/// `ask`'s answer, of the windows whose app `may` lets, and what a read numbered. `marks`: the last read's of the
/// window an act is in. Blocking: an app may be slow to say.
pub(crate) fn answer(
    ask: &Ask,
    marks: &[Mark],
    may: &dyn Fn(&str) -> Result<(), String>,
) -> Result<(Said, Option<Marks>), String> {
    let open = windows()?;
    match ask {
        Ask::Act(asked) => {
            let none = || format!("no window {} of {} you may act in: windows lists them", asked.window, asked.app);
            let found = open.into_iter().find(|w| w.id == asked.window && w.app.eq_ignore_ascii_case(&asked.app));
            may(&found.ok_or_else(none)?.app).map_err(|_| none())?;
            act(asked.window, meant(asked, marks)?, asked.value.as_deref())?;
            Ok((format!("done: {:?}. Read the window again before the next", asked.control).into(), None))
        }
        Ask::Windows => {
            let lines: Vec<String> = open.iter().filter(|w| may(&w.app).is_ok()).map(line).collect();
            match lines.is_empty() {
                true => Ok(("no window of an app you may read is open".to_string().into(), None)),
                false => Ok((lines.join("\n").into(), None)),
            }
        }
        Ask::Read { window, query } | Ask::Look { window, query } => {
            let none = || format!("no window {window} you may read: windows lists them");
            let found = open.into_iter().find(|w| w.id == *window).ok_or_else(none)?;
            // An app not allowed is not told from none.
            may(&found.app).map_err(|_| none())?;
            if matches!(ask, Ask::Look { .. }) {
                return Ok((look(*window, query.as_deref())?, None));
            }
            let (said, marks) = outline(&read(*window)?, query.as_deref())?;
            Ok((said.into(), Some((*window, marks))))
        }
    }
}

/// The control `act` numbers, if the read called it what the user approved.
fn meant<'a>(act: &Act, marks: &'a [Mark]) -> Result<&'a Mark, String> {
    let at = usize::try_from(act.reference).ok().and_then(|n| n.checked_sub(1));
    let mark = at.and_then(|at| marks.get(at)).ok_or("no control of that number in your last read of it: read it")?;
    match mark.called == act.control {
        true => Ok(mark),
        false => Err(format!("not done: control {} is called {:?}, not {:?}", act.reference, mark.called, act.control)),
    }
}

/// What a control is called, to approve it by: its kind and name (`Button Run debug`). With none, by the first name
/// in it, and so said (`Group with Manual trigger`), else its id or class.
pub(crate) fn called(control: &Control) -> String {
    fn named(control: &Control) -> Option<String> {
        let own = Some(cut(&control.name)).filter(|name| !name.is_empty());
        own.or_else(|| control.children.iter().find_map(named))
    }
    let kind = &control.kind;
    match (cut(&control.name), named(control)) {
        (name, _) if !name.is_empty() => format!("{kind} {name}"),
        (_, Some(within)) => format!("{kind} with {within}"),
        _ if control.id.is_empty() => format!("{kind} .{}", class(control)),
        _ => format!("{kind} #{}", cut(&control.id)),
    }
}

fn class(control: &Control) -> String {
    ottospace_core::ax::truncate(&control.class, 60)
}

fn line(w: &Window) -> String {
    format!("{} {} {:?}", w.id, w.app, cut(&w.title))
}

fn cut(text: &str) -> String {
    ottospace_core::ax::truncate(&text.split_whitespace().collect::<Vec<_>>().join(" "), MOST_TEXT)
}

/// The first of `root`'s controls, in reading order, whose name has `query` in it, in any case.
pub(crate) fn find<'a>(root: &'a Control, query: &str) -> Option<&'a Control> {
    if root.name.to_lowercase().contains(query) {
        return Some(root);
    }
    root.children.iter().find_map(|child| find(child, query))
}

/// `root` as lines, each control under the one it is in, one that can be acted on after its number. One that says
/// nothing is left out, what is in it kept.
pub(crate) fn outline(root: &Control, query: Option<&str>) -> Result<(String, Vec<Mark>), String> {
    let root = match query {
        None => root,
        Some(query) => find(root, &query.to_lowercase()).ok_or("no control's name has the query in it")?,
    };
    let (mut lines, mut marks) = (Vec::new(), Vec::new());
    write(root, 0, &mut lines, &mut marks);
    if lines.len() > MOST_LINES {
        lines.truncate(MOST_LINES);
        lines.push("… more: read a part of it with query".into());
    }
    Ok((lines.join("\n"), marks))
}

fn write(control: &Control, deep: usize, lines: &mut Vec<String>, marks: &mut Vec<Mark>) {
    // One line over: enough to know there is more.
    if lines.len() > MOST_LINES {
        return;
    }
    let says = !control.name.is_empty() || control.value.is_some() || !control.id.is_empty() || !control.can.is_empty();
    if says {
        let mut line = "  ".repeat(deep);
        if !control.can.is_empty() && !control.disabled {
            marks.push(Mark { key: control.key.clone(), called: called(control) });
            line += &format!("{} ", marks.len());
        }
        line += &control.kind;
        if !control.name.is_empty() {
            line += &format!(" {:?}", cut(&control.name));
        } else if !control.class.is_empty() {
            line += &format!(" .{}", class(control));
            // No name of its own: what an act is to call it.
            if !control.can.is_empty() && !control.disabled {
                line += &format!(" (called {:?})", called(control));
            }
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
    control.children.iter().for_each(|child| write(child, deep, lines, marks));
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
            println!("{}", answer(&Ask::Read { window, query }, &[], &|_| Ok(()))?.0.text);
            Ok(())
        }
        // What an agent's look is given, in a file.
        ["look", window, file, query @ ..] if query.len() < 2 => {
            let window = window.parse().map_err(|_| "a window's id is a number: `apps` lists them")?;
            let said = look(window, query.first().copied())?;
            std::fs::write(file, said.png.unwrap_or_default()).map_err(|e| format!("{file}: {e}"))?;
            println!("{}", said.text);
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
        _ => Err("usage: ottospace-worker apps [read <window> [<query>] | look <window> <file> [<query>] | allow <app> | remove <app>]".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn control(kind: &str, name: &str, children: Vec<Control>) -> Control {
        Control { kind: kind.into(), name: name.into(), children, ..Control::default() }
    }

    #[test]
    fn an_outline_drops_what_says_nothing_and_numbers_what_can_be_acted_on() {
        let trigger = control("Group", "", vec![control("Text", "Manual\n trigger", vec![])]);
        let node = Control { key: vec![4, 2], class: "react-flow__node".into(), can: vec!["press"], ..trigger };
        let off = Control { can: vec!["fill"], id: "Name".into(), disabled: true, ..control("Edit", "", vec![]) };
        let root = control("Window", "Studio", vec![control("Pane", "", vec![node, off])]);
        let (said, marks) = outline(&root, None).unwrap();
        let want = "Window \"Studio\"\n  1 Group .react-flow__node (called \"Group with Manual trigger\") [press]\n    \
            Text \"Manual trigger\"\n  Edit #Name [fill] disabled";
        assert_eq!(said, want);
        assert_eq!(marks, [Mark { key: vec![4, 2], called: "Group with Manual trigger".into() }]);
        assert_eq!(outline(&root, Some("MANUAL")).unwrap().0, "Text \"Manual trigger\"");
        assert!(outline(&root, Some("absent")).is_err());
    }

    /// What the user approved names the control: a number that is another by now is refused.
    #[test]
    fn an_act_is_only_on_the_control_it_names() {
        let marks = ["Undo", "Run debug"].map(|called| Mark { key: vec![1], called: called.into() });
        let list = Control { can: vec!["fill"], ..control("List", "", vec![control("ListItem", "Delay", vec![])]) };
        assert_eq!([called(&list), called(&list.children[0])], ["List with Delay", "ListItem Delay"]);
        let act = |reference, control: &str| Act {
            window: 1,
            app: "a.exe".into(),
            reference,
            control: control.into(),
            value: None,
        };
        assert_eq!(meant(&act(2, "Run debug"), &marks), Ok(&marks[1]));
        assert!(meant(&act(1, "Run debug"), &marks).is_err_and(|why| why.contains("Undo")));
        for reference in [0, 3, u64::MAX] {
            assert!(meant(&act(reference, "Undo"), &marks).is_err());
        }
    }

    #[test]
    fn a_long_window_is_cut_and_says_so() {
        let many = (0..MOST_LINES + 50).map(|n| control("Text", &n.to_string(), vec![])).collect();
        let (said, _) = outline(&control("Window", "w", many), None).unwrap();
        assert_eq!(said.lines().count(), MOST_LINES + 1);
        assert!(said.ends_with("read a part of it with query"));
    }

    /// By hand, on a window of your own: `OW_ACT=<window>|<control>[|<value>]`.
    #[test]
    #[ignore]
    fn act_by_hand() {
        let Ok(what) = std::env::var("OW_ACT") else { return };
        let what: Vec<&str> = what.split('|').collect();
        let window = what[0].parse().unwrap();
        let (_, marks) = outline(&read(window).unwrap(), None).unwrap();
        let mark = marks.iter().find(|mark| mark.called == what[1]).expect("no such control");
        println!("{:?}", act(window, mark, what.get(2).copied()));
    }
}
