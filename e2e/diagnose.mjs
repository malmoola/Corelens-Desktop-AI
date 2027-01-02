// Diagnose network against a stubbed backend that records what the page
// sends and lets the harness play Rust's events: the top bar's Diagnose
// and its form, live progress per device and Stop, the report (summary,
// ranked causes with evidence, fix plan, findings, what could not be
// checked), Review fix plan opening the approval dialog, Propose again,
// Markdown and PDF export, Ask AI to explain, and the Diagnose buttons on a
// device, a link, the inspector and two selected devices; and a diagnosis
// on the map: a path drawn with its break, degraded hop, gap and second
// leg, a hop's evidence in the drawer, a large page's folded fan, and a
// report's findings on their devices and links. Invented names and
// documentation-range addresses only.
import { chromium, settle } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

// A one-pixel picture standing in for an imported stencil's artwork.
const ART = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

const project = {
  meta: { id: "p1", name: "Example project", createdAt: NOW, updatedAt: NOW },
  document: {
    nodes: [
      { id: "n1", type: "device", position: { x: 260, y: 220 }, data: { label: "SW1", deviceType: "switch", site: "HQ", tags: [], imageDataUrl: ART, addresses: [{ id: "a1", label: "Management", address: "192.0.2.10", isPrimary: true }] } },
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
  summary: ["1 of 2 devices in the whole project checked (quick run).", "2 critical findings; 31 checks passed.", "Most likely cause: VLAN 20 is not allowed on SW2 Gi1/0/1 (the trunk to SW1) (95% confidence)."],
  devices: [
    { name: "SW1", address: "192.0.2.10", platform: "cisco_ios", reached: true, error: null, commandsRun: 22, commandsFailed: 0 },
    { name: "SW2", address: "192.0.2.11", platform: "", reached: false, error: "There is no route from this computer to 192.0.2.11", commandsRun: 0, commandsFailed: 0 },
  ],
  symptomPlaybook: "no-ip-address@1",
  timeline: [
    { atMs: NOW + 3000, title: "Quick checks on 1 of 2 devices", detail: "22 answers read so far; no cause found yet" },
    { atMs: NOW + 3100, title: "Deeper", detail: "No cause came out a warning with at least 80% confidence, so the rest of each playbook's commands are asked." },
    { atMs: NOW + 9000, title: "Full checks on 1 of 2 devices", detail: "40 answers read so far; most likely: VLAN 20 is not allowed (95% confidence)" },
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
    { cause: "ospf_not_full", title: "OSPF neighbour not FULL", status: "explained", why: "An adjacency is not full.", found: null, left: [], note: "Its check found something, which a more likely cause explains." },
    { cause: "svi_down", title: "A VLAN interface down", status: "not_checked", why: "The VLAN's gateway interface is down.", found: null },
  ],
  causes: [{ id: "trunk_vlan_pruned|x.trunk_vlan_mismatch|sw2|gi1/0/1|20", title: "VLAN 20 is not allowed on SW2 Gi1/0/1 (the trunk to SW1)", severity: "critical", confidence: 0.95, why: "The VLAN exists on both switches but only one end of the trunk carries it.", findings: ["x.trunk_vlan_mismatch|sw2|gi1/0/1|20", "x.fhrp_split|sw1|192.0.2.129"], supporting: ["SW2: allowed: 1,10", "SW1 — SW1, SW2 are all active for gateway 192.0.2.129"], rulingOut: ["No interface errors on SW2, so it is not a bad cable."] }],
  findings: [
    { id: "x.trunk_vlan_mismatch|sw2|gi1/0/1|20", check: "x.trunk_vlan_mismatch", title: "VLAN missing on one end of a trunk", layer: "l2", severity: "critical", device: "SW2", says: "SW2 Gi1/0/1 does not carry VLAN 20", fields: { interface: "Gi1/0/1" }, evidence: ["allowed: 1,10"], cites: [{ device: "SW2", command: "show interfaces trunk", atMs: NOW - 120000, table: "trunks" }, { device: "SW1", command: "show interfaces trunk", atMs: NOW - 100000 }] },
    { id: "x.known_advisory|sw1|example-sa-1", check: "x.known_advisory", title: "A published security advisory affects its software version", layer: "health", severity: "warning", device: "SW1", says: "SW1 runs 17.9.1, which EXAMPLE-SA-1 affects: a made-up flaw for this harness (the vendor rates it High). Fixed in 17.9.4a. Source: https://example.invalid/EXAMPLE-SA-1", fields: { advisory: "EXAMPLE-SA-1", version: "17.9.1" }, evidence: ["SW1 reports software 17.9.1"] },
    { id: "x.fhrp_split|sw1|192.0.2.129", check: "x.fhrp_split", title: "Gateway redundancy split", layer: "l3", severity: "critical", device: "SW1", says: "SW1, SW2 are all active for gateway 192.0.2.129", fields: {}, evidence: [] },
  ],
  passed: [{ check: "l2.err_disabled", title: "Port err-disabled", layer: "l2", devices: ["SW1"], says: "No port is err-disabled." }],
  notChecked: [
    { device: "SW2", check: "*", why: "There is no route from this computer to 192.0.2.11" },
    { device: "SW1", check: "l3.bgp_down", title: "BGP session not established", why: "this device does not have `show ip bgp summary`", absent: true },
    { device: "SW3", check: "l3.bgp_down", title: "BGP session not established", why: "this device does not have `show ip bgp summary`", absent: true },
  ],
  plan: [
    { seq: 1, cause: "trunk_vlan_pruned|x", device: "SW2", kind: "change", title: "Allow VLAN 20 on Gi1/0/1 of SW2", commands: ["interface Gi1/0/1", " switchport trunk allowed vlan add 20"], verify: ["show interfaces Gi1/0/1 switchport"], impact: "VLAN 20 is carried again.", rollback: "Snapshot first; one click rolls back.", risk: "Low: one interface", status: "proposed", note: "", proposalId: "c1" },
    { seq: 2, cause: "err|x", device: "SW1", kind: "change", title: "Fix by hand on SW1", commands: [], verify: [], impact: "", rollback: "", risk: "", status: "manual", note: "What the device said for interface is not a value Corelens will put into a command.", proposalId: null },
    // Asked for by an AI set to diagnose only: a suggestion, not proposed.
    { seq: 3, cause: "trunk_vlan_pruned|x", device: "SW1", kind: "change", title: "Allow VLAN 20 on Gi1/0/2 of SW1", commands: ["interface Gi1/0/2", " switchport trunk allowed vlan add 20"], verify: [], impact: "VLAN 20 is carried again, as it was in the collection run of 2025-08-24 01:46 UTC.", rollback: "Where the device has `archive` with a `path`, it puts the change back by itself.", risk: "Low: one interface", status: "suggested", note: "", proposalId: null },
    // Its proposal could not be made: nothing waits, and the note says why.
    { seq: 4, cause: "trunk_vlan_pruned|x", device: "SW3", kind: "change", title: "Allow VLAN 20 on Gi1/0/3 of SW3", commands: ["interface Gi1/0/3", " switchport trunk allowed vlan add 20"], verify: [], impact: "VLAN 20 is carried again.", rollback: "Snapshot first.", risk: "Low: one interface", status: "notProposed", note: "SW3 refused the login, so its configuration could not be read.", proposalId: null },
  ],
  diff: { previousId: "d0", previousMs: NOW - 86400000, new: ["x.trunk_vlan_mismatch|sw2|gi1/0/1|20"], resolved: ["SW1 — Gi0/3 is err-disabled (bpduguard)"], unchanged: 0, notChecked: ["SW2 — Gi1/0/4 is err-disabled (bpduguard)"] },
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
  // Two kept patterns: one of this project with its complaint, one kept
  // in another project that shows only the kind of cause.
  window.__patterns = [
    { id: 1, savedMs: Date.now() - 3600000, playbook: "no_ip", cause: "trunk_vlan_pruned", platform: "cisco_ios", sameProject: true, symptom: "phones get no IP", commands: ["switchport trunk allowed vlan add 20"], runId: "d0" },
    { id: 2, savedMs: Date.now() - 7200000, playbook: "slow", cause: "duplex_mismatch", platform: "", sameProject: false, symptom: "", commands: [], runId: "" },
  ];
  window.__historyCleared = false;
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
      // What a run says before the page has been told its id.
      if (cmd === "diagnose_start") for (const p of window.__early ?? []) window.__emit("corelens://diagnose", p);
      if (cmd === "diagnose_start") return Promise.resolve(`d${window.__calls.filter((c) => c.cmd === "diagnose_start").length}`);
      if (cmd === "vault_status") return Promise.resolve(window.__vault ?? { exists: true, unlocked: true, credentials: 1, minimumPassphrase: 12 });
      if (cmd === "api_certificates_waiting") return Promise.resolve(window.__waiting ?? []);
      if (cmd === "api_certificate_decide") { window.__waiting = []; return Promise.resolve(null); }
      if (cmd === "diagnose_cancel") return Promise.resolve(true);
      if (cmd === "diagnose_pattern_save") return Promise.resolve([]);
      if (cmd === "diagnose_patterns") return Promise.resolve(window.__patterns);
      if (cmd === "diagnose_pattern_delete") { window.__patterns = window.__patterns.filter((x) => x.id !== args.id); return Promise.resolve(window.__patterns); }
      if (cmd === "diagnose_clear") { window.__historyCleared = true; return Promise.resolve(2); }
      if (cmd === "diagnose_specialists") return Promise.resolve([{ id: "switching", title: "Switching and spanning tree", about: "Ports and VLANs." }, { id: "routing", title: "Routing (OSPF, BGP, EIGRP)", about: "Neighbours." }]);
      if (cmd === "diagnose_preview") return Promise.resolve(args.depth === "auto"
        ? [{ platform: "cisco_ios", title: "Cisco IOS and IOS XE", first: ["show version", "show interfaces status", "show vlan brief"], then: ["show logging", "show ip arp"] }]
        : [{ platform: "cisco_ios", title: "Cisco IOS and IOS XE", first: ["show version", "show interfaces status", "show vlan brief", "show logging", "show ip arp"], then: [] }]);
      if (cmd === "diagnose_list" && window.__historyCleared) return Promise.resolve([]);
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
await settle(page);
await page.locator(".cv-project-open").first().click();
await settle(page);

const sent = (cmd) => page.evaluate((c) => window.__calls.filter((x) => x.cmd === c), cmd);
const emit = (event, payload) => page.evaluate(([e, p]) => window.__emit(e, p), [event, payload]);
const progress = (over) => ({ runId: "d1", projectId: "p1", kind: "device", scope: "the whole project", devices: [], device: "", state: "", done: 0, total: 0, command: "", summary: [], error: "", ...over });
const panel = page.locator('[data-region="diagnose"]');
// Closes the panel. With `after`, the panel should be open at this point:
// its Close is waited for a short while and a missing one is a failure named
// by `after`. Without it the panel may already be shut and nothing waits.
const closeDiagnose = async (after = "") => {
  const close = panel.locator('[data-region="diagnose-close"]');
  if (after) {
    const there = await close.waitFor({ state: "visible", timeout: 5000 }).then(() => true, () => false);
    check(`the panel is open to close after ${after}`, there);
    if (!there) return;
  } else if ((await close.count()) === 0) return;
  await close.click();
};

// ------------------------------------------------- the form
check("the top bar has Diagnose", (await page.locator('[data-action="diagnose-open"]').count()) === 1);
check("the panel is closed until asked for", (await panel.count()) === 0);
await page.locator('[data-action="diagnose-open"]').click();
await settle(page);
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
await settle(page);
await page.evaluate(() => window.__cvStore.getState().selectOnly("n1", null));
await settle(page);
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
  {
    // Typed a key at a time, as a person does: nothing typed is taken away
    // or replaced while the field is being typed in.
    const budget = panel.locator('[data-field="diagnose-budget"]');
    await budget.click();
    await budget.pressSequentially("0");
    check("a budget being typed keeps what is typed, even before it is a number the run takes", (await budget.inputValue()) === "0", await budget.inputValue());
    await budget.press("Backspace");
    await budget.pressSequentially("12");
    check("and a whole one is taken as typed", (await budget.inputValue()) === "12", await budget.inputValue());
    await budget.press("Control+a");
    await budget.press("Backspace");
    await budget.press("Tab");
    check("emptied, it is no budget", (await budget.inputValue()) === "" && (await panel.locator('[data-hint="diagnose-budget-low"]').count()) === 0, await budget.inputValue());
    // Enter sends the form. A budget the field had to correct is shown
    // first: the run does not start with the budget from before it.
    const started = (await sent("diagnose_start")).length;
    await budget.click();
    await budget.pressSequentially("0");
    await budget.press("Enter");
    await settle(page);
    check("Enter on a budget of 0 corrects it and starts nothing", (await budget.inputValue()) === "1" && (await sent("diagnose_start")).length === started &&
      (await panel.locator('[data-hint="diagnose-budget-low"]').count()) === 1, `${await budget.inputValue()} ${(await sent("diagnose_start")).length - started} started`);
    await budget.press("Control+a");
    await budget.press("Backspace");
    await budget.press("Tab");
  }
  await panel.locator('[data-field="diagnose-budget"]').fill("2");
  check("a budget below what identifies a device is refused before Run", (await panel.locator('[data-hint="diagnose-budget-low"]').count()) === 1 && (await panel.locator('[data-action="diagnose-run"]').isDisabled()));
  await panel.locator('[data-field="diagnose-budget"]').fill("4");
  await settle(page);
  const over = await pv.locator('[data-platform="cisco_ios"] li[data-over]').allInnerTexts();
  check("the preview marks what a budget leaves unsent", over.length === 1 && /show ip arp.*not sent/.test(over[0]) && /budget stops at 4/.test(await pv.locator('[data-platform="cisco_ios"] > summary').innerText()), over.join(" | "));
}
await panel.locator('[data-field="diagnose-focus-routing"]').check();
await settle(page);
check("ticking a specialist narrows the preview to it", JSON.stringify((await sent("diagnose_preview")).at(-1)?.args.specialists) === '["routing"]');
await panel.locator('[data-field="diagnose-depth"]').selectOption("full");
await settle(page);
check("the preview follows the depth", (await sent("diagnose_preview")).at(-1)?.args.depth === "full" && (await panel.locator('[data-region="diagnose-preview"] li[data-then]').count()) === 0);
await panel.locator('[data-field="diagnose-symptom"]').fill("phones get no IP");
await page.evaluate((p) => { window.__early = [p]; }, progress({ kind: "started", devices: ["SW1", "SW2"] }));
await panel.locator('[data-action="diagnose-run"]').click();
await settle(page);
await page.evaluate(() => { window.__early = []; });
{
  const said = await panel.locator('[data-region="diagnose-progress"]').innerText().catch(() => "");
  check("a run says what it is about and which devices it asks, however early it said so", /^Diagnosing the whole project…/.test(said.trim()) && /SW1 waiting/.test(said) && /SW2 waiting/.test(said), said);
}
const started = (await sent("diagnose_start")).at(-1)?.args;
check("Run sends the scope, the depth, the symptom, the budget and the specialists", started?.scope === "project" && started.depth === "full" && started.symptom === "phones get no IP" && started.budget === 4 && JSON.stringify(started.specialists) === '["routing"]', JSON.stringify(started));

// ------------------------------------------------- live progress and Stop
await emit("corelens://diagnose", progress({ kind: "started", devices: ["SW1", "SW2"] }));
await emit("corelens://diagnose", progress({ device: "SW1", state: "running", done: 4, total: 22, command: "show vlan brief" }));
await emit("corelens://diagnose", progress({ device: "SW2", state: "unreachable", error: "There is no route from this computer to 192.0.2.11" }));
await settle(page);
const live = panel.locator('[data-region="diagnose-progress"]');
check("each device's progress is shown as it arrives", /SW1 reading · 4\/22 · show vlan brief/.test(await live.innerText()), await live.innerText());
check("a device not reached says why", (await live.locator('[data-device="SW2"][data-state="unreachable"]').count()) === 1 && /no route/.test(await live.innerText()));
const bar = Number(await live.locator("progress").getAttribute("value"));
check("the bar counts finished devices and commands", bar > 0.5 && bar < 0.6, String(bar));
await panel.locator('[data-action="diagnose-cancel"]').click();
await settle(page);
{
  const stop = panel.locator('[data-action="diagnose-cancel"]');
  check("Stop shows that it was taken, and what comes of it", (await stop.isDisabled()) && (await stop.innerText()) === "Stopping…" && /What was read until now is judged/.test(await live.innerText()), await live.innerText());
}
await emit("corelens://diagnose", progress({ device: "SW1", state: "done" }));
await settle(page);
check("every device answered, the panel says the report is being worked out", (await live.locator('[data-hint="diagnose-phase"]').getAttribute("data-phase")) === "judging" && /Working out the report/.test(await live.innerText()), await live.innerText());
check("Stop asks Rust to stop that run", (await sent("diagnose_cancel")).at(-1)?.args.runId === "d1");

// ------------------------------------------------- the report
await page.evaluate(() => { window.__waiting = [{ kind: "ssh", host: "192.0.2.77", port: 22, certificate: { fingerprint: "SHA256:fixture-new", subject: "", issuer: "", validFrom: "", validUntil: "", expired: false } }]; });
await emit("corelens://diagnose", progress({ kind: "finished", summary: report.summary }));
await settle(page);
{
  const waits = panel.locator('[data-region="api-certificates"]');
  check("a device met for the first time waits here with its key", /192\.0\.2\.77[\s\S]*SHA256:fixture-new/.test(await waits.innerText().catch(() => "")));
  await waits.locator('[data-action="api-certificate-approve"]').click();
  await settle(page);
  const said = (await sent("api_certificate_decide")).at(-1)?.args;
  check("and is approved from here", said?.kind === "ssh" && said?.host === "192.0.2.77" && said?.approve === true, JSON.stringify(said));
}
await settle(page);
const rep = panel.locator('[data-region="diagnose-report"]');
check("when it finishes the report is fetched and shown", (await sent("diagnose_get")).at(-1)?.args.runId === "d1" && (await rep.count()) === 1);
check("a report Stop came too late for says that it is complete", (await rep.locator('[data-hint="diagnose-stop-late"]').count()) === 1);
check("the summary leads", /Most likely cause: VLAN 20/.test(await rep.locator('[data-region="diagnose-summary"]').innerText()));
{
  const hyp = rep.locator('[data-region="diagnose-hypotheses"]');
  const statuses = await hyp.locator('li').evaluateAll((ls) => ls.map((l) => `${l.dataset.hypothesis}:${l.dataset.status}`));
  check("what the complaint's playbook considered is shown, each found, ruled out or not checked",
    statuses.join(",") === "dhcp_helper:ruled_out,trunk_vlan_pruned:found,ospf_not_full:explained,svi_down:not_checked" && /Ruled out/.test(await hyp.innerText()), statuses.join(","));
  const explained = await hyp.locator('li[data-status="explained"]').innerText();
  check("one whose check found something is not called unchecked", /^Found, explained/.test(explained.trim()) && !/Not checked/.test(explained), explained);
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
{
  const s3 = rep.locator('[data-step="3"][data-state="suggested"]');
  check("a step an AI set to diagnose only asked for is a suggestion, with Propose for the engineer",
    (await s3.count()) === 1 && /a suggestion: nothing was proposed/.test(await s3.innerText()) && (await s3.locator('[data-action="diagnose-propose-again"]').innerText()) === "Propose");
}
{
  const s3 = rep.locator('[data-step="3"]');
  check("a command inside a sentence of the plan is shown as one, without the signs that mark it",
    !/`/.test(await s3.innerText()) && JSON.stringify(await s3.locator("p code").allInnerTexts()) === '["archive","path"]', await s3.innerText());
  check("and a moment in it is written the way every other on the screen is", !/UTC/.test(await s3.innerText()) && /collection run of 240146Z AUG 25/.test(await s3.innerText()), await s3.innerText());
}
{
  const s4 = rep.locator('[data-step="4"][data-state="notProposed"]');
  check("a step whose proposal could not be made says so and why, has nothing to open, and can be proposed again",
    (await s4.count()) === 1 && /not proposed: the proposal could not be made, and nothing waits for you/.test(await s4.innerText()) && /SW3 refused the login/.test(await s4.innerText())
      && (await s4.locator('[data-action="diagnose-open-step"]').count()) === 0 && (await s4.locator('[data-action="diagnose-propose-again"]').innerText()) === "Propose again",
    (await s4.count()) ? await s4.innerText() : "no such step");
}
check("Review fix plan waits for a proposal to be pending", await rep.locator('[data-action="diagnose-review"]').isDisabled());
await emit("corelens://change", change("c1", "pending"));
await settle(page);
check("a fix plan's proposal does not cover the report by itself", (await page.locator('[data-region="change-approval"]').count()) === 0);
check("a pending step says it waits for approval", (await rep.locator('[data-step="1"][data-state="pending"]').count()) === 1);
check("Review fix plan counts what waits", /Review fix plan \(1\)/.test(await rep.locator('[data-action="diagnose-review"]').innerText()));
await rep.locator('[data-action="diagnose-review"]').click();
await settle(page);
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
  await settle(page);
  check("the step's device name typed exactly unlocks Approve", !(await go.isDisabled()));
  check("and typing it decided nothing", (await sent("change_decide")).length === 0);
}
await page.locator('[data-region="change-approval"] [data-action="change-deny"]').click().catch(() => undefined);
await settle(page);
await emit("corelens://change", change("c1", "denied"));
await page.locator('[data-region="change-approval"] [data-action="change-close"]').click().catch(() => undefined);
await settle(page);
check("a denied step can be proposed again", (await rep.locator('[data-step="1"][data-state="denied"] [data-action="diagnose-propose-again"]').count()) === 1);
await rep.locator('[data-step="1"] [data-action="diagnose-propose-again"]').click();
await settle(page);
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
  await settle(page);
  await rep.locator('[data-step="1"] [data-action="diagnose-keep-pattern"]').click();
  check("keeping a verified fix asks first, saying what another customer's project will see", /never this complaint's words or these commands/.test(await rep.locator('[data-region="diagnose-keep-ask"]').innerText()) && (await sent("diagnose_pattern_save")).length === 0);
  await rep.locator('[data-action="diagnose-keep-yes"]').click();
  await settle(page);
  check("and Keep it saves that run's step", JSON.stringify((await sent("diagnose_pattern_save")).at(-1)?.args) === '{"runId":"d1","seq":1}' && (await rep.locator('[data-hint="diagnose-pattern-kept"]').count()) === 1);
}
check("a finding lists each answer it was read from, device, command and time",
  await (async () => { const t = await rep.locator('[data-check="x.trunk_vlan_mismatch"] [data-region="diagnose-cites"]').innerText(); return /Read from SW2: show interfaces trunk at /.test(t) && /Read from SW1: show interfaces trunk at /.test(t); })());
check("a finding with no list shows none", (await rep.locator('[data-check="x.fhrp_split"] [data-region="diagnose-cites"]').count()) === 0);
check("findings are grouped worst first", (await rep.locator('details[data-severity="critical"] [data-check="x.trunk_vlan_mismatch"]').count()) === 1);
check("what could not be checked is open when a device was not reached", /SW2.*no route/s.test(await rep.locator('[data-region="diagnose-not-checked"]').innerText()));
{
  const said = await rep.locator('[data-region="diagnose-not-checked"]').innerText();
  check("a check that could not run is named in words, once, with the devices it holds for", (said.match(/BGP session not established/g) ?? []).length === 1 && /SW1, SW3/.test(said) && !/l3\./.test(said), said);
}
check("the change since the last run is shown", /1 new, 1 resolved, 0 unchanged, 1 not checked again/.test(await rep.innerText()));
check("a finding nobody looked at again is not listed as gone", /not checked again: SW2 — Gi1\/0\/4/.test(await rep.innerText()) && !/− SW2/.test(await rep.innerText()));

// ------------------------------------------------- the report on the map
{
  const ov = page.locator('[data-region="diagnosis-overlay"]');
  check("a report with no path is not drawn until asked", (await ov.count()) === 0 && !(await rep.locator('[data-field="diagnose-show-on-map"]').isChecked()));
  await rep.locator('[data-field="diagnose-show-on-map"]').check();
  await settle(page);
  check("Show on map draws it", (await ov.count()) === 1 && (await ov.getAttribute("data-kind")) === "findings");
  check("the trunk finding marks the SW1-SW2 link", (await ov.locator('.cv-diag-linkmark[data-edge="e1"][data-severity="critical"]').count()) === 1);
  check("SW1 is ringed for its worst finding, critical", (await ov.locator('.cv-diag-device.is-critical[data-node="n1"]').count()) === 1);
  check("SW2, not reached, is marked not checked", (await ov.locator('.cv-diag-unchecked[data-node="n2"]').count()) === 1 && /not checked/.test(await ov.innerText()));
  check("the top cause is badged 1", (await ov.locator('[data-region="diagnosis-cause"][data-edge="e1"]').innerText()) === "1");
  await ov.locator('[data-region="diagnosis-cause"]').click();
  await settle(page);
  const text = await page.locator('.cv-drawer[data-kind="diagnoseFinding"]').innerText().catch(() => "");
  check("its drawer shows the finding, its evidence, the command and the time",
    /VLAN missing on one end of a trunk/.test(text) && /allowed: 1,10/.test(text) && /Read from SW2: show interfaces trunk at /.test(text) && /most likely cause/i.test(text), text.slice(0, 300));
  await page.keyboard.press("Escape");
  // The picture exports draw what the map shows while it is shown.
  const exportDiagram = async (label) => {
    await page.locator('.cv-topbar-actions summary.cv-btn', { hasText: "Export" }).click();
    const group = page.locator('.cv-dropdown-group[data-group="diagram"]');
    if ((await group.getAttribute("data-open")) !== "true") await group.locator(".cv-dropdown-section").click();
    await group.locator("button", { hasText: label }).click();
    await settle(page);
  };
  const lastSaved = async () => page.evaluate(() => { const c = window.__calls.filter((x) => x.cmd === "save_export").at(-1); return c ? decodeURIComponent(escape(atob(c.args.contentsB64))) : ""; });
  await exportDiagram("Diagram as SVG");
  const svgOn = await lastSaved();
  check("with the diagnosis on the map, the SVG export draws it", svgOn.includes('<g class="cv-diag" data-run="d1" data-kind="findings"') && /class="cv-diag-linkmark" data-edge="e1"/.test(svgOn) && svgOn.includes("data-region=\"diagnosis-cause\""), svgOn.slice(0, 200));
  await exportDiagram("Diagram as PDF");
  check("and so does the diagram PDF", ((await sent("diagram_pdf")).at(-1)?.args.svg ?? "").includes('class="cv-diag" data-run="d1"'));
  await rep.locator('[data-field="diagnose-show-on-map"]').uncheck();
  await settle(page);
  check("unticked, it goes off the map", (await ov.count()) === 0);
  await exportDiagram("Diagram as SVG");
  check("and off the exported picture", !(await lastSaved()).includes("cv-diag") && (await lastSaved()).includes("SW1"));
}
// An export goes where the project's exports go, and says where it went.
await page.evaluate(() => { const st = window.__cvStore; st.setState({ settings: { ...st.getState().settings, exportFolder: "/nowhere/exports" } }); });
await rep.locator('[data-action="diagnose-export-md"]').click();
await settle(page);
check("the report goes to the project's export folder", (await sent("pick_export_target")).at(-1)?.args.folder === "/nowhere/exports", JSON.stringify((await sent("pick_export_target")).at(-1)?.args));
check("and the window says where it was saved, with Show in folder", /Saved to \/nowhere\/x/.test(await rep.locator('[data-hint="diagnose-saved"]').innerText().catch(() => "")) && (await rep.locator('[data-hint="diagnose-saved"] [data-action="show-in-folder"]').count()) === 1);
await settle(page);
await rep.locator('[data-action="diagnose-export-pdf"]').click();
await settle(page);
check("Markdown and PDF are made by Rust and saved", (await sent("diagnose_export_md")).length === 1 && (await sent("diagnose_export_pdf")).length === 1 && (await sent("save_export")).length >= 2);
{
  const map = (await sent("diagnose_export_pdf")).at(-1)?.args.mapSvg ?? "";
  check("the PDF carries a map page of the report though it is not on the map", typeof map === "string" && map.includes('<g class="cv-diag" data-run="d1" data-kind="findings"') && map.includes("SW1") && map.includes("SW2") && /diagnosis of \S/.test(map) && !map.includes("diagnosis d1"), map.slice(0, 200));
  check("drawn with the imported artwork while vendor-safe is off", map.includes(ART));
  await rep.locator('[data-field="diagnose-export-vendor-safe"]').check();
  await rep.locator('[data-action="diagnose-export-pdf"]').click();
  await settle(page);
  const safe = (await sent("diagnose_export_pdf")).at(-1)?.args.mapSvg ?? "";
  check("with vendor-safe on, the map page carries no imported art", safe.includes("cv-diag") && !safe.includes(ART) && !safe.includes("data:image"));
  await page.locator('.cv-topbar-actions summary.cv-btn', { hasText: "Export" }).click();
  check("one vendor-safe choice: the Export menu's follows it", await page.locator(".cv-export-artwork input[type=checkbox]").isChecked());
  await page.locator('.cv-topbar-actions summary.cv-btn', { hasText: "Export" }).click();
  await rep.locator('[data-field="diagnose-export-vendor-safe"]').uncheck();
  check("and nothing of a diagnosis is written into the project", (await sent("save_project")).every((c) => !JSON.stringify(c.args).includes("cv-diag") && !JSON.stringify(c.args).includes('"d1"')));
}
await rep.locator('[data-action="diagnose-explain"]').click();
await settle(page);
const ask = await page.locator('[data-field="ai-chat-input"]').inputValue().catch(() => "");
check("Ask AI to explain opens the chat with the question written", /diagnosis d1/.test(ask) && /VLAN 20/.test(ask), ask);
check("and sends nothing until the engineer does", (await sent("ai_chat_send")).length === 0);
await page.locator('[data-region="ai-chat-collapse"]').click().catch(() => undefined);

// ------------------------------------------------- an investigation's unknowns and next check
await panel.locator('[data-region="diagnose-close"]').click();
await settle(page);
await page.locator('[data-action="diagnose-open"]').click();
await settle(page);
await panel.locator('[data-action="diagnose-open-report"]').first().click();
await settle(page);
{
  const r0 = panel.locator('[data-region="diagnose-report"][data-run="d0"]');
  const unknown = r0.locator('[data-region="diagnose-unknowns"]');
  const next = r0.locator('[data-region="diagnose-next-check"]');
  check("an earlier run opens from the history", (await sent("diagnose_get")).at(-1)?.args.runId === "d0" && (await r0.count()) === 1);
  await r0.locator('[data-action="diagnose-export-pdf"]').click();
  await settle(page);
  {
    const map = (await sent("diagnose_export_pdf")).at(-1);
    check("a report exported later from the history carries its own map page", map?.args.runId === "d0" && (map?.args.mapSvg ?? "").includes('data-run="d0"'));
  }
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
await settle(page);
await page.locator('[data-action="diagnose-open"]').click();
await settle(page);
await panel.locator('[data-action="diagnose-open-report"]').nth(1).click();
await settle(page);
{
  const r9 = panel.locator('[data-region="diagnose-report"][data-run="d9"]');
  const next = r9.locator('[data-region="diagnose-next-check"]');
  check("a run its checks settled says there is nothing more to ask",
    (await r9.count()) === 1 && /Nothing more to ask: the run settled/.test(await next.innerText()) && !/no further check/.test(await next.innerText()) && (await next.locator('[data-hint="diagnose-by-hand"]').count()) === 0, await next.innerText().catch(() => "none"));
}

// ------------------------------------------------- the other Diagnose buttons
await panel.locator('[data-region="diagnose-close"]').click();
await settle(page);
check("the panel closes", (await panel.count()) === 0);
const before = (await sent("diagnose_start")).length;
await page.locator(".react-flow__node", { hasText: "SW1" }).first().click({ button: "right" });
await settle(page);
await page.locator(".cv-menu > button.has-submenu", { hasText: "Ask AI and diagnose" }).hover();
await page.locator(".cv-menu button", { hasText: "Diagnose this device" }).click();
await settle(page);
check("a device's menu diagnoses it", JSON.stringify((await sent("diagnose_start")).at(-1)?.args.targets) === '["SW1"]' && (await sent("diagnose_start")).length === before + 1);
check("and the panel opens on its progress", (await panel.locator('[data-region="diagnose-progress"]').count()) === 1);
await panel.locator('[data-region="diagnose-close"]').click();
await settle(page);
await page.locator(`.cv-edge-hit path[data-id="e1"]`).first().click({ button: "right", force: true });
await settle(page);
const linkItem = page.locator(".cv-menu button", { hasText: "Diagnose this link" });
if (await linkItem.count()) {
  await linkItem.click();
  await settle(page);
}
check("a link's menu diagnoses both its ends", JSON.stringify((await sent("diagnose_start")).at(-1)?.args.targets) === '["SW1","SW2"]', JSON.stringify((await sent("diagnose_start")).at(-1)?.args));
await closeDiagnose();
await settle(page);
await page.keyboard.press("Escape");
await page.locator(".react-flow__node", { hasText: "SW1" }).first().click();
await settle(page);
await page.locator('[data-action="diagnose-device"]').click();
await settle(page);
check("the inspector's Diagnose runs on that device", JSON.stringify((await sent("diagnose_start")).at(-1)?.args.targets) === '["SW1"]' && (await sent("diagnose_start")).length === before + 3);
await closeDiagnose("the inspector's Diagnose");
await settle(page);
await page.locator(".react-flow__node", { hasText: "SW1" }).first().click();
await page.locator(".react-flow__node", { hasText: "SW2" }).first().click({ modifiers: ["Control"] });
await settle(page);
await page.locator(".react-flow__node", { hasText: "SW2" }).first().click({ button: "right" });
await settle(page);
await page.locator(".cv-menu > button.has-submenu", { hasText: "Ask AI and diagnose" }).hover();
await page.locator(".cv-menu button", { hasText: "Diagnose the path between these two" }).click();
await settle(page);
check("two selected devices offer the path between them, in the form", (await panel.locator('[data-field="diagnose-scope-path"]').isChecked()) && (await panel.locator('[data-field="diagnose-src"]').inputValue()) !== "" && (await panel.locator('[data-field="diagnose-dst"]').inputValue()) !== "");
{
  // A port beyond the largest, then Enter: the field is put in range and
  // nothing is sent with a port that was only on the way to the one typed.
  const port = panel.locator('[data-field="diagnose-port"]');
  const started = (await sent("diagnose_start")).length;
  await port.click();
  await port.pressSequentially("70000");
  await port.press("Enter");
  await settle(page);
  check("Enter on a port out of range corrects it and starts nothing", (await port.inputValue()) === "65535" && (await sent("diagnose_start")).length === started,
    `${await port.inputValue()} ${JSON.stringify((await sent("diagnose_start")).at(-1)?.args?.port)}`);
  await port.press("Control+a");
  await port.press("Backspace");
  await port.pressSequentially("70");
  await port.press("Escape");
  await settle(page);
  check("Escape puts back the port the field had when it was entered", (await port.inputValue()) === "65535", await port.inputValue());
}
await panel.locator('[data-field="diagnose-port"]').fill("8443");
await panel.locator('[data-action="diagnose-run"]').click();
await settle(page);
const path = (await sent("diagnose_start")).at(-1)?.args;
check("and runs it with the port", path?.scope === "path" && [path.src, path.dst].sort().join() === "SW1,SW2" && path.port === 8443, JSON.stringify(path));

// Several devices selected: the menu of any of them, and the inspector of the
// selection, act on all of them beside the one under the pointer. The two
// are still selected from the path above, where a Ctrl+click on SW2 would
// take it out again: the selection starts empty.
await closeDiagnose("the path run");
await settle(page);
await page.evaluate(() => window.__cvStore.getState().selectNone());
await settle(page);
await page.locator(".react-flow__node", { hasText: "SW1" }).first().click();
await page.locator(".react-flow__node", { hasText: "SW2" }).first().click({ modifiers: ["Control"] });
await settle(page);
await page.locator(".react-flow__node", { hasText: "SW2" }).first().click({ button: "right" });
await settle(page);
await page.locator(".cv-menu > button.has-submenu", { hasText: "Ask AI and diagnose" }).hover();
await settle(page);
{
  const offered = (await page.locator(".cv-menu button").allInnerTexts()).map((x) => x.trim());
  check("two selected devices are offered together, beside the one under the pointer",
    ["Diagnose this device", "Diagnose these 2", "Ask AI about these 2", "Check advisories for these 2"].every((x) => offered.includes(x)), JSON.stringify(offered));
  const starts = (await sent("diagnose_start")).length;
  await page.locator(".cv-menu button", { hasText: /^Diagnose these 2$/ }).click();
  await settle(page);
  const both = (await sent("diagnose_start")).at(-1)?.args;
  check("Diagnose these 2 runs one diagnosis of both",
    (await sent("diagnose_start")).length === starts + 1 && both?.scope === "devices" && JSON.stringify([...(both.targets ?? [])].sort()) === '["SW1","SW2"]', JSON.stringify(both));
  await closeDiagnose("Diagnose these 2");
  await settle(page);
  const button = page.locator('.cv-inspector [data-action="diagnose-selection"]');
  check("the inspector of the two offers the same",
    (await button.count()) === 1 && (await button.innerText()).trim() === "Diagnose these 2", await button.innerText().catch(() => "absent"));
  await button.click().catch(() => undefined);
  await settle(page);
  const again = (await sent("diagnose_start")).at(-1)?.args;
  check("and runs it", (await sent("diagnose_start")).length === starts + 2 && JSON.stringify([...(again?.targets ?? [])].sort()) === '["SW1","SW2"]', JSON.stringify(again));
  await closeDiagnose("the inspector's Diagnose these 2");
  await settle(page);
  // A question about both: each by its name and address, as one device is.
  const ask = page.locator('.cv-inspector [data-action="ask-ai-selection"]');
  check("the inspector offers a question about both", (await ask.count()) === 1 && (await ask.innerText()).trim() === "Ask AI about these 2", await ask.innerText().catch(() => "absent"));
  await ask.click().catch(() => undefined);
  await settle(page);
  const about = await page.evaluate(() => { const s = window.__cvStore.getState(); return { open: s.aiChatOpen, context: s.aiChatContext }; });
  check("which opens the chat about the two", about.open === true && about.context === "devices SW1 (192.0.2.10), SW2 (192.0.2.11)", JSON.stringify(about));
  await page.evaluate(() => window.__cvStore.setState({ aiChatOpen: false, aiChatContext: null }));
  await settle(page);
}

// ------------------------------------------------- kept patterns and the history cleared
// Closed above, before the chat was asked.
await closeDiagnose();
await settle(page);
await page.locator('[data-action="diagnose-open"]').click();
await settle(page);
{
  const kept = panel.locator('[data-region="diagnose-patterns"]');
  check("the form lists the kept patterns", (await sent("diagnose_patterns")).length > 0 && (await kept.locator("li[data-pattern]").count()) === 2, await kept.innerText().catch(() => "none"));
  check("a pattern of this project shows its complaint, one of another only the kind of cause",
    /trunk_vlan_pruned.*phones get no IP/s.test(await kept.locator('li[data-pattern="1"]').innerText()) && /kept in another project/.test(await kept.locator('li[data-pattern="2"]').innerText()), await kept.innerText().catch(() => "none"));
  check("a pattern kept in another project offers no Delete here", (await kept.locator('li[data-pattern="2"] [data-action="diagnose-pattern-delete"]').count()) === 0 && (await kept.locator('li[data-pattern="1"] [data-action="diagnose-pattern-delete"]').count()) === 1);
  await kept.locator('li[data-pattern="1"] [data-action="diagnose-pattern-delete"]').click();
  await settle(page);
  check("Delete asks first and deletes nothing yet", (await kept.locator('[data-region="diagnose-pattern-delete-ask"]').count()) === 1 && (await sent("diagnose_pattern_delete")).length === 0);
  await kept.locator('[data-action="diagnose-pattern-delete-no"]').click();
  await settle(page);
  check("Keep it leaves the pattern", (await sent("diagnose_pattern_delete")).length === 0 && (await kept.locator("li[data-pattern]").count()) === 2);
  await kept.locator('li[data-pattern="1"] [data-action="diagnose-pattern-delete"]').click();
  await kept.locator('[data-action="diagnose-pattern-delete-yes"]').click();
  await settle(page);
  check("Delete it names that pattern and the list follows", (await sent("diagnose_pattern_delete")).at(-1)?.args.id === 1 && (await kept.locator("li[data-pattern]").count()) === 1 && (await kept.locator('li[data-pattern="2"]').count()) === 1);

  await panel.locator('[data-action="diagnose-clear-history"]').click();
  await settle(page);
  check("Clear asks first and clears nothing yet", (await panel.locator('[data-region="diagnose-clear-ask"]').count()) === 1 && (await sent("diagnose_clear")).length === 0);
  await panel.locator('[data-action="diagnose-clear-no"]').click();
  await settle(page);
  check("Keep them leaves the history", (await sent("diagnose_clear")).length === 0 && (await panel.locator('[data-action="diagnose-open-report"]').count()) === 2);
  await panel.locator('[data-action="diagnose-clear-history"]').click();
  await panel.locator('[data-action="diagnose-clear-yes"]').click();
  await settle(page);
  check("Delete them clears the history and says how many went",
    (await sent("diagnose_clear")).length === 1 && (await panel.locator('[data-action="diagnose-open-report"]').count()) === 0 && /2 earlier diagnoses deleted/.test(await panel.locator('[data-hint="diagnose-history-cleared"]').innerText()));
  check("with no history left there is nothing to clear", (await panel.locator('[data-action="diagnose-clear-history"]').count()) === 0);
  check("kept patterns stay when the history goes", (await kept.locator("li[data-pattern]").count()) === 1);
  await closeDiagnose("the history was cleared");
  await settle(page);
  await page.locator('[data-action="diagnose-open"]').click();
  await settle(page);
  check("the note of a cleared history goes when the form is opened again", (await panel.locator('[data-hint="diagnose-history-cleared"]').count()) === 0);
}
await closeDiagnose("the form was opened again");
await settle(page);

// ------------------------------------------------- a diagnosis that cannot start
// No vault was made yet: said over the form, which keeps what was typed,
// with the way to where a login is saved.
{
  const starts = (await sent("diagnose_start")).length;
  await page.evaluate(() => { window.__vault = { exists: false, unlocked: false, credentials: 0, minimumPassphrase: 12 }; });
  await page.locator('[data-action="diagnose-open"]').click();
  await settle(page);
  await panel.locator('[data-field="diagnose-scope-path"]').check();
  check("Run is grey for want of endpoints, and says so", /both endpoints/.test((await panel.locator('[data-action="diagnose-run"]').getAttribute("title")) ?? ""));
  await panel.locator('[data-field="diagnose-src"]').fill("SW1");
  await panel.locator('[data-field="diagnose-dst"]').fill("SW2");
  await panel.locator('[data-action="diagnose-run"]').click();
  await settle(page);
  const why = panel.locator('[data-region="diagnose-no-logins"]');
  const words = await why.innerText().catch(() => "");
  check("without a saved login the panel says that it did not run and what to do first", /The diagnosis did not run/.test(words) && /Save a login first/.test(words) && !/engineer/.test(words), words || await panel.innerText());
  check("nothing was started and nothing looks as if it runs", (await sent("diagnose_start")).length === starts && (await panel.locator('[data-region="diagnose-progress"]').count()) === 0);
  const ends = async () => [await panel.locator('[data-field="diagnose-src"]').inputValue().catch(() => ""), await panel.locator('[data-field="diagnose-dst"]').inputValue().catch(() => "")].join(" ");
  check("the form is as it was filled in", (await ends()) === "SW1 SW2", await ends());
  await panel.locator('[data-action="diagnose-to-logins"]').click().catch(() => undefined);
  await settle(page);
  check("the button opens this project's saved logins", (await page.locator('[data-settings="project"] [role="tab"][data-section="credentials"]').getAttribute("aria-selected").catch(() => "")) === "true" && (await page.locator('#settings-credentials').isVisible()) && (await panel.count()) === 0);
  // Saved: back in Diagnose the form still holds its endpoints.
  await page.evaluate(() => { window.__vault = { exists: true, unlocked: true, credentials: 1, minimumPassphrase: 12 }; window.__cvStore.getState().bumpVault(); });
  await page.evaluate(() => window.__cvStore.getState().setToolsOpen(false));
  await page.locator('[data-action="diagnose-open"]').click();
  await settle(page);
  check("opened again, the form still holds the endpoints and the note is gone", (await ends()) === "SW1 SW2" && (await panel.locator('[data-region="diagnose-no-logins"]').count()) === 0, await ends());
  await panel.locator('[data-action="diagnose-run"]').click();
  await settle(page);
  const live = await panel.locator('[data-region="diagnose-progress"]').innerText().catch(() => "");
  check("a path names its endpoints from the first moment, and what is being worked out", /Diagnosing the path from SW1 to SW2…/.test(live) && /Working out which devices are between the two/.test(live), live);
  const id = `d${(await sent("diagnose_start")).length}`;
  await emit("corelens://diagnose", { ...progress({ kind: "failed", scope: "", error: "The project’s links do not join SW1 and SW2." }), runId: id });
  await settle(page);
  check("a run that fails says so over the form, not under a bar that is full", (await panel.locator("progress").count()) === 0 && /The diagnosis did not run: The project’s links do not join/.test(await panel.locator('[data-hint="diagnose-problem"]').innerText().catch(() => "")) && (await ends()) === "SW1 SW2", await panel.innerText());
  // No device of the project has a site.
  await page.evaluate(() => { for (const n of window.__cvStore.getState().doc.pages[0].nodes) window.__cvStore.getState().updateNodeData(n.id, { site: "" }); });
  await panel.locator('[data-field="diagnose-scope-site"]').check();
  await settle(page);
  check("One site where no device has one says why there is nothing to choose", /No device here has a site/.test(await panel.locator('[data-hint="diagnose-no-sites"]').innerText().catch(() => "")) && /No device here has a site/.test((await panel.locator('[data-action="diagnose-run"]').getAttribute("title")) ?? ""));
  await closeDiagnose("a diagnosis that could not start");
}

// ================================================= a diagnosis on the map
// A project of three pages. A path from R1 to SRV breaks at FW1, which only
// the second page draws, though the first holds more of the path; SW1 has
// CRC errors on the port the packet leaves by (degraded, not broken); two
// cables join SW1 and SW2 and the packet takes the second, drawn the other
// way round; a second leg goes through CORE2; the second page has no link
// between SW3 and SRV. The third page is large: 520 devices, the path ends
// inside a fan of eight.
await page.close();
const mapPage = await browser.newPage({ viewport: { width: 1500, height: 1000 } });
{
  const dev = (id, label, x, y, deviceType = "switch") => ({ id, type: "device", position: { x, y }, width: 76, height: 76, data: { label, deviceType, tags: [], addresses: [], locked: false, maintenance: false, showDetails: false } });
  const wire = (id, source, target, sp = "", tp = "") => ({ id, source, target, sourceHandle: "r", targetHandle: "l", type: "live", data: { sourcePortLabel: sp, targetPortLabel: tp, label: "", pathType: "straight", direction: "none", width: 2, color: "#7c8fa3", enabled: true, maintenance: false, lineStyle: "solid", healthRule: { type: "manual", manualStatus: "healthy" } } });
  const canvas = { gridEnabled: true, snapEnabled: true, minimap: false, nodeStyle: "glyph" };
  // The fan stands to the right, clear of the report's panel at fit.
  const big = [dev("edge", "BIG-EDGE", 2600, 0, "router"), dev("agg", "AGG", 2900, 0, "distribution-switch"), wire("b1", "edge", "agg", "Gi0/0", "Gi1/0/48")];
  const bigNodes = [big[0], big[1]];
  const bigEdges = [big[2]];
  for (let i = 0; i < 8; i++) { bigNodes.push(dev(`leaf${i}`, `LEAF${i}`, 2800 + i * 110, 250, "server")); bigEdges.push(wire(`bl${i}`, "agg", `leaf${i}`, `Gi1/0/${i + 1}`, "eth0")); }
  for (let i = 0; i < 510; i++) bigNodes.push(dev(`g${i}`, `GRID-${i}`, (i % 30) * 140, 600 + Math.floor(i / 30) * 140, "access-switch"));
  const mapProject = {
    meta: { id: "pm", name: "Map project", createdAt: NOW, updatedAt: NOW },
    document: {
      activePageId: "pm1",
      probes: [],
      pages: [
        { id: "pm1", name: "Campus", canvas,
          nodes: [dev("r1", "R1", 0, 200, "router"), dev("sw1", "SW1", 300, 200), dev("sw2", "SW2", 700, 200), dev("core2", "CORE2", 500, 450)],
          edges: [wire("e-r1", "r1", "sw1", "Gi0/1", "Gi1/0/1"), wire("e-par1", "sw1", "sw2", "Gi1/0/2", "Gi1/0/2"), wire("e-par2", "sw2", "sw1", "Gi1/0/3", "Gi1/0/3"), wire("e-c1", "sw1", "core2", "Gi1/0/5", "Te1/1/1"), wire("e-c2", "core2", "sw2", "Te1/1/2", "Gi1/0/6")] },
        { id: "pm2", name: "Edge", canvas,
          nodes: [dev("fw1", "FW1", 0, 200, "firewall"), dev("sw3", "SW3", 350, 200), dev("srv", "SRV", 700, 200, "server")],
          edges: [wire("e-fw", "fw1", "sw3", "port2", "Gi0/1")] },
        { id: "pm3", name: "Large", canvas, nodes: bigNodes, edges: bigEdges },
      ],
    },
  };
  const ck = (what, ok, over = {}) => ({ what, ok, detail: `${what}: detail`, warn: false, finding: "", command: "", askedMs: 0, ...over });
  const hp = (device, inPort, outPort, checks = [], faults = []) => ({ device, inPort, outPort, checks, faults });
  const leg0 = [
    hp("R1", "", "Gi0/1", [ck("Gi0/1 (out) up", true, { command: "show interfaces status", askedMs: NOW - 90000 })]),
    hp("SW1", "Gi1/0/1", "Gi1/0/3", [ck("Gi1/0/3 errors", true, { warn: true, detail: "Gi1/0/3 has 12 input errors, 12 CRC: it passes traffic, but loses some", command: "show interfaces", askedMs: NOW - 80000 })]),
    hp("SW2", "Gi1/0/3", "Gi1/0/24", [ck("Gi1/0/3 (in) up", true, { command: "show interfaces status", askedMs: NOW - 70000 })]),
    hp("FW1", "port1", "port2", [ck("Policy denies 198.51.100.20", false, { finding: "path.policy_deny|fw1|x", command: "diagnose firewall iprope lookup", askedMs: NOW - 60000 })]),
    hp("SW3", "Gi0/1", "Gi0/9", []),
    hp("SRV", "eth0", "", []),
  ];
  const leg1 = [leg0[0], hp("SW1", "Gi1/0/1", "Gi1/0/5"), hp("CORE2", "Te1/1/1", "Te1/1/2"), hp("SW2", "Gi1/0/6", "Gi1/0/24"), leg0[3], leg0[4], leg0[5]];
  const pathReport = {
    ...report, id: "dp", scope: { kind: "path", src: "R1", dst: "SRV" }, symptom: "the server is unreachable", plan: [], diff: null, causes: [], seenBefore: [], hypotheses: [], specialists: [], timeline: [],
    findings: [
      { id: "path.policy_deny|fw1|x", check: "path.policy_deny", title: "A policy denies the traffic", layer: "path", severity: "critical", device: "FW1", says: "FW1 denies 198.51.100.20 by <b>policy</b> 7", fields: {}, evidence: ["policy 7 action deny <script>x</script>"], command: "diagnose firewall iprope lookup", askedMs: NOW - 60000 },
      { id: "x.crc|sw1|gi1/0/3", check: "x.crc", title: "Errors on a port", layer: "l1", severity: "warning", device: "SW1", says: "SW1 Gi1/0/3 has CRC errors", fields: { interface: "Gi1/0/3" }, evidence: ["CRC 12"] },
    ],
    notChecked: [],
    devices: [],
    tables: { SW2: { interfaces: [{ port: "Gi1/0/3", status: "up" }], counters: [{ port: "GigabitEthernet1/0/3", crc: "0", input_errors: "0", drops: "731" }] } },
    path: { src: "R1", dst: "SRV", hops: leg0, firstBreak: 3, probe: [], note: "", legs: [{ hops: leg0, firstBreak: 3 }, { hops: leg1, firstBreak: 4 }] },
  };
  // A report stored before hops said what they were read from.
  const oldReport = { ...pathReport, id: "dold", tables: undefined, path: { src: "R1", dst: "SRV", hops: leg0.map((h) => ({ device: h.device, inPort: h.inPort, outPort: h.outPort, checks: h.checks.map(({ what, ok, detail }) => ({ what, ok, detail })) })), firstBreak: 3, probe: [], note: "" } };
  const bigReport = { ...pathReport, id: "dbig", findings: [], tables: {}, path: { src: "BIG-EDGE", dst: "LEAF3", hops: [hp("BIG-EDGE", "", "Gi0/0"), hp("AGG", "Gi1/0/48", "Gi1/0/4"), hp("LEAF3", "eth0", "", [ck("eth0 (in) up", false)])], firstBreak: 2, probe: [], note: "" } };
  const reports = { dp: pathReport, dold: oldReport, dbig: bigReport };
  await mapPage.addInitScript(({ p, reps, pr }) => {
    window.__calls = [];
    let next = 1;
    window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
    window.__TAURI_INTERNALS__ = {
      transformCallback(cb) { const id = next++; window[`_${id}`] = cb; return id; },
      invoke(cmd, args = {}) {
        window.__calls.push({ cmd, args });
        if (cmd === "plugin:event|listen") return Promise.resolve(next++);
        const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
        if (cmd === "list_projects") return Promise.resolve([meta]);
        if (cmd === "save_project") return Promise.resolve();
        if (cmd === "load_project") return Promise.resolve({ meta, document_version: 1, document: p.document });
        if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1" });
        if (cmd === "app_info") return Promise.resolve({ version: "2.13.0", dataDir: "/nowhere", documentVersion: 1 });
        if (cmd === "mcp_status") return Promise.resolve({ enabled: false, listening: false, error: null, executable: "x", setups: [] });
        if (cmd === "diagnose_specialists" || cmd === "diagnose_preview") return Promise.resolve([]);
        if (cmd === "diagnose_list") return Promise.resolve(Object.values(reps).map((r) => ({ id: r.id, scope: r.id, startedMs: pr, source: "operator", critical: 1, warning: 0, topCause: r.id, cancelled: false })));
        if (cmd === "diagnose_get") return Promise.resolve(reps[args.runId]);
        return Promise.resolve([]);
      },
    };
  }, { p: mapProject, reps: reports, pr: NOW });
}
const mp = mapPage;
mp.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
await mp.goto(URL, { waitUntil: "networkidle" });
await settle(mp);
await mp.locator(".cv-project-open").first().click();
await settle(mp);
const mstore = (fn, arg) => mp.evaluate(([f, a]) => new Function("s", "a", `return (${f})(s, a)`)(window.__cvStore, a), [fn.toString(), arg]);
const activeName = () => mstore((s) => { const d = s.getState().doc; return d.pages.find((p) => p.id === d.activePageId).name; });
const diagStreams = () => mp.evaluate(async () => [...(await import("/src/components/edges/dotStreams.ts")).dotStreams().keys()].filter((k) => k.startsWith("diag:")));
const overlay = mp.locator('[data-region="diagnosis-overlay"]');
const mpanel = mp.locator('[data-region="diagnose"]');
const openReport = async (id) => {
  if (!(await mpanel.count())) { await mp.locator('[data-action="diagnose-open"]').click(); await settle(mp); }
  if (await mpanel.locator('[data-action="diagnose-new"]').count()) { await mpanel.locator('[data-action="diagnose-new"]').click(); await settle(mp); }
  const order = ["dp", "dold", "dbig"];
  await mpanel.locator('[data-action="diagnose-open-report"]').nth(order.indexOf(id)).click();
  await settle(mp);
};

// ------------------------------------------------- the path drawn
await openReport("dp");
check("a path report opens with Show on map on, and the overlay drawn", (await mpanel.locator('[data-field="diagnose-show-on-map"]').isChecked()) && (await overlay.count()) === 1 && (await overlay.getAttribute("data-kind")) === "path");
check("it opens on the page that holds the break, though another holds more of the path", (await activeName()) === "Edge", await activeName());
check("the break's device is ringed and badged", (await overlay.locator('.cv-diag-ring.is-break[data-node="fw1"]').count()) === 1 && (await overlay.locator('.cv-diag-badge[data-node="fw1"][data-state="break"]').count()) === 1);
check("a link past the break is drawn not reached, in its own pattern",
  (await overlay.locator('.cv-diag-step[data-edge="e-fw"][data-reached="false"] .cv-diag-link').first().getAttribute("stroke-dasharray")) === "3 3 3 9");
check("a step the drawing has no link for is a dashed ghost, said to be not on the diagram",
  (await overlay.locator('.cv-diag-gap[data-gap="sw3>srv"]').count()) >= 1 && /not on the diagram/.test(await overlay.locator('.cv-diag-gap[data-gap="sw3>srv"]').first().textContent()));
check("the hops on another page are listed, with a way to it", /Campus/.test(await mpanel.locator('[data-region="diagnose-off-page"]').innerText()));
check("the rest of the page is dimmed: the canvas's highlight is the diagnosis's", await mstore((s) => s.getState().highlightOwner === "diagnosis" && s.getState().canvasHighlight.has("fw1") && !s.getState().canvasHighlight.has("pm-none")));
await mpanel.locator('[data-region="diagnose-off-page"] [data-action="diagnose-go-to-page"]').first().click();
await settle(mp);
check("going to the other page draws the path there", (await activeName()) === "Campus" && (await overlay.count()) === 1);
{
  const marked = await overlay.locator(".cv-diag-step").evaluateAll((gs) => gs.map((g) => `${g.dataset.edge}${g.dataset.forward === "true" ? "" : "<"}:${g.dataset.leg}`).sort());
  check("exactly the links the packet takes are marked, the way it travels, on both legs", JSON.stringify(marked) === JSON.stringify(["e-c1:1", "e-c2:1", "e-par2<:0", "e-r1:0", "e-r1:1"].sort()), marked.join(" "));
  check("of the two cables between SW1 and SW2, the other one is not marked", (await overlay.locator('.cv-diag-step[data-edge="e-par1"]').count()) === 0);
  check("the second leg is drawn", (await overlay.locator('.cv-diag-step[data-leg="1"]').count()) === 3);
}
check("the hop with CRC errors is marked degraded, by its own shape", (await overlay.locator('.cv-diag-ring.is-degraded[data-node="sw1"]').count()) === 1 && (await overlay.locator('.cv-diag-badge.is-degraded[data-node="sw1"]').count()) === 1);
check("dots move along the path", (await overlay.getAttribute("data-animated")) === "true" && (await diagStreams()).length >= 3, (await diagStreams()).join(","));
await mp.locator('[data-region="diagnose-path"] li[data-hop="0:2"]').hover();
await settle(mp);
check("pointing at a hop in the report lights its badge", (await overlay.locator('.cv-diag-badge.is-hover[data-node="sw2"]').count()) === 1);
check("the legend names the marks", (await mpanel.locator('[data-region="diagnose-legend"] li').count()) === 5);
await mstore((s) => s.setState((st) => ({ settings: { ...st.settings, reduceMotion: true } })));
await settle(mp);
check("with Reduce motion, nothing moves", (await overlay.getAttribute("data-animated")) === "false" && (await diagStreams()).length === 0);
await mstore((s) => s.setState((st) => ({ settings: { ...st.settings, reduceMotion: false } })));
await settle(mp);

// ------------------------------------------------- a hop's evidence
await overlay.locator('.cv-diag-badge[data-node="sw2"]').click();
await settle(mp);
{
  const drawer = mp.locator('.cv-drawer[data-kind="diagnoseHop"]');
  const text = await drawer.innerText().catch(() => "");
  // The time as the page writes it: the way the Times setting says.
  const time = await mp.evaluate(async (ms) => (await import("/src/lib/timeFormat.ts")).formatTime(ms, window.__cvStore.getState().settings.timeFormat), NOW - 70000);
  check("clicking hop 3 shows its device, the command and the time asked", /Hop 3: SW2/.test(text) && text.includes(`Asked show interfaces status at ${time}`), text.slice(0, 300));
  check("and the counters row its checks read", (await drawer.locator('[data-table="counters"] td', { hasText: "731" }).count()) === 1);
  await drawer.locator('[data-action="diagnosis-select-device"]').click();
  await settle(mp);
  check("its button selects the device on the map", (await mstore((s) => s.getState().selectedNodeId)) === "sw2");
}
await mp.keyboard.press("Escape");
await settle(mp);
check("Escape closes it", (await mp.locator(".cv-drawer").count()) === 0);
await overlay.locator('.cv-diag-badge[data-node="sw1"]').focus();
await mp.keyboard.press("Enter");
await settle(mp);
check("Enter on a badge opens it from the keyboard", /Hop 2: SW1/.test(await mp.locator('.cv-drawer[data-kind="diagnoseHop"]').innerText().catch(() => "")));
await mp.locator(".cv-drawer .cv-check input").check();
await mstore((s) => s.getState().selectOnly("r1", null));
await settle(mp);
check("pinned, it stays while the selection moves", /Hop 2: SW1/.test(await mp.locator('.cv-drawer[data-kind="diagnoseHop"]').innerText().catch(() => "")));
await mp.keyboard.press("Escape");
await settle(mp);
await mpanel.locator('[data-region="diagnose-off-page"] [data-action="diagnose-go-to-page"]').first().click();
await settle(mp);
await overlay.locator('.cv-diag-badge[data-node="fw1"]').focus();
await mp.keyboard.press(" ");
await settle(mp);
{
  const drawer = mp.locator('.cv-drawer[data-kind="diagnoseHop"]');
  const ev = await drawer.locator('pre[data-hint="diagnosis-evidence"]').first().innerText().catch(() => "");
  check("Space opens the break's hop; its finding's lines are quoted as text, never markup",
    ev === "policy 7 action deny <script>x</script>" && (await drawer.locator("script, b").count()) === 0 && (await drawer.locator('[data-verdict="fail"]').count()) === 1, ev);
}
await mp.keyboard.press("Escape");
await settle(mp);

// ------------------------------------------------- another tool takes the highlight
await mstore((s) => s.getState().setCanvasHighlight(new Set(["fw1", "sw3"]), "path"));
await settle(mp);
check("a traced path lighting the canvas hides the overlay, and its own highlight wins",
  (await overlay.count()) === 0 && !(await mpanel.locator('[data-field="diagnose-show-on-map"]').isChecked()) && (await mstore((s) => s.getState().highlightOwner)) === "path" && (await diagStreams()).length === 0);
await mstore((s) => s.getState().setCanvasHighlight(null, "path"));
await mpanel.locator('[data-field="diagnose-show-on-map"]').check();
await settle(mp);
check("Show on map draws it again", (await overlay.count()) === 1);

// ------------------------------------------------- the dock's filter holds words
{
  const filterBox = mp.locator('input[aria-label="Filter the list"]');
  await mpanel.locator('[data-field="diagnose-show-on-map"]').uncheck();
  await settle(mp);
  await mstore((s) => { const d = s.getState().doc; if (d.activePageId !== "pm1") s.getState().setActivePage("pm1"); });
  await settle(mp);
  await filterBox.fill("sw");
  await settle(mp);
  check("words in the dock's filter light the canvas", (await mstore((s) => s.getState().highlightOwner)) === "filter");
  // Showing the diagnosis switches to the page of its break.
  await mpanel.locator('[data-field="diagnose-show-on-map"]').check();
  await settle(mp);
  check("with words in the dock's filter, Show on map keeps the map through its own page switch",
    (await activeName()) === "Edge" && (await overlay.count()) === 1 && (await mstore((s) => s.getState().highlightOwner)) === "diagnosis" && (await mpanel.locator('[data-field="diagnose-show-on-map"]').isChecked()));
  await mstore((s) => s.getState().updateNodeData("sw3", { label: "SW3 renamed" }));
  await settle(mp);
  check("…and through an edit to the diagram", (await overlay.count()) === 1 && (await mstore((s) => s.getState().highlightOwner)) === "diagnosis");
  await mstore((s) => s.getState().updateNodeData("sw3", { label: "SW3" }));
  await filterBox.fill("fw");
  await settle(mp);
  check("new words in the filter take the highlight, and the diagnosis off the map", (await overlay.count()) === 0 && (await mstore((s) => s.getState().highlightOwner)) === "filter");
  await filterBox.fill("");
  await settle(mp);
  await mpanel.locator('[data-field="diagnose-show-on-map"]').check();
  await settle(mp);
}
await mpanel.locator('[data-action="diagnose-new"]').click();
await settle(mp);
check("closing the report takes the overlay off and every one of its dot streams", (await overlay.count()) === 0 && (await diagStreams()).length === 0 && (await mstore((s) => s.getState().canvasHighlight)) === null);

// ------------------------------------------------- a report from before hops were cited
await openReport("dold");
await settle(mp);
await overlay.locator('.cv-diag-badge[data-node="fw1"]').click();
await settle(mp);
check("a report stored before commands were recorded says not recorded", /not recorded at not recorded/.test(await mp.locator('.cv-drawer[data-kind="diagnoseHop"]').innerText().catch(() => "")));
await mp.keyboard.press("Escape");

// ------------------------------------------------- a large page, the hop in a folded fan
await openReport("dbig");
await settle(mp);
check("the large page opens", (await activeName()) === "Large");
await mstore((s) => s.getState().requestFit());
await settle(mp);
{
  const zoom = await mp.evaluate(() => { const m = document.querySelector(".react-flow__viewport").style.transform.match(/scale\(([\d.]+)\)/); return m ? Number(m[1]) : 0; });
  check("fitted to the window, the view is below the far zoom", zoom > 0 && zoom < 0.4, String(zoom));
  check("the fan that holds the hop is open", (await mp.locator('.react-flow__node[data-id="leaf3"]').count()) === 1 && (await mstore((s) => s.getState().drill.includes("agg"))));
  const badge = overlay.locator('.cv-diag-badge[data-node="leaf3"]');
  const box = await badge.boundingBox();
  check("the break's ring and badge are drawn at that zoom, big enough to press", (await overlay.locator('.cv-diag-ring.is-break[data-node="leaf3"]').count()) === 1 && box && box.width >= 20, JSON.stringify(box));
  await badge.click();
  await settle(mp);
  check("and the badge opens its hop", /Hop 3: LEAF3/.test(await mp.locator('.cv-drawer[data-kind="diagnoseHop"]').innerText().catch(() => "")));
  await mp.keyboard.press("Escape");
}

await browser.close();
console.log(failures === 0 ? "\nall ok" : `\n${failures} failure(s)`);
process.exit(failures === 0 ? 0 : 1);
