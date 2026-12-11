//! A song: tempo, key and sections (intro, verse, drop...), each with its
//! own code. A section plays its code for its number of bars (1 bar = 1 cycle).

use crate::tune::Scale;
use serde::{Deserialize, Serialize};

pub const MAX_SECTIONS: usize = 64;
pub const MAX_BARS: u32 = 256;
pub const MAX_TOTAL_BARS: u32 = 1024;
pub const MAX_CODE: usize = 64 * 1024;
pub const MAX_NAME: usize = 24;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Section {
    pub name: String,
    pub bars: u32,
    pub code: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Song {
    pub name: String,
    pub bpm: f64,
    pub key: String,
    pub sections: Vec<Section>,
}

pub fn check_name(n: &str, what: &str) -> Result<(), String> {
    let len = n.chars().count();
    if len == 0 || len > MAX_NAME {
        return Err(format!("{what} must be 1 to {MAX_NAME} characters"));
    }
    if n.chars().any(|c| c.is_control()) || n.trim() != n {
        return Err(format!(
            "{what} can't have control characters or leading/trailing spaces"
        ));
    }
    Ok(())
}

impl Song {
    /// Seconds per cycle (one 4-beat bar).
    pub fn cycle_secs(&self) -> f64 {
        240.0 / self.bpm
    }

    pub fn total_bars(&self) -> u32 {
        self.sections.iter().map(|s| s.bars).sum()
    }

    pub fn section(&self, name: &str) -> Option<usize> {
        self.sections
            .iter()
            .position(|s| s.name.eq_ignore_ascii_case(name))
    }

    pub fn validate(&self) -> Result<(), String> {
        check_name(&self.name, "song name")?;
        if !(self.bpm.is_finite() && (40.0..=300.0).contains(&self.bpm)) {
            return Err("tempo must be 40 to 300 bpm".into());
        }
        let k = Scale::parse(&self.key)?;
        if k.is_off() {
            return Err("the song needs a key, like \"a minor\"".into());
        }
        if self.sections.is_empty() || self.sections.len() > MAX_SECTIONS {
            return Err(format!("a song has 1 to {MAX_SECTIONS} sections"));
        }
        for (i, s) in self.sections.iter().enumerate() {
            check_name(&s.name, "section name")?;
            if !(1..=MAX_BARS).contains(&s.bars) {
                return Err(format!("section '{}' must be 1 to {MAX_BARS} bars", s.name));
            }
            if s.code.len() > MAX_CODE {
                return Err(format!(
                    "section '{}' has over {MAX_CODE} bytes of code",
                    s.name
                ));
            }
            if self.sections[..i]
                .iter()
                .any(|o| o.name.eq_ignore_ascii_case(&s.name))
            {
                return Err(format!("two sections are called '{}'", s.name));
            }
        }
        if self.total_bars() > MAX_TOTAL_BARS {
            return Err(format!("a song is at most {MAX_TOTAL_BARS} bars"));
        }
        Ok(())
    }

    /// The song a new project starts with: built-in sounds only.
    pub fn demo() -> Song {
        let s = |name: &str, bars: u32, code: &str| Section {
            name: name.into(),
            bars,
            code: code.trim_start().into(),
        };
        Song {
            name: "first_light".into(),
            bpm: 132.0,
            key: "a minor".into(),
            sections: vec![
                s(
                    "intro",
                    8,
                    r#"
-- INTRO: kick and a filtered pad
d1 $ s "bd*4" # gain 1.1
d5 $ note "<a3 f3 c4 g3>" # s "supersaw" # lpf (range 400 1600 sine) # verb 0.5 # legato 1
"#,
                ),
                s(
                    "build",
                    4,
                    r#"
-- BUILD: everything rises
d1 $ s "bd*4" # gain 1.1
d3 $ s "hh*8" # gain "0.9 0.6"
d4 $ note "a2*8" # s "bass" # lpf (range 300 3000 saw)
d6 $ s "sn*4 sn*8" # gain (range 0.4 1 saw)
d9 $ s "riser/4" # gain 0.7
"#,
                ),
                s(
                    "drop",
                    16,
                    r#"
-- DROP: built-in drums and synths, plus two Apollo voice lines from the pack
d1 $ s "bd*4" # gain 1.1
d2 $ s "~ cp ~ cp" # verb 0.2
d3 $ s "hh*8" # gain "0.9 0.6"
d4 $ note "a2 ~ a2 [c3 e3]" # s "bass" # lpf 900
d5 $ note "<[a4 c5 e5 a5]*2 [f4 a4 c5 f5]*2>" # s "supersaw" # lpf 3200 # delay 0.3
d7 $ every 4 (fast 2) $ s "rim(3,8)"
d6 $ slow 4 $ vox "nasa_apollo_11_eagle_has_landed:3.9-4.9 ~ nasa_apollo_11_thats_one_small_step_for_a_man:0.3-1.5 ~"
  # verb 0.35 # gain 1.4
"#,
                ),
                s(
                    "break",
                    8,
                    r#"
-- BREAK: the built-in MIDI on the sampled piano, over the sampled pad
d5 $ note "<a3 f3 c4 g3>" # s "pad" # verb 0.5 # legato 1
d8 $ phrase "demo_arps:1-4:1" # s "piano" # verb 0.3 # gain 0.9
"#,
                ),
                s(
                    "outro",
                    4,
                    r#"
-- OUTRO
d1 $ s "bd*4" # gain 0.9
"#,
                ),
            ],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn demo_is_valid() {
        let d = Song::demo();
        d.validate().unwrap();
        assert_eq!(d.total_bars(), 40);
        assert_eq!(d.section("DROP"), Some(2));
        assert!((d.cycle_secs() - 240.0 / 132.0).abs() < 1e-9);
    }

    #[test]
    fn validation_table() {
        type Breaker = Box<dyn Fn(&mut Song)>;
        let bad: Vec<(&str, Breaker)> = vec![
            ("bpm low", Box::new(|s| s.bpm = 39.9)),
            ("bpm high", Box::new(|s| s.bpm = 301.0)),
            ("bpm nan", Box::new(|s| s.bpm = f64::NAN)),
            ("bpm inf", Box::new(|s| s.bpm = f64::INFINITY)),
            ("key", Box::new(|s| s.key = "q minor".into())),
            ("key off", Box::new(|s| s.key = "off".into())),
            ("no sections", Box::new(|s| s.sections.clear())),
            ("zero bars", Box::new(|s| s.sections[0].bars = 0)),
            ("too many bars", Box::new(|s| s.sections[0].bars = 257)),
            ("empty name", Box::new(|s| s.sections[0].name = "".into())),
            (
                "long name",
                Box::new(|s| s.sections[0].name = "x".repeat(25)),
            ),
            (
                "control",
                Box::new(|s| s.sections[0].name = "a\u{7}".into()),
            ),
            ("spaces", Box::new(|s| s.sections[0].name = " a".into())),
            ("dupe", Box::new(|s| s.sections[1].name = "INTRO".into())),
            (
                "code",
                Box::new(|s| s.sections[0].code = "x".repeat(MAX_CODE + 1)),
            ),
            (
                "total",
                Box::new(|s| {
                    s.sections = (0..5)
                        .map(|i| Section {
                            name: format!("s{i}"),
                            bars: 256,
                            code: String::new(),
                        })
                        .collect()
                }),
            ),
            (
                "sections",
                Box::new(|s| {
                    s.sections = (0..65)
                        .map(|i| Section {
                            name: format!("s{i}"),
                            bars: 1,
                            code: String::new(),
                        })
                        .collect()
                }),
            ),
            ("song name", Box::new(|s| s.name = String::new())),
        ];
        for (what, f) in bad {
            let mut s = Song::demo();
            f(&mut s);
            assert!(s.validate().is_err(), "{what}");
        }
        let mut ok = Song::demo();
        ok.sections[0].name = "intro 😀 مرحبا".into();
        ok.sections[0].bars = 256;
        ok.bpm = 40.0;
        ok.validate().unwrap();
    }

    #[test]
    fn json_round_trip() {
        let d = Song::demo();
        let j = serde_json::to_string(&d).unwrap();
        assert_eq!(serde_json::from_str::<Song>(&j).unwrap(), d);
    }
}
