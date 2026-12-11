# Generated EDM sample pack

Original electronic sounds made entirely by `gen_edm.py` from oscillators, seeded white noise and filters. No recorded samples, presets, sample packs or other third-party audio were used, so there is nothing upstream to license or credit.

161 WAV files (37 drums, 112 instrument notes, 12 FX), 7.6 minutes of audio. Every file is 44.1 kHz, 16-bit PCM, stereo, with TPDF dither.

## Layout

| Path | What |
|---|---|
| `drums/*.wav` | One-shot drums, each peak-normalized to -1 dBFS |
| `drums/drum_kit_gm.sfz` | The drums mapped to General MIDI drum notes (one-shot, hats choke) |
| `instruments/<name>.sfz` | SFZ map for each melodic instrument; load it in any SFZ player |
| `instruments/<name>/<name>_nNNN_<note>.wav` | One sample every 3 semitones; NNN is the MIDI note |
| `fx/*.wav` | Risers, downlifters, impacts, sweeps, zaps; each peak-normalized to -1 dBFS |
| `manifest.csv` | One row per WAV: category, kind, MIDI note, duration, peak level, description, license |
| `gen_edm.py` | The generator that made all of this |

Note names use C4 = MIDI 60 and `s` for sharp (`fs3` = F#3 = MIDI 54). Each melodic instrument is scaled by one common gain (its loudest note at -1 dBFS), so notes keep their relative level and play evenly across the keyboard; where notes first differed by more than 3 dB (pluck), each note was evened to the instrument's median level before that gain. Each SFZ region covers its sample's note and the semitone either side, so a player shifts pitch by at most one semitone.

## Melodic instruments

| SFZ | Key range (MIDI) | Samples | Length | Release | Sound |
|---|---|---|---|---|---|
| `instruments/bass_808.sfz` | 23-49 (B0-CS3) | 9 | 3.5 s | 0.3 s | 808 bass: sine with a short pitch knock, tanh saturation, long decay |
| `instruments/sub_bass.sfz` | 23-49 (B0-CS3) | 9 | 3 s | 0.25 s | Clean sine sub bass, about 3 s sustain |
| `instruments/reese_bass.sfz` | 23-52 (B0-E3) | 10 | 3.5 s | 0.4 s | Reese bass: two saws detuned +-10 cents plus a sine sub, 24 dB lowpass, light drive |
| `instruments/acid_bass.sfz` | 23-55 (B0-G3) | 11 | 2.5 s | 0.15 s | 303-style acid bass: saw into a resonant lowpass with a decaying filter envelope, driven |
| `instruments/supersaw_lead.sfz` | 47-85 (B2-CS6) | 13 | 3.5 s | 0.4 s | Supersaw lead: 7 detuned saws spread across the stereo field |
| `instruments/pluck.sfz` | 47-85 (B2-CS6) | 13 | 2 s | 0.3 s | Pluck: saws through a lowpass with a fast filter decay |
| `instruments/pad.sfz` | 35-85 (B1-CS6) | 17 | 6 s | 1.5 s | Supersaw pad: 5 detuned saws, slow attack, lowpassed, wide |
| `instruments/fm_bell_keys.sfz` | 47-97 (B2-CS7) | 17 | 4 s | 0.8 s | 2-operator FM bell/keys (carrier:modulator 1:3), bright attack decaying to a soft tone |
| `instruments/organ_stab.sfz` | 47-85 (B2-CS6) | 13 | 2 s | 0.2 s | House organ stab: additive drawbar-style harmonics with key click, decaying |

## Drums

| File | Kind | Sound |
|---|---|---|
| `drums/kick_808_long.wav` | kick | 808-style long boom kick: sine swept 160 to 49 Hz, long decay |
| `drums/kick_808_short.wav` | kick | 808-style kick with a shorter decay |
| `drums/kick_909.wav` | kick | 909-style punchy kick: fast sweep 230 to 55 Hz, noise click, light drive |
| `drums/kick_909_tuned_up.wav` | kick | 909-style kick tuned higher and tighter |
| `drums/kick_house.wav` | kick | House kick: round 180 to 50 Hz body, soft click |
| `drums/kick_house_deep.wav` | kick | Deep house kick: lower, longer, darker |
| `drums/kick_techno_hard.wav` | kick | Hard techno kick: heavily driven 300 to 52 Hz sweep |
| `drums/kick_trap_punchy.wav` | kick | Trap kick: punchy click, medium boom |
| `drums/kick_dnb_tight.wav` | kick | Drum and bass kick: tight, fast pitch drop, short |
| `drums/kick_lofi_soft.wav` | kick | Lo-fi kick: soft, lowpassed at 2.5 kHz |
| `drums/snare_808.wav` | snare | 808-style snare: 180 + 330 Hz tones and band-passed noise |
| `drums/snare_909.wav` | snare | 909-style snare: pitched tones with a drop, brighter longer noise |
| `drums/snare_trap_snappy.wav` | snare | Trap snare: snappy bright noise, short room |
| `drums/snare_dnb.wav` | snare | Drum and bass snare: tight crack, driven |
| `drums/snare_lofi.wav` | snare | Lo-fi snare: dark, soft, gently saturated |
| `drums/clap_808.wav` | clap | 808-style clap: four short noise bursts at 1.1 kHz and a tail |
| `drums/clap_big_layered.wav` | clap | Big layered clap: two band layers, stereo, with room |
| `drums/clap_tight.wav` | clap | Tight clap: two bursts, short tail |
| `drums/hat_closed_808.wav` | hat_closed | 808-style closed hat: six square oscillators, high-passed |
| `drums/hat_closed_tight.wav` | hat_closed | Tight bright closed hat |
| `drums/hat_closed_soft.wav` | hat_closed | Soft darker closed hat |
| `drums/hat_open_808.wav` | hat_open | 808-style open hat |
| `drums/hat_open_noisy.wav` | hat_open | Noisier, longer open hat |
| `drums/hat_pedal.wav` | hat_pedal | Pedal hat: short soft chick |
| `drums/ride.wav` | ride | Ride cymbal: metal oscillators plus bell partials, long decay |
| `drums/crash.wav` | crash | Crash cymbal: dense metal and noise, long decay |
| `drums/cowbell_808.wav` | cowbell | 808-style cowbell: 540 and 800 Hz squares, band-passed |
| `drums/rim_808.wav` | rim | 808-style rimshot: 1.72 kHz and 480 Hz pings with a click |
| `drums/clave_808.wav` | clave | 808-style clave: 2.48 kHz ping |
| `drums/shaker_short.wav` | shaker | Short shaker: high band-passed noise swell |
| `drums/shaker_long.wav` | shaker | Longer shaker |
| `drums/tom_low_808.wav` | tom | 808-style low tom, 82 Hz |
| `drums/tom_mid_808.wav` | tom | 808-style mid tom, 120 Hz |
| `drums/tom_high_808.wav` | tom | 808-style high tom, 175 Hz |
| `drums/perc_zap.wav` | perc | Electronic zap: fast sine sweep 3.3 kHz down to 120 Hz |
| `drums/perc_blip.wav` | perc | FM blip: short 1.25 kHz tone with a decaying modulator |
| `drums/perc_snap.wav` | perc | Snap: two band-passed noise bursts |

GM kit (`drums/drum_kit_gm.sfz`): 35 Acoustic Bass Drum = `kick_house`, 36 Bass Drum 1 = `kick_909`, 37 Side Stick = `rim_808`, 38 Acoustic Snare = `snare_909`, 39 Hand Clap = `clap_808`, 40 Electric Snare = `snare_808`, 41 Low Floor Tom = `tom_low_808`, 42 Closed Hi-Hat = `hat_closed_808`, 43 High Floor Tom = `tom_low_808`, 44 Pedal Hi-Hat = `hat_pedal`, 45 Low Tom = `tom_mid_808`, 46 Open Hi-Hat = `hat_open_808`, 47 Low-Mid Tom = `tom_mid_808`, 48 Hi-Mid Tom = `tom_high_808`, 49 Crash Cymbal 1 = `crash`, 50 High Tom = `tom_high_808`, 51 Ride Cymbal 1 = `ride`, 56 Cowbell = `cowbell_808`, 70 Maracas = `shaker_short`, 75 Claves = `clave_808`.

## FX

| File | Length | Sound |
|---|---|---|
| `fx/riser_noise_2s.wav` | 2 s | White-noise riser, 2 s, lowpass sweeping up 150 Hz to 14 kHz |
| `fx/riser_noise_4s.wav` | 4 s | White-noise riser, 4 s |
| `fx/riser_noise_8s.wav` | 8 s | White-noise riser, 8 s |
| `fx/downlifter_noise_2s.wav` | 2 s | White-noise downlifter, 2 s, lowpass sweeping down |
| `fx/downlifter_noise_4s.wav` | 4 s | White-noise downlifter, 4 s |
| `fx/impact_boom.wav` | 3 s | Impact boom: sub pitch drop with a noise hit and a dark synthetic room |
| `fx/impact_hit.wav` | 3 s | Impact hit: brighter noise hit over a short sub, bigger room |
| `fx/sub_drop.wav` | 2.5 s | Sub drop: sine gliding 150 Hz down to 30 Hz |
| `fx/reverse_crash.wav` | 3 s | Reversed synthesized crash, swelling into the downbeat |
| `fx/sweep_up.wav` | 3 s | Band-pass noise sweep up, 3 s whoosh |
| `fx/sweep_down.wav` | 3 s | Band-pass noise sweep down, 3 s whoosh |
| `fx/laser_zap.wav` | 0.5 s | Laser zap: saw diving from about 4 kHz with a fast wobble |

## How the sounds were made

Everything is synthesized at 88.2 kHz and decimated to 44.1 kHz, which keeps aliasing far below audibility. Saws use PolyBLEP; the metallic squares are additive (odd harmonics only, up to 20 kHz).

- **Kicks:** a sine whose pitch falls exponentially (for example 230 Hz to 55 Hz), an amplitude decay, a 2-3 ms high-passed noise click and tanh saturation.
- **Snares:** one or two sine tones with a short pitch drop, plus band-passed white noise with its own decay; some are driven, one gets a short synthetic room.
- **Claps:** several short band-passed noise bursts about 10 ms apart, the last with a longer tail.
- **Hats and cymbals:** six inharmonic square oscillators (205-800 Hz, the classic 808 set, scaled per sound) plus noise, high-passed, with short or long decays; the ride adds bell partials.
- **Cowbell, rim, clave, toms, percs:** the matching analog-drum recipes (two band-passed squares; fast sine pings; pitched sines with a drop; FM blips and sine sweeps).
- **Basses:** sine with saturation (808), clean sine (sub), two detuned saws plus a sine through a 24 dB lowpass (reese), saw through a resonant state-variable filter with a decaying cutoff (acid).
- **Lead, pluck, pad:** detuned saw stacks spread in stereo; the pluck's filter closes fast, the pad has a 0.9 s attack and a 1.5 s release.
- **FM bell/keys:** 2-operator phase modulation at a 1:3 ratio with a decaying index.
- **Organ stab:** additive harmonics 1, 2, 3, 4, 6, 8 (drawbar style) with a noise key click.
- **FX:** white noise through a swept state-variable filter (risers, downlifters, sweeps), sine pitch drops with noise and a synthetic reverb (impacts), a reversed synthesized crash, and a diving saw (laser).
- **Reverb** where used is a convolution with seeded, exponentially decaying noise, not a recorded room.

## License

These sounds were synthesized from scratch by `gen_edm.py` and contain no third-party material. The asset-pack owner dedicates them to the public domain under [CC0 1.0 Universal](https://creativecommons.org/publicdomain/zero/1.0/): use, change and redistribute them for any purpose, with no attribution needed.

## Regenerate

```sh
python gen_edm.py OUT_DIR
```

Needs Python 3 with numpy and scipy (built with numpy 2.5.5 and scipy 1.18.1). Every random source is seeded from the sound's name, so the same versions rebuild the same audio.
