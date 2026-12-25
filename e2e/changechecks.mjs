// A change's checks in the approval dialog, and a held change opening the
// dialog by itself, against a stubbed backend that records every message
// the page sends and lets the harness play Rust's events: the check plan
// before approval; after the push, each command before and after with the
// regressions first and every row cited by device, command and time; a
// change held on a device waiting on its timer, opening by itself with
// Roll back now and Keep offered, nothing chosen, the timer counting down
// and Keep needing the device's name typed; put away to decide later and
// opening again only when something new is proposed; a device with no
// timer offering the rollback alone; a clean change offering nothing.
// Invented names and documentation-range addresses only.
import { chromium, settle, until } from "./harness.mjs";
import { walkKeyboard, stayedInside } from "./kept-keyboard.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
// A time of day as the dialog writes it, whichever way the Times setting
// says: a DTG's clock (1405:11Z, or L in the machine's zone), a 24-hour
// clock or a 12-hour one.
const CLOCK = String.raw`(?:\d{4}:\d{2}[ZL]|\d{1,2}:\d{2}:\d{2}(?: [AP]M)?)`;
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
      if (cmd === "proposal_download") return Promise.resolve([35, 32, 80, 114, 111, 112, 111, 115, 97, 108, 10]);
      if (cmd === "pick_export_target") return Promise.resolve({ token: "t-1", path: `/exports/${args.filename}` });
      if (cmd === "save_export") return Promise.resolve();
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

// ------------------------------------------------- the plan, before approval
await emit("corelens://change", change("c0ffee11", {}));
await settle(page);
{
  const planned = dialog.locator('[data-region="change-check-plan"]');
  const text = await planned.innerText().catch(() => "");
  check("before approval the dialog shows what will be read before and after the push", (await planned.count()) === 1 && /show interfaces status/.test(text) && /show ip ospf neighbor/.test(text) && /compares interface/.test(text), text);
  check("each planned command is rated, and one no template reads says it is read by you", (await planned.locator('[data-hint="check-weight"]').count()) === 3 && /read by you, not compared/.test(text));
  check("it says which run the plan was chosen from, and what the plan left out", /the collection run that finished \S.* found on this device/.test(text) && !/run-0001/.test(text) && /1 command left out of the checks/.test(text));
  check("and what Rust says about the plan", /until you have, the change is held/.test(await planned.locator('[data-hint="check-plan-note"]').innerText().catch(() => "")));
  check("nothing is read now, and no result is shown yet", /Nothing is read now/.test(text) && (await dialog.locator('[data-region="change-checks"]').count()) === 0);
}
// The proposal as a document to carry out by hand: downloaded, nothing
// decided and nothing sent to the device.
{
  const download = dialog.locator('[data-action="change-download-proposal"]');
  check("a change can be downloaded as a proposal", (await download.count()) === 1 && /Download proposal/.test(await download.innerText()));
  await download.click();
  await settle(page);
  const asked = await sent("proposal_download");
  check("the proposal is asked for by its change, as Markdown", asked.length === 1 && asked[0].args.id === "c0ffee11" && asked[0].args.format === "md", JSON.stringify(asked));
  const saved = await sent("save_export");
  check("and saved where the save dialog said", saved.length === 1 && saved[0].args.token === "t-1", JSON.stringify(saved));
  check("downloading decides nothing", (await sent("change_decide")).length === 0 && (await dialog.count()) === 1);
}
await dialog.locator('[data-field="change-tick"]').check();
await dialog.locator('[data-action="change-approve"]').click();
await settle(page);

// ------------------------------------------------- held on a device waiting on its timer
const confirmBy = Date.now() + 5 * 60000;
const heldChange = change("c0ffee11", { status: "failed", decidedMs: Date.now(), decidedBy: "operator" }, [target({ status: "deviceRollingBack", confirmByMs: confirmBy, checks: regressedChecks, actual: [{ mark: "+", text: " shutdown" }], message: "Held, not confirmed: a fact moved that the change was not expected to move. Rolling back now and keeping the change are each proposed for your approval." })]);
const rollbackProposal = change("c0ffee12", { kind: "rollback", source: "corelens", proposer: "Corelens, after change c0ffee11", reason: "Device 1 of change c0ffee11 was left changed after a check failed.", parent: { id: "c0ffee11", seq: 0 }, deadlineMs: confirmBy - 60000 },
  [target({ commands: ["configure revert now"], mechanism: "revertNow", checkPlan: null, assessment: { class: "high", hardBlocks: [], summary: "Restores the whole configuration the device archived when its timer started." } })]);
const keepProposal = change("c0ffee13", { kind: "keep", source: "corelens", proposer: "Corelens, after change c0ffee11", reason: "Device 1 of change c0ffee11 failed its checks and waits on its confirm timer.", parent: { id: "c0ffee11", seq: 0 }, deadlineMs: confirmBy - 60000 },
  [target({ commands: ["configure confirm"], checkPlan: null, assessment: { class: "high", hardBlocks: [], summary: "Keeps on the device a change whose checks failed. Keeping it accepts: regression in routing_neighbor `192.0.2.2`." } })]);
await emit("corelens://change", heldChange);
await settle(page);
// The dialog is put away, as the engineer would once the push is over...
await dialog.locator('[data-action="change-close"]').click();
await settle(page);
check("a change that finished with nothing proposed about it closes", (await dialog.count()) === 0);
// ...and the held change takes it again once Corelens proposes what to do.
await emit("corelens://change", rollbackProposal);
await emit("corelens://change", keepProposal);
await settle(page);
const held = dialog.locator('[data-region="change-held"]');
check("a held change opens the dialog by itself, on the change rather than on its proposals", (await dialog.count()) === 1 && (await dialog.getAttribute("data-change")) === "c0ffee11" && (await dialog.getAttribute("data-held")) === "true" && /^Held: roll this change back, or keep it\?/.test(await dialog.locator("h2").innerText()));
{
  const rows = dialog.locator('[data-region="change-checks"] .cv-change-check-row');
  const order = await rows.evaluateAll((els) => els.map((e) => `${e.getAttribute("data-row")}:${e.getAttribute("data-command")}`));
  check("the checks list the regression first", order[0] === "regressed:show ip ospf neighbor" && order[1] === "text:show logging | include LINK" && order[2] === "expected:show interfaces status", JSON.stringify(order));
  const first = rows.first();
  const facts = await first.locator("[data-fact]").evaluateAll((els) => els.map((e) => e.getAttribute("data-fact")));
  check("and within it the fact that regressed before the one expected to move", JSON.stringify(facts) === '["regression","expected"]', JSON.stringify(facts));
  check("the regression shows before and after", /192\.0\.2\.2/.test(await first.locator('[data-fact="regression"]').innerText()) && /gone/.test(await first.locator('[data-fact="regression"]').innerText()));
  const cites = await dialog.locator('[data-region="change-checks"] [data-hint="check-cite"]').allInnerTexts();
  check("every row cites the device, the command and when each reply arrived by Corelens's clock", cites.length === 3 && cites.every((c) => /SW1 \(192\.0\.2\.10\) answered show/.test(c) && new RegExp(`before at ${CLOCK}`).test(c) && new RegExp(`after at ${CLOCK}`).test(c) && /Corelens’s clock/.test(c)), JSON.stringify(cites));
  check("the verdict counts the regression and the check read as text", /1 fact moved that the change was not expected to move\. 1 check was not compared fact by fact\./.test(await dialog.locator('[data-hint="check-verdict"]').innerText()));
  check("a check read as text keeps both replies for the engineer", /Both replies/.test(await rows.nth(1).innerText()));
}
{
  const radios = held.locator('[data-field="held-choice"]');
  check("Roll back now and Keep are both offered on the held device", (await held.locator('[data-option="rollback"]').count()) === 1 && (await held.locator('[data-option="keep"]').count()) === 1 && /Roll back now/.test(await held.innerText()) && /Keep the change/.test(await held.innerText()));
  check("nothing is chosen for the engineer, and Approve does nothing yet", (await radios.count()) === 2 && !(await radios.nth(0).isChecked()) && !(await radios.nth(1).isChecked()) && (await held.locator('[data-action="held-approve"]').isDisabled()));
  const timer = await held.locator('[data-region="confirm-timer"] [data-hint="timer-deadline"]').innerText();
  check("the device's own timer counts down, with when Keep is still possible", new RegExp(`by itself at ${CLOCK} · 0[45]:\\d{2} left`).test(timer) && new RegExp(`Keep is possible until ${CLOCK} · 0[34]:\\d{2} left`).test(await held.locator('[data-hint="held-keep-until"]').innerText()), timer);
  const before = timer.match(/(\d{2}):(\d{2}) left/);
  // The countdown goes on the clock, once a second: wait for a later reading.
  const secs = (m) => Number(m[1]) * 60 + Number(m[2]);
  const after = await until(async () => (await held.locator('[data-region="confirm-timer"] [data-hint="timer-deadline"]').innerText()).match(/(\d{2}):(\d{2}) left/),
    (m) => !before || (m && secs(m) < secs(before)));
  check("and the countdown runs", before && after && Number(after[1]) * 60 + Number(after[2]) < Number(before[1]) * 60 + Number(before[2]), `${before?.[0]} → ${after?.[0]}`);
  check("Plan rollback on the device is not offered a second time beside the proposal", (await dialog.locator('[data-action="change-plan-rollback"]').count()) === 0);
  const walked = await walkKeyboard(page, '[data-region="change-approval"]');
  check("Tab and Shift+Tab stay inside the held dialog", stayedInside(walked), JSON.stringify(walked));
}
{
  const approve = held.locator('[data-action="held-approve"]');
  await held.locator('[data-option="keep"] input').check();
  check("choosing Keep asks for the device's name, and Approve waits for it", (await held.locator('[data-field="held-typed"]').count()) === 1 && (await approve.isDisabled()));
  await held.locator('[data-field="held-typed"]').fill("sw1");
  check("the wrong name does not unlock it", await approve.isDisabled());
  await held.locator('[data-field="held-typed"]').fill("SW1");
  check("the exact name does", !(await approve.isDisabled()));
  await held.locator('[data-option="rollback"] input').check();
  check("choosing the rollback instead clears the name, and its whole-configuration restore asks for it again", (await held.locator('[data-field="held-typed"]').inputValue()) === "" && (await approve.isDisabled()));
  await held.locator('[data-option="keep"] input').check();
  await held.locator('[data-field="held-typed"]').fill("SW1");
  await approve.click();
  await settle(page);
  const decided = await sent("change_decide");
  const last = decided.at(-1)?.args;
  check("approving sends the keep, its device and the typed name to Rust, and nothing about the rollback", last?.id === "c0ffee13" && JSON.stringify(last.approve) === "[0]" && last.typed[0] === "SW1" && !decided.some((d) => d.args.id === "c0ffee12"), JSON.stringify(decided.map((d) => d.args)));
}
// Rust keeps the change and withdraws the rollback.
await emit("corelens://change", { ...keepProposal, status: "running", decidedMs: Date.now(), decidedBy: "operator" });
await emit("corelens://change", { ...rollbackProposal, status: "withdrawn", decidedMs: Date.now(), decidedBy: "corelens" });
await emit("corelens://change", { ...heldChange, targets: heldChange.targets.map((t) => ({ ...t, status: "kept", confirmByMs: null, message: "Kept on the engineer's approval although its checks failed." })) });
await settle(page);
check("once decided, nothing is offered and the device reads kept", (await held.count()) === 0 && /kept/.test(await dialog.locator('.cv-change-tstatus').innerText()) && (await dialog.getAttribute("data-held")) === null);
await dialog.locator('[data-action="change-close"]').click();
await settle(page);
check("Close puts it away", (await dialog.count()) === 0);

// ------------------------------------------------- decide later, and opening again
const second = change("c0ffee21", { status: "failed", decidedMs: Date.now(), decidedBy: "operator" }, [target({ status: "deviceRollingBack", confirmByMs: confirmBy, checks: regressedChecks })]);
const rb2 = { ...rollbackProposal, id: "c0ffee22", parent: { id: "c0ffee21", seq: 0 }, createdMs: Date.now() };
const kp2 = { ...keepProposal, id: "c0ffee23", parent: { id: "c0ffee21", seq: 0 }, createdMs: Date.now() + 1 };
await emit("corelens://change", second);
await emit("corelens://change", rb2);
await emit("corelens://change", kp2);
await settle(page);
check("another held change opens by itself", (await dialog.getAttribute("data-change")) === "c0ffee21" && (await held.count()) === 1);
check("its close button says the decision is put off", /Decide later/.test(await dialog.locator('[data-action="change-close"]').innerText()));
await dialog.locator('[data-action="change-close"]').click();
await settle(page);
check("put away to decide later, neither it nor its proposals open again by themselves", (await dialog.count()) === 0);
await emit("corelens://change", { ...rb2, id: "c0ffee24", createdMs: Date.now() + 5 });
await settle(page);
check("a new proposal about it opens it again", (await dialog.getAttribute("data-change")) === "c0ffee21" && (await held.locator('[data-option="rollback"]').getAttribute("data-change")) === "c0ffee24");
await held.locator('[data-action="held-deny"]').click();
await settle(page);
{
  const denied = (await sent("change_decide")).filter((d) => ["c0ffee23", "c0ffee24"].includes(d.args.id));
  check("Deny both denies each open proposal, approving nothing", denied.length === 2 && denied.every((d) => d.args.approve.length === 0), JSON.stringify(denied.map((d) => d.args)));
}
for (const id of ["c0ffee22", "c0ffee23", "c0ffee24"]) await emit("corelens://change", { ...(id === "c0ffee23" ? kp2 : { ...rb2, id }), status: "denied", decidedMs: Date.now(), decidedBy: "operator" });
await settle(page);
await dialog.locator('[data-action="change-close"]').click();
await settle(page);

// ------------------------------------------------- a device without a timer
const noTimer = change("c0ffee31", { status: "failed", decidedMs: Date.now(), decidedBy: "operator" }, [target({ status: "verifyFailed", checks: regressedChecks, message: "Held: a fact moved. The change is still on the device, and stays there until you approve the rollback proposed for it." })]);
const rb3 = change("c0ffee32", { kind: "rollback", source: "corelens", proposer: "Corelens, after change c0ffee31", reason: "left changed", parent: { id: "c0ffee31", seq: 0 } },
  [target({ commands: ["interface GigabitEthernet1/0/24", " no shutdown"], mechanism: "reverseLines", checkPlan: null, alsoUndoes: [{ mark: "-", text: "ntp server 192.0.2.99" }], assessment: { class: "medium", hardBlocks: [], summary: "The reverse of the change's lines." } })]);
await emit("corelens://change", noTimer);
await emit("corelens://change", rb3);
await settle(page);
check("a held device with no timer offers the rollback alone, and says the change stays until it is approved", (await dialog.getAttribute("data-change")) === "c0ffee31" && (await held.locator('[data-option="rollback"]').count()) === 1 && (await held.locator('[data-option="keep"]').count()) === 0 && /stays on it until a rollback is approved/.test(await held.locator('[data-hint="held-no-timer"]').innerText()));
check("before the rollback is chosen, how many lines beyond the change it undoes is said", /1 line beyond/.test(await held.locator('[data-option="rollback"]').innerText()));
await held.locator('[data-option="rollback"] input').check();
{
  const shown = held.locator('[data-region="held-rollback-lines"]');
  const text = await shown.innerText().catch(() => "");
  check("choosing the rollback shows the lines it sends and each line beyond the change it would undo, before it is approved", (await shown.count()) === 1 && /no shutdown/.test(text) && /ntp server 192\.0\.2\.99/.test(text) && (await shown.locator('[data-region="held-also-undoes"]').count()) === 1, text);
}
check("a rollback by the reverse of the lines approves with the choice alone", (await held.locator('[data-field="held-typed"]').count()) === 0 && !(await held.locator('[data-action="held-approve"]').isDisabled()));
await held.locator('[data-action="held-approve"]').click();
await settle(page);
{
  const last = (await sent("change_decide")).at(-1)?.args;
  check("and it is sent to Rust as that rollback", last?.id === "c0ffee32" && JSON.stringify(last.approve) === "[0]", JSON.stringify(last));
}
await emit("corelens://change", { ...rb3, status: "running", decidedMs: Date.now(), decidedBy: "operator" });
await settle(page);
await dialog.locator('[data-action="change-close"]').click();
await settle(page);

// ------------------------------------------------- held only for the engineer to compare
// Nothing regressed and every line took effect; one read is the engineer's
// to compare. It is held all the same, said so rather than as a failure,
// and keeping it is offered as plainly as rolling it back, with no timer.
{
  const forCompare = { rows: [regressedChecks.rows[0], regressedChecks.rows[1]], regressions: 0, notCompared: 1, verdict: "incomplete" };
  const parent = change("c0ffee35", { status: "failed", decidedMs: Date.now(), decidedBy: "operator" }, [target({ status: "verifyFailed", checks: forCompare, verification: [{ command: "every line took effect", ok: true, output: "The 1 configuration line is in the running configuration." }], message: "Held for your comparison: 1 planned check is read for you to compare. Nothing failed." })]);
  const rb = change("c0ffee36", { kind: "rollback", source: "corelens", proposer: "Corelens, after change c0ffee35", reason: "left changed", parent: { id: "c0ffee35", seq: 0 } },
    [target({ commands: ["interface GigabitEthernet1/0/24", " no shutdown"], mechanism: "reverseLines", checkPlan: null, assessment: { class: "medium", hardBlocks: [], summary: "The reverse of the change's lines." } })]);
  const kp = change("c0ffee37", { kind: "keep", source: "corelens", proposer: "Corelens, after change c0ffee35", reason: "held for comparison", parent: { id: "c0ffee35", seq: 0 } },
    [target({ commands: [], checkPlan: null, assessment: { class: "high", hardBlocks: [], summary: "Keeps on the device a change its checks did not let Corelens confirm: nothing is sent." } })]);
  await emit("corelens://change", parent);
  await emit("corelens://change", rb);
  await emit("corelens://change", kp);
  await settle(page);
  const status = await dialog.locator(".cv-change-tstatus").innerText().catch(() => "");
  check("a change held only for comparison reads held for your comparison, not failed", (await dialog.getAttribute("data-change")) === "c0ffee35" && /held for your comparison/.test(status) && !/fail/i.test(status) && !/check failed/.test(await dialog.locator('[data-hint="change-device-state"]').innerText().catch(() => "")), status);
  check("with no timer, keeping it is offered beside rolling it back, and says nothing is sent", (await held.locator('[data-option="rollback"]').count()) === 1 && (await held.locator('[data-option="keep"]').count()) === 1 && /Keeping it sends nothing/.test(await held.locator('[data-hint="held-no-timer"]').innerText()));
  await held.locator('[data-action="held-deny"]').click();
  await settle(page);
  for (const c of [rb, kp]) await emit("corelens://change", { ...c, status: "denied", decidedMs: Date.now(), decidedBy: "operator" });
  await settle(page);
  await dialog.locator('[data-action="change-close"]').click();
  await settle(page);
}

// ------------------------------------------------- a clean change
const clean = { rows: [regressedChecks.rows[0]], regressions: 0, notCompared: 0, verdict: "clean" };
await emit("corelens://change", change("c0ffee41", {}));
await settle(page);
await emit("corelens://change", change("c0ffee41", { status: "done", decidedMs: Date.now(), decidedBy: "operator" }, [target({ status: "verified", checks: clean, message: "Pushed and verified." })]));
await settle(page);
check("a clean change says only the expected facts moved and offers nothing to decide", (await dialog.getAttribute("data-change")) === "c0ffee41" && (await dialog.locator('[data-region="change-checks"]').getAttribute("data-verdict")) === "clean" && /only the facts the change was expected to move moved/.test(await dialog.locator('[data-hint="check-verdict"]').innerText()) && (await held.count()) === 0);

await dialog.locator('[data-action="change-close"]').click();
await settle(page);

// ------------------------------------------------- what the change reaches, before approval
const cite = (device, command) => ({ device, command, ranMs: t0, clock: "computed" });
const reach = {
  run: { id: "run-0001", finishedMs: t0 - 3600000, ageMs: 3600000 },
  staleness: { state: "stale", lines: 3 },
  objects: [
    { object: { kind: "interface", name: "GigabitEthernet1/0/24" }, change: "changed", known: true, unknown: null,
      dependents: [{ device: "CORE-1", kind: "adjacency", subject: "ospf 192.0.2.11", because: "adjacency_on_port", cite: cite("CORE-1", "show ip ospf neighbor") }], reached: ["CORE-1"] },
  ],
  unknownLines: [{ line: "ntp server 192.0.2.123", unknown: { reason: "not_mapped" } }],
  flows: [{ flow: { from: "SW1", to: "192.0.2.200", origin: "proposal" }, verdict: "unknown" }],
  neighbours: [
    { device: "CORE-1", runName: "CORE-1", address: "192.0.2.11", read: true, why: null, steps: [plan.steps[1]] },
    { device: "DIST-9", runName: "DIST-9", address: null, read: false, why: "not read: it has no address in the diagram", steps: [] },
  ],
  raised: ["adjacency", "reachesDevices", "unknown"],
  classByText: "medium",
};
await emit("corelens://change", change("c0ffee51", {}, [target({ assessment: { class: "high", hardBlocks: [], summary: "Changes an interface. High risk by what it reaches." }, blastRadius: reach, checkPlan: { ...plan, neighbours: [{ device: "CORE-1", address: "192.0.2.11", steps: [plan.steps[1]] }] } })]));
await settle(page);
{
  const shown = dialog.locator('[data-region="change-reach"]');
  const text = await shown.innerText().catch(() => "");
  check("before approval the dialog shows what the change reaches", (await shown.count()) === 1, text);
  const logins = shown.locator('[data-region="change-reach-logins"]');
  const logged = await logins.innerText().catch(() => "");
  check("each device it will log in to, at the address dialled, with the commands sent there", /CORE-1/.test(logged) && /192\.0\.2\.11/.test(logged) && /show ip ospf neighbor/.test(logged), logged);
  check("a device it reaches that will not be read, and why", /DIST-9/.test(text) && /no address in the diagram/.test(text), text);
  check("that the run it was read from differs from the device now", /From the collection run that finished \S/.test(text) && !/run-0001/.test(text) && /3 lines/.test(text), text);
  check("which lines' reach cannot be assessed, and why", /ntp server 192\.0\.2\.123/.test(text) && /not mapped|cannot say what/i.test(text), text);
  check("a flow whose outcome cannot be told", /192\.0\.2\.200/.test(text) && /cannot be told|unknown/i.test(text), text);
}
await dialog.locator('[data-action="change-deny"]').click();
await settle(page);

// ------------------------------------------------- a secret only the engineer types, and a change Corelens cannot undo
const SLOT = "<secret-typed-at-approval>";
const TYPED = "Fixture-Typed-Psk-9";
const forti = (over) => target({
  device: "FW1", address: "192.0.2.20", platform: "fortiOs", platformName: "Fortinet FortiOS", checkPlan: null, verifyCommands: [], verifyRatings: [],
  commands: ["config vpn ipsec phase1-interface", 'edit "vpn-to-branch"', "set keylife 3600", `set psksecret ${SLOT}`, "next", "end"],
  predicted: [], predictedIsModel: false, rollbackPlan: "A configuration transaction.", secretSlots: [3],
  undo: { automatic: true, how: "By a counter-change of its own, offered after the push as a rollback that needs its own approval.", lines: ["config vpn ipsec phase1-interface", '    edit "vpn-to-branch"', "        set keylife 28800", "        set psksecret <removed-by-corelens>", "    next", "end"] },
  ...over,
});
await emit("corelens://change", change("c0ffee51", {}, [forti({})]));
await settle(page);
{
  const undo = dialog.locator('[data-region="change-undo-plan"]');
  const text = await undo.innerText().catch(() => "");
  check("before approval the dialog says how the change would be undone, and its lines, the key masked", (await undo.getAttribute("data-automatic")) === "true" && /counter-change/.test(text) && /set keylife 28800/.test(text) && /set psksecret <removed-by-corelens>/.test(text), text);
  check("a change Corelens can undo asks for no tick", (await dialog.locator('[data-field="change-accept-irreversible"]').count()) === 0);
  const field = dialog.locator('[data-field="change-secret-value"]');
  check("the line waiting for a secret gets a password field of its own, naming the line", (await field.count()) === 1 && (await field.getAttribute("type")) === "password" && (await field.getAttribute("data-line")) === "3" && /line 4/.test(await dialog.locator('[data-region="change-secret-values"]').innerText()));
  const approve = dialog.locator('[data-action="change-approve"]');
  await dialog.locator('[data-field="change-tick"]').check();
  check("Approve waits for the secret, and says so", (await approve.isDisabled()) && (await dialog.locator('[data-hint="change-extras-owed"]').count()) === 1);
  await field.fill(TYPED);
  check("typed, it can be approved", !(await approve.isDisabled()));
  check("the secret is never shown as text in the dialog", !(await dialog.innerText()).includes(TYPED));
  await approve.click();
  await settle(page);
  const last = (await sent("change_decide")).at(-1)?.args;
  check("approving sends the secret to Rust with its device and line, and no tick", last?.id === "c0ffee51" && JSON.stringify(last.values) === JSON.stringify([{ seq: 0, line: 3, value: TYPED }]) && JSON.stringify(last.irreversible) === "[]", JSON.stringify(last));
  check("and keeps it nowhere on the page", !(await page.evaluate((v) => JSON.stringify(localStorage) + JSON.stringify(sessionStorage) + document.body.innerHTML, TYPED)).includes(TYPED));
}
await emit("corelens://change", change("c0ffee51", { status: "running", decidedMs: Date.now(), decidedBy: "operator" }, [forti({ status: "running" })]));
await settle(page);
await dialog.locator('[data-action="change-close"]').click();
await settle(page);

const stuck = forti({ secretSlots: [], commands: ["config firewall addrgrp", 'edit "G1"', 'append member "A2"', "next", "end"], undo: { automatic: false, how: "Corelens could not work out how to undo this change: what `append` does to the configuration is not worked out beforehand.", lines: [] } });
await emit("corelens://change", change("c0ffee52", {}, [stuck]));
await settle(page);
{
  const undo = dialog.locator('[data-region="change-undo-plan"]');
  const tick = dialog.locator('[data-field="change-accept-irreversible"]');
  const approve = dialog.locator('[data-action="change-approve"]');
  check("a change Corelens cannot undo says so before approval", (await undo.getAttribute("data-automatic")) === "false" && /cannot undo this change/i.test(await undo.innerText()) && /append/.test(await undo.innerText()));
  check("its tick is offered and never given for the engineer", (await tick.count()) === 1 && !(await tick.isChecked()) && /I accept this cannot be undone by Corelens/.test(await undo.innerText()));
  await dialog.locator('[data-field="change-tick"]').check();
  check("Approve waits for the tick", await approve.isDisabled());
  await tick.check();
  check("ticked, it can be approved", !(await approve.isDisabled()));
  await approve.click();
  await settle(page);
  const last = (await sent("change_decide")).at(-1)?.args;
  check("approving sends the tick to Rust", last?.id === "c0ffee52" && JSON.stringify(last.irreversible) === "[0]" && JSON.stringify(last.values) === "[]", JSON.stringify(last));
}
// The push failed: the card says what state the unit is in, and lists
// what was sent with the unit's own words.
await emit("corelens://change", change("c0ffee52", { status: "failed", decidedMs: Date.now(), decidedBy: "operator" }, [{ ...stuck, status: "pushFailed", message: "A line was refused (Command parse error before 'append'); the transaction was aborted and nothing was left changed.", push: [
  { command: "execute config-transaction start", output: "" },
  { command: "config firewall addrgrp", output: "" },
  { command: 'edit "G1"', output: "" },
  { command: 'append member "A2"', output: "Command parse error before 'append'\nCommand fail. Return code -61" },
  { command: "execute config-transaction abort", output: "" },
] }]));
await settle(page);
{
  const sentRegion = dialog.locator('[data-region="change-sent"]');
  const text = await sentRegion.innerText().catch(() => "");
  check("after a failed push the card says the state of the device in plain words", /did not go through/.test(await sentRegion.locator('[data-hint="change-device-state"]').innerText().catch(() => "")), text);
  check("and lists the lines sent with the device's own words", /append member "A2"/.test(text) && /Command parse error before 'append'/.test(text) && /config-transaction abort/.test(text), text);
  check("the lines sent and their replies read as one block, not a box per line", (await sentRegion.locator("pre").count()) === 1, String(await sentRegion.locator("pre").count()));
}
await dialog.locator('[data-action="change-close"]').click();
await settle(page);

await browser.close();
console.log(failures === 0 ? "\nall ok" : `\n${failures} failure(s)`);
process.exit(failures === 0 ? 0 : 1);
