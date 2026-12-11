//! Turns parts into sound: each event picks a voice (drum, synth, sample or
//! vocal), shapes it, and mixes it with reverb and delay.

use crate::audio::SR;
use crate::dsl::{eval_program, Ctrl, CtrlPat, Val};
use crate::frac::Frac;
use crate::library::Library;
use crate::song::Song;
use crate::synth::{self, Reverb, Svf};
use crate::tune::{self, Scale};

/// The longest render: 30 minutes.
pub const MAX_SECS: f64 = 1800.0;
const TAIL_SECS: f64 = 3.0;

fn num(c: &Ctrl, k: &str) -> Option<f64> {
    c.get(k).and_then(Val::num).filter(|x| x.is_finite())
}
fn text<'a>(c: &'a Ctrl, k: &str) -> Option<&'a str> {
    c.get(k).and_then(Val::str)
}

/// True if `s "name"` will make a sound.
pub fn is_known_sound(name: &str, lib: &Library) -> bool {
    synth::DRUMS.contains(&name)
        || synth::SYNTHS.contains(&name)
        || lib.has_sample(name)
        || lib.instrument(name).is_some()
}

/// Sound names used in the first cycles of these parts that nothing plays.
pub fn unknown_sounds(parts: &[CtrlPat], cycles: u32, lib: &Library) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for p in parts {
        for e in p.onsets(Frac::ZERO, Frac::int(cycles.min(16) as i128)) {
            if let Some(s) = text(&e.value, "s") {
                if !is_known_sound(s, lib) && !out.iter().any(|o| o == s) {
                    out.push(s.to_string());
                }
            }
        }
    }
    out
}

/// One event's sound, mono, before pan and sends.
fn voice(c: &Ctrl, dur: f64, lib: &Library, seed: u64) -> Option<Vec<f32>> {
    let speed = num(c, "speed").unwrap_or(1.0).clamp(-16.0, 16.0);
    let legato = num(c, "legato").unwrap_or(1.0).clamp(0.01, 16.0);
    let hold = (dur * legato).clamp(0.005, 30.0);
    let max_len = (SR as f64 * 30.0) as usize;
    let mut x: Vec<f32> = if let Some(rec) = text(c, "vox") {
        let audio = lib.recording_audio(rec).ok()?;
        let from = (num(c, "from")? * SR as f64).max(0.0) as usize;
        let to = ((num(c, "to")? * SR as f64) as usize).min(audio.len());
        if from >= to {
            return None;
        }
        let slice = &audio[from..to];
        let mut rate = speed;
        if let Some(key) = text(c, "tune").and_then(|k| Scale::parse(k).ok()) {
            rate *= tune::autotune_ratio(slice, SR, &key);
        }
        let mut v = synth::play_at(slice, rate, max_len);
        if c.contains_key("legato") {
            v.truncate((hold * SR as f64) as usize);
        }
        v
    } else {
        let s = text(c, "s");
        let n = num(c, "n").unwrap_or(0.0);
        let sample = s.and_then(|s| lib.sample(s, n.max(0.0) as usize));
        if let Some(smp) = sample {
            synth::play_at(&smp, speed, max_len)
        } else if let Some(inst) = s.and_then(|s| lib.instrument(s)) {
            let note =
                num(c, "note").unwrap_or(60.0) + if c.contains_key("note") { 0.0 } else { n };
            sampled(inst, c, note, hold, speed, lib)?
        } else if let Some(d) = s.and_then(|s| synth::drum(s, n.max(0.0) as u32, SR, seed)) {
            if speed != 1.0 {
                synth::play_at(&d, speed, max_len)
            } else {
                d
            }
        } else {
            let name = s.unwrap_or("tri");
            let note =
                num(c, "note").unwrap_or(60.0) + if c.contains_key("note") { 0.0 } else { n };
            let release = num(c, "release").unwrap_or(0.06).clamp(0.0, 10.0);
            let len = ((hold + release) * SR as f64) as usize;
            let mut v = synth::osc(name, tune::note_to_hz(note) as f32, len, SR, seed)?;
            let hold_n = (hold * SR as f64) as usize;
            let rel_n = (release * SR as f64).max(1.0);
            for (i, s) in v.iter_mut().enumerate().skip(hold_n) {
                *s *= (1.0 - (i - hold_n) as f64 / rel_n).max(0.0) as f32;
            }
            v
        }
    };
    if x.is_empty() {
        return None;
    }
    let attack = (num(c, "attack").unwrap_or(0.002).clamp(0.0, 10.0) * SR as f64) as usize;
    for (i, s) in x.iter_mut().enumerate().take(attack) {
        *s *= i as f32 / attack as f32;
    }
    let res = num(c, "resonance").unwrap_or(0.0) as f32;
    if let Some(cut) = num(c, "lpf") {
        let mut f = Svf::new(cut as f32, res, SR);
        x.iter_mut().for_each(|s| *s = f.low(*s));
    }
    if let Some(cut) = num(c, "hpf") {
        let mut f = Svf::new(cut as f32, res, SR);
        x.iter_mut().for_each(|s| *s = f.high(*s));
    }
    if let Some(sh) = num(c, "shape") {
        let k = 1.0 + sh.clamp(0.0, 1.0) as f32 * 12.0;
        let norm = k.tanh();
        x.iter_mut().for_each(|s| *s = (*s * k).tanh() / norm);
    }
    if let Some(n) = num(c, "stutter") {
        x = synth::stutter(&x, n.clamp(1.0, 64.0) as usize);
    }
    let gain = num(c, "gain").unwrap_or(1.0).clamp(0.0, 4.0) as f32;
    x.iter_mut().for_each(|s| *s *= gain);
    Some(x)
}

/// Renders `cycles` cycles of the parts, starting at cycle 0, as interleaved
/// stereo. With `wrap`, sound past the end folds back to the start, for loops.
pub fn render_parts(
    parts: &[CtrlPat],
    cycles: u32,
    cycle_secs: f64,
    lib: &Library,
    wrap: bool,
) -> Vec<f32> {
    let total = cycles as f64 * cycle_secs;
    if cycles == 0 || cycle_secs.is_nan() || cycle_secs <= 0.0 || total > MAX_SECS {
        return Vec::new();
    }
    let len = (total * SR as f64) as usize;
    let tail = (TAIL_SECS * SR as f64) as usize;
    let full = len + tail;
    let mut dry = vec![0f32; full * 2];
    let mut verb_send = vec![0f32; full];
    for (pi, p) in parts.iter().enumerate() {
        let mut delay_send = vec![0f32; full];
        let mut delay_time = 3.0 / 16.0;
        let mut delay_fb = 0.45;
        for e in p.onsets(Frac::ZERO, Frac::int(cycles as i128)) {
            let c = &e.value;
            let start = (e.part.begin.to_f64() * cycle_secs * SR as f64) as usize;
            let dur = e.whole_or_part().dur().to_f64() * cycle_secs;
            let seed = crate::pattern::hash3(
                pi as u64,
                e.part.begin.num() as u64,
                e.part.begin.den() as u64,
            );
            let Some(x) = voice(c, dur, lib, seed) else {
                continue;
            };
            let pan = num(c, "pan").unwrap_or(0.5).clamp(0.0, 1.0) as f32;
            let (gl, gr) = (
                (pan * std::f32::consts::FRAC_PI_2).cos(),
                (pan * std::f32::consts::FRAC_PI_2).sin(),
            );
            let verb = num(c, "verb").unwrap_or(0.0).clamp(0.0, 1.0) as f32;
            let dly = num(c, "delay").unwrap_or(0.0).clamp(0.0, 1.0) as f32;
            if let Some(t) = num(c, "delaytime") {
                delay_time = t.clamp(1.0 / 64.0, 1.0);
            }
            if let Some(f) = num(c, "delayfb") {
                delay_fb = f.clamp(0.0, 0.95);
            }
            for (i, s) in x.iter().enumerate() {
                let mut j = start + i;
                if j >= full {
                    if !wrap {
                        break;
                    }
                    j %= len;
                }
                dry[2 * j] += s * gl;
                dry[2 * j + 1] += s * gr;
                verb_send[j] += s * verb;
                delay_send[j] += s * dly;
            }
        }
        if delay_send.iter().any(|v| *v != 0.0) {
            let d = ((delay_time * cycle_secs * SR as f64) as usize).max(1);
            let mut line = vec![0f32; full];
            for j in 0..full {
                let back = if j >= d { line[j - d] } else { 0.0 };
                line[j] = delay_send[j] + back * delay_fb as f32;
            }
            for j in 0..full {
                let wet = if j >= d { line[j - d] } else { 0.0 };
                dry[2 * j] += wet * 0.7;
                dry[2 * j + 1] += wet * 0.7;
                verb_send[j] += wet * 0.1;
            }
        }
    }
    if verb_send.iter().any(|v| *v != 0.0) {
        let (mut l, mut r) = (Reverb::new(SR, 0), Reverb::new(SR, 23));
        for j in 0..full {
            dry[2 * j] += l.run(verb_send[j]) * 0.9;
            dry[2 * j + 1] += r.run(verb_send[j]) * 0.9;
        }
    }
    if wrap {
        let (head, rest) = dry.split_at_mut(len * 2);
        for (i, v) in rest.iter().enumerate() {
            head[i % (len * 2)] += v;
        }
        dry.truncate(len * 2);
    }
    for s in dry.iter_mut() {
        *s = (*s * 0.45).tanh();
    }
    dry
}

/// One section, looped (it folds its tail back to its start).
pub fn render_section(song: &Song, idx: usize, lib: &Library, max_bars: u32) -> Vec<f32> {
    let Some(sec) = song.sections.get(idx) else {
        return Vec::new();
    };
    let (parts, _) = eval_program(&sec.code, lib);
    let pats: Vec<_> = parts.into_iter().filter_map(|p| p.pattern).collect();
    render_parts(&pats, sec.bars.min(max_bars), song.cycle_secs(), lib, true)
}

/// The whole song, section after section, with the last tail let ring.
pub fn render_song(song: &Song, lib: &Library) -> Vec<f32> {
    let mut out: Vec<f32> = Vec::new();
    let mut pos = 0usize;
    for sec in &song.sections {
        let (parts, _) = eval_program(&sec.code, lib);
        let pats: Vec<_> = parts.into_iter().filter_map(|p| p.pattern).collect();
        let x = render_parts(&pats, sec.bars, song.cycle_secs(), lib, false);
        // the section's tail rings on into the next one
        if out.len() < pos + x.len() {
            out.resize(pos + x.len(), 0.0);
        }
        for (i, v) in x.iter().enumerate() {
            out[pos + i] += v;
        }
        pos += (sec.bars as f64 * song.cycle_secs() * SR as f64) as usize * 2;
    }
    out.iter_mut().for_each(|s| *s = s.clamp(-1.0, 1.0));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsl::eval_expr_at;

    fn pat(src: &str) -> CtrlPat {
        eval_expr_at(src, &Library::default()).unwrap()
    }
    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
    }

    #[test]
    fn a_kick_pattern_renders_with_hits_on_the_beat() {
        let lib = Library::default();
        let x = render_parts(&[pat("s \"bd*4\"")], 1, 2.0, &lib, false);
        assert_eq!(x.len(), 2 * (88200 + (TAIL_SECS * SR as f64) as usize));
        assert!(x.iter().all(|v| v.is_finite() && v.abs() <= 1.0));
        // loud right after each beat, quiet right before
        for beat in 0..4 {
            let at = beat * 22050 * 2;
            assert!(rms(&x[at..at + 2000]) > 0.1, "beat {beat}");
        }
        assert!(rms(&x[2 * 22000..2 * 22050]) < rms(&x[0..100]));
    }

    #[test]
    fn every_param_renders_finite() {
        let lib = Library::default();
        for p in [
            "s \"sn cp hh oh rim lt mt ht cr cb\"",
            "note \"a2 c3\" # s \"saw\" # lpf 400 # resonance 0.9",
            "note \"c4\" # s \"square\" # hpf 2000 # shape 1",
            "note \"c4*4\" # s \"supersaw\" # verb 1 # delay 1 # delayfb 0.95 # delaytime 0.01",
            "note \"c4\" # s \"pluck\" # stutter 64 # pan 0 # gain 4",
            "note \"-100 100\" # s \"sine\" # attack 10 # release 10 # legato 16",
            "s \"bd\" # speed -2",
            "s \"bd\" # speed 0",
            "s \"nosuch\"",
            "note \"c4\"",
        ] {
            let x = render_parts(&[pat(p)], 2, 0.5, &lib, true);
            assert_eq!(x.len(), 2 * 44100, "{p}");
            assert!(x.iter().all(|v| v.is_finite() && v.abs() <= 1.0), "{p}");
        }
    }

    #[test]
    fn silence_and_bad_sizes() {
        let lib = Library::default();
        assert!(render_parts(&[], 0, 1.0, &lib, true).is_empty());
        assert!(render_parts(&[], 1, 0.0, &lib, true).is_empty());
        assert!(render_parts(&[], 1, f64::NAN, &lib, true).is_empty());
        assert!(render_parts(&[], 10_000, 1.0, &lib, true).is_empty());
        let x = render_parts(&[], 1, 0.1, &lib, true);
        assert!(x.iter().all(|v| *v == 0.0));
    }

    #[test]
    fn unknown_sounds_are_reported() {
        let lib = Library::default();
        let u = unknown_sounds(
            &[pat("s \"bd kazoo kazoo\""), pat("note \"c4\" # s \"saw\"")],
            4,
            &lib,
        );
        assert_eq!(u, vec!["kazoo".to_string()]);
    }

    #[test]
    fn whole_song_length_matches_bars() {
        let mut song = Song::demo();
        song.bpm = 240.0; // 1 s per bar
        for s in &mut song.sections {
            s.bars = 1;
        }
        let x = render_song(&song, &Library::default());
        let secs = x.len() as f64 / 2.0 / SR as f64;
        assert!((5.0..=5.0 + TAIL_SECS + 0.01).contains(&secs), "{secs}");
        let one = render_section(&song, 2, &Library::default(), 8);
        assert_eq!(one.len(), 2 * SR as usize);
        assert!(render_section(&song, 99, &Library::default(), 8).is_empty());
    }
}

/// A note on a sampled instrument: every region for the note and velocity
/// plays (they are layers), repitched from its key centre, shaped by its
/// envelope; one-shots play out whole, other notes are held then released.
fn sampled(
    inst: &crate::pack::Instrument,
    c: &Ctrl,
    note: f64,
    hold: f64,
    speed: f64,
    lib: &Library,
) -> Option<Vec<f32>> {
    let n = inst.fold(note);
    let vel = num(c, "velocity").unwrap_or(100.0).clamp(1.0, 127.0) as u8;
    let mut out: Vec<f32> = Vec::new();
    for r in inst.regions_for(n, vel) {
        let audio = lib.pack_audio(&r.sample)?;
        let start =
            ((r.offset_samples.unwrap_or(0.0) / r.sample_rate.max(1.0)) * SR as f64) as usize;
        let src = audio.get(start.min(audio.len())..).unwrap_or(&[]);
        let semis = if r.pitch_keytrack == Some(0.0) {
            0.0
        } else {
            n - r.pitch_keycenter + r.tune_cents.unwrap_or(0.0) / 100.0
        };
        let rate = 2f64.powf(semis / 12.0) * speed;
        let one_shot = r.loop_mode.as_deref() == Some("one_shot");
        let release = num(c, "release")
            .unwrap_or(r.amp_env.release)
            .clamp(0.005, 10.0);
        let max = if one_shot {
            (SR as f64 * 30.0) as usize
        } else {
            ((hold + release) * SR as f64) as usize
        };
        let mut x = synth::play_at(src, rate, max);
        let att = (r.amp_env.attack.clamp(0.0, 10.0) * SR as f64) as usize;
        for (i, s) in x.iter_mut().enumerate().take(att) {
            *s *= i as f32 / att as f32;
        }
        if !one_shot {
            let h = (hold * SR as f64) as usize;
            let rl = (release * SR as f64).max(1.0);
            for (i, s) in x.iter_mut().enumerate().skip(h) {
                *s *= (1.0 - (i - h) as f64 / rl).max(0.0) as f32;
            }
        }
        let g = 10f64.powf(r.gain_db.clamp(-60.0, 24.0) / 20.0) as f32;
        if out.len() < x.len() {
            out.resize(x.len(), 0.0);
        }
        for (o, v) in out.iter_mut().zip(&x) {
            *o += v * g;
        }
    }
    (!out.is_empty()).then_some(out)
}

#[cfg(test)]
mod pack_render_tests {
    use super::*;
    use crate::dsl::eval_expr_at;

    fn lib() -> Library {
        Library::load_with_pack(
            std::path::Path::new("/nonexistent"),
            crate::pack::default_dir().as_deref(),
        )
    }

    #[test]
    fn every_pack_instrument_sounds_across_its_range() {
        let lib = lib();
        assert_eq!(lib.instruments.len(), 11);
        for inst in &lib.instruments {
            let (lo, hi) = inst.key_range;
            for k in [lo, (lo + hi) / 2, hi, 0, 127] {
                let src = format!("note \"{}\" # s \"{}\"", k as i32 - 60, inst.name);
                let p = eval_expr_at(&src, &lib).unwrap();
                let x = render_parts(&[p], 1, 1.0, &lib, false);
                assert!(x.iter().all(|v| v.is_finite() && v.abs() <= 1.0), "{src}");
                let peak = x.iter().fold(0f32, |a, v| a.max(v.abs()));
                // the drum kit has gaps in its key map; everything else sounds everywhere
                if inst.name != "drum_kit_gm" {
                    assert!(peak > 0.01, "{src} is silent");
                }
            }
        }
    }

    #[test]
    fn pack_one_shots_and_speeches_play() {
        let lib = lib();
        for src in [
            "s \"kick:0 snare clap:2 riser\"",
            "s \"kick:26 kick:27 impact\"",
            "vox \"fdr_day_of_infamy_speech_1941:20-22\"",
        ] {
            let p = eval_expr_at(src, &lib).unwrap_or_else(|e| panic!("{src}: {e:?}"));
            let x = render_parts(&[p], 1, 2.0, &lib, false);
            assert!(x.iter().any(|v| v.abs() > 0.01), "{src} is silent");
            assert!(x.iter().all(|v| v.is_finite()), "{src}");
        }
        assert!(
            unknown_sounds(
                &[eval_expr_at("s \"piano kick zzz\"", &lib).unwrap()],
                1,
                &lib
            ) == vec!["zzz".to_string()]
        );
    }
}
