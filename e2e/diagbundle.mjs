// Export diagnostic bundle: from the application's Settings (Support) and
// from Help. The stub stands in for the backend: it answers the preview
// with an invented, already-redacted file list, records every message the
// page sends, and plays the save dialog. What is held: the file list and
// sizes are shown before anything is written; Save always asks where (no
// standing folder); the bundle written is the one the preview showed; a
// cancelled dialog writes nothing; a failure says why. Invented names only.
import { chromium, settle, openSettingsSection } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const project = {
  meta: { id: "db", name: "Bundle", customer: "", site: "", ticket: "", engineer: "", description: "", createdAt: NOW, updatedAt: NOW, archived: false },
  documentVersion: 1,
  document: { nodes: [], edges: [], probes: [], canvas: {} },
};

const PREVIEW = {
  id: "prep-1",
  files: [
    { name: "logs/corelens.log", kind: "log", bytes: 2_621_440, removed: 3, masked: 12, withheldLines: 1 },
    { name: "logs/corelens.log.1", kind: "log", bytes: 10_240, removed: 0, masked: 0, withheldLines: 0 },
    { name: "crash/1756000000000.txt", kind: "crash", bytes: 4_096, removed: 1, masked: 2, withheldLines: 0 },
    { name: "system.txt", kind: "system", bytes: 180, removed: 0, masked: 0, withheldLines: 0, homes: 1 },
    { name: "settings.json", kind: "settings", bytes: 900, removed: 2, masked: 1, withheldLines: 0 },
    { name: "README.txt", kind: "readme", bytes: 1_500, removed: 0, masked: 0, withheldLines: 0 },
  ],
  totalBytes: 2_621_440 + 10_240 + 4_096 + 180 + 900 + 1_500,
  suggestedName: "corelens-diagnostic-2025-08-24.zip",
  leftOut: ["core.dmp: not a text file, so it cannot be checked for secrets"],
};

const browser = await chromium.launch();
let page = null;

/** A fresh page with the stubbed backend. `mode` is what the stub does:
 *  ok | cancel (the dialog is closed) | broken (the preview fails). */
const start = async (mode) => {
  if (page) await page.close();
  page = await browser.newPage({ viewport: { width: 1500, height: 1000 } });
  await page.addInitScript(({ p, preview, mode }) => {
    window.__calls = [];
    let next = 1;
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
        if (cmd === "diagnostic_bundle_preview") {
          if (mode === "broken") return Promise.reject("The local database could not be read");
          return Promise.resolve(preview);
        }
        if (cmd === "pick_export_target") {
          if (mode === "cancel") return Promise.resolve(null);
          return Promise.resolve({ token: "tok-1", path: `/chosen/${args.filename}` });
        }
        if (cmd === "diagnostic_bundle_save") return Promise.resolve({ path: "/chosen/corelens-diagnostic-2025-08-24.zip", files: 6, bytes: 40_000 });
        return Promise.resolve([]);
      },
    };
  }, { p: project, preview: PREVIEW, mode });
  page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
  await page.goto(URL, { waitUntil: "networkidle" });
  await settle(page);
};
const calls = (cmd) => page.evaluate((c) => window.__calls.filter((x) => x.cmd === c), cmd);
const dialog = () => page.locator('[data-region="diagnostic-bundle"]');

// ------------------------------------------------- Settings → Support
await start("ok");
await page.locator('[data-action="app-settings"]').click();
await settle(page);
await openSettingsSection(page, "support");
const support = page.locator('[data-region="support"]');
check("the application's Settings has a Support block", (await support.count()) === 1);
check("it says logs and crash reports are never uploaded", /never uploads logs or crash reports/.test(await support.innerText()), (await support.innerText()).slice(0, 300));
check("the Settings nav lists Support", (await page.locator(".cv-settings-nav", { hasText: "Support" }).count()) === 1);
check("nothing is prepared before it is asked for", (await calls("diagnostic_bundle_preview")).length === 0);
await support.locator('[data-action="export-diagnostic-bundle"]').click();
await settle(page);
check("the button opens the bundle's dialog", (await dialog().count()) === 1);
check("which prepared the bundle once", (await calls("diagnostic_bundle_preview")).length === 1);
const rows = dialog().locator('[data-region="bundle-files"] tbody tr');
check("every file of the bundle is listed", (await rows.count()) === PREVIEW.files.length, String(await rows.count()));
const names = await rows.evaluateAll((trs) => trs.map((tr) => tr.getAttribute("data-file")));
check("by its name in the zip", JSON.stringify(names) === JSON.stringify(PREVIEW.files.map((f) => f.name)), JSON.stringify(names));
const logRow = dialog().locator('[data-file="logs/corelens.log"]');
check("with its size", (await logRow.innerText()).includes("2.5 MB"), await logRow.innerText());
check("and what was taken out of it", /3 secrets, 12 addresses, 1 line left out/.test(await logRow.innerText()), await logRow.innerText());
check("a file with nothing taken out says so", (await dialog().locator('[data-file="logs/corelens.log.1"]').innerText()).includes("Nothing"));
check("a file whose home folder was replaced says so, not Nothing", /^1 home folder$/.test((await dialog().locator('[data-file="system.txt"] td').nth(2).innerText()).trim()), await dialog().locator('[data-file="system.txt"]').innerText());
check("a small file's size is in bytes", (await dialog().locator('[data-file="system.txt"]').innerText()).includes("180 bytes"));
check("the total is given", /6 files, 2\.5 MB before compression/.test(await dialog().locator('[data-hint="bundle-total"]').innerText()), await dialog().locator('[data-hint="bundle-total"]').innerText());
check("what was left out can be read", (await dialog().locator('[data-region="bundle-left-out"]').innerText()).includes("Not in the bundle"));
await dialog().locator('[data-region="bundle-left-out"] summary').click();
check("and names the dump that is not text", (await dialog().locator('[data-region="bundle-left-out"]').innerText()).includes("core.dmp"));
check("the dialog says nothing is uploaded", /Nothing is uploaded/.test(await dialog().innerText()));
check("nothing was written yet", (await calls("pick_export_target")).length === 0 && (await calls("diagnostic_bundle_save")).length === 0);

await dialog().locator('[data-action="bundle-save"]').click();
await settle(page);
const picks = await calls("pick_export_target");
check("Save asks where, through the save dialog", picks.length === 1);
check("offering the bundle's name, and never a standing folder", picks[0]?.args.filename === PREVIEW.suggestedName && picks[0]?.args.folder === null, JSON.stringify(picks[0]?.args));
const saves = await calls("diagnostic_bundle_save");
check("and writes the bundle that was shown, where the dialog pointed", saves.length === 1 && saves[0].args.token === "tok-1" && saves[0].args.id === "prep-1", JSON.stringify(saves));
check("then says where it went and that nothing was sent", /Saved to \/chosen\/corelens-diagnostic-2025-08-24\.zip\. Nothing was sent anywhere\./.test(await dialog().locator('[data-hint="bundle-saved"]').innerText()));
await dialog().locator('[data-action="bundle-close"]').click();
await settle(page);
check("Close closes it", (await dialog().count()) === 0);

// ------------------------------------------------- the save dialog cancelled
await start("cancel");
await page.locator('[data-action="app-settings"]').click();
await settle(page);
await openSettingsSection(page, "support");
await page.locator('[data-region="support"] [data-action="export-diagnostic-bundle"]').click();
await settle(page);
await dialog().locator('[data-action="bundle-save"]').click();
await settle(page);
check("a cancelled save dialog writes nothing", (await calls("diagnostic_bundle_save")).length === 0);
check("and leaves the list there to save again", (await dialog().locator('[data-region="bundle-files"]').count()) === 1 && await dialog().locator('[data-action="bundle-save"]').isEnabled());
await page.keyboard.press("Escape");
await settle(page);
check("Escape closes it", (await dialog().count()) === 0);

// ------------------------------------------------- a preview that fails
await start("broken");
await page.locator('[data-action="app-settings"]').click();
await settle(page);
await openSettingsSection(page, "support");
await page.locator('[data-region="support"] [data-action="export-diagnostic-bundle"]').click();
await settle(page);
check("a bundle that cannot be made says why", /could not be made: The local database could not be read/.test(await dialog().locator('[data-hint="bundle-failed"]').innerText()));
check("and offers nothing to save", await dialog().locator('[data-action="bundle-save"]').isDisabled());
await dialog().locator('[data-action="bundle-close"]').click();

// ------------------------------------------------- from Help, in a project
await start("ok");
await page.locator(".cv-project-open").first().click();
await settle(page);
await page.locator('.cv-btn-help').click();
await settle(page);
const help = page.locator('.cv-helpscreen');
check("Help offers Export diagnostic bundle", (await help.locator('[data-action="export-diagnostic-bundle"]').count()) === 1);
await help.locator('[data-action="export-diagnostic-bundle"]').click();
await settle(page);
check("which opens the same preview", (await dialog().locator('[data-region="bundle-files"] tbody tr').count()) === PREVIEW.files.length);
const box = await dialog().boundingBox();
check("inside the window", !!box && box.x >= 0 && box.y >= 0 && box.x + box.width <= 1500 && box.y + box.height <= 1000, JSON.stringify(box));
await page.keyboard.press("Escape");
await settle(page);
check("Escape closes it and Help stays", (await dialog().count()) === 0 && (await help.count()) === 1);

await browser.close();
console.log(failures === 0 ? "\nall checks passed" : `\n${failures} check(s) failed`);
process.exit(failures === 0 ? 0 : 1);
