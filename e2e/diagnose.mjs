// Diagnose network against a stubbed backend that records what the page
// sends and lets the harness play Rust's events: the top bar's Diagnose
// and its form, live progress per device and Stop, the report (summary,
// ranked causes with evidence, fix plan, findings, what could not be
// checked), Review fix plan opening the approval dialog, Propose again,
// Markdown and PDF export, Ask AI to explain, and the Diagnose buttons on a
// device, a link, the inspector and two selected devices. Invented names
// and documentation-range addresses only.
import { chromium } from "playwright";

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
    nodes: [
      { id: "n1", type: "device", position: { x: 260, y: 220 }, data: { label: "SW1", deviceType: "switch", site: "HQ", tags: [], addresses: [{ id: "a1", label: "Management", address: "192.0.2.10", isPrimary: true }] } },
      { id: "n2", type: "device", position: { x: 620, y: 220 }, data: { label: "SW2", deviceType: "switch", site: "HQ", tags: [], addresses: [{ id: "a2", label: "Management", address: "192.0.2.11", isPrimary: true }] } },
    ],
    edges: [{
      id: "e1", source: "n1", target: "n2", sourceHandle: "r", targetHandle: "l", type: "live",
      data: { sourcePortLabel: "Gi0/1", targetPortLabel: "Gi1/0/1", label: "", pathType: "straight", direction: "none", width: 2, color: "#7c8fa3", enabled: true, maintenance: false, lineStyle: "solid", healthRule: { type: "manual", manualStatus: "healthy" } },
    }],
    probes: [],
    canvas: {},
  },
};

const report = {
  id: "d1",
  scope: { kind: "project" },
  depth: "quick",
  symptom: "phones get no IP",
  startedMs: NOW,
  finishedMs: NOW + 9000,
  cancelled: false,
  summary: ["1 of 2 device(s) in the whole project checked (quick run).", "2 critical and 0 warning finding(s); 31 check(s) passed.", "Most likely cause: VLAN 20 is not allowed on SW2 Gi1/0/1 (the trunk to SW1) (95% confidence)."],
  devices: [
    { name: "SW1", address: "192.0.2.10", platform: "cisco_ios", reached: true, error: null, commandsRun: 22, commandsFailed: 0 },
    { name: "SW2", address: "192.0.2.11", platform: "", reached: false, error: "There is no route from this computer to 192.0.2.11", commandsRun: 0, commandsFailed: 0 },
  ],
  symptomPlaybook: "no-ip-address@1",
  timeline: [
    { atMs: NOW + 3000, title: "Quick checks on 1 of 2 device(s)", detail: "22 answers read so far; no cause found yet" },
    { atMs: NOW + 3100, title: "Deeper", detail: "No cause came out a warning with at least 80% confidence, so the rest of each playbook's commands are asked." },
    { atMs: NOW + 9000, title: "Full checks on 1 of 2 device(s)", detail: "40 answers read so far; most likely: VLAN 20 is not allowed (95% confidence)" },
  ],
  specialists: [
    { id: "switching", title: "Switching and spanning tree", called: true, passed: 9, findings: 1, worst: "critical", notChecked: 0, causes: ["VLAN 20 is not allowed on SW2 Gi1/0/1 (the trunk to SW1)"] },
    { id: "routing", title: "Routing (OSPF, BGP, EIGRP)", called: false, passed: 3, findings: 0, worst: null, notChecked: 1, causes: [] },
  ],
  seenBefore: [
    { pattern: 7, savedMs: NOW - 7 * 86400000, cause: "trunk_vlan_pruned", title: "VLAN missing on one end of a trunk", platform: "cisco_ios", foundNow: true, sameProject: true, symptom: "printers get no IP", commands: ["interface Gi1/0/2", " switchport trunk allowed vlan add 30"], runId: "d0" },
    { pattern: 3, savedMs: NOW - 30 * 86400000, cause: "dhcp_helper", title: "DHCP relay missing on a VLAN", platform: "cisco_ios", foundNow: false, sameProject: false, symptom: "", commands: [], runId: "" },
  ],
  hypotheses: [
    { cause: "dhcp_helper", title: "DHCP relay missing on a VLAN", status: "ruled_out", why: "The VLAN's gateway does not relay DHCP to the server.", found: null },
    { cause: "trunk_vlan_pruned", title: "VLAN 20 is not allowed on SW2 Gi1/0/1 (the trunk to SW1)", status: "found", why: "The VLAN is missing on a trunk.", found: "trunk_vlan_pruned|x.trunk_vlan_mismatch|sw2|gi1/0/1|20" },
    { cause: "svi_down", title: "A VLAN interface down", status: "not_checked", why: "The VLAN's gateway interface is down.", found: null },
  ],
  causes: [{ id: "trunk_vlan_pruned|x.trunk_vlan_mismatch|sw2|gi1/0/1|20", title: "VLAN 20 is not allowed on SW2 Gi1/0/1 (the trunk to SW1)", severity: "critical", confidence: 0.95, why: "The VLAN exists on both switches but only one end of the trunk carries it.", findings: ["x.trunk_vlan_mismatch|sw2|gi1/0/1|20", "x.fhrp_split|sw1|192.0.2.129"], supporting: ["SW2: allowed: 1,10", "SW1 — SW1, SW2 are all active for gateway 192.0.2.129"], rulingOut: ["No interface errors on SW2, so it is not a bad cable."] }],
  findings: [
    { id: "x.trunk_vlan_mismatch|sw2|gi1/0/1|20", check: "x.trunk_vlan_mismatch", title: "VLAN missing on one end of a trunk", layer: "l2", severity: "critical", device: "SW2", says: "SW2 Gi1/0/1 does not carry VLAN 20", fields: {}, evidence: ["allowed: 1,10"], cites: [{ device: "SW2", command: "show interfaces trunk", atMs: NOW - 120000, table: "trunks" }, { device: "SW1", command: "show interfaces trunk", atMs: NOW - 100000 }] },
    { id: "x.known_advisory|sw1|example-sa-1", check: "x.known_advisory", title: "A published security advisory affects its software version", layer: "health", severity: "warning", device: "SW1", says: "SW1 runs 17.9.1, which EXAMPLE-SA-1 affects: a made-up flaw for this harness (the vendor rates it High). Fixed in 17.9.4a. Source: https://example.invalid/EXAMPLE-SA-1", fields: { advisory: "EXAMPLE-SA-1", version: "17.9.1" }, evidence: ["SW1 reports software 17.9.1"] },
    { id: "x.fhrp_split|sw1|192.0.2.129", check: "x.fhrp_split", title: "Gateway redundancy split", layer: "l3", severity: "critical", device: "SW1", says: "SW1, SW2 are all active for gateway 192.0.2.129", fields: {}, evidence: [] },
  ],
  passed: [{ check: "l2.err_disabled", title: "Port err-disabled", layer: "l2", devices: ["SW1"], says: "No port is err-disabled." }],
  notChecked: [{ device: "SW2", check: "*", why: "There is no route from this computer to 192.0.2.11" }],
  plan: [
    { seq: 1, cause: "trunk_vlan_pruned|x", device: "SW2", kind: "change", title: "Allow VLAN 20 on Gi1/0/1 of SW2", commands: ["interface Gi1/0/1", " switchport trunk allowed vlan add 20"], verify: ["show interfaces Gi1/0/1 switchport"], impact: "VLAN 20 is carried again.", rollback: "Snapshot first; one click rolls back.", risk: "Low: one interface", status: "proposed", note: "", proposalId: "c1" },
    { seq: 2, cause: "err|x", device: "SW1", kind: "change", title: "Fix by hand on SW1", commands: [], verify: [], impact: "", rollback: "", risk: "", status: "manual", note: "What the device said for interface is not a value Corelens will put into a command.", proposalId: null },
  ],
  diff: { previousId: "d0", previousMs: NOW - 86400000, new: ["x.trunk_vlan_mismatch|sw2|gi1/0/1|20"], resolved: ["SW1 — Gi0/3 is err-disabled (bpduguard)"], unchanged: 0 },
  path: null,
  playbooks: ["cisco_ios@1"],
  tables: {},
};

// An automatic run that went past the quick checks one check at a time and
// stopped at its budget: two checks asked, one hypothesis still unknown on
// a device, and the exact check it would ask next.
const investigated = {
  ...report,
  id: "d0",
  depth: "full",
  symptom: "staff cannot join the wifi",
  symptomPlaybook: "wifi-cannot-connect@2",
  hypotheses: [
    { cause: "aaa_down", title: "AAA server not answering", status: "not_checked", why: "802.1X needs RADIUS, which is not answering.", found: null, left: [{ device: "SW2", why: "over this run's budget of 22 commands per device" }], note: "" },
    { cause: "wlan_down", title: "A WLAN is shut down", status: "ruled_out", why: "The WLAN is shut down.", found: null, left: [], note: "" },
  ],
  investigation: {
    rounds: [
      { n: 1, check: "wireless.wlan_down", title: "A WLAN is shut down", devices: ["SW1"], commands: ["SW1: show wlan summary"], cost: 1, bearsOn: ["wlan_down"], why: "It bears on A WLAN is shut down (hypothesis 2), for 1 command on SW1.", alternatives: [], outcome: "Ruled out: A WLAN is shut down" },
      { n: 2, check: "l1.poe_fault", title: "PoE fault", devices: ["SW1"], commands: ["SW1: show power inline"], cost: 1, bearsOn: ["poe_fault"], why: "It bears on PoE fault (hypothesis 5), for 1 command on SW1.", alternatives: [], outcome: "Ruled out: PoE fault" },
    ],
    stopped: "Every device reached has been asked its budget of commands.",
    unknown: [{ cause: "aaa_down", title: "AAA server not answering", state: "not_checked", why: "SW2, SW3: over this run's budget of 22 commands per device", devices: [{ device: "SW2", why: "over this run's budget of 22 commands per device" }, { device: "SW3", why: "over this run's budget of 22 commands per device" }] }],
    next: { check: "services.aaa_down", title: "AAA server not answering", devices: ["SW2"], commands: ["SW2: show aaa servers"], cost: 1, settles: ["AAA server not answering"], why: "It would settle or support AAA server not answering for 1 command.", blocked: "over this run's budget of 22 commands per device" },
    byHand: [],
  },
};

// A run its checks settled: nothing more to ask, nothing to do by hand.
const settled = {
  ...investigated,
  id: "d9",
  investigation: { ...investigated.investigation, stopped: "Settled after 2 checks: A WLAN is shut down (90% confidence).", unknown: [], next: null, byHand: [], settled: true },
};

const change = (id, status) => ({
  id, projectId: "p1", kind: "change", source: "diagnose", proposer: "Corelens Diagnose (fix plan of run d1)", reason: "Diagnosis d1 — fix plan step 1",
  createdMs: Date.now(), deadlineMs: Date.now() + 600000, status, decidedMs: null, decidedBy: "", note: "",
  targets: [{ seq: 0, device: "SW2", address: "192.0.2.11", platform: "ciscoIos", platformName: "Cisco IOS / IOS-XE", commands: ["interface Gi1/0/1", " switchport trunk allowed vlan add 20"], verifyCommands: [], verifyRatings: [], assessment: { class: "high", hardBlocks: [], summary: "Can stop traffic: interfaces, routing, access lists or spanning tree; type the device's name to approve." }, predicted: [], predictedIsModel: true, rollbackPlan: "", status: status === "pending" ? "pending" : "denied", message: "", snapshot: "", actual: [], push: [], verification: [], rollback: [], confirmByMs: null, updatedMs: NOW }],
});

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1500, height: 1000 } });
await page.addInitScript(({ p, rep, inv, done }) => {
  window.__calls = [];
  window.__listeners = {};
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
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1", welcomeSeen: "1" });
      if (cmd === "app_info") return Promise.resolve({ version: "2.13.0", dataDir: "/nowhere", documentVersion: 1 });
      if (cmd === "mcp_status") return Promise.resolve({ enabled: false, listening: false, error: null, executable: "x", setups: [] });
      if (cmd === "ai_settings") return Promise.resolve({ chatEnabled: true, agreed: true, provider: "anthropic", models: { anthropic: "claude-opus-5-5", openai: "x", ollama: "x" }, keys: { anthropic: true, openai: false } });
      if (cmd === "ai_chat_history") return Promise.resolve({ rows: [], session: { inputTokens: 0, outputTokens: 0 }, running: false });
      if (cmd === "diagnose_start") return Promise.resolve(`d${window.__calls.filter((c) => c.cmd === "diagnose_start").length}`);
      if (cmd === "diagnose_cancel") return Promise.resolve(true);
      if (cmd === "diagnose_pattern_save") return Promise.resolve([]);
      if (cmd === "diagnose_specialists") return Promise.resolve([{ id: "switching", title: "Switching and spanning tree", about: "Ports and VLANs." }, { id: "routing", title: "Routing (OSPF, BGP, EIGRP)", about: "Neighbours." }]);
      if (cmd === "diagnose_preview") return Promise.resolve(args.depth === "auto"
        ? [{ platform: "cisco_ios", title: "Cisco IOS and IOS XE", first: ["show version", "show interfaces status", "show vlan brief"], then: ["show logging", "show ip arp"] }]
        : [{ platform: "cisco_ios", title: "Cisco IOS and IOS XE", first: ["show version", "show interfaces status", "show vlan brief", "show logging", "show ip arp"], then: [] }]);
      if (cmd === "diagnose_list") return Promise.resolve([{ id: "d0", scope: "the whole project", startedMs: Date.now() - 86400000, source: "operator", critical: 1, warning: 2, topCause: "Gi0/3 is err-disabled", cancelled: false }, { id: "d9", scope: "the whole project", startedMs: Date.now() - 2 * 86400000, source: "operator", critical: 0, warning: 1, topCause: "A WLAN is shut down", cancelled: false }]);
      if (cmd === "diagnose_get") return Promise.resolve(args.runId === "d0" ? inv : args.runId === "d9" ? done : rep);
      if (cmd === "diagnose_export_md") return Promise.resolve("# Diagnosis — Example project\n");
      if (cmd === "diagnose_export_pdf") return Promise.resolve([37, 80, 68, 70]);
      if (cmd === "diagnose_propose" || cmd === "change_decide") return Promise.resolve(null);
      if (cmd === "pick_export_target") return Promise.resolve({ token: "t1", path: "/nowhere/x" });
      if (cmd === "save_export") return Promise.resolve();
      return Promise.resolve([]);
    },
  };
  window.__emit = (event, payload) => {
    for (const { handler } of window.__listeners[event] ?? []) if (window[`_${handler}`]) window[`_${handler}`]({ event, id: handler, payload });
  };
}, { p: project, rep: report, inv: investigated, done: settled });
page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
await page.goto(URL, { waitUntil: "networkidle" });
await page.waitForTimeout(500);
await page.locator(".cv-project-open").first().click();
await page.waitForTimeout(800);

const sent = (cmd) => page.evaluate((c) => window.__calls.filter((x) => x.cmd === c), cmd);
const emit = (event, payload) => page.evaluate(([e, p]) => window.__emit(e, p), [event, payload]);
const progress = (over) => ({ runId: "d1", projectId: "p1", kind: "device", scope: "the whole project", devices: [], device: "", state: "", done: 0, total: 0, command: "", summary: [], error: "", ...over });
const panel = page.locator('[data-region="diagnose"]');

// ------------------------------------------------- the form
check("the top bar has Diagnose", (await page.locator('[data-action="diagnose-open"]').count()) === 1);
check("the panel is closed until asked for", (await panel.count()) === 0);
await page.locator('[data-action="diagnose-open"]').click();
await page.waitForTimeout(300);
check("Diagnose opens the panel on the whole project", (await panel.count()) === 1 && (await panel.locator('[data-field="diagnose-scope-project"]').isChecked()));
check("it lists earlier diagnoses", /Gi0\/3 is err-disabled/.test(await panel.locator('[data-region="diagnose-history"]').innerText()));
check("it says it only reads", /Read-only/.test(await panel.innerText()));
await panel.locator('[data-field="diagnose-scope-site"]').check();
check("one site offers the project's sites", (await panel.locator('[data-field="diagnose-site"] option', { hasText: "HQ" }).count()) === 1);
check("and waits for one to be chosen", await panel.locator('[data-action="diagnose-run"]').isDisabled());
// The form is as tall as what is in it: Run is in view when the panel opens.
{
  const fit = await page.evaluate(() => {
    const body = document.querySelector(".cv-diagnose-body").getBoundingClientRect();
    const run = document.querySelector('[data-action="diagnose-run"]').getBoundingClientRect();
    const tallest = Math.max(...[...document.querySelectorAll(".cv-diagnose-form > .cv-field")].map((f) => f.getBoundingClientRect().height));
    return { runBottom: Math.round(run.bottom), bodyBottom: Math.round(body.bottom), tallest: Math.round(tallest) };
  });
  check("Run diagnosis is in view without scrolling", fit.runBottom <= fit.bodyBottom, JSON.stringify(fit));
  check("and no field is taller than what it holds", fit.tallest < 90, JSON.stringify(fit));
}
// "The selected devices", chosen before anything is selected, then a device
// selected: the panel lists it, and Run was left disabled for good, because
// an empty list kept from the first moment was counted and found empty.
await page.evaluate(() => window.__cvStore.getState().selectNone());
await panel.locator('[data-field="diagnose-scope-devices"]').check();
await page.waitForTimeout(200);
await page.evaluate(() => window.__cvStore.getState().selectOnly("n1", null));
await page.waitForTimeout(300);
check("a device selected after the scope was chosen is named, and can be diagnosed",
  /SW1/.test(await panel.locator('[data-hint="diagnose-targets"]').innerText().catch(() => "")) && !(await panel.locator('[data-action="diagnose-run"]').isDisabled()),
  await panel.locator('[data-hint="diagnose-targets"]').innerText().catch(() => "no hint"));
await page.evaluate(() => window.__cvStore.getState().selectNone());
await panel.locator('[data-field="diagnose-scope-project"]').check();
check("a run starts as automatic: the quick checks first, deeper only when they find no cause",
  (await panel.locator('[data-field="diagnose-depth"]').inputValue()) === "auto",
  await panel.locator('[data-field="diagnose-depth"]').inputValue());
{
  const pv = panel.locator('[data-region="diagnose-preview"]');
  await pv.locator(":scope > summary").click();
  await pv.locator('[data-platform="cisco_ios"] > summary').click();
  const lines = await pv.locator('[data-platform="cisco_ios"] li').allInnerTexts();
  check("before anything is sent, the form shows what each platform will be asked, the deeper ones marked", lines.length === 5 && /^show version/.test(lines[0]) && /only if needed/.test(lines[3]) && (await sent("diagnose_preview")).at(-1)?.args.depth === "auto", lines.join(" | "));
  await panel.locator('[data-field="diagnose-budget"]').fill("2");
  check("a budget below what identifies a device is refused before Run", (await panel.locator('[data-hint="diagnose-budget-low"]').count()) === 1 && (await panel.locator('[data-action="diagnose-run"]').isDisabled()));
  await panel.locator('[data-field="diagnose-budget"]').fill("4");
  await page.waitForTimeout(100);
  const over = await pv.locator('[data-platform="cisco_ios"] li[data-over]').allInnerTexts();
  check("the preview marks what a budget leaves unsent", over.length === 1 && /show ip arp.*not sent/.test(over[0]) && /budget stops at 4/.test(await pv.locator('[data-platform="cisco_ios"] > summary').innerText()), over.join(" | "));
}
await panel.locator('[data-field="diagnose-focus-routing"]').check();
await page.waitForTimeout(200);
check("ticking a specialist narrows the preview to it", JSON.stringify((await sent("diagnose_preview")).at(-1)?.args.specialists) === '["routing"]');
await panel.locator('[data-field="diagnose-depth"]').selectOption("full");
await page.waitForTimeout(200);
check("the preview follows the depth", (await sent("diagnose_preview")).at(-1)?.args.depth === "full" && (await panel.locator('[data-region="diagnose-preview"] li[data-then]').count()) === 0);
await panel.locator('[data-field="diagnose-symptom"]').fill("phones get no IP");
await panel.locator('[data-action="diagnose-run"]').click();
await page.waitForTimeout(300);
const started = (await sent("diagnose_start")).at(-1)?.args;
check("Run sends the scope, the depth, the symptom, the budget and the specialists", started?.scope === "project" && started.depth === "full" && started.symptom === "phones get no IP" && started.budget === 4 && JSON.stringify(started.specialists) === '["routing"]', JSON.stringify(started));

// ------------------------------------------------- live progress and Stop
await emit("corelens://diagnose", progress({ kind: "started", devices: ["SW1", "SW2"] }));
await emit("corelens://diagnose", progress({ device: "SW1", state: "running", done: 4, total: 22, command: "show vlan brief" }));
await emit("corelens://diagnose", progress({ device: "SW2", state: "unreachable", error: "There is no route from this computer to 192.0.2.11" }));
await page.waitForTimeout(250);
const live = panel.locator('[data-region="diagnose-progress"]');
check("each device's progress is shown as it arrives", /SW1 reading · 4\/22 · show vlan brief/.test(await live.innerText()), await live.innerText());
check("a device not reached says why", (await live.locator('[data-device="SW2"][data-state="unreachable"]').count()) === 1 && /no route/.test(await live.innerText()));
const bar = Number(await live.locator("progress").getAttribute("value"));
check("the bar counts finished devices and commands", bar > 0.5 && bar < 0.6, String(bar));
await panel.locator('[data-action="diagnose-cancel"]').click();
await page.waitForTimeout(200);
check("Stop asks Rust to stop that run", (await sent("diagnose_cancel")).at(-1)?.args.runId === "d1");

// ------------------------------------------------- the report
await emit("corelens://diagnose", progress({ kind: "finished", summary: report.summary }));
await page.waitForTimeout(400);
const rep = panel.locator('[data-region="diagnose-report"]');
check("when it finishes the report is fetched and shown", (await sent("diagnose_get")).at(-1)?.args.runId === "d1" && (await rep.count()) === 1);
check("the summary leads", /Most likely cause: VLAN 20/.test(await rep.locator('[data-region="diagnose-summary"]').innerText()));
{
  const hyp = rep.locator('[data-region="diagnose-hypotheses"]');
  const statuses = await hyp.locator('li').evaluateAll((ls) => ls.map((l) => `${l.dataset.hypothesis}:${l.dataset.status}`));
  check("what the complaint's playbook considered is shown, each found, ruled out or not checked",
    statuses.join(",") === "dhcp_helper:ruled_out,trunk_vlan_pruned:found,svi_down:not_checked" && /Ruled out/.test(await hyp.innerText()), statuses.join(","));
}
{
  const tl = rep.locator('[data-region="diagnose-timeline"]');
  await tl.locator("summary").click();
  const steps = await tl.locator("li").allInnerTexts();
  check("how the run went is shown stage by stage, quick first and why it went deeper", steps.length === 3 && /^Quick checks/.test(steps[0]) && /Deeper/.test(steps[1]) && /How it went: 3 stages/.test(await tl.locator("summary").innerText()), steps.join(" | "));
  await rep.locator('details[data-severity="warning"] > summary').click();
  check("a known advisory is reported with the version and its source", /17\.9\.1.*EXAMPLE-SA-1.*Fixed in 17\.9\.4a.*example\.invalid/s.test(await rep.locator('[data-check="x.known_advisory"]').innerText()));
}
check("a run that never went past the quick checks shows no investigation",
  (await rep.locator('[data-region="diagnose-unknowns"]').count()) === 0 && (await rep.locator('[data-region="diagnose-next-check"]').count()) === 0 && (await rep.locator('[data-hint="diagnose-hypothesis-left"]').count()) === 0);
check("causes are ranked with their confidence", /95% confidence/.test(await rep.locator('[data-cause="trunk_vlan_pruned"]').innerText()));
await rep.locator('[data-cause="trunk_vlan_pruned"] details summary').first().click();
check("with the evidence behind them", /allowed: 1,10/.test(await rep.locator('[data-cause="trunk_vlan_pruned"]').innerText()));
check("the plan shows the exact commands", /switchport trunk allowed vlan add 20/.test(await rep.locator('[data-region="diagnose-plan"] [data-step="1"]').innerText()));
check("a step without a safe value is by hand, with no commands", (await rep.locator('[data-step="2"][data-state="manual"] pre').count()) === 0 && /by hand/.test(await rep.locator('[data-step="2"]').innerText()));
check("Review fix plan waits for a proposal to be pending", await rep.locator('[data-action="diagnose-review"]').isDisabled());
await emit("corelens://change", change("c1", "pending"));
await page.waitForTimeout(300);
check("a fix plan's proposal does not cover the report by itself", (await page.locator('[data-region="change-approval"]').count()) === 0);
check("a pending step says it waits for approval", (await rep.locator('[data-step="1"][data-state="pending"]').count()) === 1);
check("Review fix plan counts what waits", /Review fix plan \(1\)/.test(await rep.locator('[data-action="diagnose-review"]').innerText()));
await rep.locator('[data-action="diagnose-review"]').click();
await page.waitForTimeout(300);
check("and opens the approval dialog on it", (await page.locator('[data-region="change-approval"]').count()) === 1 && /SW2/.test(await page.locator('[data-region="change-approval"]').innerText()));
check("nothing was decided by opening it", (await sent("change_decide")).length === 0);
{
  const dlg = page.locator('[data-region="change-approval"]');
  const go = dlg.locator('[data-action="change-approve"]');
  check("a high-risk fix step asks for the device's name, unticked, and cannot be approved without it",
    (await dlg.locator('[data-region="change-high-risk"]').count()) === 1 && !(await dlg.locator('[data-field="change-tick"]').isChecked()) && (await go.isDisabled()));
  await dlg.locator('[data-field="change-tick"]').check();
  check("ticked but not typed, the fix step cannot be approved", await go.isDisabled());
  await dlg.locator('[data-field="change-typed"]').fill("SW2");
  await page.waitForTimeout(100);
  check("the step's device name typed exactly unlocks Approve", !(await go.isDisabled()));
  check("and typing it decided nothing", (await sent("change_decide")).length === 0);
}
await page.locator('[data-region="change-approval"] [data-action="change-deny"]').click().catch(() => undefined);
await page.waitForTimeout(200);
await emit("corelens://change", change("c1", "denied"));
await page.locator('[data-region="change-approval"] [data-action="change-close"]').click().catch(() => undefined);
await page.waitForTimeout(300);
check("a denied step can be proposed again", (await rep.locator('[data-step="1"][data-state="denied"] [data-action="diagnose-propose-again"]').count()) === 1);
await rep.locator('[data-action="diagnose-propose-again"]').click();
await page.waitForTimeout(200);
check("Propose again names the run and the step", JSON.stringify((await sent("diagnose_propose")).at(-1)?.args) === '{"runId":"d1","seq":1}');
{
  const sp = rep.locator('[data-region="diagnose-specialists"]');
  await sp.locator("summary").click();
  const sw = await sp.locator('[data-specialist="switching"]').innerText();
  check("the report says what each specialist looked at and found, and who was called on",
    /Switching and spanning tree \(called on\).*9 passed, 1 found, 0 not checked.*VLAN 20/s.test(sw) && (await sp.locator('[data-specialist="routing"][data-called="no"]').count()) === 1, sw);
}
{
  const seen = rep.locator('[data-region="diagnose-seen-before"]');
  const mine = await seen.locator('[data-pattern="7"]').innerText();
  const theirs = await seen.locator('[data-pattern="3"]').innerText();
  check("patterns kept before are shown: this project's with its complaint and fix, another's with only the kind of cause",
    /VLAN missing on one end of a trunk.*found again this time.*printers get no IP.*allowed vlan add 30/s.test(mine) && /DHCP relay missing on a VLAN.*not found this time/.test(theirs) && !/“/.test(theirs), `${mine} | ${theirs}`);
  check("a fix not yet verified cannot be kept as a pattern", (await rep.locator('[data-action="diagnose-keep-pattern"]').count()) === 0);
  const done = change("c1", "done");
  done.targets = done.targets.map((x) => ({ ...x, status: "verified" }));
  await emit("corelens://change", done);
  await page.waitForTimeout(300);
  await rep.locator('[data-step="1"] [data-action="diagnose-keep-pattern"]').click();
  check("keeping a verified fix asks first, saying what another customer's project will see", /never this complaint's words or these commands/.test(await rep.locator('[data-region="diagnose-keep-ask"]').innerText()) && (await sent("diagnose_pattern_save")).length === 0);
  await rep.locator('[data-action="diagnose-keep-yes"]').click();
  await page.waitForTimeout(300);
  check("and Keep it saves that run's step", JSON.stringify((await sent("diagnose_pattern_save")).at(-1)?.args) === '{"runId":"d1","seq":1}' && (await rep.locator('[data-hint="diagnose-pattern-kept"]').count()) === 1);
}
check("a finding lists each answer it was read from, device, command and time",
  await (async () => { const t = await rep.locator('[data-check="x.trunk_vlan_mismatch"] [data-region="diagnose-cites"]').innerText(); return /Read from SW2: show interfaces trunk at /.test(t) && /Read from SW1: show interfaces trunk at /.test(t); })());
check("a finding with no list shows none", (await rep.locator('[data-check="x.fhrp_split"] [data-region="diagnose-cites"]').count()) === 0);
check("findings are grouped worst first", (await rep.locator('details[data-severity="critical"] [data-check="x.trunk_vlan_mismatch"]').count()) === 1);
check("what could not be checked is open when a device was not reached", /SW2.*no route/s.test(await rep.locator('[data-region="diagnose-not-checked"]').innerText()));
check("the change since the last run is shown", /1 new, 1 resolved, 0 unchanged/.test(await rep.innerText()));
await rep.locator('[data-action="diagnose-export-md"]').click();
await page.waitForTimeout(250);
await rep.locator('[data-action="diagnose-export-pdf"]').click();
await page.waitForTimeout(250);
check("Markdown and PDF are made by Rust and saved", (await sent("diagnose_export_md")).length === 1 && (await sent("diagnose_export_pdf")).length === 1 && (await sent("save_export")).length >= 2);
await rep.locator('[data-action="diagnose-explain"]').click();
await page.waitForTimeout(300);
const ask = await page.locator('[data-field="ai-chat-input"]').inputValue().catch(() => "");
check("Ask AI to explain opens the chat with the question written", /diagnosis d1/.test(ask) && /VLAN 20/.test(ask), ask);
check("and sends nothing until the engineer does", (await sent("ai_chat_send")).length === 0);
await page.locator('[data-region="ai-chat-collapse"]').click().catch(() => undefined);

// ------------------------------------------------- an investigation's unknowns and next check
await panel.locator('[data-region="diagnose-close"]').click();
await page.waitForTimeout(200);
await page.locator('[data-action="diagnose-open"]').click();
await page.waitForTimeout(300);
await panel.locator('[data-action="diagnose-open-report"]').first().click();
await page.waitForTimeout(400);
{
  const r0 = panel.locator('[data-region="diagnose-report"][data-run="d0"]');
  const unknown = r0.locator('[data-region="diagnose-unknowns"]');
  const next = r0.locator('[data-region="diagnose-next-check"]');
  check("an earlier run opens from the history", (await sent("diagnose_get")).at(-1)?.args.runId === "d0" && (await r0.count()) === 1);
  check("what is still unknown is listed with the device and why",
    (await unknown.locator('[data-hypothesis="aaa_down"][data-state="not_checked"] [data-device="SW2"]').count()) === 1 && /Still unknown.*AAA server not answering.*SW2.*over this run's budget/s.test(await unknown.innerText()), await unknown.innerText().catch(() => "none"));
  check("the next check names the device, the cost and why it was not asked",
    /Next check: AAA server not answering on SW2/.test(await next.innerText()) && /1 command/.test(await next.innerText()) && /Not asked: over this run's budget/.test(await next.innerText()), await next.innerText().catch(() => "none"));
  check("and its command is shown as text, as it would be sent",
    (await next.locator('pre[data-hint="diagnose-next-commands"]').innerText()) === "SW2: show aaa servers" && (await next.locator("pre script, pre b, pre a").count()) === 0);
  check("a hypothesis not settled says on which devices and why",
    /SW2.*over this run's budget/s.test(await r0.locator('[data-hypothesis="aaa_down"] [data-hint="diagnose-hypothesis-left"]').innerText().catch(() => "")));
  const reasons = unknown.locator('[data-hypothesis="aaa_down"] li[data-reason]');
  check("devices left for the same reason are listed once, under that reason",
    (await reasons.count()) === 1 && /SW2, SW3 — over this run's budget/.test(await reasons.first().innerText()), await unknown.innerText().catch(() => "none"));
}

// ------------------------------------------------- a settled investigation
await panel.locator('[data-region="diagnose-close"]').click();
await page.waitForTimeout(200);
await page.locator('[data-action="diagnose-open"]').click();
await page.waitForTimeout(300);
await panel.locator('[data-action="diagnose-open-report"]').nth(1).click();
await page.waitForTimeout(400);
{
  const r9 = panel.locator('[data-region="diagnose-report"][data-run="d9"]');
  const next = r9.locator('[data-region="diagnose-next-check"]');
  check("a run its checks settled says there is nothing more to ask",
    (await r9.count()) === 1 && /Nothing more to ask: the run settled/.test(await next.innerText()) && !/no further check/.test(await next.innerText()) && (await next.locator('[data-hint="diagnose-by-hand"]').count()) === 0, await next.innerText().catch(() => "none"));
}

// ------------------------------------------------- the other Diagnose buttons
await panel.locator('[data-region="diagnose-close"]').click();
await page.waitForTimeout(200);
check("the panel closes", (await panel.count()) === 0);
const before = (await sent("diagnose_start")).length;
await page.locator(".react-flow__node", { hasText: "SW1" }).first().click({ button: "right" });
await page.waitForTimeout(200);
await page.locator(".cv-menu > button.has-submenu", { hasText: "Ask AI and diagnose" }).hover();
await page.locator(".cv-menu button", { hasText: "Diagnose this device" }).click();
await page.waitForTimeout(300);
check("a device's menu diagnoses it", JSON.stringify((await sent("diagnose_start")).at(-1)?.args.targets) === '["SW1"]' && (await sent("diagnose_start")).length === before + 1);
check("and the panel opens on its progress", (await panel.locator('[data-region="diagnose-progress"]').count()) === 1);
await panel.locator('[data-region="diagnose-close"]').click();
await page.waitForTimeout(200);
await page.locator(`.cv-edge-hit path[data-id="e1"]`).first().click({ button: "right", force: true });
await page.waitForTimeout(200);
const linkItem = page.locator(".cv-menu button", { hasText: "Diagnose this link" });
if (await linkItem.count()) {
  await linkItem.click();
  await page.waitForTimeout(300);
}
check("a link's menu diagnoses both its ends", JSON.stringify((await sent("diagnose_start")).at(-1)?.args.targets) === '["SW1","SW2"]', JSON.stringify((await sent("diagnose_start")).at(-1)?.args));
await panel.locator('[data-region="diagnose-close"]').click().catch(() => undefined);
await page.waitForTimeout(200);
await page.keyboard.press("Escape");
await page.locator(".react-flow__node", { hasText: "SW1" }).first().click();
await page.waitForTimeout(200);
await page.locator('[data-action="diagnose-device"]').click();
await page.waitForTimeout(300);
check("the inspector's Diagnose runs on that device", JSON.stringify((await sent("diagnose_start")).at(-1)?.args.targets) === '["SW1"]' && (await sent("diagnose_start")).length === before + 3);
await panel.locator('[data-region="diagnose-close"]').click().catch(() => undefined);
await page.waitForTimeout(200);
await page.locator(".react-flow__node", { hasText: "SW1" }).first().click();
await page.locator(".react-flow__node", { hasText: "SW2" }).first().click({ modifiers: ["Control"] });
await page.waitForTimeout(200);
await page.locator(".react-flow__node", { hasText: "SW2" }).first().click({ button: "right" });
await page.waitForTimeout(200);
await page.locator(".cv-menu > button.has-submenu", { hasText: "Ask AI and diagnose" }).hover();
await page.locator(".cv-menu button", { hasText: "Diagnose the path between these two" }).click();
await page.waitForTimeout(300);
check("two selected devices offer the path between them, in the form", (await panel.locator('[data-field="diagnose-scope-path"]').isChecked()) && (await panel.locator('[data-field="diagnose-src"]').inputValue()) !== "" && (await panel.locator('[data-field="diagnose-dst"]').inputValue()) !== "");
await panel.locator('[data-field="diagnose-port"]').fill("8443");
await panel.locator('[data-action="diagnose-run"]').click();
await page.waitForTimeout(300);
const path = (await sent("diagnose_start")).at(-1)?.args;
check("and runs it with the port", path?.scope === "path" && [path.src, path.dst].sort().join() === "SW1,SW2" && path.port === 8443, JSON.stringify(path));

await browser.close();
console.log(failures === 0 ? "\nall ok" : `\n${failures} failure(s)`);
process.exit(failures === 0 ? 0 : 1);
