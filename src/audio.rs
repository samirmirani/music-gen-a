//! Reading WAV and FLAC into mono samples, and writing WAV.

use std::io::Cursor;

pub const SR: u32 = 44_100;
/// The longest audio file we read (one hour at 44.1 kHz).
const MAX_FRAMES: usize = 3600 * SR as usize;

/// Mono samples at [`SR`].
pub fn decode(bytes: &[u8], ext: &str) -> Result<Vec<f32>, String> {
    let (rate, channels, data) = match ext.to_ascii_lowercase().as_str() {
        "wav" => {
            let r =
                hound::WavReader::new(Cursor::new(bytes)).map_err(|e| format!("bad WAV: {e}"))?;
            let spec = r.spec();
            if spec.channels == 0 || spec.sample_rate == 0 {
                return Err("bad WAV header".into());
            }
            if r.duration() as usize > MAX_FRAMES {
                return Err("audio longer than an hour".into());
            }
            let data: Vec<f32> = match spec.sample_format {
                hound::SampleFormat::Float => {
                    r.into_samples::<f32>().map(|s| s.unwrap_or(0.0)).collect()
                }
                hound::SampleFormat::Int => {
                    let scale = 1.0 / (1u64 << (spec.bits_per_sample.clamp(1, 32) - 1)) as f32;
                    r.into_samples::<i32>()
                        .map(|s| s.unwrap_or(0) as f32 * scale)
                        .collect()
                }
            };
            (spec.sample_rate, spec.channels as usize, data)
        }
        "flac" => {
            let mut r = claxon::FlacReader::new(Cursor::new(bytes))
                .map_err(|e| format!("bad FLAC: {e}"))?;
            let info = r.streaminfo();
            if info.channels == 0 || info.sample_rate == 0 {
                return Err("bad FLAC header".into());
            }
            if info.samples.unwrap_or(0) as usize > MAX_FRAMES {
                return Err("audio longer than an hour".into());
            }
            let scale = 1.0 / (1u64 << (info.bits_per_sample.clamp(1, 32) - 1)) as f32;
            let mut data = Vec::new();
            for s in r.samples() {
                data.push(s.map_err(|e| format!("bad FLAC: {e}"))? as f32 * scale);
                if data.len() > MAX_FRAMES * 8 {
                    return Err("audio longer than an hour".into());
                }
            }
            (info.sample_rate, info.channels as usize, data)
        }
        "ogg" | "opus" => {
            use opus_pure::{OggOpusReader, Trim, MAX_PACKET_SAMPLES};
            let mut r =
                OggOpusReader::new(Cursor::new(bytes)).map_err(|e| format!("bad Ogg Opus: {e}"))?;
            let head = r.head().clone();
            let ch = head.channel_count as usize;
            if ch == 0 {
                return Err("bad Ogg Opus header".into());
            }
            let mut dec = head
                .decoder(48_000)
                .map_err(|e| format!("bad Ogg Opus: {e}"))?;
            let mut trim =
                Trim::new(&head, 48_000, ch).map_err(|e| format!("bad Ogg Opus: {e}"))?;
            let mut block = vec![0.0f32; MAX_PACKET_SAMPLES * ch];
            let mut data = Vec::new();
            for packet in r.packets() {
                let packet = packet.map_err(|e| format!("bad Ogg Opus: {e}"))?;
                let n = dec
                    .decode(&packet.data, MAX_PACKET_SAMPLES, &mut block)
                    .map_err(|e| format!("bad Ogg Opus: {e}"))?;
                data.extend_from_slice(trim.keep(&packet, &block[..n * ch]));
                if data.len() > MAX_FRAMES * 8 {
                    return Err("audio longer than an hour".into());
                }
            }
            (48_000, ch, data)
        }
        other => {
            return Err(format!(
                "can't read .{other} audio (WAV, FLAC and Ogg Opus only)"
            ))
        }
    };
    let mono: Vec<f32> = data
        .chunks(channels)
        .map(|c| c.iter().sum::<f32>() / channels as f32)
        .collect();
    Ok(resample(&mono, rate, SR))
}

/// Linear resampling, plenty for speech and drum samples.
pub fn resample(x: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to || x.is_empty() {
        return x.to_vec();
    }
    let ratio = from as f64 / to as f64;
    let n = ((x.len() as f64) / ratio).floor() as usize;
    (0..n)
        .map(|i| {
            let p = i as f64 * ratio;
            let j = p as usize;
            let f = (p - j as f64) as f32;
            let a = x[j.min(x.len() - 1)];
            let b = x[(j + 1).min(x.len() - 1)];
            a + (b - a) * f
        })
        .collect()
}

/// 16-bit stereo WAV bytes from interleaved samples.
pub fn wav_bytes(stereo: &[f32], sr: u32) -> Vec<u8> {
    let data_len = (stereo.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&2u16.to_le_bytes()); // stereo
    out.extend_from_slice(&sr.to_le_bytes());
    out.extend_from_slice(&(sr * 4).to_le_bytes());
    out.extend_from_slice(&4u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for s in stereo {
        let v = if s.is_finite() {
            s.clamp(-1.0, 1.0)
        } else {
            0.0
        };
        out.extend_from_slice(&((v * 32767.0) as i16).to_le_bytes());
    }
    out
}

/// Mono samples to 16-bit mono WAV bytes (for tests and demo content).
pub fn mono_wav_bytes(x: &[f32], sr: u32) -> Vec<u8> {
    let mut buf = Cursor::new(Vec::new());
    {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: sr,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut w = hound::WavWriter::new(&mut buf, spec).expect("in-memory writer");
        for s in x {
            w.write_sample((s.clamp(-1.0, 1.0) * 32767.0) as i16)
                .expect("in-memory write");
        }
        w.finalize().expect("in-memory finalize");
    }
    buf.into_inner()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wav_round_trip_through_decode() {
        let x: Vec<f32> = (0..1000).map(|i| ((i as f32) * 0.01).sin() * 0.5).collect();
        let bytes = mono_wav_bytes(&x, SR);
        let y = decode(&bytes, "WAV").unwrap();
        assert_eq!(y.len(), x.len());
        for (a, b) in x.iter().zip(&y) {
            assert!((a - b).abs() < 1e-3);
        }
    }

    #[test]
    fn decode_resamples_to_44100() {
        let x = vec![0.25f32; 22050];
        let y = decode(&mono_wav_bytes(&x, 22050), "wav").unwrap();
        assert_eq!(y.len(), 44100);
    }

    #[test]
    fn stereo_wav_header_and_clipping() {
        let b = wav_bytes(&[0.0, 2.0, -2.0, f32::NAN], 44100);
        assert_eq!(&b[0..4], b"RIFF");
        assert_eq!(b.len(), 44 + 8);
        assert_eq!(i16::from_le_bytes([b[46], b[47]]), 32767);
        assert_eq!(i16::from_le_bytes([b[48], b[49]]), -32767);
        assert_eq!(i16::from_le_bytes([b[50], b[51]]), 0);
        let r = hound::WavReader::new(Cursor::new(b)).unwrap();
        assert_eq!(r.spec().channels, 2);
    }

    #[test]
    fn decode_refuses_garbage() {
        for (b, e) in [
            (&b""[..], "wav"),
            (b"RIFF0000WAVE", "wav"),
            (b"fLaC", "flac"),
            (b"xx", "mp3"),
        ] {
            assert!(decode(b, e).is_err());
        }
    }

    #[test]
    fn resample_edges() {
        assert!(resample(&[], 22050, 44100).is_empty());
        assert_eq!(resample(&[1.0], 44100, 44100), vec![1.0]);
        assert_eq!(resample(&[1.0, 1.0], 44100, 22050), vec![1.0]);
    }
}

#[cfg(test)]
mod opus_tests {
    use super::*;

    #[test]
    fn decodes_the_pack_piano_opus_to_44100() {
        let dir = crate::pack::default_dir().expect("assets/pack");
        let f = dir.join("instruments/grand_piano_steinway_b/jhpiano_nosus_close_as0_vl2_rr1.ogg");
        let x = decode(&std::fs::read(&f).unwrap(), "ogg").unwrap();
        assert!(x.len() > SR as usize, "{}", x.len());
        assert!(x.iter().all(|v| v.is_finite()));
        assert!(x.iter().any(|v| v.abs() > 0.01));
        // truncated or junk Opus is an error, not a panic
        let bytes = std::fs::read(&f).unwrap();
        for cut in [0, 10, 100, bytes.len() / 2] {
            let _ = decode(&bytes[..cut], "ogg");
        }
        assert!(decode(b"OggS junk", "opus").is_err());
    }
}
