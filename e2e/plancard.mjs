// The card of a plan, against a stubbed backend that records every message
// the page sends and plays Rust's events: everything that will be sent is on
// it; Approve waits for each secret and each name; one approval is one
// message; a part that ends waits for a review with a note; a failed step is
// shown with what it answered; what was done can be taken back; and the
// changes a plan makes open no dialog of their own. Invented names and
// documentation-range addresses only.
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
    nodes: [{ id: "n1", type: "device", position: { x: 260, y: 220 }, data: { label: "SW1", deviceType: "switch", tags: [], addresses: [{ id: "a1", label: "Management", address: "192.0.2.10", isPrimary: true }] } }],
    edges: [],
    probes: [],
    canvas: {},
  },
};


const step = (over) => ({
  target: "FW-1", title: "Make the profile", part: "Part A. The firewall", kind: "config",
  commands: ["set shared server-profile ldap AD bind-password <secret-typed-at-approval:ldap>"], check: ["show config running"], expect: ["AD"],
  undo: [], undo_note: "", source: "guide.md, Step 1", sent: false, status: "pending", partNo: 0, warnings: [], repair: false, before: "", output: "", message: "", changeId: "", ...over,
});
const plan = (over = {}) => ({
  id: "plan-1", projectId: "p1", proposer: "Corelens chat (local, example)", title: "Admin sign-in", reason: "asked for", status: "pending",
  createdMs: Date.now(), deadlineMs: Date.now() + 1800000, constraints: ["Keep the local admin"], decisions: [], pause: false,
  slots: [{ name: "ldap", steps: [1], label: "bind-password" }], note: "",
  steps: [
    step({ warnings: [{ command: "set x", risk: "Changes who may sign in." }] }),
    step({ target: "DC-1", title: "Make the group", part: "Part B. The directory", partNo: 1, kind: "windows", commands: [`New-ADGroup -Name Firewall-Admins -GroupScope Global -Description "${"a long text ".repeat(20)}"`], check: ["Get-ADGroup Firewall-Admins"], undo: [], undo_note: "Nothing uses it yet", source: "guide.md, Step 2" }),
  ],
  ...over,
});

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
      if (cmd === "plan_decide") return window.__planError ? Promise.reject(window.__planError) : Promise.resolve({ ...window.__plan, status: args.approve ? "running" : "denied" });
      if (["plan_continue", "plan_stop", "plan_undo"].includes(cmd)) return Promise.resolve(null);
      if (cmd === "job_state_get") return Promise.resolve(null);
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
const card = page.locator('[data-region="plan-card"]');
const approve = card.locator('[data-action="plan-approve"]');
const text = () => card.innerText();

// ------------------------------------------------- the approval
await page.evaluate((p) => { window.__plan = p; }, plan());
await emit("corelens://plan", plan());
await settle(page);
check("a plan that arrives opens its card", (await card.count()) === 1 && (await card.getAttribute("data-status")) === "pending");
const shown = await text();
check("every step is on it with its device, lines, check, source and way back",
  ["1. FW-1: Make the profile", "2. DC-1: Make the group", "bind-password <secret-typed-at-approval:ldap>", "New-ADGroup -Name Firewall-Admins", "Get-ADGroup Firewall-Admins", "guide.md, Step 2", "Nothing uses it yet", "Keep the local admin", "Changes who may sign in."].every((x) => shown.includes(x)), shown);
check("and no line of it runs off the card", await card.evaluate((c) => [...c.querySelectorAll("pre")].every((p) => p.scrollWidth <= p.clientWidth + 1) && c.scrollWidth <= c.clientWidth + 1));
check("in the parts it is run in", (await card.locator("section[data-part]").count()) === 2 && /part 1 of 2: part a/i.test(shown));
check("Approve waits", await approve.isDisabled());
await card.locator('[data-field="plan-secret"]').fill("not-a-real-one");
check("for the secret and for the name", await approve.isDisabled());
await card.locator('[data-field="plan-name"][data-name="FW-1"]').fill("FW-1");
check("and then can be pressed", !(await approve.isDisabled()));
check("a secret is typed in a password field", (await card.locator('[data-field="plan-secret"]').getAttribute("type")) === "password");
check("a review after each part is offered", await card.locator('[data-field="plan-pause"]').isChecked());
await approve.click();
await settle(page);
const sentIt = (await sent("plan_decide")).map((c) => c.args);
check("one approval is one message with the secret, the name and the choice", sentIt.length === 1 && sentIt[0].approve === true && sentIt[0].pause === true && JSON.stringify(sentIt[0].values) === '[{"name":"ldap","value":"not-a-real-one"}]' && JSON.stringify(sentIt[0].typed) === '["FW-1"]', JSON.stringify(sentIt));
check("the card follows the run", (await card.getAttribute("data-status")) === "running" && (await card.locator('[data-field="plan-secret"]').count()) === 0);

// ------------------------------------------------- its changes
await emit("corelens://change", { id: "c1", projectId: "p1", kind: "change", source: "plan", proposer: "The approved plan plan-1", reason: "x", createdMs: Date.now(), deadlineMs: Date.now() + 1000, status: "pending", decidedMs: null, decidedBy: "", note: "", targets: [] });
await settle(page);
check("a change the plan makes opens no dialog of its own", (await page.locator('[data-region="change-approval"]').count()) === 0);

// ------------------------------------------------- the review of a part
const one = plan({ status: "review", pause: true, slots: [] });
one.steps[0] = { ...one.steps[0], status: "done", output: "> show config running\nAD" };
one.steps[1] = { ...one.steps[1], transport: "ssh", sshPort: 2222 };
await emit("corelens://plan", one);
await settle(page);
check("a part that ends waits for a review", /This part is done and checked/.test(await text()) && /1 of 2 steps passed/.test(await text()));
check("a step for a Windows server says on the card that it goes over SSH", /Goes to DC-1 over SSH, port 2222, and to no other port/.test(await card.locator('[data-field="plan-transport"]').first().textContent().catch(() => "")), await card.locator('[data-field="plan-transport"]').count());
check("a plan still under way does not ask for the server to be closed", (await card.locator('[data-hint="plan-close-access"]').count()) === 0);
await card.locator('[data-field="plan-review-note"]').fill("looks right");
await card.locator('[data-action="plan-continue"]').click();
await settle(page);
check("Continue sends the note", JSON.stringify((await sent("plan_continue")).map((c) => c.args)) === '[{"id":"plan-1","note":"looks right"}]');

// ------------------------------------------------- a failed step, put away and back
const bad = plan({ status: "stopped", slots: [] });
bad.steps[0] = { ...bad.steps[0], status: "done", sent: true };
bad.steps[1] = { ...bad.steps[1], status: "failed", message: "Access is denied", output: "> New-ADGroup", transport: "ssh" };
await page.keyboard.press("Escape");
await settle(page);
check("Escape puts the card away and decides nothing", (await card.count()) === 0 && (await sent("plan_decide")).length === 1);
await emit("corelens://plan", bad);
await settle(page);
check("a failed step opens it again, with why", (await card.count()) === 1 && /Access is denied/.test(await text()));
check("and offers to have the AI put it right", (await card.locator('[data-action="plan-ask-repair"]').count()) === 1);
check("a plan on a Windows server that has ended reminds to turn the access off again", (await card.locator('[data-hint="plan-close-access"]').count()) === 1 && /switch it off again now/.test(await card.locator('[data-hint="plan-close-access"]').innerText()));
// ------------------------------------------------- a repair with new lines
const fix = plan({ status: "repair", slots: [] });
fix.steps = [{ ...fix.steps[0], status: "done", sent: true }, step({ target: "DC-1", title: "Make it again", kind: "windows", partNo: 1, repair: true, commands: ["New-ADGroup -Name Firewall-Admins -GroupScope DomainLocal"], undo_note: "x" }), { ...fix.steps[1], status: "failed" }];
await emit("corelens://plan", fix);
await settle(page);
check("a repair with lines not approved comes back to the card", (await card.getAttribute("data-status")) === "repair" && /Approve this repair\?/.test(await text()) && /GroupScope DomainLocal/.test(await text()));
check("and asks for no name typed for the plan before", (await card.locator('[data-field="plan-name"]').count()) === 0 && !(await approve.isDisabled()));
await approve.click();
await settle(page);
check("approved by one click of its own", (await sent("plan_decide")).length === 2);
await emit("corelens://plan", bad);
await settle(page);
await card.locator('[data-action="plan-undo"]').click();
await settle(page);
check("taking it back asks first", (await sent("plan_undo")).length === 0);
await page.getByRole("button", { name: "Take it back", exact: true }).click();
await settle(page);
check("and is then sent once", (await sent("plan_undo")).length === 1);

await browser.close();
console.log(failures ? `\n${failures} failed` : "\nall passed");
process.exit(failures ? 1 : 0);
