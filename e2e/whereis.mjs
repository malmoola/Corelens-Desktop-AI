// "Where is this?": one search over everything a crawl found.
//
// The point of the feature is the things that are *not* on the diagram — a
// printer nobody drew is still a MAC on a port. So the fixture deliberately
// draws one device and has the crawl know about several more, and the checks
// are that the undrawn ones are findable.
//
// A wireless client is the other half: a FortiGate reports its clients with
// the SSID where a switch reports a port, so asking where a handset is must
// answer with its SSID and the controller that saw it.
//
// Where the project has a collection run, the question goes to the newest
// one instead (query_run locate): the run and its age are shown, each answer
// with the command and time behind it and the likeliest port marked, and a
// device whose table held nothing says why. A crawl can still be chosen.
//
//     npm run dev            # in another terminal
//     node e2e/whereis.mjs
import { chromium } from "playwright";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const project = {
  meta: { id: "whereis", name: "Where is", customer: "", site: "", ticket: "", engineer: "",
    description: "", createdAt: NOW, updatedAt: NOW, archived: false },
  documentVersion: 1,
  document: {
    activePageId: "p1", probes: [],
    pages: [{ id: "p1", name: "Core",
      canvas: { gridEnabled: true, snapEnabled: true, minimap: false, nodeStyle: "glyph" }, edges: [],
      nodes: [{ id: "a", type: "device", position: { x: 0, y: 0 }, width: 76, height: 76,
        data: { label: "LAB-ACCESS-SW1", hostname: "LAB-ACCESS-SW1", deviceType: "access-switch", tags: [] } }] }],
  },
};

const attached = (a) => ({
  mac: "00:00:5e:00:53:99", port: "Gi0/9", address: null, vendor: null,
  hostname: null, class: null, vlan: null, portPopulation: 1, ...a,
});

const crawl = {
  devices: [
    {
      hostname: "LAB-ACCESS-SW1", address: "192.0.2.11",
      addresses: [{ ip: "192.0.2.11", interface: "Vlan1", isManagement: false }],
      probeTarget: "192.0.2.11", class: "switch", platform: "WS-C2960CX-8PC-L",
      serial: "FOC0000TEST", version: null, neighbors: [], hops: 0, reachedBy: "ssh",
      attached: [
        attached({ mac: "00:0c:e6:00:00:a0", port: "Gi0/7", vlan: "14",
          hostname: "PRINTER-2F", vendor: "Hewlett Packard", address: "192.0.2.60" }),
        attached({ mac: "74:56:3c:00:00:01", port: "Gi0/1", vlan: "1", portPopulation: 9 }),
      ],
    },
    {
      hostname: "LAB-FW1", address: "192.0.2.1",
      addresses: [{ ip: "192.0.2.1", interface: "wan1", isManagement: false }],
      probeTarget: "192.0.2.1", class: "firewall", platform: "FortiGate-60F",
      serial: "FGT0000TEST", version: null, neighbors: [], hops: 1, reachedBy: "ssh",
      attached: [
        attached({ mac: "aa:bb:cc:00:00:01", port: "CORP-WIFI", hostname: "handset-7",
          vendor: "Apple", address: "192.0.2.90" }),
      ],
    },
  ],
  failures: [],
};

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1500, height: 950 } });
await page.addInitScript(({ p, c }) => {
  localStorage.setItem("corelens.projects.v1", JSON.stringify({ [p.meta.id]: p }));
  let next = 1;
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback() { return next++; },
    invoke(cmd) {
      if (cmd === "plugin:event|listen") return Promise.resolve(next++);
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "",
        engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "load_project") return Promise.resolve({ meta, document_version: p.documentVersion, document: p.document });
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1", welcomeSeen: "1" });
      if (cmd === "list_crawl_runs") return Promise.resolve([{ id: "run-1", takenAt: 1756000000000, seed: "192.0.2.11", devices: 2 }]);
      if (cmd === "crawl_run_result") return Promise.resolve(c);
      return Promise.resolve([]);
    },
  };
}, { p: project, c: crawl });

page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
await page.goto(URL, { waitUntil: "networkidle" });
await page.locator(".cv-project-open").first().click();
await page.waitForTimeout(900);
if (await page.locator(".cv-recovery").count()) {
  await page.locator(".cv-recovery button", { hasText: "Keep what was saved" }).click();
  await page.waitForTimeout(300);
}

const tab = page.getByRole("tab", { name: "Where is", exact: true });
check("the panel offers a Where is tab", (await tab.count()) === 1);
await tab.click();
await page.waitForTimeout(500);

const box = page.locator(".cv-whereis input.cv-mono").first();
check("it offers something to type into", (await box.count()) === 1);

const rows = () => page.locator(".cv-whereis table tbody tr");
const rowText = async () => (await rows().allTextContents()).join(" | ");

check("nothing is listed before a question is asked", (await rows().count()) === 0);

// A MAC, written the way a Cisco writes it rather than the way the fixture does.
await box.fill("000c.e600.00a0");
await page.waitForTimeout(400);
check("a MAC finds the thing however it is punctuated", (await rows().count()) === 1, await rowText());
check("and says which switch and port it is on", /LAB-ACCESS-SW1/.test(await rowText()) && /Gi0\/7/.test(await rowText()), await rowText());
// Read the VLAN cell itself: joined row text runs "Gi0/7" and "14" together.
const cell = (n) => rows().first().locator("td").nth(n).innerText();
check("and the VLAN it was learned on", (await cell(5)).trim() === "14", await cell(5));

// The printer is not on the diagram at all; that is the point of the feature.
check("a thing that was never drawn is still found", /PRINTER-2F/.test(await rowText()), await rowText());

await box.fill("handset-7");
await page.waitForTimeout(400);
check("a wireless client answers with its SSID", /CORP-WIFI/.test(await rowText()), await rowText());
check("and the controller that saw it", /LAB-FW1/.test(await rowText()), await rowText());

await box.fill("hewlett");
await page.waitForTimeout(400);
check("a maker's name finds what it made", /PRINTER-2F/.test(await rowText()), await rowText());

await box.fill("74:56:3c:00:00:01");
await page.waitForTimeout(400);
check("a port leading to another switch is marked shared", /shared/i.test(await rowText()), await rowText());

await box.fill("LAB-FW1");
await page.waitForTimeout(400);
check("a crawled device is findable in its own right", /crawled/i.test(await rowText()), await rowText());

await box.fill("nothing-like-this-at-all");
await page.waitForTimeout(400);
check("a miss says so rather than listing everything", (await rows().count()) === 0);
check("and says which query missed", /nothing-like-this-at-all/.test(await page.locator(".cv-whereis").innerText()));

// ---- A project with a collection run: the question goes to the run. ----

const HOUR = 3_600_000;
const STARTED = Date.now() - 3 * HOUR;
const RUN = "col-1764800000000";
const cite = (device, table, command, seq) => ({
  run: RUN, runSource: "live", device, table, command, seq, at: STARTED + 4000, atKind: "reply",
  handle: `ev:${RUN}/${device}/${seq}/${table}/0123456789ab`,
});
const located = {
  query: "locate", run: RUN, runSource: "live", runStarted: "", runStartedMs: STARTED,
  times: "Corelens's clock when each reply arrived",
  facts: [
    { device: "ACC-1", likeliest: true,
      says: `0210.0101.0001 was seen on ACC-1 Gi1/0/1 in VLAN 10 in run ${RUN}; no LLDP or CDP neighbour on that port and it is not a trunk`,
      fields: { mac: "0210.0101.0001", port: "Gi1/0/1", vlan: "10" },
      cites: [cite("dev-acc-1", "mac_table", "show mac address-table", 21)] },
    { device: "DIST-1",
      says: `0210.0101.0001 was seen on DIST-1 Po11 in VLAN 10 in run ${RUN}; that port leads on: a bundle to ACC-1`,
      fields: { mac: "0210.0101.0001", port: "Po11", vlan: "10", leads: "a bundle to ACC-1" },
      cites: [cite("dev-dist-1", "mac_table", "show mac address-table", 21)] },
  ],
  coverage: [{ device: "CORE-1", table: "mac_table", says: "",
    coverage: { state: "ranEmpty", command: "show mac address-table", at: STARTED + 1000, atKind: "reply" } }],
  notes: ["ACC-1 Gi1/0/1 is the likeliest port: no LLDP or CDP neighbour on it and it is not a trunk."],
  shown: 2, total: 2,
};
const nothing = { ...located, facts: [], coverage: [], notes: [`No MAC table of run ${RUN} holds 0000.0000.0bad.`], shown: 0, total: 0 };

const page2 = await browser.newPage({ viewport: { width: 1500, height: 950 } });
await page2.addInitScript(({ p, c, run, located, nothing }) => {
  localStorage.setItem("corelens.projects.v1", JSON.stringify({ [p.meta.id]: p }));
  let next = 1;
  window.__calls = [];
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback() { return next++; },
    invoke(cmd, args) {
      if (cmd === "plugin:event|listen") return Promise.resolve(next++);
      window.__calls.push({ cmd, args });
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "",
        engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "load_project") return Promise.resolve({ meta, document_version: p.documentVersion, document: p.document });
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1" });
      if (cmd === "list_crawl_runs") return Promise.resolve([{ id: "run-1", takenAt: 1756000000000, seed: "192.0.2.11", devices: 2 }]);
      if (cmd === "crawl_run_result") return Promise.resolve(c);
      if (cmd === "list_collection_runs") return Promise.resolve([
        { id: "col-plan", projectId: p.meta.id, seed: "192.0.2.1", startedMs: run.startedMs + 60000, finishedMs: null, status: "finished", planOnly: true, diagnosticDir: null, source: "live", devices: 0 },
        { id: run.id, projectId: p.meta.id, seed: "192.0.2.1", startedMs: run.startedMs, finishedMs: run.startedMs + 9000, status: "finished", planOnly: false, diagnosticDir: null, source: "live", devices: 7 },
      ]);
      if (cmd === "query_run") {
        const what = args?.args?.what ?? "";
        if (what === "boom") return Promise.reject(new Error("There is no query called boom."));
        return Promise.resolve(what.startsWith("0210") ? located : nothing);
      }
      return Promise.resolve([]);
    },
  };
}, { p: project, c: crawl, run: { id: RUN, startedMs: STARTED }, located, nothing });

page2.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
await page2.goto(URL, { waitUntil: "networkidle" });
await page2.locator(".cv-project-open").first().click();
await page2.waitForTimeout(900);
if (await page2.locator(".cv-recovery").count()) {
  await page2.locator(".cv-recovery button", { hasText: "Keep what was saved" }).click();
  await page2.waitForTimeout(300);
}
await page2.getByRole("tab", { name: "Where is", exact: true }).click();
await page2.waitForTimeout(500);

const panel = page2.locator(".cv-whereis");
const select = panel.locator("select").first();
check("the newest collection run is the source, not the one that only planned",
  (await select.inputValue()) === `collected:${RUN}`, await select.inputValue());
check("the source names the run and its age",
  /3 hours ago/.test(await select.locator("option:checked").innerText()), await select.locator("option:checked").innerText());
check("the panel says the run is asked, how old it is and that nothing is sent",
  /Asking collection run col-1764800000000, collected 3 hours ago/.test(await panel.innerText()) && /Nothing is sent/.test(await panel.innerText()),
  await panel.innerText());

const box2 = panel.locator("input.cv-mono").first();
await box2.fill("0210.0101.0001");
await page2.waitForTimeout(800);
const asks = await page2.evaluate(() => window.__calls.filter((c) => c.cmd === "query_run").map((c) => c.args));
const last = asks[asks.length - 1];
check("the run is asked to locate what was typed",
  last && last.projectId === "whereis" && last.runId === RUN && last.query === "locate" && last.args.what === "0210.0101.0001",
  JSON.stringify(asks));
check("typing is not a question per key", asks.length <= 2, String(asks.length));

const factRows = panel.locator("table.cv-whereis-facts tbody tr");
check("each fact the run gave is a row", (await factRows.count()) === 2, String(await factRows.count()));
const firstRow = await factRows.first().innerText();
check("the likeliest port comes first and is marked", /ACC-1/.test(firstRow) && /Gi1\/0\/1/.test(firstRow) && /likeliest port/.test(firstRow), firstRow);
check("it says where the run saw it, never where it is", /was seen on ACC-1 Gi1\/0\/1/.test(firstRow) && !/ is at /.test(firstRow), firstRow);
check("each fact names its command, device and time", /show mac address-table on dev-acc-1, reply at /.test(firstRow), firstRow);
check("and its evidence", (await factRows.first().locator(".cv-cite-chip").count()) === 1 && /mac_table · dev-acc-1/.test(firstRow), firstRow);
check("the port it leads on from is not marked", !/likeliest port/.test(await factRows.nth(1).innerText()), await factRows.nth(1).innerText());
check("the run's notes are shown", /is the likeliest port/.test(await panel.innerText()));

const gaps = panel.locator("details.cv-whereis-gaps");
check("a device whose table held nothing is counted", /1 device holds nothing to search here/.test(await gaps.innerText()), await gaps.innerText());
await gaps.locator("summary").click();
check("and says why: asked, and none found", /CORE-1 — mac_table: None found by show mac address-table at /.test(await gaps.innerText()), await gaps.innerText());

await box2.fill("0000.0000.0bad");
await page2.waitForTimeout(800);
check("a miss in the run says so", /Nothing in collection run col-1764800000000 matches "0000.0000.0bad"/.test(await panel.innerText()), await panel.innerText());
check("and lists nothing", (await factRows.count()) === 0);

await box2.fill("boom");
await page2.waitForTimeout(800);
check("a refusal is shown as it came", /There is no query called boom/.test(await panel.locator(".cv-problem").innerText().catch(() => "")));

// The crawl can still be chosen.
await select.selectOption("run-1");
await page2.waitForTimeout(400);
await box2.fill("hewlett");
await page2.waitForTimeout(400);
check("a crawl chosen instead is searched as before", /PRINTER-2F/.test(await panel.locator("table tbody").innerText().catch(() => "")));
const commands = await page2.evaluate(() => [...new Set(window.__calls.map((c) => c.cmd))]);
check("nothing but reads of what was collected is asked",
  commands.every((c) => !/^(ssh_open|ssh_send|telnet_open|start_|collection_live|traceroute_now|test_probe_now|ping_from_device)/.test(c)), commands.join(", "));

await browser.close();
console.log(failures === 0 ? "\nall checks passed" : `\n${failures} check(s) failed`);
process.exit(failures === 0 ? 0 : 1);
