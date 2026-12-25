// Two collection runs compared on the run timeline, the one place two runs
// are compared: the device, link and route changes with their counts, the
// facts the backend returns grouped by device and then table with each
// column before and after and the command each side was read from, and the
// same in the Markdown and CSV exports. "What changed since it last worked"
// is asked there too, of the backend. The run timeline says, on each run's
// row, which intents changed verdict against the run before it, and opens
// the intent checks on that run with the change in focus. Stubbed backend.
// Invented names and documentation addresses.
import { chromium, settle } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const project = {
  meta: { id: "timetravel", name: "Time travel", customer: "", site: "", ticket: "", engineer: "", description: "", createdAt: NOW, updatedAt: NOW, archived: false },
  documentVersion: 1,
  document: { nodes: [], edges: [], probes: [], canvas: {}, assertions: { version: 1, assertions: [{ id: "a-trunk", kind: "trunk_ends_agree" }, { id: "a-duplex", kind: "no_half_duplex", name: "No half duplex" }] } },
};
const runs = [
  { id: "col-1", projectId: "timetravel", seed: "192.0.2.10", startedMs: NOW, finishedMs: NOW + 9000, status: "finished", planOnly: false, diagnosticDir: null, source: "live", devices: 2 },
  { id: "col-0", projectId: "timetravel", seed: "192.0.2.10", startedMs: NOW - 86400000, finishedMs: NOW - 86391000, status: "finished", planOnly: false, diagnosticDir: null, source: "live", devices: 2 },
];
const detail = { run: runs[0], devices: [], log: [], tables: [] };
// What run_diff answers for col-0 → col-1: one link gone and, underneath
// it, the trunk that stopped carrying VLAN 30, each fact with the command
// it was read from where the run kept one, and a device col-1 did not visit.
const cite = (device, command, at) => ({ run: "col-1", deviceId: device, command, seq: 3, at });
const mk = (id, startedMs, over = {}) => ({ id, startedMs, finishedMs: startedMs + 9000, status: "finished", source: "live", planOnly: false, devices: 2, mark: null, changes: null, ...over });
const tl = {
  runs: [
    mk("col-1", NOW, { changes: { previous: "col-0", counts: [{ kind: "link", new: 0, lost: 1, changed: 0 }], facts: { changed: 2 } } }),
    mk("col-0", NOW - 86400000, { mark: { knownGood: true, pinned: false, note: "", markedAt: NOW } }),
    // Two devices it has something from: one read to its end, one that
    // answered and then failed; and one the run was stopped on.
    mk("col-x", NOW - 2 * 86400000, { devices: 3, read: 1, failed: 1, stopped: 1 }),
    // Stopped with its one address failed: a login refused, say.
    mk("col-c", NOW - 3 * 86400000, { status: "cancelled", devices: 0, read: 0, failed: 1 }),
  ],
  pinned: 0, maxPinned: 20, keptRuns: 10,
};
const sourced = {
  before: { id: "col-0", source: "live", atKind: "reply" }, after: { id: "col-1", source: "live", atKind: "reply" }, citedTo: "command",
  changes: [
    { kind: "link", change: "lost", subject: "SW-A Po13 — SW-B Po13", before: "cdp, confidence 1.0", after: "" },
  ],
  counts: [
    { kind: "device", new: 0, lost: 0, changed: 0 }, { kind: "link", new: 0, lost: 1, changed: 0 }, { kind: "neighbor", new: 0, lost: 0, changed: 0 },
    { kind: "routing_neighbor", new: 0, lost: 0, changed: 0 }, { kind: "route", new: 0, lost: 0, changed: 0 }, { kind: "overlay", new: 0, lost: 0, changed: 0 },
  ],
  notVisited: [{ device: "SW-C", run: "col-1", side: "after", address: "192.0.2.12", reason: "not reached" }], coverage: [], withheld: [],
  facts: [
    { device: "SW-B", table: "interface", key: "Gi1/0/3", change: "changed", columns: [{ column: "oper", before: "up", after: "down" }], beforeCite: [], afterCite: [] },
    { device: "SW-A", table: "trunk", key: "Po13", change: "changed", columns: [{ column: "allowed_vlans", before: "10,20,30,99", after: "10,20,99" }],
      beforeCite: [cite("SW-A", "show interfaces trunk", NOW - 86400000)], afterCite: [cite("SW-A", "show interfaces trunk", NOW)] },
    { device: "SW-A", table: "arp", key: "192.0.2.50", change: "lost", columns: [{ column: "mac", before: "0000.5e00.5301", after: "" }, { column: "interface", before: "Vlan30", after: "" }], beforeCite: [], afterCite: [] },
  ],
};

// What what_changed answers for col-1: compared with col-0, the newest
// earlier run marked as working, which the backend chose and names. The
// answer is cut short (one of three shown), as a long one is.
const hcite = (device, command, at) => ({ device, command, at, when: new Date(at).toISOString().replace("T", " ").slice(0, 19) + " UTC" });
const sinceWorked = {
  op: "what_changed",
  before: { run: "col-0", source: "live", started: "2025-08-23 01:46:40 UTC", times: "Corelens's clock when each reply arrived", chosen: "knownGood", note: "" },
  after: { run: "col-1", source: "live", started: "2025-08-24 01:46:40 UTC", times: "Corelens's clock when each reply arrived" },
  scope: "all", citedTo: "command", counts: [], notVisited: [{ device: "SW-C", run: "col-1", side: "after", address: "192.0.2.12", reason: "not reached" }], coverage: [], withheld: [], shown: 1, total: 3,
  more: "2 more facts and changes are not shown; name a device or a table to see them.",
  groups: [{ rank: "all", label: "Every device either run collected", devices: [], changes: [], facts: [
    { device: "SW-A", table: "trunk", key: "Po13", change: "changed", columns: [{ column: "allowed_vlans", before: "10,20,30,99", after: "10,20,99" }, { column: "_cmd", before: "show interfaces trunk", after: "show interface trunk" }], before: [hcite("SW-A", "show interfaces trunk", NOW - 86400000)], after: [hcite("SW-A", "show interfaces trunk", NOW)] },
  ] }],
};

// The chat as the backend reports it: off to begin with (not agreed to),
// switched by the test through window.__ai.
const aiReady = { chatEnabled: true, provider: "ollama", models: { anthropic: "", openai: "", ollama: "qwen3", snowflake: "" }, openaiBaseUrl: "https://api.openai.com/v1", openaiStyle: "responses", ollamaBaseUrl: "http://localhost:11434", maxToolCalls: 10, toolOutputChars: 8000, chatRetentionDays: 30, auditRetentionDays: 90, proposalTimeoutMinutes: 10, keys: {}, agreed: true };

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1600, height: 1000 } });
const advanced = async () => {
  const d = page.locator("details.cv-discover-advanced");
  if (!(await d.evaluate((el) => el.open))) { await d.locator("summary").click(); await settle(page); }
};
await page.addInitScript(({ p, r, d, tl, sd, sw, ai }) => {
  const callbacks = {};
  window.__ai = { ...ai, agreed: false };
  let next = 1;
  window.__calls = [];
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback(cb) { const id = next++; callbacks[id] = cb; return id; },
    invoke(cmd, args = {}) {
      window.__calls.push({ cmd, args });
      if (cmd === "plugin:event|listen") { (window.__listeners ??= {})[args.event] = callbacks[args.handler]; return Promise.resolve(next++); }
      // A count that goes on until it is let go.
      if (cmd === "run_timeline" && window.__holdTimeline) return new Promise((resolve) => { window.__releaseTimeline = () => resolve(tl); });
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "load_project") return Promise.resolve({ meta, document_version: p.documentVersion, document: p.document });
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1" });
      if (cmd === "list_collection_runs") return Promise.resolve(r);
      if (cmd === "collection_run") return Promise.resolve(d);
      if (cmd === "run_timeline") return Promise.resolve(tl);
      // `__longValues`: the same comparison with values far too long for one line.
      if (cmd === "run_diff" && window.__longValues) {
        const long = Array.from({ length: 60 }, (_, i) => `${100 + i * 7}-${103 + i * 7}`).join(",");
        return Promise.resolve({
          ...sd,
          changes: sd.changes.map((c, i) => (i === 0 ? { ...c, before: `cdp ${long}` } : c)),
          facts: sd.facts.map((f) => (f.table === "trunk" ? { ...f, columns: f.columns.map((c) => ({ ...c, before: long })) } : f)),
        });
      }
      if (cmd === "run_diff") return Promise.resolve(sd);
      // Only col-1 has an earlier run marked as working; the backend refuses the others.
      if (cmd === "what_changed") return args.runId === "col-1" ? Promise.resolve(sw) : Promise.reject("No run is marked as working; mark one or name it. Corelens does not guess which run was working.");
      if (cmd === "run_mark_set") return Promise.resolve(null);
      if (cmd === "ai_settings") return Promise.resolve(window.__ai);
      // The trunk check passes until col-1, where it fails; the duplex check always passes.
      if (cmd === "intent_evaluate") {
        const verdict = (a, run) => (a.kind === "trunk_ends_agree" && run === "col-1"
          ? { id: a.id, kind: a.kind, run, verdict: "fail", failures: [{ device: "SW-A", says: "SW-A Po13 to SW-B Po13: VLAN 30 is allowed on SW-B's end only", cites: [] }] }
          : { id: a.id, kind: a.kind, run, verdict: "pass", says: "Holds.", evidence: [] });
        const results = args.assertions.assertions.map((a) => verdict(a, args.runId));
        const before = args.against ? args.assertions.assertions.map((a) => verdict(a, args.against)) : [];
        const transitions = before.length ? results.flatMap((r, i) => (r.verdict !== before[i].verdict ? [{ id: r.id, from: before[i].verdict, to: r.verdict }] : [])) : [];
        return Promise.resolve({ run: args.runId, source: "live", startedMs: 0, times: "Corelens's clock when the reply arrived", results, ...(args.against ? { against: args.against, transitions } : {}) });
      }
      if (cmd === "pick_export_target") return Promise.resolve({ token: "t-diff", path: `/tmp/${args.filename}` });
      return Promise.resolve([]);
    },
  };
}, { p: project, r: runs, d: detail, tl, sd: sourced, sw: sinceWorked, ai: aiReady });

page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);
await page.locator(".cv-project-open").first().click();
await settle(page);
await page.locator(".cv-panel .cv-tabs button", { hasText: "Discover devices" }).click();
await advanced();
await page.waitForSelector('[data-region="collect"]');
const region = page.locator('[data-region="collect"]');
// The run is chosen on the run timeline: the one place it can be.
const runButton = (id) => region.locator(`[data-region="run-timeline"] li[data-run="${id}"] .cv-timeline-run`);
await runButton("col-1").click();
// Two runs ticked on the timeline and compared there. The tab has no
// second comparison of its own.
const tlr = page.locator('[data-region="run-timeline"]');
await tlr.waitFor();
check("the tab compares two runs in one place, the run timeline", (await region.locator('[data-region="collect-diff"]').count()) === 0 && (await region.locator('[data-action="compare-picked"]').count()) === 1);
await tlr.locator('li[data-run="col-0"] input[type=checkbox]').check();
await tlr.locator('li[data-run="col-1"] input[type=checkbox]').check();
await tlr.locator("[data-action=compare-picked]").click();
const diff = tlr.locator('[data-region="run-timeline-diff"]');
await diff.waitFor();
const pairAsked = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "run_diff").at(-1)?.args ?? null);
check("the two ticked runs are compared earlier against later, by the one comparison the backend cites", pairAsked?.before === "col-0" && pairAsked.after === "col-1" && !(await page.evaluate(() => window.__calls.some((c) => c.cmd === "collection_diff"))), JSON.stringify(pairAsked));

const counts = (await diff.locator('[data-region="run-timeline-counts"]').textContent()) ?? "";
check("the counts add the table facts and the devices they are on", counts.includes("link: 0 new, 1 gone") && counts.includes("3 table facts on 2 devices") && !counts.includes("overlay"), counts);
const changeRows = diff.locator('[data-region="run-timeline-changes"] tbody tr');
check("each device, link or route change is a row, one that went marked", (await changeRows.count()) === 1 && ((await changeRows.first().getAttribute("class")) ?? "").includes("is-warning") && ((await changeRows.first().textContent()) ?? "").includes("link gone") && ((await changeRows.first().textContent()) ?? "").includes("SW-A Po13 — SW-B Po13"));
check("a device a run did not visit is named beside the counts, not counted as lost", ((await diff.locator('[data-region="run-timeline-notvisited"]').textContent()) ?? "").includes("SW-C"));

const facts = diff.locator('[data-region="run-timeline-facts"]');
const groups = facts.locator("details");
check("the facts are grouped by device, in order", (await groups.count()) === 2 && (await groups.nth(0).getAttribute("data-device")) === "SW-A" && (await groups.nth(1).getAttribute("data-device")) === "SW-B");
check("a device's summary counts its facts and tables", ((await groups.nth(0).locator("summary").textContent()) ?? "").includes("SW-A: 2 facts in 2 tables"));
check("a comparison of a few facts opens every device's table", (await groups.nth(0).locator("table").count()) === 1 && (await groups.nth(1).locator("table").count()) === 1);
await groups.nth(1).locator("summary").click();
// The browser tells the page a details element was shut in a task of its
// own after the click, so the table goes at the draw after that.
await groups.nth(1).locator("table").waitFor({ state: "detached", timeout: 5000 }).catch(() => {});
check("a device's table is not drawn while it is shut", !(await groups.nth(1).evaluate((d) => d.open)) && (await groups.nth(1).locator("table").count()) === 0);

const rows = groups.nth(0).locator("tbody tr");
await rows.first().waitFor();
check("within a device, by table: arp before trunk", (await rows.nth(0).getAttribute("data-table")) === "arp" && (await rows.nth(2).getAttribute("data-table")) === "trunk");
const trunk = rows.nth(2);
const trunkText = (await trunk.textContent()) ?? "";
const trunkCells = (await trunk.locator("td").allTextContents()).map((c) => c.trim());
check("the changed trunk fact shows its key, its column, and both sides, each in its own cell",
  JSON.stringify(trunkCells.slice(0, 6)) === JSON.stringify(["trunk", "Po13", "trunk fact changed", "allowed VLANs", "10,20,30,99", "10,20,99"]) && trunkCells.length === 7, `${trunkText} ${JSON.stringify(trunkCells)}`);
const trunkChips = await trunk.locator("[data-cite]").allTextContents();
check("and the command each side was read from, as a chip per side", trunkChips.length === 2 && trunkChips[0].startsWith("before") && trunkChips[1].startsWith("after") && trunkChips.every((c) => c.includes("SW-A · show interfaces trunk")), JSON.stringify(trunkChips));
{
  // In the dock at its default width the comparison's tables fit, or
  // scroll sideways inside a frame of their own, and no cell of them is a
  // column of single words.
  const shape = await diff.evaluate((d) => {
    const panel = d.closest(".cv-panel").getBoundingClientRect();
    return [...d.querySelectorAll("table")].map((t) => {
      const frame = t.parentElement;
      const scrolls = ["auto", "scroll"].includes(getComputedStyle(frame).overflowX);
      const line = parseFloat(getComputedStyle(t).fontSize) * 1.6;
      const tall = [...t.querySelectorAll("tbody td")].filter((c) => c.rowSpan === 1 && c.getBoundingClientRect().height > line * 2.6).map((c) => `${c.textContent.slice(0, 24)} ${Math.round(c.getBoundingClientRect().height)}px`);
      return { region: t.dataset.region, fits: t.getBoundingClientRect().right <= panel.right + 1, framed: scrolls && frame.getBoundingClientRect().right <= panel.right + 1, tall };
    });
  });
  check("the comparison's tables fit the dock or scroll sideways in their own frame", shape.length > 0 && shape.every((s) => s.fits || s.framed), JSON.stringify(shape));
  check("and none of their cells is a column of single words", shape.every((s) => s.tall.length === 0), JSON.stringify(shape.map((s) => s.tall)));
}
check("a fact that went is marked, one column a line",((await rows.nth(0).getAttribute("class")) ?? "").includes("is-warning") && ((await rows.nth(1).textContent()) ?? "").includes("Vlan30"));

const exported = async (action) => {
  await diff.locator(`[data-action="${action}"]`).click();
  await settle(page);
  const saved = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "save_export").at(-1)?.args ?? null);
  return saved ? Buffer.from(saved.contentsB64, "base64").toString("utf8") : "";
};
/** A run as the window names it, and as a file's name carries it: by when
 *  it began, never by the id it is kept under. */
const nameOfRun = (ms) => page.evaluate(async (at) => (await import("/src/lib/runName.ts")).runName(at), ms);
const inFileName = (name) => name.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "");
const [second, first] = [await nameOfRun(runs[0].startedMs), await nameOfRun(runs[1].startedMs)];
const diffFile = `collection-diff-${inFileName(first)}-${inFileName(second)}.md`;
const md = await exported("export-diff-md");
const mdTarget = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "pick_export_target").at(-1)?.args ?? null);
check("the Markdown export is named by the two runs and carries the changes and the facts by device, with table, key and column",
  mdTarget?.filename === diffFile && md.includes(`First: ${first}`) && md.includes(`Second: ${second}`) && !/col-[01]/.test(md) && md.includes("# Collection runs compared") && md.includes("| SW-A Po13 — SW-B Po13 | link gone |") && md.includes("## Facts by device and table") && md.includes("### SW-A") && md.includes("| trunk | Po13 | trunk fact changed | allowed_vlans | 10,20,30,99 | 10,20,99 |"), `${mdTarget?.filename} ${md.slice(0, 400)}`);
check("and the command each side was read from, with its time", md.includes("| First read from | Second read from |") && md.includes("| 10,20,30,99 | 10,20,99 | SW-A: show interfaces trunk · reply 2025-08-23 01:46:40 UTC | SW-A: show interfaces trunk · reply 2025-08-24 01:46:40 UTC |"), md.slice(-500));
check("writing it says where it went", ((await diff.locator('[data-hint="run-timeline-exported"]').textContent()) ?? "").includes(diffFile));
const csv = await exported("export-diff-csv");
check("the CSV export carries device, table, key, column and the commands",
  csv.startsWith("What,Change,First,Second,Device,Table,Key,Column,First read from,Second read from") && csv.includes('SW-A trunk Po13,trunk fact changed,"10,20,30,99","10,20,99",SW-A,trunk,Po13,allowed_vlans,SW-A: show interfaces trunk · reply 2025-08-23 01:46:40 UTC,'), csv.slice(0, 400));
await tlr.locator('li[data-run="col-0"] input[type=checkbox]').uncheck();
await tlr.locator('li[data-run="col-1"] input[type=checkbox]').uncheck();

// ------------------------------------------------ while the changes are counted
{
  const calls = await page.evaluate(() => window.__calls.map((c) => (c.cmd === "plugin:event|listen" ? c.args.event : c.cmd)));
  check("what is told while the runs are counted is listened for before they are asked for", calls.includes("corelens://run-timeline") && calls.indexOf("corelens://run-timeline") < calls.indexOf("run_timeline"), `${calls.indexOf("corelens://run-timeline")} ${calls.indexOf("run_timeline")}`);
}
// A project of many runs takes a minute to count the first time. Its rows
// and their marks are there at once, each run's counts come as they are
// made, the newest first, and the buttons of a row work meanwhile.
{
  const tell = (payload) => page.evaluate((payload) => window.__listeners["corelens://run-timeline"]({ event: "corelens://run-timeline", id: 0, payload: { projectId: "timetravel", ...payload } }), payload);
  const line = (id) => tlr.locator(`li[data-run="${id}"] [data-field="changes"]`).innerText();
  await page.evaluate(() => { window.__holdTimeline = true; });
  await tlr.locator('li[data-run="col-0"] [data-action="pin"]').click();
  await settle(page);
  const old = mk("col-y", NOW - 4 * 86400000);
  const known = { ...tl, runs: [{ ...tl.runs[0], changes: null, pending: true }, { ...tl.runs[1], pending: true }, ...tl.runs.slice(2, 4), old] };
  await tell({ timeline: known });
  await settle(page);
  const sign = tlr.locator('[data-region="run-timeline-counting"]');
  check("while runs are counted it says so, with how many are left", (await sign.count()) === 1 && /Counting what changed in 2 runs/.test(await sign.innerText()), await sign.innerText().catch(() => "missing"));
  check("the newest is the one being counted, and the next waits", (await line("col-1")) === "counting what changed since the run before…" && /not counted yet/.test(await line("col-0")), `${await line("col-1")} | ${await line("col-0")}`);
  check("the marks can be set meanwhile", !(await tlr.locator('li[data-run="col-1"] [data-action="mark-good"]').isDisabled()) && !(await tlr.locator('li[data-run="col-0"] [data-action="pin"]').isDisabled()));
  await tell({ run: { ...tl.runs[0], changes: { ...tl.runs[0].changes, scope: "same" } } });
  await settle(page);
  check("a run's changes are shown as soon as they are counted, and the next is counted", /1 change to the devices/.test(await line("col-1")) && (await line("col-0")) === "counting what changed since the run before…" && /in 1 run,/.test(await sign.innerText()), `${await line("col-1")} | ${await line("col-0")}`);
  await page.evaluate(() => { window.__holdTimeline = false; window.__releaseTimeline(); });
  await settle(page);
  check("and the sign goes when all are", (await sign.count()) === 0);
}

// The run timeline: marks, change counts, since-it-worked with cite chips,
// the picker contract (onSelect) and the hand-off to the assistant.
check("the timeline lists the runs newest first", (await tlr.locator("li[data-run]").evaluateAll((l) => l.map((e) => e.getAttribute("data-run")))).join() === "col-1,col-0,col-x,col-c");
check("a run marked working shows its mark", (await tlr.locator('li[data-run="col-0"] [data-tag="known-good"]').count()) === 1);
const col1Changes = (await tlr.locator('li[data-run="col-1"] [data-field="changes"]').textContent()) ?? "";
check("a run's change counts are shown, each saying what it counts", col1Changes === "Since the run before: 1 change to the devices, links, neighbours, routes or overlays found; 2 facts of the tables read changed", col1Changes);
const col1Counts = (await tlr.locator('li[data-run="col-1"] [data-field="run-counts"]').textContent()) ?? "";
check("a run counts the devices it read", col1Counts.endsWith("· 2 devices read"), col1Counts);
check("and says how and how it ended in words, not as the run keeps them", /^collected live · finished · /.test(col1Counts), col1Counts);
const colC = tlr.locator('li[data-run="col-c"]');
const colCCounts = (await colC.locator('[data-field="run-counts"]').textContent()) ?? "";
check("a run whose only address failed counts no device read and the one that failed, saying nothing of what answered", colCCounts.endsWith("· 0 devices read · 1 failed"), colCCounts);
const colXCounts = (await tlr.locator('li[data-run="col-x"] [data-field="run-counts"]').textContent()) ?? "";
check("each device of a run is counted once, as the run said when it ended: read, failed, stopped on", colXCounts.endsWith("· 1 device read · 1 failed · 1 stopped part-way"), colXCounts);
check("and is compared with nothing, its line saying why, and cannot be marked as working", (await colC.locator('[data-field="changes"]').count()) === 0 && (await colC.locator('[data-field="not-checkable"]').count()) === 1 && (await colC.locator('[data-action="mark-good"]').isDisabled()));
// Two runs are compared at a time: a third tick says which it unticked.
await tlr.locator('li[data-run="col-1"] input[type=checkbox]').check();
await tlr.locator('li[data-run="col-0"] input[type=checkbox]').check();
check("two ticks say nothing of a tick dropped", (await tlr.locator('[data-hint="tick-dropped"]').count()) === 0);
await tlr.locator('li[data-run="col-x"] input[type=checkbox]').check();
const droppedHint = (await tlr.locator('[data-hint="tick-dropped"]').textContent()) ?? "";
check("a third tick unticks the first and says so", !(await tlr.locator('li[data-run="col-1"] input[type=checkbox]').isChecked()) && (await tlr.locator('li[data-run="col-0"] input[type=checkbox]').isChecked()) && (await tlr.locator('li[data-run="col-x"] input[type=checkbox]').isChecked()) && droppedHint.startsWith("Two runs are compared at a time, so the run of ") && !droppedHint.includes("col-1") && droppedHint.endsWith("was unticked."), droppedHint);
await tlr.locator('li[data-run="col-0"] input[type=checkbox]').uncheck();
await tlr.locator('li[data-run="col-x"] input[type=checkbox]').uncheck();
check("the note goes with the next tick", (await tlr.locator('[data-hint="tick-dropped"]').count()) === 0);
// Intent transitions on the rows: col-1 against col-0, col-0 against col-x.
const intentsOf = (id) => tlr.locator(`li[data-run="${id}"] [data-field="intent-transitions"]`);
await intentsOf("col-1").and(page.locator('[data-state="changed"]')).waitFor().catch(() => {});
check("the run where an intent broke shows it on its own row, with the count and the run before", (await intentsOf("col-1").getAttribute("data-state")) === "changed" && (await intentsOf("col-1").getAttribute("data-count")) === "1" && (await intentsOf("col-1").getAttribute("data-against")) === "col-0" && (await intentsOf("col-1").locator('li[data-assertion="a-trunk"][data-kind="nowFails"]').count()) === 1 && /1 intent changed since the run of /.test((await intentsOf("col-1").textContent()) ?? ""), (await intentsOf("col-1").textContent()) ?? "");
check("the rows where nothing changed show no transition", (await intentsOf("col-0").getAttribute("data-state")) === "same" && /No intent changed since the run of /.test((await intentsOf("col-0").textContent()) ?? "") && (await tlr.locator('li[data-run="col-0"] [data-action="open-intent"]').count()) === 0);
check("the oldest run says it has nothing to compare with", (await intentsOf("col-x").getAttribute("data-state")) === "no-earlier");
await intentsOf("col-1").locator('li[data-assertion="a-trunk"] [data-action="open-intent"]').click();
await settle(page);
const intentsPanel = region.locator('[data-region="intents"]');
check("opening it selects that run for the tab and the intent checks", (await runButton("col-1").getAttribute("aria-pressed")) === "true" && (await intentsPanel.locator('[data-region="chosen-run"]').getAttribute("data-run")) === "col-1");
const focusedIntent = intentsPanel.locator('li[data-focused="yes"]');
await focusedIntent.locator('[data-field="focus-change"]').waitFor().catch(() => {});
check("and the intent checks show it checked against the run before, the change in focus", (await focusedIntent.count()) === 1 && (await focusedIntent.getAttribute("data-assertion")) === "a-trunk" && ((await focusedIntent.locator('[data-field="focus-change"]').textContent()) ?? "").includes(`Changed since the run of ${await page.evaluate(async (ms) => (await import("/src/lib/runName.ts")).runName(ms), NOW - 86400000)}: passed → failed`) && (await focusedIntent.locator('[data-verdict="fail"]').count()) === 1 && (await intentsPanel.locator('[data-region="intent-transitions"]').count()) === 1);
check("intents are judged only from the kept runs, never by asking a device", await page.evaluate(() => window.__calls.every((c) => !/^start_|^(diagnose_start|ssh_open|ssh_send|ssh_test_credential|run_show)$/.test(c.cmd)) && window.__calls.filter((c) => c.cmd === "intent_evaluate").every((c) => c.args.against)));
await tlr.locator('li[data-run="col-0"] .cv-timeline-run').click();
check("choosing a row selects that run for the rest of the tab", (await runButton("col-0").getAttribute("aria-pressed")) === "true" && (await runButton("col-1").getAttribute("aria-pressed")) === "false" && (await page.evaluate(() => window.__calls.filter((c) => c.cmd === "collection_run").at(-1)?.args.id)) === "col-0");
check("and for the intent checks and the what-if, which keep no picker of their own", (await region.locator('[data-region="intents"] [data-region="chosen-run"]').getAttribute("data-run")) === "col-0" && (await region.locator('[data-region="whatif"] [data-region="chosen-run"]').getAttribute("data-run")) === "col-0" && (await region.locator('[data-region="run-timeline"]').count()) === 1);
await tlr.locator('li[data-run="col-x"] .cv-timeline-run').click();
await tlr.locator('li[data-run="col-x"] [data-action="mark-good"]').click();
await settle(page);
check("marking sends the run and leaves pinned alone", await page.evaluate(() => window.__calls.some((c) => c.cmd === "run_mark_set" && c.args.runId === "col-x" && c.args.knownGood === true && c.args.pinned === false)));
// What changed since it last worked: one button on the tab, here. The
// backend is asked with the run in focus and picks the run it compares
// with; the page names none and compares nothing itself.
check("what changed since it last worked is offered once on the tab, on the run timeline", (await region.locator('[data-action="since-worked"]').count()) === 1 && (await tlr.locator('[data-action="since-worked"]').count()) === 1 && (await region.locator('[data-action="what-changed"]').count()) === 0);
const pairsAsked = () => page.evaluate(() => window.__calls.filter((c) => c.cmd === "run_diff").length);
const pairsBefore = await pairsAsked();
await tlr.locator("[data-action=since-worked]").click();
await tlr.locator('[data-region="run-timeline-refusal"]').waitFor().catch(() => {});
const refusedAsk = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "what_changed").at(-1)?.args ?? null);
check("with no earlier run marked, it says so and compares nothing", ((await tlr.locator('[data-region="run-timeline-refusal"]').textContent()) ?? "").includes("No earlier run is marked as working") && refusedAsk?.runId === "col-x" && (await tlr.locator('[data-region="what-changed-answer"]').count()) === 0 && (await pairsAsked()) === pairsBefore, JSON.stringify(refusedAsk));
await tlr.locator('li[data-run="col-1"] .cv-timeline-run').click();
check("the refusal was about the run that was in focus, and goes with it", (await tlr.locator('[data-region="run-timeline-refusal"]').count()) === 0);
await tlr.locator("[data-action=since-worked]").click();
const answer = tlr.locator('[data-region="what-changed-answer"]');
await answer.waitFor();
const sinceAsk = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "what_changed").at(-1)?.args ?? null);
check("since it last worked asks the backend about the run in focus and names no run to compare with", sinceAsk?.projectId === "timetravel" && sinceAsk.runId === "col-1" && sinceAsk.since === null && (await pairsAsked()) === pairsBefore, JSON.stringify(sinceAsk));
check("the answer names the run it was compared with, the one marked as working", (await answer.getAttribute("data-before")) === "col-0" && (await answer.getAttribute("data-after")) === "col-1" && ((await answer.locator('[data-hint="what-changed-against"]').textContent()) ?? "").includes(`The run of ${second} compared with the run of ${first}`) && ((await answer.locator('[data-hint="what-changed-against"]').textContent()) ?? "").includes("marked as working"));
check("its facts read in words: the table by its name, and the column in the words it is made of", /SW-A trunk Po13/.test((await answer.locator("li[data-device]").first().textContent()) ?? "") && /allowed VLANs: 10,20,30,99 → 10,20,99/.test((await answer.locator("li[data-device]").first().textContent()) ?? "") && !/allowed_vlans|_cmd/.test((await answer.textContent()) ?? ""), (await answer.locator("li[data-device]").first().textContent()) ?? "");
const sinceChips = await answer.locator("[data-cite]").allTextContents();
check("each fact carries a cite chip per side, with device and command", sinceChips.length === 2 && sinceChips.every((c) => c.includes("SW-A · show interfaces trunk")), JSON.stringify(sinceChips));
check("a device a run did not visit is named, not counted as lost", ((await answer.locator('[data-hint="what-changed-notvisited"]').textContent()) ?? "").includes("SW-C"));
// An answer cut short says so and offers the two runs compared in full.
check("an answer cut short says how much of it is shown", ((await answer.locator('[data-hint="what-changed-more"]').textContent()) ?? "").includes("1 of 3 facts and changes shown"));
await answer.locator('[data-action="what-changed-in-full"]').click();
await tlr.locator('[data-region="run-timeline-diff"]').waitFor();
check("Compare the two runs in full compares the run the answer named with the run in focus, both ticked", (await page.evaluate(() => window.__calls.filter((c) => c.cmd === "run_diff").at(-1)?.args)).before === "col-0" && (await page.evaluate(() => window.__calls.filter((c) => c.cmd === "run_diff").at(-1)?.args)).after === "col-1" && (await tlr.locator('li[data-run="col-0"] input[type=checkbox]').isChecked()) && (await tlr.locator('li[data-run="col-1"] input[type=checkbox]').isChecked()) && (await tlr.locator('[data-region="what-changed-answer"]').count()) === 0);
const chips = await tlr.locator('[data-region="run-timeline-diff"] [data-cite]').allTextContents();
check("the full comparison cites each fact per side as well", chips.length === 2 && chips.every((c) => c.includes("SW-A · show interfaces trunk")), JSON.stringify(chips));
check("and names the device a run did not visit", ((await tlr.locator('[data-region="run-timeline-notvisited"]').textContent()) ?? "").includes("SW-C"));
await tlr.locator('li[data-run="col-0"] input[type=checkbox]').uncheck();
await tlr.locator('li[data-run="col-1"] input[type=checkbox]').uncheck();
await tlr.locator('li[data-run="col-1"] input[type=checkbox]').check();
await tlr.locator('li[data-run="col-x"] input[type=checkbox]').check();
await tlr.locator("[data-action=compare-picked]").click();
await settle(page);
check("two ticked runs compare earlier against later", await page.evaluate(() => window.__calls.filter((c) => c.cmd === "run_diff").at(-1)?.args.before === "col-x"));
{
  // A value far too long for a line (a trunk's allowed VLANs, a route's
  // next hops) wraps within a width that still reads: it does not make its
  // column, and the table with it, some thousands of pixels wide. And the
  // table's headings stay above its rows while the rows are scrolled.
  await page.evaluate(() => { window.__longValues = true; });
  await tlr.locator("[data-action=compare-picked]").click();
  await settle(page);
  const wide = await page.evaluate(() => {
    const rem = parseFloat(getComputedStyle(document.documentElement).fontSize);
    return [...document.querySelectorAll('[data-region="run-timeline-diff"] table')].map((t) => {
      const values = [...t.querySelectorAll("td .cv-diff-value")].filter((v) => v.textContent.length > 200);
      return {
        region: t.dataset.region,
        values: values.length,
        widest: Math.round(Math.max(0, ...values.map((v) => v.getBoundingClientRect().width))),
        cell: Math.round(Math.max(0, ...values.map((v) => v.closest("td").getBoundingClientRect().width))),
        lines: Math.min(...values.map((v) => Math.round(v.getBoundingClientRect().height / (parseFloat(getComputedStyle(v).fontSize) * 1.4)))),
        limit: Math.round(18 * rem),
        table: Math.round(t.getBoundingClientRect().width),
      };
    }).filter((x) => x.values > 0);
  });
  check("a value too long for a line wraps within eighteen characters' width of its cell, in each of the comparison's tables",
    wide.length === 2 && wide.every((w) => w.widest <= w.limit + 1 && w.cell <= w.limit + 40 && w.lines >= 2 && w.table < 1600), JSON.stringify(wide));
  const stuck = await page.evaluate(() => {
    const table = document.querySelector('[data-region="run-timeline-facts-table"]');
    const frame = table?.parentElement;
    if (!frame) return null;
    const scrollsRows = ["auto", "scroll"].includes(getComputedStyle(frame).overflowY) && getComputedStyle(frame).maxHeight !== "none";
    frame.scrollTop = frame.scrollHeight;
    const th = table.querySelector("th").getBoundingClientRect();
    const f = frame.getBoundingClientRect();
    const out = { scrollsRows, overflows: frame.scrollHeight > frame.clientHeight + 1, moved: frame.scrollTop, thTop: Math.round(th.top), frameTop: Math.round(f.top) };
    frame.scrollTop = 0;
    return out;
  });
  check("a comparison table's frame scrolls its rows under headings that stay at its top",
    stuck !== null && stuck.scrollsRows && (!stuck.overflows || (stuck.moved > 0 && Math.abs(stuck.thTop - stuck.frameTop) <= 1)), JSON.stringify(stuck));
  await page.evaluate(() => { window.__longValues = false; });
  await tlr.locator("[data-action=compare-picked]").click();
  await settle(page);
}
// "Ask AI about this" holds what "Write it in English" holds: offered only
// with the chat on, a provider ready and the person agreed, never for a
// remote provider while local only is on.
const compareAgain = async () => {
  await tlr.locator("[data-action=compare-picked]").click();
  await settle(page);
};
check("Ask AI is not offered while the person has not agreed", (await tlr.locator("[data-action=ask-ai]").count()) === 0);
await page.evaluate((ai) => { window.__ai = { ...ai, chatEnabled: false }; }, aiReady);
await compareAgain();
check("Ask AI is not offered while the chat is off", (await tlr.locator("[data-action=ask-ai]").count()) === 0);
await page.evaluate((ai) => { window.__ai = { ...ai, provider: "anthropic", keys: { anthropic: true }, localOnly: true, localOnlyWorkspace: true }; }, aiReady);
await compareAgain();
check("Ask AI is not offered for a remote provider in a local-only workspace", (await tlr.locator("[data-action=ask-ai]").count()) === 0);
await page.evaluate((ai) => { window.__ai = { ...ai, localOnly: true, localOnlyWorkspace: true, ollamaBaseUrl: "http://192.0.2.7:11434" }; }, aiReady);
await compareAgain();
check("Ask AI is not offered for an Ollama elsewhere in a local-only workspace", (await tlr.locator("[data-action=ask-ai]").count()) === 0);
await page.evaluate((ai) => { window.__ai = ai; }, aiReady);
await compareAgain();
await tlr.locator("[data-action=ask-ai]").waitFor().catch(() => {});
check("Ask AI is offered with the chat on, a provider ready and agreed", (await tlr.locator("[data-action=ask-ai]").count()) === 1);
// Settings changed after the button was drawn: the click reads them again
// and hands nothing over.
await page.evaluate((ai) => { window.__ai = { ...ai, agreed: false }; }, aiReady);
await tlr.locator("[data-action=ask-ai]").click();
await settle(page);
const handed = await page.evaluate(async () => { const s = (await import("/src/state/store.ts")).useStore.getState(); return { ctx: s.aiChatContext, draft: s.aiChatDraft, open: s.aiChatOpen }; });
check("Ask AI hands nothing over once the agreement is gone", handed.ctx === null && handed.draft === null && handed.open === false, JSON.stringify(handed).slice(0, 200));
await page.evaluate((ai) => { window.__ai = ai; }, aiReady);
await compareAgain();
await tlr.locator("[data-action=ask-ai]").click();
await settle(page);
const asked = await page.evaluate(async () => { const s = (await import("/src/state/store.ts")).useStore.getState(); return { ctx: s.aiChatContext, draft: s.aiChatDraft ?? document.querySelector("[data-region=ai-chat] textarea")?.value ?? null }; });
// As a question the person sends, whole: the chat's redaction reads every
// word of a question, where a context is cut to its first 500 characters
// before it is read.
check("Ask AI writes the facts, with their commands, as a question for the person to send", asked.ctx === null && typeof asked.draft === "string" && asked.draft.includes("SW-A trunk Po13") && asked.draft.includes("show interfaces trunk"), JSON.stringify(asked).slice(0, 300));

await browser.close();
console.log(failures ? `\n${failures} failed` : "\nall passed");
process.exit(failures ? 1 : 0);
