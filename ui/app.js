// MUSIC·GEN console. Plain JS: the page is a view; the Rust server parses,
// evaluates and renders. Everything here talks to /api.
"use strict";

// Errors land here too, so end-to-end tests can assert there were none.
window.__errors = [];
window.addEventListener("error", (e) => window.__errors.push(String(e.message)));
window.addEventListener("unhandledrejection", (e) => window.__errors.push(String(e.reason)));

const $ = (id) => document.getElementById(id);
const el = (tag, attrs = {}, ...kids) => {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (k === "class") e.className = v;
    else if (k === "text") e.textContent = v;
    else if (k.startsWith("on")) e.addEventListener(k.slice(2), v);
    else if (v !== undefined && v !== null && v !== false) e.setAttribute(k, v === true ? "" : v);
  }
  for (const k of kids) if (k != null) e.append(k);
  return e;
};
const esc = (s) => String(s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
const clamp = (x, a, b) => Math.min(b, Math.max(a, x));

let lastPaint = "";
const S = {
  song: null, version: 0, sec: 0,
  codes: {},            // section name -> code in the editor (maybe unsaved)
  dirty: {},            // section name -> true when edited since the last eval
  report: null,         // last /api/eval answer for the current section
  reports: {},          // section name -> report
  lib: { vocals: [], midi: [], samples: [] },
  tab: "vocals", query: "", open: null, picked: [],
  ref: { functions: [] },
  playing: false, loop: true,
  ctx: null, src: null, gainNode: null, analyser: null, buf: null, startAt: 0, offsetSecs: 0, playKey: "",
  log: [], seenLog: 0,
};

// ------------------------------------------------------------------ api
async function api(method, path, body) {
  const r = await fetch(path, { method, headers: body ? { "Content-Type": "application/json" } : {}, body: body ? JSON.stringify(body) : undefined });
  const t = await r.text();
  let j = null;
  try { j = JSON.parse(t); } catch (_) { /* not json */ }
  if (!r.ok) throw new Error((j && j.error) || t || r.statusText);
  return j;
}

// ------------------------------------------------------------------ output
function say(html, cls = "") {
  const o = $("out");
  o.append(el("div", { class: cls }));
  o.lastChild.innerHTML = "› " + html;
  while (o.childElementCount > 60) o.firstChild.remove();
  o.scrollTop = o.scrollHeight;
}

// ------------------------------------------------------------------ song strip
function cur() { return S.song.sections[S.sec]; }
function cycleSecs() { return 240 / S.song.bpm; }

function partsIn(name) {
  const code = S.codes[name] ?? "";
  const ids = [];
  for (const line of code.split("\n")) {
    const m = /^d(\d+)\s*\$/.exec(line);
    if (m && !ids.includes("d" + m[1])) ids.push("d" + m[1]);
  }
  return ids;
}

function drawSong() {
  const s = S.song;
  $("songname").textContent = s.name;
  $("songbpm").textContent = String(+s.bpm.toFixed(2));
  $("songkey").textContent = s.key.replace(/\b\w/g, (c) => c.toUpperCase());
  $("bpm").textContent = s.bpm.toFixed(1) + " BPM";
  const total = s.sections.reduce((a, x) => a + x.bars, 0);
  $("arrh").textContent = `Song · ${total} bars · click a section to edit its file`;
  const row = $("arr");
  row.replaceChildren();
  s.sections.forEach((sec, i) => {
    const ids = partsIn(sec.name);
    const b = el("button", {
      class: `blk sec-${i % 6}`, style: `flex:${sec.bars}`, "aria-current": i === S.sec ? "true" : "false",
      "aria-label": `${sec.name}, ${sec.bars} bars`, "data-sec": i, onclick: () => selectSection(i),
    },
      el("span", { class: "nm", text: sec.name }),
      el("span", { class: "bars", text: `${sec.bars} bar${sec.bars === 1 ? "" : "s"}` }),
      el("span", { class: "on" }, ...ids.map((d) => el("span", { text: d }))));
    if (i === S.sec) {
      const tools = el("span", { class: "tools" },
        el("button", { title: "One bar shorter", "aria-label": `Make ${sec.name} shorter`, text: "−", onclick: (e) => { e.stopPropagation(); setBars(i, sec.bars - 1); } }),
        el("button", { title: "One bar longer", "aria-label": `Make ${sec.name} longer`, text: "+", onclick: (e) => { e.stopPropagation(); setBars(i, sec.bars + 1); } }),
        el("button", { title: "Remove this section", "aria-label": `Remove ${sec.name}`, text: "×", onclick: (e) => { e.stopPropagation(); removeSection(i); } }));
      b.append(tools);
    }
    row.append(b);
  });
  row.append(el("button", { class: "blk add", "aria-label": "Add a section", title: "Add a section", onclick: addSectionDialog }, el("span", { class: "nm", text: "+" })));
  row.append(el("div", { class: "ph", id: "ph" }));
  drawFiles();
}

function drawFiles() {
  const f = $("files");
  f.replaceChildren(...S.song.sections.map((sec, i) => el("button", {
    role: "tab", "aria-selected": i === S.sec ? "true" : "false", class: S.dirty[sec.name] ? "dirty" : "",
    text: `${sec.name}.tidal`, title: S.dirty[sec.name] ? "Changed: Ctrl+Enter to play it" : "", onclick: () => selectSection(i),
  })));
  const sel = f.querySelector("[aria-selected=true]");
  if (sel && (sel.offsetLeft < f.scrollLeft || sel.offsetLeft + sel.offsetWidth > f.scrollLeft + f.clientWidth)) f.scrollLeft = sel.offsetLeft - 8;
}

async function putSong(mut, what) {
  const next = structuredClone(S.song);
  mut(next);
  try {
    const st = await api("PUT", "/api/song", next);
    applyState(st, true);
    say(what);
    await refreshReport();
  } catch (e) { say(esc(e.message), "bad"); }
}

function setBars(i, bars) {
  if (bars < 1 || bars > 256) return;
  putSong((s) => { s.sections[i].bars = bars; }, `${esc(S.song.sections[i].name)} is now ${bars} bars`);
}

function removeSection(i) {
  if (S.song.sections.length <= 1) { say("a song needs at least one section", "warn"); return; }
  const name = S.song.sections[i].name;
  if (!confirm(`Remove the section "${name}" and its code?`)) return;
  putSong((s) => { s.sections.splice(i, 1); }, `removed ${esc(name)}`).then(() => { if (S.sec >= S.song.sections.length) selectSection(S.song.sections.length - 1); });
}

function addSectionDialog() {
  const d = $("dlg");
  $("dlgname").value = "";
  $("dlgbars").value = "8";
  $("dlgerr").textContent = "";
  d.showModal();
  $("dlgname").focus();
}

$("dlgform").addEventListener("submit", (e) => {
  if (e.submitter && e.submitter.value === "cancel") return;
  const name = $("dlgname").value.trim();
  const bars = parseInt($("dlgbars").value, 10);
  let err = "";
  if (!name || [...name].length > 24) err = "a name of 1 to 24 characters";
  else if (/[\u0000-\u001f\u007f]/.test(name)) err = "no control characters";
  else if (S.song.sections.some((s) => s.name.toLowerCase() === name.toLowerCase())) err = "that name is taken";
  else if (!(bars >= 1 && bars <= 256)) err = "1 to 256 bars";
  if (err) { e.preventDefault(); $("dlgerr").textContent = err; return; }
  const at = S.sec + 1;
  S.codes[name] = `-- ${name.toUpperCase()}\nd1 $ s "bd*4"\n`;
  putSong((s) => { s.sections.splice(at, 0, { name, bars, code: S.codes[name] }); }, `added ${esc(name)}`).then(() => selectSection(at));
});

function selectSection(i) {
  if (i < 0 || i >= S.song.sections.length) return;
  S.sec = i;
  S.report = S.reports[cur().name] || null;
  drawSong();
  loadEditor();
  if (!S.report) refreshReport();
  if (S.playing) startAudio();
}

// ------------------------------------------------------------------ editor
const KEYWORDS = new Set();
function highlightLine(line) {
  let out = "", i = 0;
  while (i < line.length) {
    const rest = line.slice(i);
    let m;
    if (rest.startsWith("--")) { out += `<span class="c">${esc(rest)}</span>`; break; }
    if ((m = /^"[^"]*"?/.exec(rest))) { out += `<span class="s">${esc(m[0])}</span>`; i += m[0].length; continue; }
    if ((m = /^d\d+(?=\s*\$)/.exec(rest)) && (i === 0)) { out += `<span class="k">${m[0]}</span>`; i += m[0].length; continue; }
    if ((m = /^-?\d+(\.\d+)?/.exec(rest)) && !/\w/.test(line[i - 1] || "")) { out += `<span class="n">${m[0]}</span>`; i += m[0].length; continue; }
    if ((m = /^[A-Za-z_][\w']*/.exec(rest))) { out += KEYWORDS.has(m[0]) ? `<span class="f">${m[0]}</span>` : esc(m[0]); i += m[0].length; continue; }
    out += esc(line[i]); i++;
  }
  return out;
}

function lineCount() { return $("code").value.split("\n").length; }
function cursorLine() {
  const t = $("code");
  return t.value.slice(0, t.selectionStart).split("\n").length;
}

function curPart() {
  const ln = cursorLine();
  const parts = (S.report && S.report.parts) || [];
  return parts.find((p) => ln >= p.line && ln <= p.end_line) || null;
}

function drawEditor() {
  const t = $("code");
  const lines = t.value.split("\n");
  const p = curPart();
  const bad = new Set(((S.report && S.report.errors) || []).map((e) => e.line));
  $("hl").innerHTML = lines.map((l, i) => {
    const n = i + 1;
    const c = (p && n >= p.line && n <= p.end_line ? " cur" : "") + (bad.has(n) ? " bad" : "");
    return `<span class="ln${c}">${highlightLine(l) || " "}</span>`;
  }).join("");
  $("gutter").innerHTML = lines.map((_, i) => `<div class="${bad.has(i + 1) ? "err" : ""}">${i + 1}</div>`).join("");
  const lh = 24;
  const h = Math.max(lines.length * lh, 10);
  // room under the last line for the horizontal scrollbar, so it never covers code
  t.style.height = h + 14 + "px";
  $("hl").style.height = h + "px";
  t.parentElement.style.height = h + 14 + "px";
  drawLights();
  drawInspector();
}

function drawLights() {
  const box = $("lights");
  box.replaceChildren();
  const parts = (S.report && S.report.parts) || [];
  for (const p of parts) {
    if (!p.steps || !p.steps.length) continue;
    const row = el("div", { class: `row ${p.kind}`, style: `top:${(p.line - 1) * 24}px`, "data-part": p.id });
    for (let k = 0; k < 16; k++) row.append(el("i"));
    box.append(row);
  }
  box.style.height = lineCount() * 24 + "px";
  lastPaint = "";
  paintLights(-1, -1);
}

function paintLights(cycle, step) {
  const key = cycle + ":" + step + ":" + S.version;
  if (key === lastPaint) return;
  lastPaint = key;
  const parts = (S.report && S.report.parts) || [];
  for (const row of $("lights").children) {
    const p = parts.find((x) => x.id === row.dataset.part);
    if (!p) continue;
    const c = cycle < 0 ? 0 : cycle % p.steps.length;
    const st = p.steps[c];
    [...row.children].forEach((cell, k) => {
      cell.className = (st[k] ? "on" : "") + (k === step ? " now" : "");
    });
  }
}

function loadEditor() {
  const sec = cur();
  const t = $("code");
  t.value = S.codes[sec.name] ?? sec.code;
  // start on the first part, so the inspector has something to show
  const m = /^d\d+\s*\$/m.exec(t.value);
  t.selectionStart = t.selectionEnd = m ? m.index : 0;
  t.scrollLeft = 0;
  drawEditor();
}

$("code").addEventListener("scroll", () => { $("hl").scrollLeft = $("code").scrollLeft; });

$("code").addEventListener("input", () => {
  const name = cur().name;
  S.codes[name] = $("code").value;
  if (!S.dirty[name]) { S.dirty[name] = true; drawFiles(); }
  drawEditor();
});
for (const ev of ["click", "keyup", "select"]) $("code").addEventListener(ev, () => { drawEditor(); });
$("code").addEventListener("keydown", (e) => {
  if ((e.ctrlKey || e.metaKey) && e.key === "Enter") { e.preventDefault(); evalSection(true); }
  else if ((e.ctrlKey || e.metaKey) && e.key === ".") { e.preventDefault(); stopAudio(); say("hush"); }
  else if (e.key === "Tab" && !e.shiftKey) {
    e.preventDefault();
    document.execCommand("insertText", false, "  ");
  }
});

async function evalSection(play) {
  const sec = cur();
  const code = S.codes[sec.name] ?? sec.code;
  try {
    const r = await api("POST", "/api/eval", { section: sec.name, code });
    S.reports[sec.name] = r;
    if (cur().name === sec.name) S.report = r;
    sec.code = code;
    S.dirty[sec.name] = false;
    S.version = r.version;
    const ok = r.parts.filter((p) => !p.error).map((p) => p.id);
    if (play !== false) {
      say(r.errors.length ? `<span class="bad">${r.errors.length} error${r.errors.length > 1 ? "s" : ""}</span> · ${ok.length} parts play` : `<b>ok</b> ${esc(sec.name)}: ${ok.join(" ") || "silence"}`);
    }
    for (const e of r.errors) say(`line ${e.line}:${e.col} ${esc(e.msg)}`, "bad");
    for (const w of r.warnings) say(esc(w), "warn");
    drawSong();
    drawEditor();
    drawUsed();
    if (play === true) { if (!S.playing) await playAudio(); else await startAudio(); }
    else if (S.playing) await startAudio();
  } catch (e) { say(esc(e.message), "bad"); }
}

// What the saved code of the current section does. Reads only: switching
// sections or picking up an agent's change never writes stale code back.
async function refreshReport() {
  const name = cur().name;
  try {
    const r = await api("GET", "/api/report?section=" + encodeURIComponent(name));
    S.reports[name] = r;
    if (cur().name === name) S.report = r;
    drawSong();
    drawEditor();
    drawUsed();
  } catch (e) { say(esc(e.message), "bad"); }
}

// ------------------------------------------------------------------ write-back
// Finds the statement under the cursor and sets `# name value` in it.
function setParam(name, value, remove) {
  const p = curPart();
  if (!p) return;
  const t = $("code");
  const lines = t.value.split("\n");
  const stmt = lines.slice(p.line - 1, p.end_line);
  const re = new RegExp(`#\\s*${name}\\s+(?:"[^"]*"|-?[\\d.]+)`);
  const val = typeof value === "string" ? `"${value}"` : String(+value.toFixed(3));
  let done = false;
  for (let i = 0; i < stmt.length; i++) {
    if (re.test(stmt[i])) {
      stmt[i] = remove ? stmt[i].replace(new RegExp(`\\s*#\\s*${name}\\s+(?:"[^"]*"|-?[\\d.]+)`), "") : stmt[i].replace(re, `# ${name} ${val}`);
      done = true;
      break;
    }
  }
  if (!done && !remove) {
    const last = stmt.length - 1;
    const cm = stmt[last].indexOf("--");
    if (cm >= 0) stmt[last] = stmt[last].slice(0, cm).trimEnd() + ` # ${name} ${val} ` + stmt[last].slice(cm);
    else stmt[last] = stmt[last].trimEnd() + ` # ${name} ${val}`;
  }
  lines.splice(p.line - 1, p.end_line - p.line + 1, ...stmt);
  const pos = t.selectionStart;
  t.value = lines.join("\n");
  t.selectionStart = t.selectionEnd = Math.min(pos, t.value.length);
  S.codes[cur().name] = t.value;
  S.dirty[cur().name] = true;
  drawEditor();
  scheduleEval();
}

let evalTimer = 0;
function scheduleEval() {
  clearTimeout(evalTimer);
  evalTimer = setTimeout(() => evalSection(S.playing ? "quiet" : false), 300);
}

function readParam(name) {
  const p = curPart();
  if (!p) return null;
  const stmt = $("code").value.split("\n").slice(p.line - 1, p.end_line).join("\n");
  const m = new RegExp(`#\\s*${name}\\s+("[^"]*"|-?[\\d.]+)`).exec(stmt);
  if (!m) return null;
  return m[1].startsWith('"') ? m[1].slice(1, -1) : parseFloat(m[1]);
}

// ------------------------------------------------------------------ inspector
const KNOBS = {
  vox: [["verb", 0, 1, 0.05], ["delay", 0, 1, 0.05], ["stutter", 1, 16, 1], ["shape", 0, 1, 0.05], ["gain", 0, 2, 0.05]],
  drums: [["gain", 0, 2, 0.05], ["verb", 0, 1, 0.05], ["delay", 0, 1, 0.05], ["shape", 0, 1, 0.05], ["hpf", 0, 4000, 50]],
  synth: [["lpf", 100, 8000, 100], ["gain", 0, 2, 0.05], ["verb", 0, 1, 0.05], ["delay", 0, 1, 0.05], ["shape", 0, 1, 0.05]],
};
const DEFAULTS = { gain: 1, verb: 0, delay: 0, stutter: 1, shape: 0, lpf: 8000, hpf: 0 };

const knobSync = [];
function knob(name, min, max, step, onChange) {
  const v0 = readParam(name);
  const v = typeof v0 === "number" ? clamp(v0, min, max) : DEFAULTS[name];
  const frac = (x) => (x - min) / (max - min);
  const k = el("div", {
    class: "knob", role: "slider", tabindex: "0", "aria-label": name, "aria-valuemin": min, "aria-valuemax": max,
    "aria-valuenow": v, style: `--v:${(frac(v) * 100).toFixed(1)}%`, "data-param": name,
  });
  const label = el("span", { class: "val", text: fmt(v) });
  let value = v;
  const show = (x) => {
    value = x;
    k.style.setProperty("--v", (frac(x) * 100).toFixed(1) + "%");
    k.setAttribute("aria-valuenow", x);
    label.textContent = fmt(x);
  };
  const set = (x) => {
    x = +clamp(Math.round(x / step) * step, min, max).toFixed(6);
    if (x === value) return;
    show(x);
    onChange(x);
  };
  let dragging = false;
  knobSync.push(() => {
    if (dragging || document.activeElement === k) return;
    const r = readParam(name);
    const x = typeof r === "number" ? clamp(r, min, max) : DEFAULTS[name];
    if (x !== value) show(x);
  });
  k.addEventListener("keydown", (e) => {
    const big = (max - min) / 10;
    const m = { ArrowUp: step, ArrowRight: step, ArrowDown: -step, ArrowLeft: -step, PageUp: big, PageDown: -big }[e.key];
    if (m !== undefined) { e.preventDefault(); set(value + m); }
    else if (e.key === "Home") { e.preventDefault(); set(min); }
    else if (e.key === "End") { e.preventDefault(); set(max); }
  });
  k.addEventListener("wheel", (e) => { e.preventDefault(); set(value - Math.sign(e.deltaY) * step); }, { passive: false });
  k.addEventListener("pointerdown", (e) => {
    k.setPointerCapture(e.pointerId);
    k.focus();
    dragging = true;
    const y0 = e.clientY, v0 = value;
    const mv = (ev) => set(v0 + ((y0 - ev.clientY) / 150) * (max - min));
    const up = () => { dragging = false; k.removeEventListener("pointermove", mv); k.removeEventListener("pointerup", up); k.removeEventListener("pointercancel", up); };
    k.addEventListener("pointercancel", up);
    k.addEventListener("pointermove", mv);
    k.addEventListener("pointerup", up);
  });
  return el("div", { class: "kn" }, k, el("span", { text: name }), label);
}
function fmt(x) { return Math.abs(x) >= 100 ? String(Math.round(x)) : String(+x.toFixed(2)); }

function recById(id) { return S.lib.vocals.find((r) => r.id === id); }

function drawInspector() {
  const box = $("insp");
  const p = curPart();
  // Rebuild only when the part itself changes; knob turns update in place, so
  // a knob keeps keyboard focus and a drag isn't cut short.
  const stmt = p ? $("code").value.split("\n").slice(p.line - 1, p.end_line).join("\n").replace(/\s*#\s*\w+\s+-?[\d.]+/g, "").trim() : "";
  const key = p ? JSON.stringify([p.id, p.line, p.end_line, p.kind, p.vox, p.error, S.sec, stmt]) : "none|" + S.sec;
  if (box.dataset.key === key) { for (const f of knobSync) f(); return; }
  knobSync.length = 0;
  const focused = document.activeElement && box.contains(document.activeElement) ? document.activeElement.dataset.param : null;
  queueMicrotask(() => { if (focused) { const k = box.querySelector(`.knob[data-param="${focused}"]`); if (k) k.focus(); } });
  box.dataset.key = key;
  box.replaceChildren();
  if (!p) {
    box.append(el("div", { class: "h", text: "Inspector" }),
      el("p", { class: "note", text: "Put the cursor on a part (a d1 $ … line) to shape it here. Ctrl+Enter plays the section." }));
    return;
  }
  const kindName = { vox: "vocal", drums: "drums", synth: "synth" }[p.kind] || p.kind;
  box.append(el("div", { class: "h", text: `Line ${p.line} · ${kindName} · ${p.id}` }));
  if (p.error) box.append(el("p", { class: "err", role: "alert", text: p.error.msg }));
  if (p.kind === "vox") {
    const words = el("div", { class: "words" });
    const used = p.vox || [];
    const rec = used.length ? recById(used[0].rec) : null;
    if (rec && rec.words.length) {
      const lo = Math.min(...used.map((u) => u.from)), hi = Math.max(...used.map((u) => u.to));
      let i0 = rec.words.findIndex((w) => w.start >= lo - 1e-6);
      if (i0 < 0) i0 = 0;
      const from = Math.max(0, i0 - 2);
      let to = rec.words.findIndex((w) => w.start > hi + 1e-6);
      if (to < 0) to = rec.words.length;
      to = Math.min(rec.words.length, to + 2, from + 24);
      rec.words.slice(from, to).forEach((w) => {
        const hit = used.findIndex((u) => w.start >= u.from - 1e-6 && w.end <= u.to + 1e-6);
        const c = hit < 0 ? "word" : hit % 2 ? "word pick2" : "word pick";
        const e = el("span", { class: c, text: w.w });
        if (hit >= 0) e.append(el("small", { text: w.start.toFixed(1) + "s" }));
        words.append(e);
      });
    } else if (rec) {
      for (const u of used) words.append(el("span", { class: "word pick", text: `${u.from.toFixed(1)}–${u.to.toFixed(1)} s` }));
      words.append(el("div", { class: "note", text: `${rec.title || rec.id}: no transcript yet, so this part is picked by seconds.` }));
    } else words.append(el("span", { class: "note", text: "no transcript words for this part" }));
    box.append(words);
  }
  const canvas = el("canvas", { class: "wave", width: 600, height: 92, "aria-label": "Waveform of this part" });
  box.append(canvas);
  drawWave(canvas, p);
  if (p.kind === "vox") {
    const tune = readParam("tune");
    const key = S.song.key;
    box.append(el("div", {}, el("div", { class: "h", style: "margin-bottom:8px", text: "Auto-tune" }),
      el("button", { class: "chip", "aria-pressed": tune && tune.toLowerCase() === key.toLowerCase() ? "true" : "false", text: key.replace(/\b\w/g, (c) => c.toUpperCase()), title: "Snap each word to the nearest note of the song's key", onclick: () => setParam("tune", key) }),
      el("button", { class: "chip", "aria-pressed": !tune || tune === "off" ? "true" : "false", text: "off", onclick: () => setParam("tune", "", true) })));
    box.append(el("div", {}, el("div", { class: "h", style: "margin-bottom:8px", text: "Clean-up" }),
      el("button", { class: "chip pk", disabled: true, title: "Not built yet: needs a voice-isolation model", text: "voice isolate" }),
      el("button", { class: "chip pk", disabled: true, title: "Not built yet", text: "de-noise" }),
      el("button", { class: "chip", disabled: true, title: "Not built yet", text: "de-ess" })));
  }
  const ks = el("div", { class: "knobs" });
  for (const [name, min, max, step] of KNOBS[p.kind] || KNOBS.synth) {
    ks.append(knob(name, min, max, step, (x) => setParam(name, x, x === DEFAULTS[name] && name !== "gain")));
  }
  box.append(el("div", {}, el("div", { class: "h", style: "margin-bottom:10px", text: p.kind === "vox" ? "Treatments" : "Shape" }), ks));
  box.append(el("p", { class: "note", text: `Every knob writes back into line ${p.line}.` }));
}

const waveCache = new Map();
async function drawWave(canvas, p) {
  const stmt = $("code").value.split("\n").slice(p.line - 1, p.end_line).join(" ");
  const expr = stmt.replace(/^\s*d\d+\s*\$/, "").replace(/--.*$/, "").trim();
  if (!expr || p.error) return;
  const g = canvas.getContext("2d");
  try {
    let peaks = waveCache.get(expr);
    if (!peaks) {
      const ab = await (await fetch("/api/audio/preview?cycles=1&code=" + encodeURIComponent(expr))).arrayBuffer();
      const ctx = new (window.OfflineAudioContext || window.webkitOfflineAudioContext)(1, 1, 44100);
      const buf = await ctx.decodeAudioData(ab);
      const d = buf.getChannelData(0);
      const n = 150, per = Math.max(1, Math.floor(Math.min(d.length, buf.sampleRate * cycleSecs()) / n));
      peaks = [];
      for (let i = 0; i < n; i++) { let m = 0; for (let j = i * per; j < (i + 1) * per && j < d.length; j++) m = Math.max(m, Math.abs(d[j])); peaks.push(m); }
      waveCache.set(expr, peaks);
      if (waveCache.size > 64) waveCache.delete(waveCache.keys().next().value);
    }
    const w = canvas.width, h = canvas.height, top = Math.max(...peaks, 0.01);
    g.clearRect(0, 0, w, h);
    g.fillStyle = p.kind === "vox" ? "#ff3ea5" : p.kind === "drums" ? "#3ef2ff" : "#ffb86b";
    peaks.forEach((v, i) => { const bh = Math.max(2, (v / top) * h * 0.9); g.fillRect(i * (w / peaks.length), (h - bh) / 2, w / peaks.length - 1, bh); });
  } catch (_) { /* preview not available: leave it blank */ }
}

// ------------------------------------------------------------------ library
function hl(text, q) {
  if (!q) return esc(text);
  const i = text.toLowerCase().indexOf(q.toLowerCase());
  if (i < 0) return esc(text);
  return esc(text.slice(0, i)) + "<b>" + esc(text.slice(i, i + q.length)) + "</b>" + esc(text.slice(i + q.length));
}

function snippet(rec, q) {
  const ws = rec.words;
  if (!ws.length) return "";
  let at = 0;
  if (q) {
    const ql = q.toLowerCase();
    at = ws.findIndex((w) => w.w.toLowerCase().includes(ql));
    if (at < 0) {
      const joined = ws.map((w) => w.w.toLowerCase()).join(" ");
      const k = joined.indexOf(ql);
      at = k < 0 ? 0 : joined.slice(0, k).split(" ").length - 1;
    }
  }
  const from = Math.max(0, at - 4);
  const text = ws.slice(from, from + 12).map((w) => w.w).join(" ");
  return (from > 0 ? "…" : "“") + hl(text, q) + (from + 12 < ws.length ? "…" : "”");
}

function matches(item, q) {
  if (!q) return true;
  q = q.toLowerCase();
  if ([item.id, item.name, item.file, item.title, item.category, item.folder].some((x) => (x || "").toLowerCase().includes(q))) return true;
  if (item.words) {
    const joined = item.words.map((w) => w.w.toLowerCase()).join(" ");
    return joined.includes(q);
  }
  return false;
}

function fmtDur(s) { s = Math.max(0, Math.round(s)); return `${String(Math.floor(s / 60)).padStart(2, "0")}:${String(s % 60).padStart(2, "0")}`; }

function nextPartId() {
  const used = new Set(partsIn(cur().name));
  for (let i = 1; i <= 16; i++) if (!used.has("d" + i)) return "d" + i;
  return "d16";
}

function insertLine(expr) {
  const t = $("code");
  const id = nextPartId();
  const line = `${id} $ ${expr}`;
  t.value = t.value.replace(/\s*$/, "") + "\n" + line + "\n";
  S.codes[cur().name] = t.value;
  S.dirty[cur().name] = true;
  const pos = t.value.length - 1;
  t.focus();
  t.selectionStart = t.selectionEnd = pos;
  drawFiles();
  drawEditor();
  say(`added <b>${esc(id)}</b>: Ctrl+Enter to hear it`);
}

let previewNode = null;
async function listen(expr, cycles = 2) {
  try {
    const ctx = audioCtx();
    const r = await fetch(`/api/audio/preview?cycles=${cycles}&code=${encodeURIComponent(expr)}`);
    if (!r.ok) throw new Error(await r.text());
    const buf = await ctx.decodeAudioData(await r.arrayBuffer());
    if (previewNode) try { previewNode.stop(); } catch (_) { /* already stopped */ }
    previewNode = ctx.createBufferSource();
    previewNode.buffer = buf;
    previewNode.connect(S.gainNode);
    previewNode.start();
  } catch (e) { say(esc(e.message), "bad"); }
}

function drawLibrary() {
  const q = S.query.trim();
  const box = $("items");
  box.replaceChildren();
  const list = S.tab === "samples" ? [...(S.lib.instruments || []).map((i) => ({ ...i, instrument: true })), ...S.lib.samples] : S.lib[S.tab] || [];
  const shown = list.filter((x) => matches(x, q));
  const noun = { vocals: "recording", midi: "MIDI file", samples: "sound" }[S.tab];
  $("libcount").textContent = `${shown.length} ${noun}${shown.length === 1 ? "" : "s"}${q ? " match" : ""}`;
  if (!list.length) {
    const where = { vocals: "library/vocals/ (WAV or FLAC, with a .words.json transcript)", midi: "library/midi/ (.mid files)", samples: "library/samples/<name>/ (WAV files)" }[S.tab];
    box.append(el("p", { class: "empty", text: `Nothing here yet. Put files in ${where}, then reload.` }),
      el("button", { class: "chip cy", text: "reload library", onclick: reloadLibrary }));
    return;
  }
  if (!shown.length) { box.append(el("p", { class: "empty", text: `Nothing matches "${q}".` })); return; }
  for (const it of shown) {
    const id = it.id || it.name;
    const open = S.open === S.tab + ":" + id;
    const item = el("div", { role: "listitem" });
    const head = el("button", { class: "item" + (open ? " sel" : ""), "aria-expanded": open ? "true" : "false", onclick: () => { S.open = open ? null : S.tab + ":" + id; S.picked = []; drawLibrary(); } });
    if (S.tab === "vocals") {
      const pack = it.source === "pack";
      head.append(el("div", { class: "t" }), el("div", { class: "m", text: `${pack ? id : it.file} · ${fmtDur(it.duration)} · ${it.transcribed ? "transcribed" : "by seconds"}` }));
      head.firstChild.innerHTML = hl(pack && it.title ? it.title : id, q);
      head.title = pack ? `${it.title}: built-in pack, public domain` : it.file;
      const bars = el("div", { class: "wbars", "aria-hidden": "true" });
      const n = 70, dur = Math.max(it.duration, 1), dens = new Array(n).fill(0);
      for (const w of it.words) dens[Math.min(n - 1, Math.floor((w.start / dur) * n))]++;
      const top = Math.max(...dens, 1);
      dens.forEach((d) => bars.append(el("i", { style: `height:${3 + (d / top) * 19}px` })));
      if (it.words.length) head.append(bars);
      if (it.words.length) { const s = el("div", { class: "q" }); s.innerHTML = snippet(it, q); head.append(s); }
    } else if (S.tab === "midi") {
      head.append(el("div", { class: "t m" }), el("div", { class: "m", text: `${it.folder ? it.folder + " · " : ""}${it.bars} bars · ${it.tracks.length} track${it.tracks.length === 1 ? "" : "s"}` }));
      head.firstChild.innerHTML = hl(id, q);
    } else {
      head.append(el("div", { class: "t m" }), el("div", { class: "m", text: it.instrument ? `instrument · keys ${noteName(it.key_range[0])}–${noteName(it.key_range[1])}` : `${it.files.length} one-shot${it.files.length === 1 ? "" : "s"} · s "${it.name}:0"` }));
      head.firstChild.innerHTML = hl(it.instrument ? it.name : id, q);
    }
    item.append(head);
    if (open) item.append(details(it));
    box.append(item);
  }
}

function details(it) {
  const m = el("div", { class: "more" });
  if (S.tab === "vocals") {
    if (!it.words.length) {
      // no transcript yet: pick the slice by seconds
      const max = Math.max(0.5, it.duration || 600);
      const from = el("input", { type: "number", min: 0, max, step: "0.1", value: 0, "aria-label": "From second" });
      const to = el("input", { type: "number", min: 0, max, step: "0.1", value: Math.min(3, max), "aria-label": "To second" });
      const ref = () => {
        const a = +(+from.value).toFixed(2), b = +(+to.value).toFixed(2);
        return a >= 0 && b > a && b - a <= 60 && b <= max + 0.01 ? `vox "${it.id}:${a}-${b}"` : null;
      };
      const bad = () => say("seconds must run forward, at most 60 s apart, within the recording", "bad");
      m.append(el("p", { class: "note", text: "No transcript yet, so pick it by seconds." }),
        el("label", {}, "from", from, "to", to, "s"),
        el("div", {},
          el("button", { class: "chip cy", text: "listen", onclick: () => { const r = ref(); if (r) { const o = once(r, +to.value - +from.value); listen(o.expr, o.cycles); } else bad(); } }),
          el("button", { class: "chip", text: "insert as a part", onclick: () => { const r = ref(); if (r) insertLine(once(r, +to.value - +from.value).expr); else bad(); } })));
      if (it.source === "pack") m.append(el("p", { class: "note", text: "Built-in pack, public domain." }));
      return m;
    }
    const ws = el("div", { class: "words", role: "group", "aria-label": "Words: pick one, then shift-click to pick a run" });
    const q = S.query.trim().toLowerCase();
    let start = 0;
    if (q) { const k = it.words.findIndex((w) => w.w.toLowerCase().includes(q)); if (k > 0) start = Math.max(0, k - 10); }
    const end = Math.min(it.words.length, start + 120);
    for (let i = start; i < end; i++) {
      const w = it.words[i];
      const on = S.picked.length === 2 && i >= S.picked[0] && i <= S.picked[1];
      ws.append(el("button", { class: "word", "aria-pressed": on ? "true" : "false", text: w.w, title: `${w.start.toFixed(2)}s`, onclick: (e) => {
        if (e.shiftKey && S.picked.length) S.picked = [Math.min(S.picked[0], i), Math.max(S.picked[1], i)];
        else S.picked = [i, i];
        drawLibrary();
      } }));
    }
    m.append(ws);
    const ref = () => {
      if (S.picked.length !== 2) return null;
      const words = it.words.slice(S.picked[0], S.picked[1] + 1).map((w) => w.w.replace(/[^\p{L}\p{N}' ]/gu, "")).join(" ").replace(/'/g, "");
      return `vox "${it.id}:'${words}'"`;
    };
    const r = ref();
    const secs = S.picked.length === 2 ? it.words[S.picked[1]].end - it.words[S.picked[0]].start : 0;
    m.append(el("div", {},
      el("button", { class: "chip cy", disabled: !r, text: "listen", onclick: () => { if (r) { const o = once(r, secs); listen(o.expr, o.cycles); } } }),
      el("button", { class: "chip", disabled: !r, text: "insert as a part", onclick: () => r && insertLine(once(r, secs).expr + ` # tune "${S.song.key}"`) })));
    if (!r) m.append(el("p", { class: "note", text: "Click a word, shift-click another to pick a phrase." }));
  } else if (S.tab === "midi") {
    const from = el("input", { type: "number", min: 1, max: Math.max(1, it.bars), value: 1, "aria-label": "First bar" });
    const to = el("input", { type: "number", min: 1, max: Math.max(1, it.bars), value: Math.min(2, Math.max(1, it.bars)), "aria-label": "Last bar" });
    const tr = el("select", { "aria-label": "Track" }, ...it.tracks.map((t) => el("option", { value: t.index, text: `${t.index} · ${t.name}` })));
    const voice = el("select", { "aria-label": "Synth" }, ...["supersaw", "saw", "square", "pluck", "sine", "bass"].map((v) => el("option", { value: v, text: v })));
    const ref = () => {
      const a = parseInt(from.value, 10), b = parseInt(to.value, 10);
      if (!(a >= 1 && b >= a && b - a < 64)) return null;
      const t = it.tracks.length > 1 ? `:${tr.value}` : "";
      return `phrase "${it.id}:${a}-${b}${t}" # s "${voice.value}"`;
    };
    m.append(el("label", {}, "bars", from, "to", to), el("label", {}, "track", tr), el("label", {}, "voice", voice),
      el("div", {},
        el("button", { class: "chip cy", text: "listen", onclick: () => { const r = ref(); if (r) listen(r, Math.min(4, parseInt(to.value, 10) - parseInt(from.value, 10) + 1)); else say("bars must run forward, at most 64", "bad"); } }),
        el("button", { class: "chip", text: "insert as a part", onclick: () => { const r = ref(); if (r) insertLine(r); else say("bars must run forward, at most 64", "bad"); } })));
  } else if (it.instrument) {
    // a chord near the middle of its range
    const mid = Math.floor((it.key_range[0] + it.key_range[1]) / 2);
    const root = Math.max(it.key_range[0], mid - (mid % 12));
    const notes = [0, 4, 7, 12].map((k) => noteName(root + k).toLowerCase()).join(" ");
    const expr = `note "${notes}" # s "${it.name}"`;
    m.append(el("p", { class: "note", text: `Plays keys ${noteName(it.key_range[0])} to ${noteName(it.key_range[1])}; other notes move by octaves into range.` }),
      el("div", {},
        el("button", { class: "chip cy", text: "listen", onclick: () => listen(expr, 1) }),
        el("button", { class: "chip", text: "insert as a part", onclick: () => insertLine(expr) })));
  } else {
    m.append(el("div", {},
      el("button", { class: "chip cy", text: "listen", onclick: () => listen(`s "${it.name}"`, 1) }),
      el("button", { class: "chip", text: "insert as a part", onclick: () => insertLine(`s "${it.name}*4"`) })));
  }
  return m;
}

function drawUsed() {
  const box = $("used");
  box.replaceChildren();
  const seen = [];
  S.song.sections.forEach((sec, si) => {
    (S.codes[sec.name] ?? sec.code).split("\n").forEach((line, li) => {
      const re = /(vox|phrase)\s+"([^"]*)"/g;
      let m;
      while ((m = re.exec(line))) {
        for (const part of m[2].split(/\s+(?=(?:[^']*'[^']*')*[^']*$)/)) {
          if (!part || part === "~" || seen.some((s) => s.ref === part)) continue;
          seen.push({ ref: part, kind: m[1], si, li });
        }
      }
    });
  });
  if (!seen.length) { box.append(el("p", { class: "empty", text: "No vocals or MIDI phrases yet." })); return; }
  for (const s of seen.slice(0, 30)) {
    box.append(el("button", { class: "item", role: "listitem", onclick: () => { selectSection(s.si); const t = $("code"); const lines = t.value.split("\n"); t.focus(); t.selectionStart = t.selectionEnd = lines.slice(0, s.li).join("\n").length + (s.li ? 1 : 0); drawEditor(); } },
      el("div", { class: "t m", text: s.ref }), el("div", { class: "m", text: `${s.kind} · ${S.song.sections[s.si].name} line ${s.li + 1}` })));
  }
}

for (const b of document.querySelectorAll(".tabs button")) {
  b.addEventListener("click", () => { S.tab = b.dataset.tab; S.open = null; for (const x of document.querySelectorAll(".tabs button")) x.setAttribute("aria-selected", x === b ? "true" : "false"); drawLibrary(); });
  b.addEventListener("keydown", (e) => {
    const tabs = [...document.querySelectorAll(".tabs button")];
    const i = tabs.indexOf(b);
    const j = e.key === "ArrowRight" ? (i + 1) % tabs.length : e.key === "ArrowLeft" ? (i + tabs.length - 1) % tabs.length : -1;
    if (j >= 0) { e.preventDefault(); tabs[j].focus(); tabs[j].click(); }
  });
}
$("search").addEventListener("input", (e) => { S.query = e.target.value; drawLibrary(); });

async function reloadLibrary() {
  try { S.lib = await api("POST", "/api/library/reload"); drawLibrary(); say(`library: ${S.lib.vocals.length} recordings, ${S.lib.midi.length} MIDI files, ${S.lib.samples.length} sample sets`); for (const p of S.lib.problems) say(esc(p), "warn"); } catch (e) { say(esc(e.message), "bad"); }
}

// ------------------------------------------------------------------ audio
function audioCtx() {
  if (!S.ctx) {
    S.ctx = new (window.AudioContext || window.webkitAudioContext)();
    S.gainNode = S.ctx.createGain();
    S.analyser = S.ctx.createAnalyser();
    S.analyser.fftSize = 64;
    S.gainNode.connect(S.analyser);
    S.analyser.connect(S.ctx.destination);
  }
  if (S.ctx.state === "suspended") S.ctx.resume();
  return S.ctx;
}

// The section loop (LOOP on) or the song from this section (LOOP off).
async function startAudio() {
  const ctx = audioCtx();
  const url = S.loop ? `/api/audio/section/${S.sec}?v=${S.version}` : `/api/audio/song?v=${S.version}`;
  const r = await fetch(url);
  if (!r.ok) { say("couldn't render: " + esc(await r.text()), "bad"); return; }
  const buf = await ctx.decodeAudioData(await r.arrayBuffer());
  const oldPos = position();
  if (S.src) try { S.src.stop(); } catch (_) { /* stopped */ }
  const src = ctx.createBufferSource();
  src.buffer = buf;
  src.loop = S.loop;
  src.connect(S.gainNode);
  let offset = 0;
  if (S.loop) offset = S.playing && S.buf && oldPos >= 0 ? oldPos % buf.duration : 0;
  else offset = S.song.sections.slice(0, S.sec).reduce((a, s) => a + s.bars, 0) * cycleSecs();
  offset = Math.min(offset, Math.max(0, buf.duration - 0.01));
  src.start(0, offset);
  src.onended = () => { if (S.src === src && !S.loop) stopAudio(); };
  S.src = src;
  S.buf = buf;
  S.startAt = ctx.currentTime - offset;
  S.playing = true;
  $("play").textContent = "PAUSE";
  $("play").setAttribute("aria-pressed", "true");
}

async function playAudio() {
  try { await startAudio(); } catch (e) { say(esc(e.message), "bad"); }
}

function stopAudio() {
  if (S.src) try { S.src.stop(); } catch (_) { /* stopped */ }
  S.src = null;
  S.playing = false;
  $("play").textContent = "PLAY";
  $("play").setAttribute("aria-pressed", "false");
  paintLights(-1, -1);
  $("ph").style.display = "none";
}

// seconds into the current buffer, or -1
function position() {
  if (!S.playing || !S.ctx || !S.buf) return -1;
  const t = S.ctx.currentTime - S.startAt;
  return S.loop ? t % S.buf.duration : t;
}

$("play").addEventListener("click", () => { if (S.playing) stopAudio(); else playAudio(); });
$("stop").addEventListener("click", stopAudio);
$("restart").addEventListener("click", () => { if (S.playing) { stopAudio(); playAudio(); } });
$("loop").addEventListener("click", () => {
  S.loop = !S.loop;
  $("loop").setAttribute("aria-pressed", String(S.loop));
  say(S.loop ? "loop: this section" : "loop off: the song plays on from this section");
  if (S.playing) { stopAudio(); playAudio(); }
});

$("bpm").addEventListener("click", () => {
  const b = $("bpm");
  const inp = el("input", { class: "lcd", type: "number", min: 40, max: 300, step: "0.1", value: S.song.bpm, "aria-label": "Tempo in bpm" });
  b.replaceWith(inp);
  inp.focus();
  inp.select();
  let done = false;
  const finish = (commit) => {
    if (done) return;
    done = true;
    inp.replaceWith(b);
    const v = parseFloat(inp.value);
    if (commit && v >= 40 && v <= 300 && v !== S.song.bpm) putSong((s) => { s.bpm = v; }, `tempo ${v} bpm`);
    else if (commit && !(v >= 40 && v <= 300)) say("tempo must be 40 to 300 bpm", "bad");
    b.focus();
  };
  inp.addEventListener("keydown", (e) => { if (e.key === "Enter") finish(true); if (e.key === "Escape") finish(false); });
  inp.addEventListener("blur", () => finish(true));
});

document.addEventListener("keydown", (e) => {
  if ((e.ctrlKey || e.metaKey) && e.key === "." && document.activeElement !== $("code")) { e.preventDefault(); stopAudio(); say("hush"); }
});

const meterBars = [];
for (let i = 0; i < 14; i++) { const s = el("span"); meterBars.push(s); $("meter").append(s); }
function frame() {
  const pos = position();
  const lcd = $("cycle");
  if (pos >= 0) {
    const cs = cycleSecs();
    let secIdx = S.sec, c = pos / cs;
    if (!S.loop) {
      let acc = 0;
      for (let i = 0; i < S.song.sections.length; i++) {
        const b = S.song.sections[i].bars;
        if (c < acc + b || i === S.song.sections.length - 1) { secIdx = i; c -= acc; break; }
        acc += b;
      }
    }
    lcd.textContent = `CYCLE ${c.toFixed(1).padStart(5, "0")} · ${S.song.sections[secIdx].name.toUpperCase()}`;
    if (secIdx === S.sec) paintLights(Math.floor(c), Math.floor((c % 1) * 16));
    else paintLights(-1, -1);
    const blk = document.querySelector(`.blk[data-sec="${secIdx}"]`);
    const ph = $("ph");
    if (blk && ph) {
      const bars = S.song.sections[secIdx].bars;
      const f = clamp(c / bars, 0, 1);
      ph.style.display = "block";
      ph.style.left = blk.offsetLeft + f * blk.offsetWidth + "px";
      ph.style.top = blk.offsetTop + "px";
      ph.style.height = blk.offsetHeight + "px";
    }
    const data = new Uint8Array(S.analyser.frequencyBinCount);
    S.analyser.getByteFrequencyData(data);
    meterBars.forEach((s, i) => { s.style.height = 2 + (data[i + 1] / 255) * 20 + "px"; });
  } else {
    lcd.textContent = `CYCLE 000.0 · ${S.song ? cur().name.toUpperCase() : "—"}`;
    meterBars.forEach((s) => { s.style.height = "2px"; });
  }
  requestAnimationFrame(frame);
}

// ------------------------------------------------------------------ state sync
function applyState(st, ours) {
  const prev = S.song;
  S.song = st.song;
  S.version = st.version;
  if (S.sec >= S.song.sections.length) S.sec = S.song.sections.length - 1;
  for (const sec of S.song.sections) {
    const before = prev && prev.sections.find((x) => x.name === sec.name);
    if (S.codes[sec.name] === undefined || (!S.dirty[sec.name] && (!before || before.code !== sec.code || ours))) {
      if (!S.dirty[sec.name]) S.codes[sec.name] = sec.code;
    } else if (S.dirty[sec.name] && before && before.code !== sec.code && !ours) {
      say(`the agent changed ${esc(sec.name)} while you were editing it: Ctrl+Enter keeps yours`, "warn");
    }
    if (before && before.code !== sec.code) delete S.reports[sec.name];
  }
  const a = st.agent || {};
  const pill = $("agent");
  pill.className = "agent-pill" + (a.connected ? "" : " off");
  pill.replaceChildren("agent", el("span", { class: "long", text: a.connected ? " · MCP connected" : " · not connected" }));
  pill.title = a.connected ? `Last: ${a.last_tool}, ${a.ago}s ago` : "Point an AI agent at http://localhost:" + (location.port || 80) + "/mcp";
  const log = st.log || [];
  for (const entry of log) {
    if (entry.at < S.seenLog || entry.who !== "agent") continue;
    say(`agent: <b>${esc(entry.msg)}</b>`);
  }
  if (log.length) S.seenLog = log[log.length - 1].at + 1;
}

async function poll() {
  try {
    const st = await api("GET", "/api/state");
    if (st.version !== S.version) {
      applyState(st, false);
      drawSong();
      if (!S.dirty[cur().name]) loadEditor();
      drawUsed();
      if (!S.reports[cur().name]) { await refreshReport(); if (S.playing) await startAudio(); }
    } else applyState(st, false);
  } catch (_) { /* server away: try again */ }
  setTimeout(poll, 2000);
}

// ------------------------------------------------------------------ boot
async function boot() {
  const [st, lib, ref] = await Promise.all([api("GET", "/api/state"), api("GET", "/api/library"), api("GET", "/api/reference")]);
  S.lib = lib;
  S.ref = ref;
  for (const f of ref.functions) KEYWORDS.add(f.name);
  applyState(st, true);
  S.seenLog = Math.floor(Date.now() / 1000);
  // #section or #section:line opens that section (at that line)
  const [hs, hline] = decodeURIComponent(location.hash.slice(1)).split(":");
  const hi = hs ? S.song.sections.findIndex((s) => s.name.toLowerCase() === hs.toLowerCase()) : -1;
  if (hi >= 0) S.sec = hi;
  drawSong();
  loadEditor();
  if (hline && +hline >= 1) gotoLine(+hline);
  drawLibrary();
  drawUsed();
  for (const p of lib.problems || []) say(esc(p), "warn");
  await refreshReport();
  say(`ready · ${S.song.sections.length} sections · press PLAY or Ctrl+Enter`);
  requestAnimationFrame(frame);
  setTimeout(poll, 2000);
  window.__ready = true;
}
boot().catch((e) => say(esc(e.message), "bad"));

function gotoLine(n) {
  const t = $("code");
  const lines = t.value.split("\n");
  n = clamp(n, 1, lines.length);
  t.selectionStart = t.selectionEnd = lines.slice(0, n - 1).join("\n").length + (n > 1 ? 1 : 0);
  drawEditor();
}

// MIDI note number to a name: 60 -> C4
function noteName(n) {
  const names = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
  n = Math.round(n);
  return names[((n % 12) + 12) % 12] + (Math.floor(n / 12) - 1);
}

// A one-step pattern plays every bar. For a slice longer than a bar, slow it
// so it plays once across as many bars as it needs, instead of piling up.
function once(expr, secs) {
  const n = Math.ceil((secs - 1e-6) / cycleSecs());
  const cycles = Number.isFinite(n) ? Math.max(1, Math.min(64, n)) : n > 0 ? 64 : 1;
  return { expr: cycles > 1 ? `slow ${cycles} $ ${expr}` : expr, cycles };
}
