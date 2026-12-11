//! Demo content, so a fresh checkout has something in its library: two MIDI
//! phrases, a sung test voice with a transcript, and a sample set.

use crate::audio::{mono_wav_bytes, SR};
use crate::{midi, synth};
use std::path::Path;

/// Two original tracks (an A minor arpeggio and its chords, 4 bars), made
/// here; also shipped as `assets/midi/demo_arps.mid`.
pub fn demo_arps_midi() -> Vec<u8> {
    let arp: Vec<(u8, f64, f64)> = (0..32)
        .map(|i| {
            (
                [57u8, 60, 64, 69, 53, 57, 60, 65][i % 8] + if i >= 16 { 12 } else { 0 },
                i as f64 * 0.5,
                0.4,
            )
        })
        .collect();
    let chords: Vec<(u8, f64, f64)> = [[57u8, 60, 64], [53, 57, 60], [48, 52, 55], [55, 59, 62]]
        .iter()
        .enumerate()
        .flat_map(|(b, c)| c.iter().map(move |k| (*k, b as f64 * 4.0, 4.0)))
        .collect();
    midi::write_simple(&[("arp", arp), ("chords", chords)], 96)
}

pub fn demo_library(dir: &Path) -> std::io::Result<()> {
    for d in ["midi", "vocals", "samples/thump"] {
        std::fs::create_dir_all(dir.join(d))?;
    }
    std::fs::write(dir.join("midi/demo_arps.mid"), demo_arps_midi())?;
    // a buzzy "voice": a sawtooth through two vowel formants, one slightly
    // off-key note per word, so auto-tune has something to do
    let words = [
        "this", "is", "a", "demo", "voice", "ready", "to", "sing", "along",
    ];
    let notes = [69.3, 71.8, 72.4, 76.2, 74.0, 69.0, 67.4, 72.0, 69.0];
    let mut x = Vec::new();
    let mut ts = Vec::new();
    for (i, (w, n)) in words.iter().zip(notes).enumerate() {
        let start = x.len() as f64 / SR as f64;
        let len = (SR as f64 * 0.42) as usize;
        let hz = 440.0 * 2f64.powf((n - 69.0) / 12.0);
        let mut f1 = synth::Svf::new(700.0 + 100.0 * (i % 3) as f32, 0.8, SR);
        let mut f2 = synth::Svf::new(1200.0, 0.8, SR);
        for j in 0..len {
            let t = j as f64 / SR as f64;
            let saw = ((t * hz).fract() * 2.0 - 1.0) as f32;
            let env = ((j.min(len - j) as f32) / 800.0).min(1.0);
            x.push((f1.band(saw) + 0.5 * f2.band(saw)) * env * 0.5);
        }
        ts.push(serde_json::json!({"w": w, "start": start, "end": x.len() as f64 / SR as f64}));
        x.extend(std::iter::repeat_n(0.0, (SR as f64 * 0.12) as usize));
    }
    std::fs::write(dir.join("vocals/demo_voice.wav"), mono_wav_bytes(&x, SR))?;
    std::fs::write(
        dir.join("vocals/demo_voice.words.json"),
        serde_json::to_string_pretty(&ts)?,
    )?;
    let kick = synth::drum("bd", 3, SR, 1).unwrap_or_default();
    std::fs::write(dir.join("samples/thump/01.wav"), mono_wav_bytes(&kick, SR))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_shipped_midi_is_what_the_code_makes() {
        let dir = crate::pack::default_dir().expect("assets/pack");
        let shipped = std::fs::read(dir.parent().unwrap().join("midi/demo_arps.mid")).unwrap();
        assert_eq!(shipped, super::demo_arps_midi());
    }

    #[test]
    fn built_in_midi_loads_with_the_pack() {
        let dir = crate::pack::default_dir().unwrap();
        let lib = crate::library::Library::load_with_pack(
            std::path::Path::new("/nonexistent"),
            Some(&dir),
        );
        let m = lib
            .midi
            .iter()
            .find(|m| m.id == "demo_arps")
            .expect("demo_arps");
        assert_eq!(m.folder, "built-in");
        assert_eq!(m.bars, 4);
        assert!(lib.problems.is_empty(), "{:?}", lib.problems);
    }
}
