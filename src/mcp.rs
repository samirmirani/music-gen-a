//! The MCP server: JSON-RPC 2.0 over HTTP POST at `/mcp` (the Streamable
//! HTTP transport, JSON responses only). An AI agent uses these tools to
//! write and arrange the song you see in the console.

use crate::app::{reference, App};
use crate::http::Response;
use crate::library::find_words;
use crate::song::check_name;
use serde_json::{json, Value};

pub const PROTOCOL: &str = "2025-06-18";
/// Protocol versions this server can answer in.
pub const SUPPORTED: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];

fn tools() -> Value {
    let s = |d: &str| json!({"type": "string", "description": d});
    let n = |d: &str| json!({"type": "integer", "description": d});
    json!([
        {"name": "get_song", "description": "The whole song: tempo, key, and every section with its bars and code.", "inputSchema": {"type": "object", "properties": {}}},
        {"name": "language_reference", "description": "How to write patterns: every function, the drum and synth names, and the mini-notation.", "inputSchema": {"type": "object", "properties": {}}},
        {"name": "list_library", "description": "MIDI files (with bars and tracks), recordings (with whether they have a transcript) and sample sets you can use.", "inputSchema": {"type": "object", "properties": {}}},
        {"name": "search_words", "description": "Find words in the recordings' transcripts. Returns ready-to-use vox references like rice:'we choose'.", "inputSchema": {"type": "object", "properties": {"query": s("the words to find")}, "required": ["query"]}},
        {"name": "set_section_code", "description": "Replace a section's code and evaluate it. Returns each part's errors.", "inputSchema": {"type": "object", "properties": {"section": s("section name"), "code": s("the code, one `dN $ ...` part per line")}, "required": ["section", "code"]}},
        {"name": "add_section", "description": "Add a section (intro, verse, chorus, drop...).", "inputSchema": {"type": "object", "properties": {"name": s("its name"), "bars": n("its length in bars, 1 to 256"), "code": s("its code (optional)"), "after": s("put it after this section (optional; default at the end)")}, "required": ["name", "bars"]}},
        {"name": "remove_section", "description": "Remove a section.", "inputSchema": {"type": "object", "properties": {"name": s("section name")}, "required": ["name"]}},
        {"name": "set_section_bars", "description": "Change how many bars a section lasts.", "inputSchema": {"type": "object", "properties": {"name": s("section name"), "bars": n("1 to 256")}, "required": ["name", "bars"]}},
        {"name": "set_tempo", "description": "Set the tempo in bpm (40 to 300).", "inputSchema": {"type": "object", "properties": {"bpm": {"type": "number"}}, "required": ["bpm"]}},
        {"name": "set_key", "description": "Set the song's key, like \"a minor\". tune \"...\" on vocals can follow it.", "inputSchema": {"type": "object", "properties": {"key": s("e.g. a minor, c major, f# dorian")}, "required": ["key"]}},
    ])
}

fn rpc_error(id: &Value, code: i64, msg: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": msg}})
}

pub fn handle(app: &App, body: &[u8]) -> Response {
    let req: Value = match serde_json::from_slice(body) {
        Ok(v) => v,
        Err(e) => {
            return Response::json(
                400,
                &rpc_error(&Value::Null, -32700, &format!("parse error: {e}")),
            )
        }
    };
    if req.is_array() {
        return Response::json(
            400,
            &rpc_error(&Value::Null, -32600, "batches are not supported"),
        );
    }
    let id = req.get("id").cloned().unwrap_or(Value::Null);
    let Some(method) = req.get("method").and_then(Value::as_str) else {
        // a response or garbage: nothing to answer
        return Response::json(400, &rpc_error(&id, -32600, "missing method"));
    };
    if req.get("id").is_none() {
        // a notification (e.g. notifications/initialized)
        return Response::new(202, "application/json", Vec::new());
    }
    let params = req.get("params").cloned().unwrap_or(json!({}));
    let result = match method {
        "initialize" => {
            // answer with the client's version when we speak it, else ours
            let v = params
                .get("protocolVersion")
                .and_then(Value::as_str)
                .filter(|v| SUPPORTED.contains(v))
                .unwrap_or(PROTOCOL)
                .to_string();
            app.note_agent("initialize", "agent connected".into());
            Ok(json!({
                "protocolVersion": v,
                "capabilities": {"tools": {"listChanged": false}},
                "serverInfo": {"name": "music-gen", "version": env!("CARGO_PKG_VERSION")},
                "instructions": "You write music in a Tidal Cycles-style pattern language. Call get_song and language_reference first, then set_section_code to change what plays. The person sees every change live in the console.",
            }))
        }
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({"tools": tools()})),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or(json!({}));
            match call(app, name, &args) {
                Ok(v) => Ok(
                    json!({"content": [{"type": "text", "text": text_of(&v)}], "structuredContent": v, "isError": false}),
                ),
                Err(ToolErr::Unknown) => Err((-32602, format!("unknown tool '{name}'"))),
                Err(ToolErr::Failed(m)) => {
                    Ok(json!({"content": [{"type": "text", "text": m}], "isError": true}))
                }
            }
        }
        _ => Err((-32601, format!("unknown method '{method}'"))),
    };
    match result {
        Ok(r) => Response::json(200, &json!({"jsonrpc": "2.0", "id": id, "result": r})),
        Err((c, m)) => Response::json(200, &rpc_error(&id, c, &m)),
    }
}

fn text_of(v: &Value) -> String {
    serde_json::to_string_pretty(v).unwrap_or_default()
}

enum ToolErr {
    Unknown,
    Failed(String),
}
impl From<String> for ToolErr {
    fn from(s: String) -> Self {
        ToolErr::Failed(s)
    }
}

fn arg_str<'a>(a: &'a Value, k: &str) -> Result<&'a str, ToolErr> {
    a.get(k)
        .and_then(Value::as_str)
        .ok_or_else(|| ToolErr::Failed(format!("missing text argument '{k}'")))
}
fn arg_u32(a: &Value, k: &str) -> Result<u32, ToolErr> {
    a.get(k)
        .and_then(Value::as_u64)
        .and_then(|n| u32::try_from(n).ok())
        .ok_or_else(|| ToolErr::Failed(format!("missing whole-number argument '{k}'")))
}

fn short(s: &str) -> String {
    let one: String = s.chars().filter(|c| !c.is_control()).take(40).collect();
    if s.chars().count() > 40 {
        format!("{one}…")
    } else {
        one
    }
}

fn call(app: &App, name: &str, a: &Value) -> Result<Value, ToolErr> {
    let out = match name {
        "get_song" => {
            app.note_agent(name, "read the song".into());
            serde_json::to_value(app.song.lock().unwrap_or_else(|e| e.into_inner()).clone())
                .unwrap_or(Value::Null)
        }
        "language_reference" => {
            app.note_agent(name, "read the language reference".into());
            reference()
        }
        "list_library" => {
            app.note_agent(name, "looked at the library".into());
            let lib = app.lib();
            json!({
                "midi": lib.midi.iter().map(|m| json!({"id": m.id, "bars": m.bars, "tracks": m.tracks, "use": format!("phrase \"{}:1-2\"", m.id)})).collect::<Vec<_>>(),
                "recordings": lib.vocals.iter().map(|r| json!({"id": r.id, "transcribed": r.transcribed, "words": r.words.len(), "duration": r.duration})).collect::<Vec<_>>(),
                "samples": lib.samples.iter().map(|s| json!({"name": s.name, "count": s.files.len()})).collect::<Vec<_>>(),
            })
        }
        "search_words" => {
            let q = arg_str(a, "query")?;
            app.note_agent(name, format!("search_words(\"{}\")", short(q)));
            let lib = app.lib();
            let hits: Vec<Value> = lib
                .vocals
                .iter()
                .filter_map(|r| {
                    find_words(&r.words, q).map(|(from, to)| {
                        let clean: String = q.chars().filter(|c| !matches!(c, '\'' | '"')).collect();
                        json!({"recording": r.id, "from": from, "to": to, "use": format!("vox \"{}:'{}'\"", r.id, clean.trim())})
                    })
                })
                .collect();
            json!({"matches": hits})
        }
        "set_section_code" => {
            let sec = arg_str(a, "section")?.to_string();
            let code = arg_str(a, "code")?.to_string();
            let song = app.update(|s| {
                let i = s.section(&sec).ok_or(format!("no section '{sec}'"))?;
                s.sections[i].code = code;
                Ok(())
            })?;
            let i = song.section(&sec).unwrap_or(0);
            let rep = app.eval_report(&song, i);
            app.note_agent(name, format!("set_section_code({sec})"));
            json!({"section": sec, "parts": rep["parts"].as_array().map(|p| p.iter().map(|x| json!({"id": x["id"], "error": x["error"]})).collect::<Vec<_>>()), "errors": rep["errors"], "warnings": rep["warnings"]})
        }
        "add_section" => {
            let n = arg_str(a, "name")?;
            let bars = arg_u32(a, "bars")?;
            let code = a.get("code").and_then(Value::as_str).unwrap_or("");
            let after = a.get("after").and_then(Value::as_str);
            app.add_section(n, bars, code, after)?;
            app.note_agent(name, format!("add_section({}, {bars} bars)", short(n)));
            json!({"ok": true})
        }
        "remove_section" => {
            let n = arg_str(a, "name")?.to_string();
            app.update(|s| {
                let i = s.section(&n).ok_or(format!("no section '{n}'"))?;
                s.sections.remove(i);
                Ok(())
            })?;
            app.note_agent(name, format!("remove_section({})", short(&n)));
            json!({"ok": true})
        }
        "set_section_bars" => {
            let n = arg_str(a, "name")?.to_string();
            let bars = arg_u32(a, "bars")?;
            app.update(|s| {
                let i = s.section(&n).ok_or(format!("no section '{n}'"))?;
                s.sections[i].bars = bars;
                Ok(())
            })?;
            app.note_agent(name, format!("set_section_bars({}, {bars})", short(&n)));
            json!({"ok": true})
        }
        "set_tempo" => {
            let bpm = a
                .get("bpm")
                .and_then(Value::as_f64)
                .ok_or_else(|| ToolErr::Failed("missing number 'bpm'".into()))?;
            app.update(|s| {
                s.bpm = bpm;
                Ok(())
            })?;
            app.note_agent(name, format!("set_tempo({bpm})"));
            json!({"ok": true})
        }
        "set_key" => {
            let k = arg_str(a, "key")?.to_string();
            check_name(&k, "key")?;
            app.update(|s| {
                s.key = k.clone();
                Ok(())
            })?;
            app.note_agent(name, format!("set_key({})", short(&k)));
            json!({"ok": true})
        }
        _ => return Err(ToolErr::Unknown),
    };
    Ok(out)
}
