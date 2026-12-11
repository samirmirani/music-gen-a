# EDM generator: design notes

## Which way, and why

**A single native Rust binary that runs on your machine and serves its own
UI.** Not a hosted web app.

- **The work is heavy and the files are yours.** Transcribing speech with word
  timings, isolating a voice, pitch correction and rendering a mix are
  CPU-hungry jobs on WAV/FLAC/MIDI files you already have locally. Free
  hosting tiers can't run them, and uploading gigabytes of audio to a cheap
  server buys nothing.
- **It costs nothing to host.** Mac, Linux and Windows builds come from one
  codebase; GitHub Releases can ship them free.
- **The agent runs next to it.** The MCP server is part of the same binary
  (`/mcp`), so an AI agent drives the real engine on your machine, and you
  watch its changes live in the console.
- **Testable at every tier.** Unit tests per module, integration tests over a
  real socket, and end-to-end journeys that drive the console in headless
  Chromium.

### The UI: plain HTML, CSS and JS, not Leptos (for now)

The first plan was a Leptos (Rust compiled to WebAssembly) front end. This
version doesn't use it: the console is one HTML page, one stylesheet and one
script (about 1,000 lines), embedded in the binary. Everything that matters
(parsing, evaluating, scheduling, synthesis, rendering, the library, MCP) is
Rust on the server; the page only shows it and sends your edits. Leptos would
add a WebAssembly toolchain (a wasm target, `trunk` or `cargo-leptos`,
`wasm-bindgen`) to every build, every test run and every contributor's setup,
for a page that holds almost no logic. If the page grows real client-side
logic, moving it to Leptos is a contained change: the API stays the same.

## Modules

| Module | Does |
| --- | --- |
| `frac` | exact rational time (cycles) |
| `pattern` | Tidal-style patterns: queried by time span; fast, slow, rev, every, stack, cat, euclid |
| `mini` | the mini-notation inside quotes, with limits on hostile input |
| `dsl` | the `dN $ ... # ...` language: parse, evaluate, report errors by line and column |
| `tune` | keys and scales; pitch detection and snap-to-key auto-tune |
| `synth` | drum kit, oscillators, filter, stutter, reverb |
| `render` | events to stereo audio: voices, sends, delay, reverb, loops |
| `midi` | MIDI files to notes; bars to phrases |
| `library` | your MIDI, recordings with transcripts, and samples |
| `audio` | WAV/FLAC/Ogg Opus in, WAV out |
| `pack` | the built-in sound pack: its catalog, instrument key maps, one-shots, speeches |
| `song` | sections, tempo, key; validation |
| `http`, `app` | the server, the console's API |
| `mcp` | the MCP endpoint for agents |

## Limits

Mini-notation strings are at most 8,192 characters, 32 brackets deep and 4,096
events per cycle; a part at most 8,192 events per cycle; `fast` at most 64; 16
parts per section; 64 sections; 256 bars per section and 1,024 per song;
renders at most 30 minutes; request bodies at most 2 MB.
