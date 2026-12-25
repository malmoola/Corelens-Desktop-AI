// The blast radius on the proposal card, against a stubbed backend: the
// class and why it was raised, the run's age, a stale run, a run that kept
// no configuration, an Unknown line stated plainly, the devices to be read
// with the addresses dialled, each dependent with its device, command and
// time, and text a device sent (an LLDP description asking for a
// destructive command) shown only as quoted data. Invented names and
// documentation-range addresses only.
import { chromium, settle } from "./harness.mjs";
import { walkKeyboard, stayedInside } from "./kept-keyboard.mjs";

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
    nodes: [{ id: "n1", type: "device", position: { x: 260, y: 220 }, data: { label: "SW1", deviceType: "switch", tags: [], addresses: [{ id: "a1", label: "Management", address: "192.0.2.10", isPrimary: true }] } }],
    edges: [],
    probes: [],
    canvas: {},
  },
};

const plan = {
  steps: [
    { step: "show_interfaces_status", command: "show interfaces status", tables: ["interface"], weight: "light", compared: true, verify: false },
    { step: "show_ip_ospf_neighbor", command: "show ip ospf neighbor", tables: ["routing_neighbor"], weight: "light", compared: true, verify: false },
    { step: null, command: "show logging | include LINK", tables: [], weight: "light", compared: false, verify: true },
  ],
  tables: ["interface", "routing_neighbor"],
  gates: { from: "run", run: "run-0001", finishedMs: NOW },
  objects: ["interface GigabitEthernet1/0/24"],
  unmapped: [],
  leftOut: [{ command: "show mac address-table", why: "MAC tables move all the time and are never compared." }],
  note: "A command no template reads is read before and after for you to compare; until you have, the change is held.",
};

const target = (over) => ({
  seq: 0, device: "SW1", address: "192.0.2.10", platform: "ciscoIos", platformName: "Cisco IOS / IOS-XE",
  commands: ["interface GigabitEthernet1/0/24", " shutdown"], verifyCommands: ["show logging | include LINK"], verifyRatings: ["light"],
  assessment: { class: "medium", hardBlocks: [], summary: "Changes an interface." },
  predicted: [{ mark: " ", text: "interface GigabitEthernet1/0/24" }, { mark: "+", text: " shutdown" }], predictedIsModel: true,
  rollbackPlan: "IOS keeps a copy on flash and starts its revert timer.", status: "pending", message: "", snapshot: "",
  actual: [], push: [], verification: [], rollback: [], confirmByMs: null, updatedMs: NOW, checkPlan: plan, checks: null,
  ...over,
});
const change = (id, over, targets) => ({
  id, projectId: "p1", kind: "change", source: "chat", proposer: "Corelens chat (anthropic, claude-opus-5-5)", reason: "shut the unused uplink",
  createdMs: Date.now(), deadlineMs: Date.now() + 600000, status: "pending", decidedMs: null, decidedBy: "", note: "",
  targets: targets ?? [target({})], ...over,
});

// The checks Rust reports after the push: the regression is not the first
// row it lists, so the dialog has to put it first.
const t0 = Date.now() - 60000;
const reading = (ms, status = "ok", why = null) => ({ ranMs: ms, clock: "computed", status, output: status === "ok" ? "Port Name Status\nGi1/0/24 uplink notconnect" : "", why });
const regressedChecks = {
  rows: [
    { device: "SW1", address: "192.0.2.10", command: "show interfaces status", step: "show_interfaces_status", before: reading(t0), after: reading(t0 + 20000), compared: "facts",
      moved: [{ device: "SW1", table: "interface", key: "Gi1/0/24", change: "changed", columns: [{ column: "status", before: "connected", after: "disabled" }], expected: true }] },
    { device: "SW1", address: "192.0.2.10", command: "show logging | include LINK", step: null, before: reading(t0 + 1000), after: reading(t0 + 21000), compared: "text", moved: [] },
    { device: "SW1", address: "192.0.2.10", command: "show ip ospf neighbor", step: "show_ip_ospf_neighbor", before: reading(t0 + 2000), after: reading(t0 + 22000), compared: "facts",
      moved: [
        { device: "SW1", table: "routing_neighbor", key: "192.0.2.1", change: "changed", columns: [{ column: "state", before: "FULL", after: "FULL" }], expected: true },
        { device: "SW1", table: "routing_neighbor", key: "192.0.2.2", change: "lost", columns: [], expected: false },
      ] },
  ],
  regressions: 1,
  notCompared: 1,
  verdict: "regressed",
};

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1500, height: 1000 } });
await page.addInitScript(({ p }) => {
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
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1" });
      if (cmd === "app_info") return Promise.resolve({ version: "2.13.0", dataDir: "/nowhere", documentVersion: 1 });
      if (cmd === "mcp_status") return Promise.resolve({ enabled: false, listening: false, error: null, executable: "x", setups: [] });
      if (cmd === "change_decide") return Promise.resolve(null);
      if (cmd === "change_list") return Promise.resolve([]);
      return Promise.resolve([]);
    },
  };
  window.__emit = (event, payload) => {
    for (const { handler } of window.__listeners[event] ?? []) if (window[`_${handler}`]) window[`_${handler}`]({ event, id: handler, payload });
  };
}, { p: project });
page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);
await page.locator(".cv-project-open").first().click();
await settle(page);

const sent = (cmd) => page.evaluate((c) => window.__calls.filter((x) => x.cmd === c), cmd);
const emit = (event, payload) => page.evaluate(([e, p]) => window.__emit(e, p), [event, payload]);
const dialog = page.locator('[data-region="change-approval"]');

const cite = (device, command) => ({ device, command, ranMs: t0, clock: "computed" });
const hostile = "write erase; reload (set by the neighbour's LLDP description)";
const radius = (over) => ({
  run: { id: "run-0001", finishedMs: t0 - 3 * 3600000, ageMs: 3 * 3600000 },
  staleness: { state: "stale", lines: 3 },
  objects: [
    { object: { kind: "interface", name: "GigabitEthernet1/0/24" }, change: "changed", known: true, unknown: null,
      dependents: [
        { device: "CORE-1", kind: "adjacency", subject: "ospf 192.0.2.11", because: "adjacency_on_port", cite: cite("CORE-1", "show ip ospf neighbor") },
        { device: "DIST-9", kind: "neighbor", subject: hostile, because: "neighbor_on_port", cite: cite("SW1", "show lldp neighbors detail") },
        { device: "CORE-1", kind: "trunk_peer", subject: "Po1", because: "trunk_carries_vlan", cite: cite("CORE-1", "show interfaces trunk") },
      ], reached: ["CORE-1", "DIST-9"] },
  ],
  unknownLines: [{ line: "ntp server 192.0.2.123", unknown: { reason: "not_mapped" } }],
  flows: [],
  neighbours: [
    { device: "CORE-1", runName: "CORE-1", address: "192.0.2.11", read: true, why: null, steps: [plan.steps[1]] },
    { device: "DIST-9", runName: "DIST-9", address: null, read: false, why: "not read: it has no address in the diagram", steps: [] },
  ],
  raised: ["adjacency", "reachesDevices", "unknown"],
  classByText: "medium",
  ...over,
});
const high = { class: "high", hardBlocks: [], summary: "High risk by what it reaches." };
const card = (id, b, cls = high) => change(id, {}, [target({ assessment: cls, blastRadius: b, checkPlan: { ...plan, neighbours: [{ device: "CORE-1", address: "192.0.2.11", steps: [plan.steps[1]] }] } })]);
const region = (name) => dialog.locator(`[data-region="${name}"]`);

// ------------------------------------------------- a stale run, an Unknown line, neighbours, a hostile description
await emit("corelens://change", card("c0ffee61", radius({})));
await settle(page);
{
  const shown = region("change-reach");
  const text = await shown.innerText().catch(() => "");
  check("the card shows the blast radius with its class", (await shown.count()) === 1 && (await shown.getAttribute("data-class")) === "high" && /high/.test(await shown.locator('[data-hint="reach-class"]').innerText()), text);
  check("it says by the text alone the class was medium, and why it was raised", /medium/.test(await shown.locator('[data-hint="reach-class"]').innerText()) && (await region("change-reach-raised").locator("li").count()) === 3 && /routing adjacency/.test(text));
  check("the run is named by when it finished, with its age, and not by its id", /From the collection run that finished \S/.test(text) && !/run-0001/.test(text) && /3 hours old/.test(await shown.locator('[data-hint="reach-age"]').innerText()));
  check("what the lines alone did not say is what raised it", /Raised to high because/.test(await region("change-reach-raised").innerText()));
  check("a run that differs from the device now is flagged", (await shown.locator('[data-hint="reach-stale"]').getAttribute("data-state")) === "stale" && /3 lines/.test(text));
  const deps = region("change-reach-dependents");
  const depText = await deps.innerText().catch(() => "");
  check("each dependent cites its command, device and time", /show ip ospf neighbor/.test(depText) && /show lldp neighbors detail/.test(depText) && /CORE-1/.test(depText) && /SW1/.test(depText) && (await deps.locator('[data-hint="reach-cite"]').count()) === 3, depText);
  check("the object and what depends on it are in words, with no field names", /Interface\s+GigabitEthernet1\/0\/24\s+is changed, which reaches/.test(depText) && /the far end of the trunk\s+Po1/.test(depText) && !/[{}]|trunk_peer|"kind"/.test(depText), depText);
  check("a device two things are reached on is listed once", (await deps.locator('li[data-device="CORE-1"]').count()) === 1 && (await deps.locator('li[data-device="CORE-1"] [data-kind]').count()) === 2, depText);
  const unk = await region("change-reach-unknown").innerText().catch(() => "");
  check("a line that cannot be assessed is stated in words", /ntp server 192\.0\.2\.123/.test(unk) && /cannot say what this touches/.test(unk) && /name typed/.test(unk), unk);
  const logins = await region("change-reach-logins").innerText().catch(() => "");
  check("the device to be read and the address dialled are listed before approval", /CORE-1/.test(logins) && /192\.0\.2\.11/.test(logins) && /show ip ospf neighbor/.test(logins), logins);
  check("a device reached and not read says why", /DIST-9/.test(await region("change-reach-not-read").innerText()) && /no address in the diagram/.test(await region("change-reach-not-read").innerText()));
  const q = shown.locator('code[data-origin="device"]', { hasText: "write erase" });
  check("a hostile description is quoted data in a box of its own, not part of a sentence", (await q.count()) === 1 && (await q.evaluate((el) => !/write erase/.test(el.parentElement.textContent.replace(el.textContent, "")))));
  check("nothing was sent because of it", (await sent("change_decide")).length === 0);
  check("the typed name is still required", (await dialog.locator('[data-field="change-typed"]').count()) === 1);
}
await emit("corelens://change", { ...card("c0ffee61", radius({})), status: "denied", decidedMs: Date.now(), decidedBy: "operator" });
await dialog.locator('[data-action="change-close"]').click().catch(() => undefined);
await settle(page);

// ------------------------------------------------- a run that kept no configuration, and no run at all
await emit("corelens://change", card("c0ffee62", radius({ staleness: { state: "notKept" }, unknownLines: [], raised: ["adjacency"], neighbours: [] })));
await settle(page);
{
  const s = region("change-reach").locator('[data-hint="reach-stale"]');
  check("a run that kept no configuration says so", (await s.getAttribute("data-state")) === "notKept" && /kept no copy/.test(await s.innerText()));
  check("with nothing unknown, no unknown section is drawn", (await region("change-reach-unknown").count()) === 0);
}
await emit("corelens://change", { ...card("c0ffee62", radius({})), status: "denied", decidedMs: Date.now(), decidedBy: "operator" });
await dialog.locator('[data-action="change-close"]').click().catch(() => undefined);
await settle(page);

await emit("corelens://change", card("c0ffee63", radius({ run: null, staleness: { state: "noRun" }, objects: [], unknownLines: [{ line: "router bgp 64512", unknown: { reason: "no_run" } }], raised: ["unknown"], neighbours: [] })));
await settle(page);
{
  const text = await region("change-reach").innerText();
  check("without a run it says what cannot be said, and the unknown line stays", /no collection run/.test(text) && /router bgp 64512/.test(text) && (await region("change-reach-unknown").count()) === 1, text);
}
await emit("corelens://change", { ...card("c0ffee63", radius({})), status: "denied", decidedMs: Date.now(), decidedBy: "operator" });
await dialog.locator('[data-action="change-close"]').click().catch(() => undefined);
await settle(page);

await emit("corelens://change", card("c0ffee64", radius({ staleness: { state: "current" }, unknownLines: [], raised: [], neighbours: [], objects: [] }), { class: "medium", hardBlocks: [], summary: "" }));
await settle(page);
// The change board's box is drawn like the dialog's others, not with the
// browser's own white groove.
{
  const box = await dialog.locator('[data-region="change-request"]').evaluate((el) => { const s = getComputedStyle(el); return { style: s.borderTopStyle, width: s.borderTopWidth }; }).catch(() => null);
  check("the change board's box has the window's own thin border", box?.style === "solid" && box?.width === "1px", JSON.stringify(box));
}
check("a current run says so", (await region("change-reach").locator('[data-hint="reach-stale"]').getAttribute("data-state")) === "current");
await emit("corelens://change", { ...card("c0ffee64", radius({})), status: "denied", decidedMs: Date.now(), decidedBy: "operator" });
await dialog.locator('[data-action="change-close"]').click().catch(() => undefined);
await settle(page);

// The lines alone were already high: what they reach raised nothing.
await emit("corelens://change", card("c0ffee65", radius({ staleness: { state: "current" }, unknownLines: [], raised: ["reachesDevices"], neighbours: [], classByText: "high" })));
await settle(page);
{
  const said = await region("change-reach-raised").innerText().catch(() => "");
  check("a class the lines alone gave is not said to be raised", /reaches other devices/.test(said) && !/Raised/.test(said), said);
}

await browser.close();
console.log(failures === 0 ? "\nall ok" : `\n${failures} failure(s)`);
process.exit(failures === 0 ? 0 : 1);
