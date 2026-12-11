# MUSIC·GEN

A live-coded EDM generator. Everything that plays comes out of a small
pattern language modelled on [Tidal Cycles](https://tidalcycles.org): drums,
bass, melodies pulled from MIDI files, and vocals cut from recordings by
their words. You write and shape it in a console in your browser; an AI agent
can do the same through MCP.

```
cargo run --release -- demo-library library   # optional: demo MIDI, a test voice, a sample
cargo run --release                           # then open http://localhost:8080
```

## The example song

With no `song.json` (delete it to get it back), the app opens **first_light**, an example that uses the vocals, MIDI and samples of the built-in library together:

- **build**: a riser from the pack every 4 bars (`s "riser/4"`)
- **drop**: two Apollo 11 voice lines from the pack (`vox "nasa_apollo_11_eagle_has_landed:3.9-4.9 …"`), one every 2 bars over the beat
- **break**: the built-in MIDI file `demo_arps` played on the pack's Steinway (`phrase "demo_arps:1-4:1" # s "piano"`) over the sampled `pad`

Click a section in the song strip and press PLAY.

## The console

- **Code** (middle): one file per section. Each part is a line
  `dN $ ...`; press **Ctrl+Enter** to play the section, **Ctrl+.** to stop.
  The lights beside each part show its 16 steps, with the playhead.
- **Inspector** (right): the part under the cursor. Its knobs (reverb,
  delay, stutter, drive, gain, filter) write `# name value` back into the line.
  For a vocal part it shows the words it uses and the auto-tune key.
- **Library** (left): your recordings (search their words, pick a phrase,
  insert it), MIDI files (pick bars and a track, listen, insert) and samples.
- **Song** (bottom): the sections in order, sized by bars. Click one to edit
  it, `+` to add one, `−`/`+`/`×` to resize or remove the selected one.
- **Transport**: PLAY loops the current section; with LOOP off it plays the
  song on from there. Click the BPM to change the tempo. **Render WAV**
  downloads the whole song.

## The language

```haskell
-- a comment
d1 $ s "bd*4" # gain 1.1                         -- kick on every beat
d2 $ s "~ cp ~ cp" # verb 0.2                    -- clap on 2 and 4
d3 $ every 4 (fast 2) $ s "hh*8"                 -- hats, doubled every 4th bar
d4 $ note "a2 ~ a2 [c3 e3]" # s "bass" # lpf (range 300 2400 sine)
d5 $ phrase "toccata:3-4" # s "supersaw"         -- bars 3-4 of a MIDI file, looped
d6 $ vox "rice:'we choose' ~ ~ rice:'the moon'"  -- words from a recording
  # tune "a minor" # stutter 4 # verb 0.4        -- an indented line continues the part
```

Mini-notation (inside the quotes): `a b` sequence, `~` rest, `[a b]` group,
`<a b>` one per cycle, `a, b` together, `a*2` `a/2` speed, `a(3,8)` euclid,
`a!3` repeat, `a@3` weight, `a _` hold, `a?` sometimes. One cycle is one bar.

Sounds: drums `bd sn cp hh oh rim lt mt ht cr cb` (synthesized; a sample
folder of the same name replaces them), synths `sine tri saw square
supersaw pluck bass`, and any sample folder in your library.

A vocal stops when the next vocal in the same part starts, so long slices never
pile up; `# cut 0` lets them overlap (two vocals that start together otherwise
play only the last), and `# cut 1` (or any number) does the same for any sound.
A slice longer than a bar repeats every bar unless slowed: `slow 2 $ vox "…"`
(the library's insert does this for you).

Functions: `s note n phrase vox gain lpf hpf resonance verb delay delaytime
delayfb pan speed stutter cut velocity shape attack release legato tune fast slow every rev
degrade stack cat fastcat range sine cosine saw isaw tri square rand`. The
console's `/api/reference` lists each with one line of help.

## Your files

```
library/
  midi/toccata.mid           phrase "toccata:3-4"
  vocals/rice.flac           vox "rice:'we choose'"
  vocals/rice.words.json     [{"w": "we", "start": 412.1, "end": 412.3}, ...]
  samples/bd/01.wav          s "bd:0" (files in name order)
```

Recordings can be WAV, FLAC or Ogg Opus. With a `.words.json` transcript (each
word and its start and end in seconds) `vox` can pick by words; without one,
by seconds (`vox "rice:12.5-15"`). Making transcripts automatically is #3.

## The built-in pack (the default library)

`assets/pack/` ships with the app and is always loaded beside your own
`library/` folder (`--pack DIR` to use another copy, `--no-pack` to leave it
out; `MUSICGEN_PACK` works too). Every file is public domain or CC0; its own
`README.md`, `SOURCES.md`, `LICENSES/` and `catalog/` (with a SHA-256 per
file) say where each came from. The files are exactly as delivered.

- **Instruments**, played with `note ... # s "name"`: `piano` (Steinway B,
  88 keys, 3 velocity layers), `pad`, `edm_pluck`, `supersaw_lead`,
  `fm_bell_keys`, `organ_stab`, `bass_808`, `sub_bass`, `reese_bass`,
  `acid_bass`, and `drum_kit_gm` (General MIDI drum keys: `c2` kick, `d2`
  snare, `d#2` clap, `f#2` closed hat...). Notes outside an instrument's range
  move by octaves into it; `velocity` (1 to 127) picks the piano's layer, and
  MIDI phrases pass their own velocities.
- **One-shots**, by kind: `s "kick:3"` (27 kicks), `snare`, `clap`,
  `hat_closed`, `hat_open`, `hat_pedal`, `tom`, `perc`, `ride`, `rim`,
  `shaker`, `crash`, `cowbell`, `clave`, and FX `riser`, `downlifter`,
  `impact`, `sweep`, `reverse`, `zap`. A sample folder of yours with the same
  name wins.
- **MIDI**: `assets/midi/demo_arps.mid`, an original arpeggio and chords made by this project's code. Your own MIDI goes in `library/midi/`, in subfolders if you like (composer/piece); each file shows its folder, and search finds it by folder.
- **Speeches**: 60 public-domain recordings (NASA mission audio, FDR's "Day
  of Infamy", voices from before 1926). They have no transcripts yet (#3), so
  pick a slice by seconds: `vox "fdr_day_of_infamy_speech_1941:20-22.5"`. A
  transcript you add as `library/vocals/<id>.words.json` makes them usable by
  their words too. Don't present them as endorsed by NASA, the White House or
  anyone heard in them.

## An agent at the controls (MCP)

The server speaks MCP (Streamable HTTP, JSON responses) at
`http://localhost:8080/mcp`. For Claude Code:

    claude mcp add --transport http music-gen http://localhost:8080/mcp

Tools: `get_song`, `language_reference`, `list_library`, `search_words`,
`set_section_code`, `add_section`, `remove_section`, `set_section_bars`,
`set_tempo`, `set_key`. Changes show up live in the console, and its output
log says what the agent did.

## Commands

    app [serve] [--port 8080] [--host 127.0.0.1] [--library library] [--song song.json]
    app render [--library DIR] [--song FILE] out.wav
    app demo-library DIR

The song is saved to `song.json` on every change. The server listens on
127.0.0.1 only unless `--host`/`HOST` says otherwise. It answers only requests
addressed to `localhost` or an IP address, or to a name you allow with
`--allow-host NAME` (or `MUSICGEN_ALLOW_HOSTS=a,b`), so a web page can't reach it
through DNS rebinding; and it refuses writes from other web pages
(cross-origin requests).

## Tests

    cargo test

- Unit tests in each module (time, mini-notation, language, synth, MIDI,
  library, audio, songs): table-driven, with hostile and extreme input.
- Integration tests (`tests/api.rs`): the HTTP API and MCP over a real socket.
- End-to-end tests (`tests/e2e.rs`): full journeys through the console in
  headless Chromium (set `CHROME` to its path if it isn't on PATH). They fail
  under `CI=true` when there is no browser, and are skipped with a notice
  otherwise.

`SHOTS_DIR=dir cargo test --test e2e capture_shots -- --ignored` saves
screenshots of the console.
