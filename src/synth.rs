//! Sound sources: a synthesized drum kit, oscillators, and the effects the
//! language can reach (filter, drive, stutter, reverb, delay).

use std::f32::consts::TAU;

/// The drum kit's names.
pub const DRUMS: &[&str] = &[
    "bd", "sn", "cp", "hh", "oh", "rim", "lt", "mt", "ht", "cr", "cb",
];
/// The synth voices' names.
pub const SYNTHS: &[&str] = &["sine", "tri", "saw", "square", "supersaw", "pluck", "bass"];

/// A small deterministic noise source.
pub struct Noise(u64);
impl Noise {
    pub fn new(seed: u64) -> Noise {
        Noise(seed | 1)
    }
    pub fn sample(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 40) as f32 / (1u64 << 24) as f32) * 2.0 - 1.0
    }
}

fn secs(sr: u32, s: f32) -> usize {
    (sr as f32 * s) as usize
}

/// A drum hit. `var` (the sample number) shifts its tone a little.
pub fn drum(name: &str, var: u32, sr: u32, seed: u64) -> Option<Vec<f32>> {
    let srf = sr as f32;
    let tune = 1.0 + 0.06 * (var % 8) as f32;
    let mut nz = Noise::new(seed.wrapping_add(var as u64 * 7919));
    let out = match name {
        "bd" => {
            let mut ph = 0.0f32;
            (0..secs(sr, 0.55))
                .map(|i| {
                    let t = i as f32 / srf;
                    let f = (45.0 + 120.0 * (-t * 28.0).exp()) * tune;
                    ph += f / srf;
                    let click = if i < 40 {
                        nz.sample() * 0.3 * (1.0 - i as f32 / 40.0)
                    } else {
                        0.0
                    };
                    (ph * TAU).sin() * (-t * 5.5).exp() + click
                })
                .collect()
        }
        "sn" => {
            let mut hp = HighPass::new(1500.0, sr);
            (0..secs(sr, 0.3))
                .map(|i| {
                    let t = i as f32 / srf;
                    let tone = (t * 185.0 * tune * TAU).sin() * (-t * 22.0).exp() * 0.5;
                    tone + hp.run(nz.sample()) * (-t * 13.0).exp() * 0.8
                })
                .collect()
        }
        "cp" => {
            let mut bp = Svf::new(1200.0 * tune, 0.4, sr);
            (0..secs(sr, 0.35))
                .map(|i| {
                    let t = i as f32 / srf;
                    let burst = [0.0, 0.011, 0.022]
                        .iter()
                        .map(|o| {
                            if t >= *o {
                                (-(t - o) * 180.0).exp()
                            } else {
                                0.0
                            }
                        })
                        .sum::<f32>();
                    let env = burst + 0.5 * (-t * 14.0).exp();
                    bp.band(nz.sample()) * env * 2.0
                })
                .collect()
        }
        "hh" | "oh" | "cr" => {
            let (len, dec, cut) = match name {
                "hh" => (0.09, 45.0, 7000.0),
                "oh" => (0.45, 7.0, 6500.0),
                _ => (1.6, 2.4, 5000.0),
            };
            let mut hp = HighPass::new(cut * tune, sr);
            (0..secs(sr, len))
                .map(|i| hp.run(nz.sample()) * (-(i as f32 / srf) * dec).exp() * 0.6)
                .collect()
        }
        "rim" => (0..secs(sr, 0.06))
            .map(|i| {
                let t = i as f32 / srf;
                ((t * 1700.0 * tune * TAU).sin() * 0.6 + (t * 480.0 * tune * TAU).sin() * 0.4)
                    * (-t * 70.0).exp()
            })
            .collect(),
        "lt" | "mt" | "ht" => {
            let base = match name {
                "lt" => 80.0,
                "mt" => 120.0,
                _ => 175.0,
            } * tune;
            let mut ph = 0.0f32;
            (0..secs(sr, 0.45))
                .map(|i| {
                    let t = i as f32 / srf;
                    ph += base * (1.0 + 0.6 * (-t * 20.0).exp()) / srf;
                    (ph * TAU).sin() * (-t * 7.0).exp()
                })
                .collect()
        }
        "cb" => {
            let mut bp = Svf::new(900.0, 0.3, sr);
            (0..secs(sr, 0.3))
                .map(|i| {
                    let t = i as f32 / srf;
                    let sq = |f: f32| {
                        if (t * f * tune).fract() < 0.5 {
                            1.0
                        } else {
                            -1.0
                        }
                    };
                    bp.band((sq(540.0) + sq(800.0)) * 0.5) * (-t * 11.0).exp() * 1.5
                })
                .collect()
        }
        _ => return None,
    };
    Some(out)
}

fn poly_blep(t: f32, dt: f32) -> f32 {
    if t < dt {
        let x = t / dt;
        x + x - x * x - 1.0
    } else if t > 1.0 - dt {
        let x = (t - 1.0) / dt;
        x * x + x + x + 1.0
    } else {
        0.0
    }
}

/// A pitched voice of `len` samples at `hz`.
pub fn osc(name: &str, hz: f32, len: usize, sr: u32, seed: u64) -> Option<Vec<f32>> {
    let srf = sr as f32;
    let hz = hz.clamp(8.0, srf * 0.45);
    let saw = |ph: f32, dt: f32| 2.0 * ph - 1.0 - poly_blep(ph, dt);
    Some(match name {
        "sine" => (0..len)
            .map(|i| (i as f32 * hz / srf * TAU).sin())
            .collect(),
        "tri" => (0..len)
            .map(|i| {
                let p = (i as f32 * hz / srf).fract();
                1.0 - 4.0 * (p - 0.5).abs()
            })
            .collect(),
        "saw" => {
            let dt = hz / srf;
            (0..len)
                .map(|i| saw((i as f32 * dt).fract(), dt) * 0.7)
                .collect()
        }
        "square" => {
            let dt = hz / srf;
            (0..len)
                .map(|i| {
                    let p = (i as f32 * dt).fract();
                    let mut v = if p < 0.5 { 1.0 } else { -1.0 };
                    v += poly_blep(p, dt);
                    v -= poly_blep((p + 0.5).fract(), dt);
                    v * 0.55
                })
                .collect()
        }
        "supersaw" => {
            let det = [-0.19f32, -0.11, -0.04, 0.0, 0.05, 0.12, 0.2];
            let mut nz = Noise::new(seed);
            let phases: Vec<f32> = det.iter().map(|_| (nz.sample() + 1.0) / 2.0).collect();
            (0..len)
                .map(|i| {
                    det.iter()
                        .zip(&phases)
                        .map(|(d, p0)| {
                            let f = hz * 2f32.powf(d / 12.0);
                            let dt = f / srf;
                            saw((p0 + i as f32 * dt).fract(), dt)
                        })
                        .sum::<f32>()
                        * 0.22
                })
                .collect()
        }
        "pluck" => {
            let period = (srf / hz).max(2.0) as usize;
            let mut nz = Noise::new(seed);
            let mut buf: Vec<f32> = (0..period).map(|_| nz.sample()).collect();
            let mut out = Vec::with_capacity(len);
            for i in 0..len {
                let j = i % period;
                let v = buf[j];
                let n = buf[(j + 1) % period];
                buf[j] = 0.996 * 0.5 * (v + n);
                out.push(v * 0.8);
            }
            out
        }
        "bass" => {
            let dt = hz / srf;
            (0..len)
                .map(|i| {
                    let p = (i as f32 * dt).fract();
                    let sub = (i as f32 * dt * 0.5 * TAU).sin();
                    ((saw(p, dt) * 0.6 + sub * 0.7) * 1.4).tanh() * 0.8
                })
                .collect()
        }
        _ => return None,
    })
}

/// A state-variable filter (Chamberlin), stable for cutoffs up to sr/6.
pub struct Svf {
    f: f32,
    q: f32,
    low: f32,
    band: f32,
}
impl Svf {
    pub fn new(cutoff: f32, resonance: f32, sr: u32) -> Svf {
        let c = cutoff.clamp(20.0, sr as f32 / 6.0);
        Svf {
            f: 2.0 * (std::f32::consts::PI * c / sr as f32).sin(),
            q: 1.0 - resonance.clamp(0.0, 0.95),
            low: 0.0,
            band: 0.0,
        }
    }
    fn step(&mut self, x: f32) -> (f32, f32, f32) {
        self.low += self.f * self.band;
        let high = x - self.low - self.q * self.band;
        self.band += self.f * high;
        if !self.low.is_finite() || !self.band.is_finite() {
            self.low = 0.0;
            self.band = 0.0;
        }
        (self.low, self.band, high)
    }
    pub fn low(&mut self, x: f32) -> f32 {
        self.step(x).0
    }
    pub fn band(&mut self, x: f32) -> f32 {
        self.step(x).1
    }
    pub fn high(&mut self, x: f32) -> f32 {
        self.step(x).2
    }
}

/// A one-pole high-pass.
pub struct HighPass {
    a: f32,
    px: f32,
    py: f32,
}
impl HighPass {
    pub fn new(cut: f32, sr: u32) -> HighPass {
        let rc = 1.0 / (TAU * cut.max(1.0));
        let dt = 1.0 / sr as f32;
        HighPass {
            a: rc / (rc + dt),
            px: 0.0,
            py: 0.0,
        }
    }
    pub fn run(&mut self, x: f32) -> f32 {
        self.py = self.a * (self.py + x - self.px);
        self.px = x;
        self.py
    }
}

/// Plays `x` at `rate` (negative plays backwards), linear interpolation.
pub fn play_at(x: &[f32], rate: f64, max_len: usize) -> Vec<f32> {
    if x.is_empty() || !rate.is_finite() || rate == 0.0 {
        return Vec::new();
    }
    let r = rate.abs().clamp(1.0 / 16.0, 16.0);
    let n = ((x.len() as f64 / r) as usize).min(max_len);
    let last = x.len() - 1;
    (0..n)
        .map(|i| {
            let mut p = i as f64 * r;
            if rate < 0.0 {
                p = last as f64 - p;
            }
            let j = (p.max(0.0) as usize).min(last);
            let f = (p - j as f64).clamp(0.0, 1.0) as f32;
            let a = x[j];
            let b = x[(j + 1).min(last)];
            a + (b - a) * f
        })
        .collect()
}

/// Repeats the first `1/n` of the sound `n` times, with short fades.
pub fn stutter(x: &[f32], n: usize) -> Vec<f32> {
    if n <= 1 || x.is_empty() {
        return x.to_vec();
    }
    let chunk = (x.len() / n).max(1);
    let fade = (chunk / 8).clamp(1, 64);
    let mut out = Vec::with_capacity(chunk * n);
    for _ in 0..n {
        for (i, v) in x[..chunk].iter().enumerate() {
            let g = (i.min(chunk - 1 - i) as f32 / fade as f32).min(1.0);
            out.push(v * g);
        }
    }
    out
}

/// A Schroeder/Freeverb-style reverb on one channel.
pub struct Reverb {
    combs: Vec<(Vec<f32>, usize, f32)>,
    alls: Vec<(Vec<f32>, usize)>,
}
impl Reverb {
    pub fn new(sr: u32, spread: usize) -> Reverb {
        let k = sr as f32 / 44100.0;
        let sz = |n: usize| (((n + spread) as f32 * k) as usize).max(1);
        Reverb {
            combs: [1557, 1617, 1491, 1422, 1277, 1356, 1188, 1116]
                .iter()
                .map(|n| (vec![0.0; sz(*n)], 0, 0.0))
                .collect(),
            alls: [556, 441, 341, 225]
                .iter()
                .map(|n| (vec![0.0; sz(*n)], 0))
                .collect(),
        }
    }
    pub fn run(&mut self, x: f32) -> f32 {
        let mut out = 0.0;
        for (buf, i, damp) in &mut self.combs {
            let y = buf[*i];
            *damp = y * 0.75 + *damp * 0.25;
            buf[*i] = x * 0.015 + *damp * 0.84;
            *i = (*i + 1) % buf.len();
            out += y;
        }
        for (buf, i) in &mut self.alls {
            let b = buf[*i];
            buf[*i] = out + b * 0.5;
            out = b - out;
            *i = (*i + 1) % buf.len();
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(x: &[f32]) -> bool {
        x.iter().all(|v| v.is_finite() && v.abs() <= 4.0)
    }

    #[test]
    fn every_drum_is_finite_bounded_and_audible() {
        for d in DRUMS {
            for var in [0, 1, 7, u32::MAX] {
                let x = drum(d, var, 44100, 1).unwrap();
                assert!(!x.is_empty() && ok(&x), "{d}");
                assert!(x.iter().any(|v| v.abs() > 0.05), "{d} is silent");
            }
        }
        assert!(drum("nope", 0, 44100, 1).is_none());
        assert!(drum("", 0, 44100, 1).is_none());
    }

    #[test]
    fn every_synth_at_extreme_pitches() {
        for s in SYNTHS {
            for hz in [0.0, -5.0, 8.0, 55.0, 440.0, 20000.0, f32::MAX] {
                let x = osc(s, hz, 2000, 44100, 3).unwrap();
                assert_eq!(x.len(), 2000);
                assert!(ok(&x), "{s} at {hz}");
            }
            assert!(osc(s, 440.0, 0, 44100, 3).unwrap().is_empty());
        }
        assert!(osc("kazoo", 440.0, 10, 44100, 0).is_none());
    }

    #[test]
    fn svf_is_stable_at_any_setting() {
        for (c, r) in [
            (0.0, 0.0),
            (20.0, 0.95),
            (1e9, 1.0),
            (-5.0, -1.0),
            (5000.0, 0.5),
        ] {
            let mut f = Svf::new(c, r, 44100);
            let mut nz = Noise::new(9);
            for _ in 0..44100 {
                let (a, b, h) = (f.low(nz.sample()), f.band(0.0), f.high(0.0));
                assert!(a.is_finite() && b.is_finite() && h.is_finite());
            }
        }
    }

    #[test]
    fn play_at_rates() {
        let x: Vec<f32> = (0..100).map(|i| i as f32).collect();
        assert_eq!(play_at(&x, 1.0, usize::MAX).len(), 100);
        assert_eq!(play_at(&x, 2.0, usize::MAX).len(), 50);
        assert_eq!(play_at(&x, 0.5, usize::MAX).len(), 200);
        assert_eq!(play_at(&x, 1.0, 10).len(), 10);
        let r = play_at(&x, -1.0, usize::MAX);
        assert_eq!(r[0], 99.0);
        for bad in [0.0, f64::NAN, f64::INFINITY] {
            assert!(play_at(&x, bad, 100).is_empty());
        }
        assert!(play_at(&[], 1.0, 100).is_empty());
        assert_eq!(play_at(&x, 1e9, usize::MAX).len(), 6); // clamped to 16x
    }

    #[test]
    fn stutter_repeats_the_start() {
        let x: Vec<f32> = (0..80).map(|i| (i % 7) as f32).collect();
        let s = stutter(&x, 4);
        assert_eq!(s.len(), 80);
        assert_eq!(s[25..35], s[5..15]);
        assert_eq!(stutter(&x, 0), x);
        assert_eq!(stutter(&x, 1), x);
        assert_eq!(stutter(&[1.0], 1000).len(), 1000);
        assert!(stutter(&[], 4).is_empty());
    }

    #[test]
    fn reverb_has_a_tail_and_stays_finite() {
        let mut r = Reverb::new(44100, 0);
        let mut out = vec![r.run(1.0)];
        for _ in 0..44100 {
            out.push(r.run(0.0));
        }
        assert!(ok(&out));
        assert!(out[20000..].iter().any(|v| v.abs() > 1e-5));
    }
}
