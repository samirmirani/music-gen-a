# Audio assets for gen-music-b

**For the coding agent: read this file first.** It describes every sound you're allowed to use
and how to play it in the browser. Every file here is public domain or CC0, so no credits are
needed and nobody can claim it. All paths are relative to this folder.

## Rules

1. **Use only files listed in `catalog/`.** Don't download or generate other audio files.
   Synthesizing sound in code at runtime is fine.
2. **Load lazily.** The pack is 0.6 GB, and most of that is the spoken recordings. Fetch a
   file when it's first needed and cache the decoded buffer.
3. **Spoken recordings are U.S. public domain.** Don't present them as endorsed by NASA, the
   White House or anyone heard in them. The `notes` column in
   `catalog/spoken.csv` has the details.

## What's here

| Path | Contents | Size | Licence |
|---|---|---|---|
| `instruments/grand_piano_steinway_b/` | Steinway B grand piano: 88 keys, 3 velocity layers, release samples. Compressed for the browser (Ogg Opus, 128 kbps); notes longer than 10 s are faded out from 8.5 s. | 20 MB | CC0 (Versilian VCSL) |
| `edm/generated/` | An original EDM kit made for this pack by `gen_edm.py`, with no samples in it: 37 drum one-shots, 12 FX (risers, downlifters, impacts, sweeps), 9 melodic instruments (808, sub, reese and acid basses; supersaw lead; pluck; pad; FM bell keys; organ stab) and a General MIDI drum kit. WAV. | 79 MB | CC0 |
| `edm/meadowlark_kicks/` | 17 kick drum one-shots. WAV. | 1 MB | CC0 |
| `spoken/` | 60 spoken-word recordings, none over 15 minutes. 46 NASA mission clips (Apollo 11 launch and landing moments, Quindar tones, launches), FDR's "Day of Infamy" speech, and 13 pre-1926 voices (Edison, Shackleton, Wilson, T. Roosevelt, Will Rogers). WAV. | 0.5 GB | Public domain (U.S. government works, or published before 1926) |
| `catalog/` | Machine-readable index of everything above | | |
| `LICENSES/` | Licence texts | | |
| `SOURCES.md` | Where every file came from | | |

## Quick picks

| Need | Use this `id` (see `catalog/instruments.json`) or file |
|---|---|
| Piano | `vcsl.grand_piano_steinway_b` |
| Keys, organ | `generated_edm.fm_bell_keys`, `generated_edm.organ_stab` |
| Bass | `generated_edm.bass_808`, `generated_edm.sub_bass`, `generated_edm.reese_bass`, `generated_edm.acid_bass` (MIDI 23–55 only) |
| Lead, pluck, pad | `generated_edm.supersaw_lead`, `generated_edm.pluck`, `generated_edm.pad` |
| Drum kit | `generated_edm.drum_kit_gm`, on GM drum keys: 36 kick, 38 snare, 39 clap, 42 / 44 / 46 hats, 49 crash, 51 ride |
| Single hits, risers, impacts | `catalog/oneshots.csv`: 27 kicks plus snares, claps, hats, toms, percussion and 12 FX |
| Voices | `catalog/spoken.csv` |
| Playing a MIDI file | `catalog/gm_map.json` |

`key_range` gives each instrument's playable notes. Outside it there's no sample, so transpose
by octaves into range. The generated EDM instruments have one sample every 3 semitones and
are repitched in between.

## Catalog

| File | What it gives you |
|---|---|
| `catalog/instruments.json` | One entry per instrument: `id`, `name`, `category`, `key_range` (MIDI notes), `velocity_layers`, `round_robin`, `release_samples`, `formats`, `size_mb`, `license_status`, and `regions_json`. |
| `catalog/instruments/<id>.json` | The instrument's sample map as plain JSON (see below). |
| `catalog/oneshots.csv` | Drum hits and FX to trigger directly: `file`, `category`, `kind` (kick, snare, riser…), `duration_s`, `description`. |
| `catalog/spoken.csv` | The spoken recordings: `file`, `title`, `duration`, source URL, access date, `public_domain_basis`, `notes`. |
| `catalog/gm_map.json` | General MIDI program number (0–127) → instrument `id`. Where it's `null`, use `fallback` (the piano). `drums_channel_10.electronic` is the drum kit. |
| `catalog/files.csv` | Every file: format, sample rate, bit depth, channels, duration, size, SHA-256. |
| `catalog/libraries.json` | Each source: author, licence, repo, pinned commit. |

## Playing an instrument

Each `catalog/instruments/<id>.json` has `regions`. A region is one sample file and the notes
and velocities it covers:

```json
{"sample": "instruments/grand_piano_steinway_b/jhpiano_nosus_close_as0_vl2_rr1.ogg",
 "lokey": 21, "hikey": 23, "pitch_keycenter": 22, "lovel": 0, "hivel": 65,
 "trigger": "attack", "gain_db": -1.0, "sample_rate": 48000,
 "amp_env": {"delay": 0, "attack": 0.004, "hold": 0, "decay": 0, "sustain": 100, "release": 0.4}}
```

`sample_rate` is the sample file's own rate. `offset_samples`, `loop_start` and `loop_end`
count frames at that rate. Divide by it to get seconds. Don't use the decoded buffer's rate,
because browsers resample when decoding.

Optional fields:
- `seq_position`/`seq_length`: cycle through round-robins.
- `lorand`/`hirand`: pick a region by random number.
- `tune_cents`.
- `offset_samples`: where in the sample to start.
- `pan`: -100 to 100.
- `pitch_keytrack`: 0 means don't repitch.
- `loop_mode` with `loop_start`/`loop_end`.
- `group`/`off_by`: choke. Starting a region whose `group` is G stops voices whose `off_by` is
  G, so a closed hi-hat cuts the open one.

To play note `n` at velocity `v` (1–127):

1. Take the regions with `trigger` `"attack"` (or `"first"`) where `lokey ≤ n ≤ hikey` and
   `lovel ≤ v ≤ hivel`. For round-robins, keep only the current `seq_position`, or the regions
   whose `[lorand, hirand)` holds one random number.
2. Play every region that's left, together. Several regions on one note are layers, not
   alternatives.
3. Rate: `playbackRate = 2 ** ((n - pitch_keycenter + (tune_cents ?? 0) / 100) / 12)`, or 1 if
   `pitch_keytrack` is 0.
4. Gain: `10 ** (gain_db / 20)` times a velocity curve, such as `(v / 127) ** 2`.
5. Envelope: `amp_env` times are in seconds and `sustain` in percent. On note-off, ramp down
   over `release`. The piano has `"trigger": "release"` regions: at note-off, play the one
   matching the note. That's the damper sound.

Minimal Web Audio sampler:

```js
const cache = new Map();
async function loadInstrument(id) {
  const inst = await (await fetch(`catalog/instruments/${id}.json`)).json();
  return inst;
}
async function buffer(ctx, path) {
  const url = path.split("/").map(encodeURIComponent).join("/");
  if (!cache.has(path)) cache.set(path, fetch(url).then(r => r.arrayBuffer()).then(b => ctx.decodeAudioData(b)));
  return cache.get(path);
}
const rr = new Map();
async function noteOn(ctx, out, inst, n, v, when = ctx.currentTime) {
  let c = inst.regions.filter(r => (r.trigger === "attack" || r.trigger === "first") && !r.sample.startsWith("*") &&
    r.lokey <= n && n <= r.hikey && r.lovel <= v && v <= r.hivel);
  if (c.some(r => r.seq_length)) { const i = rr.get(inst.id) ?? 0; rr.set(inst.id, i + 1);
    c = c.filter(r => !r.seq_length || r.seq_position === (i % r.seq_length) + 1); }
  if (c.some(r => r.hirand !== undefined)) { const x = Math.random();
    c = c.filter(r => r.hirand === undefined || (r.lorand <= x && x < r.hirand)); }
  const voices = await Promise.all(c.map(async r => {          // every remaining region is a layer
    const src = ctx.createBufferSource(); src.buffer = await buffer(ctx, r.sample);
    src.playbackRate.value = r.pitch_keytrack === 0 ? 1 : 2 ** ((n - r.pitch_keycenter + (r.tune_cents ?? 0) / 100) / 12);
    if (r.loop_mode === "loop_continuous" || r.loop_mode === "loop_sustain") {
      src.loop = true; src.loopStart = r.loop_start / r.sample_rate; src.loopEnd = r.loop_end / r.sample_rate; }
    const g = ctx.createGain(), e = r.amp_env, peak = 10 ** (r.gain_db / 20) * (v / 127) ** 2;
    g.gain.setValueAtTime(0, when);
    g.gain.linearRampToValueAtTime(peak, when + Math.max(e.attack, 0.002));
    g.gain.setTargetAtTime(peak * e.sustain / 100, when + e.attack + e.hold, Math.max(e.decay, 0.01) / 3);
    src.connect(g).connect(out); src.start(when, (r.offset_samples ?? 0) / r.sample_rate);
    return { src, g, release: Math.max(e.release, 0.01) };
  }));
  return { stop(t = ctx.currentTime) { for (const { src, g, release } of voices) {
    g.gain.cancelScheduledValues(t); g.gain.setTargetAtTime(0, t, release / 3); src.stop(t + release * 4); } } };
}
```

Serve this folder over HTTP (for example `python3 -m http.server` run in it) so the page can
fetch the files. Don't use `file://`.

## Formats and browsers

| What | Format |
|---|---|
| Piano | Ogg Opus, 48 kHz stereo |
| EDM kit | WAV, 44.1 kHz 16-bit stereo |
| Spoken | WAV, 44.1 kHz 16-bit |

The piano was tested in Chromium. It decodes, and its note onsets line up with the original
recordings to within 0.4 ms. Firefox also decodes Ogg Opus. Older Safari versions don't.
`decodeAudioData` resamples everything to the AudioContext's rate.

## Provenance

`SOURCES.md` lists where everything came from. `catalog/files.csv` holds each file's SHA-256.
The spoken recordings' source URLs, access dates and public-domain basis are in
`catalog/spoken.csv`.

This folder is the browser version. The full-quality libraries are in
`~/source/pd_instrument_samples`: 305 more instruments, original WAV/FLAC, with SFZ maps.
Ten long spoken recordings were also left out to save space. They're the two hour-long Apollo 11
highlight reels, the Supreme Court arguments and Eisenhower's farewell address, and they're in
`~/source/pd_spoken_samples`. To
rebuild this folder, run

`python3 -I ~/source/pd_instrument_samples/tools/build_bundle.py ~/source/audio_assets ~/source/pd_instrument_samples ~/source/pd_spoken_samples ~/source/pd_instrument_samples/generated_edm --web vcsl.grand_piano_steinway_b --spoken-max-min 15`

Add more instrument ids after `--web`, separated by commas, to include them. Leave out
`--web` to build the full 14 GB pack instead.
