//! Tidal's mini-notation: the little language inside the quotes of
//! `s "bd*4 [~ cp]"`. Parsed to a tree, then turned into a [`Pattern`].
//!
//! Supported: sequences, `~` rests, `[a b]` groups, `<a b>` alternation,
//! `a, b` stacks, `.` feet, `*n` `/n` speed, `(k,n[,r])` euclid, `!` and `!n`
//! repeat, `@w` weight, `_` elongate, `?` degrade, and `'quoted words'`
//! inside a word (for vocals: `rice:'we choose'`).

use crate::frac::Frac;
use crate::pattern::{euclid, Pattern};
use std::fmt;

/// The most events one cycle of a single mini-notation string may hold.
pub const MAX_DENSITY: f64 = 4096.0;
const MAX_DEPTH: usize = 32;
const MAX_LEN: usize = 8192;
const MAX_FACTOR: f64 = 256.0;

#[derive(Debug, Clone, PartialEq)]
pub struct MiniError {
    /// Byte offset in the mini-notation string.
    pub pos: usize,
    pub msg: String,
}

impl fmt::Display for MiniError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} (at character {})", self.msg, self.pos + 1)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Node {
    Word(String),
    Rest,
    /// Steps with weights, squeezed into one cycle.
    Seq(Vec<(f64, Node)>),
    Stack(Vec<Node>),
    /// One child per cycle.
    Alt(Vec<Node>),
    Fast(Box<Node>, f64),
    Slow(Box<Node>, f64),
    Euclid(Box<Node>, i64, i64, i64),
    Degrade(Box<Node>, u64),
}

impl Node {
    /// An upper bound on the events per cycle.
    pub fn density(&self) -> f64 {
        match self {
            Node::Word(_) => 1.0,
            Node::Rest => 0.0,
            Node::Seq(v) => v.iter().map(|(_, n)| n.density()).sum(),
            Node::Stack(v) => v.iter().map(Node::density).sum(),
            Node::Alt(v) => v.iter().map(Node::density).fold(0.0, f64::max),
            Node::Fast(n, f) => n.density() * f.ceil().max(1.0),
            Node::Slow(n, _) => n.density(),
            Node::Euclid(n, k, _, _) => n.density() * (*k).max(0) as f64,
            Node::Degrade(n, _) => n.density(),
        }
    }

    pub fn to_pattern(&self) -> Pattern<String> {
        match self {
            Node::Word(w) => Pattern::pure(w.clone()),
            Node::Rest => Pattern::silence(),
            Node::Seq(v) => Pattern::timecat(
                v.iter()
                    .map(|(w, n)| (Frac::from_f64(*w).unwrap_or(Frac::ONE), n.to_pattern()))
                    .collect(),
            ),
            Node::Stack(v) => Pattern::stack(v.iter().map(Node::to_pattern).collect()),
            Node::Alt(v) => Pattern::slowcat(v.iter().map(Node::to_pattern).collect()),
            Node::Fast(n, f) => n.to_pattern().fast(Frac::from_f64(*f).unwrap_or(Frac::ONE)),
            Node::Slow(n, f) => n.to_pattern().slow(Frac::from_f64(*f).unwrap_or(Frac::ONE)),
            Node::Euclid(n, k, s, r) => {
                let p = n.to_pattern();
                Pattern::fastcat(
                    euclid(*k, *s, *r)
                        .into_iter()
                        .map(|b| if b { p.clone() } else { Pattern::silence() })
                        .collect(),
                )
            }
            Node::Degrade(n, seed) => n.to_pattern().degrade(*seed),
        }
    }
}

/// Parses a mini-notation string to a pattern of words.
pub fn parse(src: &str) -> Result<Pattern<String>, MiniError> {
    Ok(parse_node(src)?.to_pattern())
}

pub fn parse_node(src: &str) -> Result<Node, MiniError> {
    if src.len() > MAX_LEN {
        return Err(MiniError {
            pos: MAX_LEN,
            msg: format!("pattern is too long (over {MAX_LEN} characters)"),
        });
    }
    let mut p = Parser {
        s: src.as_bytes(),
        src,
        i: 0,
        depth: 0,
        seed: 0,
    };
    let n = p.stack(None)?;
    p.ws();
    if p.i < p.s.len() {
        return p.err(format!("unexpected '{}'", p.ch_str()));
    }
    let d = n.density();
    if d.is_nan() || d > MAX_DENSITY {
        return Err(MiniError {
            pos: 0,
            msg: format!("too many events per cycle (over {MAX_DENSITY})"),
        });
    }
    Ok(n)
}

struct Parser<'a> {
    s: &'a [u8],
    src: &'a str,
    i: usize,
    depth: usize,
    seed: u64,
}

fn is_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'.' | b'#' | b':' | b'-' | b'_' | b'\'') || b >= 0x80
}

impl Parser<'_> {
    fn err<T>(&self, msg: String) -> Result<T, MiniError> {
        Err(MiniError { pos: self.i, msg })
    }
    fn peek(&self) -> Option<u8> {
        self.s.get(self.i).copied()
    }
    fn ch_str(&self) -> String {
        self.src[self.i..]
            .chars()
            .next()
            .map(String::from)
            .unwrap_or_default()
    }
    fn ws(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.i += 1;
        }
    }
    fn eat(&mut self, b: u8) -> bool {
        self.ws();
        if self.peek() == Some(b) {
            self.i += 1;
            true
        } else {
            false
        }
    }

    /// `seq (, seq)*`, up to `close` (or the end).
    fn stack(&mut self, close: Option<u8>) -> Result<Node, MiniError> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return self.err("brackets nested too deeply".into());
        }
        let mut seqs = vec![self.seq(close)?];
        while self.eat(b',') {
            seqs.push(self.seq(close)?);
        }
        self.depth -= 1;
        Ok(if seqs.len() == 1 {
            seqs.pop().unwrap()
        } else {
            Node::Stack(seqs)
        })
    }

    /// Steps up to `,`, the closing bracket or the end. `.` splits feet.
    fn seq(&mut self, close: Option<u8>) -> Result<Node, MiniError> {
        let mut feet: Vec<Vec<(f64, Node)>> = vec![Vec::new()];
        loop {
            self.ws();
            let Some(c) = self.peek() else {
                if let Some(cl) = close {
                    return self.err(format!("missing '{}'", cl as char));
                }
                break;
            };
            if Some(c) == close || c == b',' {
                break;
            }
            let steps = feet.last_mut().unwrap();
            match c {
                b'.' if !self.s.get(self.i + 1).is_some_and(|b| is_word_byte(*b)) => {
                    self.i += 1;
                    feet.push(Vec::new());
                }
                b'!' => {
                    let Some(last) = steps.last().cloned() else {
                        return self.err("'!' needs a step before it".into());
                    };
                    self.i += 1;
                    steps.push(last);
                }
                b'_' if !self.s.get(self.i + 1).is_some_and(|b| is_word_byte(*b)) => {
                    let Some(last) = steps.last_mut() else {
                        return self.err("'_' needs a step before it".into());
                    };
                    self.i += 1;
                    last.0 += 1.0;
                }
                b']' | b'>' | b')' => return self.err(format!("unexpected '{}'", c as char)),
                _ => {
                    let (w, n, reps) = self.step()?;
                    for _ in 0..reps {
                        steps.push((w, n.clone()));
                    }
                }
            }
        }
        let feet: Vec<_> = feet.into_iter().filter(|f| !f.is_empty()).collect();
        Ok(match feet.len() {
            0 => Node::Rest,
            1 => seq_or_single(feet.into_iter().next().unwrap()),
            _ => Node::Seq(feet.into_iter().map(|f| (1.0, seq_or_single(f))).collect()),
        })
    }

    /// A term and its modifiers. Returns (weight, node, repeat count).
    fn step(&mut self) -> Result<(f64, Node, usize), MiniError> {
        let mut node = self.term()?;
        let mut weight = 1.0;
        let mut reps = 1usize;
        loop {
            match self.peek() {
                Some(b'*') => {
                    self.i += 1;
                    let f = self.factor()?;
                    node = Node::Fast(Box::new(node), f);
                }
                Some(b'/') => {
                    self.i += 1;
                    let f = self.factor()?;
                    node = if f == 0.0 {
                        Node::Rest
                    } else {
                        Node::Slow(Box::new(node), f)
                    };
                }
                Some(b'(') => {
                    self.i += 1;
                    let k = self.int()?;
                    if !self.eat(b',') {
                        return self.err("euclid needs (beats,steps)".into());
                    }
                    let n = self.int()?;
                    let r = if self.eat(b',') { self.int()? } else { 0 };
                    if !self.eat(b')') {
                        return self.err("missing ')'".into());
                    }
                    if !(1..=MAX_FACTOR as i64).contains(&n) {
                        return self.err(format!("euclid steps must be 1 to {MAX_FACTOR}"));
                    }
                    node = Node::Euclid(Box::new(node), k.clamp(0, n), n, r);
                }
                Some(b'!') if self.s.get(self.i + 1).is_some_and(u8::is_ascii_digit) => {
                    self.i += 1;
                    let at = self.i;
                    let n = self.int()?;
                    if !(1..=MAX_FACTOR as i64).contains(&n) {
                        self.i = at;
                        return self.err(format!("repeat count must be 1 to {MAX_FACTOR}"));
                    }
                    reps = n as usize;
                }
                Some(b'@') => {
                    self.i += 1;
                    let at = self.i;
                    let w = self.number()?;
                    if !(w > 0.0 && w <= MAX_FACTOR) {
                        self.i = at;
                        return self
                            .err(format!("weight must be above 0 and at most {MAX_FACTOR}"));
                    }
                    weight = w;
                }
                Some(b'?') => {
                    self.i += 1;
                    self.seed += 1;
                    node = Node::Degrade(Box::new(node), self.seed);
                }
                _ => break,
            }
        }
        Ok((weight, node, reps))
    }

    fn term(&mut self) -> Result<Node, MiniError> {
        self.ws();
        match self.peek() {
            Some(b'~') => {
                self.i += 1;
                Ok(Node::Rest)
            }
            Some(b'[') => {
                self.i += 1;
                let n = self.stack(Some(b']'))?;
                self.i += 1;
                Ok(n)
            }
            Some(b'<') => {
                self.i += 1;
                let n = self.stack(Some(b'>'))?;
                self.i += 1;
                // "<a b, c d e>" alternates each layer on its own
                Ok(match n {
                    Node::Stack(v) => Node::Stack(v.into_iter().map(alt_of).collect()),
                    other => alt_of(other),
                })
            }
            Some(b) if is_word_byte(b) => self.word(),
            Some(_) => self.err(format!("unexpected '{}'", self.ch_str())),
            None => self.err("expected a step".into()),
        }
    }

    fn word(&mut self) -> Result<Node, MiniError> {
        let start = self.i;
        while let Some(b) = self.peek() {
            if b == b'\'' {
                // a quoted run may hold spaces: rice:'we choose'
                let q = self.i;
                self.i += 1;
                while let Some(c) = self.peek() {
                    if c == b'\'' {
                        break;
                    }
                    if c == b'"' || c < 0x20 {
                        return self.err("bad character in quoted words".into());
                    }
                    self.i += 1;
                }
                if self.peek() != Some(b'\'') {
                    self.i = q;
                    return self.err("missing closing '".into());
                }
                self.i += 1;
            } else if is_word_byte(b) {
                self.i += 1;
            } else {
                break;
            }
        }
        Ok(Node::Word(self.src[start..self.i].to_string()))
    }

    fn number(&mut self) -> Result<f64, MiniError> {
        self.ws();
        let start = self.i;
        while matches!(self.peek(), Some(b) if b.is_ascii_alphanumeric() || b == b'.' || b == b'-' || b == b'+')
        {
            self.i += 1;
        }
        let t = &self.src[start..self.i];
        match t.parse::<f64>() {
            Ok(x) if x.is_finite() => Ok(x),
            _ => {
                self.i = start;
                self.err("expected a number".into())
            }
        }
    }

    fn int(&mut self) -> Result<i64, MiniError> {
        let at = self.i;
        let x = self.number()?;
        if x.fract() != 0.0 || x.abs() > 1e9 {
            self.i = at;
            return self.err("expected a whole number".into());
        }
        Ok(x as i64)
    }

    fn factor(&mut self) -> Result<f64, MiniError> {
        let at = self.i;
        let f = self.number()?;
        if !(0.0..=MAX_FACTOR).contains(&f) {
            self.i = at;
            return self.err(format!("speed must be 0 to {MAX_FACTOR}"));
        }
        Ok(f)
    }
}

fn alt_of(n: Node) -> Node {
    match n {
        Node::Seq(v) => Node::Alt(v.into_iter().map(|(_, n)| n).collect()),
        other => other,
    }
}

fn seq_or_single(steps: Vec<(f64, Node)>) -> Node {
    if steps.len() == 1 && steps[0].0 == 1.0 {
        steps.into_iter().next().unwrap().1
    } else {
        Node::Seq(steps)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One cycle as "time:word" strings, sorted.
    fn show(src: &str, c: i128) -> Vec<String> {
        let p = parse(src).unwrap_or_else(|e| panic!("{src:?}: {e}"));
        let mut v: Vec<_> = p
            .onsets(Frac::int(c), Frac::int(c + 1))
            .into_iter()
            .map(|e| format!("{:?}:{}", e.part.begin - Frac::int(c), e.value))
            .collect();
        v.sort();
        v
    }

    #[test]
    fn table_of_valid_patterns() {
        let cases: &[(&str, i128, &[&str])] = &[
            ("bd", 0, &["0:bd"]),
            ("bd sn", 0, &["0:bd", "1/2:sn"]),
            ("bd*2 sn", 0, &["0:bd", "1/2:sn", "1/4:bd"]),
            ("~ hh", 0, &["1/2:hh"]),
            ("[bd sn] hh", 0, &["0:bd", "1/2:hh", "1/4:sn"]),
            ("<a b c>", 1, &["0:b"]),
            ("<a b c>", 5, &["0:c"]),
            ("<a b>, c", 1, &["0:b", "0:c"]),
            ("bd, hh hh", 0, &["0:bd", "0:hh", "1/2:hh"]),
            ("bd(3,8)", 0, &["0:bd", "3/8:bd", "3/4:bd"]),
            ("bd(3,8,2)", 0, &["1/8:bd", "1/2:bd", "3/4:bd"]),
            ("bd ! sn", 0, &["0:bd", "1/3:bd", "2/3:sn"]),
            ("bd!3 sn", 0, &["0:bd", "1/4:bd", "1/2:bd", "3/4:sn"]),
            ("bd@3 sn", 0, &["0:bd", "3/4:sn"]),
            ("bd _ _ sn", 0, &["0:bd", "3/4:sn"]),
            ("bd/2", 0, &["0:bd"]),
            ("bd/2", 1, &[]),
            ("a b . c", 0, &["0:a", "1/2:c", "1/4:b"]),
            ("0.9 -1", 0, &["0:0.9", "1/2:-1"]),
            ("bd:3 c#2", 0, &["0:bd:3", "1/2:c#2"]),
            ("rice:'we choose' ~", 0, &["0:rice:'we choose'"]),
            ("", 0, &[]),
            ("   ", 0, &[]),
            ("~", 0, &[]),
            ("bd*0", 0, &[]),
            ("bd/0", 0, &[]),
            ("bd(0,8)", 0, &[]),
            (
                "bd(12,8)",
                0,
                &[
                    "0:bd", "1/2:bd", "1/4:bd", "1/8:bd", "3/4:bd", "3/8:bd", "5/8:bd", "7/8:bd",
                ],
            ),
            ("héllo 😀", 0, &["0:héllo", "1/2:😀"]),
        ];
        for (src, c, want) in cases {
            let mut want: Vec<String> = want.iter().map(|s| s.to_string()).collect();
            want.sort();
            assert_eq!(show(src, *c), want, "{src:?} cycle {c}");
        }
    }

    #[test]
    fn errors_carry_a_position() {
        let cases: &[(&str, usize)] = &[
            ("[bd sn", 6),
            ("bd ]", 3),
            ("<a b", 4),
            ("bd*", 3),
            ("bd*-1", 3),
            ("bd*1e9", 3),
            ("bd(3)", 4),
            ("bd(3,8", 6),
            ("bd(3,0)", 7),
            ("bd(3,100000)", 12),
            ("bd(1.5,8)", 3),
            ("! bd", 0),
            ("_ bd", 0),
            ("bd@0", 3),
            ("bd!0", 3),
            ("rice:'we", 5),
            ("a $ b", 2),
            ("bd \"x\"", 3),
            ("bd*nan", 3),
        ];
        for (src, pos) in cases {
            let e = parse(src)
                .err()
                .unwrap_or_else(|| panic!("{src:?} should fail"));
            assert_eq!(e.pos, *pos, "{src:?}: {e}");
            assert!(!e.msg.is_empty());
        }
    }

    #[test]
    fn hostile_input_is_refused_not_explosive() {
        // density bombs
        assert!(parse("[bd*256]*256").is_err());
        assert!(parse(&"[".repeat(100)).is_err());
        let deep = format!("{}bd{}", "[".repeat(40), "]".repeat(40));
        assert!(parse(&deep).is_err());
        let long = "bd ".repeat(5000);
        assert!(parse(&long).is_err());
        // control characters are not words
        assert!(parse("bd\u{1}sn").is_err());
        assert!(parse("rice:'a\u{0}b'").is_err());
        // just under the density cap is fine
        assert!(parse("bd*256 sn*256").is_ok());
    }

    #[test]
    fn every_cycle_has_bounded_events_and_onsets_in_range() {
        for src in [
            "bd*16?",
            "<a [b c]*3 d(5,8)>",
            "[a, b c, d e f]*4",
            "a@3 b _ c!2 . d",
        ] {
            let p = parse(src).unwrap();
            let bound = parse_node(src).unwrap().density();
            for c in -3..10 {
                let ev = p.onsets(Frac::int(c), Frac::int(c + 1));
                assert!(ev.len() as f64 <= bound, "{src} {c}");
                for e in ev {
                    assert!(e.part.begin >= Frac::int(c) && e.part.begin < Frac::int(c + 1));
                }
            }
        }
    }
}
