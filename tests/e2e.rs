//! End-to-end tests: drive the real console in headless Chromium.
//!
//! They need Chromium (or Chrome). Set CHROME to its path, or have `chromium`
//! on PATH. Without one they fail under CI=true and are skipped (with a
//! notice) elsewhere.

mod common;
use common::*;
use headless_chrome::browser::tab::ModifierKey;
use headless_chrome::{Browser, LaunchOptions, Tab};
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn chrome() -> Option<std::path::PathBuf> {
    if let Ok(p) = std::env::var("CHROME") {
        return Some(p.into());
    }
    for name in [
        "chromium",
        "chromium-browser",
        "google-chrome",
        "google-chrome-stable",
    ] {
        for dir in std::env::var("PATH").unwrap_or_default().split(':') {
            let p = std::path::Path::new(dir).join(name);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

thread_local! {
    static SIZE: std::cell::Cell<(u32, u32)> = const { std::cell::Cell::new((1440, 900)) };
}

fn browser(w: u32, h: u32) -> Option<Browser> {
    SIZE.with(|s| s.set((w, h)));
    let Some(path) = chrome() else {
        if std::env::var("CI").is_ok_and(|v| v == "true" || v == "1") {
            panic!("no Chromium found: end-to-end tests need it (set CHROME)");
        }
        eprintln!("skipped: no Chromium found for the end-to-end tests (set CHROME)");
        return None;
    };
    let args: Vec<&std::ffi::OsStr> = [
        "--autoplay-policy=no-user-gesture-required",
        "--disable-gpu",
        "--no-first-run",
        "--mute-audio",
    ]
    .iter()
    .map(std::ffi::OsStr::new)
    .collect();
    let b = Browser::new(LaunchOptions {
        headless: true,
        sandbox: false,
        path: Some(path),
        window_size: Some((w, h)),
        args,
        idle_browser_timeout: Duration::from_secs(120),
        ..Default::default()
    })
    .expect("launch Chromium");
    Some(b)
}

fn open(b: &Browser, s: &Server, hash: &str) -> Arc<Tab> {
    let tab = b.new_tab().unwrap();
    // Size the window so the page itself gets exactly SIZE: the window's own
    // frame takes some of it, and that differs between Chromium versions.
    let (w, h) = SIZE.with(|s| s.get());
    let frame = js(&tab, "[outerWidth - innerWidth, outerHeight - innerHeight]");
    let (dx, dy) = (
        frame[0].as_f64().unwrap_or(0.0),
        frame[1].as_f64().unwrap_or(0.0),
    );
    tab.set_bounds(headless_chrome::types::Bounds::Normal {
        left: Some(0),
        top: Some(0),
        width: Some(w as f64 + dx),
        height: Some(h as f64 + dy),
    })
    .unwrap();
    tab.navigate_to(&format!("http://{}/{hash}", s.addr))
        .unwrap();
    tab.wait_until_navigated().unwrap();
    wait(&tab, "window.__ready === true", "the page to boot");
    assert_eq!(
        js(&tab, "[innerWidth, innerHeight]"),
        json!([w, h]),
        "page size"
    );
    tab
}

fn js(tab: &Tab, expr: &str) -> Value {
    let r = tab
        .evaluate(
            &format!("JSON.stringify((() => {{ return {expr}; }})())"),
            false,
        )
        .unwrap();
    serde_json::from_str(r.value.as_ref().and_then(Value::as_str).unwrap_or("null"))
        .unwrap_or(Value::Null)
}

fn wait(tab: &Tab, cond: &str, what: &str) {
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs(20) {
        if js(tab, cond) == json!(true) {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    panic!(
        "timed out waiting for {what} ({cond}); errors: {}; editor: {}",
        js(tab, "window.__errors"),
        js(tab, "document.getElementById('code').value")
    );
}

fn no_errors(tab: &Tab) {
    assert_eq!(js(tab, "window.__errors"), json!([]));
}

fn set_code(tab: &Tab, code: &str) {
    let c = serde_json::to_string(code).unwrap();
    js(tab, &format!("(() => {{ const t = document.getElementById('code'); t.focus(); t.select(); document.execCommand('insertText', false, {c}); return true; }})()"));
}

fn ctrl_enter(tab: &Tab) {
    tab.find_element("#code").unwrap().focus().unwrap();
    tab.press_key_with_modifiers("Enter", Some(&[ModifierKey::Ctrl]))
        .unwrap();
}

fn server_code(s: &Server, section: &str) -> String {
    let (_, st) = json(s.addr, "GET", "/api/state", None);
    st["song"]["sections"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["name"] == section)
        .unwrap()["code"]
        .as_str()
        .unwrap()
        .to_string()
}

#[test]
fn boots_with_sections_lights_and_an_inspector() {
    let Some(b) = browser(1440, 900) else { return };
    let s = start();
    let tab = open(&b, &s, "");
    assert_eq!(
        js(&tab, "document.querySelectorAll('#files button').length"),
        json!(5)
    );
    assert_eq!(
        js(&tab, "document.querySelectorAll('.blk[data-sec]').length"),
        json!(5)
    );
    assert_eq!(
        js(
            &tab,
            "document.querySelector('#files [aria-selected=true]').textContent"
        ),
        json!("intro.tidal")
    );
    wait(
        &tab,
        "document.querySelectorAll('#lights .row').length === 2",
        "two rows of lights",
    );
    assert!(
        js(&tab, "document.querySelectorAll('#lights i.on').length")
            .as_u64()
            .unwrap()
            >= 4
    );
    assert!(js(&tab, "document.getElementById('insp').textContent")
        .as_str()
        .unwrap()
        .contains("Line 2"));
    assert_eq!(
        js(&tab, "document.getElementById('songname').textContent"),
        json!("first_light")
    );
    // a deep link opens a section at a line
    let tab2 = open(&b, &s, "#drop:5");
    assert_eq!(
        js(
            &tab2,
            "document.querySelector('#files [aria-selected=true]').textContent"
        ),
        json!("drop.tidal")
    );
    wait(
        &tab2,
        "document.getElementById('insp').textContent.includes('Line 5')",
        "the inspector on line 5",
    );
    no_errors(&tab);
    no_errors(&tab2);
}

#[test]
fn edit_then_ctrl_enter_saves_and_lights_up_and_errors_show() {
    let Some(b) = browser(1440, 900) else { return };
    let s = start();
    let tab = open(&b, &s, "");
    set_code(
        &tab,
        "d1 $ s \"bd*2\"\nd2 $ s \"hh*4\" # gain 0.8\nd3 $ s \"sn\"\n",
    );
    wait(
        &tab,
        "document.querySelector('#files [aria-selected=true]').classList.contains('dirty')",
        "the tab to show unsaved",
    );
    ctrl_enter(&tab);
    wait(
        &tab,
        "document.getElementById('out').textContent.includes('ok intro: d1 d2 d3')",
        "the ok line",
    );
    assert_eq!(
        server_code(&s, "intro"),
        "d1 $ s \"bd*2\"\nd2 $ s \"hh*4\" # gain 0.8\nd3 $ s \"sn\"\n"
    );
    assert_eq!(
        js(&tab, "document.querySelectorAll('#lights .row').length"),
        json!(3)
    );
    assert_eq!(
        js(
            &tab,
            "document.querySelector('#files [aria-selected=true]').classList.contains('dirty')"
        ),
        json!(false)
    );
    // the song strip shows the new parts
    assert_eq!(js(&tab, "[...document.querySelectorAll('.blk[data-sec=\"0\"] .on span')].map(e => e.textContent).join(' ')"), json!("d1 d2 d3"));
    // an error: reported with its line, marked in the gutter, the rest still plays
    set_code(&tab, "d1 $ s \"bd*2\"\nd2 $ s \"hh*\"\n");
    ctrl_enter(&tab);
    wait(
        &tab,
        "document.getElementById('out').textContent.includes('line 2:')",
        "the error line",
    );
    assert_eq!(
        js(&tab, "document.querySelectorAll('#gutter .err').length"),
        json!(1)
    );
    assert_eq!(
        js(&tab, "document.querySelector('#gutter .err').textContent"),
        json!("2")
    );
    // hostile text doesn't break the page or get interpreted as HTML
    set_code(
        &tab,
        "d1 $ s \"<img src=x onerror=alert(1)>\"\n-- \u{202e}\u{0}\u{1b}[31m 😀 مرحبا\n",
    );
    ctrl_enter(&tab);
    wait(
        &tab,
        "document.getElementById('out').textContent.includes('line 1:')",
        "the error",
    );
    assert_eq!(
        js(
            &tab,
            "document.querySelectorAll('#hl img, #out img').length"
        ),
        json!(0)
    );
    no_errors(&tab);
}

#[test]
fn knobs_write_back_into_the_line_by_keyboard() {
    let Some(b) = browser(1440, 900) else { return };
    let s = start();
    let tab = open(&b, &s, "#drop:2");
    wait(
        &tab,
        "!!document.querySelector('.knob[data-param=verb]')",
        "the knobs",
    );
    let verb = tab.find_element(".knob[data-param=verb]").unwrap();
    verb.focus().unwrap();
    tab.press_key("ArrowUp").unwrap();
    tab.press_key("ArrowUp").unwrap();
    wait(&tab, "document.getElementById('code').value.split('\\n')[1] === 'd1 $ s \"bd*4\" # gain 1.1 # verb 0.1'", "verb to be written into line 2");
    // the change is evaluated and saved without Ctrl+Enter
    let t0 = Instant::now();
    while !server_code(&s, "drop").contains("# verb 0.1") {
        assert!(
            t0.elapsed() < Duration::from_secs(10),
            "not saved: {}",
            server_code(&s, "drop")
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    // End jumps to the maximum, Home back to 0 removes it
    let verb = tab.find_element(".knob[data-param=verb]").unwrap();
    verb.focus().unwrap();
    tab.press_key("End").unwrap();
    wait(
        &tab,
        "document.getElementById('code').value.includes('# verb 1')",
        "verb 1",
    );
    let verb = tab.find_element(".knob[data-param=verb]").unwrap();
    verb.focus().unwrap();
    tab.press_key("Home").unwrap();
    wait(
        &tab,
        "!document.getElementById('code').value.split('\\n')[1].includes('verb')",
        "verb removed",
    );
    assert_eq!(
        js(
            &tab,
            "document.querySelector('.knob[data-param=verb]').getAttribute('aria-valuenow')"
        ),
        json!("0")
    );
    no_errors(&tab);
}

#[test]
fn library_words_become_a_vocal_part_with_auto_tune() {
    let Some(b) = browser(1440, 900) else { return };
    let s = start();
    let tab = open(&b, &s, "#drop:2");
    // search narrows and highlights
    tab.find_element("#search").unwrap().click().unwrap();
    tab.type_str("ready").unwrap();
    wait(
        &tab,
        "document.querySelector('#items .item b')?.textContent === 'ready'",
        "the highlighted match",
    );
    tab.find_element("#items .item").unwrap().click().unwrap();
    wait(
        &tab,
        "document.querySelectorAll('#items .more .word').length === 9",
        "the words",
    );
    js(&tab, "[...document.querySelectorAll('#items .more .word')].find(w => w.textContent === 'ready').click()");
    js(&tab, "(() => { const w = [...document.querySelectorAll('#items .more .word')].find(w => w.textContent === 'sing'); w.dispatchEvent(new MouseEvent('click', {bubbles: true, shiftKey: true})); return true; })()");
    wait(
        &tab,
        "document.querySelectorAll('#items .more .word[aria-pressed=true]').length === 3",
        "three picked words",
    );
    js(&tab, "[...document.querySelectorAll('#items .more button')].find(b => b.textContent === 'insert as a part').click()");
    wait(&tab, "document.getElementById('code').value.includes(`d5 $ vox \"demo_voice:'ready to sing'\" # tune \"a minor\"`) || document.getElementById('code').value.includes(`vox \"demo_voice:'ready to sing'\"`)", "the vox line");
    ctrl_enter(&tab);
    wait(
        &tab,
        "document.getElementById('out').textContent.includes('ok drop')",
        "ok",
    );
    assert!(
        server_code(&s, "drop").contains("vox \"demo_voice:'ready to sing'\" # tune \"a minor\"")
    );
    // the inspector shows the words, picked
    wait(
        &tab,
        "document.querySelectorAll('#insp .word.pick').length === 3",
        "picked words in the inspector",
    );
    assert_eq!(
        js(
            &tab,
            "document.querySelector('#insp [aria-pressed=true]').textContent"
        ),
        json!("A Minor")
    );
    // "Used in this song" lists it
    assert!(js(&tab, "document.getElementById('used').textContent")
        .as_str()
        .unwrap()
        .contains("demo_voice:'ready to sing'"));
    // MIDI tab: a phrase
    tab.find_element("#tab-midi").unwrap().click().unwrap();
    js(&tab, "(() => { const s = document.getElementById('search'); s.value = ''; s.dispatchEvent(new Event('input')); return true; })()");
    wait(
        &tab,
        "document.querySelectorAll('#items .item').length === 1",
        "the MIDI file",
    );
    tab.find_element("#items .item").unwrap().click().unwrap();
    js(&tab, "[...document.querySelectorAll('#items .more button')].find(b => b.textContent === 'insert as a part').click()");
    wait(&tab, "document.getElementById('code').value.includes('phrase \"demo_arps:1-2:1\" # s \"supersaw\"')", "the phrase line");
    // keyboard: arrows move between library tabs
    tab.find_element("#tab-midi").unwrap().focus().unwrap();
    tab.press_key("ArrowRight").unwrap();
    wait(&tab, "document.activeElement.id === 'tab-samples' && document.getElementById('tab-samples').getAttribute('aria-selected') === 'true'", "samples tab");
    no_errors(&tab);
}

#[test]
fn sections_are_added_resized_and_removed_from_the_strip() {
    let Some(b) = browser(1440, 900) else { return };
    let s = start();
    let tab = open(&b, &s, "");
    tab.find_element(".blk.add").unwrap().click().unwrap();
    wait(&tab, "document.getElementById('dlg').open", "the dialog");
    // a taken name is refused in the dialog
    tab.find_element("#dlgname").unwrap().click().unwrap();
    tab.type_str("DROP").unwrap();
    tab.find_element("#dlgok").unwrap().click().unwrap();
    wait(
        &tab,
        "document.getElementById('dlgerr').textContent === 'that name is taken'",
        "the refusal",
    );
    js(&tab, "(() => { const n = document.getElementById('dlgname'); n.value = 'chorus 😀'; return true; })()");
    tab.find_element("#dlgok").unwrap().click().unwrap();
    wait(
        &tab,
        "document.querySelector('#files [aria-selected=true]').textContent === 'chorus 😀.tidal'",
        "the new section open",
    );
    let (_, st) = json(s.addr, "GET", "/api/state", None);
    assert_eq!(st["song"]["sections"][1]["name"], "chorus 😀");
    assert_eq!(st["song"]["sections"][1]["bars"], 8);
    // longer, shorter
    js(&tab, "document.querySelector('.blk[aria-current=true] [aria-label^=\"Make\"][aria-label$=\"longer\"]').click()");
    wait(
        &tab,
        "document.querySelector('.blk[aria-current=true] .bars').textContent === '9 bars'",
        "9 bars",
    );
    // remove (confirm says yes)
    js(&tab, "(() => { window.confirm = () => true; document.querySelector('.blk[aria-current=true] [aria-label^=\"Remove\"]').click(); return true; })()");
    wait(
        &tab,
        "document.querySelectorAll('.blk[data-sec]').length === 5",
        "5 sections again",
    );
    // the tempo LCD edits the tempo
    tab.find_element("#bpm").unwrap().click().unwrap();
    js(&tab, "(() => { const i = document.querySelector('input.lcd'); i.value = '140'; i.dispatchEvent(new KeyboardEvent('keydown', {key: 'Enter'})); return true; })()");
    wait(
        &tab,
        "document.getElementById('songbpm').textContent === '140'",
        "140 bpm",
    );
    let (_, st) = json(s.addr, "GET", "/api/state", None);
    assert_eq!(st["song"]["bpm"], 140.0);
    no_errors(&tab);
}

#[test]
fn play_runs_the_clock_and_stop_stops_it() {
    let Some(b) = browser(1440, 900) else { return };
    let s = start();
    let tab = open(&b, &s, "#drop:2");
    tab.find_element("#play").unwrap().click().unwrap();
    wait(
        &tab,
        "document.getElementById('play').getAttribute('aria-pressed') === 'true'",
        "playing",
    );
    assert_eq!(
        js(&tab, "document.getElementById('play').textContent"),
        json!("PAUSE")
    );
    wait(
        &tab,
        "!document.getElementById('cycle').textContent.startsWith('CYCLE 000.0')",
        "the cycle counter to move",
    );
    assert!(js(&tab, "document.getElementById('cycle').textContent")
        .as_str()
        .unwrap()
        .ends_with("· DROP"));
    wait(
        &tab,
        "document.querySelectorAll('#lights i.now').length > 0",
        "the step playhead",
    );
    wait(
        &tab,
        "document.getElementById('ph').style.display === 'block'",
        "the strip playhead",
    );
    tab.find_element("#stop").unwrap().click().unwrap();
    wait(
        &tab,
        "document.getElementById('play').textContent === 'PLAY'",
        "stopped",
    );
    assert_eq!(
        js(&tab, "document.querySelectorAll('#lights i.now').length"),
        json!(0)
    );
    // LOOP off plays the song on from this section
    tab.find_element("#loop").unwrap().click().unwrap();
    assert_eq!(
        js(
            &tab,
            "document.getElementById('loop').getAttribute('aria-pressed')"
        ),
        json!("false")
    );
    tab.find_element("#play").unwrap().click().unwrap();
    wait(&tab, "document.getElementById('cycle').textContent.includes('DROP') && !document.getElementById('cycle').textContent.startsWith('CYCLE 000.0')", "song playback from the drop");
    // Ctrl+. hushes
    tab.find_element("#code").unwrap().focus().unwrap();
    tab.press_key_with_modifiers(".", Some(&[ModifierKey::Ctrl]))
        .unwrap();
    wait(
        &tab,
        "document.getElementById('play').textContent === 'PLAY'",
        "hushed",
    );
    no_errors(&tab);
}

#[test]
fn an_agent_change_over_mcp_shows_up_live() {
    let Some(b) = browser(1440, 900) else { return };
    let s = start();
    let tab = open(&b, &s, "#outro");
    assert_eq!(
        js(&tab, "document.getElementById('agent').textContent"),
        json!("agent · not connected")
    );
    mcp(s.addr, 1, "initialize", json!({}));
    tool(
        s.addr,
        "set_section_code",
        json!({"section": "outro", "code": "-- from the agent\nd1 $ s \"bd*2\"\nd9 $ s \"cp\""}),
    );
    wait(
        &tab,
        "document.getElementById('code').value.startsWith('-- from the agent')",
        "the agent's code in the editor",
    );
    wait(
        &tab,
        "document.getElementById('agent').textContent === 'agent · MCP connected'",
        "the agent pill",
    );
    wait(
        &tab,
        "document.getElementById('out').textContent.includes('agent: set_section_code(outro)')",
        "the agent log line",
    );
    wait(
        &tab,
        "document.querySelectorAll('#lights .row').length === 2",
        "lights for the agent's parts",
    );
    // regression: opening a section right after the agent changed it must not
    // write the page's stale copy back over the agent's code
    tool(
        s.addr,
        "set_section_code",
        json!({"section": "break", "code": "-- agent break\nd1 $ s \"cp*2\""}),
    );
    js(
        &tab,
        "document.querySelector('.blk[data-sec=\"3\"]').click()",
    );
    wait(
        &tab,
        "document.getElementById('code').value.startsWith('-- agent break')",
        "the agent's break code in the editor",
    );
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(server_code(&s, "break"), "-- agent break\nd1 $ s \"cp*2\"");
    no_errors(&tab);
}

/// Checks every control on the page: it has an accessible name, can be
/// reached by keyboard, has room to hit, sits on screen, and the main
/// regions don't overlap; at the smallest, usual and a large screen size.
#[test]
fn every_control_is_labelled_reachable_and_unclipped_at_each_size() {
    for (w, h) in [(1024, 640), (1440, 900), (2560, 1440)] {
        let Some(b) = browser(w, h) else { return };
        let s = start();
        let tab = open(&b, &s, "#drop:7");
        wait(&tab, "!!document.querySelector('.knob')", "knobs");
        let bad = js(
            &tab,
            r#"(() => {
            const out = [];
            const name = (e) => (e.getAttribute('aria-label') || e.textContent || e.getAttribute('title') || e.getAttribute('placeholder') || (e.labels && e.labels[0] && e.labels[0].textContent) || '').trim();
            const vw = innerWidth, vh = innerHeight;
            for (const e of document.querySelectorAll('button, a[href], input, select, textarea, [role=slider], [role=tab]')) {
              if (e.closest('dialog:not([open])')) continue;
              const r = e.getBoundingClientRect();
              if (r.width === 0 && r.height === 0) continue;
              const id = e.outerHTML.slice(0, 80);
              if (!name(e)) out.push('no name: ' + id);
              if (e.tabIndex < 0) out.push('not focusable: ' + id);
              const inline = e.classList.contains('word');
              if (!inline && (r.width < 24 || r.height < 24)) out.push(`too small ${r.width.toFixed(0)}x${r.height.toFixed(0)}: ` + id);
              const scroller = e.closest('.items, .files, .insp, .more .words, .arrrow');
              if (!scroller && (r.left < 0 || r.top < 0 || r.right > vw + 0.5 || r.bottom > vh + 0.5)) out.push('off screen: ' + id);
            }
            const regions = ['.top', '.lib', '.ed', '.insp', '.arr'].map((q) => [q, document.querySelector(q).getBoundingClientRect()]);
            for (let i = 0; i < regions.length; i++) for (let j = i + 1; j < regions.length; j++) {
              const [a, ra] = regions[i], [b, rb] = regions[j];
              if (ra.left < rb.right - 0.5 && rb.left < ra.right - 0.5 && ra.top < rb.bottom - 0.5 && rb.top < ra.bottom - 0.5) out.push(`overlap ${a} ${b}`);
            }
            const tb = [...document.querySelectorAll('.transport > *')].map((e) => e.getBoundingClientRect());
            for (let i = 0; i < tb.length; i++) for (let j = i + 1; j < tb.length; j++)
              if (tb[i].left < tb[j].right - 0.5 && tb[j].left < tb[i].right - 0.5) out.push('transport overlap ' + i + ' ' + j);
            if (document.documentElement.scrollWidth > vw + 1) out.push('page scrolls sideways');
            return out;
          })()"#,
        );
        assert_eq!(bad, json!([]), "at {w}x{h}");
        no_errors(&tab);
    }
}

#[test]
fn a_very_long_section_name_and_many_sections_still_fit() {
    let Some(b) = browser(1024, 640) else { return };
    let mut song = musicgen::song::Song::demo();
    for i in 0..20 {
        song.sections.push(musicgen::song::Section {
            name: format!("{}{i}", "W".repeat(21)),
            bars: 1,
            code: String::new(),
        });
    }
    let s = start_with(song);
    let tab = open(&b, &s, "");
    // the strip scrolls on its own; the page never scrolls sideways
    assert_eq!(js(&tab, "(() => { const r = document.getElementById('arr'); return r.scrollWidth > r.clientWidth; })()"), json!(true));
    js(&tab, "(() => { const b = [...document.querySelectorAll('.blk[data-sec]')].pop(); b.scrollIntoView(); b.click(); return true; })()");
    wait(&tab, "document.querySelector('#files [aria-selected=true]').textContent === 'WWWWWWWWWWWWWWWWWWWWW19.tidal'", "the last section open");
    assert_eq!(js(&tab, "(() => { const b = document.querySelector('.blk[aria-current=true]').getBoundingClientRect(); const a = document.querySelector('.arr').getBoundingClientRect(); return b.right <= a.right + 1 && b.left >= a.left - 1; })()"), json!(true));
    assert_eq!(
        js(
            &tab,
            "document.documentElement.scrollWidth <= innerWidth + 1"
        ),
        json!(true)
    );
    no_errors(&tab);
}

/// Not a check: captures the PR's screenshots into $SHOTS_DIR.
/// `SHOTS_DIR=/work/shots SHOTS_SONG=song.json cargo test --test e2e capture_shots -- --ignored`
#[test]
#[ignore]
fn capture_shots() {
    use headless_chrome::protocol::cdp::Page::CaptureScreenshotFormatOption as Fmt;
    let dir = std::path::PathBuf::from(std::env::var("SHOTS_DIR").expect("set SHOTS_DIR"));
    let song: musicgen::song::Song = match std::env::var("SHOTS_SONG") {
        Ok(p) => serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap(),
        Err(_) => musicgen::song::Song::demo(),
    };
    let shot = |tab: &Tab, name: &str| {
        std::thread::sleep(Duration::from_millis(400));
        let (w, h) = SIZE.with(|s| s.get());
        let clip = headless_chrome::protocol::cdp::Page::Viewport {
            x: 0.0,
            y: 0.0,
            width: w as f64,
            height: h as f64,
            scale: 1.0,
        };
        let png = tab
            .capture_screenshot(Fmt::Png, None, Some(clip), true)
            .unwrap();
        std::fs::write(dir.join(name), png).unwrap();
    };
    for (w, h, suffix) in [(1440, 900, ""), (1024, 640, "-1024")] {
        let b = browser(w, h).expect("Chromium");
        SIZE.with(|s| s.set((w, h)));
        let s = start_with(song.clone());
        let tab = open(&b, &s, "#drop:7");
        wait(
            &tab,
            "document.querySelectorAll('#insp .word.pick').length > 0",
            "the inspector",
        );
        shot(&tab, &format!("after{suffix}.png"));
        if !suffix.is_empty() {
            continue;
        }
        tab.find_element("#play").unwrap().click().unwrap();
        wait(
            &tab,
            "document.querySelectorAll('#lights i.now').length > 0",
            "playing",
        );
        std::thread::sleep(Duration::from_millis(1500));
        shot(&tab, "playing.png");
        tab.find_element("#stop").unwrap().click().unwrap();
        let k = tab.find_element(".knob[data-param=verb]").unwrap();
        k.focus().unwrap();
        for _ in 0..4 {
            tab.press_key("ArrowUp").unwrap();
        }
        shot(&tab, "knob.png");
        tab.find_element("#search").unwrap().click().unwrap();
        tab.type_str("ready").unwrap();
        tab.find_element("#items .item").unwrap().click().unwrap();
        js(&tab, "[...document.querySelectorAll('#items .more .word')].find(w => w.textContent === 'ready').click()");
        js(&tab, "(() => { const w = [...document.querySelectorAll('#items .more .word')].find(w => w.textContent === 'sing'); w.dispatchEvent(new MouseEvent('click', {bubbles: true, shiftKey: true})); return true; })()");
        shot(&tab, "library-words.png");
        js(&tab, "[...document.querySelectorAll('#items .more button')].find(b => b.textContent === 'insert as a part').click()");
        set_code(
            &tab,
            &format!(
                "{}d8 $ s \"hh*\"\n",
                js(&tab, "document.getElementById('code').value")
                    .as_str()
                    .unwrap()
            ),
        );
        ctrl_enter(&tab);
        wait(
            &tab,
            "document.querySelectorAll('#gutter .err').length > 0",
            "the error",
        );
        shot(&tab, "error.png");
        mcp(s.addr, 1, "initialize", json!({}));
        tool(
            s.addr,
            "set_section_code",
            json!({"section": "outro", "code": "-- OUTRO, rewritten by the agent\nd1 $ s \"bd*4\" # gain 0.9\nd2 $ every 2 (fast 2) $ s \"hh*4\" # gain 0.6\nd5 $ phrase \"demo_arps:1-2\" # s \"pluck\" # delay 0.4"}),
        );
        js(
            &tab,
            "document.querySelector('.blk[data-sec=\"4\"]').click()",
        );
        wait(&tab, "document.getElementById('code').value.includes('rewritten by the agent') && document.getElementById('agent').textContent.includes('MCP connected')", "the agent's change");
        shot(&tab, "agent.png");
        tab.find_element(".blk.add").unwrap().click().unwrap();
        tab.find_element("#dlgname").unwrap().click().unwrap();
        tab.type_str("chorus").unwrap();
        shot(&tab, "add-section.png");
        // the built-in pack in the library
        let tab = open(&b, &s, "#break:3");
        tab.find_element("#tab-samples").unwrap().click().unwrap();
        js(&tab, "[...document.querySelectorAll('#items .item')].find(i => i.textContent.startsWith('piano')).click()");
        wait(
            &tab,
            "!!document.querySelector('#items .more')",
            "the piano opened",
        );
        shot(&tab, "pack-instruments.png");
        tab.find_element("#tab-vocals").unwrap().click().unwrap();
        tab.find_element("#search").unwrap().click().unwrap();
        tab.type_str("apollo").unwrap();
        js(&tab, "document.querySelectorAll('#items .item')[1].click()");
        wait(
            &tab,
            "!!document.querySelector('#items .more input')",
            "the seconds inputs",
        );
        shot(&tab, "pack-speeches.png");
        // a long speech slice goes in as `slow N $ vox …`
        js(&tab, "(() => { const [a, b] = document.querySelectorAll('#items .more input'); a.value = '0'; b.value = '4.5'; return true; })()");
        js(&tab, "[...document.querySelectorAll('#items .more button')].find(b => b.textContent === 'insert as a part').click()");
        wait(
            &tab,
            "document.getElementById('code').value.includes('slow 3 $ vox')",
            "the slowed slice",
        );
        ctrl_enter(&tab);
        wait(
            &tab,
            "document.getElementById('out').textContent.includes('ok break')",
            "ok",
        );
        shot(&tab, "slow-slice.png");
        // MIDI in composer/piece folders, found by folder
        let p = s.dir.join("library/midi/AbtF/swallows/swallows.mid");
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, musicgen::demo::demo_arps_midi()).unwrap();
        json(s.addr, "POST", "/api/library/reload", None);
        let tab = open(&b, &s, "#drop:2");
        tab.find_element("#tab-midi").unwrap().click().unwrap();
        tab.find_element("#search").unwrap().click().unwrap();
        tab.type_str("abtf").unwrap();
        wait(
            &tab,
            "document.querySelectorAll('#items .item').length === 1",
            "the folder match",
        );
        tab.find_element("#items .item").unwrap().click().unwrap();
        shot(&tab, "midi-folder.png");
        // the editor's scrollbar sits under the last line, clear of an error
        set_code(&tab, &format!("d1 $ s \"bd*4\"\nd2 $ note \"a2 c3 e3\" # s \"bass_808\" # lpf 900 # verb 0.2 # delay 0.1 # gain 0.9 # shape 0.3 # pan 0.4\nd3 $ s \"hh*{}\"\n", ""));
        ctrl_enter(&tab);
        wait(
            &tab,
            "document.querySelectorAll('#gutter .err').length > 0",
            "the error",
        );
        shot(&tab, "editor-scrollbar.png");
        // the example song: vocals in the drop, built-in MIDI in the break
        let s2 = start();
        let tab = open(&b, &s2, "#drop:8");
        wait(
            &tab,
            "document.getElementById('insp').textContent.includes('picked by seconds')",
            "the Apollo part",
        );
        shot(&tab, "example-drop.png");
        let tab = open(&b, &s2, "#break:3");
        wait(
            &tab,
            "document.getElementById('insp').textContent.includes('Line 3')",
            "the MIDI part",
        );
        shot(&tab, "example-break.png");
    }
}

#[test]
fn the_built_in_pack_gives_instruments_one_shots_and_speeches() {
    let Some(b) = browser(1440, 900) else { return };
    let s = start();
    let tab = open(&b, &s, "#drop:2");
    // instruments and one-shot sets in the Samples tab
    tab.find_element("#tab-samples").unwrap().click().unwrap();
    let (_, lib) = json(s.addr, "GET", "/api/library", None);
    let n = lib["instruments"].as_array().unwrap().len() + lib["samples"].as_array().unwrap().len();
    assert_eq!(lib["instruments"].as_array().unwrap().len(), 11);
    assert!(lib["samples"]
        .as_array()
        .unwrap()
        .iter()
        .any(|x| x["name"] == "riser"));
    wait(
        &tab,
        &format!("document.getElementById('libcount').textContent === '{n} sounds'"),
        "every instrument and sample set",
    );
    js(&tab, "[...document.querySelectorAll('#items .item')].find(i => i.textContent.startsWith('piano')).click()");
    wait(
        &tab,
        "document.querySelector('#items .more .note').textContent.includes('A0 to C8')",
        "the piano's range",
    );
    js(&tab, "[...document.querySelectorAll('#items .more button')].find(b => b.textContent === 'insert as a part').click()");
    wait(
        &tab,
        "document.getElementById('code').value.includes('note \"c4 e4 g4 c5\" # s \"piano\"')",
        "the piano line",
    );
    ctrl_enter(&tab);
    wait(
        &tab,
        "document.getElementById('out').textContent.includes('ok drop')",
        "ok",
    );
    assert!(!js(&tab, "document.getElementById('out').textContent")
        .as_str()
        .unwrap()
        .contains("no sound called"));
    // a speech with no transcript, picked by seconds
    tab.find_element("#tab-vocals").unwrap().click().unwrap();
    tab.find_element("#search").unwrap().click().unwrap();
    tab.type_str("infamy").unwrap();
    wait(
        &tab,
        "document.querySelectorAll('#items .item').length === 1",
        "the FDR speech",
    );
    assert!(js(
        &tab,
        "document.querySelector('#items .item .t').textContent"
    )
    .as_str()
    .unwrap()
    .contains("Day of Infamy"));
    tab.find_element("#items .item").unwrap().click().unwrap();
    js(&tab, "(() => { const [a, b] = document.querySelectorAll('#items .more input'); a.value = '20'; b.value = '22.5'; return true; })()");
    js(&tab, "[...document.querySelectorAll('#items .more button')].find(b => b.textContent === 'insert as a part').click()");
    // 2.5 s is longer than a bar at 132 bpm, so it plays once over 2 bars
    wait(&tab, "document.getElementById('code').value.includes('slow 2 $ vox \"fdr_day_of_infamy_speech_1941:20-22.5\"')", "the vox line");
    ctrl_enter(&tab);
    wait(
        &tab,
        "document.getElementById('insp').textContent.includes('picked by seconds')",
        "the inspector on the speech part",
    );
    assert!(server_code(&s, "drop").contains("fdr_day_of_infamy_speech_1941:20-22.5"));
    // a range past the end is refused in place
    js(&tab, "(() => { const [a, b] = document.querySelectorAll('#items .more input'); a.value = '5'; b.value = '4'; return true; })()");
    js(&tab, "[...document.querySelectorAll('#items .more button')].find(b => b.textContent === 'listen').click()");
    wait(
        &tab,
        "document.getElementById('out').textContent.includes('seconds must run forward')",
        "the refusal",
    );
    no_errors(&tab);
}

#[test]
fn long_slices_play_once_with_slow_and_short_ones_stay_plain() {
    let Some(b) = browser(1440, 900) else { return };
    let s = start();
    let tab = open(&b, &s, "#drop:2");
    // the rule, at its edges (one bar is 240/132 s at 132 bpm)
    let got = js(
        &tab,
        r#"(() => { const bar = 240 / 132; return [0.5, bar, bar + 0.01, 2 * bar + 0.01, 64 * bar, 1000, 0, -3, NaN, Infinity].map((s) => once("x", s)); })()"#,
    );
    let want = json!([
        {"expr": "x", "cycles": 1},
        {"expr": "x", "cycles": 1},
        {"expr": "slow 2 $ x", "cycles": 2},
        {"expr": "slow 3 $ x", "cycles": 3},
        {"expr": "slow 64 $ x", "cycles": 64},
        {"expr": "slow 64 $ x", "cycles": 64},
        {"expr": "x", "cycles": 1},
        {"expr": "x", "cycles": 1},
        {"expr": "x", "cycles": 1},
        {"expr": "slow 64 $ x", "cycles": 64}
    ]);
    assert_eq!(got, want);
    // the words path: the whole demo phrase (about 4.7 s) spans 3 bars
    tab.find_element("#search").unwrap().click().unwrap();
    tab.type_str("demo voice").unwrap();
    wait(
        &tab,
        "document.querySelectorAll('#items .item').length === 1",
        "the demo voice",
    );
    tab.find_element("#items .item").unwrap().click().unwrap();
    js(&tab, "[...document.querySelectorAll('#items .more .word')].find(w => w.textContent === 'this').click()");
    js(&tab, "(() => { const w = [...document.querySelectorAll('#items .more .word')].find(w => w.textContent === 'along'); w.dispatchEvent(new MouseEvent('click', {bubbles: true, shiftKey: true})); return true; })()");
    js(&tab, "[...document.querySelectorAll('#items .more button')].find(b => b.textContent === 'insert as a part').click()");
    wait(&tab, "document.getElementById('code').value.includes(`slow 3 $ vox \"demo_voice:'this is a demo voice ready to sing along'\" # tune \"a minor\"`)", "a slowed word phrase");
    // a short phrase stays plain
    js(&tab, "[...document.querySelectorAll('#items .more .word')].find(w => w.textContent === 'ready').click()");
    js(&tab, "[...document.querySelectorAll('#items .more button')].find(b => b.textContent === 'insert as a part').click()");
    wait(
        &tab,
        "/\\$ vox \"demo_voice:'ready'\" # tune/.test(document.getElementById('code').value)",
        "a plain one-word line",
    );
    ctrl_enter(&tab);
    wait(
        &tab,
        "document.getElementById('out').textContent.includes('ok drop')",
        "ok",
    );
    no_errors(&tab);
}

#[test]
fn midi_in_folders_shows_its_folder_and_is_found_by_it() {
    let Some(b) = browser(1440, 900) else { return };
    let s = start();
    let m = musicgen::demo::demo_arps_midi();
    let p = s.dir.join("library/midi/AbtF/swallows/swallows.mid");
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(&p, &m).unwrap();
    json(s.addr, "POST", "/api/library/reload", None);
    let tab = open(&b, &s, "");
    tab.find_element("#tab-midi").unwrap().click().unwrap();
    tab.find_element("#search").unwrap().click().unwrap();
    tab.type_str("abtf").unwrap();
    wait(
        &tab,
        "document.querySelectorAll('#items .item').length === 1",
        "one match by folder",
    );
    assert_eq!(
        js(
            &tab,
            "document.querySelector('#items .item .t').textContent"
        ),
        json!("swallows")
    );
    let meta = js(
        &tab,
        "document.querySelector('#items .item .t + .m').textContent",
    );
    assert!(
        meta.as_str().unwrap().starts_with("AbtF/swallows · 4 bars"),
        "{meta}"
    );
    no_errors(&tab);
}
