// A diagnosis's fix plan reviewed step by step, against a stubbed backend
// that records what the page sends and lets the harness play Rust's events:
// a step that waits for the one before it on its device says so, a step
// being proposed says that, a step nothing is proposing can be proposed;
// Review fix plan opens the plan's first waiting step whichever proposal
// was made first; a decided step's dialog says what was decided and stays
// until Close, which goes on to the plan's next waiting step. Invented
// names and documentation-range addresses only.
import { chromium, settle } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const project = {
  meta: { id: "p1", name: "Example project", createdAt: NOW, updatedAt: NOW },
  document: {
    nodes: [1, 2, 3, 4, 5].map((n) => ({ id: `n${n}`, type: "device", position: { x: 160 * n, y: 220 }, data: { label: `SW${n}`, deviceType: "switch", site: "HQ", tags: [], addresses: [{ id: `a${n}`, label: "Management", address: `192.0.2.${10 + n}`, isPrimary: true }] } })),
    edges: [],
    probes: [],
    canvas: {},
  },
};

const step = (seq, device, port, over = {}) => ({
  seq, cause: `trunk_vlan_pruned|${device}`, device, kind: "change", title: `Allow VLAN 20 on ${port} of ${device}`,
  commands: [`interface ${port}`, " switchport trunk allowed vlan add 20"], verify: [`show interfaces ${port} switchport`],
  impact: "VLAN 20 is carried again.", rollback: "Snapshot first; one click rolls back.", risk: "High: can stop traffic; type the device's name to approve.",
  status: "ready", note: "", proposalId: null, ...over,
});

// Steps 1 and 2 are on one switch: the second waits for the first. Steps 3
// and 4 are on switches of their own and were proposed beside step 1; the
// device of step 5 is still being read; step 6 was left by an app closed
// before its turn.
const report = {
  id: "d7",
  scope: { kind: "project" },
  depth: "quick",
  symptom: "phones get no IP",
  startedMs: NOW,
  finishedMs: NOW + 9000,
  cancelled: false,
  summary: ["5 of 5 devices in the whole project checked (quick run)."],
  devices: [1, 2, 3, 4, 5].map((n) => ({ name: `SW${n}`, address: `192.0.2.${10 + n}`, platform: "cisco_ios", reached: true, error: null, commandsRun: 22, commandsFailed: 0 })),
  causes: [],
  findings: [],
  passed: [],
  notChecked: [],
  plan: [
    step(1, "SW1", "Gi1/0/1", { status: "proposed", proposalId: "c1" }),
    step(2, "SW1", "Gi1/0/2"),
    step(3, "SW2", "Gi1/0/1", { status: "proposed", proposalId: "c3" }),
    step(4, "SW3", "Gi1/0/1", { status: "proposed", proposalId: "c4" }),
    step(5, "SW4", "Gi1/0/1"),
    step(6, "SW5", "Gi1/0/1"),
    // Left by step 3, on the same switch, once nobody decided that one.
    step(7, "SW2", "Gi1/0/2"),
  ],
  queue: { 2: { state: "waits", after: 1 }, 5: { state: "proposing" } },
  diff: null,
  path: null,
  playbooks: ["cisco_ios@4"],
  tables: {},
};

// The proposals were made in another order than the plan's: step 4's
// first, then step 3's, then step 1's.
const MADE = { c4: NOW + 100, c3: NOW + 200, c1: NOW + 300, c2: NOW + 900 };
const change = (id, n, device, port, status) => ({
  id, projectId: "p1", kind: "change", source: "diagnose", proposer: "Corelens Diagnose (fix plan of run d7)", reason: `Diagnosis d7, fix plan step ${n}: Allow VLAN 20 on ${port} of ${device}.`,
  createdMs: MADE[id], deadlineMs: Date.now() + 600000, status, decidedMs: status === "pending" ? null : NOW + 1000, decidedBy: "", note: status === "denied" ? "Denied by the engineer." : "",
  targets: [{ seq: 0, device, address: "192.0.2.11", platform: "ciscoIos", platformName: "Cisco IOS / IOS-XE", commands: [`interface ${port}`, " switchport trunk allowed vlan add 20"], verifyCommands: [], verifyRatings: [], assessment: { class: "high", hardBlocks: [], summary: "Can stop traffic: interfaces, routing, access lists or spanning tree; type the device's name to approve." }, predicted: [], predictedIsModel: true, rollbackPlan: "", status: status === "pending" ? "pending" : status === "done" ? "verified" : "denied", message: "", snapshot: "", actual: [], push: [], verification: [], rollback: [], confirmByMs: null, updatedMs: NOW }],
});

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1500, height: 1000 } });
await page.addInitScript(({ p, rep }) => {
  window.__calls = [];
  window.__listeners = {};
  window.__report = rep;
  let next = 1;
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback(cb) { const id = next++; window[`_${id}`] = cb; return id; },
    invoke(cmd, args = {}) {
      window.__calls.push({ cmd, args });
      if (cmd === "plugin:event|listen") { const eid = next++; (window.__listeners[args.event] ??= []).push({ eid, handler: args.handler }); return Promise.resolve(eid); }
      if (cmd === "plugin:event|unlisten") { window.__listeners[args.event] = (window.__listeners[args.event] ?? []).filter((l) => l.eid !== args.eventId); return Promise.resolve(); }
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "save_project") return Promise.resolve();
      if (cmd === "load_project") return Promise.resolve({ meta, document_version: 1, document: p.document });
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1" });
      if (cmd === "app_info") return Promise.resolve({ version: "2.32.0", dataDir: "/nowhere", documentVersion: 1 });
      if (cmd === "mcp_status") return Promise.resolve({ enabled: false, listening: false, error: null, executable: "x", setups: [] });
      if (cmd === "ai_settings") return Promise.resolve({ chatEnabled: false, agreed: false, provider: "anthropic", models: { anthropic: "x", openai: "x", ollama: "x" }, keys: { anthropic: false, openai: false } });
      if (cmd === "ai_chat_history") return Promise.resolve({ rows: [], session: { inputTokens: 0, outputTokens: 0 }, running: false });
      if (cmd === "diagnose_specialists" || cmd === "diagnose_preview" || cmd === "diagnose_patterns") return Promise.resolve([]);
      if (cmd === "diagnose_list") return Promise.resolve([{ id: "d7", scope: "the whole project", startedMs: Date.now() - 60000, source: "operator", critical: 4, warning: 0, topCause: "VLAN 20 is not allowed", cancelled: false }]);
      if (cmd === "diagnose_get") return Promise.resolve(window.__report);
      if (cmd === "diagnose_propose" || cmd === "change_decide") return Promise.resolve(null);
      return Promise.resolve([]);
    },
  };
  window.__emit = (event, payload) => {
    for (const { handler } of window.__listeners[event] ?? []) if (window[`_${handler}`]) window[`_${handler}`]({ event, id: handler, payload });
  };
}, { p: project, rep: report });
page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);
await page.locator(".cv-project-open").first().click();
await settle(page);

const sent = (cmd) => page.evaluate((c) => window.__calls.filter((x) => x.cmd === c), cmd);
const emit = (event, payload) => page.evaluate(([e, p]) => window.__emit(e, p), [event, payload]);
const panel = page.locator('[data-region="diagnose"]');
const rep = panel.locator('[data-region="diagnose-report"]');
const dialog = page.locator('[data-region="change-approval"]');
const stepLine = (n) => rep.locator(`[data-step="${n}"]`);
const heading = () => dialog.locator("h2").innerText();

await page.locator('[data-action="diagnose-open"]').click();
await settle(page);
await panel.locator('[data-action="diagnose-open-report"]').first().click();
await settle(page);
// Made in another order than the plan's.
for (const [id, n, device] of [["c4", 4, "SW3"], ["c3", 3, "SW2"], ["c1", 1, "SW1"]]) await emit("corelens://change", change(id, n, device, "Gi1/0/1", "pending"));
await settle(page);

// ------------------------------------------------- where each step stands
check("the report is shown with its seven steps", (await rep.locator('[data-region="diagnose-plan"] > li').count()) === 7);
check("a proposed step waits for approval", (await stepLine(1).getAttribute("data-state")) === "pending" && /waiting for your approval/.test(await stepLine(1).innerText()));
{
  const said = await stepLine(2).innerText();
  check("a step behind another on its device says which step it waits for, not that it is being proposed",
    (await stepLine(2).getAttribute("data-state")) === "queued" && /waits for step 1/.test(said) && !/being proposed/.test(said), said.split("\n")[0]);
  check("and has nothing to open or propose yet", (await stepLine(2).locator("button").count()) === 0);
}
check("a step whose device is being read says it is being proposed", (await stepLine(5).getAttribute("data-state")) === "ready" && /being proposed/.test(await stepLine(5).innerText()) && (await stepLine(5).locator("button").count()) === 0);
{
  const said = await stepLine(6).innerText();
  check("a step nothing is proposing says so and can be proposed",
    (await stepLine(6).getAttribute("data-state")) === "left" && /not proposed: nothing is proposing it now/.test(said) && !/being proposed/.test(said)
      && (await stepLine(6).locator('[data-action="diagnose-propose-again"]').allInnerTexts()).join() === "Propose", said.split("\n")[0]);
  await stepLine(6).locator('[data-action="diagnose-propose-again"]').click({ timeout: 5000 }).catch(() => undefined);
  await settle(page);
  check("Propose names the run and that step", JSON.stringify((await sent("diagnose_propose")).at(-1)?.args) === '{"runId":"d7","seq":6}');
}
check("Review fix plan counts the three that wait", /Review fix plan \(3\)/.test(await rep.locator('[data-action="diagnose-review"]').innerText()));
check("the plan says steps on one device come one after another", /Steps on one device are proposed one after another/.test(await rep.innerText()));

// ------------------------------------------------- the review, in the plan's order
await rep.locator('[data-action="diagnose-review"]').click();
await settle(page);
check("Review fix plan opens step 1, though its proposal was made last", (await dialog.getAttribute("data-change")) === "c1", await dialog.getAttribute("data-change").catch(() => "no dialog"));
check("a waiting step's dialog asks the question", (await heading()) === "Approve a configuration change?" && (await dialog.getAttribute("aria-label")) === "Approve a configuration change?");
await dialog.locator('[data-action="change-deny"]').click();
await settle(page);
check("Deny sends the decision for that change and approves nothing", JSON.stringify((await sent("change_decide")).map((c) => [c.args.id, c.args.approve])) === '[["c1",[]]]', JSON.stringify((await sent("change_decide")).map((c) => c.args)));
await emit("corelens://change", change("c1", 1, "SW1", "Gi1/0/1", "denied"));
await settle(page);
{
  const title = await heading();
  check("once denied the dialog stays on that step and its heading says it was denied",
    (await dialog.getAttribute("data-change")) === "c1" && title === "Configuration change: denied" && (await dialog.getAttribute("aria-label")) === title && !/Approve/.test(title), title);
  check("and offers Close, with nothing left to approve", (await dialog.locator('[data-action="change-close"]').count()) === 1 && (await dialog.locator('[data-action="change-approve"]').count()) === 0);
}
// Step 1 has ended, so Rust proposes step 2 and tells the window.
await page.evaluate(() => {
  const r = window.__report;
  window.__report = { ...r, plan: r.plan.map((s) => (s.seq === 2 ? { ...s, status: "proposed", proposalId: "c2" } : s)), queue: { 5: { state: "proposing" } } };
});
await emit("corelens://diagnose", { runId: "d7", projectId: "p1", kind: "plan", scope: "", devices: [], device: "", state: "", done: 0, total: 0, command: "", summary: [], error: "" });
await emit("corelens://change", change("c2", 2, "SW1", "Gi1/0/2", "pending"));
await settle(page);
check("the step that waited is proposed once the one before it ended", (await stepLine(2).getAttribute("data-state")) === "pending" && (await stepLine(1).getAttribute("data-state")) === "denied");
await dialog.locator('[data-action="change-close"]').click();
await settle(page);
check("Close goes on to step 2, the plan's next, though steps 3 and 4 were proposed before it", (await dialog.getAttribute("data-change")) === "c2", await dialog.getAttribute("data-change").catch(() => "no dialog"));
check("nothing was decided by going on", (await sent("change_decide")).length === 1);
await emit("corelens://change", change("c2", 2, "SW1", "Gi1/0/2", "done"));
await settle(page);
check("a step carried out says so in its heading", (await heading()) === "Configuration change: done", await heading());
await dialog.locator('[data-action="change-close"]').click();
await settle(page);
check("then step 3", (await dialog.getAttribute("data-change")) === "c3", await dialog.getAttribute("data-change").catch(() => "no dialog"));
await emit("corelens://change", { ...change("c3", 3, "SW2", "Gi1/0/1", "timedOut"), note: "" });
await settle(page);
check("a step not decided in time says so in its heading", (await heading()) === "Configuration change: not decided in time (denied)", await heading());
await dialog.locator('[data-action="change-close"]').click();
await settle(page);
check("then step 4", (await dialog.getAttribute("data-change")) === "c4", await dialog.getAttribute("data-change").catch(() => "no dialog"));
await emit("corelens://change", change("c4", 4, "SW3", "Gi1/0/1", "denied"));
await settle(page);
await dialog.locator('[data-action="change-close"]').click();
await settle(page);
check("after the last waiting step the dialog closes", (await dialog.count()) === 0);
{
  const said = async (n) => (await stepLine(n).innerText()).split("\n")[0];
  check("a denied step says it was denied, one nobody decided says that", /denied/.test(await said(4)) && !/timed out|in time/.test(await said(4)) && /not decided in time/.test(await said(3)), `${await said(4)} | ${await said(3)}`);
  check("a step behind the undecided one says which step left it", /step 3 was left undecided/.test(await said(7)) && (await stepLine(7).getAttribute("data-state")) === "left", await said(7));
}
check("and the plan shows what became of each step", JSON.stringify(await rep.locator('[data-region="diagnose-plan"] > li').evaluateAll((els) => els.map((e) => e.getAttribute("data-state")))) === '["denied","done","timedOut","denied","ready","left","left"]',
  JSON.stringify(await rep.locator('[data-region="diagnose-plan"] > li').evaluateAll((els) => els.map((e) => e.getAttribute("data-state")))));
check("only the one denial was sent", (await sent("change_decide")).length === 1);

// A step through a vendor's API stands where its change does: read again
// when that moves, never left at "proposed" once it was decided.
{
  const plan = { runId: "d7", projectId: "p1", kind: "plan", scope: "", devices: [], device: "", state: "", done: 0, total: 0, command: "", summary: [], error: "" };
  const at = (status) => page.evaluate(([s]) => { window.__report = { ...window.__report, api: { 8: s } }; }, [status]);
  await page.evaluate(([s]) => { window.__report = { ...window.__report, plan: [...window.__report.plan, s] }; },
    [step(8, "SW6", "port 3", { kind: "api", commands: [], status: "proposed", apiProposalId: "a8" })]);
  await at("pending");
  await emit("corelens://diagnose", plan);
  await settle(page);
  check("a step proposed through an API waits for approval", (await stepLine(8).getAttribute("data-state").catch(() => "")) === "api_pending", await stepLine(8).innerText().catch(() => "no step"));
  await at("denied");
  await emit("corelens://api-change", { id: "a8", projectId: "p1", source: "diagnose", proposer: "x", createdMs: NOW, status: "denied", decidedMs: NOW, decidedBy: "", note: "", touchesSecret: false, downloads: [], exchanges: [], snapshots: [], verified: [], deployments: [], proposal: { target: "meraki", title: "x", why: "x", steps: [], touches: {} } });
  await settle(page);
  check("and says it was denied once it was", (await stepLine(8).getAttribute("data-state")) === "api_denied" && (await stepLine(8).innerText()).includes("denied: nothing was sent"), await stepLine(8).innerText());
}

await browser.close();
console.log(failures === 0 ? "\nall ok" : `\n${failures} failure(s)`);
process.exit(failures === 0 ? 0 : 1);
