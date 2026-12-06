// The run timeline's intent transitions kept in step with the runs and the
// intent checks, driven through the real app with the Tauri bridge stubbed:
// a run listed while still running shows its transitions once it finishes,
// coming back to the tab or taking an assertion out judges no row again,
// and of two changes opened from the timeline one after the other, the
// panel shows the last one's verdicts even when the first one's answer
// comes later. Invented names, documentation addresses.
//
//     npm run dev            # in another terminal
//     node e2e/intentsync.mjs
import { chromium, settle } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;
const DAY = 86400000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const assertions = { version: 1, assertions: [{ id: "a-trunk", kind: "trunk_ends_agree" }, { id: "a-duplex", kind: "no_half_duplex" }] };
const project = {
  meta: { id: "sync", name: "Sync lab", createdAt: NOW, updatedAt: NOW },
  document: { nodes: [], edges: [], probes: [], canvas: {}, assertions },
};
const run = (id, day, status = "finished") => ({ id, projectId: "sync", seed: "192.0.2.10", startedMs: NOW + day * DAY, finishedMs: status === "finished" ? NOW + day * DAY + 60000 : null, status, planOnly: false, diagnosticDir: null, source: "live", devices: 3 });
// c4 is still running when the tab opens.
const runs = [run("c4", 4, "running"), run("c3", 3), run("c2", 2), run("c1", 1)];

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1600, height: 1100 } });
await page.addInitScript(({ p, runs }) => {
  const callbacks = {}, listeners = {};
  let next = 1;
  window.__calls = [];
  window.__runs = runs;
  // Runs whose intent checks' answer is held until the harness lets it go.
  window.__hold = {};
  window.__release = {};
  window.__cvEmit = (event, payload) => {
    for (const id of listeners[event] ?? []) callbacks[id]?.({ event, id, payload });
  };
  // The trunk check passes in c1 and c3 and fails in c2 and c4: every run
  // changes verdict against the one before it. The duplex check always passes.
  const verdict = (a, run) => ({ id: a.id, kind: a.kind, run, verdict: a.kind === "trunk_ends_agree" && (run === "c2" || run === "c4") ? "fail" : "pass", says: "As collected.", evidence: [], failures: [] });
  const timeline = () => ({
    runs: [...window.__runs].sort((a, b) => b.startedMs - a.startedMs).map((r) => ({ id: r.id, startedMs: r.startedMs, finishedMs: r.finishedMs, status: r.status, source: r.source, planOnly: r.planOnly, devices: r.devices, mark: null, changes: null })),
    pinned: 0, maxPinned: 20, keptRuns: 10,
  });
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback(cb) { const id = next++; callbacks[id] = cb; return id; },
    invoke(cmd, args = {}) {
      window.__calls.push({ cmd, args: JSON.parse(JSON.stringify(args)) });
      if (cmd === "plugin:event|listen") { (listeners[args.event] ??= []).push(args.handler); return Promise.resolve(next++); }
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "load_project") return Promise.resolve({ meta, document_version: 1, document: p.document });
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1" });
      if (cmd === "vault_status") return Promise.resolve({ exists: true, unlocked: true, credentials: 0, minimumPassphrase: 12 });
      // A fresh copy each time, as the bridge gives it.
      if (cmd === "list_collection_runs") return Promise.resolve(JSON.parse(JSON.stringify(window.__runs)));
      if (cmd === "collection_run") return Promise.resolve({ run: window.__runs.find((r) => r.id === args.id), devices: [], log: [], tables: [] });
      if (cmd === "run_timeline") return Promise.resolve(timeline());
      if (cmd === "ai_settings") return Promise.resolve({ chatEnabled: false, provider: "", models: {}, keys: {}, agreed: false });
      if (cmd === "intent_evaluate") {
        const results = args.assertions.assertions.map((a) => verdict(a, args.runId));
        const before = args.against ? args.assertions.assertions.map((a) => verdict(a, args.against)) : [];
        const transitions = before.length ? results.flatMap((r, i) => (r.verdict !== before[i].verdict ? [{ id: r.id, from: before[i].verdict, to: r.verdict }] : [])) : [];
        const answer = { run: args.runId, source: "live", startedMs: 0, times: "Corelens's clock when the reply arrived", results, ...(args.against ? { against: args.against, transitions } : {}) };
        if (!window.__hold[args.runId]) return Promise.resolve(answer);
        return new Promise((resolve) => { window.__release[args.runId] = () => resolve(answer); });
      }
      if (cmd === "intent_drafts") return Promise.resolve([]);
      return Promise.resolve([]);
    },
  };
}, { p: project, runs });
page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
const evaluations = () => page.evaluate(() => window.__calls.filter((c) => c.cmd === "intent_evaluate").map((c) => c.args));

const showCollect = async () => {
  await page.locator(".cv-panel .cv-tabs button", { hasText: "Discover devices" }).click();
  const d = page.locator("details.cv-discover-advanced");
  if (!(await d.evaluate((el) => el.open))) { await d.locator("summary").click(); await settle(page); }
  await page.waitForSelector('[data-region="intents"]');
};
await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);
await page.locator(".cv-project-open").first().click();
await settle(page);
await showCollect();

const panel = page.locator('[data-region="intents"]');
const timelineRegion = page.locator('[data-region="run-timeline"]');
const row = (id) => timelineRegion.locator(`li[data-run="${id}"]`);
const transitions = (id) => row(id).locator('[data-field="intent-transitions"]');
const settled = async () => {
  await page.waitForFunction(() => document.querySelectorAll('[data-region="run-timeline"] [data-field="intent-transitions"][data-state="checking"]').length === 0).catch(() => {});
  await settle(page);
};

await row("c1").waitFor();
await settled();
check("the rows that can be checked show their transitions", (await transitions("c3").getAttribute("data-state")) === "changed" && (await transitions("c2").getAttribute("data-state")) === "changed" && (await transitions("c4").getAttribute("data-state")) === "not-checkable");

// Coming back to the tab judges no row again: the runs are kept as they were.
const before = (await evaluations()).length;
await page.locator(".cv-panel .cv-tabs button").filter({ hasNotText: "Discover devices" }).first().click();
await settle(page);
await showCollect();
await row("c1").waitFor();
await settled();
const again = (await evaluations()).slice(before);
check("coming back to the tab judges no row again", again.length === 0 && (await transitions("c3").getAttribute("data-state")) === "changed", JSON.stringify(again.map((a) => `${a.runId}<${a.against}`)));

// Taking an assertion out leaves the rows judged for the ones still there.
const kept = (await evaluations()).length;
await panel.locator('[data-region="intent-list"] > li[data-assertion="a-duplex"] [data-action="intent-remove"]').click();
await settled();
const afterRemove = (await evaluations()).slice(kept);
check("taking an assertion out judges no row again", afterRemove.length === 0 && (await transitions("c3").getAttribute("data-state")) === "changed" && (await transitions("c3").getAttribute("data-count")) === "1", JSON.stringify(afterRemove.map((a) => `${a.runId}<${a.against}`)));

// A run listed while running finishes: its row is compared with the run before it.
await page.evaluate(() => {
  const r = window.__runs.find((x) => x.id === "c4");
  r.status = "finished";
  r.finishedMs = r.startedMs + 60000;
  window.__cvEmit("corelens://collection", { kind: "finished", runId: "c4", devices: 3, failed: 0, cancelled: false });
  window.__cvEmit("corelens://intents", { projectId: "sync", runId: "c4", previous: "c3" });
});
await settle(page);
await settled();
const c4 = transitions("c4");
check("a run that finished after the tab opened shows its transitions against the run before it", (await c4.getAttribute("data-state")) === "changed" && (await c4.getAttribute("data-against")) === "c3" && !((await c4.textContent()) ?? "").includes("still running"), `${await c4.getAttribute("data-state")}: ${(await c4.textContent()) ?? ""}`);
check("and the timeline and the intent checks agree on it", (await row("c4").getAttribute("data-checkable")) === "yes" && (await panel.locator('[data-region="chosen-run"]').getAttribute("data-run")) === "c4");

// Two changes opened one after the other; the first answer comes last.
await page.evaluate(() => { window.__hold = { c3: true }; });
await transitions("c3").locator('[data-action="open-intent"]').first().click();
await page.waitForFunction(() => typeof window.__release.c3 === "function");
await transitions("c2").locator('[data-action="open-intent"]').first().click();
// The second change's answer is in; only then does the first one's come.
await settle(page);
await page.evaluate(() => { window.__hold = {}; window.__release.c3(); });
await settle(page);
const opened = (await evaluations()).slice(-2).map((a) => `${a.runId}<${a.against}`);
check("both changes were checked, each against the run before it", JSON.stringify(opened) === '["c3<c2","c2<c1"]', JSON.stringify(opened));
const focused = panel.locator('[data-region="intent-list"] > li[data-focused="yes"]');
check("the panel shows the last change opened, with its verdicts, though the first answer came later", (await panel.locator('[data-region="chosen-run"]').getAttribute("data-run")) === "c2" && (await panel.locator("[data-verdict]").count()) > 0 && (await focused.locator('[data-field="focus-change"]').count()) === 1, `${await panel.locator('[data-region="chosen-run"]').getAttribute("data-run")} verdicts=${await panel.locator("[data-verdict]").count()}`);
check("and Check is ready again", !(await panel.locator('[data-action="intent-check"]').isDisabled()));

await browser.close();
console.log(failures ? `\n${failures} failed` : "\nall passed");
process.exit(failures ? 1 : 0);
