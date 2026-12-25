// The address register and the runs a project keeps, driven through the app.
//
// A crawl, a collection run's topology and two ping sweeps are kept (the
// backend is stubbed with what each command returns); the checks are that
// the register plans from any of them as one undoable change, reports a held
// address answering with another MAC, two MACs on one address, held
// addresses gone quiet and DHCP pools at odds with it, filters on when an
// address was last heard, and compares a sweep with the one before it.
//
// Documentation addresses, invented names and invented MACs only.
//
//     npm run dev            # in another terminal
//     node e2e/registerruns.mjs
import { chromium, settle } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = Date.now();
const DAY = 86_400_000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const project = {
  meta: { id: "runs", name: "Kept runs", customer: "", site: "", ticket: "", engineer: "",
    description: "", createdAt: NOW, updatedAt: NOW, archived: false },
  documentVersion: 1,
  document: {
    nodes: [], edges: [], probes: [], canvas: {},
    ipam: {
      subnets: [{ id: "s1", cidr: "192.0.2.0/24", name: "Office" }],
      ranges: [
        { id: "r1", from: "192.0.2.100", to: "192.0.2.150", kind: "dhcp", name: "Staff" },
        { id: "r2", from: "192.0.2.140", to: "192.0.2.180", kind: "dhcp", name: "Guests" },
      ],
      entries: [
        { id: "e1", address: "192.0.2.40", label: "Badge reader", kind: "in-use", mac: "00:00:5e:00:53:23" },
        { id: "e2", address: "192.0.2.45", label: "Held for later", kind: "reserved" },
        { id: "e3", address: "192.0.2.120", label: "Old printer", kind: "in-use", assignment: "static" },
      ],
    },
  },
};

const attached = (address, mac, port, more = {}) => ({
  mac, port, address, vendor: null, hostname: null, class: null, vlan: null, portPopulation: 1, ...more,
});
const crawled = (hostname, address, attachedTo) => ({
  hostname, address, addresses: [{ ip: address, interface: "Vlan1", isManagement: true }],
  probeTarget: address, class: "switch", platform: null, serial: null, version: null,
  neighbors: [], hops: 0, reachedBy: "ssh", attached: attachedTo,
});

const stub = {
  crawls: [
    { id: "topo-col-1", takenAt: NOW - 10 * DAY, seed: "collection col-1", devices: 1, status: "complete" },
    { id: "crawl-1", takenAt: NOW - 40 * DAY, seed: "192.0.2.1", devices: 1, status: "complete" },
  ],
  results: {
    "crawl-1": { devices: [crawled("LAB-SW1", "192.0.2.1", [
      attached("192.0.2.40", "00:00:5e:00:53:99", "Gi0/4"),
      attached("192.0.2.60", "00:00:5e:00:53:60", "Gi0/6"),
    ])], notVisited: [], failures: [], cancelled: false },
    "topo-col-1": { devices: [crawled("LAB-SW2", "192.0.2.2", [
      attached("192.0.2.61", "00:00:5e:00:53:61", "Gi0/1"),
      attached("192.0.2.61", "00:00:5e:00:53:62", "Gi0/2"),
    ])], notVisited: [], failures: [], cancelled: false },
  },
  began: NOW - 10 * DAY - 60000,
  sweeps: [
    { id: "sweep-2", takenAt: NOW - 1 * DAY, subnets: ["192.0.2.0/24"], scanned: 254, alive: 3, complete: true },
    { id: "sweep-1", takenAt: NOW - 8 * DAY, subnets: ["192.0.2.0/24"], scanned: 254, alive: 3, complete: true },
  ],
  hosts: {
    "sweep-1": [
      { ip: "192.0.2.1", mac: "00:00:5e:00:53:01", vendor: null, hostname: null, ports: [], rttMs: 1 },
      { ip: "192.0.2.9", mac: null, vendor: null, hostname: "GONE-PC", ports: [], rttMs: 1 },
      { ip: "192.0.2.30", mac: "00:00:5e:00:53:30", vendor: null, hostname: null, ports: [], rttMs: 1 },
    ],
    "sweep-2": [
      { ip: "192.0.2.1", mac: "00:00:5e:00:53:01", vendor: null, hostname: null, ports: [], rttMs: 1 },
      { ip: "192.0.2.30", mac: "00:00:5e:00:53:99", vendor: null, hostname: "SWAPPED", ports: [], rttMs: 1 },
      { ip: "192.0.2.200", mac: null, vendor: "Example Vendor", hostname: "NEW-PC", ports: [], rttMs: 1 },
    ],
  },
};

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1750, height: 1100 } });

await page.addInitScript(({ p, s }) => {
  localStorage.setItem("corelens.projects.v1", JSON.stringify({ [p.meta.id]: p }));
  let next = 1;
  window.__cvCalls = [];
  window.__cvSaved = [];
  // The stub itself, so a run can be kept partway through.
  window.__cvStub = s;
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback() { return next++; },
    invoke(cmd, args) {
      if (cmd === "plugin:event|listen") return Promise.resolve(next++);
      window.__cvCalls.push({ cmd, args });
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "",
        description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "load_project")
        return Promise.resolve({ meta, document_version: p.documentVersion, document: p.document });
      if (cmd === "list_collection_runs") return Promise.resolve([{ id: "col-1", projectId: p.meta.id, seed: "192.0.2.2", startedMs: s.began, finishedMs: s.began + 60000, status: "finished", planOnly: false, diagnosticDir: null, source: "live", devices: 1 }]);
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1" });
      if (cmd === "vault_status") return Promise.resolve({ exists: false, unlocked: false, credentials: 0, minimumPassphrase: 12 });
      if (cmd === "list_crawl_runs") return Promise.resolve(s.crawls);
      if (cmd === "crawl_run_result") return Promise.resolve(s.results[args.id]);
      if (cmd === "list_sweep_runs") return Promise.resolve(s.sweeps);
      if (cmd === "sweep_run_hosts") return Promise.resolve(s.hosts[args.id]);
      if (cmd === "pick_export_target") return Promise.resolve({ token: "t1", path: `/exports/${args.filename}` });
      if (cmd === "save_export") { window.__cvSaved.push(args.contentsB64); return Promise.resolve(null); }
      return Promise.resolve([]);
    },
  };
}, { p: project, s: stub });

page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));

await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);
await page.locator(".cv-project-open").first().click();
await settle(page);
if (await page.locator(".cv-recovery").count()) {
  await page.locator(".cv-recovery button", { hasText: "Keep what was saved" }).click();
  await settle(page);
}
await page.locator(".cv-btn-register").click();
await settle(page);
await page.locator('[data-region="subnet-tools"] button', { hasText: "Hierarchy" }).first().click();
await settle(page);

const entries = () => page.evaluate(() => window.__cvStore.getState().doc.ipam?.entries ?? []);
const runCalls = (cmd) => page.evaluate((c) => window.__cvCalls.filter((x) => x.cmd === c).length, cmd);

// ------------------------------------------------- DHCP pools at odds with the register
const pools = page.locator(".cv-lab-pool-conflicts");
check("two overlapping pools and an address held inside one are reported, without anything being run",
  (await pools.count()) === 1 && (await pools.locator("li").count()) === 2, await pools.innerText().catch(() => ""));
const poolText = await pools.innerText().catch(() => "");
check("the overlap names both pools and the span they share",
  poolText.includes("Staff") && poolText.includes("Guests") && poolText.includes("192.0.2.140 to 192.0.2.150"), poolText);
check("the held address names itself and its pool", poolText.includes("192.0.2.120 (Old printer)"), poolText);
check("and nothing was read to say so", (await runCalls("list_sweep_runs")) === 0 && (await runCalls("list_crawl_runs")) === 0);

// ------------------------------------------------- ingest from any kept run
const before = (await entries()).length;
await page.locator(".cv-runs-ingest").click();
await settle(page);
const options = await page.locator(".cv-ingest-run option").allInnerTexts();
check("every kept run is offered, newest first: sweeps, a collection, a crawl",
  options.length === 4 && options[0].startsWith("Sweep") && options[1].startsWith("Sweep")
    && options[2].startsWith("Collection") && options[3].startsWith("Crawl"), options.join(" | "));
check("the collection by when it began and what it was pointed at, not by the id it is kept under",
  options[2].includes(await page.evaluate(async (ms) => (await import("/src/lib/runName.ts")).runName(ms), NOW - 10 * DAY - 60000)) && options[2].endsWith(": 192.0.2.2") && !/col-1/.test(options[2]), options[2]);
check("the newest is planned at once",
  (await page.locator(".cv-ingest-ready").innerText()).startsWith("3 addresses"),
  await page.locator(".cv-ingest-ready").innerText());
check("a swept address says where it was heard",
  (await page.locator(".cv-ingest-list").innerText()).includes("192.0.2.200: NEW-PC (a ping sweep)"),
  await page.locator(".cv-ingest-list").innerText());

await page.locator(".cv-ingest-run").selectOption("crawl-1");
await settle(page);
check("another run chosen is planned in its place",
  (await page.locator(".cv-ingest-ready").innerText()).startsWith("2 addresses"), await page.locator(".cv-ingest-ready").innerText());
check("and what the register holds is counted and left alone",
  (await page.locator(".cv-register-runs").innerText()).includes("1 was already in the register"));

await page.locator(".cv-ingest-run").selectOption("sweep-2");
await settle(page);
check("nothing is added before it is asked for", (await entries()).length === before);
await page.locator(".cv-ingest-apply").click();
await settle(page);
const added = await entries();
check("applying adds the sweep's addresses", added.length === before + 3, `${added.length} entries`);
const newPc = added.find((e) => e.address === "192.0.2.200");
check("observed, not intended, and said to come from a sweep",
  newPc?.kind === "in-use" && newPc?.note === "Answered a ping sweep" && newPc?.label === "NEW-PC", JSON.stringify(newPc));
await page.evaluate(() => window.__cvStore.getState().undo());
await settle(page);
check("one Undo takes the whole ingest back", (await entries()).length === before);

// ------------------------------------------------- filtering on when an address was heard
// Before anything else has read the runs: the filter reads them itself.
await page.locator(".cv-register-tabs button", { hasText: "Addresses" }).click();
await settle(page);
const filter = page.locator(".cv-ipam-filter");
const listed = async () => page.locator(".cv-ipam-addresses tbody tr td:first-child").allInnerTexts()
  .then((cells) => cells.map((c) => c.trim().split(/\s/)[0]).filter((c) => /^\d+\.\d+\.\d+\.\d+$/.test(c)));
const toggle = page.locator(".cv-ipam-subnet", { hasText: "192.0.2.0/24" }).first().locator("button.cv-link");
if ((await toggle.getAttribute("aria-expanded")) !== "true") {
  await toggle.click();
  await settle(page);
}
const all = await listed();
check("unfiltered, the subnet lists the three held addresses",
  ["192.0.2.40", "192.0.2.45", "192.0.2.120"].every((a) => all.includes(a)), all.join(", "));
const sweepsRead = await runCalls("sweep_run_hosts");
await filter.fill("seen:<30d");
await settle(page);
check("asking seen: reads every kept sweep for when each address was heard",
  (await runCalls("sweep_run_hosts")) === sweepsRead + 2, `${await runCalls("sweep_run_hosts")} after ${sweepsRead}`);
const recent = await listed();
check("seen:<30d keeps what a run heard this month, which none of the held addresses was",
  recent.length === 0, recent.join(", "));
await filter.fill("seen:never");
await settle(page);
const never = await listed();
check("seen:never finds the held addresses no run ever heard",
  never.includes("192.0.2.45") && never.includes("192.0.2.120") && !never.includes("192.0.2.40"), never.join(", "));
await filter.fill("seen:>30d -seen:never");
await settle(page);
const old = await listed();
check("seen:>30d finds the one last heard forty days ago", old.length === 1 && old[0] === "192.0.2.40", old.join(", "));
// The days are counted from when the runs were read, and the sweep heard
// 192.0.2.30 yesterday: added to the register, it is the one seen:<30d keeps.
await page.evaluate(() => window.__cvStore.getState().addIpamEntries(
  [{ address: "192.0.2.30", label: "Heard yesterday", kind: "in-use" }], "Add one"));
await filter.fill("seen:<30d");
await settle(page);
const yesterday = await listed();
check("and seen:<30d keeps an address a sweep heard yesterday", yesterday.length === 1 && yesterday[0] === "192.0.2.30",
  yesterday.join(", "));
await page.evaluate(() => window.__cvStore.getState().undo());
await settle(page);
await filter.fill("");
await settle(page);
// Asked again with the same runs kept, nothing is read again; a sweep kept
// since then is counted the next time seen: is asked, from that moment.
const hostReads = await runCalls("sweep_run_hosts");
await filter.fill("seen:<30d");
await settle(page);
check("asking seen: again with the same runs kept reads no run again",
  (await runCalls("sweep_run_hosts")) === hostReads, `${await runCalls("sweep_run_hosts")} after ${hostReads}`);
await filter.fill("");
await settle(page);
await page.evaluate((now) => {
  window.__cvStub.sweeps.unshift({ id: "sweep-3", takenAt: now - 3_600_000, subnets: ["192.0.2.0/24"], scanned: 254, alive: 1, complete: true });
  window.__cvStub.hosts["sweep-3"] = [{ ip: "192.0.2.45", mac: null, vendor: null, hostname: null, ports: [], rttMs: 1 }];
}, Date.now());
await filter.fill("seen:<30d");
await settle(page);
const fresh = await listed();
check("a sweep kept after the runs were first read is heard the next time seen: is asked",
  fresh.length === 1 && fresh[0] === "192.0.2.45", fresh.join(", "));
await filter.fill("");
await settle(page);
await page.evaluate(() => {
  window.__cvStub.sweeps.shift();
  delete window.__cvStub.hosts["sweep-3"];
});

// ------------------------------------------------- the register against the kept runs
await page.locator('[data-region="subnet-tools"] button', { hasText: "Hierarchy" }).first().click();
await settle(page);
await page.locator(".cv-runs-check").click();
await settle(page);
check("every kept run is read", (await page.locator(".cv-check-read").innerText()) === "Read 4 kept runs.",
  await page.locator(".cv-check-read").innerText());
const macs = page.locator(".cv-check-macs tbody tr");
check("a held address answering with another MAC is reported",
  (await macs.count()) === 1 && (await macs.first().innerText()).includes("00:00:5e:00:53:99"),
  await page.locator(".cv-check-macs").innerText().catch(() => "none"));
const two = page.locator(".cv-check-two tbody tr");
check("two MACs on one address in one run are reported",
  (await two.count()) === 1 && (await two.first().innerText()).includes("00:00:5e:00:53:61, 00:00:5e:00:53:62"),
  await page.locator(".cv-check-two").innerText().catch(() => "none"));
const quiet = await page.locator(".cv-check-quiet tbody tr").allInnerTexts();
check("held addresses the last three runs did not hear are reported, with when each was last heard",
  quiet.length === 3 && quiet.some((r) => r.includes("192.0.2.45") && r.includes("never"))
    && quiet.some((r) => r.includes("192.0.2.40") && !r.includes("never")), quiet.join(" / "));
const quietBefore = JSON.stringify(await entries());
const crawlReads = await runCalls("crawl_run_result");
await page.locator(".cv-check-quiet-after").fill("5");
await settle(page);
check("changing how many runs count reads no run again",
  (await runCalls("crawl_run_result")) === crawlReads, `${await runCalls("crawl_run_result")} after ${crawlReads}`);
check("asking for more runs than are kept judges nothing quiet",
  (await page.locator(".cv-check-quiet").count()) === 0);
check("and the check changed nothing in the register", JSON.stringify(await entries()) === quietBefore);

// ------------------------------------------------- one sweep against the one before
await page.locator(".cv-runs-compare").click();
await settle(page);
const changes = await page.locator(".cv-compare-rows tbody tr").allInnerTexts();
check("the newest sweep is compared with the one before it of the same subnets",
  (await page.locator(".cv-compare-against").count()) === 1, await page.locator(".cv-register-runs").innerText());
check("what went quiet, what answers with another MAC and what is new, in address order",
  changes.length === 3 && changes[0].includes("192.0.2.9") && changes[0].includes("Gone")
    && changes[1].includes("192.0.2.30") && changes[1].includes("MAC changed")
    && changes[2].includes("192.0.2.200") && changes[2].includes("New"), changes.join(" / "));
await page.locator(".cv-compare-sweep").selectOption("sweep-1");
await settle(page);
check("the oldest sweep has nothing before it, and says so", (await page.locator(".cv-compare-none").count()) === 1);
await page.locator(".cv-compare-sweep").selectOption("sweep-2");
await settle(page);
await page.locator(".cv-compare-export").click();
await settle(page);
const csv = await page.evaluate(() => {
  const b64 = window.__cvSaved[0] ?? "";
  return new TextDecoder().decode(Uint8Array.from(atob(b64), (c) => c.charCodeAt(0)));
});
check("the comparison exports as CSV",
  csv.startsWith("Address,Change,MAC before,MAC after,Name") && csv.includes("192.0.2.30,MAC changed,00:00:5e:00:53:30,00:00:5e:00:53:99,SWAPPED"),
  csv.slice(0, 200));
{
  const show = page.locator('.cv-lab-said [data-action="show-in-folder"]');
  check("the line saying where the comparison went offers Show in folder", /Saved to \/exports\//.test(await page.locator(".cv-lab-said").innerText().catch(() => "")) && (await show.count()) === 1);
  await show.click().catch(() => undefined);
  await settle(page);
  const opened = await page.evaluate(() => window.__cvCalls.filter((c) => c.cmd === "open_attachment").at(-1)?.args ?? null);
  check("which shows that file's folder", typeof opened?.path === "string" && opened.path.startsWith("/exports/") && opened.reveal === true, JSON.stringify(opened));
}

await browser.close();
console.log(failures === 0 ? "\nall checks passed" : `\n${failures} check(s) failed`);
process.exit(failures === 0 ? 0 : 1);
