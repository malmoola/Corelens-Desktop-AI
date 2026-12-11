// Searching every device's newest configuration, in the real Backups tab.
//
// The Tauri bridge is stubbed: the search itself is Rust and is tested in
// `configsearch.rs` against real files. Every call the panel makes is
// recorded, so what it asks for is checked exactly, and what came back is
// checked as the panel shows it: the lines with their stanza, the devices
// without the line, a capture opened at its line, and the devices selected
// on the diagram.
//
// Every name, address and line here is invented for the test.
//
//     npm run dev            # in another terminal
//     node e2e/configsearch.mjs
import { chromium, settle, until } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const device = (id, label, address, extra = {}) => ({
  id, type: "device", position: { x: 100 + id.charCodeAt(0) * 3, y: 100 },
  data: { label, deviceType: "switch", tags: [], addresses: [{ id: `${id}-a`, label: "Mgmt", address, isPrimary: true }],
    locked: false, maintenance: false, showDetails: true, ...extra },
});

const project = {
  meta: { id: "cs", name: "CS", customer: "", site: "", ticket: "", engineer: "",
    description: "", createdAt: NOW, updatedAt: NOW, archived: false },
  documentVersion: 1,
  document: {
    nodes: [
      device("a", "EXAMPLE-SW-A", "192.0.2.11"),
      // Drawn under another name; found by its address.
      device("b", "Access B", "192.0.2.12"),
      device("c", "EXAMPLE-SW-C", "192.0.2.13"),
    ],
    edges: [], probes: [], canvas: {},
  },
};

const F_A = "20260829-090000-running-config-EXAMPLE-SW-A-192.0.2.11.txt";
const F_B = "20260829-090000-running-config-EXAMPLE-SW-B-192.0.2.12.txt";
const F_C = "20260829-090000-running-config-EXAMPLE-SW-C-192.0.2.13.txt";
const CONFIG_A = Array.from({ length: 60 }, (_, i) => (i === 41 ? " switchport trunk allowed vlan 10,30" : `! line ${i + 1}`)).join("\n");

const RESULT = {
  hits: [
    { device: "EXAMPLE-SW-A", folder: "EXAMPLE-SW-A", file: F_A, line: 42, text: " switchport trunk allowed vlan 10,30", section: ["interface GigabitEthernet1/0/1"] },
    { device: "EXAMPLE-SW-C", folder: "EXAMPLE-SW-C", file: F_C, line: 7, text: "vlan 30", section: [] },
  ],
  devices: [
    { device: "EXAMPLE-SW-A", folder: "EXAMPLE-SW-A", file: F_A, address: "192.0.2.11", count: 1 },
    { device: "EXAMPLE-SW-B", folder: "EXAMPLE-SW-B", file: F_B, address: "192.0.2.12", count: 0 },
    { device: "EXAMPLE-SW-C", folder: "EXAMPLE-SW-C", file: F_C, address: "192.0.2.13", count: 1 },
  ],
  noCapture: ["EXAMPLE-FW-D"],
  leftOut: [],
  truncated: false,
};

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1700, height: 1100 } });

await page.addInitScript(({ p, result, configA }) => {
  if (!localStorage.getItem("corelens.projects.v1")) {
    localStorage.setItem("corelens.projects.v1", JSON.stringify({ [p.meta.id]: p }));
  }
  let next = 1;
  window.__cvCalls = [];
  window.__cvSearchFails = false;
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback() { return next++; },
    invoke(cmd, args) {
      if (cmd === "plugin:event|listen") return Promise.resolve(next++);
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "",
        engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "load_project") return Promise.resolve({ meta, document_version: p.documentVersion, document: p.document });
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1", backupFolder: "/tmp/corelens-e2e-not-a-real-folder" });
      if (cmd === "vault_status") return Promise.resolve({ exists: false, unlocked: false });
      if (cmd === "list_backup_devices") return Promise.resolve([
        { name: "EXAMPLE-SW-A", captures: 1, latest: "20260829-090000", changedAtLatest: null },
        { name: "EXAMPLE-SW-B", captures: 1, latest: "20260829-090000", changedAtLatest: null },
      ]);
      if (cmd === "search_backups") {
        window.__cvCalls.push({ cmd, args });
        if (window.__cvSearchFails) return Promise.reject("the pattern cannot be searched for: unclosed group");
        return Promise.resolve(result);
      }
      if (cmd === "read_capture") {
        window.__cvCalls.push({ cmd, args });
        return Promise.resolve(configA);
      }
      return Promise.resolve([]);
    },
  };
}, { p: project, result: RESULT, configA: CONFIG_A });

page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));

await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);
await page.locator(".cv-project-open").first().click();
await settle(page);
await page.locator("button", { hasText: "Backups" }).first().click();
await settle(page);

const section = page.locator('[data-region="config-search"]');
check("the Backups tab has a configuration search", (await section.count()) === 1);
const input = section.getByLabel("Text to search for");
const button = section.locator('[data-action="config-search"]');
check("Search is off until there is something to look for", await button.isDisabled());

await input.fill("vlan .*30");
await section.locator(".cv-check", { hasText: "Regular expression" }).locator("input").check();
await section.getByLabel("Which configuration").selectOption("startup");
await section.getByLabel("Which configuration").selectOption("running");
await input.press("Enter");
await settle(page);

const call = await page.evaluate(() => window.__cvCalls.find((c) => c.cmd === "search_backups"));
check("Enter searches with what the form says",
  call?.args?.pattern === "vlan .*30" && call.args.regex === true && call.args.ignoreCase === true && call.args.kind === "running" && call.args.projectId === "cs",
  JSON.stringify(call?.args));

const summary = await section.locator('[data-region="config-search-summary"]').innerText().catch(() => "");
check("a summary counts the lines, the devices with them and those without",
  summary.includes("2 lines on 2 devices") && summary.includes("1 device with no line matching") && summary.includes("vlan .*30"), summary);

const rows = section.locator(".cv-config-search-hits tbody tr");
check("each matching line is a row", (await rows.count()) === 2);
const first = await rows.first().innerText();
check("with its device, line number, stanza and text",
  first.includes("EXAMPLE-SW-A") && first.includes("42") && first.includes("interface GigabitEthernet1/0/1") && first.includes("switchport trunk allowed vlan 10,30"), first);
check("a line at the top level says so", (await rows.nth(1).innerText()).includes("top level"));

const without = section.locator('[data-region="config-search-without"]');
check("the devices without the line are listed", (await without.innerText()).includes("EXAMPLE-SW-B") && !(await without.innerText()).includes("EXAMPLE-SW-A"), await without.innerText());
check("a device with no capture of the kind is named apart, not counted as without",
  (await section.locator('[data-region="config-search-no-capture"]').innerText()).includes("EXAMPLE-FW-D"));

// Open a line: the capture is read, by folder and file, and shown at the line.
await rows.first().locator('[data-action="open-hit"]').click();
await settle(page);
const read = await page.evaluate(() => window.__cvCalls.find((c) => c.cmd === "read_capture"));
check("Open reads that capture by its folder and file", read?.args?.device === "EXAMPLE-SW-A" && read.args.filename === F_A, JSON.stringify(read?.args));
const view = section.locator('[data-region="capture-view"]');
await until(() => view.locator(".is-hit").count(), (n) => n === 1, { timeout: 5000 }).catch(() => undefined);
const hit = view.locator(".is-hit");
check("the capture opens with the line marked", (await hit.count()) === 1 && (await hit.getAttribute("data-line")) === "42" && (await hit.innerText()).includes("allowed vlan 10,30"));
check("and every line numbered", (await view.locator("[data-line]").count()) === 60);
const inView = await hit.evaluate((el) => {
  const box = el.getBoundingClientRect();
  const pane = el.closest("pre").getBoundingClientRect();
  return box.top >= pane.top && box.bottom <= pane.bottom;
});
check("and scrolled to it", inView);
await view.locator('[data-action="close-capture"]').click();
await settle(page);
check("Close puts it away", (await view.count()) === 0);

// Select on the diagram.
const selected = () => page.evaluate(() => window.__cvStore.getState().doc.pages[0].nodes.filter((n) => n.selected).map((n) => n.id).sort().join(","));
await section.locator('[data-action="select-with"]').click();
await settle(page);
check("the devices with the line are selected on the diagram", (await selected()) === "a,c", await selected());
await section.locator('[data-action="select-without"]').click();
await settle(page);
check("and those without it, found by address when drawn under another name", (await selected()) === "b", await selected());
check("and it says how many", (await section.locator('[data-region="config-search-note"]').innerText()).includes("1 device selected"));

// A refusal from the backend is shown as it was said.
await page.evaluate(() => { window.__cvSearchFails = true; });
await button.click();
await settle(page);
const problem = await section.locator(".cv-discover-problem").innerText().catch(() => "");
check("a pattern the backend refuses is shown with its reason", problem.includes("cannot be searched for"), problem);
check("and the old result is gone", (await section.locator(".cv-config-search-hits").count()) === 0);

await browser.close();
console.log(failures === 0 ? "\nall checks passed" : `\n${failures} check(s) failed`);
process.exit(failures === 0 ? 0 : 1);
