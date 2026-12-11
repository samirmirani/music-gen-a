//! The library: your MIDI files, recordings with word transcripts, and
//! samples, read from a folder:
//!
//! ```text
//! library/
//!   midi/toccata.mid
//!   vocals/rice.flac            the recording
//!   vocals/rice.words.json      its transcript: [{"w":"we","start":412.1,"end":412.3}, ...]
//!   samples/bd/01.wav           s "bd:0" (files sorted by name)
//! ```

use crate::audio;
use crate::dsl::{PhraseNote, Resolver};
use crate::midi::{self, MidiSong, TrackInfo};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const MAX_FILE: u64 = 1 << 30;
const MAX_WORDS: usize = 500_000;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Word {
    pub w: String,
    pub start: f64,
    pub end: f64,
}

#[derive(Clone, Debug, Serialize)]
pub struct MidiEntry {
    pub id: String,
    pub file: String,
    pub bars: u32,
    pub tracks: Vec<TrackInfo>,
    #[serde(skip)]
    pub song: Arc<MidiSong>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Recording {
    pub id: String,
    pub file: String,
    /// Seconds, from the transcript's last word when the audio isn't read yet.
    pub duration: f64,
    pub transcribed: bool,
    pub words: Vec<Word>,
    #[serde(skip)]
    pub path: PathBuf,
}

#[derive(Clone, Debug, Serialize)]
pub struct SampleSet {
    pub name: String,
    pub files: Vec<String>,
    #[serde(skip)]
    pub paths: Vec<PathBuf>,
}

#[derive(Default, Serialize)]
pub struct Library {
    pub vocals: Vec<Recording>,
    pub midi: Vec<MidiEntry>,
    pub samples: Vec<SampleSet>,
    /// Files that couldn't be read, with why.
    pub problems: Vec<String>,
    #[serde(skip)]
    cache: Mutex<BTreeMap<PathBuf, Arc<Vec<f32>>>>,
}

/// A file name to a library id: lower case, letters, digits, `_` and `-`.
pub fn make_id(stem: &str) -> String {
    let mut s: String = stem
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .take(48)
        .collect();
    if s.is_empty() || !s.as_bytes()[0].is_ascii_alphabetic() {
        s.insert(0, 'x');
    }
    s
}

fn norm_word(w: &str) -> String {
    w.chars()
        .filter(|c| c.is_alphanumeric() || *c == '\'')
        .flat_map(char::to_lowercase)
        .collect::<String>()
        .trim_matches('\'')
        .to_string()
}

/// Parses a transcript: a list of words, or `{"words": [...]}`. Words with
/// bad times are dropped; the rest are sorted by start.
pub fn parse_words(json: &str) -> Result<Vec<Word>, String> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum T {
        List(Vec<Word>),
        Obj { words: Vec<Word> },
    }
    let t: T = serde_json::from_str(json).map_err(|e| format!("bad transcript: {e}"))?;
    let mut ws = match t {
        T::List(v) | T::Obj { words: v } => v,
    };
    if ws.len() > MAX_WORDS {
        return Err(format!("transcript has over {MAX_WORDS} words"));
    }
    ws.retain(|w| {
        w.start.is_finite()
            && w.end.is_finite()
            && w.start >= 0.0
            && w.end > w.start
            && w.end < 86_400.0
    });
    for w in &mut ws {
        w.w = w.w.chars().filter(|c| !c.is_control()).take(64).collect();
    }
    ws.sort_by(|a, b| a.start.total_cmp(&b.start));
    Ok(ws)
}

/// The first run of words matching `phrase` (case and punctuation ignored).
pub fn find_words(words: &[Word], phrase: &str) -> Option<(f64, f64)> {
    let want: Vec<String> = phrase
        .split_whitespace()
        .map(norm_word)
        .filter(|w| !w.is_empty())
        .collect();
    if want.is_empty() || want.len() > words.len() {
        return None;
    }
    let have: Vec<String> = words.iter().map(|w| norm_word(&w.w)).collect();
    (0..=have.len() - want.len())
        .find(|&i| have[i..i + want.len()] == want[..])
        .map(|i| (words[i].start, words[i + want.len() - 1].end))
}

fn files(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|rd| rd.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    v.sort();
    v
}

fn ext(p: &Path) -> String {
    p.extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
}

fn read_small(p: &Path) -> Result<Vec<u8>, String> {
    let len = std::fs::metadata(p).map_err(|e| e.to_string())?.len();
    if len > MAX_FILE {
        return Err("file over 1 GB".into());
    }
    std::fs::read(p).map_err(|e| e.to_string())
}

impl Library {
    /// Reads the folder. Unreadable files are listed in `problems`, never fatal.
    pub fn load(root: &Path) -> Library {
        let mut lib = Library::default();
        let name = |p: &Path| {
            p.file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_string()
        };
        for p in files(&root.join("midi")) {
            if !matches!(ext(&p).as_str(), "mid" | "midi") {
                continue;
            }
            match read_small(&p).and_then(|b| midi::parse(&b)) {
                Ok(song) => lib.midi.push(MidiEntry {
                    id: make_id(p.file_stem().and_then(|s| s.to_str()).unwrap_or("")),
                    file: name(&p),
                    bars: song.bars,
                    tracks: song.tracks.clone(),
                    song: Arc::new(song),
                }),
                Err(e) => lib.problems.push(format!("{}: {e}", name(&p))),
            }
        }
        for p in files(&root.join("vocals")) {
            if !matches!(ext(&p).as_str(), "wav" | "flac") {
                continue;
            }
            let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("");
            let tp = p.with_file_name(format!("{stem}.words.json"));
            let (words, transcribed) = match std::fs::read_to_string(&tp) {
                Ok(j) => match parse_words(&j) {
                    Ok(w) => (w, true),
                    Err(e) => {
                        lib.problems.push(format!("{}: {e}", name(&tp)));
                        (vec![], false)
                    }
                },
                Err(_) => (vec![], false),
            };
            lib.vocals.push(Recording {
                id: make_id(stem),
                file: name(&p),
                duration: words.last().map(|w| w.end).unwrap_or(0.0),
                transcribed,
                words,
                path: p.clone(),
            });
        }
        for p in files(&root.join("samples")) {
            if p.is_dir() {
                let paths: Vec<PathBuf> = files(&p)
                    .into_iter()
                    .filter(|f| matches!(ext(f).as_str(), "wav" | "flac"))
                    .collect();
                if !paths.is_empty() {
                    lib.samples.push(SampleSet {
                        name: make_id(&name(&p)),
                        files: paths.iter().map(|f| name(f)).collect(),
                        paths,
                    });
                }
            } else if matches!(ext(&p).as_str(), "wav" | "flac") {
                lib.samples.push(SampleSet {
                    name: make_id(p.file_stem().and_then(|s| s.to_str()).unwrap_or("")),
                    files: vec![name(&p)],
                    paths: vec![p.clone()],
                });
            }
        }
        dedupe(&mut lib.midi, |m| &mut m.id);
        dedupe(&mut lib.vocals, |m| &mut m.id);
        lib
    }

    fn audio(&self, p: &Path) -> Result<Arc<Vec<f32>>, String> {
        if let Some(a) = self.cache.lock().unwrap_or_else(|e| e.into_inner()).get(p) {
            return Ok(a.clone());
        }
        let bytes = read_small(p)?;
        let a = Arc::new(audio::decode(&bytes, &ext(p))?);
        self.cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(p.to_path_buf(), a.clone());
        Ok(a)
    }

    /// The recording's audio, mono at 44.1 kHz.
    pub fn recording_audio(&self, id: &str) -> Result<Arc<Vec<f32>>, String> {
        let r = self
            .vocals
            .iter()
            .find(|r| r.id == id)
            .ok_or_else(|| format!("no recording '{id}'"))?;
        self.audio(&r.path)
    }

    /// Sample `n` (wrapping) of the set called `name`, if there is one.
    pub fn sample(&self, name: &str, n: usize) -> Option<Arc<Vec<f32>>> {
        let set = self.samples.iter().find(|s| s.name == name)?;
        let p = &set.paths[n % set.paths.len()];
        self.audio(p).ok()
    }

    pub fn has_sample(&self, name: &str) -> bool {
        self.samples.iter().any(|s| s.name == name)
    }
}

fn dedupe<T>(v: &mut [T], id: impl Fn(&mut T) -> &mut String) {
    let mut seen = std::collections::HashSet::new();
    for x in v.iter_mut() {
        let s = id(x);
        let base = s.clone();
        let mut i = 2;
        while !seen.insert(s.clone()) {
            *s = format!("{base}_{i}");
            i += 1;
        }
    }
}

impl Resolver for Library {
    fn phrase(
        &self,
        name: &str,
        from: u32,
        to: u32,
        track: Option<usize>,
    ) -> Result<(Vec<PhraseNote>, u32), String> {
        let m = self.midi.iter().find(|m| m.id == name).ok_or_else(|| {
            let have: Vec<_> = self.midi.iter().map(|m| m.id.as_str()).take(8).collect();
            if have.is_empty() {
                format!("no MIDI file '{name}': the library has none yet")
            } else {
                format!("no MIDI file '{name}': try {}", have.join(", "))
            }
        })?;
        let notes = m.song.phrase(from, to, track)?;
        Ok((notes, to - from + 1))
    }

    fn vox(&self, rec: &str, words: &str) -> Result<(String, f64, f64), String> {
        let r = self
            .vocals
            .iter()
            .find(|r| r.id == rec)
            .ok_or_else(|| format!("no recording '{rec}' in the library"))?;
        if !r.transcribed {
            return Err(format!("'{rec}' has no transcript yet"));
        }
        let (a, b) =
            find_words(&r.words, words).ok_or_else(|| format!("'{rec}' never says \"{words}\""))?;
        Ok((r.id.clone(), a, b))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(w: &str, s: f64) -> Word {
        Word {
            w: w.into(),
            start: s,
            end: s + 0.2,
        }
    }

    #[test]
    fn ids() {
        let cases = [
            ("Rice Speech 1962", "rice_speech_1962"),
            ("1962", "x1962"),
            ("", "x"),
            ("Ünïcode", "_n_code"),
            ("a/b\\c", "a_b_c"),
        ];
        for (i, o) in cases {
            let got = make_id(i);
            if o == "_n_code" {
                assert_eq!(got, "x_n_code");
            } else {
                assert_eq!(got, o);
            }
        }
        assert!(make_id(&"a".repeat(500)).len() <= 48);
    }

    #[test]
    fn transcripts_parse_both_shapes_and_drop_bad_words() {
        let a = parse_words(r#"[{"w":"b","start":2,"end":2.5},{"w":"a","start":1,"end":1.5}]"#)
            .unwrap();
        assert_eq!(a[0].w, "a");
        let b = parse_words(r#"{"words":[{"w":"x","start":1,"end":0.5},{"w":"y","start":-1,"end":1},{"w":"z\u0007","start":0,"end":1}]}"#).unwrap();
        assert_eq!(b.len(), 1);
        assert_eq!(b[0].w, "z");
        for bad in ["", "{", "[1,2]", r#"{"words":3}"#, "null"] {
            assert!(parse_words(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn finding_words() {
        let ws = vec![
            w("We", 1.0),
            w("choose,", 2.0),
            w("to", 3.0),
            w("go", 4.0),
            w("we", 5.0),
            w("choose", 6.0),
        ];
        assert_eq!(find_words(&ws, "we choose"), Some((1.0, 2.2)));
        assert_eq!(find_words(&ws, "WE   CHOOSE!"), Some((1.0, 2.2)));
        assert_eq!(find_words(&ws, "go"), Some((4.0, 4.2)));
        assert_eq!(find_words(&ws, "to go we choose"), Some((3.0, 6.2)));
        assert_eq!(find_words(&ws, "moon"), None);
        assert_eq!(find_words(&ws, ""), None);
        assert_eq!(find_words(&ws, "..."), None);
        assert_eq!(find_words(&[], "we"), None);
        assert_eq!(find_words(&ws, &"we ".repeat(100)), None);
    }

    #[test]
    fn loads_a_folder_and_resolves() {
        let dir = std::env::temp_dir().join(format!("mg-lib-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for d in ["midi", "vocals", "samples/kick"] {
            std::fs::create_dir_all(dir.join(d)).unwrap();
        }
        std::fs::write(
            dir.join("midi/Toccata.mid"),
            midi::write_simple(&[("lead", vec![(60, 0.0, 1.0), (62, 4.0, 1.0)])], 96),
        )
        .unwrap();
        std::fs::write(dir.join("midi/broken.mid"), b"nope").unwrap();
        std::fs::write(
            dir.join("vocals/rice.wav"),
            audio::mono_wav_bytes(&vec![0.1; 4410], 44100),
        )
        .unwrap();
        std::fs::write(
            dir.join("vocals/rice.words.json"),
            r#"[{"w":"we","start":0,"end":0.05},{"w":"choose","start":0.05,"end":0.1}]"#,
        )
        .unwrap();
        std::fs::write(dir.join("vocals/notes.txt"), "ignored").unwrap();
        std::fs::write(
            dir.join("samples/kick/a.wav"),
            audio::mono_wav_bytes(&[0.5; 100], 44100),
        )
        .unwrap();
        let lib = Library::load(&dir);
        assert_eq!(lib.midi.len(), 1);
        assert_eq!(lib.midi[0].id, "toccata");
        assert_eq!(lib.problems.len(), 1);
        assert_eq!(lib.vocals[0].id, "rice");
        assert!(lib.has_sample("kick"));
        assert_eq!(lib.sample("kick", 7).unwrap().len(), 100);
        assert_eq!(
            lib.vox("rice", "We Choose").unwrap(),
            ("rice".into(), 0.0, 0.1)
        );
        assert!(lib.vox("rice", "moon").is_err());
        assert!(lib.vox("nope", "we").is_err());
        assert_eq!(lib.phrase("toccata", 2, 2, None).unwrap().0.len(), 1);
        assert!(lib
            .phrase("nope", 1, 1, None)
            .unwrap_err()
            .contains("toccata"));
        assert_eq!(lib.recording_audio("rice").unwrap().len(), 4410);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn missing_folder_is_an_empty_library() {
        let lib = Library::load(Path::new("/definitely/not/here"));
        assert!(lib.midi.is_empty() && lib.vocals.is_empty() && lib.samples.is_empty());
        assert!(NoLib::check(&lib));
    }
    struct NoLib;
    impl NoLib {
        fn check(l: &Library) -> bool {
            l.phrase("x", 1, 1, None).unwrap_err().contains("none yet")
        }
    }
}
