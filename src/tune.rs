//! Keys and scales, and the dead-simple auto-tune: find a sound's pitch and
//! move it to the nearest note of the key.

/// A key: a root pitch class and the notes of its scale.
#[derive(Clone, Debug, PartialEq)]
pub struct Scale {
    pub root: u8,
    pub steps: Vec<u8>,
}

const SCALES: &[(&str, &[u8])] = &[
    ("major", &[0, 2, 4, 5, 7, 9, 11]),
    ("minor", &[0, 2, 3, 5, 7, 8, 10]),
    ("dorian", &[0, 2, 3, 5, 7, 9, 10]),
    ("phrygian", &[0, 1, 3, 5, 7, 8, 10]),
    ("pentatonic", &[0, 2, 4, 7, 9]),
    ("minpent", &[0, 3, 5, 7, 10]),
    ("chromatic", &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]),
];

impl Scale {
    /// `"a minor"`, `"c# major"`, `"eb dorian"`, `"f"` (major). `"off"` is
    /// an error here: callers treat it before asking.
    pub fn parse(s: &str) -> Result<Scale, String> {
        let t = s.trim().to_ascii_lowercase();
        if t == "off" {
            return Ok(Scale {
                root: 0,
                steps: vec![],
            });
        }
        let mut it = t.split_whitespace();
        let bad = || format!("unknown key \"{s}\": try \"a minor\", \"c major\" or \"off\"");
        let root = it.next().ok_or_else(bad)?;
        let kind = it.next().unwrap_or("major");
        if it.next().is_some() {
            return Err(bad());
        }
        let rb = root.as_bytes();
        let mut pc: i32 = match rb.first() {
            Some(b'c') => 0,
            Some(b'd') => 2,
            Some(b'e') => 4,
            Some(b'f') => 5,
            Some(b'g') => 7,
            Some(b'a') => 9,
            Some(b'b') => 11,
            _ => return Err(bad()),
        };
        for c in &rb[1..] {
            match c {
                b'#' | b's' => pc += 1,
                b'b' | b'f' => pc -= 1,
                _ => return Err(bad()),
            }
        }
        if rb.len() > 3 {
            return Err(bad());
        }
        let steps = SCALES
            .iter()
            .find(|(n, _)| *n == kind)
            .ok_or_else(bad)?
            .1
            .to_vec();
        Ok(Scale {
            root: pc.rem_euclid(12) as u8,
            steps,
        })
    }

    pub fn is_off(&self) -> bool {
        self.steps.is_empty()
    }

    /// The nearest note of the scale to a (fractional) MIDI note.
    pub fn nearest(&self, note: f64) -> f64 {
        if self.is_off() || !note.is_finite() {
            return note;
        }
        let base = note.floor() as i64;
        let mut best = note;
        let mut dist = f64::INFINITY;
        for cand in base - 12..=base + 12 {
            let pc = (cand - self.root as i64).rem_euclid(12) as u8;
            if self.steps.contains(&pc) {
                let d = (cand as f64 - note).abs();
                if d < dist {
                    dist = d;
                    best = cand as f64;
                }
            }
        }
        best
    }
}

pub fn hz_to_note(hz: f64) -> f64 {
    69.0 + 12.0 * (hz / 440.0).log2()
}
pub fn note_to_hz(n: f64) -> f64 {
    440.0 * 2f64.powf((n - 69.0) / 12.0)
}

/// The fundamental of a voiced sound, by autocorrelation over 70-1000 Hz;
/// `None` when the sound is silent or not pitched enough.
pub fn detect_pitch(x: &[f32], sr: u32) -> Option<f64> {
    let sr = sr as f64;
    let n = x.len().min((sr * 0.5) as usize);
    if n < 64 {
        return None;
    }
    let x = &x[..n];
    let energy: f64 = x.iter().map(|v| (*v as f64).powi(2)).sum();
    if energy / (n as f64) < 1e-6 {
        return None;
    }
    let min_lag = (sr / 1000.0) as usize;
    let max_lag = ((sr / 70.0) as usize).min(n / 2);
    if min_lag >= max_lag {
        return None;
    }
    let mut best = (0usize, 0.0f64);
    let mut corr = vec![0.0; max_lag + 1];
    for lag in min_lag..=max_lag {
        let mut s = 0.0;
        for i in 0..n - lag {
            s += x[i] as f64 * x[i + lag] as f64;
        }
        corr[lag] = s / energy;
    }
    // the first strong peak, not the biggest, to avoid octave errors
    let top = corr[min_lag..=max_lag].iter().cloned().fold(0.0, f64::max);
    for lag in min_lag + 1..max_lag {
        if corr[lag] > 0.85 * top && corr[lag] >= corr[lag - 1] && corr[lag] >= corr[lag + 1] {
            best = (lag, corr[lag]);
            break;
        }
    }
    if best.0 == 0 || best.1 < 0.3 {
        return None;
    }
    Some(sr / best.0 as f64)
}

/// The playback-speed factor that moves this sound onto the key: 1.0 when it
/// has no clear pitch or the key is off.
pub fn autotune_ratio(x: &[f32], sr: u32, key: &Scale) -> f64 {
    if key.is_off() {
        return 1.0;
    }
    match detect_pitch(x, sr) {
        Some(hz) => {
            let n = hz_to_note(hz);
            let target = key.nearest(n);
            2f64.powf((target - n) / 12.0)
        }
        None => 1.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hz: f64, sr: u32, secs: f64) -> Vec<f32> {
        (0..(sr as f64 * secs) as usize)
            .map(|i| {
                (0.5 * (i as f64 * hz * std::f64::consts::TAU / sr as f64).sin()
                    + 0.2 * (i as f64 * 2.0 * hz * std::f64::consts::TAU / sr as f64).sin())
                    as f32
            })
            .collect()
    }

    #[test]
    fn parse_keys() {
        let a = Scale::parse("A minor").unwrap();
        assert_eq!(a.root, 9);
        assert_eq!(Scale::parse("c# major").unwrap().root, 1);
        assert_eq!(Scale::parse("cb").unwrap().root, 11);
        assert_eq!(Scale::parse("  eb   dorian ").unwrap().root, 3);
        assert!(Scale::parse("off").unwrap().is_off());
        for bad in [
            "",
            "h minor",
            "a lydian-ish",
            "a minor extra",
            "a###",
            "😀",
            "a\u{0}minor",
        ] {
            assert!(Scale::parse(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn nearest_note_in_key() {
        let am = Scale::parse("a minor").unwrap();
        assert_eq!(am.nearest(69.0), 69.0); // A
        assert_eq!(am.nearest(70.0), 69.0); // A# -> A (tie goes to lower)
        assert_eq!(am.nearest(60.4), 60.0); // -> C
        assert_eq!(am.nearest(61.6), 62.0); // -> D
        let off = Scale::parse("off").unwrap();
        assert_eq!(off.nearest(61.3), 61.3);
        assert!(am.nearest(f64::NAN).is_nan());
        assert_eq!(am.nearest(f64::INFINITY), f64::INFINITY);
        // every result is in the key
        for i in 0..1270 {
            let n = am.nearest(i as f64 / 10.0);
            assert!(am.steps.contains(&(((n as i64) - 9).rem_euclid(12) as u8)));
            assert!((n - i as f64 / 10.0).abs() <= 1.5);
        }
    }

    #[test]
    fn detects_pitch_of_tones() {
        for hz in [80.0, 110.0, 220.0, 330.0, 440.0, 880.0] {
            let got = detect_pitch(&tone(hz, 44100, 0.2), 44100).unwrap();
            assert!(
                (hz_to_note(got) - hz_to_note(hz)).abs() < 0.3,
                "{hz} -> {got}"
            );
        }
        assert_eq!(detect_pitch(&[], 44100), None);
        assert_eq!(detect_pitch(&vec![0.0; 10000], 44100), None);
        assert_eq!(detect_pitch(&[0.5; 10], 44100), None);
    }

    #[test]
    fn autotune_moves_a_flat_note_into_key() {
        // 452 Hz is about 47 cents sharp of A4
        let r = autotune_ratio(
            &tone(452.0, 44100, 0.2),
            44100,
            &Scale::parse("a minor").unwrap(),
        );
        assert!((r - 440.0 / 452.0).abs() < 0.01, "{r}");
        assert_eq!(
            autotune_ratio(
                &tone(452.0, 44100, 0.2),
                44100,
                &Scale::parse("off").unwrap()
            ),
            1.0
        );
        assert_eq!(
            autotune_ratio(&vec![0.0; 1000], 44100, &Scale::parse("a minor").unwrap()),
            1.0
        );
    }
}
