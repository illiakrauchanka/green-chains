// Green Chains window. Reads the board from the Rust side every few
// seconds and draws each open thread as a strand of beads. Read only.
"use strict";

const REFRESH_MS = 3000;
// The repo feed column shows only on the Threads tab. Every other tab takes
// the whole width. Polling runs either way.
// The Report tab starts with this many days and grows by as many.
const REPORT_STEP_DAYS = 7;
const $ = (id) => document.getElementById(id);

const state = {
  includeClosed: localStorage.getItem("gc.showClosed") === "1",
  board: null,
  selected: null, // { thread: id, bead: id or null }
  lastOk: null,
  tab: ["people", "dashboard", "prs", "nya", "report"].includes(localStorage.getItem("gc.tab")) ? localStorage.getItem("gc.tab") : "threads",
  period: localStorage.getItem("gc.period") || "30",
  stats: null,
  openPerson: null,
  dash: null,
  openArea: null,
  prs: null,
  // Search text and picked name on My PRs (mine) and NYA (review). Kept
  // while switching tabs, cleared when the app restarts.
  prsFilter: { mine: { q: "", who: "" }, review: { q: "", who: "" } },
  report: null,
  reportKey: null,
  reportDays: REPORT_STEP_DAYS,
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

async function fetchStats() {
  const days = state.period === "all" ? null : Number(state.period);
  const tauri = window.__TAURI__;
  if (tauri && tauri.core) return tauri.core.invoke("wait_stats", { days });
  return demoStats(days);
}

async function fetchDashboard() {
  const days = state.period === "all" ? null : Number(state.period);
  const tauri = window.__TAURI__;
  if (tauri && tauri.core) return tauri.core.invoke("dashboard", { days });
  return demoDashboard(days);
}

async function fetchMyPrs() {
  const tauri = window.__TAURI__;
  if (tauri && tauri.core) return tauri.core.invoke("my_prs");
  return demoMyPrs();
}

// The NYA (Need Your Attention) tab: PRs and MRs waiting on your review.
async function fetchReviewPrs() {
  const tauri = window.__TAURI__;
  if (tauri && tauri.core) return tauri.core.invoke("review_prs");
  return demoReviewPrs();
}

async function fetchReport() {
  const days = state.reportDays;
  const tauri = window.__TAURI__;
  if (tauri && tauri.core) return tauri.core.invoke("done_report", { days });
  return demoReport(days);
}

async function refresh() {
  try {
    if (state.tab === "prs" || state.tab === "nya") {
      const tab = state.tab;
      const got = tab === "nya" ? await fetchReviewPrs() : await fetchMyPrs();
      // The tab may have changed while the list was on its way.
      if (state.tab === tab) {
        state.prs = got;
        renderMyPrs();
      }
    } else if (state.tab === "people") {
      state.stats = await fetchStats();
      renderPeople();
    } else if (state.tab === "dashboard") {
      state.dash = await fetchDashboard();
      renderDashboard();
    } else if (state.tab === "report") {
      const got = await fetchReport();
      // Draw again only when something changed, so the scroll stays put.
      const key = JSON.stringify([got.from, got.to, got.days]);
      if (state.tab === "report" && key !== state.reportKey) {
        state.report = got;
        state.reportKey = key;
        renderReport();
      }
    } else {
      state.board = await fetchBoard();
      render();
    }
    state.lastOk = Date.now();
    $("error").hidden = true;
  } catch (e) {
    showError(e);
  }
  tick();
}

function setTab(tab) {
  state.tab = tab;
  localStorage.setItem("gc.tab", tab);
  const people = tab === "people";
  const dash = tab === "dashboard";
  const nya = tab === "nya";
  const report = tab === "report";
  // My PRs and NYA share one table view.
  const prs = tab === "prs" || nya;
  const threads = !people && !dash && !prs && !report;
  $("tab-threads").classList.toggle("active", threads);
  $("tab-people").classList.toggle("active", people);
  $("tab-dashboard").classList.toggle("active", dash);
  $("tab-prs").classList.toggle("active", tab === "prs");
  $("tab-nya").classList.toggle("active", nya);
  $("tab-report").classList.toggle("active", report);
  if (prs && state.prs && (state.prs.kind || "mine") !== (nya ? "review" : "mine")) state.prs = null;
  $("prs-view").hidden = !prs;
  // The repo feed belongs to the Threads tab; the others take the whole width.
  $("feed").hidden = !threads;
  $("main").hidden = !threads;
  $("people-view").hidden = !people;
  $("dash-view").hidden = !dash;
  $("report-view").hidden = !report;
  $("meter").style.visibility = threads ? "visible" : "hidden";
  $("closed-toggle").hidden = !threads;
  $("period-box").hidden = threads || prs || report;
  if (!threads) $("detail").hidden = true;
  refresh();
}

// --- people -------------------------------------------------------------------

function peopleText(st) {
  const period = st.days ? `last ${st.days} days` : "all time";
  const lines = [`Who my beads waited on (${period}, working time)`];
  st.people.forEach((p, i) => {
    lines.push(`${i + 1}. ${p.name}: ${p.total} over ${p.waits} wait${p.waits === 1 ? "" : "s"}, average ${p.average}, longest ${p.longest}${p.open_waits ? `, ${p.open_waits} open now` : ""}`);
  });
  return lines.join("\n");
}

function renderPeople() {
  const st = state.stats;
  if (!st) return;
  const body = $("people-body");
  body.replaceChildren();
  const period = st.days ? `the last ${st.days} days` : "all time";
  $("people-note").textContent =
    `Open and closed threads, ${period}. A wait is a bead marked as waiting on someone, counted from the bead's start. Times: ${st.time_basis}.`;
  setBasis(st.time_basis);
  const copyBox = $("people-copy");
  copyBox.replaceChildren();
  if (st.people.length) copyBox.append(copyButton(() => peopleText(st), "list", "Copy list"));
  if (!st.people.length) {
    const tr = el("tr");
    const td = el("td", "empty-state", "No bead has waited on anyone in this period yet.");
    td.colSpan = 8;
    tr.append(td);
    body.append(tr);
    return;
  }
  const max = Math.max(...st.people.map((p) => p.total_hours), 0.01);
  st.people.forEach((p, i) => {
    const tr = el("tr", "person");
    if (state.openPerson === p.name) tr.classList.add("open");
    tr.append(el("td", "rank", String(i + 1)));
    const nameTd = el("td", "name");
    nameTd.append(el("span", "caret", state.openPerson === p.name ? "▾" : "▸"), document.createTextNode(" " + p.name));
    tr.append(nameTd);
    const barTd = el("td", "bar-col");
    const bar = el("div", "bar");
    const fill = el("div", "fill");
    fill.style.width = `${Math.max(2, (p.total_hours / max) * 100)}%`;
    bar.append(fill);
    const barWrap = el("div", "bar-wrap");
    barWrap.append(bar, el("span", "bar-label", p.total));
    barTd.append(barWrap);
    tr.append(barTd);
    tr.append(el("td", null, String(p.waits)));
    tr.append(el("td", null, p.average));
    const longest = el("td", null, p.longest);
    longest.title = `${p.longest_wait.bead_title} in ${p.longest_wait.thread_title}`;
    tr.append(longest);
    tr.append(el("td", p.open_waits ? "waits" : "muted", String(p.open_waits)));
    tr.append(el("td", "muted", p.total_wall));
    tr.addEventListener("click", () => {
      state.openPerson = state.openPerson === p.name ? null : p.name;
      renderPeople();
    });
    body.append(tr);

    if (state.openPerson === p.name) {
      const sub = el("tr", "beads-row");
      const td = el("td");
      td.colSpan = 8;
      const list = el("div", "wait-list");
      for (const w of p.beads) {
        const item = el("button", "wait-item");
        item.append(el("span", "bead " + (w.open ? "waiting" : "done")));
        const txt = el("div", "bead-text");
        txt.append(el("div", "name", `${w.bead_title} · ${w.thread_title}`));
        const when = w.open ? `since ${fmtTime(w.started_at)}, still waiting` : `${fmtTime(w.started_at)} to ${fmtTime(w.ended_at)}`;
        txt.append(el("div", "time", `${w.duration} working · ${w.duration_wall} wall · ${when}`));
        item.append(txt);
        item.title = "Show this bead on the threads board";
        item.addEventListener("click", (e) => {
          e.stopPropagation();
          showBead(w.thread_id, w.bead_id, !w.open);
        });
        list.append(item);
      }
      td.append(list);
      sub.append(td);
      body.append(sub);
    }
  });
}

// --- dashboard ----------------------------------------------------------------

function periodText(days) {
  return days ? `the last ${days} days` : "all time";
}

function dashText(d) {
  const t = d.totals;
  const lines = [`What I improved, ${periodText(d.days)}`];
  lines.push(`${t.improvements} improvement${t.improvements === 1 ? "" : "s"}, ${t.toil} toil${t.uncategorized ? `, ${t.uncategorized} not categorized` : ""}`);
  const byArea = (d.areas || []).filter((a) => a.improvements && a.area !== "no area");
  if (byArea.length) {
    lines.push("", "By area:");
    for (const a of byArea) lines.push(`- ${a.area}: ${a.improvements} improvement${a.improvements === 1 ? "" : "s"}${a.toil ? `, ${a.toil} toil` : ""}`);
  }
  if ((d.improvements || []).length) {
    lines.push("", "Improvements:");
    for (const i of d.improvements) lines.push(`- ${i.title}${i.area ? ` (${i.area})` : ""}${i.resolution ? `: ${i.resolution}` : ""}`);
  }
  if ((d.in_progress || []).length) {
    lines.push("", "In progress:");
    for (const i of d.in_progress) lines.push(`- ${i.title}${i.area ? ` (${i.area})` : ""}`);
  }
  return lines.join("\n");
}

function tile(value, label, cls) {
  const t = el("div", "tile" + (cls ? " " + cls : ""));
  t.append(el("div", "tile-value", String(value)), el("div", "tile-label", label));
  return t;
}

// A stacked bar: improvements green, toil slate, not categorized dashed.
function splitBar(imp, toil, unc, max) {
  const bar = el("div", "split");
  const total = imp + toil + unc;
  bar.style.width = `${Math.max(4, (total / Math.max(max, 1)) * 100)}%`;
  for (const [n, cls] of [[imp, "imp"], [toil, "toil"], [unc, "unc"]]) {
    if (!n) continue;
    const seg = el("span", "seg " + cls);
    seg.style.flex = String(n);
    bar.append(seg);
  }
  return bar;
}

function shortDate(iso) {
  if (!iso) return "";
  const d = new Date(iso.length === 10 ? iso + "T12:00:00" : iso);
  return d.toLocaleDateString(undefined, { day: "numeric", month: "short" });
}

function dashItem(i, showArea) {
  const row = el("button", "dash-item");
  row.append(el("span", "bead " + (i.closed_at ? (i.category === "toil" ? "toil" : "done") : "active")));
  const txt = el("div", "bead-text");
  const top = el("div", "name", i.title);
  txt.append(top);
  const meta = [];
  if (showArea && i.area) meta.push(i.area);
  meta.push(i.closed_at ? `done ${shortDate(i.closed_at)}` : `open since ${shortDate(i.created_at)}`);
  meta.push(`${i.closed_at ? "took" : "for"} ${i.took}`);
  txt.append(el("div", "time", meta.join(" · ")));
  if (i.resolution) txt.append(el("div", "res", i.resolution));
  row.append(txt);
  row.title = "Show this thread on the threads board";
  row.addEventListener("click", () => {
    state.selected = { thread: i.thread_id, bead: null };
    if (i.closed_at && !state.includeClosed) {
      state.includeClosed = true;
      $("show-closed").checked = true;
      localStorage.setItem("gc.showClosed", "1");
    }
    setTab("threads");
  });
  return row;
}

function renderDashboard() {
  const d = state.dash;
  if (!d) return;
  const t = d.totals;
  $("dash-title").textContent = `What you improved, ${periodText(d.days)}`;
  $("dash-note").textContent =
    `Threads finished as done in ${periodText(d.days)}. Improvement is a lasting change to a system, toil is routine upkeep. Claude sets both, with the area each thread touched.`;
  setBasis(d.time_basis);
  const copyBox = $("dash-copy");
  copyBox.replaceChildren();
  if (t.done || t.in_progress) copyBox.append(copyButton(() => dashText(d), "report", "Copy report"));

  // Tiles.
  const tiles = $("dash-tiles");
  tiles.replaceChildren();
  tiles.append(tile(t.improvements, t.improvements === 1 ? "improvement" : "improvements", "imp"));
  tiles.append(tile(t.toil, "toil", "toil"));
  const share = tile(t.improvement_share == null ? "–" : `${t.improvement_share}%`, "of finished work was improvement");
  if (t.improvements + t.toil) share.append(splitBar(t.improvements, t.toil, 0, t.improvements + t.toil));
  tiles.append(share);
  tiles.append(tile(t.areas_improved, t.areas_improved === 1 ? "area improved" : "areas improved"));
  tiles.append(tile(t.in_progress, "improvements on the way", "prog"));

  const hint = $("dash-hint");
  const extras = [];
  if (t.uncategorized) extras.push(`${t.uncategorized} finished thread${t.uncategorized === 1 ? " has" : "s have"} no category yet. Ask Claude to categorize them, for example "categorize my Green Chains threads".`);
  if (t.dropped) extras.push(`${t.dropped} dropped, not counted.`);
  hint.hidden = !extras.length;
  hint.textContent = extras.join(" ");

  // Weeks: a short strand of beads per week, stacked from the bottom.
  const weeks = $("dash-weeks");
  weeks.replaceChildren();
  $("dash-weeks-box").hidden = !(d.weeks || []).length;
  const maxWeek = Math.max(1, ...(d.weeks || []).map((w) => w.improvements + w.toil + w.uncategorized));
  for (const w of d.weeks || []) {
    const col = el("div", "week");
    const stack = el("div", "week-stack");
    stack.style.setProperty("--rows", String(Math.min(maxWeek, 14)));
    const add = (n, cls) => { for (let k = 0; k < n; k++) stack.append(el("span", "mini " + cls)); };
    add(w.uncategorized, "unc");
    add(w.toil, "toil");
    add(w.improvements, "imp");
    col.append(stack, el("div", "week-label", shortDate(w.start)));
    col.title = `Week of ${shortDate(w.start)}: ${w.improvements} improvements, ${w.toil} toil${w.uncategorized ? `, ${w.uncategorized} not categorized` : ""}`;
    weeks.append(col);
  }

  // Areas.
  const areas = $("dash-areas");
  areas.replaceChildren();
  if (!(d.areas || []).length) areas.append(el("div", "empty-state", "Nothing finished in this period yet."));
  const maxArea = Math.max(1, ...(d.areas || []).map((a) => a.improvements + a.toil + a.uncategorized));
  for (const a of d.areas || []) {
    const box = el("div", "area" + (state.openArea === a.area ? " open" : ""));
    const head = el("button", "area-head");
    head.append(el("span", "caret", state.openArea === a.area ? "▾" : "▸"));
    head.append(el("span", "area-name" + (a.area === "no area" ? " muted" : ""), a.area));
    const barWrap = el("div", "area-bar");
    barWrap.append(splitBar(a.improvements, a.toil, a.uncategorized, maxArea));
    head.append(barWrap);
    const nums = el("span", "area-nums");
    nums.append(el("b", "imp-text", String(a.improvements)), document.createTextNode(` / ${a.toil}`));
    if (a.in_progress) nums.append(el("span", "badge prog", `+${a.in_progress} on the way`));
    head.append(nums);
    head.title = `${a.improvements} improvements, ${a.toil} toil${a.uncategorized ? `, ${a.uncategorized} not categorized` : ""}`;
    head.addEventListener("click", () => { state.openArea = state.openArea === a.area ? null : a.area; renderDashboard(); });
    box.append(head);
    if (state.openArea === a.area) {
      const inner = el("div", "area-body");
      for (const p of a.parts || []) {
        const r = el("div", "part");
        r.append(el("span", "part-name", p.area.split("/").slice(1).join("/")), el("span", "muted", `${p.improvements} improvement${p.improvements === 1 ? "" : "s"}, ${p.toil} toil`));
        inner.append(r);
      }
      const mine = (i) => (i.area || "no area").split("/")[0] === a.area;
      const list = [...(d.improvements || []).filter(mine), ...(d.in_progress || []).filter(mine), ...(d.toil || []).filter(mine), ...(d.uncategorized || []).filter(mine)];
      for (const i of list) inner.append(dashItem(i, true));
      box.append(inner);
    }
    areas.append(box);
  }

  const imps = $("dash-improvements");
  imps.replaceChildren();
  if (!(d.improvements || []).length) imps.append(el("div", "muted", "No improvement finished in this period."));
  for (const i of d.improvements || []) imps.append(dashItem(i, true));
  const prog = $("dash-progress");
  prog.replaceChildren();
  $("dash-progress-h").hidden = !(d.in_progress || []).length;
  for (const i of d.in_progress || []) prog.append(dashItem(i, true));
}

// Jump to a bead on the board, turning on closed threads when it needs them.
// --- report -------------------------------------------------------------------

function reportTotals(t) {
  const parts = [];
  const n = (k, one, many) => { if (t[k]) parts.push(`${t[k]} ${t[k] === 1 ? one : many}`); };
  n("threads_finished", "thread finished", "threads finished");
  n("beads_done", "stage done", "stages done");
  n("merges", "merge", "merges");
  n("pushes", "direct push", "direct pushes");
  return parts.join(" · ");
}

function reportLink(url, text) {
  const a = el("a", null, text);
  a.title = url;
  a.addEventListener("click", (e) => { e.stopPropagation(); e.preventDefault(); openUrl(url); });
  return a;
}

function reportThread(t) {
  const box = el("div");
  const row = el("button", "dash-item");
  row.append(el("span", "bead " + (t.category === "toil" ? "toil" : "done")));
  const txt = el("div", "bead-text");
  const top = el("div", "name", t.title + " ");
  if (t.finished) top.append(el("span", "badge done", "finished"));
  txt.append(top);
  const meta = [];
  if (t.area) meta.push(t.area);
  if (t.category) meta.push(t.category);
  meta.push(`last at ${t.last_at}`);
  txt.append(el("div", "time", meta.join(" · ")));
  if (t.resolution) txt.append(el("div", "res", t.resolution));
  row.append(txt);
  row.title = "Show this thread on the threads board";
  row.addEventListener("click", () => showBead(t.thread_id, null, true));
  box.append(row);
  if ((t.beads || []).length) {
    const list = el("div", "report-beads");
    for (const b of t.beads) {
      const line = el("div", "report-bead");
      line.append(el("span", "t", b.time), el("span", null, b.title));
      for (const l of b.links || []) line.append(reportLink(l.url, l.label || l.kind.toUpperCase()));
      list.append(line);
    }
    box.append(list);
  }
  return box;
}

function reportMerge(m) {
  const row = el("button", "dash-item");
  row.append(el("span", "bead done"));
  const txt = el("div", "bead-text");
  const top = el("div", "name", m.title + " ");
  if (m.kind === "push") top.append(el("span", "badge self", "direct push"));
  else if (m.self_merged) top.append(el("span", "badge self", "self-merged"));
  txt.append(top);
  txt.append(el("div", "time", `${m.kind === "push" ? "pushed" : "merged"} in ${m.repo} · ${m.time}`));
  row.append(txt);
  row.title = m.url;
  row.addEventListener("click", () => openUrl(m.url));
  return row;
}

function renderReport() {
  const r = state.report;
  if (!r) return;
  $("report-note").textContent =
    `Only finished work: stages closed as done, threads finished as done, and your own merges and direct pushes. ` +
    `Waiting on others and open work are left out. Last ${state.reportDays} days, ${r.time_zone}.`;
  const copyBox = $("report-copy");
  copyBox.replaceChildren();
  if (r.days.length) copyBox.append(copyButton(() => r.text, "report", "Copy all"));
  const box = $("report-days");
  box.replaceChildren();
  if (!r.days.length) box.append(el("div", "report-empty", "Nothing finished in these days yet."));
  for (const d of r.days) {
    const day = el("section", "report-day");
    const head = el("div", "report-day-head");
    head.append(el("h3", null, d.label), el("span", "muted", reportTotals(d.totals)));
    head.append(copyButton(() => d.text, "this day", "Copy day"));
    day.append(head);
    const list = el("div", "dash-list");
    for (const t of d.threads) list.append(reportThread(t));
    for (const m of d.merges) list.append(reportMerge(m));
    day.append(list);
    box.append(day);
  }
  const more = $("report-more");
  more.hidden = state.reportDays >= 366;
  more.textContent = `Show ${REPORT_STEP_DAYS} more days`;
}

function showBead(threadId, beadId, maybeClosed) {
  state.selected = { thread: threadId, bead: beadId };
  if (maybeClosed && !state.includeClosed) {
    state.includeClosed = true;
    $("show-closed").checked = true;
    localStorage.setItem("gc.showClosed", "1");
  }
  setTab("threads");
}

function showError(e) {
  const box = $("error");
  box.textContent = "Could not read the database: " + (e && e.message ? e.message : String(e));
  box.hidden = false;
}

// --- copying -----------------------------------------------------------------

async function copyText(text) {
  try {
    await navigator.clipboard.writeText(text);
    return;
  } catch (_) {
    // Fall through to the app's own clipboard command.
  }
  const tauri = window.__TAURI__;
  if (tauri && tauri.core) return tauri.core.invoke("copy_text", { text });
  throw new Error("clipboard is not available");
}

const SVG_NS = "http://www.w3.org/2000/svg";

// The usual copy icon, two overlapping squares, and a check mark.
function icon(kind) {
  const svg = document.createElementNS(SVG_NS, "svg");
  svg.setAttribute("viewBox", "0 0 16 16");
  svg.setAttribute("width", "14");
  svg.setAttribute("height", "14");
  svg.setAttribute("aria-hidden", "true");
  const shapes = kind === "check"
    ? [["path", { d: "M3 8.5l3 3 7-7" }]]
    : [["rect", { x: "5.5", y: "5.5", width: "8", height: "8", rx: "1.5" }],
       ["path", { d: "M10.5 3.5v-.5a1.5 1.5 0 0 0-1.5-1.5H4A1.5 1.5 0 0 0 2.5 3v5A1.5 1.5 0 0 0 4 9.5h.5" }]];
  for (const [tag, attrs] of shapes) {
    const n = document.createElementNS(SVG_NS, tag);
    for (const [k, v] of Object.entries(attrs)) n.setAttribute(k, v);
    n.setAttribute("fill", "none");
    n.setAttribute("stroke", "currentColor");
    n.setAttribute("stroke-width", "1.5");
    n.setAttribute("stroke-linecap", "round");
    n.setAttribute("stroke-linejoin", "round");
    svg.append(n);
  }
  return svg;
}

// A small button that copies `getText()` and shows "Copied" for a moment.
// Clicks do not reach the card or bead behind it.
function copyButton(getText, what, label) {
  const b = el("button", "copy");
  b.type = "button";
  b.title = "Copy " + what;
  b.setAttribute("aria-label", "Copy " + what);
  const show = (kind) => {
    b.replaceChildren(icon(kind));
    if (label) b.append(el("span", null, kind === "check" ? "Copied" : label));
  };
  if (label) b.classList.add("wide");
  show("copy");
  b.addEventListener("click", async (e) => {
    e.stopPropagation();
    e.preventDefault();
    try {
      await copyText(getText());
      show("check");
      b.classList.add("done");
      b.title = "Copied";
    } catch (err) {
      b.classList.add("failed");
      b.title = "Could not copy: " + (err && err.message ? err.message : String(err));
    }
    setTimeout(() => {
      show("copy");
      b.classList.remove("done", "failed");
      b.title = "Copy " + what;
    }, 1400);
  });
  return b;
}

// Links of these kinds, from the bead first, then from its thread.
function linksOf(t, bead, kinds) {
  const all = [...(bead.refs || []), ...(t.refs || [])].filter((r) => kinds.includes(r.kind));
  const seen = new Set();
  return all.filter((r) => (seen.has(r.url) ? false : (seen.add(r.url), true)));
}

function joinNames(names) {
  if (names.length <= 1) return names.join("");
  return names.slice(0, -1).join(", ") + " and " + names[names.length - 1];
}

// A ready message for whoever the bead waits on, for example
//   Hi Alex, could you please review and approve my PR: Bumps the EKS
//   cluster from 1.30 to 1.31.
//   PR: https://...
//   Ticket: https://...
// The one sentence comes from the PR or MR link's summary, which Claude
// writes from the diff; without one the thread title stands in.
function requestMessage(t, bead) {
  const who = waitingOn(bead).map((n) => n.replace(/^@/, ""));
  const prs = linksOf(t, bead, ["pr", "mr"]);
  const tickets = linksOf(t, bead, ["ticket"]);
  const stage = (bead.title || "").toLowerCase();
  const onlyMr = prs.length && prs.every((r) => r.kind === "mr");
  const thing = prs.length ? (onlyMr ? "my MR" : "my PR") : null;
  let ask;
  if (/approv/.test(stage)) ask = thing ? `review and approve ${thing}` : "approve";
  else if (/review/.test(stage)) ask = thing ? `review ${thing}` : "review";
  else ask = thing ? `take a look at ${thing}` : `help with ${bead.title}`;
  const summary = (prs.find((r) => r.summary) || {}).summary;
  const what = (summary || t.title).trim().replace(/[.!?]+$/, "");
  const lines = [`Hi${who.length ? " " + joinNames(who) : ""}, could you please ${ask}: ${what}.`];
  for (const r of prs) lines.push(`${r.kind === "mr" ? "MR" : "PR"}: ${r.url}`);
  for (const r of tickets) lines.push(`Ticket: ${r.url}`);
  lines.push("Thanks!");
  return lines.join("\n");
}

function needsRequest(bead) {
  return bead.status === "waiting" || ((bead.status === "active") && waitingOn(bead).length > 0);
}

// A plain text summary of a thread, for pasting into Slack or a ticket.
function threadSummary(t) {
  const lines = [t.title];
  const head = [t.thread_type, t.status !== "open" ? t.status : null].filter(Boolean).join(", ");
  if (head) lines[0] += ` (${head})`;
  if (t.status !== "open" && t.resolution) lines.push(`Resolution: ${t.resolution}`);
  if (t.status === "open" && t.due_at) lines.push(dueText(t).replace(/^./, (c) => c.toUpperCase()));
  if (t.status === "open" && t.waited) {
    const who = t.waiting_on && t.waiting_on.length ? `, waiting on ${t.waiting_on.join(", ")}` : "";
    lines.push(`Current stage waited ${t.waited} working, ${t.waited_wall} wall${who}`);
  }
  const mark = { done: "[x]", skipped: "[~]", active: "[>]", waiting: "[…]" };
  for (const b of t.beads || []) {
    const who = waitingOn(b);
    const tail = b.status === "waiting" && who.length ? `, waits on ${who.join(", ")}` : "";
    lines.push(`${mark[b.status] || "[ ]"} ${b.title}: ${b.duration} working, ${b.duration_wall} wall${tail}`);
    for (const r of b.refs || []) lines.push(`    ${r.label ? r.label + " " : ""}${r.url}`);
  }
  for (const r of t.refs || []) lines.push(`${r.label ? r.label + " " : ""}${r.url}`);
  return lines.join("\n");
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

// "soon" within a day of the deadline, "overdue" past it, for open threads.
function dueState(t) {
  if (!t.due_at || t.status !== "open") return null;
  const left = new Date(t.due_at).getTime() - Date.now();
  if (left < 0) return "overdue";
  if (left < 24 * 3600e3) return "soon";
  return "later";
}

function dueText(t) {
  const d = new Date(t.due_at);
  const day = d.toLocaleDateString(undefined, { weekday: "short", day: "numeric", month: "short" });
  return dueState(t) === "overdue" ? `overdue since ${day}` : `due ${day}`;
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
  drawKills(b.missed_deadlines || []);

  // Open strands plus dimmed free slots.
  const strands = $("strands");
  strands.style.setProperty("--cols", String(Math.max(slots, 1)));
  $("main").style.setProperty("--cols", String(Math.max(slots, 1)));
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

  setBasis(b.time_basis);
  $("dbpath").textContent = b.db_path ? "Database: " + b.db_path : "Sample data (not running in the app)";
  renderDetail();
}

// Kill marks, like on a fighter's fuselage: one small kitten per thread
// that missed its deadline.
function kitten() {
  const svg = document.createElementNS(SVG_NS, "svg");
  svg.setAttribute("viewBox", "0 0 16 16");
  svg.setAttribute("width", "11");
  svg.setAttribute("height", "11");
  svg.setAttribute("aria-hidden", "true");
  const parts = [
    ["path", { d: "M2.5 6.5 L3.2 1.8 L6.2 4.4 Q8 3.9 9.8 4.4 L12.8 1.8 L13.5 6.5 Q14.5 13.8 8 14 Q1.5 13.8 2.5 6.5 Z", fill: "currentColor" }],
    ["path", { d: "M4.9 7.3 l1.8 1.8 M6.7 7.3 l-1.8 1.8 M9.3 7.3 l1.8 1.8 M11.1 7.3 l-1.8 1.8", stroke: "var(--bg)", "stroke-width": "1.1", "stroke-linecap": "round", fill: "none" }],
    ["path", { d: "M7.2 10.6 Q8 11.4 8.8 10.6", stroke: "var(--bg)", "stroke-width": "0.9", fill: "none", "stroke-linecap": "round" }],
  ];
  for (const [tag, attrs] of parts) {
    const n = document.createElementNS(SVG_NS, tag);
    for (const [k, v] of Object.entries(attrs)) n.setAttribute(k, v);
    svg.append(n);
  }
  return svg;
}

function drawKills(missed) {
  const box = $("kills");
  box.replaceChildren();
  if (!missed.length) return;
  const shown = missed.slice(0, 20);
  for (let i = 0; i < shown.length; i++) box.append(kitten());
  if (missed.length > shown.length) box.append(el("span", "more", `+${missed.length - shown.length}`));
  const n = missed.length;
  box.title = `${n} deadline${n === 1 ? "" : "s"} missed:\n` + missed.map((t) => `${t.title} (${t.status})`).join("\n");
}

function drawStrand(t, overLimit) {
  const s = el("div", "strand");
  if (overLimit) s.classList.add("over");
  s.append(el("div", "clasp"), el("div", "cord-top"));

  const card = el("button", "card");
  if (isSelected(t.id, null)) card.classList.add("selected");
  const titleRow = el("div", "title-row");
  titleRow.append(el("div", "title", t.title), copyButton(() => t.title, "title"));
  card.append(titleRow);
  const meta = el("div", "meta");
  if (t.thread_type) meta.append(el("span", "badge " + t.thread_type, t.thread_type));
  if (t.category) meta.append(el("span", "badge cat-" + t.category, t.category));
  if (t.area) meta.append(el("span", "badge area", t.area));
  if (t.slack_url) {
    const sl = el("span", "badge slack-link", "Slack");
    sl.title = "Open the Slack thread";
    sl.addEventListener("click", (e) => { e.stopPropagation(); openUrl(t.slack_url); });
    meta.append(sl);
  }
  if (t.status !== "open") meta.append(el("span", "badge " + t.status, t.status));
  meta.append(el("span", "badge", t.source));
  if (t.status === "open" && t.waited) {
    const w = t.waited_wall && t.waited_wall !== t.waited ? `${t.waited} (${t.waited_wall} wall)` : t.waited;
    meta.append(el("span", null, "waiting " + w));
  }
  if (t.status !== "open") meta.append(el("span", null, "took " + t.age));
  if (t.waiting_on && t.waiting_on.length) meta.append(el("span", "waits", "on " + t.waiting_on.join(", ")));
  if (t.due_at && t.status === "open") meta.append(el("span", "badge due " + dueState(t), dueText(t)));
  card.append(meta);
  if (t.status !== "open" && t.resolution) card.append(el("div", "resolution-line", t.resolution));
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
  if (t.due_at && t.status === "open") {
    // The deadline hangs at the end of the strand: a red line across it with
    // a hatched tag, amber within a day, solid red once it has passed.
    const line = el("div", "deadline " + dueState(t));
    line.append(el("span", "deadline-tag", dueText(t)));
    line.title = "Deadline " + (t.due || new Date(t.due_at).toLocaleString());
    s.append(line);
  }
  return s;
}

function drawBead(t, b) {
  const row = el("div", "bead-row");
  row.tabIndex = 0;
  if (isSelected(t.id, b.id)) row.classList.add("selected");
  row.append(el("span", "bead " + b.status));
  const txt = el("div", "bead-text");
  txt.append(el("div", "name", b.title));
  const who = waitingOn(b);
  const line = b.status === "waiting" && who.length ? `${timeText(b)} · waits on ${who.join(", ")}` : timeText(b);
  txt.append(el("div", "time", line));
  row.append(txt);
  if (needsRequest(b)) {
    const who = waitingOn(b);
    const q = copyButton(() => requestMessage(t, b), "request" + (who.length ? " to " + joinNames(who) : ""));
    q.classList.add("row-copy");
    row.append(q);
  }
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
    body.append(heading(bead.title, "bead title"), el("div", "sub", `Bead ${bead.position} of ${t.title}`));
    row("Status", bead.status);
    row("Working time", bead.duration);
    row("Wall time", bead.duration_wall);
    row("Started", fmtTime(bead.started_at));
    row("Ended", fmtTime(bead.ended_at));
    row("Stage", bead.stage_key);
    row("Written by", bead.created_by);
    body.append(dl);
    if (needsRequest(bead) && t.status === "open") {
      const who = waitingOn(bead);
      const msg = requestMessage(t, bead);
      body.append(el("h4", null, who.length ? `Request to ${joinNames(who)}` : "Request"));
      body.append(copyBlock(msg, "request"));
    }
    if (bead.people && bead.people.length) {
      body.append(el("h4", null, "People"));
      const ppl = el("div");
      for (const p of bead.people) ppl.append(el("span", "badge person", `${p.name} · ${p.role.replace("_", " ")}`));
      body.append(ppl);
    }
    if (bead.notes) body.append(el("h4", null, "Notes"), copyBlock(bead.notes, "notes"));
    drawRefs(body, bead.refs);
  } else {
    body.append(heading(t.title, "thread title"), el("div", "sub", `Thread ${t.id}`));
    const sum = el("div", "actions");
    sum.append(copyButton(() => threadSummary(t), "summary", "Copy summary"));
    body.append(sum);
    row("Type", t.thread_type);
    row("Category", t.category || (t.status === "done" ? "not categorized" : null));
    row("Area", t.area);
    row("Source", t.source);
    row("Status", t.status);
    row("Open for", t.status === "open" ? `${t.age} working, ${t.age_wall} wall` : null);
    row("Took", t.status !== "open" ? `${t.age} working, ${t.age_wall} wall` : null);
    row("Head waited", t.waited ? `${t.waited} working, ${t.waited_wall} wall` : null);
    row("Waiting on", (t.waiting_on || []).join(", "));
    row("Deadline", t.due_at ? `${fmtTime(t.due_at)}${dueState(t) === "overdue" ? " (overdue)" : ""}` : null);
    row("Opened", fmtTime(t.created_at));
    row("Closed", fmtTime(t.closed_at));
    row("Beads", String((t.beads || []).length));
    const cur = currentBead(t);
    row("Current bead", cur ? cur.title : null);
    body.append(dl);
    if (t.slack_url) {
      body.append(el("h4", null, "Slack thread"));
      const sb = el("button", "ref");
      sb.append(el("span", "kind", "slack"), document.createTextNode(t.slack_url));
      sb.addEventListener("click", () => openUrl(t.slack_url));
      const sr = el("div", "ref-row");
      sr.append(sb, copyButton(() => t.slack_url, "Slack link"));
      body.append(sr);
    }
    if (t.description) body.append(el("h4", null, "Description"), copyBlock(t.description, "description"));
    if (t.status !== "open") {
      const res = el("div", "resolution-head");
      res.append(el("h4", null, "Resolution"), el("span", "badge " + t.status, t.status));
      body.append(res);
      body.append(t.resolution ? copyBlock(t.resolution, "resolution") : el("div", "muted", "No resolution was recorded for this thread."));
    }
    drawRefs(body, t.refs);
    if (t.parent_thread) body.append(el("h4", null, "Branched from"), el("div", null, t.parent_thread.title));
    if (t.branches && t.branches.length) {
      body.append(el("h4", null, "Branches"));
      for (const br of t.branches) body.append(el("div", null, `${br.title} (${br.status})`));
    }
  }
}

function heading(text, what) {
  const h = el("div", "heading");
  h.append(el("h3", null, text), copyButton(() => text, what));
  return h;
}

function copyBlock(text, what) {
  const wrap = el("div", "notes-wrap");
  const box = el("div", "notes");
  box.append(linkify(text));
  wrap.append(box, copyButton(() => text, what));
  return wrap;
}

// Free text with every http(s) address turned into a link that opens in
// the system browser. Built from text nodes, never parsed as HTML, so a
// note can't inject markup. Punctuation that ends a sentence stays text.
const URL_RE = /https?:\/\/[^\s<>"'`]+/g;

function splitUrl(raw) {
  let url = raw;
  for (;;) {
    const last = url.slice(-1);
    if (/[.,;:!?'"]/.test(last)) { url = url.slice(0, -1); continue; }
    const pair = { ")": "(", "]": "[", "}": "{" }[last];
    if (pair && url.split(pair).length <= url.split(last).length - 1) { url = url.slice(0, -1); continue; }
    break;
  }
  return url;
}

function linkify(text) {
  const frag = document.createDocumentFragment();
  const s = String(text);
  let at = 0;
  for (const m of s.matchAll(URL_RE)) {
    const url = splitUrl(m[0]);
    if (url.length <= "https://".length) continue;
    if (m.index > at) frag.append(document.createTextNode(s.slice(at, m.index)));
    const a = el("a", "inline-link", url);
    a.href = url;
    a.title = "Open " + url;
    a.rel = "noopener noreferrer";
    const go = (e) => { e.preventDefault(); if (e.button === 0 || e.button === 1) openUrl(url); };
    a.addEventListener("click", go);
    a.addEventListener("auxclick", go);
    frag.append(a);
    at = m.index + url.length;
  }
  if (at < s.length) frag.append(document.createTextNode(s.slice(at)));
  return frag;
}

function drawRefs(body, refs) {
  if (!refs || !refs.length) return;
  body.append(el("h4", null, "Links"));
  for (const r of refs) {
    const line = el("div", "ref-row");
    const b = el("button", "ref");
    b.append(el("span", "kind", r.kind), document.createTextNode(r.label || r.url));
    b.title = "Open " + r.url;
    b.addEventListener("click", () => openUrl(r.url));
    line.append(b, copyButton(() => r.url, "link"));
    body.append(line);
    if (r.summary) body.append(el("div", "ref-summary", r.summary));
  }
}

// --- my open PRs ----------------------------------------------------------------

// Wall clock age, always in whole days: 0d, 3d, 45d.
function ageText(iso) {
  const d = Math.max(0, Math.floor((Date.now() - new Date(iso).getTime()) / 86400e3));
  return `${d}d`;
}

// CI state as one short word for the Status column.
const CI_TEXT = { success: "success", failure: "fail", pending: "pending" };

const REVIEW_TEXT = {
  changes_requested: "changes requested",
  waiting: "in review",
  approved: "approved",
  none: "no reviewers",
};

function reviewText(p) {
  if (p.changes_by.length) return "changes: " + joinNames(p.changes_by);
  if (p.approved_by.length) {
    const n = p.approved_by.length;
    return `${n} approval${n === 1 ? "" : "s"}`;
  }
  return REVIEW_TEXT[p.review_state] || p.review_state;
}

function prsText(d, review) {
  const lines = [review ? `Waiting for my review (${d.prs.length})` : `My open PRs (${d.prs.length})`];
  d.prs.forEach((p, i) => {
    const bits = [`${ageText(p.opened_at)} old`, reviewText(p)];
    if (review && p.author) bits.push("by " + p.author);
    if (!review && p.waiting_on.length) bits.push("waiting on " + joinNames(p.waiting_on));
    if (p.ci) bits.push("CI " + (CI_TEXT[p.ci] || p.ci));
    if (p.draft) bits.push("draft");
    lines.push(`${i + 1}. ${p.title} (${p.repo}#${p.number}): ${bits.join(", ")}`, `   ${p.url}`);
  });
  return lines.join("\n");
}

function renderMyPrs() {
  const d = state.prs;
  if (!d) return;
  // NYA lists other people's PRs waiting on your review: the last column
  // is who opened it (who waits on you) instead of who you wait on.
  const review = state.tab === "nya";
  $("prs-who-h").textContent = review ? "Author" : "Waiting on";
  const pad = (n) => String(n).padStart(2, "0");
  const status = $("prs-status");
  status.replaceChildren();
  setBasis(null, "wall clock", "Ages count wall clock time, from when the PR was opened");
  if (!d.sources.length) {
    status.append(el("div", null, `Not fetched yet. It runs every day at ${pad(d.poll_hour)}:00 while the app is open, or press Check now.`));
  } else {
    const polled = d.sources.map((s) => s.last_polled_at).filter(Boolean).sort()[0];
    const who = d.sources.filter((s) => s.login).map((s) => `${s.base_url.replace(/^https?:\/\//, "")} as ${s.login}`);
    const bits = [];
    if (who.length) bits.push(who.join(", "));
    bits.push(polled ? "checked " + ago(polled) : "not checked yet");
    bits.push(`next check daily at ${pad(d.poll_hour)}:00`);
    status.append(el("div", null, bits.join(" · ")));
    for (const s of d.sources) {
      if (s.last_error) status.append(el("div", "feed-error", `${s.base_url.replace(/^https?:\/\//, "")}: ${s.last_error}`));
    }
  }
  const f = prsFilterState();
  fillPrsPicker(prPickNames(d.prs, review), review, f);
  if ($("prs-search").value !== f.q) $("prs-search").value = f.q;
  const shown = filterPrs(d.prs, f.q, f.who, review);
  const filtered = shown.length !== d.prs.length;
  $("prs-search").classList.toggle("active", !!f.q.trim());
  $("prs-who").classList.toggle("active", !!f.who);
  const heading = review ? "Waiting for your review" : "Your open PRs";
  const count = !d.prs.length ? "" : filtered ? ` (${shown.length} of ${d.prs.length})` : ` (${d.prs.length})`;
  $("prs-title").textContent = heading + count;
  const copyBox = $("prs-copy");
  copyBox.replaceChildren();
  if (shown.length) copyBox.append(copyButton(() => prsText({ ...d, prs: shown }, review), "list", "Copy list"));
  const body = $("prs-body");
  body.replaceChildren();
  if (!shown.length) {
    const tr = el("tr");
    let text;
    if (d.prs.length) text = f.who && !f.q.trim() ? `Nothing waiting on ${f.who}.` : "No PRs match the search.";
    else text = !d.sources.length ? "Nothing fetched yet." : review ? "Nobody is waiting on your review. Nice." : "No open PRs or MRs. Nice.";
    const td = el("td", "empty-state", text);
    td.colSpan = 7;
    tr.append(td);
    body.append(tr);
    return;
  }
  for (const p of shown) {
    const tr = el("tr", "person pr-row");
    const days = (Date.now() - new Date(p.opened_at).getTime()) / 86400e3;
    tr.append(el("td", "pr-age" + (days >= 7 ? " old" : ""), ageText(p.opened_at)));
    const ciTd = el("td", "pr-status");
    ciTd.append(el("span", "badge ci " + (p.ci || "none"), p.ci ? (CI_TEXT[p.ci] || p.ci) : "none"));
    tr.append(ciTd);
    tr.append(el("td", "muted pr-repo", `${p.repo.split("/").pop()} #${p.number}`));
    // The review state rides along under the title, to keep the table narrow.
    const titleTd = el("td", "pr-title");
    const name = el("div", "pr-name", p.title);
    name.title = p.title;
    titleTd.append(name);
    const tags = el("div", "pr-tags");
    tags.append(el("span", "badge review " + p.review_state, reviewText(p)));
    if (p.draft) tags.append(el("span", "badge", "draft"));
    titleTd.append(tags);
    tr.append(titleTd);
    let waitTd;
    if (review) {
      waitTd = el("td", "pr-wait waits", p.author || "?");
      if (p.author) waitTd.title = p.author + " waits on your review";
    } else {
      waitTd = el("td", "pr-wait" + (p.waiting_on.length ? " waits" : " muted"), p.waiting_on.length ? p.waiting_on.join(", ") : "nobody");
      if (p.waiting_on.length) waitTd.title = p.waiting_on.join(", ");
    }
    tr.append(waitTd);
    const cpTd = el("td");
    cpTd.append(copyButton(() => p.url, "link"));
    tr.append(cpTd);
    const opened = new Date(p.opened_at).toLocaleString();
    tr.title = `${p.repo}#${p.number}\n${p.title}\nOpened ${opened}${review && p.author ? " by " + p.author : ""}${p.approved_by.length ? "\nApproved by " + joinNames(p.approved_by) : ""}\n${p.url}`;
    tr.addEventListener("click", () => openUrl(p.url));
    body.append(tr);
  }
}

function prsFilterState() {
  return state.prsFilter[state.tab === "nya" ? "review" : "mine"];
}

// The reviewer picker (the author picker on NYA). Its options are rebuilt
// only when the names change, so the 60 second reread leaves an open list
// alone. A picked name that is no longer in the list falls back to All.
let prsPickerKey = null;
function fillPrsPicker(names, review, f) {
  const sel = $("prs-who");
  if (f.who && !names.some((n) => n.toLowerCase() === f.who.toLowerCase())) f.who = "";
  const key = JSON.stringify([review, names]);
  if (key !== prsPickerKey) {
    prsPickerKey = key;
    sel.replaceChildren();
    const all = el("option", null, review ? "All authors" : "All reviewers");
    all.value = "";
    sel.append(all);
    for (const n of names) {
      const o = el("option", null, n);
      o.value = n;
      sel.append(o);
    }
    sel.title = review ? "Show only the PRs by this author" : "Show only the PRs waiting on this reviewer";
  }
  sel.value = f.who;
}

// Check now asks GitHub and GitLab right away. A fetch takes a few calls
// per PR, so the list is reread every 2 seconds until every host shows a
// fetch that started after the click, and the button says so meanwhile.
let prsChecking = false;
async function checkPrsNow() {
  if (prsChecking) return;
  const tauri = window.__TAURI__;
  if (!tauri || !tauri.core) return;
  prsChecking = true;
  const btn = $("prs-poll");
  btn.textContent = "Fetching from GitHub…";
  btn.disabled = true;
  const since = new Date().toISOString();
  await tauri.core.invoke("poll_my_prs_now");
  // Hundreds of PRs take a few calls each, so allow a few minutes.
  const deadline = Date.now() + 600000;
  while (Date.now() < deadline) {
    await new Promise((r) => setTimeout(r, 2000));
    try {
      const d = await tauri.core.invoke(state.tab === "nya" ? "review_prs" : "my_prs");
      const done = d.sources.length && d.sources.every((s) => s.last_polled_at && s.last_polled_at >= since);
      if (done) break;
    } catch (e) { /* the next reread shows the error */ }
  }
  btn.textContent = "Check now";
  btn.disabled = false;
  prsChecking = false;
  refresh();
}

// --- clock and wiring -----------------------------------------------------------

// My PRs and NYA only change when GitHub or GitLab is asked, at the daily
// hour or on Check now, so those tabs show when that was, not the reread.
function isPrTab() {
  return state.tab === "prs" || state.tab === "nya";
}

function tick() {
  showJargon();
  const u = $("updated");
  if (isPrTab()) {
    const polled = state.prs && state.prs.sources.map((s) => s.last_polled_at).filter(Boolean).sort().pop();
    u.textContent = polled ? "fetched " + ago(polled) : "";
    return;
  }
  if (!state.lastOk) { u.textContent = ""; return; }
  const s = Math.round((Date.now() - state.lastOk) / 1000);
  u.textContent = s < 2 ? "updated just now" : `updated ${s}s ago`;
}

// --- status bar -------------------------------------------------------------

const DAY_SHORT = { mon: "Mon", tue: "Tue", wed: "Wed", thu: "Thu", fri: "Fri", sat: "Sat", sun: "Sun" };
const DAY_ORDER = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];

// "working hours only, mon tue wed thu fri 09:00 to 18:00 America/..." becomes
// "Mon-Fri 9-18". The time zone is left out of the bar; the hover has it all.
function shortBasis(basis) {
  const m = /^working hours only, ([a-z ]+?) (\d\d):(\d\d) to (\d\d):(\d\d)/.exec(basis || "");
  if (!m) {
    if (/^wall clock/.test(basis || "")) return "wall clock";
    if (/^working hours only/.test(basis || "")) return "working hours";
    return basis || "";
  }
  const days = m[1].split(" ").filter((d) => DAY_SHORT[d]);
  const idx = days.map((d) => DAY_ORDER.indexOf(d));
  const runs = [];
  idx.forEach((i) => {
    const last = runs[runs.length - 1];
    if (last && i === last[1] + 1) last[1] = i; else runs.push([i, i]);
  });
  const dayText = runs.map(([a, b]) => {
    const A = DAY_SHORT[DAY_ORDER[a]], B = DAY_SHORT[DAY_ORDER[b]];
    return a === b ? A : b === a + 1 ? A + " " + B : A + "-" + B;
  }).join(" ");
  const t = (h, mm) => String(Number(h)) + (mm === "00" ? "" : ":" + mm);
  return `${dayText} ${t(m[2], m[3])}-${t(m[4], m[5])}`;
}

function setBasis(basis, short, full) {
  const box = $("basis");
  box.replaceChildren(clockIcon(), document.createTextNode(short || shortBasis(basis)));
  box.title = full || "Times count " + basis;
}

function clockIcon() {
  const svg = document.createElementNS(SVG_NS, "svg");
  svg.setAttribute("viewBox", "0 0 16 16");
  svg.setAttribute("width", "11");
  svg.setAttribute("height", "11");
  svg.setAttribute("class", "clock");
  svg.setAttribute("aria-hidden", "true");
  const c = document.createElementNS(SVG_NS, "circle");
  c.setAttribute("cx", "8"); c.setAttribute("cy", "8"); c.setAttribute("r", "6.5");
  const h = document.createElementNS(SVG_NS, "path");
  h.setAttribute("d", "M8 4.5V8l2.5 1.5");
  for (const n of [c, h]) {
    n.setAttribute("fill", "none"); n.setAttribute("stroke", "currentColor");
    n.setAttribute("stroke-width", "1.5"); n.setAttribute("stroke-linecap", "round");
    svg.append(n);
  }
  return svg;
}

// Corporate jargon of the hour (list in jargon.js). Only the phrase sits in
// the bar; hovering it opens a card above with the meaning, when to use it
// and an example.
let jargonShown = null;
function showJargon() {
  if (typeof jargonFor !== "function") return;
  const j = jargonFor(new Date());
  if (j === jargonShown) return;
  jargonShown = j;
  const [phrase, meaning, when, example] = j;
  $("jargon-text").textContent = phrase;
  const pop = $("jargon-pop");
  pop.replaceChildren(
    el("div", "jp-phrase", phrase),
    el("div", "jp-meaning", meaning),
    el("div", "jp-when", "When: " + when),
    el("div", "jp-example", "\u201c" + example + "\u201d"),
  );
  const foot = el("div", "jp-foot");
  foot.append(copyButton(() => example, "example", "Copy example"), el("span", "jp-hint", "or click the phrase"));
  pop.append(foot);
}

// Clicking the phrase in the bar copies its example sentence, ready to paste
// into a chat, and shows "Copied" in its place for a moment.
async function copyJargonExample() {
  if (!jargonShown) return;
  const text = $("jargon-text");
  try {
    await copyText(jargonShown[3]);
    text.textContent = "Copied";
    text.classList.add("copied");
  } catch (err) {
    text.textContent = "Could not copy";
  }
  setTimeout(() => {
    text.classList.remove("copied");
    if (jargonShown) text.textContent = jargonShown[0];
  }, 1200);
}

// --- repo feed ----------------------------------------------------------------

const feedState = { seen: new Set(), first: true, data: null };

async function fetchFeed() {
  const tauri = window.__TAURI__;
  if (tauri && tauri.core) return tauri.core.invoke("repo_feed");
  return demoFeed();
}

// Pinned (the default): the feed stays at the right edge and the threads
// scroll sideways under it. Unpinned: the feed sits after the last thread
// and scrolls with them.
function feedPinned() {
  return localStorage.getItem("gc.feedPinned") !== "0";
}

function applyFeedPin() {
  document.querySelector(".content").classList.toggle("feed-unpinned", !feedPinned());
}

async function refreshFeed() {
  try {
    feedState.data = await fetchFeed();
    renderFeed();
  } catch (e) {
    $("feed-status").textContent = "Could not read the feed: " + (e && e.message ? e.message : String(e));
  }
}

function ago(iso) {
  const s = Math.max(0, (Date.now() - new Date(iso).getTime()) / 1000);
  if (s < 90) return "just now";
  const m = Math.round(s / 60);
  if (m < 60) return `${m}m ago`;
  const h = Math.round(m / 60);
  if (h < 36) return `${h}h ago`;
  return `${Math.round(h / 24)}d ago`;
}

function renderFeed() {
  const f = feedState.data;
  if (!f) return;
  const list = $("feed-list");
  const nearBottom = list.scrollHeight - list.scrollTop - list.clientHeight < 40;
  const status = $("feed-status");
  status.replaceChildren();
  if (!f.repos.length) {
    status.append(el("div", "feed-empty", 'No repos yet. Tell Claude Code, for example: "Watch https://github.com/org/repo in Green Chains".'));
  } else {
    const polled = f.repos.map((r) => r.last_polled_at).filter(Boolean).sort().pop();
    // Hovering "N repos" lists every repo the feed watches.
    const line = el("div", "muted");
    const count = el("span", "repos-count");
    count.append(el("span", "repos-label", `${f.repos.length} repo${f.repos.length === 1 ? "" : "s"}`));
    const pop = el("div", "repos-pop");
    pop.setAttribute("role", "tooltip");
    pop.append(el("div", "repos-pop-head", "Watched repos"));
    for (const r of [...f.repos].sort((a, b) => a.path.localeCompare(b.path))) {
      pop.append(el("div", "repos-pop-row", (r.base_url || "").replace(/\/+$/, "") + "/" + r.path));
    }
    count.append(pop);
    line.append(count, document.createTextNode(` · every ${f.poll_minutes} min${polled ? " · checked " + ago(polled) : " · not checked yet"}`));
    status.append(line);
    for (const r of f.repos) {
      if (r.last_error) status.append(el("div", "feed-error", `${r.path}: ${r.last_error}`));
    }
  }
  list.replaceChildren();
  for (const e of f.events) {
    const item = el("div", "feed-item");
    if (!feedState.first && !feedState.seen.has(e.id)) item.classList.add("fresh");
    feedState.seen.add(e.id);
    const top = el("div", "feed-top");
    top.append(el("span", "feed-repo", e.repo.split("/").pop()), el("span", "feed-time", ago(e.happened_at)));
    item.append(top);
    item.append(el("div", "feed-title", e.title));
    const who = el("div", "feed-who");
    if (e.kind === "push") {
      who.append(el("span", "badge self", "direct push"), document.createTextNode(" " + (e.author || "someone")));
    } else {
      who.append(document.createTextNode(e.author || "?"));
      if (e.merged_by && e.merged_by !== e.author) who.append(document.createTextNode(" → merged by " + e.merged_by));
      if (e.self_merged) who.append(el("span", "badge self", "self-merged"));
    }
    const cp = copyButton(() => e.url, "link");
    cp.classList.add("feed-copy");
    who.append(cp);
    item.append(who);
    item.title = `${e.repo}\n${e.title}\n${e.url}`;
    item.addEventListener("click", () => openUrl(e.url));
    list.append(item);
  }
  feedState.first = false;
  if (nearBottom) list.scrollTop = list.scrollHeight;
}

// Keep awake: the unlabeled box at the left of the status bar. Shown only
// where the app can keep the computer awake (macOS for now). The app keeps
// the state in the settings table, so the box starts as it was left.
function setupKeepAwake() {
  const box = $("keep-awake");
  const tauri = window.__TAURI__;
  if (!tauri || !tauri.core) return;
  tauri.core.invoke("keep_awake_state").then((k) => {
    if (!k.supported) return;
    box.checked = k.on;
    box.hidden = false;
  }).catch(() => {});
  box.addEventListener("change", () => {
    const want = box.checked;
    tauri.core.invoke("set_keep_awake", { on: want })
      .then((k) => { box.checked = k.on; })
      .catch((e) => { box.title = `Could not save the keep awake setting: ${e}`; });
  });
}

// Theme picker in the top bar. theme.js has already applied the saved
// choice before the first paint; this only wires the select to it.
function setupTheme() {
  const select = $("theme");
  if (!window.gcTheme) { $("theme-box").hidden = true; return; }
  select.value = window.gcTheme.get();
  select.addEventListener("change", () => window.gcTheme.set(select.value));
}

function start() {
  setupKeepAwake();
  setupTheme();
  const box = $("show-closed");
  box.checked = state.includeClosed;
  box.addEventListener("change", () => {
    state.includeClosed = box.checked;
    localStorage.setItem("gc.showClosed", box.checked ? "1" : "0");
    refresh();
  });
  $("tab-threads").addEventListener("click", () => setTab("threads"));
  $("tab-people").addEventListener("click", () => setTab("people"));
  $("tab-dashboard").addEventListener("click", () => setTab("dashboard"));
  $("tab-prs").addEventListener("click", () => setTab("prs"));
  $("tab-nya").addEventListener("click", () => setTab("nya"));
  $("prs-search").addEventListener("input", (e) => {
    prsFilterState().q = e.target.value;
    renderMyPrs();
  });
  $("prs-search").addEventListener("keydown", (e) => {
    if (e.key === "Escape" && e.target.value) {
      e.target.value = "";
      prsFilterState().q = "";
      renderMyPrs();
    }
  });
  $("prs-who").addEventListener("change", (e) => {
    prsFilterState().who = e.target.value;
    renderMyPrs();
  });
  // Cmd+F or Ctrl+F jumps to the search box on My PRs and NYA.
  document.addEventListener("keydown", (e) => {
    if (isPrTab() && (e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "f") {
      e.preventDefault();
      $("prs-search").focus();
      $("prs-search").select();
    }
  });
  $("tab-report").addEventListener("click", () => setTab("report"));
  $("report-more").addEventListener("click", () => {
    state.reportDays = Math.min(366, state.reportDays + REPORT_STEP_DAYS);
    refresh();
  });
  $("prs-poll").addEventListener("click", checkPrsNow);
  const period = $("period");
  period.value = state.period;
  period.addEventListener("change", () => {
    state.period = period.value;
    localStorage.setItem("gc.period", period.value);
    refresh();
  });
  $("feed-poll").addEventListener("click", () => {
    const tauri = window.__TAURI__;
    if (tauri && tauri.core) tauri.core.invoke("poll_repos_now");
    $("feed-poll").textContent = "Checking…";
    setTimeout(() => { $("feed-poll").textContent = "Check now"; refreshFeed(); }, 8000);
  });
  const pin = $("feed-pin");
  pin.checked = feedPinned();
  applyFeedPin();
  pin.addEventListener("change", () => {
    localStorage.setItem("gc.feedPinned", pin.checked ? "1" : "0");
    applyFeedPin();
  });
  refreshFeed();
  setInterval(() => { if (!document.hidden) refreshFeed(); }, 10000);
  $("jargon-text").addEventListener("click", copyJargonExample);
  $("jargon-text").title = "Click to copy the example sentence";
  $("detail-close").addEventListener("click", () => { state.selected = null; render(); });
  document.addEventListener("keydown", (e) => {
    if (e.key === "Escape" && state.selected) { state.selected = null; render(); }
  });
  setTab(state.tab);
  // The 3 second reread is for the threads board. My PRs and NYA reread the
  // database once a minute to pick up the daily fetch; neither calls GitHub.
  setInterval(() => { if (!document.hidden && !isPrTab()) refresh(); }, REFRESH_MS);
  setInterval(() => { if (!document.hidden && isPrTab()) refresh(); }, 60000);
  setInterval(tick, 1000);
}

// --- sample data for the browser preview ----------------------------------------

function demoMyPrs() {
  const at = (h) => new Date(Date.now() - h * 3600e3).toISOString();
  const pr = (n, repo, title, h, review_state, extra) => Object.assign({
    host: "github", repo, repo_url: "https://github.com/" + repo, number: n, title,
    url: `https://github.com/${repo}/pull/${n}`, draft: false, opened_at: at(h), review_state,
    approved_by: [], changes_by: [], waiting_on: [],
  }, extra);
  return Promise.resolve({
    kind: "mine",
    poll_hour: 11,
    sources: [{ host: "github", base_url: "https://github.com", login: "you", last_polled_at: at(3) },
              { host: "gitlab", base_url: "https://gitlab.acme.io", last_polled_at: at(3), last_error: "HTTP 401 (no access: set GITLAB_TOKEN or run glab auth login)" }],
    prs: [
      pr(118, "acme/infra", "Rotate RDS certs", 24 * 16, "waiting", { waiting_on: ["dana", "team platform"], ci: "success" }),
      pr(131, "acme/infra", "Raise HPA max replicas", 24 * 4, "changes_requested", { changes_by: ["alex"], ci: "failure" }),
      pr(57, "acme/observability", "Alert on vLLM queue depth", 20, "approved", { approved_by: ["olga"], ci: "pending" }),
      pr(12, "acme/airflow-dags", "Retry policy for MLflow sync", 5, "none", { draft: true }),
    ],
  });
}

function demoReviewPrs() {
  const at = (h) => new Date(Date.now() - h * 3600e3).toISOString();
  const pr = (n, repo, title, h, author, review_state, extra) => Object.assign({
    host: "github", repo, repo_url: "https://github.com/" + repo, number: n, title, author,
    url: `https://github.com/${repo}/pull/${n}`, draft: false, opened_at: at(h), review_state,
    approved_by: [], changes_by: [], waiting_on: ["you"],
  }, extra);
  return Promise.resolve({
    kind: "review",
    poll_hour: 11,
    sources: [{ host: "github", base_url: "https://github.com", login: "you", last_polled_at: at(3) }],
    prs: [
      pr(204, "acme/infra", "Move Karpenter to the platform node pool", 24 * 9, "dana", "waiting", { ci: "success" }),
      pr(88, "acme/airflow-dags", "Daily backfill for the feature store", 24 * 2, "max", "approved", { approved_by: ["olga"], ci: "failure" }),
      pr(19, "acme/observability", "Dashboards for GPU memory", 6, "alex", "waiting", { ci: "pending" }),
    ],
  });
}

function demoFeed() {
  const at = (h) => new Date(Date.now() - h * 3600e3).toISOString();
  const ev = (id, repo, kind, title, author, by, h) => ({
    id, repo, repo_url: "https://github.com/" + repo, host: "github", kind, title, author, merged_by: by,
    self_merged: kind === "push" || author === by, url: "https://github.com/" + repo + "/pull/" + id, happened_at: at(h),
  });
  return Promise.resolve({
    poll_minutes: 30,
    repos: [{ id: 1, host: "github", base_url: "https://github.com", path: "acme/infra", last_polled_at: at(0.2) },
            { id: 2, host: "gitlab", base_url: "https://gitlab.acme.io", path: "platform/terraform", last_polled_at: at(0.2), last_error: "HTTP 401 (no access: set GITLAB_TOKEN or run glab auth login)" }],
    events: [
      ev(1, "acme/infra", "merge", "Bump EKS to 1.31", "alex", "dana", 14),
      ev(2, "acme/infra", "merge", "Raise HPA max replicas", "max", "max", 9),
      ev(3, "acme/observability", "push", "Hotfix alert threshold", "olga", "olga", 3),
      ev(4, "acme/infra", "merge", "Rotate RDS certs", "dana", "alex", 1),
    ],
  });
}

function demoStats(days) {
  const w = (tt, bt, h, open) => ({
    thread_id: 1, thread_title: tt, bead_id: 3, bead_title: bt, started_at: new Date(Date.now() - h * 7200e3).toISOString(),
    ended_at: open ? undefined : new Date().toISOString(), open, duration: `${h}h`, hours: h, duration_wall: `${h * 2}h`, hours_wall: h * 2,
  });
  const p = (name, total, waits, open, beads) => ({
    name, waits, open_waits: open, threads: waits, total: `${total}h`, total_hours: total,
    average: `${Math.round(total / waits)}h`, average_hours: total / waits, longest: `${beads[0].hours}h`, longest_hours: beads[0].hours,
    longest_wait: { thread_id: 1, thread_title: beads[0].thread_title, bead_title: beads[0].bead_title, open: beads[0].open },
    total_wall: `${total * 2}h`, total_hours_wall: total * 2, beads,
  });
  return Promise.resolve({
    time_basis: "working hours only (sample)", days, people: [
      p("marta", 31, 4, 1, [w("Bump EKS to 1.31", "Management approval", 14, true), w("Rotate RDS certs", "Approval", 9, false)]),
      p("alex", 12, 5, 0, [w("Grafana access", "Peer review", 5, false)]),
      p("ciso", 6, 1, 1, [w("Grafana access for data team", "Ask CISO", 6, true)]),
    ],
  });
}

function demoDashboard(days) {
  const iso = (h) => new Date(Date.now() - h * 3600e3).toISOString();
  const monday = (h) => { const d = new Date(Date.now() - h * 3600e3); d.setDate(d.getDate() - ((d.getDay() + 6) % 7)); return d.toISOString().slice(0, 10); };
  const it = (id, title, category, area, h, res) => ({ thread_id: id, title, category, area, created_at: iso(h + 30), closed_at: h == null ? undefined : iso(h), resolution: res, took: "6h", took_hours: 6 });
  const improvements = [
    it(21, "Argo CD sync waves for platform apps", "improvement", "kubernetes/argocd", 20, "Rollouts no longer race on CRDs"),
    it(22, "HPA on ingress controllers", "improvement", "kubernetes/ingress", 120, "Ingress scales on load"),
    it(23, "Wiz policy for public buckets", "improvement", "security", 200, "New buckets checked in CI"),
    it(24, "Terragrunt module for RDS", "improvement", "terraform", 300),
  ];
  const toil = [it(25, "Grant Grafana access", "toil", "observability", 50), it(26, "Bump ingress chart", "toil", "kubernetes/ingress", 70), it(27, "Rotate RDS certs", "toil", "aws/rds", 400)];
  return Promise.resolve({
    time_basis: "working hours only (sample)", days,
    totals: { done: 8, improvements: 4, toil: 3, uncategorized: 1, dropped: 1, improvement_share: 57, areas_improved: 4, in_progress: 1 },
    areas: [
      { area: "kubernetes", improvements: 2, toil: 1, uncategorized: 0, in_progress: 1, parts: [{ area: "kubernetes/ingress", improvements: 1, toil: 1, uncategorized: 0 }, { area: "kubernetes/argocd", improvements: 1, toil: 0, uncategorized: 0 }] },
      { area: "security", improvements: 1, toil: 0, uncategorized: 0, in_progress: 0 },
      { area: "terraform", improvements: 1, toil: 0, uncategorized: 0, in_progress: 0 },
      { area: "aws", improvements: 0, toil: 1, uncategorized: 0, in_progress: 0, parts: [{ area: "aws/rds", improvements: 0, toil: 1, uncategorized: 0 }] },
      { area: "observability", improvements: 0, toil: 1, uncategorized: 0, in_progress: 0 },
      { area: "no area", improvements: 0, toil: 0, uncategorized: 1, in_progress: 0 },
    ],
    weeks: [
      { start: monday(400), improvements: 0, toil: 1, uncategorized: 0 },
      { start: monday(300), improvements: 1, toil: 0, uncategorized: 1 },
      { start: monday(170), improvements: 2, toil: 0, uncategorized: 0 },
      { start: monday(40), improvements: 1, toil: 2, uncategorized: 0 },
    ],
    improvements, toil,
    uncategorized: [it(28, "Old ticket", null, null, 310)],
    in_progress: [it(29, "Karpenter for GPU nodes", "improvement", "kubernetes/karpenter", null)],
  });
}

function demoReport(days) {
  const at = (dayBack, h, m) => { const d = new Date(); d.setDate(d.getDate() - dayBack); d.setHours(h, m, 0, 0); return d; };
  const hm = (d) => d.toTimeString().slice(0, 5);
  const bead = (id, title, d, links) => ({ bead_id: id, title, ended_at: d.toISOString(), time: hm(d), links: links || [] });
  const day = (back, threads, merges) => {
    const d = at(back, 12, 0);
    const totals = {
      threads_finished: threads.filter((t) => t.finished).length,
      beads_done: threads.reduce((n, t) => n + t.beads.length, 0),
      merges: merges.filter((m) => m.kind === "merge").length,
      pushes: merges.filter((m) => m.kind === "push").length,
    };
    const label = d.toLocaleDateString("en-GB", { weekday: "short", day: "numeric", month: "short", year: "numeric" }).replace(",", "");
    return { date: d.toISOString().slice(0, 10), label, totals, threads, merges, text: `Done on ${label}` };
  };
  const pr = (n) => [{ kind: "mr", url: `https://gitlab.example.com/infra/eks/-/merge_requests/${n}`, label: `!${n}` }];
  const days_ = [
    day(0, [
      { thread_id: 3, title: "Bump EKS to 1.31", area: "kubernetes", category: "toil", finished: true, resolution: "Applied in prod", last_at: "16:40",
        beads: [bead(31, "Merge MR", at(0, 11, 5), pr(412)), bead(32, "Apply to prod", at(0, 16, 40))] },
      { thread_id: 4, title: "Karpenter for GPU nodes", area: "kubernetes/karpenter", category: "improvement", finished: false, last_at: "10:20",
        beads: [bead(41, "Open MR", at(0, 10, 20), pr(418))] },
    ], [{ kind: "merge", repo: "infra/terraform-modules", title: "Tag RDS snapshots", url: "https://gitlab.example.com/infra/terraform-modules/-/merge_requests/77", time: "14:02", self_merged: false }]),
    day(1, [
      { thread_id: 5, title: "Grant Grafana access", area: "observability", category: "toil", finished: true, resolution: "Access granted", last_at: "09:45",
        beads: [bead(51, "Add to group", at(1, 9, 45))] },
    ], []),
  ];
  return Promise.resolve({ time_zone: "sample", from: "", to: "", totals: {}, days: days_, text: days_.map((d) => d.text).join("\n\n") });
}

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
        refs: [{ id: 1, kind: "pr", url: "https://example.com/pr/42", label: "PR 42", summary: "Bumps the EKS cluster from 1.30 to 1.31" }],
        notes: "Pinged in Slack twice, ticket https://example.com/browse/OPS-42",
      }),
    ], { category: "toil", area: "kubernetes/eks", slack_url: "https://example.slack.com/archives/C1/p1", waited: "8h", waited_wall: "20h", waiting_on: ["marta"], due_at: new Date(Date.now() + 5 * 3600e3).toISOString(),
         suggested_next_stages: [{ position: 4, key: "apply", name: "Apply to prod" }] }),
    th(2, "Wiz: public S3 bucket", "security", "wiz", [
      bead(4, 1, "Triage", "done", 30, 28),
      bead(5, 2, "Fix bucket policy", "active", 28, null),
    ], { category: "improvement", area: "security", waited: "11h", waited_wall: "28h" }),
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
    ], { status: "done", closed_at: iso(70), age: "9h", age_wall: "1d 6h", resolution: "Merged and applied in prod" }));
  }
  return Promise.resolve({
    missed_deadlines: [{ id: 9, title: "Old ticket", status: "done", source: "ticket" }, { id: 10, title: "Wiz finding", status: "open", source: "wiz" }],
    generated_at: new Date().toISOString(), time_basis: "working hours only (sample)",
    open: 4, limit: 7, slots_left: 3, include_closed: includeClosed, threads,
  });
}

start();
