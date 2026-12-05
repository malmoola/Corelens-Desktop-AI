// The change record, against a stubbed backend: the ticket, class and
// window a proposer gave are shown as given by it and sent with the
// decision only as the engineer left them; an emergency class never skips
// a High device's typed name; a decided change exports its record as JSON
// and as PDF through Rust, which is asked for exactly that change and
// format. Invented names and documentation-range addresses only.
import { chromium } from "playwright";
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


const target = (over) => ({
  seq: 0, device: "SW1", address: "192.0.2.10", platform: "ciscoIos", platformName: "Cisco IOS / IOS-XE",
  commands: ["ip route 198.51.100.0 255.255.255.0 192.0.2.1"], verifyCommands: [], verifyRatings: [],
  assessment: { class: "high", hardBlocks: [], summary: "Can stop traffic." },
  predicted: [{ mark: "+", text: "ip route 198.51.100.0 255.255.255.0 192.0.2.1" }], predictedIsModel: true,
  rollbackPlan: "IOS keeps a copy on flash and starts its revert timer.", status: "pending", message: "", snapshot: "",
  actual: [], push: [], verification: [], rollback: [], confirmByMs: null, updatedMs: NOW,
  ...over,
});
const change = (id, over, targets) => ({
  id, projectId: "p1", kind: "change", source: "mcp", proposer: "test-client 1 (MCP)", reason: "add the route to the lab",
  createdMs: Date.now(), deadlineMs: Date.now() + 600000, status: "pending", decidedMs: null, decidedBy: "", note: "",
  targets: targets ?? [target({})],
  request: { ticket: "CHG-1001", changeType: "emergency", window: "2026-12-05 22:00-23:00 UTC", by: "proposer" },
  ...over,
});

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
      if (cmd === "change_record_export") return Promise.resolve(args.format === "pdf" ? [37, 80, 68, 70] : [123, 125]);
      if (cmd === "pick_export_target") return Promise.resolve({ token: "t1", path: `/nowhere/${args.filename}` });
      if (cmd === "save_export") return Promise.resolve(null);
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
const field = (name) => dialog.locator(`[data-field="${name}"]`);

// ------------------------------------------------- a proposer's values, as given by it
await emit("corelens://change", change("c0ffee71"));
await page.waitForTimeout(300);
check("the dialog opens with the change board's fields", (await dialog.locator('[data-region="change-request"]').count()) === 1);
check("the proposer's ticket, class and window are filled in", (await field("change-ticket").inputValue()) === "CHG-1001" && (await field("change-class").inputValue()) === "emergency" && /22:00/.test(await field("change-window").inputValue()));
check("they are said to be as given by the proposer", /As given by the proposer, test-client 1/.test(await dialog.locator('[data-hint="change-request-by"]').innerText()));
check("and that they change nothing about approval", /whatever the class/.test(await dialog.locator('[data-region="change-request"]').innerText()));

// An emergency class does not skip the typed name.
const approve = dialog.locator('[data-action="change-approve"]');
await dialog.locator('[data-field="change-tick"]').check();
check("Approve is off while a High device's name is not typed, emergency or not", await approve.isDisabled());
await field("change-typed").fill("SW1");
check("typing the name turns it on", !(await approve.isDisabled()));

// Editing marks them the engineer's.
await field("change-ticket").fill("CHG-1002");
check("editing a field drops the as-given note", !/As given by the proposer/.test(await dialog.locator('[data-hint="change-request-by"]').innerText()));
await approve.click();
await page.waitForTimeout(200);
{
  const d = (await sent("change_decide")).at(-1)?.args;
  check("the decision carries the name typed and the request as left", JSON.stringify(d?.approve) === "[0]" && d?.typed?.[0] === "SW1" && d?.request?.ticket === "CHG-1002" && d?.request?.changeType === "emergency" && d?.request?.confirmed === false, JSON.stringify(d));
}
await emit("corelens://change", change("c0ffee71", { status: "done", decidedMs: Date.now(), decidedBy: "operator", request: { ticket: "CHG-1002", changeType: "emergency", window: "2026-12-05 22:00-23:00 UTC", by: "engineer" } }, [target({ status: "verified" })]));
await page.waitForTimeout(300);
check("a decided change shows what it recorded for the board and who gave it", /CHG-1002/.test(await dialog.locator('[data-hint="change-request-shown"]').innerText()) && /the engineer/.test(await dialog.locator('[data-hint="change-request-shown"]').innerText()));

// ------------------------------------------------- the export
await dialog.locator('[data-action="change-record-json"]').click();
await page.waitForTimeout(300);
await dialog.locator('[data-action="change-record-pdf"]').click();
await page.waitForTimeout(300);
{
  const asked = await sent("change_record_export");
  check("each export asks Rust for that change in that format", asked.length === 2 && asked[0].args.id === "c0ffee71" && asked[0].args.format === "json" && asked[1].args.format === "pdf", JSON.stringify(asked.map((a) => a.args)));
  const saved = await sent("pick_export_target");
  check("each is offered to save under its own name", saved.length === 2 && /change-record-c0ffee71\.json$/.test(saved[0].args.filename) && /\.pdf$/.test(saved[1].args.filename));
  check("neither sent a decision", (await sent("change_decide")).length === 1);
}
await dialog.locator('[data-action="change-close"]').click();
await page.waitForTimeout(200);

// ------------------------------------------------- confirmed as given, and a denial that sends none
await emit("corelens://change", change("c0ffee72", { request: { ticket: "CHG-5", changeType: "standard", window: "", by: "proposer" } }, [target({ assessment: { class: "low", hardBlocks: [], summary: "" } })]));
await page.waitForTimeout(300);
await field("change-request-confirmed").check();
await dialog.locator('[data-field="change-tick"]').check();
await dialog.locator('[data-action="change-approve"]').click();
await page.waitForTimeout(200);
{
  const d = (await sent("change_decide")).at(-1)?.args;
  check("ticked as right, the request goes with confirmed set", d?.id === "c0ffee72" && d?.request?.confirmed === true && d?.request?.ticket === "CHG-5", JSON.stringify(d));
}
await emit("corelens://change", change("c0ffee72", { status: "denied", decidedMs: Date.now(), decidedBy: "operator" }));
await dialog.locator('[data-action="change-close"]').click().catch(() => undefined);
await page.waitForTimeout(200);
await emit("corelens://change", change("c0ffee73"));
await page.waitForTimeout(300);
await dialog.locator('[data-action="change-deny"]').click();
await page.waitForTimeout(200);
check("a denial carries no request", (await sent("change_decide")).at(-1)?.args.request === null);

await browser.close();
console.log(failures === 0 ? "\nall ok" : `\n${failures} failure(s)`);
process.exit(failures === 0 ? 0 : 1);
