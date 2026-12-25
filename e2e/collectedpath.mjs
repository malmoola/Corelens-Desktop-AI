// P3 in the window: Path-Trace over a run built from a
// collection, calculated by the Rust path builder.
//
// The stubbed backend answers `collection_path` with the very JSON the builder
// wrote in its own tests (crates/corelens-path/fixtures), so what is driven here
// is the page reading the builder's real output: the request it sends, the hop
// table and highlight it already had, and what P3 adds — decisions, switches,
// firewall verdicts and NAT, the way back, the traceroute comparison, the live
// check, and the three exports.
//
//     npm run dev            # in another terminal
//     node e2e/collectedpath.mjs
import { readFileSync } from "node:fs";
import { chromium, settle } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;
const fixture = (name) => JSON.parse(readFileSync(new globalThis.URL(`../crates/corelens-path/fixtures/${name}.json`, import.meta.url), "utf8"));
const core = fixture("path-outcome");
const firewall = fixture("path-outcome-firewall");
// A switch that does not route: its packet handed to its gateway, and the
// walk ending on the gateway, which has no route for the destination.
const switched = fixture("path-outcome-switch");

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const node = (id, label, x) => ({
  id, type: "device", position: { x, y: 0 }, width: 76, height: 76,
  data: { label, hostname: label, deviceType: "router", tags: [] },
});

const cable = (id, source, target, sourcePortLabel, targetPortLabel) => ({
  id, source, target, type: "live",
  data: { label: "", sourcePortLabel, targetPortLabel, pathType: "straight", direction: "none", width: 2, enabled: true, maintenance: false, healthRule: { type: "both-endpoints" } },
});

const project = {
  meta: { id: "cpath", name: "Collected path", customer: "", site: "", ticket: "", engineer: "",
    description: "", createdAt: NOW, updatedAt: NOW, archived: false },
  documentVersion: 1,
  document: {
    activePageId: "p1", probes: [],
    pages: [{ id: "p1", name: "Core",
      canvas: { gridEnabled: true, snapEnabled: true, minimap: false, nodeStyle: "glyph" },
      // The two ways across the core, and the cable between its two switches,
      // which no path here crosses.
      edges: [
        cable("ab", "a", "b", "Gi1/0/49", "Gi1/1"), cable("ca", "c", "a", "Gi1/1", "Gi1/0/50"),
        cable("bd", "b", "d", "Gi1/2", "Eth1/1"), cable("cd", "c", "d", "Gi1/2", "Eth1/2"), cable("bc", "b", "c", "Gi1/48", "Gi1/48"),
      ],
      nodes: [node("a", "ACC1", 0), node("b", "CORE1", 240), node("c", "CORE2", 480), node("d", "DC1", 720), node("e", "FGT1", 960)] }],
  },
};

// The stored crawl run the topology builder writes for a collection: its seed names the collection.
const crawl = {
  devices: ["ACC1", "CORE1", "CORE2", "DC1", "FGT1", "SW1", "R1"].map((h, i) => ({
    hostname: h, address: `198.51.100.${i + 1}`, addresses: [], class: "router", hops: 0, reachedBy: "ssh", neighbors: [], attached: [], routes: [],
  })),
  notVisited: [],
};

// What the devices on the path said, as `collection_live` returns it.
const live = {
  path: 0,
  hops: [
    { device: "ACC1", host: "192.0.2.1", os: "cisco_ios",
      run: { host: "192.0.2.1", hostKey: "SHA256:fake", hostKeyFirstSeen: false, failure: null, log: [], answers: [
        { id: "show_ip_route_dst", command: "show ip route 203.0.113.50", status: "ok", rows: [], raw: "Routing entry for 203.0.113.0/24\n  * 198.51.100.2, from 192.0.2.254, via GigabitEthernet1/0/49", reason: null, verified: "lab" },
        { id: "show_mac_address_table_address_mac", command: "show mac address-table address (the next hop's MAC)", status: "skipped", rows: [], raw: "", reason: "needs the next hop's MAC, which the trace does not give", verified: "unverified" },
      ] },
      check: { agrees: true, detail: "show ip route 203.0.113.50 names 198.51.100.2, the modeled next hop." } },
    { device: "CORE1", host: "198.51.100.2", os: "cisco_ios", run: null, check: { agrees: null, detail: "Not asked: the session failed (auth)." } },
  ],
};

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1700, height: 1200 } });

await page.addInitScript(({ p, c, core, firewall, switched, live }) => {
  let next = 1; const cbs = {};
  window.__calls = [];
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback(cb) { const id = next++; cbs[id] = cb; return id; },
    invoke(cmd, args) {
      window.__calls.push({ cmd, args });
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "",
        engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "load_project") return Promise.resolve({ meta, document_version: p.documentVersion, document: p.document });
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1", welcomeSeen: "1" });
      if (cmd === "list_crawl_runs") return Promise.resolve([{ id: "topo-col-1-1", takenAt: 1756000000000, seed: "collection col-1", devices: 5 }]);
      if (cmd === "list_collection_runs") return Promise.resolve([{ id: "col-1", projectId: p.meta.id, seed: "192.0.2.1, 192.0.2.2", startedMs: 1755999900000, finishedMs: 1756000000000, status: "finished", planOnly: false, diagnosticDir: null, source: "live", devices: 5, failed: 0, stopped: 0, scope: { targets: "192.0.2.1", port: 2222 } }]);
      if (cmd === "crawl_run_result") return Promise.resolve(c);
      if (cmd === "collection_path") {
        const answer = args.request.from === "SW1" ? switched : args.request.to === "203.0.113.10" ? firewall : core;
        // Held until the harness lets it go, where it asks for that.
        if (window.__holdPath) return new Promise((done, fail) => { window.__letPathGo = (why) => (why ? fail(why) : done(answer)); });
        return Promise.resolve(answer);
      }
      if (cmd === "collection_live") return Promise.resolve(live);
      // A device asked which leg it takes: seconds of logging in, let go by the harness.
      if (cmd === "ecmp_leg_from_device") return new Promise((done) => { window.__legSaid = () => done({ nextHop: "198.51.100.77", interface: "Gi1/0/9", command: "show ip cef exact-route" }); });
      if (cmd === "vault_status") return Promise.resolve({ exists: true, unlocked: true, credentials: 1, minimumPassphrase: 12, keptInKeychain: false });
      if (cmd === "list_credentials") return Promise.resolve([{ id: "cred-ssh", label: "reader", kind: "ssh", username: "reader", detail: "", hasSecondSecret: false }]);
      if (cmd === "traceroute_from_device") return Promise.resolve({ platform: "Cisco IOS / IOS-XE", command: "traceroute 203.0.113.50", hops: [
        { ttl: 1, address: "198.51.100.2", rttsMs: [1.2] },
        { ttl: 2, address: "198.51.100.10", rttsMs: [2.1] },
        { ttl: 3, address: "203.0.113.50", rttsMs: [3.0] },
      ] });
      if (cmd === "pick_export_target") return Promise.resolve({ token: `t-${next++}`, path: `/tmp/${args.filename}` });
      return Promise.resolve([]);
    },
  };
}, { p: project, c: crawl, core, firewall, switched, live });

page.on("pageerror", (e) => { failures++; console.log("PAGE EXCEPTION:", String(e).slice(0, 300)); });
await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);
await page.locator(".cv-project-open").first().click();
await settle(page);
await page.locator(".cv-panel .cv-tabs button", { hasText: "Path-Trace" }).click();
await settle(page);

const panel = page.locator(".cv-pathtrace").first();
const field = (label) => panel.locator(".cv-field", { has: page.locator(`span:text-is("${label}")`) }).locator("input, select").first();
const go = panel.locator("button", { hasText: "Run Path-Trace" });
const text = async () => (await panel.textContent()) ?? "";
const lastCall = (cmd) => page.evaluate((c) => window.__calls.filter((x) => x.cmd === c).at(-1)?.args ?? null, cmd);

check("a run built from a collection says so, and that it is traced with every table",
  /Built from the collection run of /.test(await text()) && !/col-1/.test(await text()), (await text()).slice(0, 200));
{
  // Named as every other screen names that run: by when it began, with what it was pointed at.
  const name = await page.evaluate(async () => (await import("/src/lib/runName.ts")).runName(1755999900000));
  const listed = await field("Routing data from").locator("option").first().innerText();
  check("and it is listed under the run's own name, not the id it is kept under", listed === `${name} — 5 devices from 192.0.2.1, 192.0.2.2` && (await text()).includes(`Built from the collection run of ${name}: `), listed);
}
check("and it takes an address as the source, not only a device", await field("Or from an address").isVisible());
// A label of several words over a narrow field once wrapped onto a second line.
const labelHeight = (label) => panel.locator(".cv-field", { has: page.locator(`span:text-is("${label}")`) }).locator("> span").first().evaluate((el) => el.getBoundingClientRect().height);
check("its label stands on one line, as its neighbours' do",
  Math.abs((await labelHeight("Or from an address")) - (await labelHeight("Destination"))) < 1,
  `${await labelHeight("Or from an address")} against ${await labelHeight("Destination")}`);

// ------------------------------------------------ an endpoint to a server
await field("Or from an address").fill("192.0.2.50");
await field("Destination").fill("203.0.113.50");
await field("Protocol").selectOption("tcp");
await field("Port").fill("443");
await go.click();
await settle(page);
check("each hop says which table answered", (await panel.locator(".cv-trace-table").count()) > 0 && /^(forwarding table|routing table|policy)$/.test(await panel.locator(".cv-trace-table").first().innerText()),
  (await panel.locator(".cv-trace-table").allInnerTexts()).join(" | "));
await settle(page);

const asked = await lastCall("collection_path");
check("the Rust builder is asked, for the collection, with the flow",
  asked?.runId === "col-1" && asked.request.from === "192.0.2.50" && asked.request.to === "203.0.113.50" && asked.request.protocol === "tcp" && asked.request.port === 443,
  JSON.stringify(asked));
check("with nothing the page may not set", asked && !("returnOf" in asked.request), JSON.stringify(asked?.request));
check("the hop table it already had shows both equal-cost legs", (await panel.locator('[data-region="trace-path"]').count()) === 2);
check("and the first hop is ACC1's OSPF route",
  /ACC1/.test(await panel.locator('[data-region="trace-path"] tbody tr').first().innerText()) && /ospf/.test(await panel.locator('[data-region="trace-path"] tbody tr').first().innerText()));
const lit = await page.evaluate(() => { const h = window.__cvStore.getState().canvasHighlight; return h ? [...h].sort() : null; });
check("every device on either leg is lit on the diagram", JSON.stringify(lit) === JSON.stringify(["a", "b", "c", "d"]), JSON.stringify(lit));
{
  const drawn = await page.evaluate(() => ({
    ways: Object.fromEntries(window.__cvStore.getState().canvasPath ?? []),
    faded: [...document.querySelectorAll(".react-flow__edge.is-dimmed")].map((e) => e.getAttribute("data-id")).sort(),
  }));
  check("each leg's own links point the way the packet goes, and the cable between the two cores has no arrow",
    JSON.stringify(Object.entries(drawn.ways).sort()) === JSON.stringify([["ab", 1], ["bd", 1], ["ca", -1], ["cd", 1]]), JSON.stringify(drawn));
  check("and it alone of the links steps back", JSON.stringify(drawn.faded) === JSON.stringify(["bc"]), JSON.stringify(drawn));
}
{
  const measure = panel.locator('[data-region="measure"] button').last();
  check("with only an address typed, a measurement asks for a device", (await measure.innerText()) === "Measure from a device" && (await measure.isDisabled())
    && (await panel.locator('[data-hint="measure-needs-device"]').isVisible()), await measure.innerText());
}
check("the source is placed where its MAC is learned", /The source is on ACC1 Gi1\/0\/5/.test(await panel.locator('[data-region="path-source"]').innerText()));
check("each hop says how it decided", /longest match/.test(await panel.locator('[data-region="collected-hops"]').first().innerText()));
check("and a path ends where the destination is attached, behind its switch port",
  /behind DC1 Eth1\/10/.test(await panel.locator('[data-region="collected-hops"]').first().innerText()));
check("the way back is traced and found the same", /The way back — the same routers both ways/.test(await panel.locator('[data-region="reverse"] summary').innerText()));
check("and it says from where to where, the address the packet left from",
  (await panel.locator('[data-region="reverse-ends"]').textContent()) === `From ${core.reverse.from} to ${core.reverse.to}.`,
  (await panel.locator('[data-region="reverse-ends"]').textContent()) ?? "");
check("the caveat is the collection's, not the crawl's", /Calculated from the collection/.test(await text()) && !/Not evaluated: ACLs, firewall policy/.test(await text()));

// ------------------------------------------------ through a firewall
await field("Or from an address").fill("203.0.113.99");
await field("Destination").fill("203.0.113.10");
await go.click();
await settle(page);
const fwRow = await panel.locator('[data-region="collected-hops"] tbody tr').first().innerText();
check("a firewall hop shows its verdict, the rule that decided and its zones", /allowed · web-in \(1\)/.test(fwRow) && /port1 → port2/.test(fwRow), fwRow);
check("and the VIP's translation", /203\.0\.113\.10 → 10\.1\.1\.10/.test(fwRow), fwRow);
check("the way back through it is the flow's own return, passed by the session",
  /session/.test((await panel.locator('[data-region="reverse-hops"] td[data-verdict="allow"] span').first().getAttribute("title")) ?? ""));

// ------------------------------------------------ a switch that does not route
await field("Or from an address").fill("");
await field("Source").selectOption({ label: "SW1" });
await field("Destination").fill("203.0.113.50");
await go.click();
await settle(page);
const swRows = await panel.locator('[data-region="trace-path"] tbody tr').allInnerTexts();
const cells = (row) => (row ?? "").split("\t").map((c) => c.trim());
check("a switch with no routing table hands its packet to its gateway, and the hop says so",
  swRows.length === 2 && cells(swRows[0])[1] === "SW1" && cells(swRows[0])[2] === "—" && cells(swRows[0])[3] === "gateway" && cells(swRows[0])[4] === "192.0.2.1" && cells(swRows[0])[5] === "Vlan9" && cells(swRows[0])[7] === "—",
  JSON.stringify(swRows));
check("the device the walk ended on names no prefix, no protocol and no table",
  cells(swRows[1])[1] === "R1" && cells(swRows[1]).slice(2, 6).every((c) => c === "—") && cells(swRows[1])[7] === "—", JSON.stringify(swRows));
const swWhy = await panel.locator(".cv-trace-reasons").first().innerText();
check("its reason is the path's ending, in the list of reasons",
  /R1 is as far as the path is followed\. R1 has no route to 203\.0\.113\.50 in the global table\./.test(swWhy), swWhy);
check("what the gateway was taken from is said under the hop", /192\.0\.2\.1 is taken to be its gateway: the FHRP address on its subnet 192\.0\.2\.0\/24/.test(swWhy), swWhy);
check("and nowhere is the packet said to have arrived, or the destination to be the device's own",
  !/has arrived|owns 203\.0\.113\.50|203\.0\.113\.50\/32|its own address|\(\)/.test(await text()), (await text()).slice(0, 400));
const swDecisions = await panel.locator('[data-region="collected-hops"] tbody tr').evaluateAll((rows) => rows.map((r) => `${r.getAttribute("data-decision")}: ${r.children[3]?.textContent}`));
check("the decision column names the gateway and the hop whose table has no route",
  JSON.stringify(swDecisions) === JSON.stringify(["gateway: its subnet\u2019s gateway", "stopped: no route"]), JSON.stringify(swDecisions));
check("the path's ending is the drop on the gateway, as a problem",
  /Dropped at R1: R1 has no route to 203\.0\.113\.50/.test(await panel.locator('[data-region="collected-hops"] .cv-trace-ending.cv-problem').innerText()));

// ------------------------------------------------ verify: against a traceroute
await field("Or from an address").fill("");
await field("Source").selectOption({ label: "ACC1" });
await field("Destination").fill("203.0.113.50");
await go.click();
await settle(page);
const measure = panel.locator('[data-region="measure"]');
await measure.locator("select").first().selectOption("cred-ssh");
await measure.locator("button", { hasText: "Measure from ACC1" }).click();
await settle(page);
const verifyAsk = await lastCall("collection_path");
check("the traceroute's hops are sent back to the builder to compare",
  JSON.stringify(verifyAsk?.request?.traceroute) === JSON.stringify(["198.51.100.2", "198.51.100.10", "203.0.113.50"]), JSON.stringify(verifyAsk?.request));
check("and the match is shown hop by hop", /matches the modeled path at 100%/.test(await panel.locator('[data-region="verify"]').innerText()));

// ------------------------------------------------ live: the devices asked now
await panel.locator("button", { hasText: "Ask the devices on this path" }).click();
await settle(page);
const liveAsk = await lastCall("collection_live");
// With no port typed none is sent: each device is dialled on its own, else
// on the one the run logged in to it on.
check("the live check is asked for the path, with the chosen login and no port nobody typed",
  liveAsk?.input?.runId === "col-1" && liveAsk.input.credentialId === "cred-ssh" && !("port" in liveAsk.input) && liveAsk.input.path === 0 && liveAsk.input.request.to === "203.0.113.50",
  JSON.stringify(liveAsk));
const liveText = await panel.locator('[data-region="live-answers"]').innerText();
check("each device's answer is held against the model", /agrees/.test(liveText) && /names 198\.51\.100\.2, the modeled next hop/.test(liveText), liveText);
await panel.locator('[data-field="live-port"]').fill("2222");
await panel.locator("button", { hasText: "Ask the devices on this path" }).click();
await settle(page);
check("and a port typed there goes with it", (await lastCall("collection_live"))?.input?.port === 2222, JSON.stringify((await lastCall("collection_live"))?.input));
check("a device not asked says why", /Not asked: the session failed \(auth\)/.test(liveText), liveText);
check("a skipped command says what it needed", (await panel.locator('[data-region="live-answers"]').textContent()).includes("needs the next hop's MAC"));

check("the port field, empty, shows the port the run logged in on, not 22",
  (await panel.locator('[data-field="live-port"]').getAttribute("placeholder")) === "2222", String(await panel.locator('[data-field="live-port"]').getAttribute("placeholder")));
check("and the text beside it says where the login is chosen: below it",
  /with the login chosen below/.test(await panel.locator('[data-region="live"]').innerText())
    && (await panel.locator('[data-region="live"]').evaluate((el) => el.getBoundingClientRect().top)) < (await measure.evaluate((el) => el.getBoundingClientRect().top)));

// ------------------------------------------------ exports
for (const [label, ext, needle] of [["Export JSON", "json", '"forward"'], ["Export CSV", "csv", "direction,path,hop,device"], ["Export markdown", "md", "# Path from"]]) {
  await panel.locator('[data-region="path-export"] button', { hasText: label }).click();
  await settle(page);
  const saved = await page.evaluate(() => window.__calls.filter((x) => x.cmd === "save_export").at(-1)?.args ?? null);
  const body = saved ? Buffer.from(saved.contentsB64, "base64").toString("utf8") : "";
  const target = await lastCall("pick_export_target");
  check(`${label} writes the path as ${ext}`, target?.filename?.endsWith(`.${ext}`) && body.includes(needle), `${target?.filename} ${body.slice(0, 80)}`);
}

// ------------------------------------------------ what-if
const simulate = panel.locator('[data-region="simulate"]');
await simulate.locator("summary").click();
await simulate.locator('label[data-down="device"]', { hasText: "CORE1" }).locator("input").check();
await settle(page);
check("marking a device down asks the builder again, with it down",
  JSON.stringify((await lastCall("collection_path"))?.request?.downDevices) === JSON.stringify(["CORE1"]), JSON.stringify(await lastCall("collection_path")));

// A link: each interface the path leaves a device by towards the next.
const links = simulate.locator('[data-region="simulate-links"] label[data-down="link"]');
check("the links on the path are offered, each an interface on a device",
  JSON.stringify(await links.allInnerTexts()) === JSON.stringify(["Gi1/0/49 on ACC1", "Gi1/2 on CORE1", "Gi1/0/50 on ACC1", "Gi1/2 on CORE2"]), JSON.stringify(await links.allInnerTexts()));
await links.filter({ hasText: "Gi1/0/50 on ACC1" }).locator("input").check();
await settle(page);
const linkAsk = await lastCall("collection_path");
check("marking a link down asks the builder again with that interface down, the device still down",
  JSON.stringify(linkAsk?.request?.downLinks) === JSON.stringify([{ device: "ACC1", interface: "Gi1/0/50" }]) && JSON.stringify(linkAsk?.request?.downDevices) === JSON.stringify(["CORE1"]),
  JSON.stringify(linkAsk));
check("and says what it was calculated without",
  /Calculated without: CORE1, Gi1\/0\/50 on ACC1/.test(await text()), (await simulate.textContent()) ?? "");
await links.filter({ hasText: "Gi1/0/50 on ACC1" }).locator("input").uncheck();
await settle(page);
check("taking the link back up asks without it",
  JSON.stringify((await lastCall("collection_path"))?.request?.downLinks) === JSON.stringify([]), JSON.stringify(await lastCall("collection_path")));

// ------------------------------------------------ while it works, and after the tab is left
{
  const paths = panel.locator('[data-region="trace-path"]');
  const lit = () => page.evaluate(() => window.__cvStore.getState().canvasHighlight?.size ?? 0);
  await simulate.locator('label[data-down="device"]', { hasText: "CORE1" }).locator("input").uncheck();
  await settle(page);
  check("a path is shown, and lit on the diagram", (await paths.count()) === 2 && (await lit()) > 0, `${await paths.count()} path(s), ${await lit()} lit`);

  // Another destination typed: the path there is is not that one's.
  await field("Destination").fill("203.0.113.10");
  await settle(page);
  check("under a new destination the last path is not shown, nor lit", (await paths.count()) === 0 && (await lit()) === 0, `${await paths.count()} path(s), ${await lit()} lit`);
  check("and the panel says whose path it holds", /The path from ACC1 to 203\.0\.113\.50 is shown again/.test((await panel.locator('[data-hint="path-other"]').textContent().catch(() => "")) ?? ""));
  await field("Destination").fill("203.0.113.50");
  await settle(page);
  check("asked for again it is there", (await paths.count()) === 2 && (await lit()) > 0);

  await field("Destination").fill("203.0.113.10");
  await page.evaluate(() => { window.__holdPath = true; });
  const run = panel.locator('[data-action="path-trace"]');
  await run.click();
  await settle(page);
  check("while a path is worked out the button says so and cannot be pressed again", (await run.innerText()) === "Working…" && (await run.isDisabled()), await run.innerText());
  check("and the panel names the question, with no path under it", /Working out the path from ACC1 to 203\.0\.113\.10/.test((await panel.locator('[data-hint="path-working"]').textContent().catch(() => "")) ?? "") && (await paths.count()) === 0);
  // The tab is left while it works, and the answer comes meanwhile.
  await page.locator(".cv-panel .cv-tabs button", { hasText: "Path check" }).click();
  await settle(page);
  await page.evaluate(() => { window.__holdPath = false; window.__letPathGo(); });
  await settle(page);
  check("away from the tab nothing is left lit", (await lit()) === 0, String(await lit()));
  await page.locator(".cv-panel .cv-tabs button", { hasText: "Path-Trace" }).click();
  await settle(page);
  check("back on the tab the source, the destination and the answer are there",
    (await field("Source").inputValue()) === "ACC1" && (await field("Destination").inputValue()) === "203.0.113.10" && (await paths.count()) >= 1 && (await run.innerText()) === "Run Path-Trace",
    `${await field("Source").inputValue()} to ${await field("Destination").inputValue()}, ${await paths.count()} path(s)`);
  check("and the path is lit on the diagram again", (await lit()) > 0, String(await lit()));

  // A diagnosis drawn since: a look at the tab does not take it off the
  // map, and a path asked for does.
  const tab = async (name) => { await page.locator(".cv-panel .cv-tabs button", { hasText: name }).click(); await settle(page); };
  const drawn = () => page.evaluate(() => { const s = window.__cvStore.getState(); return { diagnosis: s.diagnosis !== null, owner: s.highlightOwner }; });
  const diagnose = () => page.evaluate(() => {
    const s = window.__cvStore.getState();
    s.showDiagnosis({ id: "dx-1", depth: "quick", symptom: null, startedMs: 1756000000000, finishedMs: 1756000009000, cancelled: false, summary: [], passed: [], notChecked: [], diff: null, playbooks: [], plan: [], path: null, findings: [], causes: [], devices: [{ name: "ACC1" }, { name: "FGT1" }] });
    s.setCanvasHighlight(new Set(["a", "e"]), "diagnosis");
  });
  await tab("Path check");
  await diagnose();
  await settle(page);
  await tab("Path-Trace");
  check("a look at the tab leaves a diagnosis on the diagram, the kept path in the panel", (await paths.count()) >= 1 && JSON.stringify(await drawn()) === JSON.stringify({ diagnosis: true, owner: "diagnosis" }), JSON.stringify(await drawn()));
  await tab("Path check");
  check("and so does leaving it", JSON.stringify(await drawn()) === JSON.stringify({ diagnosis: true, owner: "diagnosis" }), JSON.stringify(await drawn()));
  await tab("Path-Trace");
  await run.click();
  await settle(page);
  check("a path asked for takes the diagram", JSON.stringify(await drawn()) === JSON.stringify({ diagnosis: false, owner: "path" }), JSON.stringify(await drawn()));

  // A device's answer about its leg is of the path it was asked on.
  await field("Destination").fill("203.0.113.50");
  await run.click();
  await settle(page);
  const askLeg = panel.locator(".cv-trace-leg button", { hasText: /^Ask ACC1$/ }).first();
  const said = panel.locator(".cv-trace-leg-answer");
  await askLeg.click();
  await settle(page);
  await page.evaluate(() => window.__legSaid());
  await settle(page);
  check("a device asked which leg it takes says so under its hop", /198\.51\.100\.77/.test(await said.first().textContent({ timeout: 500 }).catch(() => "")));
  await askLeg.click();
  await settle(page);
  if (!(await simulate.evaluate((el) => el.open))) await simulate.locator("summary").click();
  await simulate.locator('label[data-down="device"]', { hasText: "CORE1" }).locator("input").check();
  await settle(page);
  await page.evaluate(() => window.__legSaid());
  await settle(page);
  check("one that comes once another path is there is not put under that one", (await paths.count()) === 2 && (await said.count()) === 0, String(await said.count()));
  await simulate.locator('label[data-down="device"]', { hasText: "CORE1" }).locator("input").uncheck();
  await settle(page);

  // One that fails takes the last answer with it.
  await page.evaluate(() => { window.__holdPath = true; });
  await run.click();
  await settle(page);
  await page.evaluate(() => { window.__holdPath = false; window.__letPathGo("The run could not be read."); });
  await settle(page);
  check("a question that failed says why and shows no path", (await paths.count()) === 0 && /The run could not be read/.test(await text()) && !(await run.isDisabled()));
}

await browser.close();
console.log(failures === 0 ? "\nall checks passed" : `\n${failures} check(s) failed`);
process.exit(failures === 0 ? 0 : 1);
