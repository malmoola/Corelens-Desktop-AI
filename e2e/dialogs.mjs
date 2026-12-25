// Every dialog closes on Escape and shows its buttons without scrolling.
//
// Each dialog the start screen, Help, About and the diagram open is opened
// on a window of 1440 x 900 and of 1280 x 800. Its buttons must be in
// sight, each one the thing found at its own centre, and Escape must close
// it, also after a click on the dialog's text has taken the focus away
// from its fields. The backend is a stub; invented names only.
//
//     npm run dev
//     node e2e/dialogs.mjs
import { chromium, settle } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const node = (id, label, x, y) => ({
  id, type: "device", position: { x, y }, width: 76, height: 76,
  data: { label, deviceType: "core-switch", tags: [], addresses: [{ id: `${id}-a`, label: "Mgmt", address: "192.0.2.10", isPrimary: true }] },
});
const doc = {
  activePageId: "pg1", probes: [],
  pages: [{ id: "pg1", name: "Page 1", canvas: { gridEnabled: true, snapEnabled: true, minimap: false, nodeStyle: "glyph" },
    nodes: [node("n1", "CORE-A", 120, 120), node("n2", "CORE-B", 420, 120)], edges: [] }],
};

const stub = ({ now, doc }) => {
  const meta = (id, name) => ({ id, name, customer: "Example Corp", site: "Example site", ticket: "", engineer: "", description: "", created_at: now, updated_at: now, archived: false });
  const db = {
    projects: [meta("p1", "Example lab"), meta("p2", "Example branch")],
    workspaces: [{ id: "w1", name: "Example Corp A", createdMs: now, unassigned: false }],
    placement: { p1: "unassigned", p2: "w1" },
    folders: [{ id: "f1", name: "Example folder", parentId: null }],
    folderPlacement: {},
  };
  let next = 1;
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback() { return next++; },
    invoke(cmd, args = {}) {
      if (cmd === "plugin:event|listen") return Promise.resolve(next++);
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1", lastSeenVersion: "2.32.0" });
      if (cmd === "app_info") return Promise.resolve({ version: "2.32.0", dataDir: "/tmp/example", platform: "linux" });
      if (cmd === "list_projects") return Promise.resolve(db.projects);
      if (cmd === "load_project") {
        const m = db.projects.find((p) => p.id === args.id);
        return Promise.resolve(m ? { meta: m, document_version: 1, document: doc } : null);
      }
      if (cmd === "list_project_folders") return Promise.resolve({ folders: db.folders, placement: db.folderPlacement });
      if (cmd === "list_workspaces") return Promise.resolve({ workspaces: [{ id: "unassigned", name: "Unassigned", createdMs: 0, unassigned: true }, ...db.workspaces], placement: db.placement });
      if (cmd === "get_workspace_settings") return Promise.resolve({});
      if (cmd === "workspace_login_count") return Promise.resolve(0);
      if (cmd === "vault_status") return Promise.resolve({ exists: false, unlocked: false, credentials: 0, minimumPassphrase: 12 });
      if (cmd === "diagnostic_bundle_preview") return new Promise(() => {});
      if (cmd === "problem_report_preview") return new Promise(() => {});
      return Promise.resolve([]);
    },
  };
};

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
page.setDefaultTimeout(15000);
page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
await page.addInitScript(stub, { now: NOW, doc });
await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);

/** The dialog drawn on top, as a handle, or null. */
const topDialog = async () => {
  const handle = await page.evaluateHandle(() => {
    const shown = [...document.querySelectorAll('[role="dialog"]')].filter((d) => d.getClientRects().length > 0);
    return shown[shown.length - 1] ?? null;
  });
  return handle.asElement();
};

/** Which of a dialog's buttons cannot be seen: not in the window, or not
 *  what is drawn at its own centre (cut off by the dialog's scroll, or
 *  under something). */
const hiddenButtons = (dialog) => dialog.evaluate((d) => {
  const row = d.querySelector(".cv-modal-actions:last-of-type") ?? d;
  const buttons = [...row.querySelectorAll("button")].filter((b) => b.getClientRects().length > 0);
  return buttons.filter((b) => {
    const r = b.getBoundingClientRect();
    if (r.top < 0 || r.left < 0 || r.bottom > window.innerHeight || r.right > window.innerWidth) return true;
    const hit = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
    return !(hit && (hit === b || b.contains(hit)));
  }).map((b) => b.textContent.trim());
});

/** Opens one dialog, looks at its buttons, takes the focus off its fields
 *  and presses Escape. */
const sweep = async (name, open, size) => {
  await open();
  await settle(page);
  const dialog = await topDialog();
  if (!dialog) { check(`${name} opens (${size})`, false); return; }
  const label = await dialog.getAttribute("aria-label");
  const hidden = await hiddenButtons(dialog);
  check(`${name}: its buttons are in sight without scrolling (${size})`, hidden.length === 0, JSON.stringify(hidden));
  // A click on its own heading or text: the focus leaves its fields.
  const heading = await dialog.$("h2, h3, p");
  if (heading) await heading.click({ position: { x: 2, y: 2 } });
  await page.keyboard.press("Escape");
  await settle(page);
  const still = await page.evaluate((label) => [...document.querySelectorAll('[role="dialog"]')]
    .some((d) => d.getClientRects().length > 0 && d.getAttribute("aria-label") === label), label);
  check(`${name}: Escape closes it (${size})`, !still, String(label));
  if (still) {
    // Closed by its own button, so the sweep goes on to the next one.
    await page.evaluate((label) => {
      const d = [...document.querySelectorAll('[role="dialog"]')].find((x) => x.getAttribute("aria-label") === label);
      const way = [...(d?.querySelectorAll("button") ?? [])].find((b) => /^(Cancel|Close|Not now|Keep it)$/.test(b.textContent.trim()));
      way?.click();
    }, label);
    await settle(page);
  }
};

const startScreen = async () => {
  if (await page.locator('[data-region="projects"]').count()) return;
  await page.evaluate(() => window.__cvStore.getState().closeProject());
  await settle(page);
};
const openProject = async () => {
  if (await page.locator(".react-flow__pane").count()) return;
  await page.locator('[data-project="p1"] .cv-project-open').click();
  await settle(page);
};
const more = async (label) => {
  await page.locator(".cv-more > summary").click();
  await page.locator(".cv-more .cv-dropdown-menu button", { hasText: label }).click();
};
const help = async () => {
  if (!(await page.locator('.cv-helpscreen').count())) await page.locator(".cv-btn-help").click();
  await settle(page);
};

for (const [w, h] of [[1440, 900], [1280, 800]]) {
  const size = `${w}x${h}`;
  await page.setViewportSize({ width: w, height: h });
  await startScreen();

  await sweep("Create project", () => page.locator("button", { hasText: /^Create project$/ }).first().click(), size);
  await sweep("New workspace", () => page.locator('[data-action="workspace-new"]').click(), size);
  await sweep("Delete a project", () => page.locator('[data-project="p1"] button', { hasText: /^Delete$/ }).click(), size);
  await sweep("Delete a folder", () => page.locator('[data-folder="f1"] button', { hasText: "Delete folder" }).click(), size);
  await sweep("Move to a workspace", () => page.locator('[data-project="p1"] select[data-field="workspace-move"]').selectOption({ label: "Example Corp A" }), size);
  await sweep("Delete a workspace", () => page.locator('[data-workspace="w1"] [data-action="workspace-delete"]').click(), size);

  await openProject();
  await sweep("About", () => more("About"), size);
  await sweep("What's new, from About", async () => {
    await more("About");
    await settle(page);
    await page.locator('[role="dialog"] [data-action="release-notes"]').click();
  }, size);
  // About is still open under it; it closes on the next Escape.
  await sweep("About, after the release notes over it closed", async () => {}, size);
  await sweep("What's new, from Help", async () => { await help(); await page.locator('.cv-helpscreen [data-action="release-notes"]').click(); }, size);
  await sweep("Diagnostic bundle", async () => { await help(); await page.locator('.cv-helpscreen [data-action="export-diagnostic-bundle"]').click(); }, size);
  await sweep("Problem report", async () => { await help(); await page.locator('.cv-helpscreen [data-action="make-problem-report"]').click(); }, size);
  check(`Escape on a dialog over Help closes the dialog, not Help (${size})`, (await page.locator(".cv-helpscreen").count()) === 1);
  // The next Escape is Help's own, back to the diagram.
  await page.keyboard.press("Escape");
  await settle(page);
  check(`and the next Escape leaves Help (${size})`, (await page.locator(".cv-helpscreen").count()) === 0,
    await page.evaluate(() => `${document.activeElement?.tagName}.${document.activeElement?.className} ${[...document.querySelectorAll('.cv-modal, [role="dialog"], details[open]')].map((e) => e.outerHTML.slice(0, 120)).join(" | ")}`));
  await sweep("PDF report", async () => {
    const menu = page.locator(".cv-dropdown").filter({ has: page.locator("summary", { hasText: "Export" }) });
    await menu.locator("summary").click();
    const group = menu.locator('[data-group="reports"] .cv-dropdown-section');
    if ((await group.getAttribute("aria-expanded")) !== "true") await group.click();
    await menu.locator("button", { hasText: "Report as PDF…" }).click();
  }, size);
}

await browser.close();
if (failures) {
  console.log(`\n${failures} check(s) failed`);
  process.exit(1);
}
console.log("\nall checks passed");
