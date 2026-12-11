//! Integration tests: the JSON API and the MCP endpoint over a real socket.

mod common;
use common::*;
use serde_json::json;

fn is_wav(b: &[u8]) -> bool {
    b.len() >= 44 && &b[0..4] == b"RIFF" && &b[8..12] == b"WAVE"
}

#[test]
fn the_page_and_its_assets_are_served() {
    let s = start();
    for (p, ct) in [
        ("/", "text/html"),
        ("/app.js", "text/javascript"),
        ("/app.css", "text/css"),
    ] {
        let (st, h, b) = req(s.addr, "GET", p, None, &[]);
        assert_eq!(st, 200, "{p}");
        assert!(h.contains(ct), "{p}: {h}");
        assert!(!b.is_empty());
    }
    assert_eq!(req(s.addr, "GET", "/nope", None, &[]).0, 404);
    assert_eq!(req(s.addr, "DELETE", "/", None, &[]).0, 404);
}

#[test]
fn eval_saves_code_reports_parts_errors_and_warnings() {
    let s = start();
    let code = "d1 $ s \"bd*4\"\nd2 $ s \"kazoo\"\nd3 $ s \"bd\" # nope 1\n";
    let (st, r) = json(
        s.addr,
        "POST",
        "/api/eval",
        Some(&json!({"section": "drop", "code": code})),
    );
    assert_eq!(st, 200, "{r}");
    assert_eq!(r["parts"].as_array().unwrap().len(), 3);
    assert_eq!(r["parts"][0]["kind"], "drums");
    assert_eq!(
        r["parts"][0]["steps"][0]
            .as_array()
            .unwrap()
            .iter()
            .filter(|x| x == &&json!(1))
            .count(),
        4
    );
    assert_eq!(r["errors"][0]["line"], 3);
    assert!(r["warnings"][0].as_str().unwrap().contains("kazoo"));
    // it was saved, in memory and on disk
    let (_, st) = json(s.addr, "GET", "/api/state", None);
    assert_eq!(st["song"]["sections"][2]["code"], code);
    let disk: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(s.dir.join("song.json")).unwrap()).unwrap();
    assert_eq!(disk["sections"][2]["code"], code);
}

#[test]
fn eval_rejects_bad_requests() {
    let s = start();
    for body in ["{", "[]", r#"{"section":"drop"}"#, r#"{"code":"x"}"#] {
        let (st, _, _) = req(s.addr, "POST", "/api/eval", Some(body), &[]);
        assert_eq!(st, 400, "{body}");
    }
    let (st, r) = json(
        s.addr,
        "POST",
        "/api/eval",
        Some(&json!({"section": "nope", "code": ""})),
    );
    assert_eq!(st, 422);
    assert!(r["error"].as_str().unwrap().contains("nope"));
    let big = "x".repeat(70_000);
    let (st, _) = json(
        s.addr,
        "POST",
        "/api/eval",
        Some(&json!({"section": "drop", "code": big})),
    );
    assert_eq!(st, 422);
}

#[test]
fn vocal_parts_report_the_words_they_use() {
    let s = start();
    let (_, r) = json(
        s.addr,
        "POST",
        "/api/eval",
        Some(
            &json!({"section": "drop", "code": "d6 $ vox \"demo_voice:'ready to sing'\" # tune \"a minor\""}),
        ),
    );
    let p = &r["parts"][0];
    assert_eq!(p["kind"], "vox", "{r}");
    assert_eq!(p["vox"][0]["rec"], "demo_voice");
    assert!(p["vox"][0]["to"].as_f64().unwrap() > p["vox"][0]["from"].as_f64().unwrap());
}

#[test]
fn put_song_validates() {
    let s = start();
    let (_, st) = json(s.addr, "GET", "/api/state", None);
    let mut song = st["song"].clone();
    song["bpm"] = json!(500);
    assert_eq!(json(s.addr, "PUT", "/api/song", Some(&song)).0, 422);
    song["bpm"] = json!(140);
    song["sections"]
        .as_array_mut()
        .unwrap()
        .push(json!({"name": "chorus ✨", "bars": 8, "code": ""}));
    let (st, r) = json(s.addr, "PUT", "/api/song", Some(&song));
    assert_eq!(st, 200);
    assert_eq!(r["song"]["sections"][5]["name"], "chorus ✨");
    assert!(r["version"].as_u64().unwrap() > 1);
    assert_eq!(
        json(s.addr, "PUT", "/api/song", Some(&json!({"bpm": 1}))).0,
        400
    );
}

#[test]
fn other_sites_cannot_drive_it_from_a_browser() {
    let s = start();
    let body = r#"{"section":"drop","code":""}"#;
    let (st, _, _) = req(
        s.addr,
        "POST",
        "/api/eval",
        Some(body),
        &[("Origin", "https://evil.example")],
    );
    assert_eq!(st, 403);
    let (st, _, _) = req(
        s.addr,
        "POST",
        "/mcp",
        Some(r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#),
        &[("Origin", "http://localhost:1")],
    );
    assert_eq!(st, 403);
    let own = format!("http://{}", s.addr);
    let (st, _, _) = req(s.addr, "POST", "/api/eval", Some(body), &[("Origin", &own)]);
    assert_eq!(st, 200);
    // reads are fine
    let (st, _, _) = req(
        s.addr,
        "GET",
        "/api/state",
        None,
        &[("Origin", "https://evil.example")],
    );
    assert_eq!(st, 200);
}

#[test]
fn audio_endpoints_return_wavs() {
    let s = start();
    let (st, h, b) = req(s.addr, "GET", "/api/audio/section/0", None, &[]);
    assert_eq!(st, 200);
    assert!(h.contains("audio/wav"));
    assert!(is_wav(&b));
    // 8 bars at 132 bpm, 16-bit stereo
    let secs = (b.len() - 44) as f64 / 4.0 / 44100.0;
    assert!((secs - 8.0 * 240.0 / 132.0).abs() < 0.01, "{secs}");
    assert_eq!(
        req(s.addr, "GET", "/api/audio/section/99", None, &[]).0,
        404
    );
    assert_eq!(req(s.addr, "GET", "/api/audio/section/x", None, &[]).0, 404);
    let (st, _, b) = req(
        s.addr,
        "GET",
        "/api/audio/preview?cycles=1&code=s%20%22bd*4%22",
        None,
        &[],
    );
    assert_eq!(st, 200);
    assert!(is_wav(&b));
    let (st, _, b) = req(
        s.addr,
        "GET",
        "/api/audio/preview?code=s%20%22bd",
        None,
        &[],
    );
    assert_eq!(st, 422);
    assert!(String::from_utf8_lossy(&b).contains("not closed"));
    let (st, h, b) = req(s.addr, "GET", "/api/audio/song", None, &[]);
    assert_eq!(st, 200);
    assert!(h.contains("attachment; filename=\"first_light.wav\""));
    assert!(is_wav(&b));
}

#[test]
fn library_lists_and_reloads() {
    let s = start();
    let (_, l) = json(s.addr, "GET", "/api/library", None);
    assert_eq!(l["midi"][0]["id"], "demo_arps");
    assert_eq!(l["vocals"][0]["words"].as_array().unwrap().len(), 9);
    assert_eq!(l["samples"][0]["name"], "thump");
    std::fs::write(s.dir.join("library/midi/broken.mid"), b"junk").unwrap();
    let (_, l) = json(s.addr, "POST", "/api/library/reload", None);
    assert_eq!(l["problems"].as_array().unwrap().len(), 1);
}

#[test]
fn mcp_handshake_and_tool_list() {
    let s = start();
    let r = mcp(
        s.addr,
        1,
        "initialize",
        json!({"protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": {"name": "t", "version": "1"}}),
    );
    assert_eq!(r["result"]["protocolVersion"], "2025-03-26");
    assert_eq!(r["result"]["serverInfo"]["name"], "music-gen");
    let (st, _, b) = req(
        s.addr,
        "POST",
        "/mcp",
        Some(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#),
        &[],
    );
    assert_eq!(st, 202);
    assert!(b.is_empty());
    let tools = mcp(s.addr, 2, "tools/list", json!({}));
    let names: Vec<_> = tools["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_string())
        .collect();
    for n in [
        "get_song",
        "language_reference",
        "list_library",
        "search_words",
        "set_section_code",
        "add_section",
        "remove_section",
        "set_section_bars",
        "set_tempo",
        "set_key",
    ] {
        assert!(names.contains(&n.to_string()), "{n}");
    }
    for t in tools["result"]["tools"].as_array().unwrap() {
        assert_eq!(t["inputSchema"]["type"], "object");
        assert!(!t["description"].as_str().unwrap().is_empty());
    }
    let (_, st) = json(s.addr, "GET", "/api/state", None);
    assert_eq!(st["agent"]["connected"], true);
}

#[test]
fn mcp_tools_change_the_song() {
    let s = start();
    let r = tool(s.addr, "search_words", json!({"query": "Ready to SING"}));
    assert_eq!(
        r["structuredContent"]["matches"][0]["use"],
        "vox \"demo_voice:'Ready to SING'\""
    );
    let r = tool(
        s.addr,
        "add_section",
        json!({"name": "chorus", "bars": 8, "after": "drop", "code": "d1 $ s \"bd*4\""}),
    );
    assert_eq!(r["isError"], false, "{r}");
    let r = tool(
        s.addr,
        "set_section_code",
        json!({"section": "chorus", "code": "d1 $ s \"bd*4\"\nd2 $ vox \"demo_voice:'ready to sing'\"\nd3 $ s \"bd(\""}),
    );
    assert_eq!(r["isError"], false);
    assert_eq!(
        r["structuredContent"]["errors"].as_array().unwrap().len(),
        1
    );
    assert_eq!(
        tool(
            s.addr,
            "set_section_bars",
            json!({"name": "chorus", "bars": 4})
        )["isError"],
        false
    );
    assert_eq!(
        tool(s.addr, "set_tempo", json!({"bpm": 128}))["isError"],
        false
    );
    assert_eq!(
        tool(s.addr, "set_key", json!({"key": "c minor"}))["isError"],
        false
    );
    let song = tool(s.addr, "get_song", json!({}))["structuredContent"].clone();
    assert_eq!(song["bpm"], 128.0);
    assert_eq!(song["key"], "c minor");
    assert_eq!(song["sections"][3]["name"], "chorus");
    assert_eq!(song["sections"][3]["bars"], 4);
    assert_eq!(
        tool(s.addr, "remove_section", json!({"name": "chorus"}))["isError"],
        false
    );
    assert_eq!(
        tool(s.addr, "get_song", json!({}))["structuredContent"]["sections"]
            .as_array()
            .unwrap()
            .len(),
        5
    );
    let lib = tool(s.addr, "list_library", json!({}))["structuredContent"].clone();
    assert_eq!(lib["midi"][0]["use"], "phrase \"demo_arps:1-2\"");
    assert!(
        tool(s.addr, "language_reference", json!({}))["structuredContent"]["functions"]
            .as_array()
            .unwrap()
            .len()
            > 20
    );
    // the console's log shows what the agent did
    let (_, st) = json(s.addr, "GET", "/api/state", None);
    let log: Vec<String> = st["log"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["msg"].as_str().unwrap().to_string())
        .collect();
    assert!(
        log.iter().any(|m| m.contains("set_section_code(chorus)")),
        "{log:?}"
    );
}

#[test]
fn mcp_errors_are_reported_not_fatal() {
    let s = start();
    let cases = [
        ("set_tempo", json!({"bpm": 9999}), "tempo"),
        ("set_tempo", json!({}), "bpm"),
        ("set_key", json!({"key": "h minor"}), "unknown key"),
        (
            "set_section_code",
            json!({"section": "nope", "code": ""}),
            "no section",
        ),
        ("add_section", json!({"name": "drop", "bars": 4}), "already"),
        ("add_section", json!({"name": "", "bars": 4}), "1 to 24"),
        ("add_section", json!({"name": "x", "bars": 0}), "bars"),
        (
            "add_section",
            json!({"name": "x", "bars": -3}),
            "whole-number",
        ),
        (
            "add_section",
            json!({"name": "x", "bars": 4, "after": "nope"}),
            "no section",
        ),
        ("remove_section", json!({"name": "nope"}), "no section"),
        ("search_words", json!({"query": 5}), "query"),
    ];
    for (name, args, frag) in cases {
        let r = tool(s.addr, name, args.clone());
        assert_eq!(r["isError"], true, "{name} {args}: {r}");
        assert!(
            r["content"][0]["text"].as_str().unwrap().contains(frag),
            "{name} {args}: {r}"
        );
    }
    // removing the last section is refused
    for n in ["intro", "build", "drop", "break"] {
        assert_eq!(
            tool(s.addr, "remove_section", json!({"name": n}))["isError"],
            false
        );
    }
    assert_eq!(
        tool(s.addr, "remove_section", json!({"name": "outro"}))["isError"],
        true
    );
    // protocol-level errors
    assert_eq!(
        mcp(s.addr, 3, "tools/call", json!({"name": "rm_rf"}))["error"]["code"],
        -32602
    );
    assert_eq!(mcp(s.addr, 4, "nope", json!({}))["error"]["code"], -32601);
    for body in ["{", "[]", r#"{"jsonrpc":"2.0","id":1}"#] {
        let (st, _, b) = req(s.addr, "POST", "/mcp", Some(body), &[]);
        assert_eq!(st, 400, "{body}");
        assert!(String::from_utf8_lossy(&b).contains("error"));
    }
    assert_eq!(req(s.addr, "GET", "/mcp", None, &[]).0, 405);
}

#[test]
fn report_reads_without_writing() {
    let s = start();
    let (_, before) = json(s.addr, "GET", "/api/state", None);
    let (st, r) = json(s.addr, "GET", "/api/report?section=DROP", None);
    assert_eq!(st, 200);
    assert_eq!(r["section"], "drop");
    assert_eq!(r["parts"].as_array().unwrap().len(), 7);
    let (_, after) = json(s.addr, "GET", "/api/state", None);
    assert_eq!(before["version"], after["version"]);
    assert_eq!(json(s.addr, "GET", "/api/report?section=nope", None).0, 404);
    assert_eq!(json(s.addr, "GET", "/api/report", None).0, 404);
    assert_eq!(
        json(s.addr, "GET", "/api/report?section=%00%ff", None).0,
        404
    );
}

#[test]
fn pack_one_shots_count_as_drums() {
    let s = start();
    let (_, r) = json(
        s.addr,
        "POST",
        "/api/eval",
        Some(
            &json!({"section": "drop", "code": "d1 $ s \"kick*4\"\nd2 $ note \"c4\" # s \"piano\""}),
        ),
    );
    assert_eq!(r["parts"][0]["kind"], "drums", "{r}");
    assert_eq!(r["parts"][1]["kind"], "synth");
    assert_eq!(r["warnings"], json!([]));
}

#[test]
fn dns_rebinding_is_refused_by_host() {
    let s = start();
    let foreign = "evil.example:8091";
    let origin = "http://evil.example:8091";
    // a page whose name now points here: Origin and Host match, but the name is foreign
    let body = r#"{"section":"drop","code":"d1 $ s \"bd\""}"#;
    let (st, _, _) = req(
        s.addr,
        "POST",
        "/api/eval",
        Some(body),
        &[("Host", foreign), ("Origin", origin)],
    );
    assert_eq!(st, 421);
    let (st, _, _) = req(
        s.addr,
        "POST",
        "/mcp",
        Some(r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#),
        &[("Host", foreign), ("Origin", origin)],
    );
    assert_eq!(st, 421);
    let (st, _, _) = req(
        s.addr,
        "PUT",
        "/api/song",
        Some("{}"),
        &[("Host", foreign), ("Origin", origin)],
    );
    assert_eq!(st, 421);
    // reads too: the song and library aren't readable through a foreign name
    for path in ["/api/state", "/api/library", "/", "/api/audio/section/0"] {
        assert_eq!(
            req(s.addr, "GET", path, None, &[("Host", foreign)]).0,
            421,
            "{path}"
        );
    }
    // nothing changed
    let (_, st) = json(s.addr, "GET", "/api/state", None);
    assert_ne!(st["song"]["sections"][2]["code"], "d1 $ s \"bd\"");
    // localhost and IP addresses still work, with their own Origin
    let port = s.addr.port();
    for host in [
        format!("localhost:{port}"),
        format!("127.0.0.1:{port}"),
        format!("[::1]:{port}"),
    ] {
        let o = format!("http://{host}");
        assert_eq!(
            req(
                s.addr,
                "POST",
                "/api/eval",
                Some(body),
                &[("Host", host.as_str()), ("Origin", o.as_str())]
            )
            .0,
            200,
            "{host}"
        );
        assert_eq!(
            req(
                s.addr,
                "GET",
                "/api/state",
                None,
                &[("Host", host.as_str())]
            )
            .0,
            200,
            "{host}"
        );
    }
}

#[test]
fn allowed_host_names_are_answered() {
    let s = start_with_hosts(&["music.lan"]);
    let (st, _, _) = req(
        s.addr,
        "GET",
        "/api/state",
        None,
        &[("Host", "music.lan:8080")],
    );
    assert_eq!(st, 200);
    let (st, _, _) = req(
        s.addr,
        "POST",
        "/api/eval",
        Some(r#"{"section":"drop","code":""}"#),
        &[
            ("Host", "music.lan:8080"),
            ("Origin", "http://music.lan:8080"),
        ],
    );
    assert_eq!(st, 200);
    assert_eq!(
        req(s.addr, "GET", "/api/state", None, &[("Host", "other.lan")]).0,
        421
    );
}

#[test]
fn mcp_answers_a_supported_protocol_version_and_long_songs_are_refused() {
    let s = start();
    let r = mcp(
        s.addr,
        1,
        "initialize",
        json!({"protocolVersion": "1999-01-01"}),
    );
    assert_eq!(r["result"]["protocolVersion"], musicgen::mcp::PROTOCOL);
    let r = mcp(
        s.addr,
        2,
        "initialize",
        json!({"protocolVersion": "2024-11-05"}),
    );
    assert_eq!(r["result"]["protocolVersion"], "2024-11-05");
    // 4 x 256 bars at 40 bpm is about 102 minutes: refused, not rendered
    let (_, st) = json(s.addr, "GET", "/api/state", None);
    let mut song = st["song"].clone();
    song["bpm"] = json!(40);
    song["sections"] = json!((0..4)
        .map(|i| json!({"name": format!("s{i}"), "bars": 256, "code": ""}))
        .collect::<Vec<_>>());
    assert_eq!(json(s.addr, "PUT", "/api/song", Some(&song)).0, 200);
    let (st, _, b) = req(s.addr, "GET", "/api/audio/song", None, &[]);
    assert_eq!(st, 422);
    assert!(String::from_utf8_lossy(&b).contains("limited to 30 minutes"));
}

#[test]
fn the_demo_song_uses_vocals_midi_and_samples_with_no_errors_or_warnings() {
    // the owner asked for an example using the pack's vocals, MIDI and samples
    let s = start();
    let mut kinds = std::collections::BTreeSet::new();
    let song = musicgen::song::Song::demo();
    for sec in &song.sections {
        let (st, r) = json(
            s.addr,
            "GET",
            &format!("/api/report?section={}", sec.name),
            None,
        );
        assert_eq!(st, 200);
        assert_eq!(r["errors"], json!([]), "{}: {r}", sec.name);
        assert_eq!(r["warnings"], json!([]), "{}: {r}", sec.name);
        for p in r["parts"].as_array().unwrap() {
            kinds.insert(p["kind"].as_str().unwrap().to_string());
        }
    }
    let code: String = song.sections.iter().map(|s| s.code.as_str()).collect();
    assert!(code.contains("vox \"nasa_apollo_11"), "a pack speech");
    assert!(code.contains("phrase \"demo_arps"), "built-in MIDI");
    for sound in ["\"riser/4\"", "\"pad\"", "\"piano\""] {
        assert!(code.contains(sound), "pack sample {sound}");
    }
    assert!(kinds.contains("vox"));
    // with no library folder at all, the MIDI still comes built in
    let bare = musicgen::library::Library::load_with_pack(
        std::path::Path::new("/nonexistent"),
        musicgen::pack::default_dir().as_deref(),
    );
    for sec in &song.sections {
        let (_, errs) = musicgen::dsl::eval_program(&sec.code, &bare);
        assert!(errs.is_empty(), "{}: {errs:?}", sec.name);
    }
}
