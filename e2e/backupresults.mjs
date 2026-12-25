// What a backup run leaves on the real Backups tab, and what the form keeps
// for the project: the run's result said once, each saved file named, the
// show commands not accepted counted; the open device's captures, Before
// and after and Checks moved to what the run added; the project's kept
// login offered, unticked, and the ticks kept after the project is opened again.
//
// The Tauri bridge is stubbed, and backup events are sent into the page as
// Tauri delivers them, adjacently tagged, through the registered listener.
// Every name, address, command and line here is invented for the test; the
// login is obviously fake.
//
//     npm run dev            # in another terminal
//     node e2e/backupresults.mjs
import { chromium, settle } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const device = (id, label, address, x) => ({
  id,
  type: "device",
  position: { x, y: 100 },
  data: {
    label, deviceType: "generic", tags: [],
    addresses: [{ id: `${id}-a`, label: "Mgmt", address, isPrimary: true }],
    locked: false, maintenance: false, showDetails: true,
  },
});

const project = {
  meta: { id: "res", name: "Results", customer: "", site: "", ticket: "", engineer: "",
    description: "", createdAt: NOW, updatedAt: NOW, archived: false },
  documentVersion: 1,
  document: {
    nodes: [device("a", "LAB-SW-A", "192.0.2.10", 100), device("b", "LAB-SW-B", "192.0.2.11", 400)],
    edges: [], probes: [], canvas: {},
    // The project's kept login, by its id in the vault.
    credentialDefaults: { ssh: "cred-1" },
  },
};

const R1 = "20260828-090000";
const R2 = "20260828-110000";
const file = (stamp, kind, name, address) => `${stamp}-${kind}-${name}-${address}-2026-08-28.txt`;
const row = (stamp, kind, previous = null) => ({
  file: file(stamp, kind, "LAB-SW-A", "192.0.2.10"), stamp, kind, bytes: 900,
  previous: previous ? file(previous, kind, "LAB-SW-A", "192.0.2.10") : null,
  changed: previous ? true : null, newest: null, notAgain: null, address: "192.0.2.10",
});

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1700, height: 1200 } });

await page.addInitScript(({ p, R1, R2, rows }) => {
  if (!localStorage.getItem("corelens.projects.v1")) {
    localStorage.setItem("corelens.projects.v1", JSON.stringify({ [p.meta.id]: p }));
  }
  const listeners = {}, callbacks = {};
  let next = 1;
  const SKEY = "cv.e2e.results.settings";
  window.__cvSettings = { backupFolder: "/tmp/corelens-e2e-not-a-real-folder",
    ...JSON.parse(localStorage.getItem(SKEY) ?? "{}") };
  window.__cvCalls = [];
  // What is on disk: one run, then a second when the backup below ends.
  window.__cvSecond = false;
  window.__cvEmit = (payload) => {
    for (const l of listeners["corelens://backup"] ?? []) callbacks[l.handler]?.({ event: "corelens://backup", id: 0, payload });
  };
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback(cb) { const id = next++; callbacks[id] = cb; return id; },
    invoke(cmd, args) {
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
      if (cmd === "vault_status") return Promise.resolve({ exists: true, unlocked: true, credentials: 1, minimumPassphrase: 12 });
      if (cmd === "list_credentials") return Promise.resolve([
        { id: "cred-1", label: "Results — e2e-user", kind: "ssh", username: "e2e-user", detail: "", hasSecondSecret: false },
      ]);
      if (cmd === "save_credential") return Promise.resolve("cred-1");
      if (cmd === "start_backup") {
        window.__cvCalls.push({ cmd, args });
        return Promise.resolve();
      }
      const second = window.__cvSecond;
      if (cmd === "list_backup_runs") return Promise.resolve(second
        ? [{ stamp: R2, devices: 2, kinds: ["running", "show-commands"], previous: R1 }, { stamp: R1, devices: 2, kinds: ["running", "show-commands"], previous: null }]
        : [{ stamp: R1, devices: 2, kinds: ["running", "show-commands"], previous: null }]);
      if (cmd === "list_backup_devices") return Promise.resolve([
        { name: "LAB-SW-A", captures: second ? 4 : 2, latest: null, changedAtLatest: second ? true : null },
      ]);
      if (cmd === "device_capture_history") return Promise.resolve(second ? rows.after : rows.before);
      return Promise.resolve([]);
    },
  };
}, {
  p: project, R1, R2,
  rows: {
    before: [row(R1, "show-commands"), row(R1, "running-config")],
    after: [row(R2, "show-commands", R1), row(R2, "running-config", R1), row(R1, "show-commands"), row(R1, "running-config")],
  },
});

page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));

const openBackups = async () => {
  await page.goto(URL, { waitUntil: "networkidle" });
  await settle(page);
  await page.locator(".cv-project-open").first().click();
  await settle(page);
  await page.locator("button", { hasText: "Backups" }).first().click();
  await settle(page);
};
const emit = async (payload) => { await page.evaluate((pl) => window.__cvEmit(pl), payload); await settle(page); };
const tick = (label) => page.locator(".cv-backup-take .cv-check", { hasText: label }).locator("input");
const useKept = () => page.locator(".cv-cred-project input");
const chosen = () => page.locator(".cv-field", { has: page.locator('span:text-is("Credentials")') }).locator("select").first();

await openBackups();

// ------------------------------------------------ the project's kept login
// Offered, never chosen for the person: a backup logs in to every device
// ticked, and that starts with a login they chose for it.
check("the project's kept login is offered", (await useKept().count()) === 1);
check("and its tick is off", !(await useKept().isChecked().catch(() => true)));
check("no saved login is chosen", (await chosen().inputValue().catch(() => "?")) === "");
check("so the fields to type one are in sight", await page.locator(".cv-discover-form .cv-field", { has: page.locator('span:text-is("Password")') }).isVisible().catch(() => false));
check("and the form says a login is still missing", (await page.locator('[data-hint="backup-missing"]').innerText().catch(() => "")).includes("saved login"));

// The run bar is at the panel's foot wherever the panel is, with what a
// backup waits for on it, and beside what scrolls: as a sticky part of the
// form it could keep the picture of a line that had since changed.
{
  await page.setViewportSize({ width: 1280, height: 800 });
  const bar = () => page.evaluate(() => {
    const el = [...document.querySelectorAll(".cv-panel .cv-btn-start")].find((b) => /^Back up/.test(b.textContent.trim()));
    const run = el?.closest(".cv-discover-run");
    const seen = (e) => {
      const r = e?.getBoundingClientRect();
      if (!r || !r.width) return false;
      const top = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
      return r.top >= 0 && r.bottom <= innerHeight && !!top && (e === top || e.contains(top));
    };
    let sticky = false;
    let scroller = null;
    for (let e = run; e && !e.matches(".cv-panel"); e = e.parentElement) {
      if (getComputedStyle(e).position === "sticky") sticky = true;
      if (["auto", "scroll"].includes(getComputedStyle(e).overflowY) && e.scrollHeight > e.clientHeight + 1) scroller ??= e.className;
    }
    return { button: seen(el), wants: seen(document.querySelector('[data-hint="backup-missing"]')), sticky, scroller };
  });
  const good = (b) => b.button && b.wants && !b.sticky && b.scroller === null;
  const place = (f, a) => page.evaluate(`(${f})(window.__cvStore.getState(), ${JSON.stringify(a ?? null)})`).then(() => settle(page));
  const below = await bar();
  check("docked below, Back up and what it waits for are in sight, outside what scrolls", good(below), JSON.stringify(below));
  await place("(s) => s.setDockMax(true)");
  const max = await bar();
  check("and maximised", good(max), JSON.stringify(max));
  await place("(s) => { s.setDockMax(false); s.setDockPlacement('backup', 'right'); s.requestPanelTab('backup'); }");
  const right = await bar();
  check("and down the right", good(right), JSON.stringify(right));
  await page.screenshot({ path: `${process.env.SHOTS ?? "/tmp"}/backups-right.png` }).catch(() => undefined);
  await place("(s) => { s.setDockPlacement('backup', 'bottom'); s.requestPanelTab('backup'); }");
  await page.setViewportSize({ width: 1700, height: 1200 });
  await settle(page);
}

// A login typed and saved says what the next opening of the project does
// with it, which is to offer it.
{
  const typed = (label) => page.locator(".cv-discover-form .cv-field", { has: page.locator(`span:text-is("${label}")`) }).locator("input").first();
  await typed("Username").fill("e2e-user");
  await typed("Password").fill("not-a-real-password");
  await page.locator(".cv-keep-cred button", { hasText: /^Save$/ }).click();
  await settle(page);
  const said = await page.locator(".cv-keep-cred .cv-help").innerText().catch(() => "");
  check("a login saved says it is offered next time, unticked", /offered here first, unticked/.test(said), said);
  check("and never that the project reaches for it", !/reach for it/i.test(said), said);
  check("saved, it is the login chosen now", (await chosen().inputValue().catch(() => "")) === "cred-1");
}

// Chosen by the person, it stays chosen while the project is open.
await page.locator("button", { hasText: "Diagram" }).first().click();
await settle(page);
await page.locator("button", { hasText: "Backups" }).first().click();
await settle(page);
check("a login chosen by the person stays chosen while the project is open", await useKept().isChecked());
await useKept().uncheck();
await settle(page);
await page.locator("button", { hasText: "Diagram" }).first().click();
await settle(page);
await page.locator("button", { hasText: "Backups" }).first().click();
await settle(page);
check("and one unticked stays unticked", !(await useKept().isChecked()));

// --------------------------------------- what to take, kept with the project
await tick("Startup config").check();
await tick("Show commands").check();
await settle(page);
await page.locator(".cv-show-commands textarea").first().fill("show version\nshow frobnicate");
await settle(page);
await openBackups();
check("after the project is opened again, Startup config is still ticked", await tick("Startup config").isChecked());
check("and Show commands", await tick("Show commands").isChecked());
check("and Running config", await tick("Running config").isChecked());
check("and the login is offered again, unticked", (await useKept().count()) === 1 && !(await useKept().isChecked().catch(() => true)) && (await chosen().inputValue()) === "");
check("the command list is kept, as it was",
  (await page.locator(".cv-show-commands textarea").first().inputValue({ timeout: 3000 }).catch(() => "")) === "show version\nshow frobnicate");

// ------------------------------------------- the port, typed as a person does
{
  const port = page.locator(".cv-field", { has: page.locator('span:text-is("Port")') }).locator("input").first();
  await port.click();
  await port.press("Control+a");
  await port.press("Backspace");
  check("the port can be emptied to type another, not put back to 22 at once", (await port.inputValue()) === "", await port.inputValue());
  await port.pressSequentially("2262");
  check("and shows what is typed", (await port.inputValue()) === "2262", await port.inputValue());
  await port.press("Control+a");
  await port.press("Backspace");
  await port.press("Tab");
  check("a port left empty takes back the one it had", (await port.inputValue()) === "2262", await port.inputValue());
}

// Telnet is dialled on 23 while the field said 22, and nothing said so.
{
  const port = page.locator(".cv-field", { has: page.locator('span:text-is("Port")') }).locator("input").first();
  const over = page.locator('[data-field="backup-transport"]');
  const hint = () => page.locator('[data-hint="backup-telnet"]').innerText().catch(() => "");
  await over.selectOption("telnet");
  await settle(page);
  check("a port typed for the devices stays when telnet is chosen, and is the one named", (await port.inputValue()) === "2262" && (await hint()).includes("Telnet is tried on port 2262."), await hint());
  await over.selectOption("ssh");
  await port.fill("22");
  await over.selectOption("telnet");
  await settle(page);
  check("telnet chosen, the port is telnet's own", (await port.inputValue()) === "23" && (await hint()).includes("Telnet is tried on port 23."), `${await port.inputValue()} ${await hint()}`);
  await over.selectOption("sshThenTelnet");
  await settle(page);
  check("with SSH first the field is SSH's port, and telnet's is said", (await port.inputValue()) === "22" && (await hint()).includes("Telnet is tried on port 23."), `${await port.inputValue()} ${await hint()}`);
  await over.selectOption("ssh");
  await port.fill("2262");
  await settle(page);
}

// ---------------------------------------- a run, and what it leaves behind
await page.locator(".cv-backup-list button", { hasText: "LAB-SW-A" }).click();
await settle(page);
const rowsShown = () => page.locator(".cv-backup-captures li").count();
check("the open device lists its captures", (await rowsShown()) === 2);
const ba = page.locator(".cv-before-after");
const checksRun = page.locator(".cv-backup-checks .cv-field", { has: page.locator('span:text-is("Run")') }).locator("select");
check("with one run, Checks is on it", (await checksRun.inputValue().catch(() => "")) === R1);

// The person's own tick: the run uses the login they chose for it.
await useKept().check();
await page.locator(".cv-backup-columns button", { hasText: "Select all" }).click();
await settle(page);
await page.locator(".cv-panel button", { hasText: /^Back up/ }).first().click();
await settle(page);
const started = await page.evaluate(() => window.__cvCalls.filter((c) => c.cmd === "start_backup").at(-1)?.args?.input);
check("the backup takes what the kept ticks say", JSON.stringify(started?.kinds) === '["running","startup"]' &&
  JSON.stringify(started?.showCommands) === '["show version","show frobnicate"]' && started?.credentialId === "cred-1", JSON.stringify(started));
check("and goes to the port typed", started?.port === 2262, JSON.stringify(started?.port));

await emit({ kind: "started", value: { devices: 2 } });
const path = (name, address, kind) => `/tmp/corelens-e2e-not-a-real-folder/${name}/${file(R2, kind, name, address)}`;
for (const [name, address] of [["LAB-SW-A", "192.0.2.10"], ["LAB-SW-B", "192.0.2.11"]]) {
  // Each refused the login being tried and took another of the project's.
  await emit({ kind: "loginRefused", value: { address, name, refused: { label: null, user: "e2e-trial" }, used: { label: "Results", user: "e2e-user" } } });
  await emit({ kind: "saved", value: { name, address, path: path(name, address, "running-config"), bytes: 1500, kind: "running", unchanged: false, refused: [] } });
  await emit({ kind: "saved", value: { name, address, path: path(name, address, "startup-config"), bytes: 1400, kind: "startup", unchanged: false, refused: [] } });
  await emit({ kind: "saved", value: { name, address, path: path(name, address, "show-commands"), bytes: 900, kind: "show-commands", unchanged: false, refused: ["show frobnicate"] } });
}
await page.evaluate(() => { window.__cvSecond = true; });
await emit({ kind: "finished", value: { saved: 6, failed: 0, cancelled: false } });

// The run's result, said once.
{
  const status = await page.locator(".cv-discover-status").innerText();
  const summary = await page.locator('[data-field="backup-summary"]').innerText().catch(() => "");
  check("the run's count is said once: not on the status line as well", !/\d+ saved, \d+ failed/.test(status), status);
  check("the summary counts what was saved and failed, and the show command not accepted",
    summary === "6 saved, 0 failed, 1 show command not accepted, login refused by 2 devices", summary);
  const login = await page.locator('[data-region="backup-login-refused"]').allInnerTexts();
  check("and a login every device refused is said, with the one used instead", login.length === 1 &&
    login[0] === "The login typed (user e2e-trial) was refused by 2 devices, and the saved login Results (user e2e-user) was used instead: LAB-SW-A, LAB-SW-B.", JSON.stringify(login));
  const refused = await page.locator('[data-region="backup-refused"]').innerText().catch(() => "");
  check("and names the command and how many devices did not accept it", refused.includes("show frobnicate by 2 devices"), refused);
  // Listed by themselves while they are few; opened where they are folded.
  if ((await page.locator('[data-region="backup-saved-line"]').count()) === 0) {
    await page.locator('[data-region="backup-saved"] summary').click().catch(() => undefined);
    await settle(page);
  }
  const lines = await page.locator('[data-region="backup-saved-line"]').allInnerTexts();
  const a = lines.filter((l) => l.includes("LAB-SW-A"));
  check("each file saved is a line of its own, naming its kind and its file",
    a.length === 3 && new Set(a).size === 3 && a.some((l) => l.includes("running config")) && a.some((l) => l.includes("startup config")) &&
      a.some((l) => l.includes("show commands")) && a.every((l) => l.includes(".txt")), JSON.stringify(a));
}

// What the run added is shown where it is looked at.
check("the open device's captures are read again when the run ends", (await rowsShown()) === 4, `${await rowsShown()} row(s)`);
const pick = (label) => ba.locator(".cv-field", { has: page.locator(`span:text-is("${label}")`) }).locator("select");
check("Before and after moves to the new run: After is the newest", (await pick("After").inputValue().catch(() => "")) === R2);
check("and Before the run before it", (await pick("Before").inputValue().catch(() => "")) === R1);
check("and Checks offers the newest run", (await checksRun.inputValue().catch(() => "")) === R2);

await browser.close();
console.log(failures === 0 ? "\nall checks passed" : `\n${failures} check(s) failed`);
process.exit(failures === 0 ? 0 : 1);
