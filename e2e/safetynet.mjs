// What undoes a change, and the device's own timer, in the approval
// dialog, against a stubbed backend that records every message the page
// sends and lets the harness play Rust's events: before approval each
// device shows its platform's sentence and its safety net (what is kept
// before the push, whether and when it reverts by itself, what it does at
// its deadline, the one way back), with nothing ticked; once pushed, the
// deadline Rust froze counts down with when Corelens reads the device back
// and until when it confirms; the countdown reaching zero sends nothing and
// assumes nothing; the read-back's outcome is shown when Rust reports it;
// on a held device, Keep is possible until the keep proposal's own
// deadline. Invented names and documentation-range addresses only.
import { chromium, settle, until } from "./harness.mjs";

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

// The safety-net rows as Rust's table gives them, one per platform.
const rows = {
  ciscoIos: { platform: "ciscoIos", mechanism: "a copy of the running configuration on flash, `copy running-config flash:corelens-<id>.cfg`", timer: { command: "configure terminal revert timer <minutes>", unit: "minutes", min: 1, max: 120, needs: "`archive` with a `path`" }, confirm: "configure confirm", statusRead: "show archive config rollback timer", rollback: "one of: `configure revert now` while the timer runs; `configure replace` from the copy on flash; the reverse of the change's lines", persistence: "running only: lost at a restart unless saved", save: "write memory", refusedLine: "the lines typed before it are taken out by their reverse", atExpiry: "the device puts back by itself the configuration it archived when the timer started" },
  junos: { platform: "junos", mechanism: "the device's commit history", timer: { command: "commit confirmed <minutes> comment \"corelens <change>\"", unit: "minutes", min: 1, max: 65535, needs: null }, confirm: "commit comment \"corelens <change> confirm\"", statusRead: "show system commit", rollback: "the configuration before the commit Corelens made, found by its comment in `show system commit` (`rollback <n>`, previewed with `show | compare rollback <n>`, then `commit`), only where no other commit came after it", persistence: "persistent: a commit", save: null, refusedLine: "this session's candidate is discarded (`rollback 0`)", atExpiry: "the device rolls back by itself to the configuration before the unconfirmed commit and commits that" },
  ciscoNxOs: { platform: "ciscoNxOs", mechanism: "a checkpoint, `checkpoint corelens-<id>`", timer: null, confirm: null, statusRead: null, rollback: "the reverse of the change's lines", persistence: "running only: lost at a restart unless saved", save: "copy running-config startup-config", refusedLine: "the lines typed before it are taken out by their reverse", atExpiry: null },
  arubaOsCx: { platform: "arubaOsCx", mechanism: "a checkpoint, `copy running-config checkpoint corelens-<id>`", timer: null, confirm: null, statusRead: null, rollback: "the reverse of the change's lines", persistence: "running only: lost at a restart unless saved", save: "write memory", refusedLine: "the lines typed before it are taken out by their reverse", atExpiry: null },
  fortiOs: { platform: "fortiOs", mechanism: "a configuration transaction, `execute config-transaction start`", timer: null, confirm: null, statusRead: null, rollback: "its counter-change, typed in a transaction of its own", persistence: "persistent", save: null, refusedLine: "the transaction is aborted", atExpiry: null },
  panOs: { platform: "panOs", mechanism: "the configuration saved to a named file", timer: null, confirm: null, statusRead: null, rollback: "none yet", persistence: "persistent: a commit", save: null, refusedLine: "the candidate is reverted", atExpiry: null },
};
const timerOf = (command, minutes) => ({ minutes, unit: "minutes", command: command.replace("<minutes>", String(minutes)), estimateMs: 190000, decisionMs: 180000, marginMs: 30000, min: 1, max: 120, dropped: [], readBackGraceMs: 30000 });

// Each device and the sentence Rust gave it.
const devices = [
  { device: "SW1", platform: "ciscoIos", platformName: "Cisco IOS / IOS-XE", net: rows.ciscoIos, timer: timerOf(rows.ciscoIos.timer.command, 7), sentence: "IOS-ARCHIVE-SENTENCE: the push runs under the device's revert timer of 7 minutes." },
  { device: "SW2", platform: "ciscoIos", platformName: "Cisco IOS / IOS-XE", net: rows.ciscoIos, timer: null, sentence: "IOS-PLAIN-SENTENCE: this device has no archive path configured, so it has no revert timer." },
  { device: "SW3", platform: "junos", platformName: "Juniper Junos", net: rows.junos, timer: timerOf(rows.junos.timer.command, 9), sentence: "JUNOS-SENTENCE: commit confirmed with a timer of 9 minutes; any commit confirms it, another administrator's too." },
  { device: "SW4", platform: "ciscoNxOs", platformName: "Cisco NX-OS", net: rows.ciscoNxOs, timer: null, sentence: "NXOS-SENTENCE: a checkpoint first." },
  { device: "SW5", platform: "arubaOsCx", platformName: "Aruba AOS-CX", net: rows.arubaOsCx, timer: null, sentence: "AOSCX-SENTENCE: a checkpoint first." },
  { device: "FW1", platform: "fortiOs", platformName: "Fortinet FortiOS", net: rows.fortiOs, timer: null, sentence: "FORTIOS-SENTENCE: a configuration transaction, aborted on any error." },
  { device: "FW2", platform: "panOs", platformName: "Palo Alto PAN-OS", net: rows.panOs, timer: null, sentence: "PANOS-SENTENCE: the configuration saved to a named file first." },
];

const target = (seq, d, over = {}) => ({
  seq, device: d.device, address: `192.0.2.${10 + seq}`, platform: d.platform, platformName: d.platformName,
  commands: ["interface Gi1/0/24", " description LAB-PORT"], verifyCommands: [], verifyRatings: [],
  assessment: { class: "low", hardBlocks: [], summary: "Changes a description." },
  predicted: [{ mark: "+", text: " description LAB-PORT" }], predictedIsModel: true,
  rollbackPlan: d.sentence, status: "pending", message: "", snapshot: "",
  actual: [], push: [], verification: [], rollback: [], confirmByMs: null, readBackAtMs: null, updatedMs: NOW,
  checkPlan: null, checks: null, timer: d.timer, safetyNet: d.net,
  ...over,
});
const change = (id, over, targets) => ({
  id, projectId: "p1", kind: "change", source: "chat", proposer: "Corelens chat (anthropic, claude-opus-5-5)", reason: "label the spare ports",
  createdMs: Date.now(), deadlineMs: Date.now() + 600000, status: "pending", decidedMs: null, decidedBy: "", note: "",
  targets, ...over,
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

const emit = (event, payload) => page.evaluate(([e, p]) => window.__emit(e, p), [event, payload]);
const changeCalls = () => page.evaluate(() => window.__calls.filter((x) => x.cmd.startsWith("change_") && x.cmd !== "change_list").map((x) => x.cmd));
// A time of day as the dialog writes it: the way the Times setting says,
// by the same formatter the page uses.
const shownAt = (ms) => page.evaluate(async (m) => (await import("/src/lib/timeFormat.ts")).formatClock(m, window.__cvStore.getState().settings.timeFormat), ms);
const dialog = page.locator('[data-region="change-approval"]');
const card = (device) => dialog.locator(`.cv-change-target[data-device="${device}"]`);

// ------------------------------------------------- before approval: what undoes this, per platform
// What the push types, and the device's own diff from a trial in its candidate.
const typedSw1 = [
  { text: "show archive config rollback timer", kind: "read" },
  { text: "configure terminal revert timer 7", kind: "mode" },
  { text: "interface Gi1/0/24", kind: "line" },
  { text: " description LAB-PORT", kind: "line" },
  { text: "end", kind: "mode" },
];
const extra = {
  SW1: { typed: typedSw1 },
  SW3: {
    typed: [{ text: "configure exclusive", kind: "mode" }, { text: "set interfaces ge-0/0/5 description LAB-PORT", kind: "line" }, { text: 'commit confirmed 9 comment "corelens 5afe0001"', kind: "commit" }, { text: "exit", kind: "mode" }],
    trial: { command: "show | compare", diff: "[edit interfaces ge-0/0/5]\n+   description LAB-PORT;", note: "", exchanges: [{ command: "configure exclusive", output: "Entering configuration mode" }, { command: "set interfaces ge-0/0/5 description LAB-PORT", output: "" }, { command: "show | compare", output: "[edit interfaces ge-0/0/5]" }, { command: "rollback 0", output: "load complete" }, { command: "exit", output: "" }] },
  },
  SW4: { trial: { command: "show | compare", diff: "", note: "`run show version` is not typed before approval", exchanges: [] } },
};
const proposal = change("5afe0001", {}, devices.map((d, i) => target(i, d, extra[d.device] ?? {})));
await emit("corelens://change", proposal);
await settle(page);
check("the proposal opens the dialog by itself with nothing ticked", (await dialog.count()) === 1 && (await dialog.locator('[data-field="change-tick"]:checked').count()) === 0);
for (const d of devices) {
  const undo = card(d.device).locator('[data-region="what-undoes"]');
  const text = await undo.innerText().catch(() => "");
  const sentence = await undo.locator('[data-hint="undo-sentence"]').innerText().catch(() => "");
  check(`${d.device} (${d.platformName}${d.timer ? ", with a timer" : ""}) shows its platform's sentence as Rust gave it`, (await undo.count()) === 1 && sentence.trim() === d.sentence && (await undo.getAttribute("data-platform")) === d.platform, sentence);
  check(`${d.device}: what is kept before the push, the one way back, a refused line and a restart, from the safety net`, /What undoes this/i.test(text) && text.includes(d.net.mechanism.split("`")[0].trim()) && text.includes(d.net.rollback.split("`")[0].trim()) && text.includes(d.net.refusedLine.split("`")[0].trim()) && text.includes(d.net.persistence), text);
  const reverts = await undo.locator('[data-fact="reverts"]').innerText();
  const expiry = undo.locator('[data-fact="at-expiry"]');
  if (d.timer) {
    check(`${d.device}: it reverts by itself after the minutes frozen for it, typed as the push types them, and says what happens then`, (await undo.getAttribute("data-reverts")) === "yes" && reverts.includes(`Yes, ${d.timer.minutes} minutes after the push`) && reverts.includes(d.timer.command) && (await expiry.innerText()).includes("by itself"), reverts);
    const planned = card(d.device).locator('[data-region="confirm-timer"][data-phase="planned"]');
    const ptext = await planned.innerText().catch(() => "");
    check(`${d.device}: the timer it will be given, the read-back after its deadline, the time to decide and the margin`, (await planned.count()) === 1 && ptext.includes(`given ${d.timer.minutes} minutes from the push`) && /reads the device back 30 seconds after its deadline/.test(ptext) && /about 3 minutes of the timer/.test(ptext) && /last 30 seconds/.test(ptext), ptext);
  } else {
    check(`${d.device}: it does not revert by itself, and says why`, (await undo.getAttribute("data-reverts")) === "no" && (await expiry.count()) === 0 && (await card(d.device).locator('[data-region="confirm-timer"]').count()) === 0 && (d.net.timer ? /needs archive with a path/.test(reverts) : /no confirm timer/.test(reverts)), reverts);
  }
}
check("a save, where the platform needs one, is named as its own approval", /Saving is an approval of its own: write memory/.test(await card("SW1").locator('[data-fact="persistence"]').innerText()));
check("commands in the safety net are shown as code", (await card("SW1").locator('[data-fact="mechanism"] code').innerText()) === "copy running-config flash:corelens-<id>.cfg");
const typedRows = card("SW1").locator('[data-region="change-typed"] li');
check("every line the push types is listed in order, each with what it is", (await typedRows.count()) === typedSw1.length && (await typedRows.nth(1).getAttribute("data-kind")) === "mode" && (await typedRows.nth(1).innerText()).includes("configure terminal revert timer 7") && (await typedRows.nth(2).getAttribute("data-kind")) === "line", await card("SW1").locator('[data-region="change-typed"]').innerText().catch(() => ""));
check("the commit line is listed with the frozen timer", (await card("SW3").locator('[data-region="change-typed"] li[data-kind="commit"]').innerText()).includes("commit confirmed 9"));
check("a trial shows the device's own diff and says nothing was committed", (await card("SW3").locator('[data-field="change-trial-diff"]').innerText()).includes("+   description LAB-PORT;") && /Nothing was committed/.test(await card("SW3").locator('[data-region="change-trial"]').innerText()));
check("a trial not run says why", (await card("SW4").locator('[data-hint="change-trial-not-run"]').innerText()).includes("is not typed before approval"));
check("a device without a trial shows none", (await card("SW1").locator('[data-region="change-trial"]').count()) === 0);
check("nothing is sent before a decision", (await changeCalls()).length === 0, JSON.stringify(await changeCalls()));
await dialog.locator('[data-action="change-deny"]').click();
await settle(page);
await emit("corelens://change", { ...proposal, status: "denied", decidedMs: Date.now(), decidedBy: "operator", targets: proposal.targets.map((t) => ({ ...t, status: "denied" })) });
await settle(page);
check("a denied device shows no timer", (await dialog.locator('[data-region="confirm-timer"]').count()) === 0);
await dialog.locator('[data-action="change-close"]').click();
await settle(page);

// ------------------------------------------------- pushed: the countdown to the frozen deadline
const ios = devices[0];
const pushed = change("5afe0002", {}, [target(0, ios)]);
await emit("corelens://change", pushed);
await settle(page);
await dialog.locator('[data-field="change-tick"]').check();
await dialog.locator('[data-action="change-approve"]').click();
await settle(page);
const deadline = Date.now() + 90000;
const readBackAt = deadline + 30000;
await emit("corelens://change", { ...pushed, status: "running", decidedMs: Date.now(), decidedBy: "operator", targets: [target(0, ios, { status: "running", confirmByMs: deadline, readBackAtMs: readBackAt, message: "Verifying…" })] });
await settle(page);
{
  const timer = card("SW1").locator('[data-region="confirm-timer"][data-phase="counting"]');
  const at = await timer.locator('[data-hint="timer-deadline"]').innerText().catch(() => "");
  check("the frozen deadline counts down: when the device reverts by itself, and how long is left", at.includes(`Device reverts by itself at ${await shownAt(deadline)}`) && /· 01:[23]\d left/.test(at), at);
  check("when Corelens reads it back is the time Rust gave", (await timer.locator('[data-hint="timer-read-back"]').innerText()).includes(`reads it back at ${await shownAt(readBackAt)}`));
  check("and until when Corelens confirms, the margin taken off the deadline", (await timer.locator('[data-hint="timer-confirm-by"]').innerText()).includes(`only before ${await shownAt(deadline - 30000)}`));
  const before = at.match(/(\d{2}):(\d{2}) left/);
  // The countdown goes on the clock, once a second: wait for a later reading.
  const secs = (m) => Number(m[1]) * 60 + Number(m[2]);
  const after = await until(async () => (await timer.locator('[data-hint="timer-deadline"]').innerText()).match(/(\d{2}):(\d{2}) left/),
    (m) => !before || (m && secs(m) < secs(before)));
  check("and the countdown runs", before && after && Number(after[1]) * 60 + Number(after[2]) < Number(before[1]) * 60 + Number(before[2]), `${before?.[0]} → ${after?.[0]}`);
}

// ------------------------------------------------- the countdown reaches zero: nothing is done here
// The deadline passes on this window's clock soon after; the read-back is
// due well after that, so a loaded machine still sees the time between the
// two before the second one passes.
const soon = Date.now() + 1500;
const READ_BACK_AFTER = 15000;
const calls = (await changeCalls()).length;
await emit("corelens://change", { ...pushed, status: "failed", decidedMs: Date.now(), decidedBy: "operator", targets: [target(0, ios, { status: "deviceRollingBack", confirmByMs: soon, readBackAtMs: soon + READ_BACK_AFTER, message: "Held, not confirmed: a check failed." })] });
const dueTimer = card("SW1").locator('[data-region="confirm-timer"]');
await until(() => dueTimer.getAttribute("data-phase"), (ph) => ph === "due");
{
  const timer = card("SW1").locator('[data-region="confirm-timer"]');
  check("past the deadline by this window's clock, it says the deadline passed and assumes nothing", (await timer.getAttribute("data-phase")) === "due" && (await timer.locator('[data-hint="timer-deadline"]').innerText()).includes(`deadline passed at ${await shownAt(soon)}`) && /not assumed/.test(await timer.innerText()));
  check("and that Corelens reads it back at the time Rust gave", (await timer.locator('[data-hint="timer-read-back"]').innerText()).includes(`reads it back at ${await shownAt(soon + READ_BACK_AFTER)}`));
  check("the device is still shown waiting, not rolled back", (await card("SW1").getAttribute("data-target-status")) === "deviceRollingBack");
  const readBack = await until(() => timer.locator('[data-hint="timer-read-back"]').innerText(), (t) => /what it finds is shown here/.test(t));
  check("past the read-back time it waits for what the read-back finds", /what it finds is shown here/.test(readBack) && Date.now() >= soon + READ_BACK_AFTER, readBack);
  check("the countdown reaching zero sent nothing", (await changeCalls()).length === calls, JSON.stringify((await changeCalls()).slice(calls)));
  check("Read it now is still the engineer's to click", (await card("SW1").locator('[data-action="change-read-back"]').count()) === 1);
}

// ------------------------------------------------- the read-back's outcome
await emit("corelens://change", { ...pushed, status: "failed", decidedMs: Date.now(), decidedBy: "operator", targets: [target(0, ios, { status: "rolledBack", confirmByMs: null, readBackAtMs: null, readBackFound: "rolledBackByDevice",
  readBack: [{ command: "show archive config rollback timer", output: "No Rollback Confirmed Change pending" }, { command: "show running-config", output: "hostname SW1" }],
  message: "Rolled back by the device: its confirm timer ran out. `show archive config rollback timer` reads: No Rollback Confirmed Change pending; the running configuration is as it was before the change." })] });
await settle(page);
{
  const timer = card("SW1").locator('[data-region="confirm-timer"]');
  const outcome = await timer.locator('[data-hint="timer-outcome"]').innerText().catch(() => "");
  check("the read-back's outcome: the device put the configuration back by itself", (await timer.getAttribute("data-phase")) === "settled" && /Read back after its deadline: the device had put the configuration from before the change back by itself/.test(outcome), outcome);
  check("with the reading itself in the device's message and its log", /No Rollback Confirmed Change pending/.test(await card("SW1").locator('[data-hint="change-message"]').innerText()) && (await card("SW1").locator('[data-region="change-read-back"]').count()) === 1);
  check("no countdown is left", (await timer.locator('[data-hint="timer-deadline"]').count()) === 0);
}
await emit("corelens://change", { ...pushed, status: "failed", decidedMs: Date.now(), decidedBy: "operator", targets: [target(0, ios, { status: "verifyFailed", confirmByMs: null, readBackAtMs: null, readBackFound: "stillChanged",
  readBack: [{ command: "show archive config rollback timer", output: "No Rollback Confirmed Change pending" }], message: "The device's confirm timer is no longer pending, but its running configuration still holds the change." })] });
await settle(page);
check("a read-back that finds the change still there says so", /the device still holds the change/.test(await card("SW1").locator('[data-hint="timer-outcome"]').innerText().catch(() => "")));
// A read-back that could not tell is not one that found the change.
await emit("corelens://change", { ...pushed, status: "failed", decidedMs: Date.now(), decidedBy: "operator", targets: [target(0, ios, { status: "verifyFailed", confirmByMs: null, readBackAtMs: null, readBackFound: "unknown",
  readBack: [{ command: "show archive config rollback timer", output: "No Rollback Confirmed Change pending" }], message: "Whether the change is still on the device cannot be told from here." })] });
await settle(page);
{
  const outcome = await card("SW1").locator('[data-hint="timer-outcome"]').innerText().catch(() => "");
  check("a read-back that could not tell says so, and not that the device still holds the change", /cannot be told from here/.test(outcome) && !/: the device still holds the change\./.test(outcome), outcome);
}
// Found still changed, then rolled back on approval: Corelens rolled it
// back, not the device by itself.
await emit("corelens://change", { ...pushed, status: "failed", decidedMs: Date.now(), decidedBy: "operator", targets: [target(0, ios, { status: "rolledBack", confirmByMs: null, readBackAtMs: null, readBackFound: "stillChanged",
  readBack: [{ command: "show archive config rollback timer", output: "No Rollback Confirmed Change pending" }], message: "Rolled back by change c9." })] });
await settle(page);
{
  const outcome = await card("SW1").locator('[data-hint="timer-outcome"]').innerText().catch(() => "");
  check("a change rolled back on approval after its read-back is not said to have rolled back by itself", /the change is rolled back/.test(outcome) && !/by itself/.test(outcome), outcome);
}
await dialog.locator('[data-action="change-close"]').click().catch(() => undefined);
await settle(page);

// ------------------------------------------------- held: Keep is possible until the keep's own deadline
const junos = devices[2];
const heldBy = Date.now() + 6 * 60000;
const held = change("5afe0003", { status: "failed", decidedMs: Date.now(), decidedBy: "operator" }, [target(0, junos, { status: "deviceRollingBack", confirmByMs: heldBy, readBackAtMs: heldBy + 30000, message: "Held, not confirmed." })]);
const keepDeadline = heldBy - 60000;
const keep = change("5afe0004", { kind: "keep", source: "corelens", proposer: "Corelens, after change 5afe0003", reason: "held", parent: { id: "5afe0003", seq: 0 }, deadlineMs: keepDeadline },
  [target(0, junos, { commands: ["configure exclusive", "commit comment \"corelens 5afe0003 confirm\"", "exit"], timer: null, safetyNet: null, rollbackPlan: "Confirms the timer.", assessment: { class: "high", hardBlocks: [], summary: "Keeps a change whose checks failed." } })]);
await emit("corelens://change", held);
await emit("corelens://change", keep);
await settle(page);
{
  const box = dialog.locator('[data-region="change-held"]');
  const timer = box.locator('[data-region="confirm-timer"]');
  check("a held change opens by itself with its timer inside the choice, nothing chosen", (await dialog.getAttribute("data-change")) === "5afe0003" && (await timer.count()) === 1 && (await box.locator('[data-field="held-choice"]:checked').count()) === 0);
  const until = await timer.locator('[data-hint="timer-keep-until"]').innerText().catch(() => "");
  check("Keep is possible until the keep proposal's own deadline", until.includes(`Keep is possible until ${await shownAt(keepDeadline)}`) && /· 0[45]:\d{2} left/.test(until), until);
  check("and the deadline and read-back are the held device's", (await timer.locator('[data-hint="timer-deadline"]').innerText()).includes(await shownAt(heldBy)) && (await timer.locator('[data-hint="timer-read-back"]').innerText()).includes(await shownAt(heldBy + 30000)));
  check("the card shows the timer once, inside the choice", (await card("SW3").locator('[data-region="confirm-timer"]').count()) === 1);
}

await browser.close();
console.log(failures === 0 ? "\nall ok" : `\n${failures} failure(s)`);
process.exit(failures === 0 ? 0 : 1);
