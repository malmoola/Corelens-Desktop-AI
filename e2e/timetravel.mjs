// Two collection runs compared, table by table: the facts the backend
// returns beside the device, link and route changes, grouped by device
// and then table with each column before and after, and the same facts
// in the Markdown and CSV exports. The run timeline says, on each run's
// row, which intents changed verdict against the run before it, and opens
// the intent checks on that run with the change in focus. Stubbed backend.
// Invented names and documentation addresses.
import { chromium } from "playwright";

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
// What collection_diff answers for col-0 → col-1: one link gone and,
// underneath it, the trunk that stopped carrying VLAN 30.
const runDiff = {
  changes: [
    { kind: "link", change: "lost", subject: "SW-A Po13 — SW-B Po13", before: "cdp, confidence 1.0", after: "" },
  ],
  counts: [
    { kind: "device", new: 0, lost: 0, changed: 0 }, { kind: "link", new: 0, lost: 1, changed: 0 }, { kind: "neighbor", new: 0, lost: 0, changed: 0 },
    { kind: "routing_neighbor", new: 0, lost: 0, changed: 0 }, { kind: "route", new: 0, lost: 0, changed: 0 }, { kind: "overlay", new: 0, lost: 0, changed: 0 },
  ],
  facts: [
    { device: "SW-B", table: "interface", key: "Gi1/0/3", change: "changed", columns: [{ column: "oper", before: "up", after: "down" }] },
    { device: "SW-A", table: "trunk", key: "Po13", change: "changed", columns: [{ column: "allowed_vlans", before: "10,20,30,99", after: "10,20,99" }] },
    { device: "SW-A", table: "arp", key: "192.0.2.50", change: "lost", columns: [{ column: "mac", before: "0000.5e00.5301", after: "" }, { column: "interface", before: "Vlan30", after: "" }] },
  ],
};

const cite = (device, command, at) => ({ run: "col-1", deviceId: device, command, seq: 3, at });
const mk = (id, startedMs, over = {}) => ({ id, startedMs, finishedMs: startedMs + 9000, status: "finished", source: "live", planOnly: false, devices: 2, mark: null, changes: null, ...over });
const tl = {
  runs: [
    mk("col-1", NOW, { changes: { previous: "col-0", counts: [{ kind: "link", new: 0, lost: 1, changed: 0 }], facts: { changed: 2 } } }),
    mk("col-0", NOW - 86400000, { mark: { knownGood: true, pinned: false, note: "", markedAt: NOW } }),
    mk("col-x", NOW - 2 * 86400000),
  ],
  pinned: 0, maxPinned: 20, keptRuns: 10,
};
const sourced = {
  before: { id: "col-0", source: "live", atKind: "reply" }, after: { id: "col-1", source: "live", atKind: "reply" }, citedTo: "command",
  changes: [], counts: [], notVisited: [{ device: "SW-C", run: "col-1", side: "after", address: "192.0.2.12", reason: "not reached" }], coverage: [], withheld: [],
  facts: [{ device: "SW-A", table: "trunk", key: "Po13", change: "changed", columns: [{ column: "allowed_vlans", before: "10,20,30,99", after: "10,20,99" }],
    beforeCite: [cite("SW-A", "show interfaces trunk", NOW - 86400000)], afterCite: [cite("SW-A", "show interfaces trunk", NOW)] }],
};

// The chat as the backend reports it: off to begin with (not agreed to),
// switched by the test through window.__ai.
const aiReady = { chatEnabled: true, provider: "ollama", models: { anthropic: "", openai: "", ollama: "qwen3", snowflake: "" }, openaiBaseUrl: "https://api.openai.com/v1", openaiStyle: "responses", ollamaBaseUrl: "http://localhost:11434", maxToolCalls: 10, toolOutputChars: 8000, chatRetentionDays: 30, auditRetentionDays: 90, proposalTimeoutMinutes: 10, keys: {}, agreed: true };

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1600, height: 1000 } });
const advanced = async () => {
  const d = page.locator("details.cv-discover-advanced");
  if (!(await d.evaluate((el) => el.open))) { await d.locator("summary").click(); await page.waitForTimeout(200); }
};
await page.addInitScript(({ p, r, d, rd, tl, sd, ai }) => {
  const callbacks = {};
  window.__ai = { ...ai, agreed: false };
  let next = 1;
  window.__calls = [];
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback(cb) { const id = next++; callbacks[id] = cb; return id; },
    invoke(cmd, args = {}) {
      window.__calls.push({ cmd, args });
      if (cmd === "plugin:event|listen") return Promise.resolve(next++);
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "load_project") return Promise.resolve({ meta, document_version: p.documentVersion, document: p.document });
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1" });
      if (cmd === "list_collection_runs") return Promise.resolve(r);
      if (cmd === "collection_run") return Promise.resolve(d);
      if (cmd === "collection_diff") return Promise.resolve(rd);
      if (cmd === "run_timeline") return Promise.resolve(tl);
      if (cmd === "run_diff") return Promise.resolve(sd);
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
}, { p: project, r: runs, d: detail, rd: runDiff, tl, sd: sourced, ai: aiReady });

page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
await page.goto(URL, { waitUntil: "networkidle" });
await page.locator(".cv-project-open").first().click();
await page.waitForTimeout(900);
await page.locator(".cv-panel .cv-tabs button", { hasText: "Discover devices" }).click();
await advanced();
await page.waitForSelector('[data-region="collect"]');
const region = page.locator('[data-region="collect"]');
await region.locator('[data-region="collect-runs"] select').selectOption("col-1");
const diff = region.locator('[data-region="collect-diff"]');
await diff.waitFor();
await diff.locator("select").selectOption("col-0");
await diff.getByRole("button", { name: "Compare" }).click();
await page.waitForSelector('[data-region="collect-diff-facts"]');

const counts = (await diff.locator('[data-region="collect-diff-counts"]').textContent()) ?? "";
check("the counts add the table facts and the devices they are on", counts.includes("link: 0 new, 1 gone") && counts.includes("3 table facts on 2 devices"), counts);

const facts = diff.locator('[data-region="collect-diff-facts"]');
const groups = facts.locator("details");
check("the facts are grouped by device, in order", (await groups.count()) === 2 && (await groups.nth(0).getAttribute("data-device")) === "SW-A" && (await groups.nth(1).getAttribute("data-device")) === "SW-B");
check("a device's summary counts its facts and tables", ((await groups.nth(0).locator("summary").textContent()) ?? "").includes("SW-A: 2 facts in 2 tables"));
check("a device's table is not drawn until it is opened", (await groups.nth(0).locator("table").count()) === 0);

await groups.nth(0).locator("summary").click();
const rows = groups.nth(0).locator("tbody tr");
await rows.first().waitFor();
check("within a device, by table: arp before trunk", (await rows.nth(0).getAttribute("data-table")) === "arp" && (await rows.nth(2).getAttribute("data-table")) === "trunk");
const trunk = rows.nth(2);
const trunkText = (await trunk.textContent()) ?? "";
const trunkCells = (await trunk.locator("td").allTextContents()).map((c) => c.trim());
check("the changed trunk fact shows its key, its column, and both sides, each in its own cell",
  JSON.stringify(trunkCells) === JSON.stringify(["trunk", "Po13", "trunk fact changed", "allowed_vlans", "10,20,30,99", "10,20,99"]), `${trunkText} ${JSON.stringify(trunkCells)}`);
check("a fact that went is marked, one column a line", ((await rows.nth(0).getAttribute("class")) ?? "").includes("is-warning") && ((await rows.nth(1).textContent()) ?? "").includes("Vlan30"));

const exported = async (label) => {
  await diff.getByRole("button", { name: label }).click();
  await page.waitForTimeout(250);
  const saved = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "save_export").at(-1)?.args ?? null);
  return saved ? Buffer.from(saved.contentsB64, "base64").toString("utf8") : "";
};
const md = await exported("Export markdown");
check("the Markdown export carries the facts by device, with table, key and column",
  md.includes("## Facts by device and table") && md.includes("### SW-A") && md.includes("| trunk | Po13 | trunk fact changed | allowed_vlans | 10,20,30,99 | 10,20,99 |"), md.slice(0, 400));
const csv = await exported("Export CSV");
check("the CSV export carries device, table, key and column",
  csv.startsWith("What,Change,First,Second,Device,Table,Key,Column") && csv.includes('SW-A trunk Po13,trunk fact changed,"10,20,30,99","10,20,99",SW-A,trunk,Po13,allowed_vlans'), csv.slice(0, 400));

// The run timeline: marks, change counts, since-it-worked with cite chips,
// the picker contract (onSelect) and the hand-off to the assistant.
const tlr = page.locator('[data-region="run-timeline"]');
await tlr.waitFor();
check("the timeline lists the runs newest first", (await tlr.locator("li[data-run]").evaluateAll((l) => l.map((e) => e.getAttribute("data-run")))).join() === "col-1,col-0,col-x");
check("a run marked working shows its mark", (await tlr.locator('li[data-run="col-0"] [data-tag="known-good"]').count()) === 1);
check("a run's change counts are shown", ((await tlr.locator('li[data-run="col-1"] [data-field="changes"]').textContent()) ?? "").includes("1 changes, 2 table facts"));
// Intent transitions on the rows: col-1 against col-0, col-0 against col-x.
const intentsOf = (id) => tlr.locator(`li[data-run="${id}"] [data-field="intent-transitions"]`);
await intentsOf("col-1").and(page.locator('[data-state="changed"]')).waitFor({ timeout: 3000 }).catch(() => {});
check("the run where an intent broke shows it on its own row, with the count and the run before", (await intentsOf("col-1").getAttribute("data-state")) === "changed" && (await intentsOf("col-1").getAttribute("data-count")) === "1" && (await intentsOf("col-1").getAttribute("data-against")) === "col-0" && (await intentsOf("col-1").locator('li[data-assertion="a-trunk"][data-kind="nowFails"]').count()) === 1 && ((await intentsOf("col-1").textContent()) ?? "").includes("1 intent changed since col-0"), (await intentsOf("col-1").textContent()) ?? "");
check("the rows where nothing changed show no transition", (await intentsOf("col-0").getAttribute("data-state")) === "same" && ((await intentsOf("col-0").textContent()) ?? "").includes("No intent changed since col-x") && (await tlr.locator('li[data-run="col-0"] [data-action="open-intent"]').count()) === 0);
check("the oldest run says it has nothing to compare with", (await intentsOf("col-x").getAttribute("data-state")) === "no-earlier");
await intentsOf("col-1").locator('li[data-assertion="a-trunk"] [data-action="open-intent"]').click();
await page.waitForTimeout(300);
const intentsPanel = region.locator('[data-region="intents"]');
check("opening it selects that run for the tab and the intent checks", (await region.locator('[data-region="collect-runs"] select').inputValue()) === "col-1" && (await intentsPanel.locator('[data-region="chosen-run"]').getAttribute("data-run")) === "col-1");
const focusedIntent = intentsPanel.locator('li[data-focused="yes"]');
await focusedIntent.locator('[data-field="focus-change"]').waitFor({ timeout: 3000 }).catch(() => {});
check("and the intent checks show it checked against the run before, the change in focus", (await focusedIntent.count()) === 1 && (await focusedIntent.getAttribute("data-assertion")) === "a-trunk" && ((await focusedIntent.locator('[data-field="focus-change"]').textContent()) ?? "").includes("Changed since col-0: passed → failed") && (await focusedIntent.locator('[data-verdict="fail"]').count()) === 1 && (await intentsPanel.locator('[data-region="intent-transitions"]').count()) === 1);
check("intents are judged only from the kept runs, never by asking a device", await page.evaluate(() => window.__calls.every((c) => !/^start_|^(diagnose_start|ssh_open|ssh_send|ssh_test_credential|run_show)$/.test(c.cmd)) && window.__calls.filter((c) => c.cmd === "intent_evaluate").every((c) => c.args.against)));
await tlr.locator('li[data-run="col-0"] .cv-timeline-run').click();
check("choosing a row selects that run for the rest of the tab", (await region.locator('[data-region="collect-runs"] select').inputValue()) === "col-0");
check("and for the intent checks and the what-if, which keep no picker of their own", (await region.locator('[data-region="intents"] [data-region="chosen-run"]').getAttribute("data-run")) === "col-0" && (await region.locator('[data-region="whatif"] [data-region="chosen-run"]').getAttribute("data-run")) === "col-0" && (await region.locator('[data-region="run-timeline"]').count()) === 1);
await tlr.locator('li[data-run="col-x"] .cv-timeline-run').click();
await tlr.locator('li[data-run="col-x"] [data-action="mark-good"]').click();
await page.waitForTimeout(150);
check("marking sends the run and leaves pinned alone", await page.evaluate(() => window.__calls.some((c) => c.cmd === "run_mark_set" && c.args.runId === "col-x" && c.args.knownGood === true && c.args.pinned === false)));
await tlr.locator("[data-action=since-worked]").click();
await page.waitForTimeout(150);
check("with no earlier run marked, it says so and compares nothing", ((await tlr.locator('[data-region="run-timeline-refusal"]').textContent()) ?? "").includes("No earlier run is marked as working"));
await tlr.locator('li[data-run="col-1"] .cv-timeline-run').click();
await tlr.locator("[data-action=since-worked]").click();
await tlr.locator('[data-region="run-timeline-diff"]').waitFor();
check("since it last worked compares the known-good run with this run", await page.evaluate(() => window.__calls.some((c) => c.cmd === "run_diff" && c.args.before === "col-0" && c.args.after === "col-1")));
const chips = await tlr.locator("[data-cite]").allTextContents();
check("each fact carries a cite chip per side, with device and command", chips.length === 2 && chips.every((c) => c.includes("SW-A · show interfaces trunk")), JSON.stringify(chips));
check("a device a run did not visit is named, not counted as lost", ((await tlr.locator('[data-region="run-timeline-notvisited"]').textContent()) ?? "").includes("SW-C"));
await tlr.locator('li[data-run="col-1"] input[type=checkbox]').check();
await tlr.locator('li[data-run="col-x"] input[type=checkbox]').check();
await tlr.locator("[data-action=compare-picked]").click();
await page.waitForTimeout(150);
check("two ticked runs compare earlier against later", await page.evaluate(() => window.__calls.filter((c) => c.cmd === "run_diff").at(-1)?.args.before === "col-x"));
// "Ask AI about this" holds what "Write it in English" holds: offered only
// with the chat on, a provider ready and the person agreed, never for a
// remote provider while local only is on.
const compareAgain = async () => {
  await tlr.locator("[data-action=compare-picked]").click();
  await page.waitForTimeout(200);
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
await tlr.locator("[data-action=ask-ai]").waitFor({ timeout: 3000 }).catch(() => {});
check("Ask AI is offered with the chat on, a provider ready and agreed", (await tlr.locator("[data-action=ask-ai]").count()) === 1);
// Settings changed after the button was drawn: the click reads them again
// and hands nothing over.
await page.evaluate((ai) => { window.__ai = { ...ai, agreed: false }; }, aiReady);
await tlr.locator("[data-action=ask-ai]").click();
await page.waitForTimeout(200);
const handed = await page.evaluate(async () => { const s = (await import("/src/state/store.ts")).useStore.getState(); return { ctx: s.aiChatContext, draft: s.aiChatDraft, open: s.aiChatOpen }; });
check("Ask AI hands nothing over once the agreement is gone", handed.ctx === null && handed.draft === null && handed.open === false, JSON.stringify(handed).slice(0, 200));
await page.evaluate((ai) => { window.__ai = ai; }, aiReady);
await compareAgain();
await tlr.locator("[data-action=ask-ai]").click();
await page.waitForTimeout(200);
const asked = await page.evaluate(async () => { const s = (await import("/src/state/store.ts")).useStore.getState(); return { ctx: s.aiChatContext, draft: s.aiChatDraft ?? document.querySelector("[data-region=ai-chat] textarea")?.value ?? null }; });
// As a question the person sends, whole: the chat's redaction reads every
// word of a question, where a context is cut to its first 500 characters
// before it is read.
check("Ask AI writes the facts, with their commands, as a question for the person to send", asked.ctx === null && typeof asked.draft === "string" && asked.draft.includes("SW-A trunk Po13") && asked.draft.includes("show interfaces trunk"), JSON.stringify(asked).slice(0, 300));

await browser.close();
console.log(failures ? `\n${failures} failed` : "\nall passed");
process.exit(failures ? 1 : 0);
