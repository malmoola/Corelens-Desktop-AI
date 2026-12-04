// Plan rollback in the approval dialog, against a stubbed backend that
// records every message the page sends and plays Rust's events: a change
// whose verification failed offers Plan rollback, which asks Rust for a
// rollback proposal and opens it; the proposal names its one mechanism,
// what the device is asked first and anything else it would undo, nothing
// is ticked, and a whole-configuration restore needs the name typed. Once
// approved and carried out, the device's preview reply is shown. A refusal
// from Rust is shown and nothing else happens; reverse lines approve with
// a tick; a rollback or a keep offers no Plan rollback of its own. Invented
// names and documentation-range addresses only.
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
    nodes: [{ id: "n1", type: "device", position: { x: 260, y: 220 }, data: { label: "SW1", deviceType: "switch", tags: [], addresses: [{ id: "a1", label: "Management", address: "192.0.2.10", isPrimary: true }] } }],
    edges: [],
    probes: [],
    canvas: {},
  },
};

const PREVIEW = "show archive config differences flash:corelens-c0ffee01.cfg system:running-config";

const target = (over) => ({
  seq: 0, device: "SW1", address: "192.0.2.10", platform: "ciscoIos", platformName: "Cisco IOS / IOS-XE",
  commands: ["interface Gi1/0/24", " description LAB-PORT"], verifyCommands: ["show interfaces status"], verifyRatings: ["light"],
  assessment: { class: "low", hardBlocks: [], summary: "Changes a description only." },
  predicted: [{ mark: " ", text: "interface Gi1/0/24" }, { mark: "+", text: " description LAB-PORT" }], predictedIsModel: true,
  rollbackPlan: "Snapshot copied to flash first.", status: "pending", message: "", snapshot: "",
  actual: [], push: [], verification: [], rollback: [], confirmByMs: null, updatedMs: NOW,
  ...over,
});
const change = (id, over, targets) => ({
  id, projectId: "p1", kind: "change", source: "mcp", proposer: "example-client 1.0", reason: "label the spare port",
  createdMs: Date.now(), deadlineMs: Date.now() + 600000, status: "pending", decidedMs: null, decidedBy: "", note: "",
  targets: targets ?? [target({})], ...over,
});

// The change Rust reports after its push: the label is on the port, and
// the check after it failed.
const failed = change("c0ffee01", { status: "failed", decidedMs: Date.now(), decidedBy: "operator" }, [target({
  status: "verifyFailed",
  message: "Verification failed. The change is still on the device.",
  actual: [{ mark: " ", text: "interface Gi1/0/24" }, { mark: "+", text: " description LAB-PORT" }, { mark: "-", text: " description spare" }],
  verification: [{ command: "show interfaces status", ok: false, output: "% Invalid input" }],
})]);

// The rollback Rust plans for it: the device's copy restored whole after
// its preview, which would also undo a line added since by someone else.
const planned = {
  ...failed,
  id: "c0ffee0b", kind: "rollback", source: "operator", proposer: "the engineer (Plan rollback on change c0ffee01)",
  reason: "Roll back device 1 of change c0ffee01, as the engineer asked.",
  status: "pending", decidedMs: null, decidedBy: "", note: "", parent: { id: "c0ffee01", seq: 0 }, deadlineMs: Date.now() + 600000,
  targets: [target({
    mechanism: "deviceCopy", preview: PREVIEW,
    commands: ["configure replace flash:corelens-c0ffee01.cfg force"],
    assessment: { class: "high", hardBlocks: [], summary: "Restores a whole configuration the device kept before the change." },
    predicted: [{ mark: " ", text: "interface Gi1/0/24" }, { mark: "-", text: " description LAB-PORT" }, { mark: "+", text: " description spare" }, { mark: "-", text: "ip domain name other-admin.example" }],
    predictedIsModel: false,
    rollbackPlan: `First \`${PREVIEW}\` is read, and the configuration is restored only if it shows nothing beyond the diff here.`,
    alsoUndoes: [{ mark: "-", text: "ip domain name other-admin.example" }],
  })],
};

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1500, height: 1000 } });
await page.addInitScript(({ p }) => {
  window.__calls = [];
  window.__listeners = {};
  window.__plan = null;
  window.__planError = null;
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
      if (cmd === "change_plan_rollback") return window.__planError ? Promise.reject(window.__planError) : Promise.resolve(window.__plan);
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
await page.waitForTimeout(500);
await page.locator(".cv-project-open").first().click();
await page.waitForTimeout(800);

const sent = (cmd) => page.evaluate((c) => window.__calls.filter((x) => x.cmd === c), cmd);
const emit = (event, payload) => page.evaluate(([e, p]) => window.__emit(e, p), [event, payload]);
const dialog = page.locator('[data-region="change-approval"]');
const plan = dialog.locator('[data-action="change-plan-rollback"]');

// ------------------------------------------------- a refusal from Rust
// The change arrives for approval, and Rust then reports its push and the
// failed check while the dialog follows it.
await emit("corelens://change", change("c0ffee01", {}, [target({})]));
await page.waitForTimeout(300);
await emit("corelens://change", failed);
await page.waitForTimeout(300);
check("a change whose check failed opens with Plan rollback on its device", (await dialog.getAttribute("data-change")) === "c0ffee01" && (await plan.count()) === 1 && (await plan.innerText()).trim() === "Plan rollback");
check("and no Roll back that acts at once", (await dialog.locator('[data-action="change-rollback"]').count()) === 0 && !/^Roll back$/m.test(await dialog.innerText()));
await page.evaluate(() => { window.__planError = "That change belongs to a project other than the one that is open."; });
await plan.click();
await page.waitForTimeout(300);
check("a refusal is shown in the dialog", /other than the one that is open/.test(await dialog.locator('[role="alert"]').innerText().catch(() => "")));
check("and the dialog stays on the change, nothing decided", (await dialog.getAttribute("data-change")) === "c0ffee01" && (await sent("change_decide")).length === 0);

// ------------------------------------------------- the proposal, opened
await page.evaluate((c) => { window.__planError = null; window.__plan = c; }, planned);
await plan.click();
await page.waitForTimeout(300);
const asked = await sent("change_plan_rollback");
check("Plan rollback asks Rust for a proposal for that device", JSON.stringify(asked.map((c) => [c.args.id, c.args.seq])) === '[["c0ffee01",0],["c0ffee01",0]]', JSON.stringify(asked));
check("the page never sends the old direct rollback", (await sent("change_rollback")).length === 0);
check("the proposal is opened as a rollback about its change", (await dialog.getAttribute("data-change")) === "c0ffee0b" && /Approve a rollback\?/.test(await dialog.innerText()) && /About change c0ffee01, device 1/.test(await dialog.innerText()));
check("it names its one mechanism", (await dialog.locator('[data-hint="change-mechanism"][data-mechanism="deviceCopy"]').count()) === 1);
const previewLine = await dialog.locator('[data-hint="change-preview"]').innerText().catch(() => "");
check("it says what the device is asked first", previewLine.includes(PREVIEW) && /Asked first/.test(previewLine), previewLine);
check("it lists what else it would undo", /other-admin\.example/.test(await dialog.locator('[data-region="change-also-undoes"]').innerText().catch(() => "")));
check("no preview reply is shown before anything was read", (await dialog.locator('[data-region="change-preview-reply"]').count()) === 0);
check("nothing is ticked", !(await dialog.locator('[data-field="change-tick"]').isChecked()));
check("and the proposal has no Plan rollback of its own", (await plan.count()) === 0);
const approve = dialog.locator('[data-action="change-approve"]');
check("Approve waits for a tick", await approve.isDisabled());
await dialog.locator('[data-field="change-tick"]').check();
check("a whole-configuration restore needs the name typed", await approve.isDisabled() && (await dialog.locator('[data-field="change-typed"]').count()) === 1);
await dialog.locator('[data-field="change-typed"]').fill("SW1");
check("the exact name enables Approve", !(await approve.isDisabled()));
await approve.click();
await page.waitForTimeout(200);
const decided = await sent("change_decide");
check("approving sends that proposal, the device and the typed name", decided.length === 1 && decided[0].args.id === "c0ffee0b" && JSON.stringify(decided[0].args.approve) === "[0]" && decided[0].args.typed[0] === "SW1", JSON.stringify(decided));

// ------------------------------------------------- carried out
await emit("corelens://change", {
  ...planned, status: "done", decidedMs: Date.now(), decidedBy: "operator",
  targets: [{ ...planned.targets[0], status: "rolledBack", message: "Rolled back.", rollback: [
    { command: PREVIEW, output: "Contextual Config Diffs:\ninterface GigabitEthernet1/0/24\n -description LAB-PORT\n +description spare\n" },
    { command: "configure replace flash:corelens-c0ffee01.cfg force", output: "Rollback Done" },
  ] }],
});
await page.waitForTimeout(300);
const reply = dialog.locator('[data-region="change-preview-reply"]');
check("once carried out, the device's preview reply is there to read", (await reply.count()) === 1 && /What the device’s preview showed/.test(await reply.innerText()));
await reply.locator("summary").click();
check("and it is the reply to that command", /description spare/.test(await reply.innerText()));
await dialog.locator('[data-action="change-close"]').click();
await page.waitForTimeout(200);
check("Close puts the dialog away", (await dialog.count()) === 0);

// ------------------------------------------------- a rollback Corelens raised, by reverse lines
// About a change this window does not hold: a rollback Corelens raised
// about a held change the window knows is offered on that change's held
// device instead (changechecks.mjs), and opens no dialog of its own.
const raised = {
  ...planned, id: "c0ffee0c", source: "corelens", proposer: "Corelens, after change c0ffee0e",
  parent: { id: "c0ffee0e", seq: 0 },
  reason: "Device 1 of change c0ffee0e was left changed after a check failed.",
  targets: [target({ mechanism: "reverseLines", preview: null, commands: ["interface Gi1/0/24", " description spare"], alsoUndoes: [], assessment: { class: "low", hardBlocks: [], summary: "Changes a description only." } })],
};
await emit("corelens://change", raised);
await page.waitForTimeout(300);
check("a rollback that opened by itself is not ticked either", (await dialog.getAttribute("data-change")) === "c0ffee0c" && !(await dialog.locator('[data-field="change-tick"]').isChecked()));
check("reverse lines name no preview", (await dialog.locator('[data-hint="change-preview"]').count()) === 0 && (await dialog.locator('[data-hint="change-mechanism"][data-mechanism="reverseLines"]').count()) === 1);
await dialog.locator('[data-field="change-tick"]').check();
check("a low-risk rollback approves with the tick alone", (await dialog.locator('[data-field="change-typed"]').count()) === 0 && !(await approve.isDisabled()));
await dialog.locator('[data-action="change-deny"]').click();
await page.waitForTimeout(200);
check("denying sends nothing approved", JSON.stringify((await sent("change_decide")).at(-1)?.args.approve) === "[]");
await emit("corelens://change", { ...raised, status: "denied", decidedMs: Date.now(), decidedBy: "operator", targets: raised.targets.map((t) => ({ ...t, status: "denied" })) });
await page.waitForTimeout(250);
check("a denied rollback offers no Plan rollback", (await plan.count()) === 0);
await dialog.locator('[data-action="change-close"]').click();
await page.waitForTimeout(200);

// ------------------------------------------------- a keep
await emit("corelens://change", { ...planned, id: "c0ffee0d", kind: "keep", proposer: "Corelens, after change c0ffee01", targets: [target({ status: "pending" })] });
await page.waitForTimeout(300);
check("a keep offers no Plan rollback", (await dialog.getAttribute("data-change")) === "c0ffee0d" && (await plan.count()) === 0);

await browser.close();
console.log(failures ? `\n${failures} check(s) failed` : "\nall checks passed");
process.exit(failures ? 1 : 0);
