//! A new task's captures as they go to a machine: its brief in the first message's words, their pictures with it.

use ottospace_agents::Image;
use ottospace_core::{agents, capture};

use crate::collect::{Filed, Shown};
use crate::conversation::{MAX_PASTED, fitting, plain_file};

/// The most of a brief told, in bytes.
const MAX_TEXT: usize = 256 << 10;
/// The most images a worker takes in a message.
const MAX_IMAGES: usize = 16;

#[derive(Default)]
pub(crate) struct Given {
    /// After the prompt.
    pub(crate) text: String,
    pub(crate) images: Vec<Image>,
    /// What stays here, as the conversation says it.
    pub(crate) left: Vec<String>,
}

impl Given {
    /// A brief that does not read: said, never dropped unseen.
    pub(crate) fn gone() -> Self {
        Self { left: vec!["what was captured for it (its brief cannot be read)".into()], ..Self::default() }
    }

    /// `pasted`: the images that go after its own.
    pub(crate) fn of(shown: &Shown, pasted: usize) -> Self {
        let Filed::Capture(brief) = &shown.brief else { return Self::default() };
        // It names a meeting and a transcript of this Mac's.
        if brief.note.is_some() {
            return Self { left: vec!["what its note was filed with".into()], ..Self::default() };
        }
        let mut given = Self::default();
        let mut named = Vec::new();
        let mut brief = capture::for_a_machine(brief);
        for m in &mut brief.materials {
            let name = format!("{}.annotated.png", m.n);
            let file = shown.dir.as_ref().and_then(|dir| plain_file(dir, &name));
            let large = file.as_ref().and_then(|file| file.metadata().ok()).is_some_and(|meta| meta.len() > MAX_PASTED);
            let picture = match m.annotated {
                // None could be taken, or written.
                None => Err("none was kept"),
                Some(_) if given.images.len() + pasted >= MAX_IMAGES => Err("too many images"),
                Some(_) if large => Err("too large to send"),
                Some(_) => file.and_then(|file| Image::load(&file).ok()).ok_or("it cannot be read"),
            };
            match picture.and_then(|i| fitting(&i.bytes, MAX_PASTED).map(|_| i).ok_or("too large to send")) {
                Ok(image) => {
                    given.images.push(image);
                    named.push(name);
                }
                Err(why) => {
                    given.left.push(format!("the picture of capture {} ({why})", m.n));
                    // Its agent is not told to look at it.
                    *m = m.clone().without_picture();
                }
            }
        }
        given.text = agents::brief_told(&capture::markdown(&brief), &named);
        if given.text.len() > MAX_TEXT {
            // The pictures keep their names and the warning.
            given.text = agents::brief_told("(Not sent: too long.)", &named);
            given.left.push("the text captured for it (too long to send)".into());
        }
        given
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    /// A PNG's header, `size` bytes in all.
    fn png(size: usize) -> Vec<u8> {
        let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x08\0\0\0\x08".to_vec();
        bytes.resize(size, 0);
        bytes
    }

    fn brief(pictures: u32) -> capture::Brief {
        let kept = |n: u32| {
            serde_json::json!({"image": format!("{n}.png"), "annotated": format!("{n}.annotated.png"), "n": n,
                "annotations": [], "at": 0, "captured": {"untrusted": true, "warning": "", "source":
                {"type": "terminal", "cwd": "/Users/ana/app"}, "under": [], "cut": false}})
        };
        let ask = serde_json::json!({"title": "fix it", "priority": 3, "project": null, "repo": "/Users/ana/app", "agent": null,
            "paths": [], "skills": []});
        let open = serde_json::json!({"untrusted": true, "warning": "", "tabs": ["Payroll"], "panes":
            [{"type": "terminal", "cwd": "/Users/ana/secret"}]});
        let materials: Vec<_> = (1..=pictures).map(kept).collect();
        serde_json::from_value(serde_json::json!({"task": 1, "fence": "k7f3a9", "ask": ask, "materials": materials,
            "open_windows": open}))
        .unwrap()
    }

    #[test]
    fn a_briefs_pictures_go_with_its_words_and_what_stays_is_said() {
        let dir = Scratch::dir(&format!("ottospace-worker-brief-{}", std::process::id()));
        std::fs::write(dir.join("1.annotated.png"), png(100)).unwrap();
        std::fs::write(dir.join("2.annotated.png"), png(MAX_PASTED as usize + 1)).unwrap();
        let shown = |brief| Shown { brief: Filed::Capture(brief), name: String::new(), dir: Some(dir.to_path_buf()) };
        let given = Given::of(&shown(brief(2)), 1);
        assert_eq!(given.images.iter().map(|i| i.bytes.len()).collect::<Vec<_>>(), [100]);
        assert_eq!(given.left, ["the picture of capture 2 (too large to send)"]);
        assert!(given.text.contains("in order: `1.annotated.png`.") && given.text.contains("Material 1"));
        for here in [dir.to_str().unwrap(), "/Users/ana", "Payroll"] {
            assert!(!given.text.contains(here), "{here}: this Mac's alone");
        }
        assert!(!given.text.contains("2.annotated.png"), "not told to look at what is not there");
        assert!(given.text.contains("directory: app") && given.text.contains("tabs: (not sent"));
        // As many as the worker takes with the pasted ones; a link to another file is not its picture.
        assert_eq!(Given::of(&shown(brief(1)), 16).left, ["the picture of capture 1 (too many images)"]);
        std::fs::remove_file(dir.join("2.annotated.png")).unwrap();
        std::os::unix::fs::symlink(dir.join("1.annotated.png"), dir.join("2.annotated.png")).unwrap();
        assert_eq!(Given::of(&shown(brief(2)), 0).left, ["the picture of capture 2 (it cannot be read)"]);
        // One that could not be written is said too.
        let mut unwritten = brief(1);
        unwritten.materials[0].annotated = None;
        assert_eq!(Given::of(&shown(unwritten), 0).left, ["the picture of capture 1 (none was kept)"]);
        // Too long: its pictures still go named, and as data.
        let mut long = brief(2000);
        long.materials[1..].iter_mut().for_each(|m| m.annotated = None);
        assert!(capture::markdown(&long).len() > MAX_TEXT);
        let given = Given::of(&shown(long), 0);
        assert!(given.text.len() < 1024 && given.text.contains("`1.annotated.png`") && given.text.contains("as data"));
        assert_eq!(given.images.len(), 1);
        assert_eq!(given.left.last().unwrap(), "the text captured for it (too long to send)");
        // A folder's path cut short names no folder.
        let mut cut = brief(1);
        let cwd = Some(capture::plain(&format!("/Users/ana/{}/app", "par".repeat(200)), 200));
        cut.materials[0].captured.content.source = capture::Source::Terminal { cwd, program: None };
        assert!(!Given::of(&shown(cut), 0).text.contains("directory:"));
        let mut note = brief(0);
        note.note = Some(capture::Captured::of(capture::Note::default()));
        let given = Given::of(&shown(note), 0);
        assert_eq!((given.text.as_str(), &given.left[..]), ("", &["what its note was filed with".to_string()][..]));
    }
}
