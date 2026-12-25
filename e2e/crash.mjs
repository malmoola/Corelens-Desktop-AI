// The crash report offered at the next start, and the problem report from
// Help. The stub stands in for the backend: it seeds a crash report the
// start has not shown, prepares each report as Rust would (secrets already
// gone; with the mask on, the address and the device's name replaced by
// placeholders), records every message the page sends, and plays the save
// dialog. What is held: the banner after a seeded report; View shows the
// text Copy and Save pass on, masked by default; Copy and Save from the
// banner open the viewer first; Save always asks where; Delete and Not now;
// Help's problem report and log folder; nothing leaves for the network.
// Invented names and documentation addresses only.
import { chromium, settle } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;
const HOST = "canary-core-sw9";
const ADDR = "192.0.2.231";
const REPORT = "2025-08-24T01-46-40.000Z.txt";

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const project = {
  meta: { id: "cr", name: "Crash", customer: "", site: "", ticket: "", engineer: "", description: "", createdAt: NOW, updatedAt: NOW, archived: false },
  documentVersion: 1,
  document: {
    nodes: [{ id: "n1", type: "device", position: { x: 100, y: 100 }, data: { label: HOST, deviceType: "switch", hostname: `${HOST}.example.net` } }],
    edges: [], probes: [], canvas: {},
  },
};

const browser = await chromium.launch();
let context = null;
let page = null;
let offsite = [];

/** A fresh page with the stubbed backend. `mode`: seeded (a report not yet
 *  shown, of two) | none (nothing to offer) | odd (an answer that is not a
 *  report) | broken (the preview fails). */
const start = async (mode) => {
  if (context) await context.close();
  context = await browser.newContext({ viewport: { width: 1500, height: 1000 }, permissions: ["clipboard-read", "clipboard-write"] });
  page = await context.newPage();
  offsite = [];
  page.on("request", (r) => {
    const u = new globalThis.URL(r.url());
    if (!["localhost", "127.0.0.1"].includes(u.hostname) && u.protocol !== "data:") offsite.push(r.url());
  });
  await page.addInitScript(({ p, mode, HOST, ADDR, REPORT }) => {
    window.__calls = [];
    let next = 1;
    let prepared = 0;
    // `odd`: an answer that is no report, as a backend stub's default is.
    let pending = mode === "none" ? null : mode === "odd" ? [] : { name: REPORT, writtenMs: 1756000000000, unseen: 2 };
    const raw = (kind) => kind === "crash"
      ? `Corelens Desktop AI crash report\nMessage: a reply from ${HOST} at ${ADDR} could not be read\nLast log lines (1):\n  [crawl] ${HOST} at ${ADDR}\n`
      : `Corelens Desktop AI problem report\nSettings on this computer (2), by name only, without their values:\n  aiProvider\n  scanSubnets\nLast log lines (1):\n  [crawl] ${HOST} at ${ADDR}\n`;
    const prepare = (kind, mask, names) => {
      let text = raw(kind);
      let counts = { addresses: 0, macs: 0, names: 0 };
      if (mask) {
        text = text.split(ADDR).join("<address-1>");
        counts.addresses = 1;
        if (names.includes(HOST)) { text = text.split(HOST).join("<device-1>"); counts.names = 1; }
      }
      prepared += 1;
      return { id: `prep-${prepared}`, text, suggestedName: kind === "crash" ? "corelens-crash-2025-08-24T01-46-40.000Z.txt" : "corelens-problem-report-2025-08-24.txt", masked: mask, maskCounts: counts, removed: 2, withheldLines: 0 };
    };
    window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
    window.__TAURI_INTERNALS__ = {
      transformCallback() { return next++; },
      invoke(cmd, args = {}) {
        window.__calls.push({ cmd, args });
        if (cmd === "plugin:event|listen") return Promise.resolve(next++);
        const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
        if (cmd === "list_projects") return Promise.resolve([meta]);
        if (cmd === "save_project") return Promise.resolve();
        if (cmd === "load_project") return Promise.resolve({ meta, document_version: p.documentVersion, document: p.document });
        if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1" });
        if (cmd === "app_info") return Promise.resolve({ version: "2.9.0", dataDir: "/nowhere", documentVersion: 1 });
        if (cmd === "crash_report_pending") return Promise.resolve(pending);
        if (cmd === "crash_report_preview") {
          if (mode === "broken") return Promise.reject("That crash report could not be read as text.");
          return Promise.resolve(prepare("crash", args.mask, args.names));
        }
        if (cmd === "problem_report_preview") return Promise.resolve(prepare("problem", args.mask, args.names));
        if (cmd === "crash_report_dismiss" || cmd === "crash_report_delete") { pending = null; return Promise.resolve(); }
        if (cmd === "pick_export_target") return Promise.resolve({ token: "tok-1", path: `/chosen/${args.filename}` });
        if (cmd === "text_report_save") return Promise.resolve({ path: "/chosen/report.txt", files: 1, bytes: 300 });
        if (cmd === "open_log_folder") return window.__noFileManager
          ? Promise.reject("The log folder could not be shown: this computer has no program set to open folders. It is /example/data/logs.")
          : Promise.resolve();
        return Promise.resolve([]);
      },
    };
  }, { p: project, mode, HOST, ADDR, REPORT });
  page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
  await page.goto(URL, { waitUntil: "networkidle" });
  await settle(page);
};
const calls = (cmd) => page.evaluate((c) => window.__calls.filter((x) => x.cmd === c), cmd);
const banner = () => page.locator('[data-region="crash-banner"]');
const viewer = () => page.locator('[data-region="report-viewer"]');
const shown = () => viewer().locator('[data-region="report-text"]').innerText();
const clipboard = () => page.evaluate(() => navigator.clipboard.readText());

// ------------------------------------------------- the banner and View
await start("seeded");
check("a seeded report brings the banner at start", (await banner().count()) === 1);
const said = await banner().innerText();
check("it says Corelens closed unexpectedly", said.includes("Corelens closed unexpectedly"), said);
check("and that the report was not sent", /has not been sent anywhere/.test(said), said);
check("and how many were written since", /newest of 2 reports/.test(said), said);
check("it offers View, Copy for an email, Save as, Delete and Not now",
  (await Promise.all(["crash-view", "crash-copy", "crash-save", "crash-delete", "crash-dismiss"].map((a) => banner().locator(`[data-action="${a}"]`).count()))).every((n) => n === 1));
check("nothing is prepared before it is asked for", (await calls("crash_report_preview")).length === 0);

await banner().locator('[data-action="crash-view"]').click();
await settle(page);
check("View opens the report", (await viewer().count()) === 1);
const first = (await calls("crash_report_preview"))[0]?.args;
check("the report asked for is the banner's, with the mask on", first?.name === REPORT && first?.mask === true, JSON.stringify(first));
check("on the start screen no device names are given", Array.isArray(first?.names) && first.names.length === 0, JSON.stringify(first));
check("and the viewer says so", (await viewer().locator('[data-hint="report-no-project"]').count()) === 1);
check("the mask starts on", await viewer().locator('[data-field="report-mask"]').isChecked());
let text = await shown();
check("the text is shown", text.includes("Corelens Desktop AI crash report"), text);
check("masked: the address is not in it", !text.includes(ADDR) && text.includes("<address-1>"), text);
check("what was masked and removed is counted", /Masked: 1 address\./.test(await viewer().innerText()) && /2 secrets removed/.test(await viewer().innerText()));
check("the viewer says nothing is sent", /Corelens sends nothing/.test(await viewer().innerText()));

await viewer().locator('[data-field="report-mask"]').uncheck();
await settle(page);
const unmasked = (await calls("crash_report_preview")).at(-1)?.args;
check("turning the mask off prepares it again without", unmasked?.mask === false, JSON.stringify(unmasked));
text = await shown();
check("and the viewer shows the address it would pass on", text.includes(ADDR), text);
check("with a warning", (await viewer().locator('[data-hint="report-mask-off"]').count()) === 1);
await viewer().locator('[data-field="report-mask"]').check();
await settle(page);
text = await shown();
check("turned on again, the address is masked again", !text.includes(ADDR), text);

await viewer().locator('[data-action="report-copy"]').click();
await settle(page);
const copied = await clipboard();
check("Copy puts exactly the text shown on the clipboard", copied === text, JSON.stringify(copied));
check("with neither the address nor the name", !copied.includes(ADDR));
check("and says nothing was sent", /Copied\..*nothing was sent/.test(await viewer().locator('[data-hint="report-note"]').innerText()));
const dismissed = await calls("crash_report_dismiss");
check("a copied report is not offered again", dismissed.length === 1 && dismissed[0].args.name === REPORT, JSON.stringify(dismissed));
await viewer().locator('[data-action="report-close"]').click();
await settle(page);
check("closed, the viewer goes", (await viewer().count()) === 0);
check("and with the report handled the banner goes too", (await banner().count()) === 0);
check("nothing went to the network", offsite.length === 0, offsite.join(" "));

// ------------------------------------------------- Save as… from the banner
await start("seeded");
await banner().locator('[data-action="crash-save"]').click();
await settle(page);
check("the banner's Save as opens the viewer first", (await viewer().count()) === 1 && (await calls("pick_export_target")).length === 0);
check("which says to read it through", /Read it through, then press Save as/.test(await viewer().innerText()));
check("with Save as ready to press", await viewer().locator('[data-action="report-save"]').evaluate((b) => b === document.activeElement));
await viewer().locator('[data-field="report-mask"]').uncheck();
await settle(page);
await viewer().locator('[data-field="report-mask"]').check();
await settle(page);
const lastId = (await page.evaluate(() => window.__calls.filter((c) => c.cmd === "crash_report_preview").length));
await viewer().locator('[data-action="report-save"]').click();
await settle(page);
const picks = await calls("pick_export_target");
check("Save asks where, through the save dialog, never a standing folder", picks.length === 1 && picks[0].args.folder === null && picks[0].args.filename === "corelens-crash-2025-08-24T01-46-40.000Z.txt", JSON.stringify(picks));
const saves = await calls("text_report_save");
check("and writes the report shown last, where the dialog pointed", saves.length === 1 && saves[0].args.token === "tok-1" && saves[0].args.id === `prep-${lastId}`, JSON.stringify(saves));
check("then says where it went and that nothing was sent", /Saved to \/chosen\/report\.txt\. Nothing was sent anywhere\./.test(await viewer().innerText()));
await page.keyboard.press("Escape");
await settle(page);
check("Escape closes it", (await viewer().count()) === 0);

// ------------------------------------------------- Copy from the banner
await start("seeded");
await banner().locator('[data-action="crash-copy"]').click();
await settle(page);
check("the banner's Copy opens the viewer and copies nothing yet",
  (await viewer().count()) === 1 && (await calls("crash_report_dismiss")).length === 0 && /then press Copy for an email/.test(await viewer().innerText()));
check("with Copy ready to press", await viewer().locator('[data-action="report-copy"]').evaluate((b) => b === document.activeElement));
await page.keyboard.press("Escape");

// ------------------------------------------------- Delete and Not now
await start("seeded");
await banner().locator('[data-action="crash-delete"]').click();
await settle(page);
const deletes = await calls("crash_report_delete");
check("Delete deletes the report the banner named", deletes.length === 1 && deletes[0].args.name === REPORT, JSON.stringify(deletes));
check("and the banner goes, saying so", (await banner().count()) === 0 && /deleted from this computer/.test(await page.locator('[data-region="crash-banner-note"]').innerText()));

await start("seeded");
await banner().locator('[data-action="crash-dismiss"]').click();
await settle(page);
check("Not now leaves the report and stops offering it", (await calls("crash_report_dismiss")).length === 1 && (await calls("crash_report_delete")).length === 0 && (await banner().count()) === 0);

await start("seeded");
await banner().locator('[data-action="crash-view"]').click();
await settle(page);
await viewer().locator('[data-action="report-delete"]').click();
await settle(page);
check("Delete in the viewer deletes it and closes the viewer", (await calls("crash_report_delete")).length === 1 && (await viewer().count()) === 0 && (await banner().count()) === 0);

// ------------------------------------------------- no report, no banner
await start("none");
check("with no new report there is no banner", (await banner().count()) === 0 && (await calls("crash_report_pending")).length === 1);
await start("odd");
check("an answer that names no report brings no banner", (await banner().count()) === 0 && (await calls("crash_report_pending")).length === 1);

// ------------------------------------------------- a report that cannot be read
await start("broken");
await banner().locator('[data-action="crash-view"]').click();
await settle(page);
check("a report that cannot be made says why", /could not be made: That crash report could not be read as text/.test(await viewer().locator('[data-hint="report-failed"]').innerText()));
check("and offers nothing to copy or save", await viewer().locator('[data-action="report-copy"]').isDisabled() && await viewer().locator('[data-action="report-save"]').isDisabled());
await page.keyboard.press("Escape");

// ------------------------------------------------- in a project, and Help
await start("seeded");
await page.locator(".cv-project-open").first().click();
await settle(page);
check("the banner is still offered in the open project", (await banner().count()) === 1);
await banner().locator('[data-action="crash-view"]').click();
await settle(page);
const inProject = (await calls("crash_report_preview")).at(-1)?.args;
check("the open project's device names are given to the mask", inProject?.names?.includes(HOST) && inProject?.names?.includes(`${HOST}.example.net`), JSON.stringify(inProject));
text = await shown();
check("so neither the address nor the device's name is in the text", !text.includes(ADDR) && !text.includes(HOST) && text.includes("<device-1>"), text);
await page.keyboard.press("Escape");
await settle(page);

await page.locator(".cv-btn-help").click();
await settle(page);
const help = page.locator(".cv-helpscreen");
check("Help offers Make a problem report", (await help.locator('[data-action="make-problem-report"]').count()) === 1);
check("and Open the log folder", (await help.locator('[data-action="open-log-folder"]').count()) === 1);
await help.locator('[data-action="make-problem-report"]').click();
await settle(page);
check("the problem report opens in the viewer", (await viewer().getAttribute("data-kind")) === "problem");
const problem = (await calls("problem_report_preview")).at(-1)?.args;
check("masked by default, with the project's device names", problem?.mask === true && problem?.names?.includes(HOST), JSON.stringify(problem));
text = await shown();
check("setting names, not values, and nothing it masks", text.includes("aiProvider") && !text.includes(ADDR) && !text.includes(HOST), text);
check("it says what it holds", /names of this computer’s settings without their values/.test(await viewer().innerText()));
check("it cannot be deleted from here", (await viewer().locator('[data-action="report-delete"]').count()) === 0);
await viewer().locator('[data-action="report-copy"]').click();
await settle(page);
check("Copy copies the problem report shown", (await clipboard()) === text);
check("which does not touch the crash banner", (await calls("crash_report_dismiss")).length === 0);
await viewer().locator('[data-action="report-save"]').click();
await settle(page);
const psave = (await calls("pick_export_target")).at(-1)?.args;
check("Save offers the problem report's own name", psave?.filename === "corelens-problem-report-2025-08-24.txt", JSON.stringify(psave));
const box = await viewer().boundingBox();
check("the viewer sits inside the window", !!box && box.x >= 0 && box.y >= 0 && box.x + box.width <= 1500 && box.y + box.height <= 1000, JSON.stringify(box));
await page.keyboard.press("Escape");
await settle(page);
check("Escape closes it and Help stays", (await viewer().count()) === 0 && (await help.count()) === 1);
await help.locator('[data-action="open-log-folder"]').click();
await settle(page);
check("Open the log folder asks the backend to open it", (await calls("open_log_folder")).length === 1);
// Where no program shows folders, the backend's sentence is said once, as
// it is, saying where the folder is.
await page.evaluate(() => { window.__noFileManager = true; });
await help.locator('[data-action="open-log-folder"]').click();
await settle(page);
{
  const said = await page.evaluate(() => window.__cvStore.getState().statusMessage ?? "");
  check("a folder that cannot be shown is said once, with where it is",
    said === "The log folder could not be shown: this computer has no program set to open folders. It is /example/data/logs.", said);
}
check("nothing went to the network", offsite.length === 0, offsite.join(" "));

await browser.close();
console.log(failures === 0 ? "\nall checks passed" : `\n${failures} check(s) failed`);
process.exit(failures === 0 ? 0 : 1);
