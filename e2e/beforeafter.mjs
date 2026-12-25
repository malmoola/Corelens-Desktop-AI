// Before and after: two backup runs compared in the real Backups tab.
//
// The Tauri bridge is stubbed — the comparison itself is Rust and is tested in
// `compare.rs` against real files — and every call the panel makes is
// recorded. What is checked here is that the panel asks for the right pair and
// shows what came back, per device and per command.
//
// Every name, address and line here is invented for the test.
//
//     npm run dev            # in another terminal
//     node e2e/beforeafter.mjs
import { chromium, settle } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const project = {
  meta: { id: "ba", name: "BA", customer: "", site: "", ticket: "", engineer: "",
    description: "", createdAt: NOW, updatedAt: NOW, archived: false },
  documentVersion: 1,
  document: { nodes: [], edges: [], probes: [], canvas: {} },
};

const RUNS = [
  { stamp: "20260828-110000", devices: 3, kinds: ["running", "show-commands"], previous: "20260828-090000", shared: 3 },
  { stamp: "20260828-090000", devices: 3, kinds: ["running", "show-commands"], previous: "20260827-090000", shared: 1 },
  { stamp: "20260827-090000", devices: 1, kinds: ["running"], previous: null, shared: 0 },
];

const part = (name, status, extra = {}) => ({
  name, status, added: 0, removed: 0, lines: [], hunks: [], truncated: false, approximate: false, ...extra,
});
// One line of a hunk: its kind, text and number on each side.
const hl = (kind, value, old, nw) => ({ kind, value, old, new: nw });

const COMPARISON = [
  {
    device: "LAB-SW-A", kind: "show-commands",
    before: "20260828-090000-show-commands.txt", after: "20260828-110000-show-commands.txt",
    changed: 2,
    parts: [
      part("show clock", "changed", { added: 1, removed: 1,
        lines: [{ kind: "removed", value: "09:00:01" }, { kind: "added", value: "11:00:01" }],
        hunks: [{ path: [], oldStart: 1, oldLines: 1, newStart: 1, newLines: 1, skippedBefore: 0,
          lines: [hl("removed", "09:00:01", 1, null), hl("added", "11:00:01", null, 1)] }] }),
      part("show cdp neighbors", "same"),
      part("show vlan brief", "onlyAfter"),
    ],
  },
  {
    device: "LAB-SW-A", kind: "running",
    before: "20260828-090000-running-config.txt", after: "20260828-110000-running-config.txt",
    changed: 1,
    parts: [part("running-config", "changed", { added: 1, removed: 0, approximate: true,
      lines: [{ kind: "added", value: " description uplink to LAB-RTR-B" }],
      hunks: [{ path: ["interface GigabitEthernet1/0/3"], oldStart: 11, oldLines: 4, newStart: 11, newLines: 5,
        skippedBefore: 10, lines: [
          hl("same", "interface GigabitEthernet1/0/3", 11, 11),
          hl("same", " switchport mode trunk", 12, 12),
          hl("added", " description uplink to LAB-RTR-B", null, 13),
          hl("same", " no shutdown", 13, 14),
          hl("same", "!", 14, 15),
        ] }, { path: ["router bgp 65000", "address-family ipv4"], oldStart: 40, oldLines: 2, newStart: 41, newLines: 2,
        skippedBefore: 25, lines: [
          hl("same", "  network 198.51.100.0 mask 255.255.255.0", 40, 41),
          hl("same", " exit-address-family", 41, 42),
          hl("removed", "  neighbor 192.0.2.9 password fixture-pw-0001", 42, null),
          hl("added", "  neighbor 192.0.2.9 password fixture-pw-0002 <b>", null, 43),
        ] }] })],
  },
  {
    device: "LAB-RTR-B", kind: "running",
    before: "20260828-090000-running-config.txt", after: "20260828-110000-running-config.txt",
    changed: 0, parts: [part("running-config", "same")],
  },
  {
    device: "LAB-FW-C", kind: "running",
    before: "20260828-090000-running-config.txt", after: null,
    changed: 1, parts: [part("running-config", "onlyBefore")],
  },
];

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1700, height: 1100 } });

await page.addInitScript(({ p, runs, comparison }) => {
  if (!localStorage.getItem("corelens.projects.v1")) {
    localStorage.setItem("corelens.projects.v1", JSON.stringify({ [p.meta.id]: p }));
  }
  // Times on the 24-hour clock of this computer, so what is read below does
  // not depend on the zone of whoever runs this.
  if (!localStorage.getItem("cv.e2e.dtg")) localStorage.setItem("corelens.view.timeFormat", "local-24");
  let next = 1;
  window.__cvCalls = [];
  // Survives a reload, because this script runs again on every navigation.
  window.__cvRuns = localStorage.getItem("cv.e2e.ba.oneRun") ? [runs[0]] : runs;
  // Two later backups: of a device no other run holds, then of the three.
  if (localStorage.getItem("cv.e2e.ba.others")) {
    window.__cvRuns = [
      { stamp: "20260829-120000", devices: 3, kinds: ["running"], previous: "20260828-110000", shared: 3 },
      { stamp: "20260829-110000", devices: 1, kinds: ["running"], previous: null, shared: 0 },
      ...runs,
    ];
  }
  window.__cvCompareFails = false;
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
      if (cmd === "list_backup_runs") return Promise.resolve(window.__cvRuns);
      if (cmd === "compare_backup_runs") {
        window.__cvCalls.push({ cmd, args });
        if (window.__cvCompareFails) return Promise.reject("`../x` is not a backup run");
        // Asked for masked, as Rust answers: every line through the scrub.
        if (args.masked) return Promise.resolve(JSON.parse(JSON.stringify(comparison).replace(/fixture-pw-000\d/g, "<removed>")));
        if (args.after === "20260829-110000") {
          const only = (device, before) => ({ device, kind: "running", before: before ? "b.txt" : null, after: before ? null : "a.txt", changed: 1,
            parts: [{ ...comparison[0].parts[0], name: "running-config", status: before ? "onlyBefore" : "onlyAfter", lines: [], hunks: [] }] });
          return Promise.resolve([only("LAB-SW-A", true), only("LAB-RTR-B", true), only("LAB-CORE-1", false)]);
        }
        return Promise.resolve(comparison);
      }
      if (cmd === "pick_export_target") {
        window.__cvCalls.push({ cmd, args });
        return Promise.resolve({ token: `t-${next++}`, path: `/tmp/${args.filename}` });
      }
      if (cmd === "save_export") {
        window.__cvCalls.push({ cmd, args });
        return Promise.resolve(null);
      }
      if (cmd === "vault_status") return Promise.resolve({ exists: false, unlocked: false });
      // One device with two captures, and a diff between them longer than
      // the panel draws at once.
      if (cmd === "list_backup_devices") return Promise.resolve([{ name: "EXAMPLE-SW", captures: 2, latest: "20260828-110000", changedAtLatest: true }]);
      if (cmd === "device_capture_history") return Promise.resolve([
        { file: "EXAMPLE-SW_running_20260828-110000.txt", stamp: "20260828-110000", kind: "running", bytes: 4096, previous: "EXAMPLE-SW_running_20260828-090000.txt", changed: true },
        { file: "EXAMPLE-SW_running_20260828-090000.txt", stamp: "20260828-090000", kind: "running", bytes: 2048, previous: null, changed: null },
      ]);
      if (cmd === "diff_captures") return Promise.resolve({ added: 249, removed: 1, approximate: false, hunks: [
        { path: ["interface Vlan20"], oldStart: 5, oldLines: 3, newStart: 5, newLines: 2, skippedBefore: 4, lines: [
          { kind: "same", value: "interface Vlan20", old: 5, new: 5 },
          { kind: "removed", value: " shutdown", old: 6, new: null },
          { kind: "same", value: "!", old: 7, new: 6 },
        ] },
        { path: [], oldStart: 30, oldLines: 0, newStart: 30, newLines: 249, skippedBefore: 22,
          lines: Array.from({ length: 249 }, (_, i) => ({ kind: "added", value: `vlan ${i + 1}`, old: null, new: 30 + i })) },
      ] });
      return Promise.resolve([]);
    },
  };
}, { p: project, runs: RUNS, comparison: COMPARISON });

page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));

const openBackups = async () => {
  await page.goto(URL, { waitUntil: "networkidle" });
  await settle(page);
  await page.locator(".cv-project-open").first().click();
  await settle(page);
  await page.locator("button", { hasText: "Backups" }).first().click();
  await settle(page);
};

await openBackups();

const section = page.locator(".cv-before-after");
const before = section.locator(".cv-field", { has: page.locator('span:text-is("Before")') }).locator("select");
const after = section.locator(".cv-field", { has: page.locator('span:text-is("After")') }).locator("select");
const compare = section.locator("button", { hasText: /Compare runs|Comparing/ });

check("the Backups tab has a before-and-after section", (await section.count()) === 1);
check("after defaults to the newest run", (await after.inputValue()) === "20260828-110000");
check("before defaults to the run before it", (await before.inputValue()) === "20260828-090000");
check("runs read as dates with a device count",
  (await after.locator("option").first().innerText()).includes("2026-08-28 11:00:00 · 3 devices"),
  await after.locator("option").first().innerText());

await after.selectOption("20260828-090000");
await settle(page);
check("the same run on both sides cannot be compared", await compare.isDisabled());
check("and says why", (await section.innerText()).includes("Pick two different runs"));
check("a run before that holds only some of the devices says how many",
  (await section.locator('[data-region="run-before-some"]').innerText().catch(() => "")).includes("holds 1 of the 3 devices"));
await after.selectOption("20260828-110000");
await settle(page);
check("and one that holds them all does not", (await section.locator('[data-region="run-before-some"]').count()) === 0);

await compare.click();
await settle(page);
const call = await page.evaluate(() => window.__cvCalls.at(-1));
check("the chosen pair is what is asked for",
  call?.args?.before === "20260828-090000" && call?.args?.after === "20260828-110000", JSON.stringify(call));

const text = await section.innerText();
// Counted by device, as the saved document counts them: the page said
// "3 of 4 captures changed" over a file that said one device changed.
const pageSummary = await section.locator('[data-region="before-after-summary"]').innerText().catch(() => "");
check("a summary counts each device once, by what happened to it",
  pageSummary.includes("3 devices compared between 2026-08-28 09:00:00 and 2026-08-28 11:00:00: 1 changed, 1 unchanged, 0 with a capture in one run only, 1 only in the before run, 0 only in the after run."),
  pageSummary || text.slice(0, 300));

const devices = section.locator(".cv-compared-device");
// Checked on the device headings: a changed line elsewhere may mention the
// unchanged device by name, and that is not the device being shown.
const headings = await devices.locator("summary").allInnerTexts();
check("only what changed is shown by default — the unchanged device is hidden",
  (await devices.count()) === 3 && headings.every((h) => !h.includes("LAB-RTR-B")), JSON.stringify(headings));

const showA = devices.filter({ hasText: "show commands" }).first();
check("show commands are summarised per command",
  (await showA.locator("summary").innerText()).includes("2 of 3 commands differ"),
  await showA.locator("summary").innerText());
check("a changed command shows its removed and added lines",
  (await showA.locator(".is-removed").first().innerText()).includes("09:00:01") &&
    (await showA.locator(".is-added").first().innerText()).includes("11:00:01"));
check("a command only in the after run says so", (await showA.innerText()).includes("only in the after run"));
check("an unchanged command is hidden while filtering", !(await showA.innerText()).includes("show cdp neighbors"));
// Each change under its section, numbered on both sides, with the
// unchanged lines around it and what lies between left out and counted.
{
  const running = devices.filter({ hasText: "running config" }).first();
  const heads = await running.locator('[data-region="hunk-head"]').allInnerTexts();
  check("a configuration's change is headed by the section it is in",
    heads.length === 2 && heads[0].includes("interface GigabitEthernet1/0/3") && heads[0].includes("-11,4 +11,5"), JSON.stringify(heads));
  check("a nested section is named by its whole path",
    heads[1]?.includes("router bgp 65000 > address-family ipv4"), JSON.stringify(heads));
  const added = running.locator(".is-added").first();
  check("an added line has its new line number and none before",
    (await added.locator(".cv-diff-no").allInnerTexts()).map((x) => x.trim()).join("|") === "|13",
    JSON.stringify(await added.locator(".cv-diff-no").allInnerTexts()));
  const same = running.locator(".is-same", { hasText: "no shutdown" });
  check("unchanged lines around a change are drawn with both numbers",
    (await same.count()) === 1 && (await same.locator(".cv-diff-no").allInnerTexts()).map((x) => x.trim()).join("|") === "13|14");
  const gaps = await running.locator('[data-region="diff-gap"]').allInnerTexts();
  check("unchanged stretches are collapsed and counted",
    gaps.length === 2 && gaps[0].includes("10 unchanged lines") && gaps[1].includes("25 unchanged lines"), JSON.stringify(gaps));
  check("a command's change is headed too",
    (await showA.locator('[data-region="hunk-head"]').first().innerText().catch(() => "")).includes("-1,1 +1,1"));
}
check("a part that could not be lined up says so",
  (await devices.filter({ hasText: "running config" }).first().innerText()).includes("shown as taken out and put in whole"));
check("a device missing from the after run is listed, not dropped",
  (await devices.filter({ hasText: "LAB-FW-C" }).innerText()).includes("only in the before run"));

// ------------------------------------------------ saved as a document
{
  const saved = async (action) => {
    await page.evaluate(() => { window.__cvCalls = []; });
    await section.locator(`[data-action="${action}"]`).click();
    await settle(page);
    const calls = await page.evaluate(() => window.__cvCalls);
    const asked = calls.find((c) => c.cmd === "compare_backup_runs");
    const picked = calls.find((c) => c.cmd === "pick_export_target");
    const written = calls.find((c) => c.cmd === "save_export");
    return { asked, picked, text: written ? Buffer.from(written.args.contentsB64, "base64").toString("utf8") : "" };
  };
  check("the comparison offers to be saved as Markdown and as HTML",
    (await section.locator('[data-action="before-after-save-md"]').count()) === 1 && (await section.locator('[data-action="before-after-save-html"]').count()) === 1);
  // What the app draws is the capture as filed; a document is made to be passed on.
  check("the app's own view shows the capture as filed", (await section.innerText()).includes("fixture-pw-0002"));
  const md = await saved("before-after-save-md");
  check("saving asks for the same pair again, masked",
    md.asked?.args?.before === "20260828-090000" && md.asked?.args?.after === "20260828-110000" && md.asked?.args?.masked === true, JSON.stringify(md.asked));
  check("the Markdown file is named for the project and the pair",
    md.picked?.args?.filename === "ba-before-after-20260828-090000-20260828-110000.md", JSON.stringify(md.picked?.args));
  check("the Markdown names both runs", md.text.includes("- Before: 2026-08-28 09:00:00 (run 20260828-090000)") && md.text.includes("- After: 2026-08-28 11:00:00 (run 20260828-110000)"), md.text.slice(0, 400));
  check("and counts devices compared, changed, unchanged and in one run only", md.text.includes("| 3 | 1 | 1 | 0 | 1 | 0 |"), md.text.slice(0, 800));
  {
    // The page and the file say the same numbers.
    const row = md.text.split("\n").find((l) => /^\| \d+ \|/.test(l)) ?? "";
    const fromFile = row.split("|").map((x) => x.trim()).filter(Boolean).map(Number);
    const fromPage = (pageSummary.match(/\d+(?= (devices? compared|changed|unchanged|with a capture|only in))/g) ?? []).map(Number);
    check("the page's counts are the saved file's, and they add up",
      fromFile.length === 6 && JSON.stringify(fromFile) === JSON.stringify(fromPage) && fromFile.slice(1).reduce((a, b) => a + b, 0) === fromFile[0],
      `${JSON.stringify(fromFile)} ${JSON.stringify(fromPage)}`);
  }
  check("and gives each change under its section with both line numbers",
    md.text.includes("interface GigabitEthernet1/0/3 `-11,4 +11,5`") && md.text.includes("   13 +  description uplink to LAB-RTR-B") && md.text.includes("_10 unchanged lines_"));
  check("and each show command that changed", md.text.includes("**show clock**: +1 −1") && !md.text.includes("show cdp neighbors"));
  check("and holds no secret", !md.text.includes("fixture-pw") && md.text.includes("password <removed>"));
  check("and lists the device missing from the after run", md.text.includes("| LAB-FW-C | running config | only in the before run |"));
  const html = await saved("before-after-save-html");
  check("the HTML file is one self-contained page",
    html.picked?.args?.filename?.endsWith(".html") && html.text.startsWith("<!doctype html>") && !/<script|<link|https?:/.test(html.text), html.text.slice(0, 200));
  check("in the look of the other HTML reports", html.text.includes('class="tiles"') && html.text.includes("--ink:#1b2430"));
  check("with device text escaped and no secret", html.text.includes("password &lt;removed&gt; &lt;b&gt;") && !html.text.includes("fixture-pw"), html.text.slice(html.text.indexOf("neighbor"), html.text.indexOf("neighbor") + 200));
  check("and the status line says where it went", (await page.locator("body").innerText()).includes("Saved the comparison to /tmp/ba-before-after-"));
}

await section.locator(".cv-check", { hasText: "Only what changed" }).locator("input").uncheck();
await settle(page);
check("unticking the filter shows the unchanged device too", (await devices.count()) === 4);
check("and the unchanged command", (await showA.innerText()).includes("show cdp neighbors"));

// A comparison of two runs is not left standing under two others.
{
  await before.selectOption("20260827-090000");
  await settle(page);
  check("choosing another run puts the comparison away", (await section.locator(".cv-before-after-result").count()) === 0);
  const other = await section.locator('[data-region="before-after-other-runs"]').innerText().catch(() => "");
  check("and says which two it was of", other.includes("2026-08-28 09:00:00 and 2026-08-28 11:00:00"), other);
  await before.selectOption("20260828-090000");
  await settle(page);
  check("choosing the two again brings it back", (await devices.count()) === 4 && (await section.locator('[data-region="before-after-other-runs"]').count()) === 0);
}

await page.evaluate(() => { window.__cvCompareFails = true; });
await compare.click();
await settle(page);
const problem = await page.locator(".cv-discover-problem").first().innerText().catch(() => "");
check("a refusal from the backend is shown as it said it", problem.includes("is not a backup run"), problem);
check("and the button is usable again", !(await compare.isDisabled()));

// With fewer than two runs there is nothing to pick.
await page.evaluate(() => localStorage.setItem("cv.e2e.ba.oneRun", "1"));
await openBackups();
const lonely = page.locator(".cv-before-after");
check("with one run there is nothing to pick", (await lonely.locator("select").count()) === 0);
check("and the section says how to get a pair",
  (await lonely.innerText()).includes("one backup before a change and one after"), await lonely.innerText());
await page.evaluate(() => localStorage.removeItem("cv.e2e.ba.oneRun"));

// The run just before can be of other devices: the one to compare with is
// the last that holds one of these, and where there is none it is said.
await page.evaluate(() => { localStorage.setItem("cv.e2e.ba.others", "1"); localStorage.setItem("cv.e2e.dtg", "1"); localStorage.removeItem("corelens.view.timeFormat"); });
await openBackups();
{
  const runBefore = section.locator('[data-action="compare-run-before"]');
  check("times here are written as the rest of the application writes them",
    /^\d{6}:\d{2}Z [A-Z]{3} \d{2} · 3 devices$/.test((await after.locator("option").first().innerText()).trim()), await after.locator("option").first().innerText());
  check("Before starts at the run that holds the same devices, not at the one just before", (await before.inputValue()) === "20260828-110000", await before.inputValue());
  await runBefore.click();
  await settle(page);
  const asked = await page.evaluate(() => window.__cvCalls.filter((c) => c.cmd === "compare_backup_runs").at(-1)?.args);
  check("and so does Compare with the run before", asked?.before === "20260828-110000" && asked?.after === "20260829-120000", JSON.stringify(asked));
  await after.selectOption("20260829-110000");
  await settle(page);
  check("a run whose devices no earlier one holds has none to compare with", await runBefore.isDisabled());
  check("and that is said", (await section.locator('[data-region="no-run-before"]').innerText().catch(() => "")).includes("No earlier run took the same"));
  await compare.click();
  await settle(page);
  const said = await section.locator('[data-region="before-after-summary"]').innerText().catch(() => "");
  check("two runs with no device in common are said to have compared nothing", /^Nothing was compared/.test(said) && /of 2 devices/.test(said) && /of 1 device\./.test(said), said);
  check("with no list of everything under it, and nothing to save", (await section.locator(".cv-compared-device").count()) === 0 && (await section.locator('[data-region="before-after-save"]').count()) === 0);
}
await page.evaluate(() => localStorage.removeItem("cv.e2e.ba.others"));

// ------------------------------------------ a long diff says it is cut short
// "250 lines differ." stood over the first two hundred of them, and nothing
// said the other fifty were not there.
await openBackups();
{
  await page.locator(".cv-backup-list button", { hasText: "EXAMPLE-SW" }).click();
  await settle(page);
  await page.locator(".cv-backup-captures button", { hasText: "Compare with the previous" }).first().click();
  await settle(page);
  const lines = () => page.locator(".cv-diff-body > span:is(.is-added, .is-removed)").count();
  check("a diff longer than is drawn says how many lines differ", /250 lines differ/.test(await page.locator(".cv-diff").innerText()));
  const more = page.locator('[data-region="diff-more"]');
  check("and how many of them are not shown", (await lines()) === 200 && /50 more are not/.test(await more.innerText().catch(() => "")), `${await lines()} line(s); ${await more.innerText().catch(() => "nothing said")}`);
  const heads = await page.locator(".cv-diff [data-region='hunk-head']").allInnerTexts();
  check("Compare with the previous heads each change with its section and line numbers",
    heads[0]?.includes("interface Vlan20") && heads[0]?.includes("-5,3 +5,2") && /top level/i.test(heads[1] ?? ""), JSON.stringify(heads));
  check("and keeps the unchanged lines around it",
    (await page.locator(".cv-diff .is-same", { hasText: "interface Vlan20" }).count()) === 1);
  check("and counts what it leaves out",
    (await page.locator(".cv-diff [data-region='diff-gap']").first().innerText().catch(() => "")).includes("4 unchanged lines"));
  await more.getByRole("button", { name: "Show all" }).click().catch(() => undefined);
  await settle(page);
  check("Show all draws every one", (await lines()) === 250 && (await more.count()) === 0, `${await lines()} line(s)`);
}

await browser.close();
console.log(failures === 0 ? "\nall checks passed" : `\n${failures} check(s) failed`);
process.exit(failures === 0 ? 0 : 1);
