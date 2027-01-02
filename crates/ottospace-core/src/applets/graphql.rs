//! A GraphQL document read whole, to say that it only reads: queries and fragments, never a `mutation` or
//! `subscription`, whichever operation is named. What is sent on is what was read, written anew (`reads`), not the
//! page's text: its host and this parser never see two documents.

/// How deep selections, values and types nest: the parser calls itself.
const DEEP: usize = 64;

/// `text` as one line, comments and commas gone, if it is a document of queries and fragments alone. Else why not:
/// it holds another operation, or it does not parse. A `"""` string is not read.
pub(super) fn reads(text: &str) -> Result<String, Refusal> {
    let tokens = tokens(text).ok_or(Refusal::Unreadable)?;
    let mut at = Reader { left: &tokens, deep: 0 };
    let mut queries = 0;
    while let Some(first) = at.peek() {
        match first {
            "{" => {
                queries += 1;
                at.selections().ok_or(Refusal::Unreadable)?;
            }
            "query" => {
                queries += 1;
                at.query().ok_or(Refusal::Unreadable)?;
            }
            "fragment" => at.fragment().ok_or(Refusal::Unreadable)?,
            "mutation" | "subscription" => return Err(Refusal::Writes),
            _ => return Err(Refusal::Unreadable),
        }
    }
    if queries == 0 {
        return Err(Refusal::Unreadable);
    }
    Ok(tokens.join(" "))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Refusal {
    /// A mutation or a subscription is in it.
    Writes,
    Unreadable,
}

fn starts_name(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

fn in_name(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Names, numbers, strings and marks. None: a character that is none of these.
fn tokens(text: &str) -> Option<Vec<&str>> {
    let bytes = text.as_bytes();
    let (mut found, mut at) = (Vec::new(), 0);
    while let Some(&b) = bytes.get(at) {
        let rest = &bytes[at..];
        let long = match b {
            b' ' | b'\t' | b'\n' | b'\r' | b',' => {
                at += 1;
                continue;
            }
            b'#' => {
                at += rest.iter().position(|b| matches!(b, b'\n' | b'\r')).unwrap_or(rest.len());
                continue;
            }
            b'.' if rest.starts_with(b"...") => 3,
            b'!' | b'$' | b'(' | b')' | b':' | b'=' | b'@' | b'[' | b']' | b'{' | b'}' => 1,
            b'"' => string(rest)?,
            b if starts_name(b) => rest.iter().position(|b| !in_name(*b)).unwrap_or(rest.len()),
            b'-' | b'0'..=b'9' => number(rest)?,
            _ => return None,
        };
        found.push(&text[at..at + long]);
        at += long;
    }
    Some(found)
}

/// How long the string `rest` starts with is, its quotes too.
fn string(rest: &[u8]) -> Option<usize> {
    let mut at = 1;
    if rest.starts_with(b"\"\"\"") {
        return None;
    }
    loop {
        match *rest.get(at)? {
            b'"' => return Some(at + 1),
            b'\\' => match *rest.get(at + 1)? {
                b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't' => at += 2,
                b'u' if rest.get(at + 2..at + 6)?.iter().all(u8::is_ascii_hexdigit) => at += 6,
                _ => return None,
            },
            0..0x20 | 0x7f => return None,
            _ => at += 1,
        }
    }
}

/// How long the number `rest` starts with is: `-1`, `2.5e3`.
fn number(rest: &[u8]) -> Option<usize> {
    let digits = |from: usize| rest[from..].iter().take_while(|b| b.is_ascii_digit()).count();
    let mut at = usize::from(rest[0] == b'-');
    let whole = digits(at);
    if whole == 0 || (whole > 1 && rest[at] == b'0') {
        return None;
    }
    at += whole;
    if rest.get(at) == Some(&b'.') {
        at += 1 + Some(digits(at + 1)).filter(|n| *n > 0)?;
    }
    if matches!(rest.get(at), Some(b'e' | b'E')) {
        at += 1 + usize::from(matches!(rest.get(at + 1), Some(b'+' | b'-')));
        at += Some(digits(at)).filter(|n| *n > 0)?;
    }
    rest.get(at).is_none_or(|b| !in_name(*b) && *b != b'.').then_some(at)
}

struct Reader<'a> {
    left: &'a [&'a str],
    deep: usize,
}

impl<'a> Reader<'a> {
    fn peek(&self) -> Option<&'a str> {
        self.left.first().copied()
    }

    fn next(&mut self) -> Option<&'a str> {
        let (first, left) = self.left.split_first()?;
        self.left = left;
        Some(first)
    }

    /// `mark`, taken if it is next.
    fn took(&mut self, mark: &str) -> bool {
        let is = self.peek() == Some(mark);
        if is {
            self.next();
        }
        is
    }

    fn want(&mut self, mark: &str) -> Option<()> {
        self.took(mark).then_some(())
    }

    fn name(&mut self) -> Option<&'a str> {
        self.next().filter(|token| starts_name(token.as_bytes()[0]))
    }

    /// `one` until `end`, at least `least` times, a level deeper.
    fn list(&mut self, end: &str, least: usize, one: impl Fn(&mut Self) -> Option<()>) -> Option<()> {
        self.deep += 1;
        if self.deep > DEEP {
            return None;
        }
        let mut n = 0;
        while !self.took(end) {
            one(self)?;
            n += 1;
        }
        self.deep -= 1;
        (n >= least).then_some(())
    }

    fn query(&mut self) -> Option<()> {
        self.want("query")?;
        if self.peek().is_some_and(|token| starts_name(token.as_bytes()[0])) {
            self.name()?;
        }
        if self.took("(") {
            self.list(")", 1, |at| {
                at.want("$")?;
                at.name()?;
                at.want(":")?;
                at.kind()?;
                if at.took("=") {
                    at.value()?;
                }
                at.directives()
            })?;
        }
        self.directives()?;
        self.selections()
    }

    fn fragment(&mut self) -> Option<()> {
        self.want("fragment")?;
        self.name().filter(|name| *name != "on")?;
        self.want("on")?;
        self.name()?;
        self.directives()?;
        self.selections()
    }

    fn selections(&mut self) -> Option<()> {
        self.want("{")?;
        self.list("}", 1, |at| {
            if at.took("...") {
                return match at.peek()? {
                    "on" => {
                        at.next();
                        at.name()?;
                        at.directives()?;
                        at.selections()
                    }
                    "@" | "{" => {
                        at.directives()?;
                        at.selections()
                    }
                    _ => {
                        at.name()?;
                        at.directives()
                    }
                };
            }
            at.name()?;
            if at.took(":") {
                at.name()?;
            }
            at.arguments()?;
            at.directives()?;
            if at.peek() == Some("{") { at.selections() } else { Some(()) }
        })
    }

    fn arguments(&mut self) -> Option<()> {
        if self.took("(") { self.list(")", 1, Self::field) } else { Some(()) }
    }

    /// `name: value`.
    fn field(&mut self) -> Option<()> {
        self.name()?;
        self.want(":")?;
        self.value()
    }

    fn directives(&mut self) -> Option<()> {
        while self.took("@") {
            self.name()?;
            self.arguments()?;
        }
        Some(())
    }

    fn value(&mut self) -> Option<()> {
        match self.next()? {
            "$" => self.name().map(drop),
            "[" => self.list("]", 0, Self::value),
            "{" => self.list("}", 0, Self::field),
            token => {
                let first = token.as_bytes()[0];
                (first == b'"' || first == b'-' || in_name(first)).then_some(())
            }
        }
    }

    /// A variable's type: `[String!]!`.
    fn kind(&mut self) -> Option<()> {
        if self.took("[") {
            self.deep += 1;
            if self.deep > DEEP {
                return None;
            }
            self.kind()?;
            self.want("]")?;
            self.deep -= 1;
        } else {
            self.name()?;
        }
        self.took("!");
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_query_is_sent_as_it_was_read() {
        for (text, sent) in [
            ("{ viewer { login } }", "{ viewer { login } }"),
            (
                "query A($n: Int = 5, $of: [ID!]!) @x(y: 1) { a: b(first: $n, of: $of) }",
                "query A ( $ n : Int = 5 $ of : [ ID ! ] ! ) @ x ( y : 1 ) { a : b ( first : $ n of : $ of ) }",
            ),
            (
                "query{a{...B ...on C{d}...{e}...@include(if:$f){g}}}fragment B on D{h}",
                "query { a { ... B ... on C { d } ... { e } ... @ include ( if : $ f ) { g } } } fragment B on D { h }",
            ),
            (
                "{ a(q: \"is:pr \\\"x\\\" \\u00e9 é\", b: -1.5e3, c: [1 2], d: {e: null, f: OPEN}) } # end",
                "{ a ( q : \"is:pr \\\"x\\\" \\u00e9 é\" b : -1.5e3 c : [ 1 2 ] d : { e : null f : OPEN } ) }",
            ),
            // A field, an alias or an argument may be named so: it is no operation.
            (
                "{ mutation: subscription(mutation: mutation) { query } }",
                "{ mutation : subscription ( mutation : mutation ) { query } }",
            ),
        ] {
            assert_eq!(reads(text), Ok(sent.into()), "{text}");
        }
    }

    #[test]
    fn a_document_with_a_mutation_anywhere_is_refused() {
        for text in [
            "mutation { a }",
            "mutation query { a }",
            "subscription { a }",
            "query Safe { a } mutation Safe2 { b }",
            "query Safe { a }\nmutation Merge { b }",
            "fragment F on A { b } mutation { ...F }",
            "query A { a } # }\rmutation B { b }",
            "{ a }, , mutation { b }",
            "query A { a(b: \"# \") } mutation { c }",
            "query A { a(b: \"}\\\"\") } mutation { c }",
            "\u{20}mutation\t{ a }",
        ] {
            assert_eq!(reads(text), Err(Refusal::Writes), "{text}");
        }
        // In a comment or a string it is no operation, nor sent as one.
        assert_eq!(reads("{ a } # mutation { b }").unwrap(), "{ a }");
        assert_eq!(reads("{ a(b: \"} mutation { c\") }").unwrap(), "{ a ( b : \"} mutation { c\" ) }");
    }

    #[test]
    fn what_does_not_parse_is_refused() {
        for text in [
            "",
            "# only words",
            "fragment F on A { b }",
            "query",
            "query A",
            "{ }",
            "{ a",
            "{ a } }",
            "{ a() }",
            "{ a(b) }",
            "{ a(b: ) }",
            "{ a(b: \"c) }",
            "{ a(b: \"c\nd\") }",
            "{ a(b: \"\\x\") }",
            "{ a(b: \"\"\"c\"\"\") }",
            "{ a(b: 01) }",
            "{ a(b: 1.) }",
            "{ a(b: 1x) }",
            "{ a(b: -) }",
            "{ .. a }",
            "{ a: }",
            "{ ... on }",
            "fragment on on A { b } { c }",
            "query A($n) { a }",
            "query A(n: Int) { a }",
            "type A { b: C }",
            "extend type A { b: C }",
            "schema { mutation: A }",
            "MUTATION { a }",
            "\u{feff}{ a }",
            "{ a }\u{a0}",
            "{ a }\u{2028}mutation { b }",
            "{ é }",
            "{ a & b }",
            "{ a }\0",
        ] {
            assert_eq!(reads(text), Err(Refusal::Unreadable), "{text:?}");
        }
        let nested = |n: usize| "{a".repeat(n) + &"}".repeat(n);
        assert!(reads(&nested(DEEP)).is_ok() && reads(&nested(DEEP + 1)).is_err());
        let of = |n: usize| format!("query A($b: {}C{}) {{ d }}", "[".repeat(n), "]".repeat(n));
        assert!(reads(&of(9)).is_ok() && reads(&of(100_000)).is_err());
    }
}
