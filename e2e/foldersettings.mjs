// A backup or export folder is a project's, so it is
// chosen where a project is open — its Settings, and inline in Backups when
// that panel needs one — and the start screen says so instead of offering
// buttons whose save the backend refuses. The stub refuses exactly as
// `set_setting` does: a project key with no project is an error.
// Invented paths only.
import { chromium, settle, openSettingsSection } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;
const PICKED = "/home/example/corelens-backups";

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const project = {
  meta: { id: "fs", name: "Folder settings", customer: "", site: "", ticket: "", engineer: "", description: "", createdAt: NOW, updatedAt: NOW, archived: false },
  documentVersion: 1,
  document: { nodes: [], edges: [], probes: [], canvas: {} },
};

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1500, height: 1000 } });
await page.addInitScript(({ p, picked }) => {
  const PROJECT_KEYS = ["backupFolder", "exportFolder"];
  const stored = {}; // projectId -> { key: value }
  window.__refuseNext = null;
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
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1", ...(stored[args.projectId] ?? {}) });
      if (cmd === "plugin:dialog|open") return Promise.resolve(picked);
      if (cmd === "check_folder_writable") return Promise.resolve();
      if (cmd === "set_setting") {
        if (window.__refuseNext) { const m = window.__refuseNext; window.__refuseNext = null; return Promise.reject(m); }
        if (PROJECT_KEYS.includes(args.key)) {
          if (!args.projectId) return Promise.reject("That setting belongs to a project, and no project is open.");
          stored[args.projectId] = { ...(stored[args.projectId] ?? {}) };
          if (args.value) stored[args.projectId][args.key] = args.value; else delete stored[args.projectId][args.key];
        }
        return Promise.resolve();
      }
      return Promise.resolve([]);
    },
  };
}, { p: project, picked: PICKED });
page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);

// ------------------------------------------------------------ start screen
// A project's folders are its own: neither the start screen nor the
// application's settings offers one whose save would be refused.
check("the start screen offers no project folder", (await page.locator(".cv-folders").count()) === 0);
await page.locator('[data-action="app-settings"]').click();
await settle(page);
const start = page.locator('[data-region="settings-application"]');
check("nor do the application's settings", (await start.locator(".cv-folders").count()) === 0 && !/Configuration backups|Exports/.test(await start.textContent()));
check("which say where a project's folders are chosen instead",
  /folders/.test(await start.locator('[data-hint="settings-where"]').innerText()) && /inside that project/.test(await start.locator('[data-hint="settings-where"]').innerText()));
await page.locator('[data-action="app-settings"]').click();
await settle(page);

// ------------------------------------------------------ inside a project
await page.locator(".cv-project-open").first().click();
await settle(page);
await page.locator(".cv-nav-item", { hasText: /^Settings$/ }).click();
await settle(page);
await openSettingsSection(page, "folders");
const inSettings = page.locator('[data-region="project-folders"] .cv-folders');
check("the project's Settings has its folders", (await inSettings.count()) === 1);
await inSettings.locator(".cv-folder-row", { hasText: "Configuration backups" }).locator("button", { hasText: "Choose folder" }).click();
await settle(page);
const saved = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "set_setting").at(-1)?.args);
check("choosing a backup folder saves it to this project", saved?.key === "backupFolder" && saved?.projectId === "fs" && saved?.value === "/home/example/corelens-backups", JSON.stringify(saved));
check("and shows it once kept", (await inSettings.innerText()).includes("/home/example/corelens-backups"), (await inSettings.innerText()).slice(0, 200));

// The SFTP server a Cisco sends its configuration to under a backup over
// SNMP is a project's too, and is typed here.
await openSettingsSection(page, "sftp");
const sftp = page.locator('[data-region="snmp-backup"]');
check("Settings names the SFTP server for backups over SNMP", (await sftp.count()) === 1);
check("and says nothing listens on this machine", /Nothing listens on this machine/.test(await sftp.innerText()), (await sftp.innerText()).slice(0, 300));
await sftp.locator('[data-field="sftp-host"]').fill("files.example.net");
await settle(page);
const sftpSaved = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "set_setting" && c.args.key === "sftpHost").at(-1)?.args);
check("the server is saved to this project", sftpSaved?.projectId === "fs" && sftpSaved?.value === "files.example.net", JSON.stringify(sftpSaved));
await sftp.locator('[data-field="sftp-port"]').fill("2222");
await sftp.locator('[data-field="sftp-folder"]').fill("/configs");
await settle(page);
const sftpKeys = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "set_setting" && /^sftp/.test(c.args.key)).map((c) => `${c.args.key}=${c.args.value}`));
check("port and folder are kept as their own settings", sftpKeys.includes("sftpPort=2222") && sftpKeys.includes("sftpFolder=/configs"), JSON.stringify(sftpKeys));
check("the server's login is typed beside it, as its own kind", (await sftp.locator('.cv-cred-override[data-kind="sftp"]').count()) === 1);
check("and that login form has no enable password", (await sftp.locator('.cv-cred-override[data-kind="sftp"]').innerText()).indexOf("Enable") === -1);

// A refused save is said, where it happened.
await openSettingsSection(page, "folders");
await page.evaluate(() => { window.__refuseNext = "The disk said no."; });
await inSettings.locator(".cv-folder-row", { hasText: "Exports" }).locator("button", { hasText: "Choose folder" }).click();
await settle(page);
check("a refused save is said beside the folder, not swallowed",
  /The disk said no\./.test(await inSettings.innerText()), (await inSettings.innerText()).slice(0, 300));
check("and the folder is not shown as chosen", (await inSettings.locator(".cv-folder-row", { hasText: "Exports" }).innerText()).includes("Ask me each time"));

// ------------------------------------------- Backups asks where it can save
// A fresh start: the stub keeps nothing across a reload, so no folder is set.
await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);
await page.locator(".cv-project-open").first().click();
await settle(page);
await page.locator("button", { hasText: "Backups" }).first().click();
await settle(page);
const backups = page.locator(".cv-panel");
check("Backups with no folder offers the chooser itself, not a trip to the start screen",
  (await backups.locator(".cv-folders button", { hasText: "Choose folder" }).count()) >= 1 && !/on the Corelens start screen/.test(await backups.innerText()),
  (await backups.innerText()).slice(0, 300));
await backups.locator(".cv-folders .cv-folder-row", { hasText: "Configuration backups" }).locator("button", { hasText: "Choose folder" }).click();
await settle(page);
check("and once one is chosen there, the backup form appears",
  (await backups.locator(".cv-discover-form").count()) >= 1, (await backups.innerText()).slice(0, 200));

// ------------------------------------ a project created just now
await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);
await page.evaluate(() => window.__cvStore.getState().createProject({ name: "Made just now" }));
await settle(page);
await page.locator(".cv-nav-item", { hasText: /^Settings$/ }).click();
await settle(page);
await openSettingsSection(page, "folders");
const fresh = page.locator('[data-region="project-folders"] .cv-folders');
await fresh.locator(".cv-folder-row", { hasText: "Configuration backups" }).locator("button", { hasText: "Choose folder" }).click();
await settle(page);
const made = await page.evaluate(() => window.__cvStore.getState().meta?.id);
const sent = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "set_setting").at(-1)?.args);
check("in a project created a moment ago, the folder is kept for that project",
  sent?.projectId === made && (await fresh.innerText()).includes("/home/example/corelens-backups") && !/no project is open/.test(await fresh.innerText()),
  JSON.stringify({ made, sent }) + " " + (await fresh.innerText()).slice(0, 200));

await browser.close();
if (failures) {
  console.log(`\n${failures} check(s) failed`);
  process.exit(1);
}
console.log("\nall checks passed");
