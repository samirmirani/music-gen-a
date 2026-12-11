# EDM generator: design notes

Status: drawing mocks for the main screen (issue #1 is `mocks-first`). This file
records the stack choice the issue asked for; it grows as the build lands.

## Which way, and why

**A single native Rust binary that runs on your machine and serves its own
UI, with a desktop window as an optional wrapper.** Not a hosted web app.

- **The work is heavy and the files are yours.** Transcribing speech with word
  timings (a Whisper model), isolating a voice from a recording, pitch
  correction and rendering a mix are CPU-hungry jobs on WAV/FLAC/MIDI files
  you already have locally. Free hosting tiers can't run them, and uploading
  gigabytes of audio to a cheap server buys nothing.
- **It costs nothing to host.** Mac, Linux and Windows builds come from one
  codebase; GitHub Releases ships them free. A static, read-only demo of the
  UI can go on GitHub Pages later, also free.
- **The agent runs next to it.** The MCP server is part of the same binary
  (stdio for Claude Desktop/Code, or local HTTP), so an AI agent drives the
  real engine on your machine with your files.
- **All Rust.** Engine, DSL, vocal tools and MCP server are Rust crates. The
  UI is Leptos compiled to WebAssembly, served by the binary at
  `http://localhost:8080`; a Tauri shell can wrap that same UI as a desktop
  window with no UI rewrite.
- **Testable at every tier.** Unit tests per crate, integration tests across
  crates and the MCP server, and end-to-end tests that drive the real UI in a
  headless browser (it is a web page on localhost, so Playwright reaches it on
  every OS, including CI).

## Modules (planned)

| Module | Does |
| --- | --- |
| `pattern` | the Tidal-style mini-notation DSL: parse, query cycles, transform |
| `synth` | voices: drum kit, saw/square/sine, filters, envelopes |
| `midi` | read MIDI files, find and extract phrases, turn them into patterns |
| `vocal` | transcribe (words + timings), isolate, clean, auto-tune, treatments |
| `song` | sections (intro/verse/chorus/outro) and what plays in each |
| `render` | mix and write WAV; live preview |
| `mcp` | MCP server exposing all of the above as tools |
| `ui` | Leptos front end |
