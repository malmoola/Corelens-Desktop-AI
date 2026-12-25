// Golden configurations, in the real Backups tab, inspector and Inventory.
//
// The Tauri bridge is stubbed: keeping, scrubbing and judging are Rust and
// are tested in `baseline.rs` and `baselines.rs`. Every call the page makes
// is recorded, so what it asks for is checked exactly, and what came back
// is checked as each place shows it.
//
// Every name, address and line here is invented for the test, and the one
// secret-shaped line is the scrubbed form the backend would send.
//
//     npm run dev            # in another terminal
//     node e2e/baselines.mjs
import { chromium, settle } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const device = (id, label, address, extra = {}) => ({
  id, type: "device", position: { x: 120 + (id === "b" ? 260 : 0), y: 120 },
  data: { label, deviceType: "switch", tags: [], addresses: [{ id: `${id}-a`, label: "Mgmt", address, isPrimary: true }],
    locked: false, maintenance: false, showDetails: true, ...extra },
});

const project = {
  meta: { id: "gold", name: "Gold", customer: "", site: "Example Site", ticket: "", engineer: "",
    description: "", createdAt: NOW, updatedAt: NOW, archived: false },
  documentVersion: 1,
  document: {
    nodes: [
      device("a", "EXAMPLE-SW-A", "192.0.2.11", { role: "Access", vendor: "Cisco", tags: ["floor-2"] }),
      device("b", "Core B", "192.0.2.12", { role: "Core" }),
    ],
    edges: [], probes: [], canvas: {},
  },
};

const F_A = "20260829-090000-running-config-EXAMPLE-SW-A-192.0.2.11.txt";

const VERDICTS = [
  { baselineId: "b1", baselineName: "Access", device: "EXAMPLE-SW-A", address: "192.0.2.11", source: "backup", folder: "EXAMPLE-SW-A", file: F_A,
    taken: "20260829-090000", missing: [{ line: 4, text: "ntp server 192.0.2.123", section: [] }],
    extra: [{ line: 12, text: "transport input telnet ssh", section: ["line vty 0 4"] }], missingCount: 1, extraCount: 1, ignored: 6, truncated: false, secrets: 0, cut: 0 },
  { baselineId: "b2", baselineName: "Every device", device: "EXAMPLE-SW-B", address: "192.0.2.12", source: "collection", folder: null, file: null,
    taken: String(NOW), missing: [], extra: [], missingCount: 0, extraCount: 0, ignored: 2, truncated: false, secrets: 3, cut: 2 },
];

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1700, height: 1200 } });

await page.addInitScript(({ p, verdicts, fileA }) => {
  if (!localStorage.getItem("corelens.projects.v1")) {
    localStorage.setItem("corelens.projects.v1", JSON.stringify({ [p.meta.id]: p }));
  }
  let next = 1;
  window.__cvCalls = [];
  window.__cvBaselines = [
    { id: "b1", name: "Access", groupKind: "role", groupValue: "Access", ignore: ["^snmp-server location "], text: "hostname {{host}}\nntp server 192.0.2.123\n", updatedMs: 1 },
    { id: "b2", name: "Every device", groupKind: "all", groupValue: "", ignore: [], text: "ntp server 192.0.2.123\n", updatedMs: 1 },
  ];
  window.__cvSaveFails = false;
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback() { return next++; },
    invoke(cmd, args) {
      if (cmd === "plugin:event|listen") return Promise.resolve(next++);
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: p.meta.site, ticket: "", engineer: "", description: "",
        created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "load_project") return Promise.resolve({ meta, document_version: p.documentVersion, document: p.document });
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1", backupFolder: "/tmp/corelens-e2e-not-a-real-folder" });
      if (cmd === "vault_status") return Promise.resolve({ exists: false, unlocked: false });
      if (cmd === "list_backup_devices") return Promise.resolve([{ name: "EXAMPLE-SW-A", captures: 1, latest: "20260829-090000", changedAtLatest: null }]);
      if (cmd === "device_capture_history") return Promise.resolve([
        { file: fileA, stamp: "20260829-090000", kind: "running-config", bytes: 2048, previous: null, changed: null },
      ]);
      if (["list_baselines", "save_baseline", "delete_baseline", "baseline_from_capture", "judge_baselines"].includes(cmd)) window.__cvCalls.push({ cmd, args });
      if (cmd === "list_baselines") return Promise.resolve(window.__cvBaselines);
      if (cmd === "judge_baselines") return Promise.resolve(window.__cvBaselines.length ? verdicts : []);
      if (cmd === "baseline_from_capture") return Promise.resolve("hostname EXAMPLE-SW-A\nenable secret 9 <removed-by-corelens>\nntp server 192.0.2.123\n");
      if (cmd === "save_baseline") {
        if (window.__cvSaveFails) return Promise.reject("the ignore pattern `(open` cannot be used: unclosed group");
        const kept = { ...args.baseline, id: args.baseline.id || "b3", updatedMs: 2 };
        window.__cvBaselines = [...window.__cvBaselines.filter((b) => b.id !== kept.id), kept];
        return Promise.resolve(kept);
      }
      if (cmd === "delete_baseline") {
        window.__cvBaselines = window.__cvBaselines.filter((b) => b.id !== args.id);
        return Promise.resolve();
      }
      return Promise.resolve([]);
    },
  };
}, { p: project, verdicts: VERDICTS, fileA: F_A });

page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
const calls = (cmd) => page.evaluate((c) => window.__cvCalls.filter((x) => x.cmd === c), cmd);

await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);
await page.locator(".cv-project-open").first().click();
await settle(page);

// ------------------------------------------------------------ the inspector
await page.evaluate(() => window.__cvStore.getState().select("a", null));
await settle(page);
const golden = page.locator(".cv-inspector .cv-kv-row", { has: page.locator('dt:text-is("Golden configuration")') }).locator("dd");
check("the inspector's Status says how the device stands against its golden configurations",
  (await golden.innerText().catch(() => "")) === "Access: 1 missing, 1 extra", await golden.innerText().catch(() => "no row"));
const firstJudge = (await calls("judge_baselines"))[0];
check("judged with what the diagram says of each device, by name and by address",
  JSON.stringify(firstJudge?.args?.devices?.["EXAMPLE-SW-A"]) === JSON.stringify({ site: "Example Site", role: "Access", vendor: "Cisco", tags: ["floor-2"] }) &&
    firstJudge.args.devices["192.0.2.12"]?.role === "Core" && firstJudge.args.projectId === "gold",
  JSON.stringify(firstJudge?.args));
await page.evaluate(() => window.__cvStore.getState().select("b", null));
await settle(page);
check("a device drawn under another name is found by its address", (await golden.innerText().catch(() => "")) === "Matches Every device", await golden.innerText().catch(() => "no row"));

// ------------------------------------------------------------ the Backups tab
await page.locator("button", { hasText: "Backups" }).first().click();
await settle(page);
const section = page.locator('[data-region="baselines"]');
check("the Backups tab has the golden configurations", (await section.count()) === 1);
check("each is listed with the devices it is for",
  (await section.locator('tr[data-baseline="Access"]').innerText()).includes("Role: Access") &&
    (await section.locator('tr[data-baseline="Access"]').innerText()).includes("1 pattern") &&
    (await section.locator('tr[data-baseline="Every device"]').innerText()).includes("Every device"));
check("opening the tab judges again", (await calls("judge_baselines")).length >= 2, `${(await calls("judge_baselines")).length}`);
check("a summary counts the configurations that differ",
  (await section.locator('[data-region="baseline-summary"]').innerText()).includes("1 of 2 configurations differ"),
  await section.locator('[data-region="baseline-summary"]').innerText());
const rowA = section.locator('.cv-baseline-table tr[data-device="EXAMPLE-SW-A"]');
check("a device that differs says how", (await rowA.getAttribute("data-result")) === "differs" && (await rowA.innerText()).includes("1 missing, 1 extra") && (await rowA.innerText()).includes("Backup"));
check("one that matches says so", (await section.locator('.cv-baseline-table tr[data-device="EXAMPLE-SW-B"]').innerText()).includes("Matches"));
check("and says how many secrets were not compared, where a line had one",
  (await section.locator('.cv-baseline-table tr[data-device="EXAMPLE-SW-B"] [data-region="baseline-secrets"]').innerText().catch(() => "")) === "3 secrets not compared" &&
    (await rowA.locator('[data-region="baseline-secrets"]').count()) === 0);
check("a line of which only the first word was kept is not said to match",
  (await section.locator('.cv-baseline-table tr[data-device="EXAMPLE-SW-B"] [data-region="baseline-cut"]').innerText().catch(() => "")) === "2 lines could not be compared" &&
    (await rowA.locator('[data-region="baseline-cut"]').count()) === 0);
await rowA.locator('[data-action="baseline-lines"]').click();
await settle(page);
const lines = await section.locator('[data-region="baseline-lines"]').innerText().catch(() => "");
check("its lines are shown, missing and extra, each in its stanza",
  lines.includes("- ntp server 192.0.2.123") && lines.includes("+ line vty 0 4 › transport input telnet ssh"), lines);
await section.locator(".cv-check", { hasText: "Only those that differ" }).locator("input").check();
await settle(page);
check("only those that differ, when asked", (await section.locator(".cv-baseline-table tbody tr[data-device]").count()) === 1);

// A backup made into a golden configuration.
await page.locator(".cv-backup-list button", { hasText: "EXAMPLE-SW-A" }).click();
await settle(page);
await page.locator('[data-action="use-as-baseline"]').first().click();
await settle(page);
const from = (await calls("baseline_from_capture")).at(-1);
check("a backup is read, scrubbed, by its device and file", from?.args?.device === "EXAMPLE-SW-A" && from.args.filename === F_A, JSON.stringify(from?.args));
const form = section.locator('[data-region="baseline-form"]');
check("and opens as a new golden configuration for that device",
  (await form.getByLabel("Name", { exact: true }).inputValue()) === "EXAMPLE-SW-A" && (await form.getByLabel("For", { exact: true }).inputValue()) === "device" &&
    (await form.getByLabel("Configuration", { exact: true }).inputValue()).includes("<removed-by-corelens>"));
{
  const gaps = (await form.locator(".cv-field").evaluateAll((els) => els.map((e) => {
    const held = [...e.children].filter((c) => c.tagName !== "DATALIST").map((c) => c.getBoundingClientRect());
    return { name: e.firstElementChild.textContent, empty: Math.round(e.getBoundingClientRect().bottom - Math.max(...held.map((r) => r.bottom))) };
  }).filter((x) => x.empty > 4)));
  check("the form's fields follow one another, with no empty panel under any", gaps.length === 0, JSON.stringify(gaps));
}
await form.getByLabel("Name", { exact: true }).fill("Access floor 2");
await form.getByLabel("For", { exact: true }).selectOption("tag");
check("a tag is offered from the diagram", (await page.locator("#cv-baseline-choices option").evaluateAll((os) => os.map((o) => o.value))).includes("floor-2"));
await form.getByLabel("Tag", { exact: true }).fill("floor-2");
await form.getByLabel("Lines to ignore", { exact: true }).fill("^snmp-server location \n\n^banner ");
const text = await form.getByLabel("Configuration", { exact: true }).inputValue();
await form.getByLabel("Configuration", { exact: true }).fill(text.replace("hostname EXAMPLE-SW-A", "hostname {{host}}"));
await form.locator('[data-action="save-baseline"]').click();
await settle(page);
const saved = (await calls("save_baseline")).at(-1)?.args;
check("Save sends the golden configuration as the form has it",
  saved?.baseline?.name === "Access floor 2" && saved.baseline.groupKind === "tag" && saved.baseline.groupValue === "floor-2" &&
    JSON.stringify(saved.baseline.ignore) === JSON.stringify(["^snmp-server location", "^banner"]) && saved.baseline.text.startsWith("hostname {{host}}") &&
    saved.baseline.id === undefined && saved.projectId === "gold",
  JSON.stringify(saved));
check("the form closes and the list has it", (await form.count()) === 0 && (await section.locator('tr[data-baseline="Access floor 2"]').count()) === 1);

// Editing one: its id goes with it; a refusal is shown as said.
await section.locator('tr[data-baseline="Access floor 2"] [data-action="edit-baseline"]').click();
await settle(page);
await page.evaluate(() => { window.__cvSaveFails = true; });
await form.locator('[data-action="save-baseline"]').click();
await settle(page);
check("a refusal is shown with its reason, and the form stays", (await section.locator(".cv-discover-problem").innerText().catch(() => "")).includes("cannot be used") && (await form.count()) === 1);
check("an edit is sent under its own id", (await calls("save_baseline")).at(-1)?.args?.baseline?.id === "b3");
await page.evaluate(() => { window.__cvSaveFails = false; });
await form.getByRole("button", { name: "Cancel" }).click();
await settle(page);

// Deleting one asks first.
const judgedBefore = (await calls("judge_baselines")).length;
await section.locator('tr[data-baseline="Access floor 2"] [data-action="delete-baseline"]').click();
await settle(page);
check("Delete asks first, nothing deleted yet", (await calls("delete_baseline")).length === 0);
await section.locator('tr[data-baseline="Access floor 2"] [data-action="confirm-delete-baseline"]').click();
await settle(page);
check("and deletes it when confirmed", (await calls("delete_baseline")).at(-1)?.args?.id === "b3" && (await section.locator('tr[data-baseline="Access floor 2"]').count()) === 0);
check("and judges again", (await calls("judge_baselines")).length > judgedBefore);

// ------------------------------------------------------------ the Inventory
await page.locator(".cv-nav-item", { hasText: /^Inventory$/ }).click();
await settle(page);
const inv = page.locator('[data-region="inventory"]');
const heads = await inv.locator(".cv-inventory-table thead th").allInnerTexts();
check("the Inventory has a golden configuration column", heads.map((h) => h.trim()).includes("Golden configuration"), heads.join(" | "));
const cell = inv.locator('tr[data-node="a"] td[data-baseline]');
check("with each device's verdict in it", (await cell.getAttribute("data-baseline")) === "differs" && (await cell.innerText()) === "Access: 1 missing, 1 extra", await cell.innerText().catch(() => "no cell"));
await inv.locator(".cv-inventory-filter").fill("golden:differs");
await settle(page);
check("and the filter takes golden:", JSON.stringify(await inv.locator(".cv-inventory-table tbody tr td:first-child").allInnerTexts()) === JSON.stringify(["EXAMPLE-SW-A"]));

await browser.close();
console.log(failures === 0 ? "\nall checks passed" : `\n${failures} check(s) failed`);
process.exit(failures === 0 ? 0 : 1);
