//! The app's state and its routes: the console page, the JSON API the page
//! uses, and the MCP endpoint an AI agent uses. Both change the same song.

use crate::audio::{wav_bytes, SR};
use crate::dsl::{self, eval_program, Val};
use crate::http::{Request, Response};
use crate::library::Library;
use crate::render;
use crate::song::{check_name, Section, Song};
use crate::synth;
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};
use std::time::Instant;

/// Cycles a preview loop holds at most.
pub const PREVIEW_BARS: u32 = 16;
/// How long after its last call an agent still shows as connected.
pub const AGENT_FRESH_SECS: u64 = 300;

pub struct App {
    pub song: Mutex<Song>,
    pub version: Mutex<u64>,
    pub lib: RwLock<Arc<Library>>,
    pub lib_dir: PathBuf,
    /// The built-in sound pack, read along with your library.
    pub pack_dir: Option<PathBuf>,
    pub song_path: Option<PathBuf>,
    /// Host names allowed besides localhost and IP addresses (see [`host_allowed`]).
    pub allow_hosts: Vec<String>,
    pub log: Mutex<VecDeque<Value>>,
    pub agent_seen: Mutex<Option<(Instant, String)>>,
}

const INDEX: &str = include_str!("../ui/index.html");
const JS: &str = include_str!("../ui/app.js");
const CSS: &str = include_str!("../ui/app.css");

impl App {
    pub fn new(
        song: Song,
        lib_dir: PathBuf,
        pack_dir: Option<PathBuf>,
        song_path: Option<PathBuf>,
    ) -> App {
        let lib = Library::load_with_pack(&lib_dir, pack_dir.as_deref());
        App {
            song: Mutex::new(song),
            version: Mutex::new(1),
            lib: RwLock::new(Arc::new(lib)),
            lib_dir,
            pack_dir,
            song_path,
            allow_hosts: Vec::new(),
            log: Mutex::new(VecDeque::new()),
            agent_seen: Mutex::new(None),
        }
    }

    pub fn lib(&self) -> Arc<Library> {
        self.lib.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn song(&self) -> Song {
        self.song.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn version(&self) -> u64 {
        *self.version.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn log(&self, who: &str, msg: String) {
        let mut l = self.log.lock().unwrap_or_else(|e| e.into_inner());
        l.push_back(json!({"who": who, "msg": msg, "at": now_secs()}));
        while l.len() > 50 {
            l.pop_front();
        }
    }

    /// Applies a change to the song if the result is valid, then saves it.
    pub fn update(&self, f: impl FnOnce(&mut Song) -> Result<(), String>) -> Result<Song, String> {
        let mut g = self.song.lock().unwrap_or_else(|e| e.into_inner());
        let mut s = g.clone();
        f(&mut s)?;
        s.validate()?;
        *g = s.clone();
        drop(g);
        *self.version.lock().unwrap_or_else(|e| e.into_inner()) += 1;
        if let Some(p) = &self.song_path {
            let tmp = p.with_extension("json.tmp");
            let body = serde_json::to_vec_pretty(&s).map_err(|e| e.to_string())?;
            std::fs::write(&tmp, body)
                .and_then(|_| std::fs::rename(&tmp, p))
                .map_err(|e| format!("couldn't save the song: {e}"))?;
        }
        Ok(s)
    }

    /// Evaluates a section's code and reports each part.
    pub fn eval_report(&self, song: &Song, idx: usize) -> Value {
        let lib = self.lib();
        let sec = &song.sections[idx];
        let (parts, errors) = eval_program(&sec.code, &*lib);
        let cycles = sec.bars.min(PREVIEW_BARS) as usize;
        let pats: Vec<_> = parts.iter().filter_map(|p| p.pattern.clone()).collect();
        let unknown = render::unknown_sounds(&pats, sec.bars, &lib);
        let parts_json: Vec<Value> = parts
            .iter()
            .map(|p| {
                let mut kind = "synth";
                let mut vox: Vec<Value> = Vec::new();
                let steps: Vec<Vec<u8>> = match &p.pattern {
                    Some(pat) => {
                        for e in pat.onsets(crate::frac::Frac::ZERO, crate::frac::Frac::int(cycles.max(1) as i128)) {
                            let v = &e.value;
                            if let Some(r) = v.get("vox").and_then(Val::str) {
                                kind = "vox";
                                let item = json!({"rec": r, "from": v.get("from").and_then(Val::num), "to": v.get("to").and_then(Val::num)});
                                if !vox.contains(&item) {
                                    vox.push(item);
                                }
                            } else if kind != "vox" && v.get("s").and_then(Val::str).is_some_and(|s| synth::DRUMS.contains(&s) || lib.has_sample(s)) {
                                kind = "drums";
                            }
                        }
                        dsl::steps(pat, 0, cycles.max(1)).into_iter().map(|c| c.iter().map(|b| *b as u8).collect()).collect()
                    }
                    None => vec![],
                };
                json!({"id": p.id, "line": p.line, "end_line": p.end_line, "kind": kind, "steps": steps, "vox": vox,
                       "error": p.error.as_ref().map(|e| json!({"line": e.line, "col": e.col, "msg": e.msg}))})
            })
            .collect();
        json!({
            "section": sec.name,
            "parts": parts_json,
            "errors": errors.iter().map(|e| json!({"line": e.line, "col": e.col, "msg": e.msg})).collect::<Vec<_>>(),
            "warnings": unknown.iter().map(|u| format!("no sound called '{u}': try one of {}", synth::DRUMS.iter().chain(synth::SYNTHS).cloned().collect::<Vec<_>>().join(" "))).collect::<Vec<_>>(),
            "version": self.version(),
        })
    }

    pub fn state(&self) -> Value {
        let agent = self
            .agent_seen
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let agent = match agent {
            Some((t, tool)) => {
                json!({"connected": t.elapsed().as_secs() < AGENT_FRESH_SECS, "last_tool": tool, "ago": t.elapsed().as_secs()})
            }
            None => json!({"connected": false}),
        };
        json!({
            "song": self.song(),
            "version": self.version(),
            "agent": agent,
            "log": self.log.lock().unwrap_or_else(|e| e.into_inner()).iter().cloned().collect::<Vec<_>>(),
        })
    }

    /// Guards against other web pages driving the app from a browser: a
    /// request that says it comes from a page must come from this one.
    fn same_origin(req: &Request) -> bool {
        match (req.header("origin"), req.header("host")) {
            (None, _) => true,
            (Some(o), Some(h)) => {
                o.split_once("://")
                    .map(|(_, rest)| rest.trim_end_matches('/'))
                    == Some(h)
            }
            (Some(_), None) => false,
        }
    }

    pub fn route(&self, req: &Request) -> Response {
        let m = req.method.as_str();
        let p = req.path.as_str();
        if !host_allowed(req.header("host"), &self.allow_hosts) {
            eprintln!(
                "refused a request for Host {:?}: start with --allow-host NAME to allow it",
                req.header("host").unwrap_or("")
            );
            return Response::text(421, "this server only answers for localhost, IP addresses and names given with --allow-host");
        }
        if m != "GET" && m != "HEAD" && !Self::same_origin(req) {
            return Response::text(403, "cross-origin requests are not allowed");
        }
        match (m, p) {
            ("GET", "/") => Response::new(200, "text/html; charset=utf-8", INDEX),
            ("GET", "/app.js") => Response::new(200, "text/javascript; charset=utf-8", JS),
            ("GET", "/app.css") => Response::new(200, "text/css; charset=utf-8", CSS),
            ("GET", "/api/state") => Response::json(200, &self.state()),
            ("GET", "/api/library") => Response::json(
                200,
                &serde_json::to_value(&*self.lib()).unwrap_or(Value::Null),
            ),
            ("POST", "/api/library/reload") => {
                let lib = Library::load_with_pack(&self.lib_dir, self.pack_dir.as_deref());
                *self.lib.write().unwrap_or_else(|e| e.into_inner()) = Arc::new(lib);
                Response::json(
                    200,
                    &serde_json::to_value(&*self.lib()).unwrap_or(Value::Null),
                )
            }
            ("GET", "/api/reference") => Response::json(200, &reference()),
            ("GET", "/api/report") => {
                // what the saved code of a section does, without changing anything
                let song = self.song();
                let name = req.param("section").unwrap_or_default();
                match song.section(&name) {
                    Some(i) => Response::json(200, &self.eval_report(&song, i)),
                    None => Response::json(404, &json!({"error": format!("no section '{name}'")})),
                }
            }
            ("PUT", "/api/song") => match serde_json::from_slice::<Song>(&req.body) {
                Ok(new) => match self.update(|s| {
                    *s = new;
                    Ok(())
                }) {
                    Ok(_) => {
                        self.log("you", "song updated".into());
                        Response::json(200, &self.state())
                    }
                    Err(e) => Response::json(422, &json!({"error": e})),
                },
                Err(e) => Response::json(400, &json!({"error": format!("bad song JSON: {e}")})),
            },
            ("POST", "/api/eval") => {
                let body: Value = match serde_json::from_slice(&req.body) {
                    Ok(v) => v,
                    Err(e) => {
                        return Response::json(400, &json!({"error": format!("bad JSON: {e}")}))
                    }
                };
                let (Some(name), Some(code)) = (body["section"].as_str(), body["code"].as_str())
                else {
                    return Response::json(
                        400,
                        &json!({"error": "send {\"section\": name, \"code\": text}"}),
                    );
                };
                let name = name.to_string();
                let code = code.to_string();
                match self.update(|s| {
                    let i = s.section(&name).ok_or(format!("no section '{name}'"))?;
                    s.sections[i].code = code;
                    Ok(())
                }) {
                    Ok(song) => {
                        let i = song.section(&name).unwrap_or(0);
                        let rep = self.eval_report(&song, i);
                        let n = rep["parts"].as_array().map(|a| a.len()).unwrap_or(0);
                        let ne = rep["errors"].as_array().map(|a| a.len()).unwrap_or(0);
                        self.log("you", format!("{name}: {n} parts, {ne} errors"));
                        Response::json(200, &rep)
                    }
                    Err(e) => Response::json(422, &json!({"error": e})),
                }
            }
            ("GET", "/api/audio/song") => {
                let song = self.song();
                // a 1024-bar song at 40 bpm would need gigabytes in memory
                let secs = song.total_bars() as f64 * song.cycle_secs();
                if secs > render::MAX_SECS {
                    return Response::text(
                        422,
                        &format!(
                            "the song is {:.0} minutes long; rendering is limited to {:.0} minutes",
                            secs / 60.0,
                            render::MAX_SECS / 60.0
                        ),
                    );
                }
                let x = render::render_song(&song, &self.lib());
                Response::new(200, "audio/wav", wav_bytes(&x, SR)).with_header(
                    "Content-Disposition",
                    &format!("attachment; filename=\"{}.wav\"", safe_file(&song.name)),
                )
            }
            ("GET", path) if path.starts_with("/api/audio/section/") => {
                let song = self.song();
                let Some(i) = path["/api/audio/section/".len()..]
                    .parse::<usize>()
                    .ok()
                    .filter(|i| *i < song.sections.len())
                else {
                    return Response::text(404, "no such section");
                };
                let x = render::render_section(&song, i, &self.lib(), PREVIEW_BARS);
                Response::new(200, "audio/wav", wav_bytes(&x, SR))
            }
            ("GET", "/api/audio/preview") => {
                // one expression, for listening to library items before using them
                let src = req.param("code").unwrap_or_default();
                let cycles: u32 = req
                    .param("cycles")
                    .and_then(|c| c.parse().ok())
                    .unwrap_or(2)
                    .clamp(1, 8);
                let lib = self.lib();
                match dsl::eval_expr_at(&src, &*lib) {
                    Ok(p) => Response::new(
                        200,
                        "audio/wav",
                        wav_bytes(
                            &render::render_parts(
                                &[p],
                                cycles,
                                self.song().cycle_secs(),
                                &lib,
                                false,
                            ),
                            SR,
                        ),
                    ),
                    Err((_, e)) => Response::text(422, &e),
                }
            }
            ("POST", "/mcp") => crate::mcp::handle(self, &req.body),
            ("GET", "/mcp") => Response::text(405, "this MCP endpoint takes POSTed JSON-RPC")
                .with_header("Allow", "POST"),
            ("GET", _) | ("HEAD", _) => Response::text(404, "not found"),
            _ => Response::text(404, "not found"),
        }
    }

    // --- operations shared by the API and MCP ---

    pub fn add_section(
        &self,
        name: &str,
        bars: u32,
        code: &str,
        after: Option<&str>,
    ) -> Result<Song, String> {
        check_name(name, "section name")?;
        self.update(|s| {
            if s.section(name).is_some() {
                return Err(format!("there is already a section '{name}'"));
            }
            let at = match after {
                Some(a) => s.section(a).ok_or(format!("no section '{a}'"))? + 1,
                None => s.sections.len(),
            };
            s.sections.insert(
                at,
                Section {
                    name: name.into(),
                    bars,
                    code: code.into(),
                },
            );
            Ok(())
        })
    }

    pub fn note_agent(&self, tool: &str, summary: String) {
        *self.agent_seen.lock().unwrap_or_else(|e| e.into_inner()) =
            Some((Instant::now(), tool.to_string()));
        self.log("agent", summary);
    }
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn safe_file(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .take(40)
        .collect();
    if s.is_empty() {
        "song".into()
    } else {
        s
    }
}

/// The language reference: every function with its help, and the sounds.
pub fn reference() -> Value {
    json!({
        "functions": dsl::builtins().iter().map(|b| json!({"name": b.name, "help": b.help})).collect::<Vec<_>>(),
        "drums": synth::DRUMS,
        "synths": synth::SYNTHS,
        "mini_notation": "\"a b\" sequence · \"~\" rest · \"[a b]\" group · \"<a b>\" one per cycle · \"a, b\" together · \"a*2\" faster · \"a/2\" slower · \"a(3,8)\" euclid · \"a!3\" repeat · \"a@3\" longer · \"a?\" sometimes",
        "statements": "Each part is a line `dN $ expression` (d1 to d16); indented lines continue it. `--` starts a comment. `#` adds controls: s \"bd*4\" # gain 1.2. `$` applies a function to everything after it: every 4 (fast 2) $ s \"hh*8\".",
    })
}

/// Guards against DNS rebinding: a web page on a name that has been pointed
/// at this machine would pass a plain same-origin check. Only `localhost`,
/// IP addresses (any port) and names in `allow` are answered. A missing Host
/// header is refused.
pub fn host_allowed(host: Option<&str>, allow: &[String]) -> bool {
    let Some(h) = host.map(str::trim) else {
        return false;
    };
    if h.is_empty() || h.len() > 255 {
        return false;
    }
    // split off the port: "[::1]:8080", "127.0.0.1:8080", "localhost"
    let name = if let Some(rest) = h.strip_prefix('[') {
        match rest.split_once(']') {
            Some((ip, tail))
                if tail.is_empty()
                    || tail.strip_prefix(':').is_some_and(|p| {
                        !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit())
                    }) =>
            {
                return ip.parse::<std::net::Ipv6Addr>().is_ok();
            }
            _ => return false,
        }
    } else {
        match h.rsplit_once(':') {
            Some((n, p)) if !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) => n,
            Some(_) => return false,
            None => h,
        }
    };
    let name = name.to_ascii_lowercase();
    name == "localhost"
        || name.parse::<std::net::Ipv4Addr>().is_ok()
        || allow.iter().any(|a| a.eq_ignore_ascii_case(&name))
}

#[cfg(test)]
mod host_tests {
    use super::host_allowed;

    #[test]
    fn host_table() {
        let allow = vec!["music.lan".to_string()];
        let ok = [
            "localhost",
            "localhost:8080",
            "LOCALHOST:1",
            "127.0.0.1",
            "127.0.0.1:8080",
            "192.168.1.20:80",
            "[::1]",
            "[::1]:8080",
            "music.lan:8080",
            "Music.LAN",
        ];
        for h in ok {
            assert!(host_allowed(Some(h), &allow), "{h}");
        }
        let bad = [
            "evil.example:8080",
            "evil.example",
            "localhost.evil.example",
            "127.0.0.1.evil.example",
            "localhost:",
            "localhost:80x",
            "[::1",
            "[::1]x",
            "[evil]:80",
            "",
            " ",
            "music.lan.evil",
            "loc\u{0}alhost",
            "😀",
            "1.2.3.4.5",
        ];
        for h in bad {
            assert!(!host_allowed(Some(h), &allow), "{h:?}");
        }
        assert!(!host_allowed(None, &allow));
        assert!(!host_allowed(Some(&"a".repeat(300)), &allow));
        assert!(!host_allowed(Some("music.lan"), &[]));
    }
}
