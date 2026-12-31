// Green Chains window. Reads the board from the Rust side every few
// seconds and draws each open thread as a strand of beads. Read only.
"use strict";

const REFRESH_MS = 3000;
const $ = (id) => document.getElementById(id);

const state = {
  includeClosed: localStorage.getItem("gc.showClosed") === "1",
  board: null,
  selected: null, // { thread: id, bead: id or null }
  lastOk: null,
};

// --- data -------------------------------------------------------------------

async function fetchBoard() {
  const tauri = window.__TAURI__;
  if (tauri && tauri.core) {
    return tauri.core.invoke("board", { includeClosed: state.includeClosed });
  }
  // Opened as a plain file in a browser: show sample data so the layout
  // can be checked without the app.
  return demoBoard(state.includeClosed);
}

function openUrl(url) {
  const tauri = window.__TAURI__;
  if (tauri && tauri.core) {
    tauri.core.invoke("open_url", { url }).catch(showError);
  } else {
    window.open(url, "_blank", "noopener");
  }
}

async function refresh() {
  try {
    const board = await fetchBoard();
    state.board = board;
    state.lastOk = Date.now();
    $("error").hidden = true;
    render();
  } catch (e) {
    showError(e);
  }
  tick();
}

function showError(e) {
  const box = $("error");
  box.textContent = "Could not read the database: " + (e && e.message ? e.message : String(e));
  box.hidden = false;
}

// --- helpers ----------------------------------------------------------------

function el(tag, cls, text) {
  const n = document.createElement(tag);
  if (cls) n.className = cls;
  if (text !== undefined && text !== null) n.textContent = text;
  return n;
}

function fmtTime(iso) {
  if (!iso) return "";
  const d = new Date(iso);
  return d.toLocaleString(undefined, { month: "short", day: "numeric", hour: "2-digit", minute: "2-digit" });
}

function currentBead(t) {
  return (t.beads || []).find((b) => b.status === "active" || b.status === "waiting") || null;
}

function waitingOn(bead) {
  return (bead.people || []).filter((p) => p.role === "waiting_on").map((p) => p.name);
}

function timeText(b) {
  const work = b.duration, wall = b.duration_wall;
  return work === wall ? work : `${work} work · ${wall} wall`;
}

function isSelected(threadId, beadId) {
  const s = state.selected;
  return s && s.thread === threadId && (s.bead || null) === (beadId || null);
}

function select(threadId, beadId) {
  state.selected = isSelected(threadId, beadId) ? null : { thread: threadId, bead: beadId || null };
  render();
}

// --- drawing ----------------------------------------------------------------

function render() {
  const b = state.board;
  if (!b) return;
  const open = b.threads.filter((t) => t.status === "open");
  const closed = b.threads.filter((t) => t.status !== "open");
  const limit = b.limit || 0;

  // Slot meter in the header.
  const meter = $("meter");
  meter.replaceChildren();
  const slots = Math.max(limit, open.length);
  for (let i = 0; i < slots; i++) {
    const s = el("span", "slot");
    if (i < open.length) s.classList.add("used");
    if (limit && open.length >= limit && i < open.length) s.classList.add("full");
    meter.append(s);
  }
  meter.append(el("span", "label", limit ? `${open.length} of ${limit} open` : `${open.length} open`));

  // Open strands plus dimmed free slots.
  const strands = $("strands");
  strands.style.setProperty("--cols", String(Math.max(slots, 1)));
  strands.replaceChildren();
  open.forEach((t, i) => strands.append(drawStrand(t, limit && i >= limit)));
  for (let i = open.length; i < limit; i++) strands.append(drawEmpty());
  if (!limit && !open.length) strands.append(el("div", "empty-state", "No open threads."));

  // Closed threads.
  const closedBox = $("closed");
  closedBox.hidden = !b.include_closed;
  const cs = $("closed-strands");
  cs.replaceChildren();
  if (b.include_closed) {
    if (closed.length) closed.forEach((t) => cs.append(drawStrand(t, false)));
    else cs.append(el("div", "empty-state", "Nothing closed yet."));
  }

  $("basis").textContent = "Times: " + b.time_basis;
  $("dbpath").textContent = b.db_path ? "Database: " + b.db_path : "Sample data (not running in the app)";
  renderDetail();
}

function drawStrand(t, overLimit) {
  const s = el("div", "strand");
  if (overLimit) s.classList.add("over");
  s.append(el("div", "clasp"), el("div", "cord-top"));

  const card = el("button", "card");
  if (isSelected(t.id, null)) card.classList.add("selected");
  card.append(el("div", "title", t.title));
  const meta = el("div", "meta");
  if (t.thread_type) meta.append(el("span", "badge " + t.thread_type, t.thread_type));
  if (t.status !== "open") meta.append(el("span", "badge " + t.status, t.status));
  meta.append(el("span", "badge", t.source));
  if (t.status === "open" && t.waited) {
    const w = t.waited_wall && t.waited_wall !== t.waited ? `${t.waited} (${t.waited_wall} wall)` : t.waited;
    meta.append(el("span", null, "waiting " + w));
  }
  if (t.status !== "open") meta.append(el("span", null, "took " + t.age));
  if (t.waiting_on && t.waiting_on.length) meta.append(el("span", "waits", "on " + t.waiting_on.join(", ")));
  card.append(meta);
  card.title = `${t.title}\nOpen for ${t.age} working, ${t.age_wall} wall`;
  card.addEventListener("click", () => select(t.id, null));
  s.append(card);

  const cord = el("div", "cord");
  for (const b of t.beads || []) cord.append(drawBead(t, b));
  if (t.status === "open") {
    for (const st of t.suggested_next_stages || []) {
      const row = el("div", "bead-row ghost");
      row.append(el("span", "bead ghost"));
      const txt = el("div", "bead-text");
      txt.append(el("div", "name", st.name));
      row.append(txt);
      row.title = "Usual next stage, not started";
      cord.append(row);
    }
  }
  s.append(cord);
  return s;
}

function drawBead(t, b) {
  const row = el("button", "bead-row");
  if (isSelected(t.id, b.id)) row.classList.add("selected");
  row.append(el("span", "bead " + b.status));
  const txt = el("div", "bead-text");
  txt.append(el("div", "name", b.title));
  const who = waitingOn(b);
  const line = b.status === "waiting" && who.length ? `${timeText(b)} · waits on ${who.join(", ")}` : timeText(b);
  txt.append(el("div", "time", line));
  row.append(txt);
  const tip = [b.title, `${b.status}, ${b.duration} working, ${b.duration_wall} wall`];
  if (b.notes) tip.push(b.notes);
  if (b.refs && b.refs.length) tip.push(b.refs.map((r) => r.label || r.url).join("\n"));
  row.title = tip.join("\n");
  row.addEventListener("click", () => select(t.id, b.id));
  return row;
}

function drawEmpty() {
  const s = el("div", "strand empty");
  s.append(el("div", "clasp"), el("div", "free", "free slot"), el("div", "slot-cord"));
  return s;
}

// --- detail panel -------------------------------------------------------------

function renderDetail() {
  const panel = $("detail");
  const body = $("detail-body");
  const sel = state.selected;
  const t = sel && state.board.threads.find((x) => x.id === sel.thread);
  const bead = t && sel.bead ? (t.beads || []).find((b) => b.id === sel.bead) : null;
  if (!t || (sel.bead && !bead)) {
    panel.hidden = true;
    return;
  }
  body.replaceChildren();
  panel.hidden = false;

  const dl = el("dl");
  const row = (k, v) => { if (v) dl.append(el("dt", null, k), el("dd", null, v)); };

  if (bead) {
    body.append(el("h3", null, bead.title), el("div", "sub", `Bead ${bead.position} of ${t.title}`));
    row("Status", bead.status);
    row("Working time", bead.duration);
    row("Wall time", bead.duration_wall);
    row("Started", fmtTime(bead.started_at));
    row("Ended", fmtTime(bead.ended_at));
    row("Stage", bead.stage_key);
    row("Written by", bead.created_by);
    body.append(dl);
    if (bead.people && bead.people.length) {
      body.append(el("h4", null, "People"));
      const ppl = el("div");
      for (const p of bead.people) ppl.append(el("span", "badge person", `${p.name} · ${p.role.replace("_", " ")}`));
      body.append(ppl);
    }
    if (bead.notes) body.append(el("h4", null, "Notes"), el("div", "notes", bead.notes));
    drawRefs(body, bead.refs);
  } else {
    body.append(el("h3", null, t.title), el("div", "sub", `Thread ${t.id}`));
    row("Type", t.thread_type);
    row("Source", t.source);
    row("Status", t.status);
    row("Open for", t.status === "open" ? `${t.age} working, ${t.age_wall} wall` : null);
    row("Took", t.status !== "open" ? `${t.age} working, ${t.age_wall} wall` : null);
    row("Head waited", t.waited ? `${t.waited} working, ${t.waited_wall} wall` : null);
    row("Waiting on", (t.waiting_on || []).join(", "));
    row("Opened", fmtTime(t.created_at));
    row("Closed", fmtTime(t.closed_at));
    row("Beads", String((t.beads || []).length));
    const cur = currentBead(t);
    row("Current bead", cur ? cur.title : null);
    body.append(dl);
    if (t.description) body.append(el("h4", null, "Description"), el("div", "notes", t.description));
    drawRefs(body, t.refs);
    if (t.parent_thread) body.append(el("h4", null, "Branched from"), el("div", null, t.parent_thread.title));
    if (t.branches && t.branches.length) {
      body.append(el("h4", null, "Branches"));
      for (const br of t.branches) body.append(el("div", null, `${br.title} (${br.status})`));
    }
  }
}

function drawRefs(body, refs) {
  if (!refs || !refs.length) return;
  body.append(el("h4", null, "Links"));
  for (const r of refs) {
    const b = el("button", "ref");
    b.append(el("span", "kind", r.kind), document.createTextNode(r.label || r.url));
    b.title = r.url;
    b.addEventListener("click", () => openUrl(r.url));
    body.append(b);
  }
}

// --- clock and wiring -----------------------------------------------------------

function tick() {
  const u = $("updated");
  if (!state.lastOk) { u.textContent = ""; return; }
  const s = Math.round((Date.now() - state.lastOk) / 1000);
  u.textContent = s < 2 ? "updated just now" : `updated ${s}s ago`;
}

function start() {
  const box = $("show-closed");
  box.checked = state.includeClosed;
  box.addEventListener("change", () => {
    state.includeClosed = box.checked;
    localStorage.setItem("gc.showClosed", box.checked ? "1" : "0");
    refresh();
  });
  $("detail-close").addEventListener("click", () => { state.selected = null; render(); });
  document.addEventListener("keydown", (e) => {
    if (e.key === "Escape" && state.selected) { state.selected = null; render(); }
  });
  refresh();
  setInterval(() => { if (!document.hidden) refresh(); }, REFRESH_MS);
  setInterval(tick, 1000);
}

// --- sample data for the browser preview ----------------------------------------

function demoBoard(includeClosed) {
  const iso = (h) => new Date(Date.now() - h * 3600e3).toISOString();
  const bead = (id, pos, title, status, hStart, hEnd, extra) => ({
    id, position: pos, title, status, started_at: iso(hStart),
    ended_at: hEnd == null ? undefined : iso(hEnd),
    duration: `${Math.max(1, Math.round((hStart - (hEnd || 0)) * 0.4))}h`,
    duration_wall: `${Math.round(hStart - (hEnd || 0))}h`,
    hours: 1, hours_wall: 1, created_by: "claude", ...extra,
  });
  const th = (id, title, type, source, beads, extra) => ({
    id, title, thread_type: type, source, status: "open", created_at: iso(100), updated_at: iso(1),
    age: "22h", age_wall: "2d 6h", time_basis: "working hours", beads, ...extra,
  });
  const threads = [
    th(1, "Bump EKS to 1.31", "change", "ticket", [
      bead(1, 1, "Open PR", "done", 50, 46),
      bead(2, 2, "Peer approval", "done", 46, 20, { notes: "Approved by Dana" }),
      bead(3, 3, "Management approval", "waiting", 20, null, {
        people: [{ name: "marta", role: "waiting_on" }],
        refs: [{ id: 1, kind: "pr", url: "https://example.com/pr/42", label: "PR 42" }],
        notes: "Pinged in Slack twice",
      }),
    ], { waited: "8h", waited_wall: "20h", waiting_on: ["marta"],
         suggested_next_stages: [{ position: 4, key: "apply", name: "Apply to prod" }] }),
    th(2, "Wiz: public S3 bucket", "security", "wiz", [
      bead(4, 1, "Triage", "done", 30, 28),
      bead(5, 2, "Fix bucket policy", "active", 28, null),
    ], { waited: "11h", waited_wall: "28h" }),
    th(3, "Grafana access for data team", "ask", "slack", [
      bead(6, 1, "Ask CISO", "waiting", 5, null, { people: [{ name: "ciso", role: "waiting_on" }] }),
    ], { waited: "2h", waited_wall: "5h", waiting_on: ["ciso"] }),
    th(4, "vLLM OOM on g5", "incident", "self", [
      bead(7, 1, "Triage", "done", 9, 8),
      bead(8, 2, "Investigate", "done", 8, 6),
      bead(9, 3, "Mitigate", "skipped", 6, 6),
      bead(10, 4, "Fix", "active", 6, null),
    ], { waited: "3h", waited_wall: "6h" }),
  ];
  if (includeClosed) {
    threads.push(th(5, "Rotate RDS certs", "change", "ticket", [
      bead(11, 1, "Open PR", "done", 90, 80), bead(12, 2, "Apply", "done", 80, 70),
    ], { status: "done", closed_at: iso(70), age: "9h", age_wall: "1d 6h" }));
  }
  return Promise.resolve({
    generated_at: new Date().toISOString(), time_basis: "working hours only (sample)",
    open: 4, limit: 7, slots_left: 3, include_closed: includeClosed, threads,
  });
}

start();
