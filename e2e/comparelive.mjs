// A capture compared with its device now, and previous, newest and the run
// before in one press, in the real Backups tab.
//
// The Tauri bridge is stubbed: a browser cannot open SSH, and the asking
// itself is Rust, tested against a fake device. Every call the panel makes
// is recorded. What is checked here is what the panel offers for each
// capture, what it asks the backend for, that the job can be stopped from
// the job strip, what it shows of the answer, and that nothing is kept
// until Keep is pressed.
//
// Every name, address, command and line here is invented for the test; the
// login typed is obviously fake.
//
//     npm run dev            # in another terminal
//     node e2e/comparelive.mjs
import { chromium, settle } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const device = (id, label, address) => ({
  id,
  type: "device",
  position: { x: 100, y: 100 },
  data: {
    label,
    deviceType: "generic",
    tags: [],
    addresses: [{ id: `${id}-a`, label: "Mgmt", address, isPrimary: true }],
    locked: false,
    maintenance: false,
    showDetails: true,
  },
});

const project = {
  meta: { id: "cl", name: "CL", customer: "", site: "", ticket: "", engineer: "",
    description: "", createdAt: NOW, updatedAt: NOW, archived: false },
  documentVersion: 1,
  document: {
    nodes: [device("a", "EXAMPLE-SW", "192.0.2.10"), device("b", "LAB-RTR-B", "192.0.2.20")],
    edges: [], probes: [], canvas: {},
  },
};

const RUNS = [
  { stamp: "20260828-110000", devices: 1, kinds: ["running"], previous: "20260828-090000" },
  { stamp: "20260828-090000", devices: 1, kinds: ["running", "show-commands"], previous: "20260827-090000" },
  { stamp: "20260827-090000", devices: 1, kinds: ["running"], previous: null },
];

const F = {
  run11: "20260828-110000-running-config-EXAMPLE-SW-192.0.2.10-2026-08-28.txt",
  show10: "20260828-100000-show-commands-EXAMPLE-SW-192.0.2.10-2026-08-28.txt",
  run09: "20260828-090000-running-config-EXAMPLE-SW-192.0.2.10-2026-08-28.txt",
  run08: "20260827-090000-running-config-EXAMPLE-SW-192.0.2.10-2026-08-27.txt",
  session: "20260827-080000-session-EXAMPLE-SW-192.0.2.10-2026-08-27.txt",
  // Filed while the file name pattern carried no address.
  plain: "EXAMPLE-SW_20260826-070000_running-config.txt",
  // Lists more commands than a device is asked again at once.
  long: "20260826-060000-show-commands-EXAMPLE-SW-192.0.2.10-2026-08-26.txt",
  notes: "notes.txt",
  kept: "20260829-120000-running-config-EXAMPLE-SW-192.0.2.10-2026-08-29.txt",
  gone: "20260827-090000-running-config-GONE-SW-198.51.100.77-2026-08-27.txt",
};

// As the backend lists a device's history: each row names the capture
// before it of its kind and the newest of its kind, by one rule. A name
// that carries no address is the same device's.
const HISTORY = [
  { file: F.run11, stamp: "20260828-110000", kind: "running-config", bytes: 4096, previous: F.run09, changed: true, newest: null, notAgain: null, address: "192.0.2.10" },
  { file: F.show10, stamp: "20260828-100000", kind: "show-commands", bytes: 900, previous: F.long, changed: true, newest: null, notAgain: null, address: "192.0.2.10" },
  { file: F.run09, stamp: "20260828-090000", kind: "running-config", bytes: 4000, previous: F.run08, changed: false, newest: F.run11, notAgain: null, address: "192.0.2.10" },
  { file: F.run08, stamp: "20260827-090000", kind: "running-config", bytes: 4000, previous: F.plain, changed: false, newest: F.run11, notAgain: null, address: "192.0.2.10" },
  { file: F.session, stamp: "20260827-080000", kind: "session", bytes: 300, previous: null, changed: null, newest: null, notAgain: "session", address: "192.0.2.10" },
  { file: F.plain, stamp: "20260826-070000", kind: "running-config", bytes: 3900, previous: null, changed: null, newest: F.run11, notAgain: null, address: null },
  { file: F.long, stamp: "20260826-060000", kind: "show-commands", bytes: 90000, previous: null, changed: null, newest: F.show10, notAgain: "tooManyCommands", address: "192.0.2.10" },
  { file: F.notes, stamp: null, kind: null, bytes: 20, previous: null, changed: null, newest: null, notAgain: "unnamed", address: null },
];

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1700, height: 1100 } });

await page.addInitScript(({ p, runs, history, F }) => {
  if (!localStorage.getItem("corelens.projects.v1")) {
    localStorage.setItem("corelens.projects.v1", JSON.stringify({ [p.meta.id]: p }));
  }
  // Times on the 24-hour clock of this computer, so what is read below does
  // not depend on the zone of whoever runs this.
  if (!localStorage.getItem("cv.e2e.dtg")) localStorage.setItem("corelens.view.timeFormat", "local-24");
  let next = 1;
  let answers = 0;
  window.__cvCalls = [];
  // How the next comparison goes: "answer", "telnet" (answered over
  // telnet after nothing answered on SSH), "hold" (until the job is
  // stopped) or "refuse".
  window.__cvLive = "answer";
  window.__cvKept = [];
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback() { return next++; },
    invoke(cmd, args) {
      if (cmd === "plugin:event|listen") return Promise.resolve(next++);
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "",
        engineer: "", description: "", created_at: p.meta.createdAt,
        updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "load_project")
        return Promise.resolve({ meta, document_version: p.documentVersion, document: p.document });
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1", backupFolder: "/tmp/corelens-e2e-not-a-real-folder" });
      if (cmd === "vault_status") return Promise.resolve({ exists: false, unlocked: false });
      if (cmd === "list_backup_runs") return Promise.resolve(runs);
      if (cmd === "compare_backup_runs") {
        window.__cvCalls.push({ cmd, args });
        return Promise.resolve([]);
      }
      if (cmd === "list_backup_devices") return Promise.resolve([
        { name: "EXAMPLE-SW", captures: history.length + window.__cvKept.length, latest: F.run11, changedAtLatest: true },
        { name: "GONE-SW", captures: 1, latest: F.gone, changedAtLatest: null },
      ]);
      if (cmd === "device_capture_history") {
        if (args.device === "GONE-SW") return Promise.resolve([
          { file: F.gone, stamp: "20260827-090000", kind: "running-config", bytes: 1000, previous: null, changed: null, notAgain: null, address: "198.51.100.77" },
        ]);
        return Promise.resolve([...window.__cvKept, ...history]);
      }
      if (cmd === "diff_captures") {
        window.__cvCalls.push({ cmd, args });
        return Promise.resolve({ added: 1, removed: 0, approximate: false, hunks: [
          { path: ["interface Vlan20"], oldStart: 5, oldLines: 2, newStart: 5, newLines: 3, skippedBefore: 4, lines: [
            { kind: "same", value: "interface Vlan20", old: 5, new: 5 },
            { kind: "added", value: " description filed later", old: null, new: 6 },
            { kind: "same", value: "!", old: 6, new: 7 },
          ] },
        ] });
      }
      if (cmd === "compare_capture_live") {
        window.__cvCalls.push({ cmd, args });
        if (window.__cvLive === "refuse") {
          return Promise.reject("The device refused the login: 192.0.2.10 rejected the credentials. Nothing was compared.");
        }
        if (window.__cvLive === "hold") {
          // The backend runs it as a job, in the job list until it ends.
          window.__cvStore.getState().setJobs([{ id: 91, kind: "compare-live", state: "running",
            phase: `Asking ${args.input.device}`, done: 0, total: 1, startedMs: Date.now() }]);
          return new Promise((_, reject) => {
            window.__cvStop = () => reject(`The comparison with ${args.input.device} was stopped. The session is closed and nothing was kept.`);
          });
        }
        answers += 1;
        const show = args.input.filename.includes("show-commands");
        return Promise.resolve({
          id: `answer-${answers}`, device: args.input.device, filename: args.input.filename,
          name: "EXAMPLE-SW", address: args.input.address,
          kind: show ? "show-commands" : "running-config",
          commands: show ? ["show version", "show ip arp"] : ["show running-config"],
          stamp: args.stamp, endsEarly: false,
          over: window.__cvLive === "telnet" ? "telnet" : "ssh",
          loginRefused: window.__cvLive === "telnet"
            ? { address: "192.0.2.10", name: "EXAMPLE-SW", refused: { label: null, user: "e2e-trial" }, used: { label: "Core login", user: "e2e-ops" } } : null,
          notes: window.__cvLive === "telnet" ? ["nothing answered on SSH; trying telnet, in clear text"] : [],
          diff: { added: 2, removed: 1, approximate: false, hunks: [
            { path: ["interface Vlan30"], oldStart: 9, oldLines: 3, newStart: 9, newLines: 4, skippedBefore: 8, lines: [
              { kind: "same", value: "interface Vlan30", old: 9, new: 9 },
              { kind: "removed", value: " shutdown", old: 10, new: null },
              { kind: "added", value: " description changed on the device", old: null, new: 10 },
              { kind: "added", value: " ip address 192.0.2.129 255.255.255.128", old: null, new: 11 },
              { kind: "same", value: "!", old: 11, new: 12 },
            ] },
          ] },
        });
      }
      if (cmd === "keep_live_capture") {
        window.__cvCalls.push({ cmd, args });
        if (window.__cvKeepFails) return Promise.reject("The capture was not written: could not create the folder.");
        window.__cvKept = [{ file: F.kept, stamp: "20260829-120000", kind: "running-config", bytes: 4100,
          previous: F.run11, changed: true, notAgain: null, address: "192.0.2.10" }];
        return Promise.resolve({ device: "EXAMPLE-SW", file: F.kept, path: `/tmp/corelens-e2e-not-a-real-folder/EXAMPLE-SW/${F.kept}`,
          bytes: 4100, unchanged: false, endsEarly: false });
      }
      if (cmd === "read_capture") {
        window.__cvCalls.push({ cmd, args });
        return Promise.resolve(`! ${args.filename}\nhostname EXAMPLE-SW\ninterface Vlan20\n description filed later\nend`);
      }
      if (cmd === "discard_live_capture") {
        window.__cvCalls.push({ cmd, args });
        return Promise.resolve(null);
      }
      if (cmd === "job_cancel") {
        window.__cvCalls.push({ cmd, args });
        window.__cvStore.getState().setJobs([]);
        window.__cvStop?.();
        return Promise.resolve(true);
      }
      return Promise.resolve([]);
    },
  };
}, { p: project, runs: RUNS, history: HISTORY, F });

page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));

await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);
await page.locator(".cv-project-open").first().click();
await settle(page);
const openBackups = async () => {
  await page.locator("button", { hasText: "Backups" }).first().click();
  await settle(page);
};
await openBackups();

const calls = (cmd) => page.evaluate((c) => window.__cvCalls.filter((x) => x.cmd === c), cmd);
const forget = () => page.evaluate(() => { window.__cvCalls = []; });
const field = (label) =>
  page.locator(".cv-field", { has: page.locator(`span:text-is("${label}")`) }).locator("input").first();
const openDevice = async (name) => {
  await page.locator(".cv-backup-list button", { hasText: name }).click();
  await settle(page);
};
const captures = page.locator(".cv-backup-captures");
// A capture's row, by the moment and kind its line reads.
const rowOf = (file) => captures.locator("li").nth(HISTORY.findIndex((h) => h.file === file));
const liveButton = (file) => rowOf(file).locator('[data-action="compare-live"]');

/** Where an element's top and bottom are against the panel that scrolls. */
const whereIs = (sel) => page.evaluate((sel) => {
  const el = document.querySelector(sel);
  const room = el?.closest(".cv-panel-body");
  if (!el || !room) return null;
  const a = el.getBoundingClientRect();
  const b = room.getBoundingClientRect();
  return { top: Math.round(a.top - b.top), under: Math.round(b.bottom - a.bottom), taller: a.height > b.height };
}, sel);
const inView = async (sel) => { const w = await whereIs(sel); return w !== null && w.top >= -1 && (w.taller || w.under >= 0); };

await openDevice("EXAMPLE-SW");
check("the device's captures are listed", (await captures.locator("li").count()) === HISTORY.length);

// ------------------------------------------ previous and newest, one press
{
  const previous = (file) => rowOf(file).locator('[data-action="compare-previous"]');
  const newest = (file) => rowOf(file).locator('[data-action="compare-newest"]');
  check("a capture with one before it of its kind offers Compare with the previous",
    (await previous(F.run11).innerText().catch(() => "")) === "Compare with the previous" && (await previous(F.run09).count()) === 1);
  check("the first of its kind does not", (await previous(F.plain).count()) === 0 && (await previous(F.long).count()) === 0 && (await previous(F.session).count()) === 0);
  await forget();
  await previous(F.run09).click();
  await settle(page);
  let asked = (await calls("diff_captures")).at(-1)?.args;
  check("one press compares it with the one before",
    asked?.device === "EXAMPLE-SW" && asked?.before === F.run08 && asked?.after === F.run09, JSON.stringify(asked));
  check("and the lines are shown", (await page.locator(".cv-diff .is-added").first().innerText().catch(() => "")).includes("description filed later"));

  check("an older capture offers Compare with the newest",
    (await newest(F.run08).innerText().catch(() => "")) === "Compare with the newest" && (await newest(F.run09).count()) === 1);
  check("the newest itself, and the only one of a kind, do not",
    (await newest(F.run11).count()) === 0 && (await newest(F.show10).count()) === 0 && (await newest(F.session).count()) === 0);
  // The newest is the one the history names, as the previous is: a capture
  // whose name carries no address has the same newest as the others.
  check("a capture filed under a name with no address offers it too", (await newest(F.plain).count()) === 1);
  await forget();
  await newest(F.plain).click();
  await settle(page);
  asked = (await calls("diff_captures")).at(-1)?.args;
  check("and is compared with the newest the history names for it",
    asked?.before === F.plain && asked?.after === F.run11, JSON.stringify(asked));
  await forget();
  await newest(F.run08).click();
  await settle(page);
  asked = (await calls("diff_captures")).at(-1)?.args;
  check("one press compares it with the newest of its kind",
    asked?.before === F.run08 && asked?.after === F.run11, JSON.stringify(asked));
}

// ------------------------------- which two, a capture read, the room there is
{
  // A comparison of two captures names both. It said "19 lines differ." only.
  await rowOf(F.run09).locator('[data-action="compare-previous"]').click();
  await settle(page);
  const title = await page.locator('[data-region="diff-title"]').innerText().catch(() => "");
  check("a comparison of two captures names the device and both of them",
    title.startsWith("EXAMPLE-SW:") && title.includes("2026-08-27 09:00:00 · running config") && title.includes("against 2026-08-28 09:00:00 · running config"), title);

  // Each capture can be read in the app, as the search's Open reads the newest.
  check("every capture row offers Open", (await captures.locator('[data-action="open-capture"]').count()) === HISTORY.length);
  await forget();
  await rowOf(F.run08).locator('[data-action="open-capture"]').click({ timeout: 3000 }).catch(() => undefined);
  await settle(page);
  const read = (await calls("read_capture")).at(-1)?.args;
  check("Open reads that capture of that device", read?.device === "EXAMPLE-SW" && read?.filename === F.run08, JSON.stringify(read));
  const view = page.locator('[data-region="backup-history"] [data-region="capture-view"]');
  check("and shows it numbered in the app, in place of the comparison",
    (await view.innerText().catch(() => "")).includes("description filed later") && (await view.locator('[data-line="2"]').innerText().catch(() => "")).includes("hostname EXAMPLE-SW") &&
      (await page.locator('[data-region="capture-diff"]').count()) === 0, await view.innerText().catch(() => "nothing shown"));
  await view.locator('[data-action="close-capture"]').click({ timeout: 3000 }).catch(() => undefined);
  await settle(page);
  check("Close puts it away", (await view.count()) === 0);

  // What is asked of a capture is shown at that capture, in view, whichever
  // row of the list it is. At the foot of the list it was a screen away.
  for (const [what, file, action, region] of [["read", F.run11, "open-capture", "capture-view"], ["compared with the previous", F.run11, "compare-previous", "capture-diff"], ["compared with the newest", F.run08, "compare-newest", "capture-diff"]]) {
    await rowOf(file).locator(`[data-action="${action}"]`).click();
    await settle(page);
    check(`a capture ${what} is shown under its own row`, (await rowOf(file).locator(`[data-region="${region}"]`).count()) === 1 && (await page.locator(`[data-region="${region}"]`).count()) === 1);
    check("in view", await inView(`[data-region="${region}"]`), JSON.stringify(await whereIs(`[data-region="${region}"]`)));
  }

  // The rows have the panel's width: in the right half alone their buttons
  // broke over three and four lines.
  const width = await captures.evaluate((el) => el.getBoundingClientRect().width);
  const panel = await page.locator(".cv-backup-columns").evaluate((el) => el.getBoundingClientRect().width);
  check("a device's captures use the whole width under both columns", width > panel * 0.9, `${width} of ${panel}`);
  const tall = await captures.locator(".cv-btn").evaluateAll((els) => els.filter((b) => {
    const lh = parseFloat(getComputedStyle(b).lineHeight) || 16;
    return b.getBoundingClientRect().height > lh * 1.8 + 12;
  }).map((b) => b.textContent));
  check("no row's button breaks its label over lines", tall.length === 0, JSON.stringify(tall));
}

// --------------------------------------------- what cannot be asked again
{
  check("a session log offers no comparison with the device", (await liveButton(F.session).count()) === 0);
  const session = rowOf(F.session).locator('[data-region="live-cannot"]');
  check("and says why beside it", (await session.getAttribute("data-why")) === "session" &&
    (await session.innerText()).includes("no one command to ask the device again"), await session.innerText().catch(() => ""));
  const notes = rowOf(F.notes).locator('[data-region="live-cannot"]');
  check("a file whose name says no kind offers none, and says why",
    (await liveButton(F.notes).count()) === 0 && (await notes.innerText().catch(() => "")).includes("says no kind of capture"));
  const long = rowOf(F.long).locator('[data-region="live-cannot"]');
  check("a capture that lists more commands than a device is asked again at once offers none, and says why",
    (await liveButton(F.long).count()) === 0 && (await long.getAttribute("data-why")) === "tooManyCommands" &&
      (await long.innerText().catch(() => "")).includes("more than 200 commands"), await long.innerText().catch(() => ""));
  check("a configuration and a show-commands capture offer it",
    (await liveButton(F.run09).innerText().catch(() => "")) === "Compare with the device now" && (await liveButton(F.show10).count()) === 1);
}

// ----------------------------------------------------- it needs a login
{
  check("with no login on the form the button cannot be pressed", await liveButton(F.run09).isDisabled());
  check("and says why on the button", ((await liveButton(F.run09).getAttribute("title")) ?? "").includes("choose a saved login"));
  check("and over the list", (await page.locator('[data-region="live-needs"]').innerText().catch(() => "")).includes("choose a saved login"));
  await field("Username").fill("e2e-user");
  await field("Password").fill("e2e-not-a-password");
  await settle(page);
  check("with a login typed it can", !(await liveButton(F.run09).isDisabled()) && (await page.locator('[data-region="live-needs"]').count()) === 0);
  check("and says which address it logs in to",
    ((await liveButton(F.run09).getAttribute("title")) ?? "").includes("Logs in to 192.0.2.10 as a backup does"));
}

// ------------------------------------- a job, stopped from the job strip
{
  await forget();
  await page.evaluate(() => { window.__cvLive = "hold"; });
  await liveButton(F.run09).click();
  await settle(page);
  const sent = (await calls("compare_capture_live")).at(-1)?.args;
  check("the backend is asked for that capture, at the device's address in the list",
    sent?.input?.device === "EXAMPLE-SW" && sent?.input?.filename === F.run09 && sent?.input?.address === "192.0.2.10" && sent?.projectId === "cl",
    JSON.stringify(sent?.input));
  check("the way the form reaches devices: port, transport and paging",
    sent?.input?.port === 22 && sent?.input?.transport === "ssh" && sent?.input?.paging === "auto", JSON.stringify(sent?.input));
  check("with the login the form holds, and a moment of its own",
    sent?.credentials?.username === "e2e-user" && sent?.credentials?.password === "e2e-not-a-password" && /^\d{8}-\d{6}$/.test(sent?.stamp ?? ""),
    JSON.stringify({ ...sent?.credentials, stamp: sent?.stamp }));
  check("nothing undeclared is sent", Object.keys(sent?.input ?? {}).every((k) =>
    ["device", "filename", "address", "site", "credentialId", "port", "transport", "paging", "filePattern"].includes(k)), JSON.stringify(Object.keys(sent?.input ?? {})));

  const job = page.locator('.cv-job[data-kind="compare-live"]').first();
  check("it is in the job strip, by name and phase",
    (await job.locator(".cv-job-line").innerText().catch(() => "")).startsWith("Comparison with a device · Asking EXAMPLE-SW"),
    await job.locator(".cv-job-line").innerText().catch(() => "no job"));
  check("the panel says which device is being asked",
    (await page.locator('[data-region="live-asking"]').innerText().catch(() => "")).includes("Asking 192.0.2.10"));
  check("the capture's own button is Stop meanwhile", (await rowOf(F.run09).locator('[data-action="compare-live-stop"]').count()) === 1);
  check("and no other capture can be compared with the device until it ends",
    (await liveButton(F.run11).isDisabled()) && ((await liveButton(F.run11).getAttribute("title")) ?? "").includes("already running"));

  // The result arrives whichever tab is shown: away and back, it is still asking.
  await page.locator("button", { hasText: "Diagram" }).first().click();
  await settle(page);
  await openBackups();
  check("another tab and back, it is still being asked",
    (await page.locator('[data-region="live-asking"]').count()) === 1 && (await page.locator('.cv-job[data-kind="compare-live"]').count()) > 0);

  await page.locator('.cv-job[data-kind="compare-live"]').first().getByRole("button", { name: "Cancel" }).click();
  await settle(page);
  const cancelled = (await calls("job_cancel")).at(-1)?.args;
  check("Cancel in the job strip stops that job", cancelled?.id === 91, JSON.stringify(cancelled));
  const problem = page.locator('[data-region="live-problem"]');
  check("the panel says it was stopped and that nothing was kept",
    (await problem.innerText().catch(() => "")).includes("was stopped") && (await problem.innerText()).includes("nothing was kept"));
  check("and no result is shown", (await page.locator('[data-region="live-compare"]').count()) === 0);
  check("the job is gone from the strip", (await page.locator('.cv-job[data-kind="compare-live"]').count()) === 0);
  await problem.locator('[data-action="live-close"]').click();
  await settle(page);
  check("Close takes the message away", (await problem.count()) === 0);
}

// What was typed as a login went with the panel when the other tab was
// shown: typed again, as a backup's is.
await openDevice("EXAMPLE-SW");
await field("Username").fill("e2e-user");
await field("Password").fill("e2e-not-a-password");
await settle(page);

// -------------------------------------------- the difference, and Keep
{
  await forget();
  await page.evaluate(() => { window.__cvLive = "answer"; });
  await liveButton(F.run09).click();
  await settle(page);
  const result = page.locator('[data-region="live-compare"]');
  const text = await result.innerText().catch(() => "");
  check("the answer is under the capture that was asked about, its buttons in view",
    (await rowOf(F.run09).locator('[data-region="live-compare"]').count()) === 1 && (await inView('[data-action="live-close"]')) && (await inView('[data-region="live-compare"]')), JSON.stringify([await whereIs('[data-region="live-compare"]'), await whereIs('[data-action="live-close"]')]));
  check("the result is headed by the capture, the device and its address",
    text.includes("against EXAMPLE-SW (192.0.2.10) now") && text.includes("2026-08-28 09:00:00"), text.slice(0, 200));
  check("it says what the device was asked", text.includes("Asked show running-config."), text.slice(0, 300));
  check("and how many lines differ", text.includes("3 lines differ."));
  check("which side is which is said", text.includes("on the device now and not in the capture"));
  const head = await result.locator('[data-region="hunk-head"]').first().innerText().catch(() => "");
  check("the difference is drawn as two captures' is: under its section, numbered",
    head.includes("interface Vlan30") && head.includes("-9,3 +9,4"), head);
  check("with the lines taken out and put in",
    (await result.locator(".is-removed").first().innerText()).includes("shutdown") &&
      (await result.locator(".is-added").first().innerText()).includes("description changed on the device"));
  check("reached over SSH, it says nothing of Telnet and has nothing to note",
    (await result.locator('[data-region="live-telnet"]').count()) === 0 && (await result.locator('[data-region="live-note"]').count()) === 0);
  check("it says the answer is held in memory only",
    (await result.locator('[data-region="live-memory"]').innerText().catch(() => "")).includes("held in memory only"));
  check("nothing is kept by comparing", (await calls("keep_live_capture")).length === 0);

  // Keeping fails once: said, and the answer is still there to keep.
  await page.evaluate(() => { window.__cvKeepFails = true; });
  await result.locator('[data-action="live-keep"]').click();
  await settle(page);
  check("a capture that could not be written is said, and Keep stays",
    (await result.locator('[data-region="live-keep-problem"]').innerText().catch(() => "")).includes("was not written") &&
      (await result.locator('[data-action="live-keep"]').count()) === 1);
  await page.evaluate(() => { window.__cvKeepFails = false; });

  const before = await captures.locator("li").count();
  await result.locator('[data-action="live-keep"]').click();
  await settle(page);
  const keep = (await calls("keep_live_capture")).at(-1)?.args;
  check("Keep this as a backup writes that answer, of this project", keep?.id === "answer-1" && keep?.projectId === "cl", JSON.stringify(keep));
  check("the panel says what it was kept as",
    (await result.locator('[data-region="live-kept"]').innerText().catch(() => "")).includes(`Kept as ${F.kept}, with the backups of EXAMPLE-SW`),
    await result.locator('[data-region="live-kept"]').innerText().catch(() => ""));
  check("Keep is gone: it is kept once", (await result.locator('[data-action="live-keep"]').count()) === 0);
  check("and the capture is in the device's history, newest first",
    (await captures.locator("li").count()) === before + 1 && (await captures.locator("li").first().innerText()).includes("2026-08-29 12:00:00"),
    await captures.locator("li").first().innerText());
  await forget();
  await result.locator('[data-action="live-close"]').click();
  await settle(page);
  check("closing a kept answer lets go of nothing", (await page.locator('[data-region="live-compare"]').count()) === 0 && (await calls("discard_live_capture")).length === 0);
}

// The history has one more row at its head from here on.
const row = (file) => captures.locator("li", { hasText: file === F.show10 ? "10:00:00" : file === F.run11 ? "11:00:00" : "09:00:00" }).first();

// ------------------------------ an answer not kept is let go, not written
{
  await forget();
  await row(F.show10).locator('[data-action="compare-live"]').click();
  await settle(page);
  const result = page.locator('[data-region="live-compare"]');
  const text = await result.innerText().catch(() => "");
  check("a show-commands capture is asked its own commands", text.includes("Asked 2 commands: show version, show ip arp."), text.slice(0, 300));
  check("and says why two readings of show output always differ", text.includes("clocks and counters"));
  await row(F.run11).locator('[data-action="compare-live"]').click();
  await settle(page);
  let let_go = (await calls("discard_live_capture")).map((c) => c.args.id);
  check("a new comparison lets go of the answer before it", let_go.length === 1 && let_go[0] === "answer-2", JSON.stringify(let_go));
  await result.locator('[data-action="live-close"]').click();
  await settle(page);
  let_go = (await calls("discard_live_capture")).map((c) => c.args.id);
  check("and Close lets go of the one shown", let_go.length === 2 && let_go[1] === "answer-3", JSON.stringify(let_go));
  check("neither was written", (await calls("keep_live_capture")).length === 0);
}

// ------------------------------------- reached over telnet: it says so
{
  await page.evaluate(() => { window.__cvLive = "telnet"; });
  await row(F.run11).locator('[data-action="compare-live"]').click();
  await settle(page);
  const result = page.locator('[data-region="live-compare"]');
  const telnet = await result.locator('[data-region="live-telnet"]').innerText().catch(() => "");
  check("an answer that came over Telnet says so, and that the login and the answer crossed in clear text",
    telnet.includes("reached over Telnet") && telnet.includes("clear text"), telnet);
  const login = await result.locator('[data-region="live-login-refused"]').innerText().catch(() => "");
  check("a login the device refused is said, with the one used instead",
    login === "The login typed (user e2e-trial) was refused by 1 device, and the saved login Core login (user e2e-ops) was used instead: EXAMPLE-SW.", login);
  const note = await result.locator('[data-region="live-note"]').innerText().catch(() => "");
  check("with what a backup notes of it: nothing answered on SSH, at that address",
    note === "192.0.2.10: nothing answered on SSH; trying telnet, in clear text", note);
  check("and the difference is drawn all the same", (await result.locator(".is-added").count()) > 0);
  await result.locator('[data-action="live-close"]').click();
  await settle(page);
  await page.evaluate(() => { window.__cvLive = "answer"; });
}

// ----------------------------------------------------------- a refusal
{
  await page.evaluate(() => { window.__cvLive = "refuse"; });
  await row(F.run11).locator('[data-action="compare-live"]').click();
  await settle(page);
  const problem = await page.locator('[data-region="live-problem"]').innerText().catch(() => "");
  check("a refusal is shown in the backend's own words", problem.includes("The device refused the login") && problem.includes("Nothing was compared"), problem);
  check("and nothing is shown as a result", (await page.locator('[data-region="live-compare"]').count()) === 0);
  check("the button can be pressed again", !(await row(F.run11).locator('[data-action="compare-live"]').isDisabled()));
  await page.locator('[data-region="live-problem"] [data-action="live-close"]').click();
  await settle(page);
  await page.evaluate(() => { window.__cvLive = "answer"; });
}

// --------------------------------------------- view only: nothing is asked
{
  await page.evaluate(() => window.__cvStore.getState().setViewOnly(true));
  await settle(page);
  const button = row(F.run11).locator('[data-action="compare-live"]');
  check("while view only the button cannot be pressed, and says why",
    (await button.isDisabled()) && ((await button.getAttribute("title")) ?? "").includes("View only"));
  check("and the line over the list says so too",
    (await page.locator('[data-region="live-needs"]').innerText().catch(() => "")).includes("View only"));
  await page.evaluate(() => window.__cvStore.getState().setViewOnly(false));
  await settle(page);
}

// ---------------------------------- a capture of a device no longer listed
{
  await openDevice("GONE-SW");
  const cannot = captures.locator('[data-region="live-cannot"]');
  check("a capture whose device is not in the list offers no comparison with it",
    (await captures.locator('[data-action="compare-live"]').count()) === 0 && (await cannot.getAttribute("data-why")) === "noDevice");
  check("and says why", (await cannot.innerText().catch(() => "")).includes("No device in the list above has its address or name"));
}

// ------------------------------------------- the run before, in one press
{
  const section = page.locator(".cv-before-after");
  const before = section.locator(".cv-field", { has: page.locator('span:text-is("Before")') }).locator("select");
  const after = section.locator(".cv-field", { has: page.locator('span:text-is("After")') }).locator("select");
  const button = section.locator('[data-action="compare-run-before"]');
  check("the run comparison offers Compare with the run before", (await button.innerText().catch(() => "")) === "Compare with the run before");
  await after.selectOption("20260828-090000");
  await before.selectOption("20260828-110000");
  await settle(page);
  await forget();
  await button.click();
  await settle(page);
  const asked = (await calls("compare_backup_runs")).at(-1)?.args;
  check("one press compares the run chosen as After with the run taken before it, whatever Before said",
    asked?.before === "20260827-090000" && asked?.after === "20260828-090000", JSON.stringify(asked));
  check("and Before now shows that run", (await before.inputValue()) === "20260827-090000");
  await after.selectOption("20260827-090000");
  await settle(page);
  check("the oldest run has none before it: the button cannot be pressed and says so",
    (await button.isDisabled()) && ((await button.getAttribute("title")) ?? "").includes("oldest"));
}

await browser.close();
console.log(failures === 0 ? "\nall checks passed" : `\n${failures} check(s) failed`);
process.exit(failures === 0 ? 0 : 1);
