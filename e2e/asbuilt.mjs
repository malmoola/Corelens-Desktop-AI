// The as-built report, driven through the real app with the Tauri bridge
// stubbed: the template, the collection run it is read from, the run's
// topology stamped with when it was collected, every row cited, a summary
// written by a model that goes in only once ticked as read, and the
// workbook's tables of the run with their source.
// Invented names, documentation addresses.
//
//     npm run dev            # in another terminal
//     node e2e/asbuilt.mjs
import { chromium, settle } from "./harness.mjs";
import { walkKeyboard, stayedInside } from "./kept-keyboard.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;
const STARTED = Date.UTC(2026, 10, 30, 9, 0, 0);
const FINISHED = Date.UTC(2026, 10, 30, 9, 4, 30);

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

// The drawing holds one device the run never saw: an as-built's inventory
// is the run's, so it must not appear there.
const project = {
  meta: { id: "asbuilt", name: "As-built lab", createdAt: NOW, updatedAt: NOW },
  documentVersion: 1,
  document: {
    activePageId: "p1",
    probes: [],
    pages: [{ id: "p1", name: "Drawn", canvas: { gridEnabled: true, snapEnabled: true, minimap: false, nodeStyle: "glyph" },
      nodes: [{ id: "d", type: "device", position: { x: 0, y: 0 }, width: 76, height: 76,
        data: { label: "DRAWN-ONLY-SW", deviceType: "access-switch", tags: [], locked: false, maintenance: false, showDetails: true, serial: "DRAWN-SERIAL" } }],
      edges: [] }],
  },
};

// Two runs that collected, and three that are not offered: a dry run, one
// still running and one that reached no device.
const runs = [
  { id: "col-9", projectId: "asbuilt", seed: "192.0.2.10", startedMs: STARTED + 7200000, finishedMs: null, status: "running", planOnly: false, diagnosticDir: null, source: "live", devices: 1 },
  { id: "col-10", projectId: "asbuilt", seed: "192.0.2.10", startedMs: STARTED + 5400000, finishedMs: STARTED + 5460000, status: "finished", planOnly: false, diagnosticDir: null, source: "live", devices: 0 },
  { id: "col-6", projectId: "asbuilt", seed: "192.0.2.10", startedMs: STARTED - 86400000, finishedMs: STARTED - 86000000, status: "finished", planOnly: false, diagnosticDir: null, source: "live", devices: 2 },
  { id: "col-8", projectId: "asbuilt", seed: "192.0.2.10", startedMs: STARTED + 3600000, finishedMs: null, status: "finished", planOnly: true, diagnosticDir: null, source: "live", devices: 0 },
  { id: "col-7", projectId: "asbuilt", seed: "192.0.2.10", startedMs: STARTED, finishedMs: FINISHED, status: "finished", planOnly: false, diagnosticDir: null, source: "live", devices: 2 },
];

const cite = (run, device, seq, table, h12, command) => ({ run, runSource: "live", device, table, command, seq, at: STARTED + seq * 1000, atKind: "reply", handle: `ev:${run}/${device}/${seq}/${table}/${h12}` });
const utc = (ms) => `${new Date(ms).toISOString().slice(0, 19).replace("T", " ")} UTC`;
const asBuilt = (run) => {
  const version = cite(run, "dev-a", 1, "device", "aaaaaaaaaaa1", "show version");
  const addr = cite(run, "dev-a", 2, "ip_address", "aaaaaaaaaaa2", "show ip interface brief");
  const acl = cite(run, "dev-a", 3, "acl", "aaaaaaaaaaa3", "show access-lists");
  return {
    run: { id: run, source: "live", seed: "192.0.2.10", startedMs: run === "col-6" ? STARTED - 86400000 : STARTED, finishedMs: FINISHED, status: "finished", atKind: "reply" },
    parts: [
      { key: "inventory", group: "inventory", title: "Inventory", device: null, columns: ["Device", "Hostname", "Vendor", "Model", "Serial", "OS version", "Management IP", "Role", "Platform"],
        rows: [{ cells: ["EDGE-SW1", "EDGE-SW1", "Cisco", "C9200L", "FAKE0000001", "17.9.4", "192.0.2.10", "access", "cisco_ios"], cites: [version] }], gaps: [], withheld: false },
      { key: "membership", group: "inventory", title: "HA and stack membership", device: null, columns: ["Device", "Kind", "Member", "Role", "Model", "Serial", "Peer link"],
        rows: [], gaps: [{ device: "EDGE-SW1", table: "ha_pair", coverage: { state: "ranEmpty", command: "show switch", at: STARTED + 4000, atKind: "reply" } }], withheld: false },
      { key: "addresses:dev-a", group: "addressing", title: "Addresses: EDGE-SW1", device: "EDGE-SW1", columns: ["Interface", "Address", "VRF", "Kind", "Description"],
        rows: [{ cells: ["Vlan10", "192.0.2.1/24", "default", "primary", "users"], cites: [addr] }], gaps: [], withheld: false },
      { key: "addresses:dev-b", group: "addressing", title: "Addresses: EDGE-SW2", device: "EDGE-SW2", columns: ["Interface", "Address", "VRF", "Kind", "Description"],
        rows: [], gaps: [], withheld: true },
      { key: "vrfs", group: "addressing", title: "VRFs", device: null, columns: ["Device", "VRF", "RD", "Import", "Export", "Interfaces"],
        rows: [], gaps: [{ device: "EDGE-SW1", table: "vrf", coverage: { state: "notPlanned" } }], withheld: false },
      { key: "configuration:dev-a", group: "configuration", title: "Configuration: EDGE-SW1", device: "EDGE-SW1", columns: ["Item", "Detail"],
        rows: [{ cells: ["Access lists", "3 rules in 1 list"], cites: [acl, version] }],
        gaps: [{ device: "EDGE-SW1", table: "route", coverage: { state: "failed", command: "show ip route", status: "timeout", error: "no prompt after 30 s" } }], withheld: false },
      { key: "citations", group: "citations", title: "Citations", device: null, columns: ["Device", "Command", "Log line", "When"],
        rows: [version, addr, acl].map((c) => ({ cells: ["EDGE-SW1", c.command, String(c.seq), utc(c.at)], cites: [c] })), gaps: [], withheld: false },
    ],
    totals: { devices: 2, reached: 2, addresses: 1, subnets: 1, conflicts: 0, gaps: 3, withheld: 1 },
  };
};

// What collection_topology answers: the run's two switches and the cable
// between them, seen from both ends.
const neighbor = (id, ip, local, remote) => ({ deviceId: id, shortName: id, addresses: [{ ip, interface: null, isManagement: true }], localInterface: local, remoteInterface: remote, platform: null, capabilities: [], version: null, class: "switch", discoveredBy: "cdp", serial: null, chassisId: null, vendor: null });
const device = (name, ip, n) => ({ hostname: name, address: ip, addresses: [{ ip, interface: null, isManagement: true }], probeTarget: ip, class: "switch", platform: null, serial: null, version: null, neighbors: [n], hops: 0, reachedBy: "ssh", attached: [], portChannels: [], defaultNextHop: null, stack: null, routes: [], dnsName: null, evidence: {} });
const topology = {
  crawlRunId: "topo-col-7",
  devices: [device("EDGE-SW1", "192.0.2.10", neighbor("EDGE-SW2", "192.0.2.11", "Gi1/0/1", "Gi1/0/2")), device("EDGE-SW2", "192.0.2.11", neighbor("EDGE-SW1", "192.0.2.10", "Gi1/0/2", "Gi1/0/1"))],
  notVisited: [],
  graph: { nodes: [], links: [], l3: [], overlays: [], endpoints: [], findings: [] },
};

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1600, height: 1000 } });
await page.addInitScript(() => { window.__cvExportGroupsOpen = true; });
await page.addInitScript(({ p, runs, built, samples }) => {
  const callbacks = {};
  let next = 1;
  window.__calls = [];
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback(cb) { const id = next++; callbacks[id] = cb; return id; },
    invoke(cmd, args) {
      if (cmd === "plugin:event|listen") return Promise.resolve(next++);
      window.__calls.push({ cmd, args });
      const meta = { id: p.meta.id, name: p.meta.name, customer: "Example Co", site: "HQ", ticket: "", engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "load_project") return Promise.resolve({ meta, document_version: p.documentVersion, document: p.document });
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1" });
      if (cmd === "vault_status") return Promise.resolve({ exists: true, unlocked: true, credentials: 0, minimumPassphrase: 12 });
      if (cmd === "list_collection_runs") return Promise.resolve(runs);
      if (cmd === "asbuilt_data" && window.__asbuiltFails) return Promise.reject(new Error("That collection run no longer exists."));
      if (cmd === "asbuilt_data") return samples[args.runId] ? Promise.resolve(samples[args.runId]) : Promise.reject(new Error("That collection run no longer exists."));
      if (cmd === "asbuilt_summary" && window.__summaryFails) return Promise.reject(new Error("AI chat in Corelens is off. Switch it on in Settings → AI first."));
      if (cmd === "asbuilt_summary" && window.__summarySlow) {
        const h = `ev:${args.runId}/dev-a/3/acl/aaaaaaaaaaa3`;
        // Held until the harness lets the answer go.
        return new Promise((resolve) => { window.__releaseSummary = () => resolve({ runId: args.runId, model: "Ollama qwen3", sentences: [{ text: `EDGE-SW1 holds 1 list [${h}].`, handles: [h] }], dropped: 0, withheldFacts: 1, leftOutFacts: 40 }); });
      }
      if (cmd === "asbuilt_summary") {
        const h = `ev:${args.runId}/dev-a/3/acl/aaaaaaaaaaa3`;
        return Promise.resolve({ runId: args.runId, model: "Ollama qwen3", sentences: [{ text: `EDGE-SW1 holds 3 rules in 1 list [${h}].`, handles: [h] }], dropped: 2, withheldFacts: 0, leftOutFacts: 0 });
      }
      if (cmd === "collection_topology") return Promise.resolve(built);
      if (cmd === "diagram_pdf_pages") return Promise.resolve([37, 80, 68, 70]);
      if (cmd === "pick_export_target") return Promise.resolve({ token: `t-${next++}`, path: `/tmp/${args.filename}` });
      if (cmd === "save_export") return Promise.resolve(null);
      return Promise.resolve([]);
    },
  };
}, { p: project, runs, built: topology, samples: { "col-7": asBuilt("col-7"), "col-6": asBuilt("col-6") } });
page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);
await page.locator(".cv-project-open").first().click();
await settle(page);
const calls = (cmd) => page.evaluate((cmd) => window.__calls.filter((c) => c.cmd === cmd), cmd);
const plain = (svg) => svg.replace(/<[^>]+>/g, " ").replace(/&amp;/g, "&").replace(/\s+/g, " ");

const menu = page.locator(".cv-dropdown").filter({ has: page.locator("summary", { hasText: "Export" }) });
const openDialog = async () => {
  if (!(await menu.evaluate((d) => d.open))) await menu.locator("summary").click();
  await menu.locator("button", { hasText: "Report as PDF…" }).click();
  await settle(page);
};
await openDialog();
const dialog = page.getByRole("dialog", { name: "PDF report" });
const runChoice = dialog.getByRole("combobox");
check("the run is not asked for while no as-built section is ticked", (await runChoice.count()) === 0);
await dialog.getByLabel(/^As-built/).check();
check("the as-built template ticks addressing, the configuration summary and citations",
  (await dialog.getByLabel("Addressing").isChecked()) && (await dialog.getByLabel("Configuration summary").isChecked()) && (await dialog.getByLabel("Citations").isChecked()) && !(await dialog.getByLabel("Port inventory").isChecked()));
check("and asks which collection run, the newest that collected chosen", (await runChoice.count()) === 1 && (await runChoice.inputValue()) === "col-7");
const offered = await runChoice.locator("option").evaluateAll((os) => os.map((o) => o.value));
check("a dry run, a run still going and a run that reached nothing are not offered", JSON.stringify(offered) === JSON.stringify(["col-7", "col-6"]), JSON.stringify(offered));
check("each run is named with how and when it was collected", /^2026-11-30 09:00:00 UTC: collected live from 192\.0\.2\.10, 2 devices$/.test(await runChoice.locator("option").first().innerText()));
{
  const walked = await walkKeyboard(page, ".cv-report-dialog");
  check("Tab and Shift+Tab stay inside the dialog with the run's choice in it", stayedInside(walked), JSON.stringify(walked));
}
await dialog.getByRole("button", { name: "Make the PDF" }).click();
await settle(page);
check("the as-built is read from the chosen run", (await calls("asbuilt_data")).at(-1)?.args.runId === "col-7");
check("and its diagram from the run's topology", (await calls("collection_topology")).at(-1)?.args.runId === "col-7");
const svgs = (await calls("diagram_pdf_pages")).at(-1)?.args.svgs ?? [];
const pages = svgs.map(plain);
const all = pages.join("\n");
check("the report is made as pages of one PDF", svgs.length >= 6 && svgs.every((s) => s.includes('width="595" height="842"')), `${svgs.length} pages`);
check("with the as-built's title page naming the run", /AS-BUILT/.test(pages[0] ?? "") && /Collection run 2026-11-30 09:00:00 UTC/.test(pages[0] ?? "") && !/col-7/.test(pages[0] ?? ""));
const drawing = pages.find((s) => s.includes("Diagram — Collection run of 2026-11-30 09:00:00 UTC")) ?? "";
check("the diagram is the run's topology, stamped with when it was collected", /As collected at 2026-11-30 09:04:30 UTC/.test(drawing) && drawing.includes("EDGE-SW1") && drawing.includes("EDGE-SW2") && !drawing.includes("DRAWN-ONLY-SW"), drawing.slice(0, 400));
check("and the drawn pages are not", !all.includes("Diagram — Drawn"));
const inventory = pages.find((s) => / Device inventory /.test(s) && s.includes("Inventory")) ?? "";
check("the inventory is the run's, each row cited", inventory.includes("FAKE0000001") && !inventory.includes("DRAWN-ONLY-SW") && / Cited /.test(inventory), inventory.slice(0, 500));
check("an empty table says what found nothing and when", /None found by show switch at 2026-11-30 09:00:04 UTC/.test(inventory));
const addressing = pages.filter((s) => / Addressing /.test(s)).join(" ");
check("addressing per device, with a withheld part as a line and a not-collected table as such",
  addressing.includes("192.0.2.1/24") && addressing.includes("withheld: Addresses: EDGE-SW2 held something that looks like a secret") && /Not collected in this run\./.test(addressing), addressing.slice(0, 600));
const config = pages.filter((s) => / Configuration summary /.test(s)).join(" ");
check("the configuration summary cites every fact a count rests on, and says why routes are missing", config.includes("3 rules in 1 list") && config.includes("1, 3") && config.includes("show ip route failed (timeout): no prompt after 30 s"), config.slice(0, 600));
const cited = svgs.filter((s) => s.includes(">Citations<") && s.includes(">Evidence handle<"));
check("the citations give each fact's command, log line, time and handle",
  cited.length > 0 && cited.map(plain).join(" ").includes("show access-lists") && cited.map(plain).join(" ").includes("2026-11-30 09:00:03 UTC") && cited.map((s) => plain(s).replace(/ /g, "")).join("").includes("ev:col-7/dev-a/3/acl/aaaaaaaaaaa3"));
check("and say whose clock the times are and that no model wrote it", /Corelens.s clock when the device.s reply arrived/.test(all) && /No device was asked and no model wrote any of it/.test(all));
const picked = (await calls("pick_export_target")).at(-1)?.args ?? {};
check("saved under the template's name", picked.filename === "as-built-lab-asbuilt-report.pdf", JSON.stringify(picked));
check("and the dialog closes", (await dialog.count()) === 0);

// Another run, chosen by hand.
await openDialog();
await dialog.getByLabel(/^As-built/).check();
await runChoice.selectOption("col-6");
await dialog.getByRole("button", { name: "Make the PDF" }).click();
await settle(page);
check("the run chosen by hand is the one read", (await calls("asbuilt_data")).at(-1)?.args.runId === "col-6");
check("and named in the report", plain((await calls("diagram_pdf_pages")).at(-1)?.args.svgs?.[0] ?? "").includes("Collection run 2026-11-29 09:00:00 UTC"));

// A summary written by a model: shown under its label, and the PDF is
// made with it only once the engineer has ticked that they read it.
{
  await openDialog();
  await dialog.getByLabel(/^As-built/).check();
  const block = dialog.getByRole("region", { name: "Add a summary written by a model" });
  const make = dialog.getByRole("button", { name: "Make the PDF" });
  check("a summary by a model is offered for the run, and not asked for unbidden", (await block.count()) === 1 && (await calls("asbuilt_summary")).length === 0);
  await page.evaluate(() => { window.__summaryFails = true; });
  await block.getByRole("button", { name: "Ask the model" }).click();
  await settle(page);
  check("a refusal says why, and the PDF can still be made without a summary", /AI chat in Corelens is off/.test(await block.innerText()) && (await make.isEnabled()));
  await page.evaluate(() => { window.__summaryFails = false; });
  await block.getByRole("button", { name: "Ask the model" }).click();
  await settle(page);
  check("the summary is asked of the chosen run", (await calls("asbuilt_summary")).at(-1)?.args.runId === "col-7");
  const shown = await block.innerText();
  check("and shown under its label, with how many sentences were left out",
    shown.includes("Written by Ollama qwen3; every sentence cites evidence; read before sending.") && shown.includes("EDGE-SW1 holds 3 rules in 1 list") && /2 sentences the model wrote were left out/.test(shown), shown);
  const made = (await calls("diagram_pdf_pages")).length;
  check("the PDF is refused until the engineer ticks that they read it", !(await make.isEnabled()) && /Tick that you have read the summary/.test(shown));
  await make.click({ force: true }).catch(() => {});
  await settle(page);
  check("so nothing is made", (await calls("diagram_pdf_pages")).length === made);
  await runChoice.selectOption("col-6");
  check("a summary of another run is not carried to the run chosen now", (await block.getByRole("checkbox").count()) === 0 && (await make.isEnabled()));
  await runChoice.selectOption("col-7");
  check("and going back asks for the tick again", (await block.getByRole("checkbox").count()) === 1 && !(await block.getByRole("checkbox").isChecked()) && !(await make.isEnabled()));
  {
    const walked = await walkKeyboard(page, ".cv-report-dialog");
    check("Tab and Shift+Tab stay inside the dialog with the summary in it", stayedInside(walked), JSON.stringify(walked));
  }
  await block.getByRole("checkbox", { name: "I have read this summary" }).check();
  check("ticked, the PDF can be made", await make.isEnabled());
  await make.click();
  await settle(page);
  const svgs = (await calls("diagram_pdf_pages")).at(-1)?.args.svgs ?? [];
  const summaryPage = svgs.map(plain).find((s) => / Summary written by a model /.test(s)) ?? "";
  check("the PDF prints the summary under its label, each sentence with its citation's number",
    svgs.length > 0 && (await calls("diagram_pdf_pages")).length === made + 1 && summaryPage.includes("Written by Ollama qwen3; every sentence cites evidence; read before sending.") && summaryPage.includes("EDGE-SW1 holds 3 rules in 1 list [3].") && !summaryPage.includes("ev:"), summaryPage.slice(0, 600));
  check("and its appendix says nothing else was written by a model", /Nothing else in this report was written by a model/.test(svgs.map(plain).join(" ")));

  await openDialog();
  await dialog.getByLabel(/^As-built/).check();
  await block.getByRole("button", { name: "Ask the model" }).click();
  await settle(page);
  // A tick is for the summary it was given beside: one given while another
  // is being asked for does not carry to the summary that arrives.
  await block.getByRole("checkbox", { name: "I have read this summary" }).check();
  await page.evaluate(() => { window.__summarySlow = true; });
  await block.getByRole("button", { name: "Ask again" }).click();
  // The summary is now asked for, and held: the tick is given before it comes.
  await page.waitForFunction(() => typeof window.__releaseSummary === "function");
  await settle(page);
  await block.getByRole("checkbox", { name: "I have read this summary" }).evaluate((el) => el.click()).catch(() => {});
  await settle(page);
  await page.evaluate(() => { window.__summarySlow = false; window.__releaseSummary(); });
  await settle(page);
  const again = await block.innerText();
  check("a summary that arrives after a tick given while it was asked for is not marked as read",
    again.includes("EDGE-SW1 holds 1 list") && !(await block.getByRole("checkbox").isChecked()) && !(await make.isEnabled()), again);
  check("and it says what it was not written from",
    /40 facts of the run were not sent/.test(again) && /1 fact was not sent because it looked as if it held a secret/.test(again), again);
  await block.getByRole("button", { name: "Leave it out" }).click();
  check("a summary left out needs no tick", (await make.isEnabled()) && (await block.getByRole("checkbox").count()) === 0);
  await make.click();
  await settle(page);
  check("and the PDF is made without it", !/Written by/.test(((await calls("diagram_pdf_pages")).at(-1)?.args.svgs ?? []).map(plain).join(" ")));
}

// The workbook: the drawing's tables, then the newest run's with a source
// for every row.
const before = (await calls("asbuilt_data")).length;
if (!(await menu.evaluate((d) => d.open))) await menu.locator("summary").click();
await menu.locator("button", { hasText: "As-built workbook (Excel)" }).click();
await settle(page);
check("the workbook reads the newest run's as-built", (await calls("asbuilt_data")).length === before + 1 && (await calls("asbuilt_data")).at(-1)?.args.runId === "col-7");
const saved = (await calls("save_export")).at(-1)?.args ?? {};
const book = Buffer.from(saved.contentsB64 ?? "", "base64").toString("latin1");
check("with the run's tabs after the drawing's", /<sheet name="Devices"/.test(book) && /<sheet name="Run inventory"/.test(book) && /<sheet name="Run citations"/.test(book) && /<sheet name="Run gaps"/.test(book));
check("every run row with its source: command, device, log line, time and handle",
  book.includes(">Source<") && book.includes(">show version on EDGE-SW1, log line 1, 2026-11-30 09:00:01 UTC (ev:col-7/dev-a/1/device/aaaaaaaaaaa1)<"));

// Where the run's as-built cannot be read, the drawing's tabs are still
// written, and the status line says why the run's are not there.
await page.evaluate(() => { window.__asbuiltFails = true; });
const savedBefore = (await calls("save_export")).length;
if (!(await menu.evaluate((d) => d.open))) await menu.locator("summary").click();
await menu.locator("button", { hasText: "As-built workbook (Excel)" }).click();
await settle(page);
const fallback = (await calls("save_export")).length === savedBefore + 1 ? Buffer.from((await calls("save_export")).at(-1).args.contentsB64 ?? "", "base64").toString("latin1") : "";
check("a run that cannot be read still leaves the drawing's workbook", /<sheet name="Devices"/.test(fallback) && !/<sheet name="Run inventory"/.test(fallback), `${(await calls("save_export")).length - savedBefore} saved`);
check("and says the run's tables were left out, and why", /left out.*no longer exists/i.test(await page.locator("body").innerText()) && !/col-7/.test(await page.locator("body").innerText()));

await browser.close();
console.log(failures ? `\n${failures} check(s) failed` : "\nall checks passed");
process.exit(failures ? 1 : 0);
