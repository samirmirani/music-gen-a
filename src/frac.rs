//! Exact rational time. Cycles are counted in fractions so that patterns like
//! `"bd*3"` land exactly on thirds, with no drift from floating point.

use std::cmp::Ordering;
use std::fmt;
use std::ops::{Add, Div, Mul, Neg, Sub};

/// A reduced fraction with a positive denominator.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Frac {
    num: i128,
    den: i128,
}

fn gcd(mut a: i128, mut b: i128) -> i128 {
    a = a.abs();
    b = b.abs();
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

impl Frac {
    pub const ZERO: Frac = Frac { num: 0, den: 1 };
    pub const ONE: Frac = Frac { num: 1, den: 1 };

    /// `num / den`, reduced. Panics on a zero denominator: every caller in
    /// this crate checks it first, so reaching it is a bug.
    pub fn new(num: i128, den: i128) -> Frac {
        assert!(den != 0, "zero denominator");
        let g = gcd(num, den).max(1);
        let s = if den < 0 { -1 } else { 1 };
        Frac {
            num: s * num / g,
            den: s * den / g,
        }
    }

    pub fn int(n: i128) -> Frac {
        Frac { num: n, den: 1 }
    }

    /// The nearest fraction to `x` with a denominator up to 1_000_000, or
    /// `None` for NaN, infinity and values beyond ±1e12.
    pub fn from_f64(x: f64) -> Option<Frac> {
        if !x.is_finite() || x.abs() > 1e12 {
            return None;
        }
        Some(Frac::new((x * 1_000_000.0).round() as i128, 1_000_000))
    }

    pub fn num(self) -> i128 {
        self.num
    }
    pub fn den(self) -> i128 {
        self.den
    }

    pub fn floor(self) -> Frac {
        Frac::int(self.num.div_euclid(self.den))
    }

    /// The start of the cycle this time is in (the same as `floor`).
    pub fn sam(self) -> Frac {
        self.floor()
    }

    pub fn next_sam(self) -> Frac {
        self.sam() + Frac::ONE
    }

    pub fn to_f64(self) -> f64 {
        self.num as f64 / self.den as f64
    }

    pub fn min(self, o: Frac) -> Frac {
        if self <= o {
            self
        } else {
            o
        }
    }
    pub fn max(self, o: Frac) -> Frac {
        if self >= o {
            self
        } else {
            o
        }
    }
}

impl fmt::Debug for Frac {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.den == 1 {
            write!(f, "{}", self.num)
        } else {
            write!(f, "{}/{}", self.num, self.den)
        }
    }
}

impl Ord for Frac {
    fn cmp(&self, o: &Frac) -> Ordering {
        (self.num * o.den).cmp(&(o.num * self.den))
    }
}
impl PartialOrd for Frac {
    fn partial_cmp(&self, o: &Frac) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

impl Add for Frac {
    type Output = Frac;
    fn add(self, o: Frac) -> Frac {
        Frac::new(self.num * o.den + o.num * self.den, self.den * o.den)
    }
}
impl Sub for Frac {
    type Output = Frac;
    fn sub(self, o: Frac) -> Frac {
        Frac::new(self.num * o.den - o.num * self.den, self.den * o.den)
    }
}
impl Mul for Frac {
    type Output = Frac;
    fn mul(self, o: Frac) -> Frac {
        Frac::new(self.num * o.num, self.den * o.den)
    }
}
impl Div for Frac {
    type Output = Frac;
    fn div(self, o: Frac) -> Frac {
        Frac::new(self.num * o.den, self.den * o.num)
    }
}
impl Neg for Frac {
    type Output = Frac;
    fn neg(self) -> Frac {
        Frac::new(-self.num, self.den)
    }
}

/// A half-open span of time `[begin, end)`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub struct Span {
    pub begin: Frac,
    pub end: Frac,
}

impl Span {
    pub fn new(begin: Frac, end: Frac) -> Span {
        Span { begin, end }
    }

    /// Splits the span at every cycle boundary. A zero-width span gives itself.
    pub fn cycles(self) -> Vec<Span> {
        if self.begin == self.end {
            return vec![self];
        }
        let mut out = Vec::new();
        let mut b = self.begin;
        while b < self.end {
            let e = b.next_sam().min(self.end);
            out.push(Span::new(b, e));
            b = e;
        }
        out
    }

    pub fn with_time(self, f: impl Fn(Frac) -> Frac) -> Span {
        Span::new(f(self.begin), f(self.end))
    }

    /// The overlap of two spans, or `None` when they don't meet. A zero-width
    /// span meets a span that contains its point.
    pub fn sect(self, o: Span) -> Option<Span> {
        let b = self.begin.max(o.begin);
        let e = self.end.min(o.end);
        if b > e || (b == e && !(self.begin == self.end || o.begin == o.end)) {
            return None;
        }
        if b == e && (b == self.end && self.begin != self.end || b == o.end && o.begin != o.end) {
            return None;
        }
        Some(Span::new(b, e))
    }

    pub fn dur(self) -> Frac {
        self.end - self.begin
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(n: i128, d: i128) -> Frac {
        Frac::new(n, d)
    }

    #[test]
    fn reduces_and_normalises_sign() {
        assert_eq!(f(2, 4), f(1, 2));
        assert_eq!(f(1, -2), f(-1, 2));
        assert_eq!(f(0, -5), Frac::ZERO);
        assert_eq!(f(-3, -6), f(1, 2));
    }

    #[test]
    fn arithmetic_table() {
        let cases = [
            (f(1, 3) + f(1, 6), f(1, 2)),
            (f(1, 3) - f(1, 2), f(-1, 6)),
            (f(2, 3) * f(3, 4), f(1, 2)),
            (f(1, 2) / f(1, 4), f(2, 1)),
            (-f(1, 2), f(-1, 2)),
        ];
        for (got, want) in cases {
            assert_eq!(got, want);
        }
    }

    #[test]
    fn floor_handles_negatives() {
        assert_eq!(f(-1, 2).floor(), Frac::int(-1));
        assert_eq!(f(7, 2).floor(), Frac::int(3));
        assert_eq!(Frac::int(3).floor(), Frac::int(3));
        assert_eq!(f(-4, 2).floor(), Frac::int(-2));
    }

    #[test]
    fn ordering() {
        assert!(f(1, 3) < f(1, 2));
        assert!(f(-1, 2) < f(-1, 3));
        assert_eq!(f(1, 3).max(f(1, 2)), f(1, 2));
    }

    #[test]
    fn from_f64_rejects_non_finite_and_huge() {
        for x in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 1e13, -1e13] {
            assert!(Frac::from_f64(x).is_none(), "{x}");
        }
        assert_eq!(Frac::from_f64(0.25), Some(f(1, 4)));
        assert_eq!(Frac::from_f64(-0.0), Some(Frac::ZERO));
    }

    #[test]
    fn span_cycles_split_at_boundaries() {
        let s = Span::new(f(1, 2), f(5, 2));
        assert_eq!(
            s.cycles(),
            vec![
                Span::new(f(1, 2), Frac::int(1)),
                Span::new(Frac::int(1), Frac::int(2)),
                Span::new(Frac::int(2), f(5, 2))
            ]
        );
        let z = Span::new(f(1, 2), f(1, 2));
        assert_eq!(z.cycles(), vec![z]);
    }

    #[test]
    fn sect() {
        let a = Span::new(Frac::ZERO, Frac::ONE);
        assert_eq!(
            a.sect(Span::new(f(1, 2), Frac::int(2))),
            Some(Span::new(f(1, 2), Frac::ONE))
        );
        assert_eq!(a.sect(Span::new(Frac::ONE, Frac::int(2))), None);
        let pt = Span::new(f(1, 2), f(1, 2));
        assert_eq!(a.sect(pt), Some(pt));
        assert_eq!(a.sect(Span::new(Frac::ONE, Frac::ONE)), None);
    }
}
