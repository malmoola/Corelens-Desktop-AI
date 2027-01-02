// Check for newer releases on the Inventory: only the firewalls that can
// answer are asked, after a question, and the answer stands in a column of
// its own with the device that gave none named. Stubbed backend; invented
// names, documentation addresses.
//
//     npm run dev            # in another terminal
//     node e2e/releasecheck.mjs
import { chromium, settle } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;
const READ = Date.UTC(2026, 10, 30, 9, 0, 0);

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const device = (id, label, x, y, address, extra = {}) => ({
  id, type: "device", position: { x, y }, width: 76, height: 76,
  data: { label, deviceType: "access-switch", tags: [], addresses: [{ id: `${id}-a`, label: "Mgmt", address, isPrimary: true }], locked: false, maintenance: false, showDetails: true, ...extra },
});
const ios = (v) => `Contoso OS Software, Version ${v}, RELEASE SOFTWARE`;

const project = {
  meta: { id: "inventory", name: "Inventory lab", createdAt: NOW, updatedAt: NOW },
  documentVersion: 1,
  document: {
    activePageId: "p1",
    probes: [],
    lifecycle: [{ model: "CS-9000", endOfSale: "2020-01-01", endOfSupport: "2030-01-01", note: "" }],
    pages: [{
      id: "p1", name: "Core", canvas: { gridEnabled: true, snapEnabled: true, minimap: false, nodeStyle: "glyph" },
      nodes: [
        device("a", "SW-1", 0, 0, "192.0.2.11", { vendor: "Cisco", model: "C9300", osVersion: ios("17.9.4") }),
        device("b", "FW-1", 200, 0, "192.0.2.1", { deviceType: "firewall", vendor: "Fortinet", model: "FortiGate-60F", osVersion: "v7.6.8" }),
        device("c", "FW-2", 400, 0, "192.0.2.2", { deviceType: "firewall", vendor: "Palo Alto Networks", model: "PA-220", osVersion: "10.2.10-h5" }),
      ],
      edges: [],
    }],
  },
};

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1500, height: 950 } });
await page.addInitScript(({ p }) => {
  localStorage.setItem("corelens.projects.v1", JSON.stringify({ [p.meta.id]: p }));
  localStorage.setItem("corelens.view.timeFormat", "dtg-zulu");
  let next = 1;
  window.__calls = [];
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback() { return next++; },
    invoke(cmd, args) {
      if (cmd === "plugin:event|listen") return Promise.resolve(next++);
      window.__calls.push({ cmd, args });
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "load_project") return Promise.resolve({ meta, document_version: p.documentVersion, document: p.document });
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1" });
      if (cmd === "pick_export_target") return Promise.resolve({ token: `t-${next++}`, path: `/tmp/${args.filename}` });
      if (cmd === "release_checks") return Promise.resolve(window.__releases ?? []);
      if (cmd === "release_check") {
        window.__releases = [{ device: "FW-1", address: "192.0.2.1", vendor: "fortios", running: "7.6.8", standing: { kind: "behind", listed: { maturity: "mature" } }, newest: "7.6.9", next: null, listAgeS: 50223, checkedMs: p.meta.createdAt }];
        return Promise.resolve([{ target: "192.0.2.2", why: "It did not answer." }]);
      }
      if (cmd === "save_export") return Promise.resolve(null);
      return Promise.resolve([]);
    },
  };
}, { p: project });
page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);
await page.locator(".cv-project-open").first().click();
await settle(page);

const calls = (cmd) => page.evaluate((cmd) => window.__calls.filter((c) => c.cmd === cmd), cmd);
const screen = page.locator('[data-region="inventory"]');
await page.locator(".cv-nav-item", { hasText: /^Inventory$/ }).click();
await settle(page);
const button = screen.locator('[data-action="release-check"]');
check("no column until a check was made", !/newest release/i.test(await screen.locator(".cv-inventory-table thead").innerText()));
await button.click();
const ask = page.getByRole("button", { name: "Ask them" });
await ask.waitFor();
check("it asks first, with how many firewalls it signs in to", (await calls("release_check")).length === 0 && /Sign in to 2 firewalls/.test(await page.locator("body").innerText()));
await ask.click();
await settle(page);
const sent = (await calls("release_check")).at(-1)?.args.asks;
check("only the firewalls that can answer are asked, each in its vendor's way", JSON.stringify(sent) === JSON.stringify([{ target: "192.0.2.1", vendor: "fortios" }, { target: "192.0.2.2", vendor: "panos" }]), JSON.stringify(sent));
const cell = (id) => screen.locator(`tr[data-node="${id}"] td`).last();
check("the newest release stands beside the device", (await cell("b").innerText()) === "7.6.9 (Mature) available" && (await cell("b").getAttribute("data-release")) === "behind", await cell("b").innerText());
check("and says what it is not", /recommended release separately/.test((await cell("b").getAttribute("title")) ?? ""));
check("a device never asked has an empty cell", (await cell("a").innerText()) === "");
check("the one that could not be asked is named with the reason", /192\.0\.2\.2\. It did not answer/.test(await screen.locator('[data-hint="release-not-asked"]').innerText()));
await browser.close();
console.log(failures === 0 ? "\nall checks passed" : `\n${failures} check(s) failed`);
process.exit(failures === 0 ? 0 : 1);
