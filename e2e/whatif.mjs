// What-if over collection runs, driven through the real app with the Tauri
// bridge stubbed: the run chosen on the Collect tab's run timeline, a run
// there that holds nothing to model named with why and not modelled, what
// changed since the run marked as working, a device or link failure and a proposed change modelled
// over a run, the limits and "k of n lines modelled" shown before any
// result, a change never worded as "nothing breaks" while a line is not
// modelled, every prefix and flow cited, a Markdown export, and the chat
// offered the request only where a provider is ready and agreed to.
// Invented names, documentation addresses.
//
//     npm run dev            # in another terminal
//     node e2e/whatif.mjs
import { chromium, settle } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const project = {
  meta: { id: "whatif", name: "What-if lab", createdAt: NOW, updatedAt: NOW },
  document: { nodes: [], edges: [], probes: [], canvas: {} },
};
const run = (id, startedMs, extra = {}) => ({ id, projectId: "whatif", seed: "192.0.2.10", startedMs, finishedMs: startedMs + 60000, status: "finished", planOnly: false, diagnosticDir: null, source: "live", devices: 3, ...extra });
const runs = [run("col-2", NOW + 86400000), run("col-1", NOW), run("col-0", NOW - 3600000, { planOnly: true, devices: 0 }), run("col-3", NOW + 90000000, { status: "running", finishedMs: null })];
const timeline = {
  runs: [...runs].sort((a, b) => b.startedMs - a.startedMs).map((r) => ({ id: r.id, startedMs: r.startedMs, finishedMs: r.finishedMs, status: r.status, source: r.source, planOnly: r.planOnly, devices: r.devices, mark: r.id === "col-1" ? { knownGood: true, pinned: false, note: "", markedAt: NOW } : null, changes: null })),
  pinned: 0, maxPinned: 20, keptRuns: 10,
};
const whatChanged = {
  op: "what_changed",
  before: { run: "col-1", source: "live", started: "2025-08-24 01:46:40 UTC", times: "Corelens's clock when each reply arrived", chosen: "knownGood" },
  after: { run: "col-2", source: "live", started: "2025-08-25 01:46:40 UTC", times: "Corelens's clock when each reply arrived" },
  scope: "all", citedTo: "command", counts: [], notVisited: [{ device: "ACC-9", run: "col-2", side: "after", address: "192.0.2.19", reason: "not reached" }], coverage: [], withheld: [], shown: 1, total: 1,
  groups: [{ rank: "all", label: "Every device either run collected", devices: [], facts: [], changes: [{ kind: "link", change: "lost", subject: "DIST-1 Po13 — ACC-3 Po1", before: "cdp", after: "" }] }],
};
const aiReady = { chatEnabled: true, provider: "ollama", models: { anthropic: "", openai: "", ollama: "qwen3", snowflake: "" }, openaiBaseUrl: "https://api.openai.com/v1", openaiStyle: "responses", ollamaBaseUrl: "http://localhost:11434", maxToolCalls: 10, toolOutputChars: 8000, chatRetentionDays: 30, auditRetentionDays: 90, proposalTimeoutMinutes: 10, keys: {}, agreed: true };

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1600, height: 1100 },  });
await page.addInitScript(({ p, runs, aiReady, timeline, whatChanged }) => {
  const callbacks = {}, listeners = {};
  let next = 1;
  window.__calls = [];
  window.__ai = sessionStorage.getItem("ai-off") ? { ...aiReady, agreed: false } : aiReady;
  const cite = (device, command) => ({ device, command, at: 1756000012000, when: "2025-08-24 01:46:52", proposed: undefined });
  const LIMITS = ["Routes, ARP and MAC rows the run collected are all the model holds.", "Dynamic routing is not re-run: a prefix with no way left is one with no collected alternative.", "Nothing was asked of a device."];
  const hop = (device, c) => ({ device, cites: [cite(device, c)] });
  const flow = (result, afterEnding) => ({ from: "10.30.0.5", to: "203.0.113.10", vrf: null, protocol: "tcp", port: 443, origin: "proposal", result, before: [{ hops: [hop("DIST-1", "show ip route")], ending: { kind: "delivered", device: "FW-1", endpoint: null } }], after: afterEnding ? [{ hops: [hop("DIST-1", "show ip route")], ending: afterEnding }] : [], narrowed: [], warnings: [] });
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback(cb) { const id = next++; callbacks[id] = cb; return id; },
    invoke(cmd, args = {}) {
      window.__calls.push({ cmd, args });
      if (cmd === "plugin:event|listen") { listeners[args.event] = args.handler; return Promise.resolve(next++); }
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "load_project") return Promise.resolve({ meta, document_version: 1, document: p.document });
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1", ...(args?.projectId ? { exportFolder: "/nowhere/exports" } : {}) });
      if (cmd === "vault_status") return Promise.resolve({ exists: true, unlocked: true, credentials: 0, minimumPassphrase: 12 });
      if (cmd === "list_collection_runs") return Promise.resolve(runs);
      if (cmd === "collection_run") return Promise.resolve({ run: runs.find((r) => r.id === args.id), devices: [], log: [], tables: [] });
      if (cmd === "run_timeline") return Promise.resolve(timeline);
      if (cmd === "what_changed") {
        if (args.runId !== "col-2") return Promise.reject("No run is marked as working; mark one or name it.");
        return Promise.resolve(whatChanged);
      }
      if (cmd === "pick_export_target") return Promise.resolve({ token: "t1", path: `/nowhere/${args.filename}` });
      if (cmd === "save_export") return Promise.resolve();
      if (cmd === "ai_settings") return Promise.resolve(window.__ai);
      if (cmd === "ai_chat_history") return Promise.resolve({ rows: [], session: { inputTokens: 0, outputTokens: 0 }, running: false });
      const runInfo = { id: args.runId ?? "col-2", source: "live", times: "Corelens's clock when each reply arrived" };
      if (cmd === "whatif_failure") {
        if (args.downDevices.includes("GHOST")) return Promise.reject("GHOST is not in run col-2; the run holds DIST-1, DIST-2, ACC-3");
        return Promise.resolve({
          op: "failure", limits: LIMITS, run: runInfo, citedTo: "command",
          down: { devices: args.downDevices, links: args.downLinks }, withheld: ["ACC-3 routes: a value looked like a secret"],
          prefixes: [{ device: "ACC-3", vrf: "default", vlan: null, prefix: "10.30.0.0/24", loss: "behind_cut", protocol: "connected", nextHops: 1, cites: [cite("ACC-3", "show ip route")] }],
          flows: [flow({ kind: "no_path_in_collected_routes" }, null), flow({ kind: "unchanged" }, { kind: "delivered", device: "FW-1", endpoint: null })],
        });
      }
      if (cmd === "whatif_change") {
        const proposed = args.lines.some((l) => l.trim() === "shutdown");
        const edits = args.lines.map((l) => ({ block: null, line: l, edits: l.trim() === "shutdown" ? [{ kind: "interface_shutdown", interface: "Vlan30" }] : [{ kind: "unknown", reason: "not a line kind the model holds" }], modelled: l.trim() === "shutdown", note: null }));
        const modelled = edits.filter((e) => e.modelled).length;
        return Promise.resolve({
          op: "change", limits: LIMITS, run: runInfo, citedTo: "command", down: { devices: [], links: [] }, withheld: [],
          change: { device: args.device, summary: modelled === args.lines.length ? `${modelled} of ${args.lines.length} lines modelled` : `${modelled} of ${args.lines.length} lines modelled; the rest not shown`, modelled, lines: args.lines.length, edits, routes: [] },
          prefixes: [], flows: proposed ? [flow({ kind: "no_path_in_collected_routes" }, null)] : [],
        });
      }
      return Promise.resolve([]);
    },
  };
}, { p: project, runs, aiReady, timeline, whatChanged });
page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
const calls = (cmd) => page.evaluate((cmd) => window.__calls.filter((c) => c.cmd === cmd), cmd);

const open = async () => {
  await page.goto(URL, { waitUntil: "networkidle" });
  await settle(page);
  await page.locator(".cv-project-open").first().click();
  await settle(page);
  await page.locator(".cv-panel .cv-tabs button", { hasText: "Discover devices" }).click();
  const d = page.locator("details.cv-discover-advanced");
  if (!(await d.evaluate((el) => el.open))) { await d.locator("summary").click(); await settle(page); }
  await page.waitForSelector('[data-region="whatif"]');
};
await open();
const panel = page.locator('[data-region="whatif"]');
const timelineRegion = page.locator('[data-region="run-timeline"]');
const row = (id) => timelineRegion.locator(`li[data-run="${id}"]`);
const choose = async (id) => { await row(id).locator(".cv-timeline-run").click(); await settle(page); };
const chosenRun = () => panel.locator('[data-region="chosen-run"]');

await timelineRegion.locator("li[data-run]").first().waitFor();
const checkable = await timelineRegion.locator("li[data-run]").evaluateAll((ls) => ls.map((l) => `${l.getAttribute("data-run")}:${l.getAttribute("data-checkable")}`));
check("only runs that collected are offered, newest first", JSON.stringify(checkable) === '["col-3:no","col-2:yes","col-1:yes","col-0:no"]' && (await chosenRun().getAttribute("data-run")) === "col-2", JSON.stringify(checkable));
check("the panel keeps no run picker of its own", (await panel.locator('[data-field="whatif-run"]').count()) === 0 && (await page.locator('[data-region="run-timeline"]').count()) === 1);
await choose("col-3");
check("a run still going, chosen on the timeline, is not modelled, and the panel says why", (await chosenRun().getAttribute("data-refused")) === "col-3" && ((await chosenRun().textContent()) ?? "").includes("still running") && (await panel.locator('[data-action="whatif-go"]').isDisabled()));
await choose("col-2");

// What changed since it last worked is asked on the run timeline, for the
// run in focus; the panel has no button of its own for it.
check("the panel keeps no what-changed button of its own", (await panel.locator('[data-action="what-changed"], [data-region="what-changed"]').count()) === 0 && (await page.locator('[data-action="since-worked"]').count()) === 1);
const wc = timelineRegion;
await wc.locator('[data-action="since-worked"]').click();
await wc.locator('[data-region="what-changed-answer"]').waitFor();
/** A run as the window names it, and as a file's name carries it: by when
 *  it began, never by the id it is kept under. */
const nameOfRun = (ms) => page.evaluate(async (at) => (await import("/src/lib/runName.ts")).runName(at), ms);
const inFileName = (name) => name.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "");
check("what changed names the run it compares with, the one marked as working, and lists a link lost and a device not visited", (await calls("what_changed")).at(-1).args.runId === "col-2" && ((await wc.locator('[data-hint="what-changed-against"]').textContent()) ?? "").includes(`compared with the run of ${await nameOfRun(runs[1].startedMs)}`) && ((await wc.locator('[data-hint="what-changed-notvisited"]').textContent()) ?? "").includes("ACC-9") && (await wc.locator('li[data-kind="link"]').count()) === 1);
check("Model it needs something to take down first", (await panel.locator('[data-action="whatif-go"]').isEnabled()) && (await (async () => { await panel.locator('[data-action="whatif-go"]').click(); return (await panel.locator('[data-hint="whatif-problem"]').count()) === 1; })()));
check("and nothing was asked of the backend", (await calls("whatif_failure")).length === 0);

// Failure mode.
await panel.locator('[data-field="whatif-devices"]').fill("DIST-2, ACC-3");
await panel.locator('[data-field="whatif-links"]').fill("DIST-1 Po13\nbare");
await panel.locator('[data-action="whatif-go"]').click();
check("a link line without an interface is refused on the page", (await panel.locator('[data-hint="whatif-problem"]').innerText()).includes("bare") && (await calls("whatif_failure")).length === 0);
await panel.locator('[data-field="whatif-links"]').fill("DIST-1 Po13");
await panel.locator('[data-field="whatif-flows"]').fill("10.30.0.5 -> 203.0.113.10");
await panel.locator('[data-action="whatif-go"]').click();
await panel.locator('[data-region="whatif-answer"]').waitFor();
const sent = (await calls("whatif_failure")).at(-1).args;
check("the failure is sent with the run, devices, links and flows", sent.projectId === "whatif" && sent.runId === "col-2" && JSON.stringify(sent.downDevices) === '["DIST-2","ACC-3"]' && JSON.stringify(sent.downLinks) === '[{"device":"DIST-1","interface":"Po13"}]' && JSON.stringify(sent.flows) === '[{"from":"10.30.0.5","to":"203.0.113.10"}]', JSON.stringify(sent));
const order = await panel.locator('[data-region="whatif-answer"]').evaluate((el) => {
  const pos = (sel) => { const n = el.querySelector(sel); return n ? [...el.querySelectorAll("*")].indexOf(n) : -1; };
  return { limits: pos('[data-region="whatif-limits"]'), prefixes: pos('[data-region="whatif-prefixes"]'), flows: pos('[data-region="whatif-flows"]') };
});
check("the limits come before any result", order.limits >= 0 && order.limits < order.prefixes && order.prefixes < order.flows, JSON.stringify(order));
check("every limit is listed", (await panel.locator('[data-region="whatif-limits"] li').count()) === 3);
const prow = panel.locator('[data-region="whatif-prefixes"] tbody tr').first();
check("a prefix says what it lost and cites device, command and time", (await prow.innerText()).includes("10.30.0.0/24") && (await prow.locator('[data-field="cites"]').innerText()) === "ACC-3: show ip route (2025-08-24 01:46:52)");
check("the times are said for what they are", (await panel.locator('[data-hint="whatif-times"]').innerText()).includes("Corelens's clock when each reply arrived"));
const rows = await panel.locator('[data-region="whatif-flows"] tbody tr').evaluateAll((trs) => trs.map((r) => ({ result: r.getAttribute("data-result"), text: r.innerText })));
check("a flow with no path left says so, and one unchanged says that", rows[0].result === "no_path_in_collected_routes" && rows[0].text.includes("no path in the collected routes") && rows[0].text.includes("no path") && rows[1].result === "unchanged");
check("a part withheld for a secret is said", (await panel.locator('[data-region="whatif-withheld"]').innerText()).includes("ACC-3 routes"));
check("failure mode has no change summary", (await panel.locator('[data-region="whatif-change"]').count()) === 0);

// A name the run does not hold is refused with the real names.
await panel.locator('[data-field="whatif-devices"]').fill("GHOST");
await panel.locator('[data-action="whatif-go"]').click();
await panel.locator('[data-hint="whatif-problem"]').waitFor();
check("an invented device is refused with the names the run holds", (await panel.locator('[data-hint="whatif-problem"]').innerText()).includes("DIST-1, DIST-2, ACC-3") && !(await panel.locator('[data-hint="whatif-problem"]').innerText()).includes("col-2") && (await panel.locator('[data-region="whatif-answer"]').count()) === 0);

// Markdown export.
await panel.locator('[data-field="whatif-devices"]').fill("DIST-2");
await panel.locator('[data-action="whatif-go"]').click();
await panel.locator('[data-region="whatif-answer"]').waitFor();
await panel.locator('[data-action="whatif-export"]').click();
await page.waitForSelector('[data-hint="whatif-note"]');
const target = (await calls("pick_export_target")).at(-1).args;
const md = Buffer.from((await calls("save_export")).at(-1).args.contentsB64, "base64").toString("utf8");
check("the export goes to the project's export folder", target.folder === "/nowhere/exports", JSON.stringify(target));
check("the export is named for the run and the question, and puts the limits first", target.filename === `what-if-${inFileName(await nameOfRun(runs[0].startedMs))}-failure-dist-2-dist-1-po13.md` && md.includes(`The collection run of ${await nameOfRun(runs[0].startedMs)}.`) && md.indexOf("What this does not do") > 0 && md.indexOf("What this does not do") < md.indexOf("Prefixes with no way left"));
check("and carries the prefix with its cite", md.includes("10.30.0.0/24") && md.includes("show ip route"));

// Change mode.
await panel.locator('[data-field="whatif-mode"]').selectOption("change");
check("change mode says firewall edits are not yet modelled", (await panel.locator('[data-hint="whatif-firewall"]').innerText()).includes("not yet modelled"));
check("switching mode clears the old answer", (await panel.locator('[data-region="whatif-answer"]').count()) === 0);
await panel.locator('[data-field="whatif-device"]').fill("DIST-1");
await panel.locator('[data-field="whatif-lines"]').fill("router bgp 65000");
await panel.locator('[data-action="whatif-go"]').click();
await panel.locator('[data-region="whatif-change"]').waitFor();
check("0 of 1 modelled is said, and not as nothing breaks", (await panel.locator('[data-field="whatif-summary"]').innerText()).includes("0 of 1 lines modelled") && (await panel.locator('[data-hint="whatif-partial"]').count()) === 1 && (await panel.locator('[data-hint="whatif-prefixes-none"]').innerText()).includes("is not an all-clear") && !(await panel.innerText()).includes("No prefix loses its way"));
check("the unmodelled line is marked, with why", (await panel.locator('[data-region="whatif-lines"] [data-modelled="no"]').innerText()).includes("not a line kind the model holds"));
const changeSent = (await calls("whatif_change")).at(-1).args;
check("the change is sent with the device and its lines", changeSent.device === "DIST-1" && JSON.stringify(changeSent.lines) === '["router bgp 65000"]' && changeSent.runId === "col-2", JSON.stringify(changeSent));
await panel.locator('[data-action="whatif-export"]').click();
await page.waitForFunction(() => window.__calls.filter((c) => c.cmd === "save_export").length >= 2);
const changeMd = Buffer.from((await calls("save_export")).at(-1).args.contentsB64, "base64").toString("utf8");
check("the export of a partly modelled change is not an all-clear, and says why the line is not modelled", changeMd.includes("is not an all-clear") && !changeMd.includes("No prefix loses its way") && changeMd.includes("not a line kind the model holds"), changeMd.slice(0, 400));
await panel.locator('[data-field="whatif-lines"]').fill("interface Vlan30\n  shutdown");
await panel.locator('[data-action="whatif-go"]').click();
await page.waitForSelector('[data-region="whatif-flows"]');
check("a modelled shutdown shows its flow with no path and no partial warning", (await panel.locator('[data-field="whatif-summary"]').innerText()) === "1 of 2 lines modelled; the rest not shown" && (await panel.locator('[data-region="whatif-flows"] [data-result="no_path_in_collected_routes"]').count()) === 1);

// A run in focus that cannot be modelled is not handed to the chat either,
// and the newest is not put in its place.
for (const id of ["col-0", "col-3"]) {
  await choose(id);
  check(`with ${id} in focus, which cannot be modelled, the chat is not offered the what-if`, (await chosenRun().getAttribute("data-refused")) === id && (await panel.locator('[data-action="whatif-ask"]').isDisabled()));
}

// The chat, over the older run the engineer picks: the request names that run and the flows, not the newest.
await choose("col-1");
await panel.locator('[data-field="whatif-flows"]').fill("10.30.0.5 203.0.113.10");
await panel.locator('[data-action="whatif-ask"]').click();
await settle(page);
const chatInput = page.locator(".cv-ai-chat-input");
const asked = (await chatInput.count()) ? await chatInput.inputValue() : "";
check("the chat opens with the request, naming the tool and the lines, for the engineer to send", asked.includes("what_if") && asked.includes("DIST-1") && asked.includes("shutdown"), asked.slice(0, 200));
check("and it names the run picked and the flows, not the newest", asked.includes(`the collection run of ${await nameOfRun(runs[1].startedMs)} (run_id col-1)`) && !asked.includes("newest") && asked.includes("10.30.0.5 -> 203.0.113.10"), asked.slice(0, 300));
check("nothing was sent to a provider by that alone", (await calls("ai_chat_send")).length === 0);

// No agreed provider: no ask.
await page.evaluate(() => sessionStorage.setItem("ai-off", "1"));
await open();
check("the assistant is not offered without an agreed provider", (await page.locator('[data-region="whatif-ask"]').count()) === 0);

await browser.close();
console.log(failures ? `\n${failures} failed` : "\nall passed");
process.exit(failures ? 1 : 0);
