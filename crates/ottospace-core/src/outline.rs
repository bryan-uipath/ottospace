//! What a file's lines are in: its modules, types and functions, each in the one around it. The
//! shell finds them (`outline.rs`, by grammar); a view's breadcrumbs say the ones its line is in.

/// A module, a type or a function of a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    /// As its language says it: `fn`, `impl`, `class`.
    pub kind: &'static str,
    pub name: String,
    /// The line it starts on, from 0: where to go for it.
    pub at: u32,
    /// That line in its file: `at`, but for a diff's.
    pub line: u32,
    /// Its first and last line; in a diff from what its first line replaced.
    pub lines: [u32; 2],
    /// Lines added and removed in it, in a diff.
    pub changed: [u32; 2],
    /// The one it is in, by place.
    pub up: Option<usize>,
}

/// A file's parts, each after the one it is in.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outline(Vec<Part>);

impl Outline {
    /// `kind` `name`, in `up`, after every part before it in the file: its place.
    pub fn push(&mut self, kind: &'static str, name: String, lines: [u32; 2], up: Option<usize>) -> usize {
        self.0.push(Part { kind, name, at: lines[0], line: lines[0], lines, changed: [0; 2], up });
        self.0.len() - 1
    }

    /// A diff's page's: each line the row `to` says; `place` gives a part's rows and its changed lines.
    pub fn on_rows(mut self, to: &[u32], place: impl Fn([u32; 2]) -> ([u32; 2], [u32; 2])) -> Self {
        for part in &mut self.0 {
            let row = |line: u32| to.get(line as usize).or(to.last()).copied().unwrap_or_default();
            part.at = row(part.at);
            (part.lines, part.changed) = place(part.lines.map(row));
        }
        self
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn get(&self, at: usize) -> Option<&Part> {
        self.0.get(at)
    }

    /// The parts line `line` is in, the outermost first.
    pub fn around(&self, line: u32) -> Vec<usize> {
        let inside = |part: &Part| part.lines[0] <= line && line <= part.lines[1];
        let mut at = self.0.iter().rposition(inside);
        let mut all = Vec::new();
        while let Some(n) = at {
            all.push(n);
            at = self.0[n].up;
        }
        all.reverse();
        all
    }

    /// The parts right inside `up`, or the file's own: what a breadcrumb lists.
    pub fn within(&self, up: Option<usize>) -> Vec<usize> {
        (0..self.0.len()).filter(|n| self.0[*n].up == up).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_in_its_function_its_type_and_its_module() {
        let mut o = Outline::default();
        for (kind, name, lines, up) in [
            ("mod", "m", [0, 20], None),
            ("struct", "S", [1, 1], Some(0)),
            ("impl", "S", [3, 12], Some(0)),
            ("fn", "a", [4, 6], Some(2)),
            ("fn", "b", [8, 12], Some(2)),
            ("fn", "c", [22, 22], None),
            ("fn", "d", [22, 22], None),
        ] {
            o.push(kind, name.into(), lines, up);
        }
        let of = |parts: Vec<usize>, o: &Outline| -> String {
            parts.iter().filter_map(|n| o.get(*n)).map(|p| p.name.as_str()).collect::<Vec<_>>().join(" ")
        };
        for (line, says) in [(0, "m"), (1, "m S"), (5, "m S a"), (7, "m S"), (12, "m S b"), (20, "m"), (21, "")] {
            assert_eq!(of(o.around(line), &o), says, "line {line}");
        }
        assert_eq!((of(o.within(None), &o), of(o.within(Some(0)), &o)), ("m c d".into(), "S S".into()));
        assert_eq!((of(o.within(Some(2)), &o), o.0[4].up, o.0[0].up), ("a b".into(), Some(2), None));
        assert_eq!(Outline::default().around(0), Vec::<usize>::new());
    }
}
