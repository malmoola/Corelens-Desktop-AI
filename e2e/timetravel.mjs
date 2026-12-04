// Two collection runs compared, table by table: the facts the backend
// returns beside the device, link and route changes, grouped by device
// and then table with each column before and after, and the same facts
// in the Markdown and CSV exports. Stubbed backend. Invented names and
// documentation addresses.
import { chromium } from "playwright";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const project = {
  meta: { id: "timetravel", name: "Time travel", customer: "", site: "", ticket: "", engineer: "", description: "", createdAt: NOW, updatedAt: NOW, archived: false },
  documentVersion: 1,
  document: { nodes: [], edges: [], probes: [], canvas: {} },
};
const runs = [
  { id: "col-1", projectId: "timetravel", seed: "192.0.2.10", startedMs: NOW, finishedMs: NOW + 9000, status: "finished", planOnly: false, diagnosticDir: null, source: "live", devices: 2 },
  { id: "col-0", projectId: "timetravel", seed: "192.0.2.10", startedMs: NOW - 86400000, finishedMs: NOW - 86391000, status: "finished", planOnly: false, diagnosticDir: null, source: "live", devices: 2 },
];
const detail = { run: runs[0], devices: [], log: [], tables: [] };
// What collection_diff answers for col-0 → col-1: one link gone and,
// underneath it, the trunk that stopped carrying VLAN 30.
const runDiff = {
  changes: [
    { kind: "link", change: "lost", subject: "SW-A Po13 — SW-B Po13", before: "cdp, confidence 1.0", after: "" },
  ],
  counts: [
    { kind: "device", new: 0, lost: 0, changed: 0 }, { kind: "link", new: 0, lost: 1, changed: 0 }, { kind: "neighbor", new: 0, lost: 0, changed: 0 },
    { kind: "routing_neighbor", new: 0, lost: 0, changed: 0 }, { kind: "route", new: 0, lost: 0, changed: 0 }, { kind: "overlay", new: 0, lost: 0, changed: 0 },
  ],
  facts: [
    { device: "SW-B", table: "interface", key: "Gi1/0/3", change: "changed", columns: [{ column: "oper", before: "up", after: "down" }] },
    { device: "SW-A", table: "trunk", key: "Po13", change: "changed", columns: [{ column: "allowed_vlans", before: "10,20,30,99", after: "10,20,99" }] },
    { device: "SW-A", table: "arp", key: "192.0.2.50", change: "lost", columns: [{ column: "mac", before: "0000.5e00.5301", after: "" }, { column: "interface", before: "Vlan30", after: "" }] },
  ],
};

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1600, height: 1000 } });
const advanced = async () => {
  const d = page.locator("details.cv-discover-advanced");
  if (!(await d.evaluate((el) => el.open))) { await d.locator("summary").click(); await page.waitForTimeout(200); }
};
await page.addInitScript(({ p, r, d, rd }) => {
  const callbacks = {};
  let next = 1;
  window.__calls = [];
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback(cb) { const id = next++; callbacks[id] = cb; return id; },
    invoke(cmd, args = {}) {
      window.__calls.push({ cmd, args });
      if (cmd === "plugin:event|listen") return Promise.resolve(next++);
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "load_project") return Promise.resolve({ meta, document_version: p.documentVersion, document: p.document });
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1" });
      if (cmd === "list_collection_runs") return Promise.resolve(r);
      if (cmd === "collection_run") return Promise.resolve(d);
      if (cmd === "collection_diff") return Promise.resolve(rd);
      if (cmd === "pick_export_target") return Promise.resolve({ token: "t-diff", path: `/tmp/${args.filename}` });
      return Promise.resolve([]);
    },
  };
}, { p: project, r: runs, d: detail, rd: runDiff });

page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
await page.goto(URL, { waitUntil: "networkidle" });
await page.locator(".cv-project-open").first().click();
await page.waitForTimeout(900);
await page.locator(".cv-panel .cv-tabs button", { hasText: "Discover devices" }).click();
await advanced();
await page.waitForSelector('[data-region="collect"]');
const region = page.locator('[data-region="collect"]');
await region.locator('[data-region="collect-runs"] select').selectOption("col-1");
const diff = region.locator('[data-region="collect-diff"]');
await diff.waitFor();
await diff.locator("select").selectOption("col-0");
await diff.getByRole("button", { name: "Compare" }).click();
await page.waitForSelector('[data-region="collect-diff-facts"]');

const counts = (await diff.locator('[data-region="collect-diff-counts"]').textContent()) ?? "";
check("the counts add the table facts and the devices they are on", counts.includes("link: 0 new, 1 gone") && counts.includes("3 table facts on 2 devices"), counts);

const facts = diff.locator('[data-region="collect-diff-facts"]');
const groups = facts.locator("details");
check("the facts are grouped by device, in order", (await groups.count()) === 2 && (await groups.nth(0).getAttribute("data-device")) === "SW-A" && (await groups.nth(1).getAttribute("data-device")) === "SW-B");
check("a device's summary counts its facts and tables", ((await groups.nth(0).locator("summary").textContent()) ?? "").includes("SW-A: 2 facts in 2 tables"));
check("a device's table is not drawn until it is opened", (await groups.nth(0).locator("table").count()) === 0);

await groups.nth(0).locator("summary").click();
const rows = groups.nth(0).locator("tbody tr");
await rows.first().waitFor();
check("within a device, by table: arp before trunk", (await rows.nth(0).getAttribute("data-table")) === "arp" && (await rows.nth(2).getAttribute("data-table")) === "trunk");
const trunk = rows.nth(2);
const trunkText = (await trunk.textContent()) ?? "";
const trunkCells = (await trunk.locator("td").allTextContents()).map((c) => c.trim());
check("the changed trunk fact shows its key, its column, and both sides, each in its own cell",
  JSON.stringify(trunkCells) === JSON.stringify(["trunk", "Po13", "trunk fact changed", "allowed_vlans", "10,20,30,99", "10,20,99"]), `${trunkText} ${JSON.stringify(trunkCells)}`);
check("a fact that went is marked, one column a line", ((await rows.nth(0).getAttribute("class")) ?? "").includes("is-warning") && ((await rows.nth(1).textContent()) ?? "").includes("Vlan30"));

const exported = async (label) => {
  await diff.getByRole("button", { name: label }).click();
  await page.waitForTimeout(250);
  const saved = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "save_export").at(-1)?.args ?? null);
  return saved ? Buffer.from(saved.contentsB64, "base64").toString("utf8") : "";
};
const md = await exported("Export markdown");
check("the Markdown export carries the facts by device, with table, key and column",
  md.includes("## Facts by device and table") && md.includes("### SW-A") && md.includes("| trunk | Po13 | trunk fact changed | allowed_vlans | 10,20,30,99 | 10,20,99 |"), md.slice(0, 400));
const csv = await exported("Export CSV");
check("the CSV export carries device, table, key and column",
  csv.startsWith("What,Change,First,Second,Device,Table,Key,Column") && csv.includes('SW-A trunk Po13,trunk fact changed,"10,20,30,99","10,20,99",SW-A,trunk,Po13,allowed_vlans'), csv.slice(0, 400));

await browser.close();
console.log(failures ? `\n${failures} failed` : "\nall passed");
process.exit(failures ? 1 : 0);
