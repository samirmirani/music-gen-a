//! MUSIC·GEN: serve the live-code console, render a song, or write a demo library.
//!
//! ```text
//! app [serve] [--port 8080] [--host 127.0.0.1] [--library library] [--song song.json]
//! app render [--library library] [--song song.json] out.wav
//! app demo-library <dir>
//! ```

use musicgen::app::App;
use musicgen::audio::{mono_wav_bytes, wav_bytes, SR};
use musicgen::library::Library;
use musicgen::song::Song;
use musicgen::{http, midi, render};
use std::path::{Path, PathBuf};
use std::sync::Arc;

struct Opts {
    cmd: String,
    port: String,
    host: String,
    library: PathBuf,
    song: PathBuf,
    rest: Vec<String>,
}

fn parse_args(args: &[String]) -> Result<Opts, String> {
    let mut o = Opts {
        cmd: "serve".into(),
        port: std::env::var("PORT").unwrap_or_else(|_| "8080".into()),
        host: std::env::var("HOST").unwrap_or_else(|_| "127.0.0.1".into()),
        library: "library".into(),
        song: "song.json".into(),
        rest: vec![],
    };
    let mut it = args.iter();
    let mut first = true;
    while let Some(a) = it.next() {
        let mut val = |name: &str| it.next().cloned().ok_or(format!("{name} needs a value"));
        match a.as_str() {
            "--port" => o.port = val("--port")?,
            "--host" => o.host = val("--host")?,
            "--library" => o.library = val("--library")?.into(),
            "--song" => o.song = val("--song")?.into(),
            "-h" | "--help" => o.cmd = "help".into(),
            s if first && !s.starts_with('-') => o.cmd = s.into(),
            s if s.starts_with('-') => return Err(format!("unknown option {s}")),
            s => o.rest.push(s.into()),
        }
        first = false;
    }
    Ok(o)
}

fn load_song(p: &Path) -> Result<Song, String> {
    match std::fs::read_to_string(p) {
        Ok(t) => {
            let s: Song = serde_json::from_str(&t).map_err(|e| format!("{}: {e}", p.display()))?;
            s.validate().map_err(|e| format!("{}: {e}", p.display()))?;
            Ok(s)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Song::demo()),
        Err(e) => Err(format!("{}: {e}", p.display())),
    }
}

/// Writes demo content: two MIDI phrases, a sung test voice with a
/// transcript, and a kick sample set.
fn demo_library(dir: &Path) -> std::io::Result<()> {
    for d in ["midi", "vocals", "samples"] {
        std::fs::create_dir_all(dir.join(d))?;
    }
    let arp: Vec<(u8, f64, f64)> = (0..32).map(|i| ([57u8, 60, 64, 69, 53, 57, 60, 65][(i % 8) as usize] + if i >= 16 { 12 } else { 0 }, i as f64 * 0.5, 0.4)).collect();
    let chords: Vec<(u8, f64, f64)> = [[57u8, 60, 64], [53, 57, 60], [48, 52, 55], [55, 59, 62]]
        .iter()
        .enumerate()
        .flat_map(|(b, c)| c.iter().map(move |k| (*k, b as f64 * 4.0, 4.0)))
        .collect();
    std::fs::write(dir.join("midi/demo_arps.mid"), midi::write_simple(&[("arp", arp), ("chords", chords)], 96))?;
    // a buzzy "voice": a sawtooth through two vowel formants, one note per word
    let words = ["this", "is", "a", "demo", "voice", "ready", "to", "sing", "along"];
    let notes = [69.3, 71.8, 72.4, 76.2, 74.0, 69.0, 67.4, 72.0, 69.0];
    let mut x = Vec::new();
    let mut ts = Vec::new();
    for (i, (w, n)) in words.iter().zip(notes).enumerate() {
        let start = x.len() as f64 / SR as f64;
        let len = (SR as f64 * 0.42) as usize;
        let hz = 440.0 * 2f64.powf((n - 69.0) / 12.0);
        let mut f1 = musicgen::synth::Svf::new(700.0 + 100.0 * (i % 3) as f32, 0.8, SR);
        let mut f2 = musicgen::synth::Svf::new(1200.0, 0.8, SR);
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
    std::fs::write(dir.join("vocals/demo_voice.words.json"), serde_json::to_string_pretty(&ts)?)?;
    std::fs::create_dir_all(dir.join("samples/thump"))?;
    let kick = musicgen::synth::drum("bd", 3, SR, 1).unwrap_or_default();
    std::fs::write(dir.join("samples/thump/01.wav"), mono_wav_bytes(&kick, SR))?;
    Ok(())
}

const HELP: &str = "MUSIC·GEN: a live-coded EDM generator

  app [serve] [--port 8080] [--host 127.0.0.1] [--library library] [--song song.json]
        open http://localhost:8080; the MCP endpoint is http://localhost:8080/mcp
  app render [--library DIR] [--song FILE] out.wav
  app demo-library DIR      write demo MIDI, a test voice and a sample into DIR
";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let o = match parse_args(&args) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("{e}\n\n{HELP}");
            std::process::exit(2);
        }
    };
    let res: Result<(), String> = match o.cmd.as_str() {
        "help" => {
            print!("{HELP}");
            Ok(())
        }
        "demo-library" => match o.rest.first() {
            Some(d) => demo_library(Path::new(d)).map_err(|e| e.to_string()).map(|_| println!("wrote a demo library to {d}")),
            None => Err("demo-library needs a folder".into()),
        },
        "render" => (|| {
            let out = o.rest.first().ok_or("render needs an output .wav path")?;
            let song = load_song(&o.song)?;
            let lib = Library::load(&o.library);
            let x = render::render_song(&song, &lib);
            std::fs::write(out, wav_bytes(&x, SR)).map_err(|e| e.to_string())?;
            println!("wrote {out} ({:.1} s)", x.len() as f64 / 2.0 / SR as f64);
            Ok(())
        })(),
        "serve" => (|| {
            let song = load_song(&o.song)?;
            let app = Arc::new(App::new(song, o.library.clone(), Some(o.song.clone())));
            let addr = format!("{}:{}", o.host, o.port);
            let listener = std::net::TcpListener::bind(&addr).map_err(|e| format!("can't listen on {addr}: {e}"))?;
            println!("listening on :{} (open http://localhost:{}; MCP at /mcp)", o.port, o.port);
            let handler: Arc<dyn Fn(&http::Request) -> http::Response + Send + Sync> = Arc::new(move |r| app.route(r));
            http::serve(listener, handler);
            Ok(())
        })(),
        other => Err(format!("unknown command '{other}'\n\n{HELP}")),
    };
    if let Err(e) = res {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn args() {
        let o = parse_args(&s(&[])).unwrap();
        assert_eq!(o.cmd, "serve");
        let o = parse_args(&s(&["render", "--song", "a.json", "out.wav"])).unwrap();
        assert_eq!((o.cmd.as_str(), o.song.to_str().unwrap(), o.rest[0].as_str()), ("render", "a.json", "out.wav"));
        assert!(parse_args(&s(&["--port"])).is_err());
        assert!(parse_args(&s(&["serve", "--bogus"])).is_err());
        assert_eq!(parse_args(&s(&["--help"])).unwrap().cmd, "help");
    }

    #[test]
    fn demo_library_loads_and_resolves() {
        use musicgen::dsl::Resolver;
        let d = std::env::temp_dir().join(format!("mg-demo-{}", std::process::id()));
        demo_library(&d).unwrap();
        let lib = Library::load(&d);
        assert!(lib.problems.is_empty(), "{:?}", lib.problems);
        assert_eq!(lib.midi[0].id, "demo_arps");
        assert!(lib.vox("demo_voice", "ready to sing").is_ok());
        assert!(lib.phrase("demo_arps", 1, 2, Some(2)).is_ok());
        assert!(lib.has_sample("thump"));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn missing_song_file_means_the_demo() {
        assert_eq!(load_song(Path::new("/no/such/song.json")).unwrap(), Song::demo());
        let p = std::env::temp_dir().join(format!("mg-bad-{}.json", std::process::id()));
        std::fs::write(&p, "{").unwrap();
        assert!(load_song(&p).is_err());
        std::fs::remove_file(&p).unwrap();
    }
}
