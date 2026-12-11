//! Patterns as functions of time, after Tidal Cycles: a pattern is asked for
//! the events in a span of cycles and answers with what plays there.

use crate::frac::{Frac, Span};
use std::sync::Arc;

/// One occurrence of a value. `whole` is the event's full extent (`None` for a
/// continuous signal); `part` is the piece of it inside the queried span.
#[derive(Clone, Debug, PartialEq)]
pub struct Event<T> {
    pub whole: Option<Span>,
    pub part: Span,
    pub value: T,
}

impl<T> Event<T> {
    /// True when this fragment holds the event's start, so it should sound.
    pub fn has_onset(&self) -> bool {
        matches!(self.whole, Some(w) if w.begin == self.part.begin)
    }
    pub fn whole_or_part(&self) -> Span {
        self.whole.unwrap_or(self.part)
    }
}

type Query<T> = dyn Fn(Span) -> Vec<Event<T>> + Send + Sync;

pub struct Pattern<T> {
    query: Arc<Query<T>>,
}

impl<T> Clone for Pattern<T> {
    fn clone(&self) -> Self {
        Pattern {
            query: self.query.clone(),
        }
    }
}

impl<T: Clone + Send + Sync + 'static> Pattern<T> {
    pub fn new(f: impl Fn(Span) -> Vec<Event<T>> + Send + Sync + 'static) -> Self {
        Pattern { query: Arc::new(f) }
    }

    pub fn query(&self, span: Span) -> Vec<Event<T>> {
        (self.query)(span)
    }

    /// Events with onsets in `[begin, end)`, sorted by onset.
    pub fn onsets(&self, begin: Frac, end: Frac) -> Vec<Event<T>> {
        let mut v: Vec<_> = self
            .query(Span::new(begin, end))
            .into_iter()
            .filter(Event::has_onset)
            .collect();
        v.sort_by(|a, b| a.part.begin.cmp(&b.part.begin));
        v
    }

    pub fn silence() -> Self {
        Pattern::new(|_| Vec::new())
    }

    /// The value once per cycle.
    pub fn pure(v: T) -> Self {
        Pattern::new(move |span: Span| {
            span.cycles()
                .into_iter()
                .map(|part| {
                    let b = part.begin.sam();
                    Event {
                        whole: Some(Span::new(b, b + Frac::ONE)),
                        part,
                        value: v.clone(),
                    }
                })
                .collect()
        })
    }

    /// A continuous signal: its value at the start of the queried span.
    pub fn signal(f: impl Fn(Frac) -> T + Send + Sync + 'static) -> Self {
        Pattern::new(move |span: Span| {
            vec![Event {
                whole: None,
                part: span,
                value: f(span.begin),
            }]
        })
    }

    pub fn fmap<U: Clone + Send + Sync + 'static>(
        &self,
        f: impl Fn(&T) -> U + Send + Sync + 'static,
    ) -> Pattern<U> {
        let p = self.clone();
        Pattern::new(move |span| {
            p.query(span)
                .into_iter()
                .map(|e| Event {
                    whole: e.whole,
                    part: e.part,
                    value: f(&e.value),
                })
                .collect()
        })
    }

    pub fn filter_values(&self, f: impl Fn(&T) -> bool + Send + Sync + 'static) -> Self {
        let p = self.clone();
        Pattern::new(move |span| p.query(span).into_iter().filter(|e| f(&e.value)).collect())
    }

    fn split_queries(&self) -> Self {
        let p = self.clone();
        Pattern::new(move |span: Span| span.cycles().into_iter().flat_map(|s| p.query(s)).collect())
    }

    fn with_time(
        &self,
        qf: impl Fn(Frac) -> Frac + Send + Sync + 'static,
        ef: impl Fn(Frac) -> Frac + Send + Sync + 'static,
    ) -> Self {
        let p = self.clone();
        Pattern::new(move |span: Span| {
            p.query(span.with_time(&qf))
                .into_iter()
                .map(|e| Event {
                    whole: e.whole.map(|w| w.with_time(&ef)),
                    part: e.part.with_time(&ef),
                    value: e.value,
                })
                .collect()
        })
    }

    /// Shifts the pattern later by `t` cycles.
    pub fn late(&self, t: Frac) -> Self {
        self.with_time(move |x| x - t, move |x| x + t)
    }

    /// Plays the pattern `factor` times as fast. Zero or less is silence.
    pub fn fast(&self, factor: Frac) -> Self {
        if factor <= Frac::ZERO {
            return Pattern::silence();
        }
        self.with_time(move |x| x * factor, move |x| x / factor)
    }

    pub fn slow(&self, factor: Frac) -> Self {
        if factor <= Frac::ZERO {
            return Pattern::silence();
        }
        self.fast(Frac::ONE / factor)
    }

    /// Each cycle played backwards.
    pub fn rev(&self) -> Self {
        let p = self.clone();
        Pattern::new(move |span: Span| {
            let c = span.begin.sam();
            let next = c + Frac::ONE;
            let reflect = |s: Span| Span::new(c + (next - s.end), c + (next - s.begin));
            p.query(reflect(span))
                .into_iter()
                .map(|e| Event {
                    whole: e.whole.map(reflect),
                    part: reflect(e.part),
                    value: e.value,
                })
                .collect()
        })
        .split_queries()
    }

    /// Squeezes each cycle of the pattern into `[b, e)` of that cycle.
    pub fn compress(&self, b: Frac, e: Frac) -> Self {
        if b > e || b < Frac::ZERO || e > Frac::ONE || b == e {
            return Pattern::silence();
        }
        let p = self.clone();
        let w = e - b;
        Pattern::new(move |span: Span| {
            let c = span.begin.sam();
            let win = Span::new(c + b, c + e);
            let Some(piece) = span.sect(win) else {
                return Vec::new();
            };
            let to_inner = |t: Frac| c + (t - c - b) / w;
            let to_outer = |t: Frac| c + b + (t - c) * w;
            p.query(piece.with_time(to_inner))
                .into_iter()
                .map(|ev| Event {
                    whole: ev.whole.map(|s| s.with_time(to_outer)),
                    part: ev.part.with_time(to_outer),
                    value: ev.value,
                })
                .collect()
        })
        .split_queries()
    }

    pub fn stack(ps: Vec<Self>) -> Self {
        Pattern::new(move |span| ps.iter().flat_map(|p| p.query(span)).collect())
    }

    /// One pattern per cycle, in turn. Each pattern's own cycle count only
    /// advances while it plays, as in Tidal.
    pub fn slowcat(ps: Vec<Self>) -> Self {
        if ps.is_empty() {
            return Pattern::silence();
        }
        let n = ps.len() as i128;
        Pattern::new(move |span: Span| {
            let cyc = span.begin.sam().num();
            let i = cyc.rem_euclid(n);
            let offset = Frac::int(cyc - (cyc - i).div_euclid(n));
            ps[i as usize].late(offset).query(span)
        })
        .split_queries()
    }

    /// The patterns squeezed into one cycle, by weight.
    pub fn timecat(parts: Vec<(Frac, Self)>) -> Self {
        let total = parts.iter().fold(Frac::ZERO, |a, (w, _)| a + *w);
        if total <= Frac::ZERO {
            return Pattern::silence();
        }
        let mut at = Frac::ZERO;
        let mut out = Vec::new();
        for (w, p) in parts {
            if w <= Frac::ZERO {
                continue;
            }
            out.push(p.compress(at / total, (at + w) / total));
            at = at + w;
        }
        Pattern::stack(out)
    }

    pub fn fastcat(ps: Vec<Self>) -> Self {
        Pattern::timecat(ps.into_iter().map(|p| (Frac::ONE, p)).collect())
    }

    /// Applies `f` on cycles where `test(cycle)` holds.
    pub fn when_cycle(
        &self,
        test: impl Fn(i128) -> bool + Send + Sync + 'static,
        f: impl Fn(&Self) -> Self,
    ) -> Self {
        let a = self.clone();
        let b = f(self);
        Pattern::new(move |span: Span| {
            if test(span.begin.sam().num()) {
                b.query(span)
            } else {
                a.query(span)
            }
        })
        .split_queries()
    }

    /// Drops about half the events, the same ones every time.
    pub fn degrade(&self, seed: u64) -> Self {
        let p = self.clone();
        Pattern::new(move |span| {
            p.query(span)
                .into_iter()
                .filter(|e| {
                    let w = e.whole_or_part().begin;
                    hash3(seed, w.num() as u64, w.den() as u64) & 1 == 0
                })
                .collect()
        })
    }

    /// Structure from `self`, values combined with `other`'s value at each
    /// event's start; events with nothing in `other` there are dropped.
    pub fn app_left<U: Clone + Send + Sync + 'static, V: Clone + Send + Sync + 'static>(
        &self,
        other: &Pattern<U>,
        f: impl Fn(&T, &U) -> V + Send + Sync + 'static,
    ) -> Pattern<V> {
        let a = self.clone();
        let b = other.clone();
        Pattern::new(move |span| {
            let mut out = Vec::new();
            for e in a.query(span) {
                let t = e.whole_or_part().begin;
                if let Some(o) = b.query(Span::new(t, t)).into_iter().next() {
                    out.push(Event {
                        whole: e.whole,
                        part: e.part,
                        value: f(&e.value, &o.value),
                    });
                }
            }
            out
        })
    }
}

/// A small stable hash, for deterministic "randomness".
pub fn hash3(a: u64, b: u64, c: u64) -> u64 {
    let mut h = 0x9e3779b97f4a7c15u64;
    for x in [a, b, c] {
        h = (h ^ x).wrapping_add(0x9e3779b97f4a7c15);
        h = (h ^ (h >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        h = (h ^ (h >> 27)).wrapping_mul(0x94d049bb133111eb);
        h ^= h >> 31;
    }
    h
}

/// Bjorklund's algorithm: `k` onsets spread over `n` steps, rotated left by
/// `rot`. `k` is clamped to `0..=n`.
pub fn euclid(k: i64, n: i64, rot: i64) -> Vec<bool> {
    if n <= 0 {
        return Vec::new();
    }
    let k = k.clamp(0, n) as usize;
    let n_us = n as usize;
    let mut a: Vec<Vec<bool>> = vec![vec![true]; k];
    let mut b: Vec<Vec<bool>> = vec![vec![false]; n_us - k];
    while b.len() > 1 && !a.is_empty() {
        let m = a.len().min(b.len());
        let mut na = Vec::with_capacity(m);
        for i in 0..m {
            let mut x = a[i].clone();
            x.extend_from_slice(&b[i]);
            na.push(x);
        }
        let rest = if a.len() > m {
            a[m..].to_vec()
        } else {
            b[m..].to_vec()
        };
        a = na;
        b = rest;
    }
    let mut v: Vec<bool> = a.into_iter().chain(b).flatten().collect();
    let r = rot.rem_euclid(n) as usize;
    v.rotate_left(r);
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(n: i128, d: i128) -> Frac {
        Frac::new(n, d)
    }
    fn cyc(p: &Pattern<&'static str>, c: i128) -> Vec<(Frac, &'static str)> {
        p.onsets(Frac::int(c), Frac::int(c + 1))
            .into_iter()
            .map(|e| (e.part.begin, e.value))
            .collect()
    }

    #[test]
    fn pure_is_once_per_cycle() {
        let p = Pattern::pure("a");
        assert_eq!(cyc(&p, 0), vec![(Frac::ZERO, "a")]);
        assert_eq!(cyc(&p, -3), vec![(Frac::int(-3), "a")]);
        // a query that starts mid-cycle gets a fragment with no onset
        let e = p.query(Span::new(f(1, 2), Frac::ONE));
        assert_eq!(e.len(), 1);
        assert!(!e[0].has_onset());
    }

    #[test]
    fn fastcat_divides_cycle() {
        let p = Pattern::fastcat(vec![
            Pattern::pure("a"),
            Pattern::pure("b"),
            Pattern::pure("c"),
        ]);
        assert_eq!(
            cyc(&p, 5),
            vec![(Frac::int(5), "a"), (f(16, 3), "b"), (f(17, 3), "c")]
        );
    }

    #[test]
    fn slowcat_alternates_and_keeps_inner_cycle() {
        let inner = Pattern::slowcat(vec![Pattern::pure("x"), Pattern::pure("y")]);
        let p = Pattern::slowcat(vec![Pattern::pure("a"), inner]);
        let got: Vec<_> = (0..6).map(|c| cyc(&p, c)[0].1).collect();
        assert_eq!(got, vec!["a", "x", "a", "y", "a", "x"]);
        // negative cycles too
        assert_eq!(cyc(&p, -1)[0].1, "y");
    }

    #[test]
    fn fast_slow_and_bad_factors() {
        let p = Pattern::pure("a");
        assert_eq!(cyc(&p.fast(Frac::int(4)), 0).len(), 4);
        assert_eq!(cyc(&p.slow(Frac::int(2)), 0).len(), 1);
        assert_eq!(cyc(&p.slow(Frac::int(2)), 1).len(), 0);
        assert!(cyc(&p.fast(Frac::ZERO), 0).is_empty());
        assert!(cyc(&p.fast(Frac::int(-2)), 0).is_empty());
        assert!(cyc(&p.slow(Frac::ZERO), 0).is_empty());
    }

    #[test]
    fn rev_reverses_each_cycle() {
        let p = Pattern::fastcat(vec![
            Pattern::pure("a"),
            Pattern::pure("b"),
            Pattern::pure("c"),
        ])
        .rev();
        let v: Vec<_> = cyc(&p, 2).into_iter().map(|x| x.1).collect();
        assert_eq!(v, vec!["c", "b", "a"]);
        assert_eq!(cyc(&p, 2)[0].0, Frac::int(2));
    }

    #[test]
    fn timecat_weights() {
        let p = Pattern::timecat(vec![
            (Frac::int(3), Pattern::pure("a")),
            (Frac::ONE, Pattern::pure("b")),
        ]);
        assert_eq!(cyc(&p, 0), vec![(Frac::ZERO, "a"), (f(3, 4), "b")]);
        assert!(cyc(&Pattern::<&str>::timecat(vec![]), 0).is_empty());
        let z = Pattern::timecat(vec![(Frac::ZERO, Pattern::pure("a"))]);
        assert!(cyc(&z, 0).is_empty());
    }

    #[test]
    fn compress_rejects_bad_windows() {
        let p = Pattern::pure("a");
        for (b, e) in [
            (f(1, 2), f(1, 4)),
            (f(-1, 2), f(1, 2)),
            (f(1, 2), f(3, 2)),
            (f(1, 2), f(1, 2)),
        ] {
            assert!(cyc(&p.compress(b, e), 0).is_empty());
        }
    }

    #[test]
    fn when_cycle_and_degrade_are_stable() {
        let p = Pattern::pure("a").when_cycle(|c| c % 4 == 0, |p| p.fast(Frac::int(2)));
        assert_eq!(cyc(&p, 0).len(), 2);
        assert_eq!(cyc(&p, 1).len(), 1);
        assert_eq!(cyc(&p, 4).len(), 2);
        let d = Pattern::pure("a").fast(Frac::int(64)).degrade(1);
        let n = cyc(&d, 0).len();
        assert!(n > 10 && n < 54, "{n}");
        assert_eq!(n, cyc(&d, 0).len());
    }

    #[test]
    fn app_left_keeps_left_structure() {
        let a = Pattern::fastcat(vec![Pattern::pure(1), Pattern::pure(2)]);
        let b = Pattern::fastcat(vec![
            Pattern::pure(10),
            Pattern::pure(20),
            Pattern::pure(30),
        ]);
        let p = a.app_left(&b, |x, y| x + y);
        let v: Vec<_> = p
            .onsets(Frac::ZERO, Frac::ONE)
            .into_iter()
            .map(|e| e.value)
            .collect();
        assert_eq!(v, vec![11, 22]);
        // nothing on the right drops the event
        let s = a.app_left(&Pattern::<i32>::silence(), |x, _| *x);
        assert!(s.onsets(Frac::ZERO, Frac::ONE).is_empty());
    }

    #[test]
    fn euclid_table() {
        let s = |v: Vec<bool>| {
            v.iter()
                .map(|b| if *b { 'x' } else { '.' })
                .collect::<String>()
        };
        assert_eq!(s(euclid(3, 8, 0)), "x..x..x.");
        assert_eq!(s(euclid(5, 8, 0)), "x.xx.xx.");
        assert_eq!(s(euclid(3, 4, 0)), "xxx.");
        assert_eq!(s(euclid(1, 3, 0)), "x..");
        assert_eq!(euclid(5, 8, 0).iter().filter(|b| **b).count(), 5);
        assert_eq!(s(euclid(4, 4, 0)), "xxxx");
        assert_eq!(s(euclid(0, 4, 0)), "....");
        assert_eq!(s(euclid(9, 4, 0)), "xxxx");
        assert_eq!(s(euclid(-3, 4, 0)), "....");
        assert!(euclid(3, 0, 0).is_empty());
        assert!(euclid(3, -8, 0).is_empty());
        assert_eq!(s(euclid(3, 8, 2)), ".x..x.x.");
        assert_eq!(s(euclid(3, 8, -6)), s(euclid(3, 8, 2)));
        assert_eq!(
            s(euclid(3, 8, i64::MIN)),
            s(euclid(3, 8, i64::MIN.rem_euclid(8)))
        );
    }
}
