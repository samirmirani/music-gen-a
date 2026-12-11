//! The line language around the mini-notation, after Tidal:
//!
//! ```text
//! -- a comment
//! d1 $ s "bd*4" # gain 1.1
//! d2 $ every 4 (fast 2) $ note "a2 ~ a2 [c3 e3]" # s "saw" # lpf (range 300 2400 sine)
//! d3 $ vox "rice:'we choose' ~ ~ rice:'the moon'" # tune "a minor" # verb 0.4
//! ```
//!
//! Each `dN $ ...` statement is one part. A statement continues on following
//! lines that are indented. A statement with an error is reported and the
//! others still play.

use crate::frac::{Frac, Span};
use crate::mini;
use crate::pattern::{hash3, Event, Pattern};
use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

/// A control value: a number or a word.
#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    N(f64),
    S(String),
}

impl Val {
    pub fn num(&self) -> Option<f64> {
        match self {
            Val::N(x) => Some(*x),
            Val::S(_) => None,
        }
    }
    pub fn str(&self) -> Option<&str> {
        match self {
            Val::S(s) => Some(s),
            Val::N(_) => None,
        }
    }
}

/// What one event says to play: `s`, `note`, `gain`, ...
pub type Ctrl = BTreeMap<String, Val>;
pub type CtrlPat = Pattern<Ctrl>;

/// The most events one cycle of one part may hold.
pub const MAX_DENSITY: f64 = 8192.0;
/// The most parts (`d1` to `d16`).
pub const MAX_PARTS: usize = 16;

#[derive(Clone, Debug, PartialEq)]
pub struct DslError {
    /// 1-based line and column in the section's code.
    pub line: usize,
    pub col: usize,
    pub msg: String,
}

impl fmt::Display for DslError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}:{}: {}", self.line, self.col, self.msg)
    }
}

/// A note from a MIDI phrase, in cycles from the phrase's start (1 bar = 1 cycle).
#[derive(Clone, Debug, PartialEq)]
pub struct PhraseNote {
    pub start: Frac,
    pub dur: Frac,
    pub note: u8,
    pub velocity: u8,
}

/// Looks up the library for `phrase` and `vox`.
pub trait Resolver {
    /// Notes of `name`, bars `from..=to` (1-based), and the length in bars.
    fn phrase(
        &self,
        name: &str,
        from: u32,
        to: u32,
        track: Option<usize>,
    ) -> Result<(Vec<PhraseNote>, u32), String>;
    /// The recording's id and the time span (seconds) of these words in it.
    fn vox(&self, rec: &str, words: &str) -> Result<(String, f64, f64), String>;
}

/// A resolver with an empty library.
pub struct NoLibrary;
impl Resolver for NoLibrary {
    fn phrase(
        &self,
        name: &str,
        _: u32,
        _: u32,
        _: Option<usize>,
    ) -> Result<(Vec<PhraseNote>, u32), String> {
        Err(format!("no MIDI file named '{name}' in the library"))
    }
    fn vox(&self, rec: &str, _: &str) -> Result<(String, f64, f64), String> {
        Err(format!("no recording named '{rec}' in the library"))
    }
}

/// One `dN $ ...` statement.
#[derive(Clone)]
pub struct Part {
    pub id: String,
    /// 1-based first and last line of the statement.
    pub line: usize,
    pub end_line: usize,
    pub pattern: Option<CtrlPat>,
    pub error: Option<DslError>,
}

impl fmt::Debug for Part {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Part")
            .field("id", &self.id)
            .field("line", &self.line)
            .field("error", &self.error)
            .finish()
    }
}

/// Splits code into statements and evaluates each. Lines that are neither a
/// comment, blank, a statement nor its indented continuation are errors.
pub fn eval_program(code: &str, lib: &dyn Resolver) -> (Vec<Part>, Vec<DslError>) {
    let mut stmts: Vec<(usize, usize, String)> = Vec::new(); // (line, end, text)
    let mut errors = Vec::new();
    for (i, raw) in code.lines().enumerate() {
        let ln = i + 1;
        let line = strip_comment(raw);
        if line.trim().is_empty() {
            continue;
        }
        let indented = line.starts_with([' ', '\t']);
        if indented {
            if let Some(last) = stmts.last_mut() {
                last.1 = ln;
                last.2.push('\n');
                last.2.push_str(line);
                continue;
            }
        }
        if line.trim() == "hush" {
            stmts.clear();
            continue;
        }
        stmts.push((ln, ln, line.to_string()));
    }
    let mut parts: Vec<Part> = Vec::new();
    for (line, end_line, text) in stmts {
        let t = text.trim_start();
        let lead = text.len() - t.len();
        let Some((id, rest_at)) = statement_head(t) else {
            errors.push(DslError {
                line,
                col: lead + 1,
                msg: "expected a part like `d1 $ s \"bd*4\"`".into(),
            });
            continue;
        };
        let expr_src = &text[lead + rest_at..];
        let mut part = Part {
            id: id.clone(),
            line,
            end_line,
            pattern: None,
            error: None,
        };
        match eval_expr_at(expr_src, lib) {
            Ok(p) => part.pattern = Some(p),
            Err((off, msg)) => {
                let (l, c) = line_col(&text, lead + rest_at + off);
                part.error = Some(DslError {
                    line: line + l,
                    col: c,
                    msg,
                });
            }
        }
        if let Some(e) = &part.error {
            errors.push(e.clone());
        }
        // a part named twice: the later one wins, as when re-evaluating in Tidal
        parts.retain(|p| p.id != id);
        parts.push(part);
    }
    if parts.len() > MAX_PARTS {
        errors.push(DslError {
            line: parts[MAX_PARTS].line,
            col: 1,
            msg: format!("at most {MAX_PARTS} parts"),
        });
        parts.truncate(MAX_PARTS);
    }
    (parts, errors)
}

fn strip_comment(line: &str) -> &str {
    // "--" outside a string starts a comment
    let mut in_str = false;
    let b = line.as_bytes();
    for i in 0..b.len() {
        match b[i] {
            b'"' => in_str = !in_str,
            b'-' if !in_str && b.get(i + 1) == Some(&b'-') => return &line[..i],
            _ => {}
        }
    }
    line
}

/// `d<1..16> $` at the start; returns the id and the offset after `$`.
fn statement_head(t: &str) -> Option<(String, usize)> {
    let b = t.as_bytes();
    if b.first() != Some(&b'd') {
        return None;
    }
    let mut i = 1;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    let n: usize = t[1..i].parse().ok()?;
    if !(1..=MAX_PARTS).contains(&n) {
        return None;
    }
    let id = format!("d{n}");
    while i < b.len() && (b[i] == b' ' || b[i] == b'\t') {
        i += 1;
    }
    if b.get(i) != Some(&b'$') {
        return None;
    }
    Some((id, i + 1))
}

fn line_col(text: &str, off: usize) -> (usize, usize) {
    let off = off.min(text.len());
    let before = &text[..off];
    let l = before.matches('\n').count();
    let c = before
        .rsplit('\n')
        .next()
        .map(|s| s.chars().count())
        .unwrap_or(0)
        + 1;
    (l, c)
}

/// Evaluates one expression to a pattern; errors carry a byte offset.
pub fn eval_expr_at(src: &str, lib: &dyn Resolver) -> Result<CtrlPat, (usize, String)> {
    let toks = lex(src)?;
    let mut p = ExprParser {
        t: &toks,
        i: 0,
        end: src.len(),
    };
    let e = p.dollar()?;
    if p.i < toks.len() {
        return Err((
            toks[p.i].pos,
            format!("unexpected {}", toks[p.i].kind.describe()),
        ));
    }
    let ev = Evaluator { lib };
    match ev.eval(&e)? {
        Value::Pat(p, _) => {
            let ev = p.query(Span::new(Frac::ZERO, Frac::int(4)));
            let sounds = |m: &Ctrl| {
                m.contains_key("s")
                    || m.contains_key("note")
                    || m.contains_key("n")
                    || m.contains_key("vox")
            };
            if !ev.is_empty() && !ev.iter().any(|e| sounds(&e.value)) {
                return Err((
                    e.pos,
                    "nothing here makes a sound: start with s \"...\", note, phrase or vox".into(),
                ));
            }
            Ok(p)
        }
        Value::Str(s, pos) => Err((
            pos,
            format!("\"{s}\" is not a part yet: say what plays it, like s \"{s}\""),
        )),
        Value::Func(f, _) => Err((e.pos, format!("`{}` needs more arguments", f.name))),
        Value::Num(_) | Value::NumPat(..) => Err((
            e.pos,
            "a number on its own doesn't play: try s \"bd\" # gain 1".into(),
        )),
        Value::List(..) => Err((
            e.pos,
            "a list on its own doesn't play: try stack [ ... ]".into(),
        )),
    }
}

// ---------------------------------------------------------------- lexer

#[derive(Clone, Debug, PartialEq)]
enum Tk {
    Str(String),
    Num(f64),
    Ident(String),
    LParen,
    RParen,
    LBrack,
    RBrack,
    Comma,
    Dollar,
    Hash,
}

impl Tk {
    fn describe(&self) -> String {
        match self {
            Tk::Str(s) => format!("\"{s}\""),
            Tk::Num(n) => format!("{n}"),
            Tk::Ident(s) => format!("`{s}`"),
            Tk::LParen => "'('".into(),
            Tk::RParen => "')'".into(),
            Tk::LBrack => "'['".into(),
            Tk::RBrack => "']'".into(),
            Tk::Comma => "','".into(),
            Tk::Dollar => "'$'".into(),
            Tk::Hash => "'#'".into(),
        }
    }
}

#[derive(Clone, Debug)]
struct Tok {
    kind: Tk,
    pos: usize,
}

fn lex(src: &str) -> Result<Vec<Tok>, (usize, String)> {
    let b = src.as_bytes();
    let mut i = 0;
    let mut out = Vec::new();
    while i < b.len() {
        let c = b[i];
        let pos = i;
        let kind = match c {
            b' ' | b'\t' | b'\n' | b'\r' => {
                i += 1;
                continue;
            }
            b'"' => {
                let start = i + 1;
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    if b[i] == b'\n' {
                        return Err((pos, "string not closed before the end of the line".into()));
                    }
                    i += 1;
                }
                if i >= b.len() {
                    return Err((pos, "string not closed: add a \"".into()));
                }
                i += 1;
                Tk::Str(src[start..i - 1].to_string())
            }
            b'(' => {
                i += 1;
                Tk::LParen
            }
            b')' => {
                i += 1;
                Tk::RParen
            }
            b'[' => {
                i += 1;
                Tk::LBrack
            }
            b']' => {
                i += 1;
                Tk::RBrack
            }
            b',' => {
                i += 1;
                Tk::Comma
            }
            b'$' => {
                i += 1;
                Tk::Dollar
            }
            b'#' => {
                i += 1;
                Tk::Hash
            }
            b'0'..=b'9' | b'-' | b'.' => {
                let start = i;
                i += 1;
                while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'.' || b[i] == b'e') {
                    i += 1;
                }
                let t = &src[start..i];
                match t.parse::<f64>() {
                    Ok(x) if x.is_finite() => Tk::Num(x),
                    _ => return Err((start, format!("`{t}` is not a number"))),
                }
            }
            c if c.is_ascii_alphabetic() || c == b'_' => {
                let start = i;
                while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] == b'\'')
                {
                    i += 1;
                }
                Tk::Ident(src[start..i].to_string())
            }
            _ => {
                let ch = src[i..].chars().next().unwrap_or('?');
                return Err((pos, format!("unexpected character {ch:?}")));
            }
        };
        out.push(Tok { kind, pos });
    }
    Ok(out)
}

// ---------------------------------------------------------------- parser

#[derive(Clone, Debug)]
struct Expr {
    kind: Ex,
    pos: usize,
}

#[derive(Clone, Debug)]
enum Ex {
    Str(String),
    Num(f64),
    Ident(String),
    App(Box<Expr>, Box<Expr>),
    Hash(Box<Expr>, Box<Expr>),
    /// `(# gain 0.8)`
    HashSection(Box<Expr>),
    List(Vec<Expr>),
}

struct ExprParser<'a> {
    t: &'a [Tok],
    i: usize,
    end: usize,
}

const MAX_NEST: usize = 64;

impl ExprParser<'_> {
    fn peek(&self) -> Option<&Tk> {
        self.t.get(self.i).map(|t| &t.kind)
    }
    fn pos(&self) -> usize {
        self.t.get(self.i).map(|t| t.pos).unwrap_or(self.end)
    }

    /// `hashes ($ dollar)?`, right-associative.
    fn dollar(&mut self) -> Result<Expr, (usize, String)> {
        if self.i > 4096 || self.t.len() > 4096 {
            return Err((self.pos(), "expression too long".into()));
        }
        let lhs = self.hashes()?;
        if self.peek() == Some(&Tk::Dollar) {
            self.i += 1;
            if self.peek().is_none() {
                return Err((self.pos(), "nothing after '$'".into()));
            }
            let rhs = self.dollar()?;
            let pos = lhs.pos;
            return Ok(Expr {
                kind: Ex::App(Box::new(lhs), Box::new(rhs)),
                pos,
            });
        }
        Ok(lhs)
    }

    fn hashes(&mut self) -> Result<Expr, (usize, String)> {
        let mut lhs = self.app()?;
        while self.peek() == Some(&Tk::Hash) {
            self.i += 1;
            let rhs = self.app()?;
            let pos = lhs.pos;
            lhs = Expr {
                kind: Ex::Hash(Box::new(lhs), Box::new(rhs)),
                pos,
            };
        }
        Ok(lhs)
    }

    fn app(&mut self) -> Result<Expr, (usize, String)> {
        let mut f = self.atom()?;
        while matches!(
            self.peek(),
            Some(Tk::Str(_) | Tk::Num(_) | Tk::Ident(_) | Tk::LParen | Tk::LBrack)
        ) {
            let a = self.atom()?;
            let pos = f.pos;
            f = Expr {
                kind: Ex::App(Box::new(f), Box::new(a)),
                pos,
            };
        }
        Ok(f)
    }

    fn atom(&mut self) -> Result<Expr, (usize, String)> {
        let pos = self.pos();
        let Some(k) = self.peek().cloned() else {
            return Err((pos, "expected something to play, like s \"bd\"".into()));
        };
        self.i += 1;
        let kind = match k {
            Tk::Str(s) => Ex::Str(s),
            Tk::Num(n) => Ex::Num(n),
            Tk::Ident(s) => Ex::Ident(s),
            Tk::LParen => {
                if self.i > MAX_NEST * 8
                    && self.t[..self.i]
                        .iter()
                        .filter(|t| t.kind == Tk::LParen)
                        .count()
                        > MAX_NEST
                {
                    return Err((pos, "brackets nested too deeply".into()));
                }
                let e = if self.peek() == Some(&Tk::Hash) {
                    self.i += 1;
                    let r = self.app()?;
                    Expr {
                        kind: Ex::HashSection(Box::new(r)),
                        pos,
                    }
                } else {
                    self.dollar()?
                };
                if self.peek() != Some(&Tk::RParen) {
                    return Err((self.pos(), "missing ')'".into()));
                }
                self.i += 1;
                return Ok(e);
            }
            Tk::LBrack => {
                let mut items = Vec::new();
                if self.peek() != Some(&Tk::RBrack) {
                    loop {
                        items.push(self.dollar()?);
                        if self.peek() == Some(&Tk::Comma) {
                            self.i += 1;
                            continue;
                        }
                        break;
                    }
                }
                if self.peek() != Some(&Tk::RBrack) {
                    return Err((self.pos(), "missing ']'".into()));
                }
                self.i += 1;
                Ex::List(items)
            }
            other => return Err((pos, format!("unexpected {}", other.describe()))),
        };
        Ok(Expr { kind, pos })
    }
}

// ---------------------------------------------------------------- evaluator

type NumPat = Pattern<f64>;

#[derive(Clone)]
enum Value {
    Num(f64),
    Str(String, usize),
    NumPat(NumPat, f64),
    Pat(CtrlPat, f64),
    Func(Arc<Builtin>, Vec<(Value, usize)>),
    List(Vec<(Value, usize)>),
}

pub struct Builtin {
    pub name: &'static str,
    pub arity: usize,
    pub help: &'static str,
    kind: BK,
}

#[derive(Clone, Copy)]
enum BK {
    Sound,
    Note,
    N,
    Phrase,
    Vox,
    Param(&'static str),
    StrParam(&'static str),
    Fast,
    Slow,
    Every,
    Rev,
    Degrade,
    Stack,
    Cat,
    Fastcat,
    Range,
    Signal(fn(f64) -> f64),
    Rand,
    HashWith,
}

fn sig_sine(x: f64) -> f64 {
    0.5 + 0.5 * (x * std::f64::consts::TAU).sin()
}
fn sig_cosine(x: f64) -> f64 {
    0.5 + 0.5 * (x * std::f64::consts::TAU).cos()
}
fn sig_saw(x: f64) -> f64 {
    x.rem_euclid(1.0)
}
fn sig_isaw(x: f64) -> f64 {
    1.0 - x.rem_euclid(1.0)
}
fn sig_tri(x: f64) -> f64 {
    let f = x.rem_euclid(1.0);
    if f < 0.5 {
        f * 2.0
    } else {
        2.0 - f * 2.0
    }
}
fn sig_square(x: f64) -> f64 {
    if x.rem_euclid(1.0) < 0.5 {
        0.0
    } else {
        1.0
    }
}

macro_rules! b {
    ($n:expr, $a:expr, $k:expr, $h:expr) => {
        Builtin {
            name: $n,
            arity: $a,
            help: $h,
            kind: $k,
        }
    };
}

/// Every function the language knows, with one line of help each.
pub fn builtins() -> Vec<Builtin> {
    vec![
        b!(
            "s",
            1,
            BK::Sound,
            "s \"bd*4 sn\": play sounds (drums, synths or samples); \"bd:3\" picks the 4th sample"
        ),
        b!("sound", 1, BK::Sound, "same as s"),
        b!(
            "note",
            1,
            BK::Note,
            "note \"a2 c3 e3\": pitches as names (c4 = middle C) or numbers (0 = middle C)"
        ),
        b!(
            "n",
            1,
            BK::N,
            "n \"0 2\": sample number, or a note number for synths"
        ),
        b!(
            "phrase",
            1,
            BK::Phrase,
            "phrase \"toccata:3-4\": bars 3 to 4 of a MIDI file, looped (add :2 for track 2)"
        ),
        b!(
            "vox",
            1,
            BK::Vox,
            "vox \"rice:'we choose' ~\": words from a recording, by its transcript"
        ),
        b!(
            "gain",
            1,
            BK::Param("gain"),
            "gain 1.2: loudness (1 is normal)"
        ),
        b!(
            "lpf",
            1,
            BK::Param("lpf"),
            "lpf 800: low-pass filter cutoff in Hz"
        ),
        b!("cutoff", 1, BK::Param("lpf"), "same as lpf"),
        b!(
            "hpf",
            1,
            BK::Param("hpf"),
            "hpf 200: high-pass filter cutoff in Hz"
        ),
        b!(
            "resonance",
            1,
            BK::Param("resonance"),
            "resonance 0.3: filter resonance, 0 to 1"
        ),
        b!(
            "verb",
            1,
            BK::Param("verb"),
            "verb 0.4: reverb send, 0 to 1"
        ),
        b!("room", 1, BK::Param("verb"), "same as verb"),
        b!(
            "delay",
            1,
            BK::Param("delay"),
            "delay 0.3: echo send, 0 to 1"
        ),
        b!(
            "delaytime",
            1,
            BK::Param("delaytime"),
            "delaytime 0.1875: echo time in cycles (3/16 by default)"
        ),
        b!(
            "delayfb",
            1,
            BK::Param("delayfb"),
            "delayfb 0.5: echo feedback, 0 to 0.95"
        ),
        b!(
            "pan",
            1,
            BK::Param("pan"),
            "pan 0.5: placement, 0 left to 1 right"
        ),
        b!(
            "speed",
            1,
            BK::Param("speed"),
            "speed 2: playback speed of samples and vocals (pitch follows)"
        ),
        b!(
            "stutter",
            1,
            BK::Param("stutter"),
            "stutter 4: repeat the start of each sound 4 times"
        ),
        b!("cut", 1, BK::Param("cut"), "cut 1: a new sound in the part stops the one before. Vocals do this already, so two vocals starting together play only the last: cut 0 lets them overlap"),
        b!(
            "shape",
            1,
            BK::Param("shape"),
            "shape 0.5: drive and distortion, 0 to 1"
        ),
        b!(
            "attack",
            1,
            BK::Param("attack"),
            "attack 0.01: fade-in in seconds"
        ),
        b!(
            "release",
            1,
            BK::Param("release"),
            "release 0.2: fade-out in seconds"
        ),
        b!(
            "legato",
            1,
            BK::Param("legato"),
            "legato 0.5: note length relative to its step"
        ),
        b!(
            "velocity",
            1,
            BK::Param("velocity"),
            "velocity 100: how hard a sampled note is played, 1 to 127 (picks the piano's layer)"
        ),
        b!(
            "octave",
            1,
            BK::Param("octave"),
            "octave 3: shifts note numbers (default 5 = middle C)"
        ),
        b!(
            "tune",
            1,
            BK::StrParam("tune"),
            "tune \"a minor\": snap vocals to a key's notes (auto-tune); \"off\" to stop"
        ),
        b!("fast", 2, BK::Fast, "fast 2 $ ...: play twice as fast"),
        b!("slow", 2, BK::Slow, "slow 2 $ ...: play half as fast"),
        b!(
            "every",
            3,
            BK::Every,
            "every 4 (fast 2) $ ...: change every 4th cycle"
        ),
        b!("rev", 1, BK::Rev, "rev $ ...: each cycle backwards"),
        b!(
            "degrade",
            1,
            BK::Degrade,
            "degrade $ ...: drop about half the events"
        ),
        b!(
            "stack",
            1,
            BK::Stack,
            "stack [a, b]: play patterns together"
        ),
        b!("cat", 1, BK::Cat, "cat [a, b]: one pattern per cycle"),
        b!(
            "fastcat",
            1,
            BK::Fastcat,
            "fastcat [a, b]: all patterns in one cycle"
        ),
        b!(
            "range",
            3,
            BK::Range,
            "range 300 2400 sine: scale a 0..1 signal"
        ),
        b!(
            "sine",
            0,
            BK::Signal(sig_sine),
            "sine: smooth 0..1 wave, once per cycle"
        ),
        b!(
            "cosine",
            0,
            BK::Signal(sig_cosine),
            "cosine: sine, a quarter cycle on"
        ),
        b!(
            "saw",
            0,
            BK::Signal(sig_saw),
            "saw: ramp 0 to 1 each cycle (as a signal; s \"saw\" is the synth)"
        ),
        b!("isaw", 0, BK::Signal(sig_isaw), "isaw: ramp 1 to 0"),
        b!("tri", 0, BK::Signal(sig_tri), "tri: up then down"),
        b!("square", 0, BK::Signal(sig_square), "square: 0 then 1"),
        b!(
            "rand",
            0,
            BK::Rand,
            "rand: a random 0..1 value, the same each time"
        ),
    ]
}

fn find_builtin(name: &str) -> Option<Arc<Builtin>> {
    builtins()
        .into_iter()
        .find(|b| b.name == name)
        .map(Arc::new)
}

struct Evaluator<'a> {
    lib: &'a dyn Resolver,
}

type R<T> = Result<T, (usize, String)>;

fn check_density(d: f64, pos: usize) -> R<f64> {
    if d <= MAX_DENSITY {
        Ok(d)
    } else {
        Err((
            pos,
            format!("too many events per cycle (over {MAX_DENSITY})"),
        ))
    }
}

fn mini_err(base: usize, e: mini::MiniError) -> (usize, String) {
    // +1 for the opening quote
    (base + 1 + e.pos, e.msg)
}

/// Note names to numbers: c4 = 60 (middle C), a2 = 45; plain numbers are
/// semitones from middle C, as in Tidal.
pub fn note_number(w: &str) -> Option<f64> {
    if let Ok(x) = w.parse::<f64>() {
        return x.is_finite().then_some(60.0 + x);
    }
    let b = w.as_bytes();
    let pc: i32 = match b.first()?.to_ascii_lowercase() {
        b'c' => 0,
        b'd' => 2,
        b'e' => 4,
        b'f' => 5,
        b'g' => 7,
        b'a' => 9,
        b'b' => 11,
        _ => return None,
    };
    let mut i = 1;
    let mut acc = 0;
    while i < b.len() && matches!(b[i], b'#' | b's' | b'f') {
        acc += if b[i] == b'f' { -1 } else { 1 };
        i += 1;
    }
    let oct: i32 = if i == b.len() {
        4
    } else {
        w[i..].parse().ok()?
    };
    if !(-1..=9).contains(&oct) {
        return None;
    }
    Some(((oct + 1) * 12 + pc + acc) as f64)
}

impl Evaluator<'_> {
    fn eval(&self, e: &Expr) -> R<Value> {
        match &e.kind {
            Ex::Num(n) => Ok(Value::Num(*n)),
            Ex::Str(s) => Ok(Value::Str(s.clone(), e.pos)),
            Ex::Ident(name) => {
                let b = find_builtin(name).ok_or_else(|| (e.pos, unknown_name(name)))?;
                if b.arity == 0 {
                    self.apply_full(&b, vec![], e.pos)
                } else {
                    Ok(Value::Func(b, vec![]))
                }
            }
            Ex::List(items) => Ok(Value::List(
                items
                    .iter()
                    .map(|i| Ok((self.eval(i)?, i.pos)))
                    .collect::<R<_>>()?,
            )),
            Ex::App(f, a) => {
                let fv = self.eval(f)?;
                let av = self.eval(a)?;
                self.apply(fv, av, a.pos, f.pos)
            }
            Ex::Hash(l, r) => {
                let lv = self.eval(l)?;
                let rv = self.eval(r)?;
                self.hash(lv, l.pos, rv, r.pos)
            }
            Ex::HashSection(r) => {
                let rv = self.eval(r)?;
                let hw = Arc::new(b!("(# ...)", 2, BK::HashWith, ""));
                Ok(Value::Func(hw, vec![(rv, r.pos)]))
            }
        }
    }

    fn apply(&self, f: Value, a: Value, apos: usize, fpos: usize) -> R<Value> {
        match f {
            Value::Func(b, mut args) => {
                args.push((a, apos));
                if args.len() == b.arity {
                    self.apply_full(&b, args, fpos)
                } else {
                    Ok(Value::Func(b, args))
                }
            }
            Value::Str(s, _) => Err((
                fpos,
                format!("\"{s}\" is not a function: did you forget # or $?"),
            )),
            _ => Err((
                fpos,
                "this is not a function: did you forget # or $?".into(),
            )),
        }
    }

    fn hash(&self, l: Value, lpos: usize, r: Value, rpos: usize) -> R<Value> {
        let (lp, d) = self.ctrl(l, lpos)?;
        let (rp, _) = self.ctrl(r, rpos)?;
        Ok(Value::Pat(
            lp.app_left(&rp, |a, b| {
                let mut m = a.clone();
                for (k, v) in b {
                    m.insert(k.clone(), v.clone());
                }
                m
            }),
            d,
        ))
    }

    fn ctrl(&self, v: Value, pos: usize) -> R<(CtrlPat, f64)> {
        match v {
            Value::Pat(p, d) => Ok((p, d)),
            Value::Func(b, args) => Err((
                pos,
                format!(
                    "`{}` needs {} more argument(s)",
                    b.name,
                    b.arity - args.len()
                ),
            )),
            Value::Str(s, _) => Err((
                pos,
                format!("\"{s}\" on its own: say what it is, like s \"{s}\" or gain \"{s}\""),
            )),
            Value::Num(_) | Value::NumPat(..) => {
                Err((pos, "a number here needs a name, like gain 0.8".into()))
            }
            Value::List(_) => Err((pos, "a list here needs stack or cat".into())),
        }
    }

    fn num_pat(&self, v: Value, pos: usize) -> R<(NumPat, f64)> {
        match v {
            Value::Num(x) => Ok((Pattern::pure(x), 1.0)),
            Value::NumPat(p, d) => Ok((p, d)),
            Value::Str(s, spos) => {
                let node = mini::parse_node(&s).map_err(|e| mini_err(spos, e))?;
                let bad = first_bad_word(&node, |w| {
                    w.parse::<f64>().ok().filter(|x| x.is_finite()).is_some()
                });
                if let Some(w) = bad {
                    return Err((spos, format!("`{w}` is not a number")));
                }
                let d = node.density();
                Ok((
                    node.to_pattern().fmap(|w| w.parse::<f64>().unwrap_or(0.0)),
                    d,
                ))
            }
            _ => Err((pos, "expected a number or a pattern of numbers".into())),
        }
    }

    /// A single number, for speeds and counts.
    fn number(&self, v: &Value, pos: usize) -> R<f64> {
        match v {
            Value::Num(x) => Ok(*x),
            Value::Str(s, _) => s
                .trim()
                .parse::<f64>()
                .ok()
                .filter(|x| x.is_finite())
                .ok_or_else(|| (pos, format!("expected a number, got \"{s}\""))),
            _ => Err((pos, "expected a number".into())),
        }
    }

    fn words(&self, v: Value, pos: usize) -> R<(mini::Node, usize)> {
        match v {
            Value::Str(s, spos) => Ok((mini::parse_node(&s).map_err(|e| mini_err(spos, e))?, spos)),
            _ => Err((pos, "expected a \"quoted pattern\"".into())),
        }
    }

    fn apply_full(&self, b: &Builtin, mut args: Vec<(Value, usize)>, fpos: usize) -> R<Value> {
        let arg = |args: &mut Vec<(Value, usize)>| args.remove(0);
        match b.kind {
            BK::Sound => {
                let (v, pos) = arg(&mut args);
                let (node, spos) = self.words(v, pos)?;
                if let Some(w) = first_bad_word(&node, |w| sound_name(w).is_some()) {
                    return Err((spos, format!("`{w}` is not a sound name")));
                }
                let d = node.density();
                Ok(Value::Pat(
                    node.to_pattern().fmap(|w| {
                        let (name, n) = sound_name(w).unwrap_or((w.to_string(), None));
                        let mut m = Ctrl::new();
                        m.insert("s".into(), Val::S(name));
                        if let Some(n) = n {
                            m.insert("n".into(), Val::N(n as f64));
                        }
                        m
                    }),
                    d,
                ))
            }
            BK::Note | BK::N => {
                let (v, pos) = arg(&mut args);
                let key = if matches!(b.kind, BK::Note) {
                    "note"
                } else {
                    "n"
                };
                let (p, d) = match v {
                    Value::Str(s, spos) => {
                        let node = mini::parse_node(&s).map_err(|e| mini_err(spos, e))?;
                        let ok: fn(&str) -> bool = if matches!(b.kind, BK::Note) {
                            |w| note_number(w).is_some()
                        } else {
                            |w| w.parse::<f64>().is_ok_and(f64::is_finite)
                        };
                        if let Some(w) = first_bad_word(&node, ok) {
                            return Err((spos, format!("`{w}` is not a note")));
                        }
                        let d = node.density();
                        let is_note = matches!(b.kind, BK::Note);
                        (
                            node.to_pattern().fmap(move |w| {
                                if is_note {
                                    note_number(w).unwrap_or(60.0)
                                } else {
                                    w.parse().unwrap_or(0.0)
                                }
                            }),
                            d,
                        )
                    }
                    other => {
                        let (p, d) = self.num_pat(other, pos)?;
                        if matches!(b.kind, BK::Note) {
                            (p.fmap(|x| x + 60.0), d)
                        } else {
                            (p, d)
                        }
                    }
                };
                Ok(Value::Pat(
                    p.fmap(move |x| Ctrl::from([(key.to_string(), Val::N(*x))])),
                    d,
                ))
            }
            BK::Phrase => {
                let (v, pos) = arg(&mut args);
                let Value::Str(s, spos) = v else {
                    return Err((
                        pos,
                        "phrase takes \"name:bars\", like \"toccata:3-4\"".into(),
                    ));
                };
                let (name, from, to, track) = parse_phrase_ref(&s).map_err(|m| (spos, m))?;
                let (notes, bars) = self
                    .lib
                    .phrase(&name, from, to, track)
                    .map_err(|m| (spos, m))?;
                Ok(Value::Pat(looped_notes(notes, bars.max(1)), 64.0))
            }
            BK::Vox => {
                let (v, pos) = arg(&mut args);
                let (node, spos) = self.words(v, pos)?;
                // resolve every distinct word reference now, so errors show here
                let mut refs = Vec::new();
                collect_words(&node, &mut refs);
                let mut table = BTreeMap::new();
                for w in refs {
                    let (rec, words) = split_vox_ref(&w).map_err(|m| (spos, m))?;
                    let hit = self.lib.vox(&rec, &words).map_err(|m| (spos, m))?;
                    table.insert(w, hit);
                }
                let d = node.density();
                Ok(Value::Pat(
                    node.to_pattern().fmap(move |w| {
                        let (rec, from, to) = table.get(w).cloned().unwrap_or_default();
                        Ctrl::from([
                            ("vox".to_string(), Val::S(rec)),
                            ("from".to_string(), Val::N(from)),
                            ("to".to_string(), Val::N(to)),
                        ])
                    }),
                    d,
                ))
            }
            BK::Param(key) => {
                let (v, pos) = arg(&mut args);
                let (p, d) = self.num_pat(v, pos)?;
                Ok(Value::Pat(
                    p.fmap(move |x| Ctrl::from([(key.to_string(), Val::N(*x))])),
                    d,
                ))
            }
            BK::StrParam(key) => {
                let (v, pos) = arg(&mut args);
                let Value::Str(s, spos) = v else {
                    return Err((pos, format!("{key} takes a \"quoted\" value")));
                };
                if key == "tune" {
                    crate::tune::Scale::parse(&s).map_err(|m| (spos, m))?;
                }
                Ok(Value::Pat(
                    Pattern::pure(Ctrl::from([(key.to_string(), Val::S(s))])),
                    1.0,
                ))
            }
            BK::Fast | BK::Slow => {
                let (fv, fp) = arg(&mut args);
                let (pv, pp) = arg(&mut args);
                let f = self.number(&fv, fp)?;
                if !(0.0..=64.0).contains(&f) {
                    return Err((fp, "speed must be 0 to 64".into()));
                }
                let fr = Frac::from_f64(f).ok_or((fp, "bad speed".to_string()))?;
                let fast = matches!(b.kind, BK::Fast);
                match pv {
                    Value::Pat(p, d) => {
                        let nd = if fast {
                            check_density(d * f.ceil().max(1.0), fpos)?
                        } else {
                            d
                        };
                        Ok(Value::Pat(if fast { p.fast(fr) } else { p.slow(fr) }, nd))
                    }
                    Value::NumPat(p, d) => {
                        Ok(Value::NumPat(if fast { p.fast(fr) } else { p.slow(fr) }, d))
                    }
                    other => {
                        let (p, d) = self.ctrl(other, pp)?;
                        Ok(Value::Pat(p, d))
                    }
                }
            }
            BK::Every => {
                let (nv, np) = arg(&mut args);
                let (fv, fp) = arg(&mut args);
                let (pv, pp) = arg(&mut args);
                let n = self.number(&nv, np)?;
                if !((1.0..=1024.0).contains(&n) && n.fract() == 0.0) {
                    return Err((np, "every needs a whole number from 1 to 1024".into()));
                }
                let (p, d) = self.ctrl(pv, pp)?;
                let Value::Func(..) = fv else {
                    return Err((
                        fp,
                        "every needs a function in brackets, like (fast 2)".into(),
                    ));
                };
                // apply the function once to learn the transformed pattern
                let t = self.apply(fv, Value::Pat(p.clone(), d), pp, fp)?;
                let (tp, td) = self.ctrl(t, fp)?;
                let n = n as i128;
                let out = Pattern::new(move |span: Span| {
                    if span.begin.sam().num().rem_euclid(n) == 0 {
                        tp.query(span)
                    } else {
                        p.query(span)
                    }
                });
                Ok(Value::Pat(split_cycles(out), d.max(td)))
            }
            BK::Rev | BK::Degrade => {
                let (pv, pp) = arg(&mut args);
                let (p, d) = self.ctrl(pv, pp)?;
                Ok(Value::Pat(
                    if matches!(b.kind, BK::Rev) {
                        p.rev()
                    } else {
                        p.degrade(7)
                    },
                    d,
                ))
            }
            BK::Stack | BK::Cat | BK::Fastcat => {
                let (lv, lp) = arg(&mut args);
                let Value::List(items) = lv else {
                    return Err((lp, format!("{} takes a list: [a, b]", b.name)));
                };
                let mut ps = Vec::new();
                let mut ds = Vec::new();
                for (v, pos) in items {
                    let (p, d) = self.ctrl(v, pos)?;
                    ps.push(p);
                    ds.push(d);
                }
                let n = ps.len() as f64;
                let (p, d) = match b.kind {
                    BK::Stack => (Pattern::stack(ps), ds.iter().sum()),
                    BK::Cat => (Pattern::slowcat(ps), ds.iter().cloned().fold(0.0, f64::max)),
                    _ => (
                        Pattern::fastcat(ps),
                        ds.iter().cloned().fold(0.0, f64::max) * n,
                    ),
                };
                Ok(Value::Pat(p, check_density(d, fpos)?))
            }
            BK::Range => {
                let (lo, lp) = arg(&mut args);
                let (hi, hp) = arg(&mut args);
                let (sv, sp) = arg(&mut args);
                let lo = self.number(&lo, lp)?;
                let hi = self.number(&hi, hp)?;
                let (s, d) = self.num_pat(sv, sp)?;
                Ok(Value::NumPat(s.fmap(move |x| lo + (hi - lo) * x), d))
            }
            BK::Signal(f) => Ok(Value::NumPat(Pattern::signal(move |t| f(t.to_f64())), 1.0)),
            BK::Rand => Ok(Value::NumPat(
                Pattern::signal(|t: Frac| {
                    (hash3(99, t.num() as u64, t.den() as u64) % 10_000) as f64 / 10_000.0
                }),
                1.0,
            )),
            BK::HashWith => {
                let (rv, rp) = arg(&mut args);
                let (lv, lp) = arg(&mut args);
                self.hash(lv, lp, rv, rp)
            }
        }
    }
}

fn split_cycles(p: CtrlPat) -> CtrlPat {
    Pattern::new(move |span: Span| span.cycles().into_iter().flat_map(|s| p.query(s)).collect())
}

fn unknown_name(name: &str) -> String {
    let names: Vec<_> = builtins().into_iter().map(|b| b.name).collect();
    let near = names.iter().find(|n| close(n, name));
    match near {
        Some(n) => format!("unknown name `{name}`: did you mean `{n}`?"),
        None => format!("unknown name `{name}`"),
    }
}

fn close(a: &str, b: &str) -> bool {
    // edit distance at most 1, for short typos
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    if a.len().abs_diff(b.len()) > 1 || a.len() > 32 || b.len() > 32 {
        return false;
    }
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut cur = vec![i; b.len() + 1];
        for j in 1..=b.len() {
            cur[j] = (prev[j] + 1)
                .min(cur[j - 1] + 1)
                .min(prev[j - 1] + usize::from(a[i - 1] != b[j - 1]));
        }
        prev = cur;
    }
    prev[b.len()] <= 1
}

fn first_bad_word(n: &mini::Node, ok: impl Fn(&str) -> bool + Copy) -> Option<String> {
    let mut ws = Vec::new();
    collect_words(n, &mut ws);
    ws.into_iter().find(|w| !ok(w))
}

fn collect_words(n: &mini::Node, out: &mut Vec<String>) {
    use mini::Node::*;
    match n {
        Word(w) => {
            if !out.contains(w) {
                out.push(w.clone())
            }
        }
        Rest => {}
        Seq(v) => v.iter().for_each(|(_, n)| collect_words(n, out)),
        Stack(v) | Alt(v) => v.iter().for_each(|n| collect_words(n, out)),
        Fast(n, _) | Slow(n, _) | Euclid(n, ..) | Degrade(n, _) => collect_words(n, out),
    }
}

/// `bd` or `bd:3` to a name and sample number.
fn sound_name(w: &str) -> Option<(String, Option<u32>)> {
    let (name, n) = match w.split_once(':') {
        Some((a, b)) => (a, Some(b.parse::<u32>().ok().filter(|n| *n < 10_000)?)),
        None => (w, None),
    };
    let ok = !name.is_empty()
        && name.len() <= 64
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    ok.then(|| (name.to_string(), n))
}

/// `toccata:3-4`, `toccata:3`, `toccata`, `toccata:3-4:2`.
pub fn parse_phrase_ref(s: &str) -> Result<(String, u32, u32, Option<usize>), String> {
    let mut it = s.trim().split(':');
    let name = it.next().unwrap_or("").to_string();
    if name.is_empty() {
        return Err("phrase needs a MIDI file name, like \"toccata:3-4\"".into());
    }
    let bars = it.next();
    let track = it.next();
    if it.next().is_some() {
        return Err("phrase is \"name:bars[:track]\"".into());
    }
    let bad = || {
        format!(
            "bars must look like 3 or 3-4 (1 to 9999), got \"{}\"",
            bars.unwrap_or("")
        )
    };
    let (from, to) = match bars {
        None => (1, 4),
        Some(b) => {
            let (a, z) = b.split_once('-').unwrap_or((b, b));
            let a: u32 = a.trim().parse().map_err(|_| bad())?;
            let z: u32 = z.trim().parse().map_err(|_| bad())?;
            if a == 0 || z < a || z > 9999 || z - a >= 64 {
                return Err(bad() + " (and at most 64 bars)");
            }
            (a, z)
        }
    };
    let track = match track {
        None => None,
        Some(t) => Some(
            t.parse::<usize>()
                .ok()
                .filter(|t| *t >= 1 && *t <= 256)
                .ok_or("track must be 1 to 256")?,
        ),
    };
    Ok((name, from, to, track))
}

/// `rice:'we choose'` (or `rice:we`) to the recording and the words.
pub fn split_vox_ref(w: &str) -> Result<(String, String), String> {
    let Some((rec, words)) = w.split_once(':') else {
        return Err(format!("vox words look like rec:'some words', got `{w}`"));
    };
    let words = words.trim_matches('\'').trim();
    if rec.is_empty() || words.is_empty() {
        return Err(format!("vox words look like rec:'some words', got `{w}`"));
    }
    Ok((rec.to_string(), words.to_string()))
}

/// MIDI notes as a pattern that repeats every `bars` cycles.
fn looped_notes(notes: Vec<PhraseNote>, bars: u32) -> CtrlPat {
    let period = Frac::int(bars as i128);
    let notes: Arc<Vec<PhraseNote>> = Arc::new(notes);
    Pattern::new(move |span: Span| {
        let mut out = Vec::new();
        let k0 = (span.begin / period).floor().num() - 1;
        let k1 = (span.end / period).floor().num() + 1;
        for k in k0..=k1 {
            let off = period * Frac::int(k);
            for n in notes.iter() {
                let whole = Span::new(off + n.start, off + n.start + n.dur);
                if let Some(part) = whole.sect(span) {
                    out.push(Event {
                        whole: Some(whole),
                        part,
                        value: Ctrl::from([
                            ("note".to_string(), Val::N(n.note as f64)),
                            (
                                "gain".to_string(),
                                Val::N(0.4 + 0.6 * n.velocity as f64 / 127.0),
                            ),
                            ("velocity".to_string(), Val::N(n.velocity as f64)),
                        ]),
                    });
                }
            }
        }
        out
    })
}

/// Onset lights: for each cycle in `[from, from+cycles)`, which of 16 steps
/// start a sound.
pub fn steps(p: &CtrlPat, from: i128, cycles: usize) -> Vec<[bool; 16]> {
    (0..cycles as i128)
        .map(|i| {
            let c = from + i;
            let mut s = [false; 16];
            for e in p.onsets(Frac::int(c), Frac::int(c + 1)) {
                let x = ((e.part.begin - Frac::int(c)).to_f64() * 16.0).floor() as usize;
                s[x.min(15)] = true;
            }
            s
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Lib;
    impl Resolver for Lib {
        fn phrase(
            &self,
            name: &str,
            from: u32,
            to: u32,
            _: Option<usize>,
        ) -> Result<(Vec<PhraseNote>, u32), String> {
            if name != "toccata" {
                return NoLibrary.phrase(name, from, to, None);
            }
            Ok((
                vec![
                    PhraseNote {
                        start: Frac::ZERO,
                        dur: Frac::new(1, 4),
                        note: 69,
                        velocity: 127,
                    },
                    PhraseNote {
                        start: Frac::new(5, 4),
                        dur: Frac::new(1, 4),
                        note: 67,
                        velocity: 64,
                    },
                ],
                to - from + 1,
            ))
        }
        fn vox(&self, rec: &str, words: &str) -> Result<(String, f64, f64), String> {
            match (rec, words) {
                ("rice", "we choose") => Ok(("rice".into(), 412.1, 412.9)),
                ("rice", "the moon") => Ok(("rice".into(), 413.6, 414.2)),
                ("rice", w) => Err(format!("no words '{w}' in rice")),
                _ => NoLibrary.vox(rec, words),
            }
        }
    }

    fn one(src: &str) -> CtrlPat {
        eval_expr_at(src, &Lib).unwrap_or_else(|e| panic!("{src}: {e:?}"))
    }
    fn vals(p: &CtrlPat, c: i128) -> Vec<Ctrl> {
        p.onsets(Frac::int(c), Frac::int(c + 1))
            .into_iter()
            .map(|e| e.value)
            .collect()
    }

    #[test]
    fn sounds_and_params() {
        let v = vals(&one("s \"bd:3 hh\" # gain 1.2"), 0);
        assert_eq!(v.len(), 2);
        assert_eq!(v[0]["s"], Val::S("bd".into()));
        assert_eq!(v[0]["n"], Val::N(3.0));
        assert_eq!(v[1]["gain"], Val::N(1.2));
        // structure from the left
        let v = vals(&one("s \"bd\" # gain \"0.5 0.9\""), 0);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0]["gain"], Val::N(0.5));
        // later # wins
        let v = vals(&one("s \"bd\" # gain 1 # gain 2"), 0);
        assert_eq!(v[0]["gain"], Val::N(2.0));
    }

    #[test]
    fn notes_by_name_and_number() {
        let cases = [
            ("c4", 60.0),
            ("a4", 69.0),
            ("a2", 45.0),
            ("c#4", 61.0),
            ("ef4", 63.0),
            ("c", 60.0),
            ("0", 60.0),
            ("-12", 48.0),
            ("7", 67.0),
            ("b-1", 11.0),
            ("g9", 127.0),
        ];
        for (w, n) in cases {
            assert_eq!(note_number(w), Some(n), "{w}");
        }
        for w in ["h4", "c10", "c-2", "", "c4x", "nan", "inf"] {
            assert_eq!(note_number(w), None, "{w}");
        }
        let v = vals(&one("note \"a2 c3\" # s \"saw\""), 0);
        assert_eq!(v[0]["note"], Val::N(45.0));
        assert_eq!(v[1]["s"], Val::S("saw".into()));
    }

    #[test]
    fn dollar_every_fast_and_sections() {
        let p = one("every 2 (fast 2) $ s \"bd sn\"");
        assert_eq!(vals(&p, 0).len(), 4);
        assert_eq!(vals(&p, 1).len(), 2);
        let p = one("every 2 (# gain 0.5) $ s \"bd\"");
        assert_eq!(vals(&p, 0)[0]["gain"], Val::N(0.5));
        assert!(!vals(&p, 1)[0].contains_key("gain"));
        assert_eq!(
            vals(&one("slow 2 $ s \"bd sn\""), 1)[0]["s"],
            Val::S("sn".into())
        );
        assert_eq!(
            vals(&one("rev $ s \"bd sn\""), 0)[0]["s"],
            Val::S("sn".into())
        );
        assert_eq!(vals(&one("stack [s \"bd\", s \"hh*2\"]"), 0).len(), 3);
        assert_eq!(vals(&one("cat [s \"bd\", s \"hh*2\"]"), 1).len(), 2);
        assert_eq!(vals(&one("fastcat [s \"bd\", s \"hh*2\"]"), 0).len(), 3);
    }

    #[test]
    fn signals_and_range() {
        let v = vals(&one("s \"x*4\" # lpf (range 100 200 saw)"), 0);
        let got: Vec<f64> = v.iter().map(|m| m["lpf"].num().unwrap()).collect();
        assert_eq!(got, vec![100.0, 125.0, 150.0, 175.0]);
        let v = vals(&one("s \"x*8\" # pan rand"), 3);
        for m in v {
            let x = m["pan"].num().unwrap();
            assert!((0.0..1.0).contains(&x));
        }
        for sig in ["sine", "cosine", "saw", "isaw", "tri", "square"] {
            let v = vals(&one(&format!("s \"x*16\" # gain {sig}")), 0);
            assert!(
                v.iter()
                    .all(|m| (0.0..=1.0).contains(&m["gain"].num().unwrap())),
                "{sig}"
            );
        }
    }

    #[test]
    fn phrase_loops_over_its_bars() {
        let p = one("phrase \"toccata:3-4\" # s \"supersaw\"");
        assert_eq!(vals(&p, 0).len(), 1);
        assert_eq!(vals(&p, 1).len(), 1);
        assert_eq!(vals(&p, 2)[0]["note"], Val::N(69.0));
        assert_eq!(vals(&p, -1)[0]["note"], Val::N(67.0));
    }

    #[test]
    fn vox_resolves_words() {
        let p = one("vox \"rice:'we choose' ~ rice:'the moon'\" # tune \"a minor\"");
        let v = vals(&p, 0);
        assert_eq!(v.len(), 2);
        assert_eq!(v[0]["vox"], Val::S("rice".into()));
        assert_eq!(v[0]["from"], Val::N(412.1));
        assert_eq!(v[1]["tune"], Val::S("a minor".into()));
    }

    #[test]
    fn expression_errors_point_at_the_problem() {
        let cases: &[(&str, usize, &str)] = &[
            ("s \"bd", 2, "not closed"),
            ("sx \"bd\"", 0, "did you mean `s`"),
            ("s \"bd*\"", 6, "number"),
            ("s \"bd\" # gain \"x\"", 14, "not a number"),
            ("s \"bd\" # gain", 9, "needs 1 more"),
            ("\"bd\"", 0, "not a part"),
            ("s \"bd\" $", 8, "nothing after"),
            ("(s \"bd\"", 7, "missing ')'"),
            ("fast 100 $ s \"bd\"", 5, "0 to 64"),
            ("every 0 (fast 2) $ s \"bd\"", 6, "whole number"),
            ("every 2 3 $ s \"bd\"", 8, "function"),
            ("phrase \"nope:1-2\"", 7, "no MIDI file"),
            ("phrase \"toccata:4-3\"", 7, "bars"),
            ("vox \"rice:'rocket'\"", 4, "no words"),
            ("vox \"rice\"", 4, "rec:'some words'"),
            ("note \"h4\"", 5, "not a note"),
            ("s \"b.d\"", 2, "not a sound"),
            ("tune \"x major\"", 5, "key"),
            ("s \"bd\" ; rm", 7, "unexpected character"),
            ("1e999", 0, "not a number"),
            ("gain 1", 0, "makes a sound"),
            ("stack [s \"bd\", 1]", 15, "needs a name"),
            ("", 0, "expected something"),
            ("fast 64 $ fast 64 $ s \"bd*64\"", 0, "too many"),
        ];
        for (src, pos, frag) in cases {
            match eval_expr_at(src, &Lib) {
                Ok(_) => panic!("{src:?} should fail"),
                Err((p, m)) => {
                    assert!(m.contains(frag), "{src:?}: {m}");
                    assert_eq!(p, *pos, "{src:?}: {m}");
                }
            }
        }
    }

    #[test]
    fn program_statements_continuations_and_errors() {
        let code = "-- intro\nd1 $ s \"bd*4\" -- kick\nd2 $ note \"a2\"\n  # s \"saw\"\n\nd3 $ s \"oops\n  # gain 2\nd1 $ s \"bd*2\"\nnonsense\n";
        let (parts, errs) = eval_program(code, &Lib);
        let ids: Vec<_> = parts.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, vec!["d2", "d3", "d1"]);
        assert_eq!(parts[0].line, 3);
        assert_eq!(parts[0].end_line, 4);
        assert!(parts[0].pattern.is_some());
        assert_eq!(
            vals(parts[0].pattern.as_ref().unwrap(), 0)[0]["s"],
            Val::S("saw".into())
        );
        assert_eq!(vals(parts[2].pattern.as_ref().unwrap(), 0).len(), 2);
        assert_eq!(errs.len(), 2);
        assert_eq!((errs[0].line, errs[0].col), (6, 8));
        assert_eq!(errs[1].line, 9);
    }

    #[test]
    fn hush_empty_and_odd_programs() {
        assert!(eval_program("", &Lib).0.is_empty());
        assert!(eval_program("d1 $ s \"bd\"\nhush\n", &Lib).0.is_empty());
        let (p, e) = eval_program(
            "d0 $ s \"bd\"\nd17 $ s \"bd\"\nd1 s \"bd\"\n    # orphan",
            &Lib,
        );
        assert!(p.is_empty());
        assert_eq!(e.len(), 3);
        // a comment marker inside a string is not a comment
        let (p, e) = eval_program("d1 $ s \"bd--sn\"", &Lib);
        assert!(e.is_empty() || p.is_empty());
        let mut many = String::new();
        for i in 1..=16 {
            many.push_str(&format!("d{i} $ s \"bd\"\n"));
        }
        assert_eq!(eval_program(&many, &Lib).0.len(), 16);
        // unicode and control characters don't crash
        for src in [
            "d1 $ s \"😀\"",
            "d1 $ s \"\u{202e}bd\"",
            "d1 $ s \"bd\u{0}\"",
            "d1 $ \u{1b}[31m",
            "d1 $ ((((((((",
            "d1 $ ))))",
        ] {
            let _ = eval_program(src, &Lib);
        }
    }

    #[test]
    fn steps_mark_onsets() {
        let p = one("s \"bd*4\"");
        let s = steps(&p, 0, 2);
        assert_eq!(s.len(), 2);
        let on: Vec<usize> = (0..16).filter(|i| s[0][*i]).collect();
        assert_eq!(on, vec![0, 4, 8, 12]);
        assert!(steps(&p, 0, 0).is_empty());
    }

    #[test]
    fn phrase_refs() {
        assert_eq!(
            parse_phrase_ref("toccata:3-4"),
            Ok(("toccata".into(), 3, 4, None))
        );
        assert_eq!(
            parse_phrase_ref("toccata"),
            Ok(("toccata".into(), 1, 4, None))
        );
        assert_eq!(
            parse_phrase_ref("toccata:5"),
            Ok(("toccata".into(), 5, 5, None))
        );
        assert_eq!(
            parse_phrase_ref("toccata:5-6:2"),
            Ok(("toccata".into(), 5, 6, Some(2)))
        );
        for bad in [
            "", ":1", "t:0", "t:4-3", "t:1-100", "t:x", "t:1:0", "t:1:2:3", "t:-1", "t:99999",
        ] {
            assert!(parse_phrase_ref(bad).is_err(), "{bad}");
        }
    }
}
