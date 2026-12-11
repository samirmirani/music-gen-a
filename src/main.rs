//! MUSIC·GEN: serve the live-code console, render a song, or write a demo library.
//!
//! ```text
//! app [serve] [--port 8080] [--host 127.0.0.1] [--library library] [--song song.json]
//! app render [--library library] [--song song.json] out.wav
//! app demo-library <dir>
//! ```

use musicgen::app::App;
use musicgen::audio::{wav_bytes, SR};
use musicgen::demo::demo_library;
use musicgen::library::Library;
use musicgen::song::Song;
use musicgen::{http, render};
use std::path::{Path, PathBuf};
use std::sync::Arc;

struct Opts {
    cmd: String,
    port: String,
    host: String,
    library: PathBuf,
    pack: Option<PathBuf>,
    allow_hosts: Vec<String>,
    song: PathBuf,
    rest: Vec<String>,
}

fn parse_args(args: &[String]) -> Result<Opts, String> {
    let mut o = Opts {
        cmd: "serve".into(),
        port: std::env::var("PORT").unwrap_or_else(|_| "8080".into()),
        host: std::env::var("HOST").unwrap_or_else(|_| "127.0.0.1".into()),
        library: "library".into(),
        pack: musicgen::pack::default_dir(),
        allow_hosts: std::env::var("MUSICGEN_ALLOW_HOSTS")
            .unwrap_or_default()
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect(),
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
            "--pack" => o.pack = Some(val("--pack")?.into()),
            "--no-pack" => o.pack = None,
            "--allow-host" => o.allow_hosts.push(val("--allow-host")?),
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

const HELP: &str = "MUSIC·GEN: a live-coded EDM generator

  app [serve] [--port 8080] [--host 127.0.0.1] [--library library] [--song song.json]
            [--pack assets/pack | --no-pack] [--allow-host NAME]...
        answers only for localhost, IP addresses and --allow-host names (or
        MUSICGEN_ALLOW_HOSTS=a,b), against DNS rebinding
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
            Some(d) => demo_library(Path::new(d))
                .map_err(|e| e.to_string())
                .map(|_| println!("wrote a demo library to {d}")),
            None => Err("demo-library needs a folder".into()),
        },
        "render" => (|| {
            let out = o.rest.first().ok_or("render needs an output .wav path")?;
            let song = load_song(&o.song)?;
            let lib = Library::load_with_pack(&o.library, o.pack.as_deref());
            let x = render::render_song(&song, &lib);
            std::fs::write(out, wav_bytes(&x, SR)).map_err(|e| e.to_string())?;
            println!("wrote {out} ({:.1} s)", x.len() as f64 / 2.0 / SR as f64);
            Ok(())
        })(),
        "serve" => (|| {
            let song = load_song(&o.song)?;
            let mut app = App::new(
                song,
                o.library.clone(),
                o.pack.clone(),
                Some(o.song.clone()),
            );
            app.allow_hosts = o.allow_hosts.clone();
            let app = Arc::new(app);
            let addr = format!("{}:{}", o.host, o.port);
            let listener = std::net::TcpListener::bind(&addr)
                .map_err(|e| format!("can't listen on {addr}: {e}"))?;
            println!(
                "listening on :{} (open http://localhost:{}; MCP at /mcp)",
                o.port, o.port
            );
            let handler: Arc<dyn Fn(&http::Request) -> http::Response + Send + Sync> =
                Arc::new(move |r| app.route(r));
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
        assert_eq!(
            (o.cmd.as_str(), o.song.to_str().unwrap(), o.rest[0].as_str()),
            ("render", "a.json", "out.wav")
        );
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
        assert_eq!(
            load_song(Path::new("/no/such/song.json")).unwrap(),
            Song::demo()
        );
        let p = std::env::temp_dir().join(format!("mg-bad-{}.json", std::process::id()));
        std::fs::write(&p, "{").unwrap();
        assert!(load_song(&p).is_err());
        std::fs::remove_file(&p).unwrap();
    }
}
