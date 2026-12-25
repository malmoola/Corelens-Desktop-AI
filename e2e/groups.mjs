// Collect in ordered groups, driven through the real Backups tab.
//
// The Tauri bridge is stubbed, and backup events are sent into the page the
// way Tauri delivers them — adjacently tagged, through the registered
// listener — so the panel's own queue decides when each group starts. Every
// `start_backup` call is recorded, which is what proves the order, the
// pauses, and that a failure is visible before the next group begins.
//
// Every name and address here is invented for the test.
//
//     npm run dev            # in another terminal
//     node e2e/groups.mjs
import { chromium, settle } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const device = (id, label, address, role, tags = [], x = 100) => ({
  id,
  type: "device",
  position: { x, y: 100 },
  data: {
    label, deviceType: "generic", tags, ...(role ? { role } : {}),
    addresses: [{ id: `${id}-a`, label: "Mgmt", address, isPrimary: true }],
    locked: false, maintenance: false, showDetails: true,
  },
});

const project = {
  meta: { id: "grp", name: "Groups", customer: "", site: "", ticket: "", engineer: "",
    description: "", createdAt: NOW, updatedAt: NOW, archived: false },
  documentVersion: 1,
  document: {
    nodes: [
      device("a", "LAB-SW-A", "192.0.2.10", "", ["bench"], 100),
      device("b", "LAB-RTR-B", "192.0.2.20", "Lab Router", [], 400),
      device("c", "LAB-FW-C", "192.0.2.30", "Lab Firewall", [], 700),
    ],
    edges: [], probes: [], canvas: {},
  },
};

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1700, height: 1200 } });

await page.addInitScript(({ p }) => {
  if (!localStorage.getItem("corelens.projects.v1")) {
    localStorage.setItem("corelens.projects.v1", JSON.stringify({ [p.meta.id]: p }));
  }
  const listeners = {}, callbacks = {};
  let next = 1;
  const SKEY = "cv.e2e.groups.settings";
  window.__cvSettings = { backupFolder: "/tmp/corelens-e2e-not-a-real-folder",
    ...JSON.parse(localStorage.getItem(SKEY) ?? "{}") };
  window.__cvCalls = [];
  window.__cvRefuse = false;
  // Deliver a backend event exactly as Tauri would: to the registered handler,
  // with the enum tagged adjacently.
  window.__cvEmit = (payload) => {
    for (const l of listeners["corelens://backup"] ?? []) callbacks[l.handler]?.({ event: "corelens://backup", id: 0, payload });
  };
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback(cb) { const id = next++; callbacks[id] = cb; return id; },
    invoke(cmd, args) {
      // A listener removed hears nothing more, as in the application: a
      // panel that has left the screen must not go on hearing through a
      // stand-in that kept it.
      if (cmd === "plugin:event|listen") {
        const eventId = next++;
        (listeners[args.event] ??= []).push({ eventId, handler: args.handler });
        return Promise.resolve(eventId);
      }
      if (cmd === "plugin:event|unlisten") {
        listeners[args.event] = (listeners[args.event] ?? []).filter((l) => l.eventId !== args.eventId);
        return Promise.resolve();
      }
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "",
        engineer: "", description: "", created_at: p.meta.createdAt,
        updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "load_project")
        return Promise.resolve({ meta, document_version: p.documentVersion, document: p.document });
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1", ...window.__cvSettings });
      if (cmd === "set_setting") {
        window.__cvCalls.push({ cmd, args });
        if (args.value === null || args.value === undefined) delete window.__cvSettings[args.key];
        else window.__cvSettings[args.key] = args.value;
        const { backupFolder, ...rest } = window.__cvSettings;
        void backupFolder;
        localStorage.setItem(SKEY, JSON.stringify(rest));
        return Promise.resolve();
      }
      if (cmd === "start_backup" || cmd === "cancel_backup") {
        window.__cvCalls.push({ cmd, args });
        if (cmd === "start_backup" && window.__cvRefuse) return Promise.reject("Choose at least one device to back up.");
        return Promise.resolve();
      }
      if (cmd === "vault_status") return Promise.resolve({ exists: false, unlocked: false });
      return Promise.resolve([]);
    },
  };
}, { p: project });

page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));

const openBackups = async () => {
  await page.goto(URL, { waitUntil: "networkidle" });
  await settle(page);
  await page.locator(".cv-project-open").first().click();
  await settle(page);
  await page.locator("button", { hasText: "Backups" }).first().click();
  await settle(page);
};

const section = page.locator(".cv-collection-groups");
const groupRows = section.locator("fieldset");
const groupField = (i, label) =>
  groupRows.nth(i).locator(".cv-field", { has: page.locator(`span:text-is("${label}")`) }).locator("input").first();
const option = (label) => section.locator(".cv-check", { hasText: label }).locator("input");
// The dock's own button: the inspector's diagram summary offers "Back up devices" too, which only opens this tab.
// On the run bar: a run that had failures offers its own Back up above it.
const backUp = () => page.locator('[data-region="backup-run"] button', { hasText: /^Back up/ });
const starts = () => page.evaluate(() => window.__cvCalls.filter((c) => c.cmd === "start_backup"));
const namesIn = (call) => (call?.args?.input?.targets ?? []).map((t) => t.name);
const steps = () => page.locator(".cv-group-progress li").allInnerTexts();
const emit = async (payload) => { await page.evaluate((pl) => window.__cvEmit(pl), payload); await settle(page); };
// As the backend sends them: `run_backups` always emits started before
// finished, and the panel relies on that order to ignore a repeated finished.
const finishedOnly = (saved, failed, cancelled = false) =>
  emit({ kind: "finished", value: { saved, failed, cancelled } });
const finished = async (saved, failed, cancelled = false) => {
  await emit({ kind: "started", value: { devices: 1 } });
  await finishedOnly(saved, failed, cancelled);
};
const login = async () => {
  const field = (label) =>
    page.locator(".cv-discover-form .cv-field", { has: page.locator(`span:text-is("${label}")`) }).locator("input").first();
  await field("Username").fill("e2e-user");
  await field("Password").fill("e2e-not-a-password");
  await page.locator("button", { hasText: "Select all" }).click();
};

await openBackups();

// ------------------------------------------------------------- the groups

check("the Backups tab can collect in groups", (await section.count()) === 1);
check("no group ships built in", (await groupRows.count()) === 0);
check("the pause options appear only once there is a group", (await option("Pause between groups").count()) === 0);

await section.locator("button", { hasText: "Add group" }).click();
await section.locator("button", { hasText: "Add group" }).click();
await settle(page);
check("a new group starts matching nothing",
  (await groupField(0, "Roles").inputValue()) === "" && (await groupField(0, "Tags").inputValue()) === "");
await groupField(0, "Name").fill("Edge");
await groupField(0, "Roles").fill("lab router");
await groupField(1, "Name").fill("Switches");
await groupField(1, "Tags").fill("BENCH");
await settle(page);
check("pausing and stopping on failure are both on by default",
  (await option("Pause between groups").isChecked()) && (await option("Stop when a group has a failure").isChecked()));

const groupCell = async (name) =>
  (await page.locator(".cv-discover-table tbody tr", { hasText: name }).first().locator("td").nth(4).innerText()).trim();
check("the table says which group each device falls into",
  (await groupCell("LAB-RTR-B")) === "Edge" && (await groupCell("LAB-SW-A")) === "Switches" &&
    (await groupCell("LAB-FW-C")) === "Everything else",
  `${await groupCell("LAB-RTR-B")} / ${await groupCell("LAB-SW-A")} / ${await groupCell("LAB-FW-C")}`);

// ------------------------------------------------- run, pause, look, go on

await login();
await backUp().click();
await settle(page);
let calls = await starts();
check("only the first group starts", calls.length === 1 && JSON.stringify(namesIn(calls[0])) === '["LAB-RTR-B"]',
  JSON.stringify(calls.map(namesIn)));
let s = await steps();
check("the progress lists every group, first running and the rest waiting",
  s.length === 3 && s[0].startsWith("Running") && s[1].startsWith("Waiting") && s[2].startsWith("Waiting"), JSON.stringify(s));
check("the form is locked while it runs", await groupField(0, "Name").isDisabled());

await emit({ kind: "saved", value: { name: "LAB-RTR-B", address: "192.0.2.20", path: "/x", bytes: 10, kind: "running", unchanged: false } });
// A configuration filed without its closing line is said to be possibly
// incomplete, beside the file; a whole one is not.
await emit({ kind: "saved", value: { name: "LAB-RTR-C", address: "192.0.2.21", path: "/y", bytes: 12, kind: "running", unchanged: false, endsEarly: true } });
await settle(page);
{
  const rows = await page.locator(".cv-backup-results p").allInnerTexts();
  const whole = rows.find((r) => r.includes("LAB-RTR-B")) ?? "", short = rows.find((r) => r.includes("LAB-RTR-C")) ?? "";
  check("a backup missing its closing line says it may be incomplete", /may be incomplete/.test(short), short);
  check("and a whole one does not", whole !== "" && !/incomplete/.test(whole), whole);
}
// What is said of a device without failing it: why something asked for was
// not taken. It was put on the status line, and gone with the next thing
// said there, the group's own total at the latest.
await emit({ kind: "note", value: { address: "192.0.2.20", text: "startup-config: this platform keeps one configuration; the running one is the backup" } });
await finished(1, 0);
{
  const said = await page.locator('.cv-backup-results [data-region="backup-note"]').allInnerTexts();
  check("what a backup said of a device is still there when the group has ended",
    said.length === 1 && /192\.0\.2\.20: startup-config: this platform keeps one configuration/.test(said[0]), JSON.stringify(said));
}
calls = await starts();
check("with pausing on, the next group waits", calls.length === 1, `${calls.length}`);
const cont = page.locator(".cv-group-progress button", { hasText: /^Continue with/ });
check("and offers to continue with it by name", (await cont.innerText()).includes("Switches"), await cont.innerText());
check("the form stays locked while paused", await groupField(0, "Name").isDisabled() && await backUp().isDisabled());

await cont.click();
await settle(page);
calls = await starts();
check("continuing starts the second group", calls.length === 2 && JSON.stringify(namesIn(calls[1])) === '["LAB-SW-A"]',
  JSON.stringify(calls.map(namesIn)));
check("every group shares the run's one stamp", calls[0].args.stamp === calls[1].args.stamp, `${calls[0].args.stamp} ${calls[1].args.stamp}`);

await emit({ kind: "failed", value: { name: "LAB-SW-A", address: "192.0.2.10", reason: "authentication failed" } });
await finished(0, 1);
calls = await starts();
check("a group with a failure stops the collection", calls.length === 2, `${calls.length}`);
const results = await page.locator(".cv-backup-results").innerText().catch(() => "");
check("and the failure is visible before the next group starts",
  results.includes("LAB-SW-A") && results.includes("authentication failed"), results);
check("the pause says why", (await page.locator(".cv-group-progress").innerText()).includes("Switches had 1 failure"));
s = await steps();
check("the failed group reads as done with its count", s[1].includes("0 saved, 1 failed"), JSON.stringify(s));

await page.locator(".cv-group-progress button", { hasText: "Stop here" }).click();
await settle(page);
calls = await starts();
s = await steps();
check("stopping there runs nothing more", calls.length === 2 && s[2].startsWith("Not run"), JSON.stringify(s));
check("and Back up is available again", !(await backUp().isDisabled()));

// ------------------------------------ reordered, no pause, straight through

await option("Pause between groups").uncheck();
await groupRows.nth(1).locator('button[aria-label="Move Switches earlier"]').click();
await settle(page);
check("a group can be moved earlier", (await groupField(0, "Name").inputValue()) === "Switches");

await backUp().click();
await settle(page);
calls = await starts();
check("the moved group now runs first", calls.length === 3 && JSON.stringify(namesIn(calls[2])) === '["LAB-SW-A"]',
  JSON.stringify(calls.map(namesIn)));
await finished(1, 0);
// The same finished event again, after the next group was launched, must not
// start a third group over the second.
await finishedOnly(1, 0);
calls = await starts();
check("without pausing, a clean group goes straight on — once, even if finished arrives twice",
  calls.length === 4 && JSON.stringify(namesIn(calls[3])) === '["LAB-RTR-B"]', JSON.stringify(calls.map(namesIn)));
await finished(1, 0);
calls = await starts();
check("everything else runs last", calls.length === 5 && JSON.stringify(namesIn(calls[4])) === '["LAB-FW-C"]',
  JSON.stringify(calls.map(namesIn)));
await finished(1, 0);
s = await steps();
check("when the last group finishes every step is done",
  s.length === 3 && s.every((x) => x.startsWith("Done")) && !(await backUp().isDisabled()), JSON.stringify(s));

// --------------------------------------------------------- stop mid-group

await backUp().click();
await settle(page);
await page.locator("button", { hasText: /^Stop$/ }).click();
await settle(page);
check("Stop asks the backend to cancel",
  (await page.evaluate(() => window.__cvCalls.filter((c) => c.cmd === "cancel_backup").length)) === 1);
await finished(0, 0, true);
calls = await starts();
s = await steps();
check("a cancelled group runs nothing after it", calls.length === 6 && s[1].startsWith("Not run") && s[2].startsWith("Not run"),
  JSON.stringify(s));

// ------------------------------------------- the tab left while it runs

// The run is the backend's, not the panel's: looked away from, it goes on,
// and what it did is there when the tab is come back to.
{
  await option("Stop when a group has a failure").uncheck();
  const before = (await starts()).length;
  await backUp().click();
  await settle(page);
  const first = (await starts()).length;
  await page.locator('button[role="tab"][data-tab="ssh"]').click();
  await settle(page);
  const away = (await page.locator(".cv-collection-groups").count()) === 0;
  // The first group runs to its end with nobody looking: one device fails.
  await emit({ kind: "started", value: { devices: 1 } });
  await emit({ kind: "failed", value: { name: "LAB-SW-A", address: "192.0.2.10", reason: "the connection was refused" } });
  await finishedOnly(0, 1);
  await settle(page);
  calls = await starts();
  check("with the Backups tab left, the next group is still started when the first ends",
    away && first === before + 1 && calls.length === before + 2 && JSON.stringify(namesIn(calls.at(-1))) === '["LAB-RTR-B"]',
    `away=${away} ${before} -> ${first} -> ${calls.length} ${JSON.stringify(calls.map(namesIn).slice(before))}`);
  await page.locator('button[role="tab"][data-tab="backup"]').click();
  await settle(page);
  const results = await page.locator(".cv-backup-results").innerText().catch(() => "");
  check("back on the tab, the device that failed meanwhile is listed with its reason",
    results.includes("LAB-SW-A") && results.includes("the connection was refused"), results);
  check("Stop is offered, the run still being under way", (await page.locator("button", { hasText: /^Stop$/ }).count()) === 1);
  s = await steps();
  check("and the progress has the first group done and the second running",
    s.length === 3 && s[0].includes("0 saved, 1 failed") && s[1].startsWith("Running"), JSON.stringify(s));
  check("nothing typed as a password came back with it",
    (await page.locator('.cv-discover-form input[type="password"]').evaluateAll((els) => els.every((e) => e.value === ""))));
  await finished(1, 0);
  await finished(1, 0);
  s = await steps();
  check("the collection runs to its end from there", s.every((x) => x.startsWith("Done")) && !(await page.locator("button", { hasText: /^Stop$/ }).count()), JSON.stringify(s));
  await option("Stop when a group has a failure").check();
}

// ----------------------------------------------- remembered, and refusals

const writes = await page.evaluate(() =>
  window.__cvCalls.filter((c) => c.cmd === "set_setting" && c.args.key === "backupGroups"));
check("the groups are saved as a setting, in their new order",
  /Switches.*Edge/.test(String(writes.at(-1)?.args?.value)), String(writes.at(-1)?.args?.value));
check("and carry no credential", !JSON.stringify(writes).includes("e2e-not-a-password"));

await openBackups();
check("after a restart the groups come back in order",
  (await groupRows.count()) === 2 && (await groupField(0, "Name").inputValue()) === "Switches");

await page.evaluate(() => { window.__cvRefuse = true; });
await login();
await backUp().click();
await settle(page);
const problem = await page.locator(".cv-discover-status .cv-discover-problem").innerText().catch(() => "");
s = await steps();
check("a group the backend refuses stops the collection and says why",
  problem.includes("Choose at least one device") && s.every((x) => x.startsWith("Not run")), `${problem} ${JSON.stringify(s)}`);
check("and nothing is left locked", !(await backUp().isDisabled()));

// ------------------------------------- the devices that failed, again

// Devices are read side by side, so their results come in any order; the
// ones that failed are backed up again in one press, with the login and the
// choices on the form, and no other device is.
await page.evaluate(() => { window.__cvRefuse = false; });
while ((await groupRows.count()) > 0) {
  await groupRows.first().locator("button", { hasText: "Remove group" }).click();
  await settle(page);
}
const retryButton = page.locator('[data-action="backup-retry-failed"]');
await backUp().click();
await settle(page);
calls = await starts();
check("with no groups, every device runs in one go",
  JSON.stringify(namesIn(calls.at(-1)).sort()) === '["LAB-FW-C","LAB-RTR-B","LAB-SW-A"]', JSON.stringify(namesIn(calls.at(-1))));
await emit({ kind: "started", value: { devices: 3 } });
await emit({ kind: "failed", value: { name: "LAB-SW-A", address: "192.0.2.10", reason: "authentication failed" } });
await emit({ kind: "saved", value: { name: "LAB-RTR-B", address: "192.0.2.20", path: "/r", bytes: 10, kind: "running", unchanged: false } });
await emit({ kind: "failed", value: { name: "LAB-FW-C", address: "192.0.2.30", reason: "the connection timed out" } });
check("nothing is offered again while the run is under way", (await retryButton.count()) === 0);
const summary = async () => ((await page.locator('.cv-backup-results [data-field="backup-summary"]').innerText().catch(() => "absent")) ?? "").trim();
check("while it runs, one line counts what is saved and what has failed so far", (await summary()) === "1 saved, 2 failed so far", await summary());
await finishedOnly(1, 2);
// The results are read where the run is started, not under every list of
// the tab: one line for how it went, what failed first, what was saved after.
{
  check("when it ends, the line says how the run went", (await summary()) === "1 saved, 2 failed", await summary());
  const order = await page.evaluate(() => {
    const before = (a, b) => Boolean(a && b && (a.compareDocumentPosition(b) & Node.DOCUMENT_POSITION_FOLLOWING));
    const results = document.querySelector(".cv-backup-results");
    const failed = [...(results?.querySelectorAll("p.cv-discover-problem") ?? [])];
    return {
      underStatus: before(document.querySelector(".cv-discover-status"), results),
      aboveLists: before(results, document.querySelector(".cv-backup-columns")),
      failedFirst: failed.length === 2 && before(failed.at(-1), results.querySelector('[data-region="backup-saved"]')),
      savedListed: results?.querySelector('[data-region="backup-saved"]')?.open === true,
    };
  });
  check("the results are under the status line and above the lists of the tab", order.underStatus && order.aboveLists, JSON.stringify(order));
  check("what failed is first, and the one line saved is listed after it", order.failedFirst && order.savedListed, JSON.stringify(order));
}
check("when it ends, the two that failed are offered again",
  (await retryButton.count()) === 1 && (await retryButton.innerText()).trim() === "Back up the 2 that failed",
  await retryButton.innerText().catch(() => "absent"));
{
  const shown = await page.locator(".cv-backup-results p.cv-discover-problem").allInnerTexts();
  check("the failures are listed by name, not in the order they came",
    shown.length === 2 && shown[0].startsWith("LAB-FW-C") && shown[1].startsWith("LAB-SW-A"), JSON.stringify(shown));
}
const before = (await starts()).length;
await retryButton.click();
await settle(page);
calls = await starts();
check("one press backs up the two that failed and no other",
  calls.length === before + 1 && JSON.stringify(namesIn(calls.at(-1)).sort()) === '["LAB-FW-C","LAB-SW-A"]',
  JSON.stringify(calls.slice(before).map(namesIn)));
check("with the login on the form", calls.at(-1)?.args?.credentials?.username === "e2e-user",
  JSON.stringify(calls.at(-1)?.args?.credentials?.username));
{
  const ticked = async (name) =>
    page.locator(".cv-discover-table tbody tr", { hasText: name }).first().locator('input[type="checkbox"]').isChecked();
  check("and the list has them ticked, the one that was saved not",
    (await ticked("LAB-SW-A")) && (await ticked("LAB-FW-C")) && !(await ticked("LAB-RTR-B")));
}
check("the run under way offers nothing again", (await retryButton.count()) === 0);
await emit({ kind: "started", value: { devices: 2 } });
await emit({ kind: "saved", value: { name: "LAB-SW-A", address: "192.0.2.10", path: "/a", bytes: 10, kind: "running", unchanged: false } });
await emit({ kind: "saved", value: { name: "LAB-FW-C", address: "192.0.2.30", path: "/c", bytes: 10, kind: "running", unchanged: false } });
await finishedOnly(2, 0);
{
  const shown = await page.locator(".cv-backup-results p", { hasText: "Saved" }).allInnerTexts();
  check("a run with no failure offers nothing to back up again, and lists what it saved by name",
    (await retryButton.count()) === 0 && shown.length === 2 && shown[0].includes("LAB-FW-C") && shown[1].includes("LAB-SW-A"),
    JSON.stringify(shown));
}

// ------------------------------------- the list filtered, what is shown chosen

// A long list is narrowed by typing, and what the filter shows is chosen in
// one press: by name, address, role, tag or site.
{
  const filter = page.locator('[data-field="backup-target-filter"]');
  const selectShown = page.locator('[data-action="backup-select-shown"]');
  const rows = () => page.locator(".cv-discover-table tbody tr td:nth-child(2)").allInnerTexts();
  const ticked = async (name) =>
    page.locator(".cv-discover-table tbody tr", { hasText: name }).first().locator('input[type="checkbox"]').isChecked();
  check("the devices to back up have a filter box", (await filter.count()) === 1);
  await filter.fill("router");
  await settle(page);
  check("typing a role shows only the devices with it", JSON.stringify(await rows()) === '["LAB-RTR-B"]', JSON.stringify(await rows()));
  await page.locator("button", { hasText: "Select none" }).click();
  await selectShown.click();
  await settle(page);
  await filter.fill("");
  await settle(page);
  check("Select what is shown ticks the device shown and no other",
    (await ticked("LAB-RTR-B")) && !(await ticked("LAB-SW-A")) && !(await ticked("LAB-FW-C")));
  check("and the button counts it", (await backUp().innerText()).trim() === "Back up 1", await backUp().innerText());
  await filter.fill("BENCH 192.0.2");
  await settle(page);
  check("every word typed must match: a tag and part of an address", JSON.stringify(await rows()) === '["LAB-SW-A"]', JSON.stringify(await rows()));
  await selectShown.click();
  await filter.fill("");
  await settle(page);
  check("a second Select what is shown chooses what that filter shows",
    (await ticked("LAB-SW-A")) && !(await ticked("LAB-RTR-B")) && !(await ticked("LAB-FW-C")));
  await filter.fill("no-such-device");
  await settle(page);
  check("a filter that matches nothing says so and offers nothing to select",
    (await rows()).length === 0 && (await selectShown.isDisabled()));
  await filter.fill("");
  await settle(page);
}

// ------------------------------------- several devices on the diagram, backed up

// Two devices selected on the diagram are sent to the Backups tab in one
// press, from their menu and from the inspector, ticked and nothing else.
{
  const node = (label) => page.locator(".react-flow__node", { hasText: label }).first();
  const pickTwo = async () => {
    await page.evaluate(() => window.__cvStore.getState().selectNone());
    await settle(page);
    await node("LAB-SW-A").click();
    await page.keyboard.down("Control");
    await node("LAB-FW-C").click();
    await page.keyboard.up("Control");
    await settle(page);
  };
  const ticked = async (name) =>
    page.locator(".cv-discover-table tbody tr", { hasText: name }).first().locator('input[type="checkbox"]').isChecked();
  const onlyTheTwo = async () =>
    (await ticked("LAB-SW-A")) && (await ticked("LAB-FW-C")) && !(await ticked("LAB-RTR-B"));

  await page.locator("button", { hasText: "Select none" }).click();
  await pickTwo();
  await node("LAB-FW-C").click({ button: "right" });
  await settle(page);
  const item = page.locator(".cv-menu button", { hasText: /^Back up these 2$/ });
  check("the menu of two selected devices offers Back up these 2", (await item.count()) === 1,
    JSON.stringify(await page.locator(".cv-menu button").allInnerTexts()));
  await item.click().catch(() => {});
  await settle(page);
  check("which ticks the two in the Backups tab and no other", await onlyTheTwo());
  check("and the button counts them", (await backUp().innerText()).trim() === "Back up 2", await backUp().innerText());

  await page.locator("button", { hasText: "Select none" }).click();
  await pickTwo();
  const action = page.locator('.cv-inspector [data-action="backup-selection"]');
  check("the inspector of two selected devices offers the same",
    (await action.count()) === 1 && (await action.innerText()).trim() === "Back up these 2",
    await action.innerText().catch(() => "absent"));
  await action.click().catch(() => {});
  await settle(page);
  check("and it ticks the same two", await onlyTheTwo());

  // Two selected, one of them without an address: the button and the menu
  // say they back up the one that has one, not "this device".
  const addressOf = await page.evaluate(() => window.__cvStore.getState().doc.pages.flatMap((p) => p.nodes).find((n) => n.data?.label === "LAB-FW-C")?.data.addresses);
  await page.evaluate(() => {
    const s = window.__cvStore.getState();
    const fw = s.doc.pages.flatMap((p) => p.nodes).find((n) => n.data?.label === "LAB-FW-C");
    s.updateNodeData(fw.id, { addresses: [] });
  });
  await settle(page);
  await page.locator("button", { hasText: "Select none" }).click();
  await pickTwo();
  check("the inspector of two selected devices, one without an address, offers to back up the one that has one",
    (await action.innerText().catch(() => "absent")).trim() === "Back up the one with an address",
    await action.innerText().catch(() => "absent"));
  await node("LAB-FW-C").click({ button: "right" });
  await settle(page);
  check("and so does their menu",
    (await page.locator(".cv-menu button", { hasText: /^Back up the one with an address$/ }).count()) === 1,
    JSON.stringify(await page.locator(".cv-menu button").allInnerTexts()));
  await page.keyboard.press("Escape");
  await page.evaluate((addresses) => {
    const s = window.__cvStore.getState();
    const fw = s.doc.pages.flatMap((p) => p.nodes).find((n) => n.data?.label === "LAB-FW-C");
    s.updateNodeData(fw.id, { addresses });
  }, addressOf);
  await settle(page);
  // The two ticked again in the Backups tab, as the checks below expect.
  await page.locator("button", { hasText: "Select none" }).click();
  await pickTwo();
  await action.click().catch(() => {});
  await settle(page);
  check("(with its address back, both are ticked again)", await onlyTheTwo());
}

// ------------------------------------- the form kept, and what is missing said

// What is ticked and chosen stays while another tab is looked at; what was
// typed as a login does not. A button that cannot be pressed says why.
{
  const field = (label) =>
    page.locator(".cv-discover-form .cv-field", { has: page.locator(`span:text-is("${label}")`) }).locator("input").first();
  const tick = (label) => page.locator(".cv-backup-take .cv-check", { hasText: label }).locator("input");
  const how = page.locator('[data-field="backup-transport"]');
  const ticked = async (name) =>
    page.locator(".cv-discover-table tbody tr", { hasText: name }).first().locator('input[type="checkbox"]').isChecked();
  const line = page.locator('[data-hint="backup-missing"]');
  const missing = () => line.locator("[data-missing]").evaluateAll((els) => els.map((e) => e.dataset.missing));

  await field("Username").fill("e2e-user");
  await field("Password").fill("e2e-not-a-password");
  await field("Port").fill("2222");
  await tick("Startup config").check();
  await tick("Duo").check();
  await how.selectOption("sshThenTelnet");
  await settle(page);
  check("with devices ticked, a login typed and something to take, nothing is said to be missing",
    (await line.count()) === 0 && !(await backUp().isDisabled()) && (await backUp().innerText()).trim() === "Back up 2", await backUp().innerText());
  // The port can be emptied while another is typed, and a field with no
  // port in it holds the backup back and says so.
  await field("Port").fill("");
  await settle(page);
  check("the backup's port field can be emptied, and then a port is said to be missing",
    (await field("Port").inputValue()) === "" && JSON.stringify(await missing()) === '["port"]' && (await backUp().isDisabled()),
    `${await field("Port").inputValue()} ${JSON.stringify(await missing())}`);
  await field("Port").pressSequentially("2222");
  await settle(page);
  check("and a port typed into it is that port, with nothing missing", (await field("Port").inputValue()) === "2222" && (await line.count()) === 0);
  // The SNMP copy is a write to the device: it is ticked for the run in front
  // of the person, and is off again once the tab has been left.
  await page.locator('[data-field="snmp-copy"]').check();

  await page.locator('button[role="tab"][data-tab="ssh"]').click();
  await settle(page);
  check("(the Backups tab is left)", (await page.locator(".cv-collection-groups").count()) === 0);
  await page.locator('button[role="tab"][data-tab="backup"]').click();
  await settle(page);
  check("after a look at another tab the same devices are ticked",
    (await ticked("LAB-SW-A")) && (await ticked("LAB-FW-C")) && !(await ticked("LAB-RTR-B")) && (await backUp().innerText()).trim() === "Back up 2",
    await backUp().innerText());
  check("and the choices are as they were left",
    (await field("Port").inputValue()) === "2222" && (await tick("Startup config").isChecked()) && (await tick("Running config").isChecked())
      && (await tick("Duo").isChecked()) && (await how.inputValue()) === "sshThenTelnet",
    `${await field("Port").inputValue()} ${await how.inputValue()}`);
  check("but the SNMP copy, a write to the device, is not kept: it is off again", !(await page.locator('[data-field="snmp-copy"]').isChecked()));
  check("what was typed as a login is not kept",
    (await field("Username").inputValue()) === "" && (await page.locator('.cv-discover-form input[type="password"]').evaluateAll((els) => els.every((e) => e.value === ""))));
  check("so the button cannot be pressed, and the line beside it says a login is what is missing",
    (await backUp().isDisabled()) && JSON.stringify(await missing()) === '["login"]', JSON.stringify(await missing()));

  await page.locator("button", { hasText: "Select none" }).click();
  await tick("Running config").uncheck();
  await tick("Startup config").uncheck();
  await tick("Interface, ARP, MAC and routing tables").uncheck();
  await settle(page);
  check("each thing missing is named, in the order of the form", JSON.stringify(await missing()) === '["devices","login","take"]', JSON.stringify(await missing()));
  const said = ((await line.innerText().catch(() => "")) ?? "").replace(/\s+/g, " ");
  check("in words a person can act on",
    /^Before a backup can start: Tick the devices to back up\. Choose a saved login, or type a username and a password\. Tick what to take: /.test(said), said);
  check("on the run bar, with the button it is about", await page.evaluate(() => {
    const run = document.querySelector('[data-region="backup-run"]');
    return Boolean(run?.querySelector('[data-hint="backup-missing"]') && run.querySelector(".cv-btn-start"));
  }));

  // A backup over SNMP is asked for with its own login and needs the server
  // the device sends its file to; the SSH login is then not what is missing.
  await tick("Running config").check();
  await tick("Interface, ARP, MAC and routing tables").check();
  await page.locator('[data-field="snmp-copy"]').check();
  await settle(page);
  check("over SNMP, its login and its server are what is missing", JSON.stringify(await missing()) === '["devices","snmpLogin","snmpServer"]', JSON.stringify(await missing()));
  await page.locator('[data-field="snmp-copy"]').uncheck();
  await tick("Startup config").check();
  await tick("Duo").uncheck();
  await how.selectOption("ssh");
  await login();
  await settle(page);
  check("with everything there the line goes and the button can be pressed",
    (await line.count()) === 0 && !(await backUp().isDisabled()) && (await backUp().innerText()).trim() === "Back up 3", await backUp().innerText());
}

// ------------------------------------- a run of many devices, read at a glance

// Most lines of a large run say a file was saved. They are folded under
// their count; what failed, and a file that may be incomplete, stay in sight.
{
  const results = page.locator(".cv-backup-results");
  const fold = results.locator('[data-region="backup-saved"]');
  const summary = async () => ((await results.locator('[data-field="backup-summary"]').innerText().catch(() => "absent")) ?? "").trim();
  await backUp().click();
  await settle(page);
  await emit({ kind: "started", value: { devices: 12 } });
  for (let n = 10; n >= 1; n--) {
    const id = String(n).padStart(2, "0");
    await page.evaluate((pl) => window.__cvEmit(pl), { kind: "saved", value: { name: `LAB-ACC-${id}`, address: `192.0.2.1${id}`, path: `/many/${id}`, bytes: 100 + n, kind: "running", unchanged: false } });
  }
  await emit({ kind: "saved", value: { name: "LAB-RTR-B", address: "192.0.2.20", path: "/many/rtr", bytes: 12, kind: "running", unchanged: false, endsEarly: true } });
  await emit({ kind: "failed", value: { name: "LAB-FW-C", address: "192.0.2.30", reason: "the connection timed out" } });
  await finishedOnly(11, 1);
  check("a run of many devices says how it went in one line", (await summary()) === "11 saved, 1 failed", await summary());
  check("the files saved whole are folded under their count",
    (await fold.evaluate((el) => el.open)) === false && ((await fold.locator("summary").innerText()) ?? "").trim() === "10 files saved" && (await fold.locator("p").count()) === 0,
    await fold.locator("summary").innerText().catch(() => "absent"));
  const inSight = await results.locator(":scope > p").allInnerTexts();
  check("what failed stays in sight, first, and so does the file that may be incomplete",
    inSight.length === 2 && inSight[0].startsWith("LAB-FW-C") && /the connection timed out/.test(inSight[0]) && inSight[1].includes("LAB-RTR-B") && /may be incomplete/.test(inSight[1]),
    JSON.stringify(inSight));
  check("with the button that backs up again what failed beside the line", (await results.locator('.cv-backup-summary [data-action="backup-retry-failed"]').count()) === 1);
  await fold.locator("summary").click();
  await settle(page);
  const listed = await fold.locator("p").allInnerTexts();
  check("pressed, the fold lists them, by name",
    (await fold.evaluate((el) => el.open)) === true && listed.length === 10 && listed[0].includes("LAB-ACC-01") && listed[9].includes("LAB-ACC-10"), JSON.stringify(listed.map((l) => l.slice(0, 20))));
  await fold.locator("summary").click();
  await settle(page);
  check("and pressed again folds them away", (await fold.evaluate((el) => el.open)) === false && (await fold.locator("p").count()) === 0);
}

await browser.close();
console.log(failures === 0 ? "\nall checks passed" : `\n${failures} check(s) failed`);
process.exit(failures === 0 ? 0 : 1);
