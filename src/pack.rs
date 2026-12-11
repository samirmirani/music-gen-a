//! The built-in sound pack (`assets/pack/`): sampled instruments with key
//! maps, drum and FX one-shots, and public-domain spoken recordings, all
//! public domain or CC0. Its `catalog/` describes every file; this reads it.
//! Audio is decoded lazily by the library, when first played.

use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Parses CSV with a header row: quoted fields, `""` escapes, commas and
/// newlines inside quotes. Rows shorter than the header get empty fields.
pub fn parse_csv(text: &str) -> Vec<BTreeMap<String, String>> {
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match (quoted, c) {
            (true, '"') if chars.peek() == Some(&'"') => {
                chars.next();
                field.push('"');
            }
            (true, '"') => quoted = false,
            (true, c) => field.push(c),
            (false, '"') if field.is_empty() => quoted = true,
            (false, ',') => row.push(std::mem::take(&mut field)),
            (false, '\r') => {}
            (false, '\n') => {
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
            }
            (false, c) => field.push(c),
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    let mut it = rows.into_iter();
    let Some(head) = it.next() else {
        return Vec::new();
    };
    it.filter(|r| !(r.len() == 1 && r[0].is_empty()))
        .map(|r| {
            head.iter()
                .enumerate()
                .map(|(i, h)| (h.clone(), r.get(i).cloned().unwrap_or_default()))
                .collect()
        })
        .collect()
}

/// `0:11:04` or `11:04` or `64.5` to seconds.
pub fn parse_duration(s: &str) -> Option<f64> {
    let mut secs = 0.0;
    for part in s.trim().split(':') {
        let x: f64 = part
            .trim()
            .parse()
            .ok()
            .filter(|x: &f64| x.is_finite() && *x >= 0.0)?;
        secs = secs * 60.0 + x;
    }
    Some(secs)
}

#[derive(Clone, Debug, Deserialize, Default, PartialEq)]
pub struct AmpEnv {
    #[serde(default)]
    pub attack: f64,
    #[serde(default)]
    pub release: f64,
}

/// One sample and the notes and velocities it plays.
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Region {
    pub sample: String,
    pub lokey: u8,
    pub hikey: u8,
    pub pitch_keycenter: f64,
    #[serde(default)]
    pub lovel: u8,
    #[serde(default = "max_vel")]
    pub hivel: u8,
    #[serde(default = "attack")]
    pub trigger: String,
    #[serde(default)]
    pub gain_db: f64,
    #[serde(default)]
    pub amp_env: AmpEnv,
    #[serde(default = "rate44")]
    pub sample_rate: f64,
    #[serde(default)]
    pub loop_mode: Option<String>,
    #[serde(default)]
    pub offset_samples: Option<f64>,
    #[serde(default)]
    pub tune_cents: Option<f64>,
    #[serde(default)]
    pub pitch_keytrack: Option<f64>,
}
fn max_vel() -> u8 {
    127
}
fn attack() -> String {
    "attack".into()
}
fn rate44() -> f64 {
    44100.0
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct Instrument {
    /// What `s` calls it: `piano`, `pad`, `bass_808`...
    pub name: String,
    pub id: String,
    pub category: String,
    pub key_range: (u8, u8),
    #[serde(skip)]
    pub regions: Vec<Region>,
}

impl Instrument {
    /// Moves a note into the playable range by whole octaves.
    pub fn fold(&self, note: f64) -> f64 {
        let (lo, hi) = (self.key_range.0 as f64, self.key_range.1 as f64);
        if !note.is_finite() {
            return lo;
        }
        if note.abs() > 1e6 {
            return if note < 0.0 { lo } else { hi };
        }
        let mut n = note;
        if n < lo {
            n += 12.0 * ((lo - n) / 12.0).ceil();
        }
        if n > hi {
            n -= 12.0 * ((n - hi) / 12.0).ceil();
        }
        n.clamp(lo, hi)
    }

    /// The regions that sound for this note and velocity (layers play together).
    pub fn regions_for(&self, note: f64, vel: u8) -> Vec<&Region> {
        let k = note.round().clamp(0.0, 127.0) as u8;
        self.regions
            .iter()
            .filter(|r| {
                (r.trigger == "attack" || r.trigger == "first") && !r.sample.starts_with('*')
            })
            .filter(|r| r.lokey <= k && k <= r.hikey && r.lovel <= vel && vel <= r.hivel)
            .collect()
    }
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct SpokenInfo {
    pub file: String,
    pub title: String,
    pub duration: f64,
    pub notes: String,
}

/// The pack as read from its catalog.
#[derive(Clone, Debug, Default)]
pub struct Pack {
    pub root: PathBuf,
    pub instruments: Vec<Instrument>,
    /// Sample sets by kind (`kick`, `snare`, `riser`...), files in name order.
    pub oneshots: BTreeMap<String, Vec<String>>,
    pub spoken: Vec<SpokenInfo>,
    /// General MIDI program to instrument name.
    pub gm: BTreeMap<u8, String>,
    pub problems: Vec<String>,
}

/// Names the built-in synths keep; a pack instrument with one of them is renamed.
const TAKEN: &[&str] = &["sine", "tri", "saw", "square", "supersaw", "pluck", "bass"];

fn short_name(id: &str) -> String {
    let n = match id {
        "vcsl.grand_piano_steinway_b" => "piano".to_string(),
        _ => id.rsplit('.').next().unwrap_or(id).to_string(),
    };
    if TAKEN.contains(&n.as_str()) {
        format!("edm_{n}")
    } else {
        n
    }
}

impl Pack {
    pub fn load(root: &Path) -> Pack {
        let mut p = Pack {
            root: root.to_path_buf(),
            ..Default::default()
        };
        let cat = root.join("catalog");
        let mut ids: BTreeMap<String, String> = BTreeMap::new();
        match std::fs::read_to_string(cat.join("instruments.json"))
            .map_err(|e| e.to_string())
            .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).map_err(|e| e.to_string()))
        {
            Ok(v) => {
                let list = v
                    .as_array()
                    .cloned()
                    .or_else(|| v["instruments"].as_array().cloned())
                    .unwrap_or_default();
                for inst in list {
                    let id = inst["id"].as_str().unwrap_or("").to_string();
                    let file = cat.join("instruments").join(format!("{id}.json"));
                    let regions: Result<Vec<Region>, String> = std::fs::read_to_string(&file)
                        .map_err(|e| e.to_string())
                        .and_then(|t| {
                            serde_json::from_str::<serde_json::Value>(&t).map_err(|e| e.to_string())
                        })
                        .and_then(|j| {
                            serde_json::from_value(j["regions"].clone()).map_err(|e| e.to_string())
                        });
                    match regions {
                        Ok(regions) if !regions.is_empty() => {
                            let kr = &inst["key_range"];
                            let lo = kr[0].as_u64().unwrap_or(0).min(127) as u8;
                            let hi = kr[1].as_u64().unwrap_or(127).min(127) as u8;
                            let name = short_name(&id);
                            ids.insert(id.clone(), name.clone());
                            p.instruments.push(Instrument {
                                name,
                                id,
                                category: inst["category"].as_str().unwrap_or("").to_string(),
                                key_range: (lo.min(hi), hi.max(lo)),
                                regions,
                            });
                        }
                        Ok(_) => p.problems.push(format!("pack instrument {id}: no regions")),
                        Err(e) => p.problems.push(format!("pack instrument {id}: {e}")),
                    }
                }
            }
            Err(e) => p
                .problems
                .push(format!("pack catalog/instruments.json: {e}")),
        }
        if let Ok(t) = std::fs::read_to_string(cat.join("oneshots.csv")) {
            for row in parse_csv(&t) {
                let (file, kind) = (
                    row.get("file").cloned().unwrap_or_default(),
                    row.get("kind").cloned().unwrap_or_default(),
                );
                if file.is_empty() || kind.is_empty() {
                    continue;
                }
                p.oneshots
                    .entry(crate::library::make_id(&kind))
                    .or_default()
                    .push(file);
            }
            for v in p.oneshots.values_mut() {
                v.sort();
            }
        }
        if let Ok(t) = std::fs::read_to_string(cat.join("spoken.csv")) {
            for row in parse_csv(&t) {
                let file = row.get("file").cloned().unwrap_or_default();
                if file.is_empty() {
                    continue;
                }
                p.spoken.push(SpokenInfo {
                    title: row.get("title").cloned().unwrap_or_default(),
                    duration: row
                        .get("duration")
                        .and_then(|d| parse_duration(d))
                        .unwrap_or(0.0),
                    notes: row.get("notes").cloned().unwrap_or_default(),
                    file,
                });
            }
        }
        if let Ok(v) = std::fs::read_to_string(cat.join("gm_map.json"))
            .map(|t| serde_json::from_str::<serde_json::Value>(&t).unwrap_or_default())
        {
            if let Some(progs) = v["programs"].as_object() {
                for (k, id) in progs {
                    if let (Ok(n), Some(id)) = (k.parse::<u8>(), id.as_str()) {
                        if let Some(name) = ids.get(id) {
                            p.gm.insert(n, name.clone());
                        }
                    }
                }
            }
        }
        p
    }

    pub fn instrument(&self, name: &str) -> Option<&Instrument> {
        self.instruments.iter().find(|i| i.name == name)
    }

    pub fn path(&self, rel: &str) -> Option<PathBuf> {
        // catalog paths are relative and must stay inside the pack
        let p = Path::new(rel);
        if rel.is_empty()
            || p.is_absolute()
            || p.components()
                .any(|c| !matches!(c, std::path::Component::Normal(_)))
        {
            return None;
        }
        Some(self.root.join(p))
    }
}

/// Where the pack is: `MUSICGEN_PACK`, else `assets/pack` here, else the
/// one beside the source this binary was built from.
pub fn default_dir() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("MUSICGEN_PACK") {
        return Some(p.into());
    }
    [
        PathBuf::from("assets/pack"),
        Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/pack"),
    ]
    .into_iter()
    .find(|p| p.join("catalog").is_dir())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_table() {
        let rows = parse_csv("a,b,c\n1,\"x, \"\"y\"\"\",3\n\"multi\nline\",,\r\n4\n\n");
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0]["b"], "x, \"y\"");
        assert_eq!(rows[1]["a"], "multi\nline");
        assert_eq!(rows[1]["c"], "");
        assert_eq!(rows[2]["a"], "4");
        assert_eq!(rows[2]["b"], "");
        assert!(parse_csv("").is_empty());
        assert!(parse_csv("only,header").is_empty());
        let _ = parse_csv("\"unterminated,quote\nx");
        let _ = parse_csv("😀,\u{0},\u{202e}\n1,2,3");
    }

    #[test]
    fn durations() {
        assert_eq!(parse_duration("0:11:04"), Some(664.0));
        assert_eq!(parse_duration("1:05"), Some(65.0));
        assert_eq!(parse_duration("64.5"), Some(64.5));
        for bad in ["", "x", "1::2", "-1", "nan", "1:inf"] {
            assert_eq!(parse_duration(bad), None, "{bad}");
        }
    }

    fn inst() -> Instrument {
        let r = |lo, hi, c, lv, hv, t: &str| Region {
            sample: format!("s{lo}.wav"),
            lokey: lo,
            hikey: hi,
            pitch_keycenter: c,
            lovel: lv,
            hivel: hv,
            trigger: t.into(),
            gain_db: 0.0,
            amp_env: AmpEnv::default(),
            sample_rate: 44100.0,
            loop_mode: None,
            offset_samples: None,
            tune_cents: None,
            pitch_keytrack: None,
        };
        Instrument {
            name: "x".into(),
            id: "x".into(),
            category: "".into(),
            key_range: (36, 60),
            regions: vec![
                r(36, 47, 40.0, 0, 64, "attack"),
                r(36, 47, 40.0, 65, 127, "attack"),
                r(48, 60, 52.0, 0, 127, "attack"),
                r(48, 60, 52.0, 0, 127, "attack"),
                r(36, 60, 48.0, 0, 127, "release"),
            ],
        }
    }

    #[test]
    fn regions_by_note_and_velocity_with_layers() {
        let i = inst();
        assert_eq!(i.regions_for(40.0, 30).len(), 1);
        assert_eq!(i.regions_for(40.0, 100)[0].lovel, 65);
        assert_eq!(i.regions_for(50.0, 100).len(), 2); // two layers
        assert!(i.regions_for(70.0, 100).is_empty());
        assert!(i.regions_for(f64::NAN, 100).is_empty() || i.regions_for(f64::NAN, 100).len() <= 2);
    }

    #[test]
    fn fold_into_range_by_octaves() {
        let i = inst();
        for (n, want) in [
            (24.0, 36.0),
            (35.0, 47.0),
            (72.0, 60.0),
            (61.0, 49.0),
            (40.0, 40.0),
            (-1000.0, 44.0),
            (1000.0, 52.0),
            (f64::NAN, 36.0),
            (f64::INFINITY, 36.0),
        ] {
            assert_eq!(i.fold(n), want, "{n}");
        }
        // always in range, same pitch class, and fast even for absurd input
        for n in (-300..400)
            .map(|x| x as f64 * 0.5)
            .chain([1e300, -1e300, f64::MAX, f64::MIN])
        {
            let f = i.fold(n);
            assert!((36.0..=60.0).contains(&f), "{n} -> {f}");
            if n.abs() < 1e6 {
                assert_eq!((f - n).rem_euclid(12.0), 0.0, "{n} -> {f}");
            }
        }
    }

    #[test]
    fn paths_stay_inside_the_pack() {
        let p = Pack {
            root: "/pack".into(),
            ..Default::default()
        };
        assert_eq!(p.path("edm/a.wav"), Some(PathBuf::from("/pack/edm/a.wav")));
        for bad in ["", "/etc/passwd", "../x", "a/../../x", "./a"] {
            assert_eq!(p.path(bad), None, "{bad}");
        }
    }

    #[test]
    fn names() {
        assert_eq!(short_name("vcsl.grand_piano_steinway_b"), "piano");
        assert_eq!(short_name("generated_edm.pluck"), "edm_pluck");
        assert_eq!(short_name("generated_edm.bass_808"), "bass_808");
    }

    #[test]
    fn the_shipped_pack_loads_completely() {
        let Some(dir) = default_dir() else {
            panic!("assets/pack is missing")
        };
        let p = Pack::load(&dir);
        assert!(p.problems.is_empty(), "{:?}", p.problems);
        assert_eq!(p.instruments.len(), 11);
        assert_eq!(p.spoken.len(), 60);
        assert_eq!(p.oneshots["kick"].len(), 27);
        assert_eq!(p.gm.get(&0).map(String::as_str), Some("piano"));
        for i in &p.instruments {
            for r in &i.regions {
                let f = p
                    .path(&r.sample)
                    .unwrap_or_else(|| panic!("{}: bad path {}", i.name, r.sample));
                assert!(f.is_file(), "{}: missing {}", i.name, r.sample);
            }
        }
        for files in p.oneshots.values() {
            for f in files {
                assert!(p.path(f).unwrap().is_file(), "{f}");
            }
        }
        for s in &p.spoken {
            assert!(p.path(&s.file).unwrap().is_file(), "{}", s.file);
            assert!(
                s.duration > 0.0 && s.duration <= 900.0,
                "{} {}",
                s.file,
                s.duration
            );
        }
    }
}
