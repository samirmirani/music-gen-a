//! Reads standard MIDI files into notes, and cuts bars out of them as
//! phrases (1 bar = 1 cycle).

use crate::dsl::PhraseNote;
use crate::frac::Frac;
use midly::{MetaMessage, MidiMessage, Smf, Timing, TrackEventKind};

const MAX_NOTES: usize = 200_000;
pub const MAX_PHRASE_NOTES: usize = 4096;

#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub track: usize,
    pub channel: u8,
    pub key: u8,
    pub velocity: u8,
    /// In ticks from the start of the file.
    pub start: u64,
    pub dur: u64,
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct TrackInfo {
    /// 1-based, counting only tracks with notes.
    pub index: usize,
    pub name: String,
    pub notes: usize,
    pub drums: bool,
}

#[derive(Clone, Debug)]
pub struct MidiSong {
    pub ticks_per_bar: u64,
    pub notes: Vec<Note>,
    pub tracks: Vec<TrackInfo>,
    pub bars: u32,
}

/// Parses MIDI bytes. Bars follow the first time signature (4/4 if none).
pub fn parse(bytes: &[u8]) -> Result<MidiSong, String> {
    let smf = Smf::parse(bytes).map_err(|e| format!("not a MIDI file: {e}"))?;
    let tpq = match smf.header.timing {
        Timing::Metrical(t) => t.as_int() as u64,
        Timing::Timecode(..) => return Err("SMPTE-timed MIDI files are not supported".into()),
    };
    if tpq == 0 {
        return Err("MIDI file has zero ticks per beat".into());
    }
    let mut ticks_per_bar = tpq * 4;
    let mut ts_seen = false;
    let mut raw: Vec<(usize, Note)> = Vec::new();
    let mut names: Vec<String> = Vec::new();
    for (ti, track) in smf.tracks.iter().enumerate() {
        let mut t: u64 = 0;
        let mut open: std::collections::HashMap<(u8, u8), (u64, u8)> = Default::default();
        let mut name = String::new();
        for ev in track {
            t = t.saturating_add(ev.delta.as_int() as u64);
            match ev.kind {
                TrackEventKind::Meta(MetaMessage::TrackName(n)) if name.is_empty() => {
                    name = String::from_utf8_lossy(n)
                        .chars()
                        .filter(|c| !c.is_control())
                        .take(80)
                        .collect();
                }
                TrackEventKind::Meta(MetaMessage::TimeSignature(num, den_pow, _, _))
                    if !ts_seen =>
                {
                    ts_seen = true;
                    if num > 0 && den_pow <= 6 {
                        // num beats of (4 / 2^den_pow) quarters each
                        let q = tpq * 4 * num as u64 / (1u64 << den_pow);
                        if q > 0 {
                            ticks_per_bar = q;
                        }
                    }
                }
                TrackEventKind::Midi { channel, message } => {
                    let ch = channel.as_int();
                    let (key, vel, on) = match message {
                        MidiMessage::NoteOn { key, vel } => {
                            (key.as_int(), vel.as_int(), vel.as_int() > 0)
                        }
                        MidiMessage::NoteOff { key, vel } => (key.as_int(), vel.as_int(), false),
                        _ => continue,
                    };
                    if on {
                        open.insert((ch, key), (t, vel));
                    } else if let Some((s, v)) = open.remove(&(ch, key)) {
                        if raw.len() >= MAX_NOTES {
                            return Err(format!("MIDI file has over {MAX_NOTES} notes"));
                        }
                        raw.push((
                            ti,
                            Note {
                                track: 0,
                                channel: ch,
                                key,
                                velocity: v,
                                start: s,
                                dur: (t - s).max(1),
                            },
                        ));
                    }
                }
                _ => {}
            }
        }
        names.push(name);
    }
    // number the tracks that have notes 1, 2, 3...
    let mut tracks: Vec<TrackInfo> = Vec::new();
    let mut map = std::collections::HashMap::new();
    for (ti, name) in names.iter().enumerate() {
        let ns: Vec<_> = raw.iter().filter(|(t, _)| *t == ti).collect();
        if ns.is_empty() {
            continue;
        }
        let drums = ns.iter().all(|(_, n)| n.channel == 9);
        let index = tracks.len() + 1;
        map.insert(ti, index);
        tracks.push(TrackInfo {
            index,
            name: if name.is_empty() {
                format!("track {index}")
            } else {
                name.clone()
            },
            notes: ns.len(),
            drums,
        });
    }
    let mut notes: Vec<Note> = raw
        .into_iter()
        .map(|(ti, mut n)| {
            n.track = map[&ti];
            n
        })
        .collect();
    notes.sort_by_key(|n| (n.start, n.key));
    let end = notes.iter().map(|n| n.start + n.dur).max().unwrap_or(0);
    let bars = end.div_ceil(ticks_per_bar).min(u32::MAX as u64) as u32;
    Ok(MidiSong {
        ticks_per_bar,
        notes,
        tracks,
        bars,
    })
}

impl MidiSong {
    /// The busiest track that isn't drums (or the busiest of all).
    pub fn main_track(&self) -> Option<usize> {
        let pick = |drums_ok: bool| {
            self.tracks
                .iter()
                .filter(|t| drums_ok || !t.drums)
                .max_by_key(|t| t.notes)
                .map(|t| t.index)
        };
        pick(false).or_else(|| pick(true))
    }

    /// Notes of bars `from..=to` (1-based) on `track`, in cycles from the
    /// phrase start; notes are cut at the phrase end.
    pub fn phrase(
        &self,
        from: u32,
        to: u32,
        track: Option<usize>,
    ) -> Result<Vec<PhraseNote>, String> {
        if from == 0 || to < from {
            return Err("bars count from 1".into());
        }
        if from > self.bars {
            return Err(format!("this file has {} bars", self.bars));
        }
        let track = match track {
            Some(t) if self.tracks.iter().any(|x| x.index == t) => t,
            Some(t) => {
                return Err(format!(
                    "no track {t}: this file has {} tracks with notes",
                    self.tracks.len()
                ))
            }
            None => self.main_track().ok_or("this file has no notes")?,
        };
        let b0 = (from as u64 - 1) * self.ticks_per_bar;
        let b1 = to as u64 * self.ticks_per_bar;
        let tpb = self.ticks_per_bar as i128;
        let mut out = Vec::new();
        for n in self
            .notes
            .iter()
            .filter(|n| n.track == track && n.start >= b0 && n.start < b1)
        {
            let end = (n.start + n.dur).min(b1);
            out.push(PhraseNote {
                start: Frac::new((n.start - b0) as i128, tpb),
                dur: Frac::new((end - n.start).max(1) as i128, tpb),
                note: n.key,
                velocity: n.velocity,
            });
            if out.len() > MAX_PHRASE_NOTES {
                return Err(format!("over {MAX_PHRASE_NOTES} notes in these bars"));
            }
        }
        Ok(out)
    }
}

/// Writes a minimal type-1 MIDI file: one track per entry of
/// `(name, notes as (key, start, dur) in quarter notes)`. Used for demo
/// content and tests.
/// A track for [`write_simple`]: its name and notes as (key, start, length) in quarter notes.
pub type SimpleTrack<'a> = (&'a str, Vec<(u8, f64, f64)>);

pub fn write_simple(tracks: &[SimpleTrack], tpq: u16) -> Vec<u8> {
    use midly::num::{u15, u28, u4, u7};
    use midly::{Format, Header, TrackEvent};
    let mut smf = Smf::new(Header::new(
        Format::Parallel,
        Timing::Metrical(u15::new(tpq)),
    ));
    for (ti, (name, notes)) in tracks.iter().enumerate() {
        let mut evs: Vec<(u64, bool, u8)> = Vec::new();
        for (k, s, d) in notes {
            let s = (s * tpq as f64).round() as u64;
            let d = (d * tpq as f64).round().max(1.0) as u64;
            evs.push((s, true, *k));
            evs.push((s + d, false, *k));
        }
        evs.sort_by_key(|(t, on, _)| (*t, *on));
        let mut tr: Vec<TrackEvent<'static>> = Vec::new();
        let leaked: &'static [u8] = Box::leak(name.as_bytes().to_vec().into_boxed_slice());
        tr.push(TrackEvent {
            delta: u28::new(0),
            kind: TrackEventKind::Meta(MetaMessage::TrackName(leaked)),
        });
        let mut last = 0;
        for (t, on, k) in evs {
            let msg = if on {
                MidiMessage::NoteOn {
                    key: u7::new(k),
                    vel: u7::new(100),
                }
            } else {
                MidiMessage::NoteOff {
                    key: u7::new(k),
                    vel: u7::new(0),
                }
            };
            tr.push(TrackEvent {
                delta: u28::new((t - last) as u32),
                kind: TrackEventKind::Midi {
                    channel: u4::new(ti as u8 % 9),
                    message: msg,
                },
            });
            last = t;
        }
        tr.push(TrackEvent {
            delta: u28::new(0),
            kind: TrackEventKind::Meta(MetaMessage::EndOfTrack),
        });
        smf.tracks.push(tr);
    }
    let mut out = Vec::new();
    smf.write_std(&mut out).expect("write to a Vec cannot fail");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song() -> MidiSong {
        let melody: Vec<(u8, f64, f64)> = (0..16)
            .map(|i| (60 + (i % 5) as u8, i as f64, 0.5))
            .collect();
        let bass = vec![(36, 0.0, 4.0), (38, 4.0, 4.0), (40, 8.0, 6.0)];
        parse(&write_simple(&[("lead", melody), ("bass", bass)], 96)).unwrap()
    }

    #[test]
    fn reads_tracks_and_bars() {
        let s = song();
        assert_eq!(s.ticks_per_bar, 384);
        assert_eq!(s.bars, 4);
        assert_eq!(s.tracks.len(), 2);
        assert_eq!(s.tracks[0].name, "lead");
        assert_eq!(s.tracks[0].notes, 16);
        assert_eq!(s.main_track(), Some(1));
    }

    #[test]
    fn phrase_cuts_bars_and_clips_notes() {
        let s = song();
        let p = s.phrase(2, 2, Some(1)).unwrap();
        assert_eq!(p.len(), 4);
        assert_eq!(p[0].start, Frac::ZERO);
        assert_eq!(p[1].start, Frac::new(1, 4));
        assert_eq!(p[0].dur, Frac::new(1, 8));
        // the bass note at beat 8 lasts 6 beats; cut at the end of bar 3
        let b = s.phrase(3, 3, Some(2)).unwrap();
        assert_eq!(b.len(), 1);
        assert_eq!(b[0].dur, Frac::ONE);
        // whole file
        assert_eq!(s.phrase(1, 4, None).unwrap().len(), 16);
    }

    #[test]
    fn phrase_errors() {
        let s = song();
        assert!(s.phrase(0, 1, None).is_err());
        assert!(s.phrase(3, 2, None).is_err());
        assert!(s.phrase(5, 6, None).is_err());
        assert!(s.phrase(1, 1, Some(3)).is_err());
        assert!(s.phrase(1, 1, Some(0)).is_err());
        // past the end but starting inside: just fewer notes
        assert_eq!(s.phrase(4, 9, Some(1)).unwrap().len(), 4);
    }

    #[test]
    fn rejects_garbage() {
        for bytes in [
            &b""[..],
            b"MThd",
            b"not midi at all",
            &[0u8; 64],
            &[0xffu8; 14],
        ] {
            assert!(parse(bytes).is_err());
        }
        // truncated real file
        let good = write_simple(&[("x", vec![(60, 0.0, 1.0)])], 96);
        for cut in [10, 14, 22, good.len() - 3] {
            let _ = parse(&good[..cut]); // must not panic
        }
    }

    #[test]
    fn empty_file_has_no_phrases() {
        let s = parse(&write_simple(&[("empty", vec![])], 96)).unwrap();
        assert_eq!(s.bars, 0);
        assert!(s.main_track().is_none());
        assert!(s.phrase(1, 1, None).is_err());
    }
}
