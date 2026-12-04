// The guided sample: opened from the project screen, its tour ticks
// each step off as it is done, through the real app with the bridge stubbed.
// Then the first-crawl tour that comes with Map a network: seed, login, run,
// review and diagram, each ticked from what was done, with nothing sent to a
// device until Discover is pressed; and Help shows the tour again.
// Invented names and documentation addresses.
//
//     npm run dev            # in another terminal
//     node e2e/guide.mjs
import { chromium } from "playwright";

const URL = process.env.CV_URL ?? "http://localhost:5173/";

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1600, height: 1000 } });
await page.addInitScript(() => {
  const listeners = {}, callbacks = {};
  let next = 1;
  let saved = null;
  window.__cvEmit = (event, payload) => {
    const id = listeners[event];
    if (id && callbacks[id]) callbacks[id]({ event, id, payload });
  };
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback(cb) { const id = next++; callbacks[id] = cb; return id; },
    invoke(cmd, args) {
      if (cmd === "plugin:event|listen") { listeners[args.event] = args.handler; return Promise.resolve(next++); }
      if (cmd === "list_projects") return Promise.resolve(saved ? [saved.meta] : []);
      if (cmd === "save_project") { saved = args.package; return Promise.resolve(null); }
      if (cmd === "load_project") return Promise.resolve(saved);
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1", welcomeSeen: "1" });
      if (cmd === "vault_status") return Promise.resolve({ exists: false, unlocked: false, credentials: 0, minimumPassphrase: 12 });
      if (cmd === "start_validation") return Promise.resolve({ session_id: "s1", project_id: args.projectId, state: "running", probe_count: args.probes.length });
      return Promise.resolve([]);
    },
  };
});
page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
await page.goto(URL, { waitUntil: "networkidle" });
await page.locator(".cv-sample", { hasText: "Guided tour" }).click();
await page.waitForTimeout(1200);

const guide = page.getByRole("complementary", { name: "Guided tour" });
check("the guided sample opens with its tour", (await guide.count()) === 1 && /0 of 6/.test(await guide.textContent()));
check("starting at the first step, explained", /Click Core switch/.test(await guide.textContent()));

const st = (fn, arg) => page.evaluate(fn, arg);
await st(() => {
  const s = window.__cvStore.getState();
  const core = s.doc.pages[0].nodes.find((n) => n.data.label === "Core switch");
  s.onNodesChange(s.doc.pages[0].nodes.map((n) => ({ type: "select", id: n.id, selected: n.id === core.id })));
});
await page.waitForTimeout(300);
check("picking a device ticks it off and moves on", /1 of 6/.test(await guide.textContent()) && /Click the line/.test(await guide.textContent()));

await st(() => {
  const s = window.__cvStore.getState();
  const nodes = s.doc.pages[0].nodes;
  const id = (label) => nodes.find((n) => n.data.label === label).id;
  const edge = s.doc.pages[0].edges.find((e) => e.source === id("Core switch") && e.target === id("Access switch 1"));
  s.onNodesChange(nodes.map((n) => ({ type: "select", id: n.id, selected: false })));
  s.onEdgesChange(s.doc.pages[0].edges.map((e) => ({ type: "select", id: e.id, selected: e.id === edge.id })));
  s.select(null, edge.id);
});
await page.waitForTimeout(400);
check("reading a link does too, and its ports show the errors it hides", /2 of 6/.test(await guide.textContent()) && /790 CRC/.test(await page.locator(".cv-inspector").textContent()), (await guide.textContent()).slice(0, 80));
if (process.env.SHOT) await page.screenshot({ path: process.env.SHOT });

await page.locator("button", { hasText: "Start checks" }).first().click();
await page.waitForTimeout(400);
await st(() => {
  const s = window.__cvStore.getState();
  const emit = (e) => window.__cvEmit("corelens://engine", e);
  s.doc.probes.forEach((p, i) => emit({ kind: "sample", session_id: "s1", status: p.target === "127.0.0.1" ? "healthy" : "down",
    result: { probe_id: p.id, timestamp_ms: 1000 + i, outcome: p.target === "127.0.0.1" ? "success" : "timeout", rtt_ms: null, resolved: [], summary: "", error_message: null } }));
});
await page.waitForTimeout(400);
check("validation and its answers tick off two more", /4 of 6/.test(await guide.textContent()));

await page.keyboard.press("Control+k");
await page.waitForTimeout(300);
await page.keyboard.press("Escape");
await page.waitForTimeout(200);
check("opening search is the fifth", /5 of 6/.test(await guide.textContent()));

// The tour is furniture: on the light ground its own text stays readable.
await st(() => window.__cvStore.getState().setSettings({ ground: "light" }));
await page.waitForTimeout(250);
{
  const ratio = await guide.locator("header strong").evaluate((el) => {
    const rgb = (c) => { const p = c.match(/rgba?\(([^)]+)\)/)[1].split(/[ ,/]+/).map(Number); return { r: p[0], g: p[1], b: p[2], a: p[3] ?? 1 }; };
    const lum = ({ r, g, b }) => { const f = (v) => { v /= 255; return v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4; }; return 0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b); };
    let p = el, bg = null;
    while (p && p.nodeType === 1) { const b = rgb(getComputedStyle(p).backgroundColor); if (b.a > 0.6) { bg = b; break; } p = p.parentElement; }
    const a = lum(rgb(getComputedStyle(el).color)), b = lum(bg ?? { r: 0, g: 0, b: 0 });
    return (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
  });
  check("the tour's title can be read on the light ground", ratio >= 4.5, ratio.toFixed(1));
}
await st(() => window.__cvStore.getState().setSettings({ ground: "dark" }));
await page.waitForTimeout(150);

const kept = await st(() => window.__cvStore.getState().doc.guide.done);
check("what was done is kept on the project", JSON.stringify(kept) === JSON.stringify(["select", "link", "validate", "answer", "search"]), JSON.stringify(kept));
await guide.getByRole("button", { name: "Hide the tour" }).click();
await page.waitForTimeout(200);
check("and the tour hides for good", (await guide.count()) === 0 && (await st(() => window.__cvStore.getState().doc.guide.hidden)) === true);

// ------------------------------------------------ the first-crawl tour
{
  const crawlPage = await browser.newPage({ viewport: { width: 1600, height: 1000 } });
  await crawlPage.addInitScript(() => {
    const listeners = {}, callbacks = {};
    let next = 1;
    let saved = null;
    window.__calls = [];
    window.__cvEmit = (event, payload) => {
      for (const id of listeners[event] ?? []) if (callbacks[id]) callbacks[id]({ event, id, payload });
    };
    window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
    const device = (hostname, address, klass, hops) => ({ hostname, address, addresses: [{ ip: address, interface: null, isManagement: true }], probeTarget: address,
      class: klass, platform: null, serial: null, version: null, neighbors: [], hops, reachedBy: "ssh", attached: [], portChannels: [],
      defaultNextHop: null, stack: null, routes: [], dnsName: null, evidence: {} });
    window.__TAURI_INTERNALS__ = {
      transformCallback(cb) { const id = next++; callbacks[id] = cb; return id; },
      invoke(cmd, args) {
        if (cmd === "plugin:event|listen") { (listeners[args.event] ??= []).push(args.handler); return Promise.resolve(next++); }
        window.__calls.push(cmd);
        if (cmd === "list_projects") return Promise.resolve(saved ? [saved.meta] : []);
        if (cmd === "save_project") { saved = args.package; return Promise.resolve(null); }
        if (cmd === "load_project") return Promise.resolve(saved);
        if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1" });
        if (cmd === "vault_status") return Promise.resolve({ exists: false, unlocked: false, credentials: 0, minimumPassphrase: 12 });
        if (cmd === "start_collection") return Promise.resolve("col-tour");
        if (cmd === "collection_topology") return Promise.resolve({ crawlRunId: "topo-col-tour", leftOut: null, notVisited: [],
          graph: { nodes: [], links: [], l3: [], overlays: [], endpoints: [], findings: [] },
          devices: [device("TOUR-CORE", "192.0.2.10", "switch", 0), device("TOUR-EDGE", "192.0.2.1", "router", 1)] });
        return Promise.resolve([]);
      },
    };
  });
  crawlPage.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
  await crawlPage.goto(URL, { waitUntil: "networkidle" });
  const tour = crawlPage.locator('.cv-tour[data-tour="crawl"]');
  const text = async () => (await tour.textContent()) ?? "";
  // Anything that would reach a device: a crawl, a collection, checks, a sweep, a backup.
  const sent = () => crawlPage.evaluate(() => window.__calls.filter((c) => /^(start_|run_|probe_|ping|connect_|open_ssh|backup)/.test(c)));

  await crawlPage.locator('[data-region="start-map"] input').fill("192.0.2.10");
  await crawlPage.locator('[data-region="start-map"] button[type="submit"]').click();
  await crawlPage.waitForTimeout(1500);
  check("Map a network opens its project with the first-crawl tour", (await tour.count()) === 1
    && JSON.stringify(await crawlPage.evaluate(() => window.__cvStore.getState().doc.guide)) === JSON.stringify({ kind: "crawl", done: ["seed"] }),
    JSON.stringify(await crawlPage.evaluate(() => window.__cvStore.getState().doc.guide)));
  check("Discover holds the seed it was given", (await crawlPage.locator('[data-step="seeds"] input').first().inputValue()) === "192.0.2.10");
  check("so the seed is ticked off and the login is next, explained", /1 of 5/.test(await text()) && /Under How to log in/.test(await text()), (await text()).slice(0, 160));
  check("and nothing has been sent to a device", (await sent()).length === 0, JSON.stringify(await sent()));

  const logins = crawlPage.locator('[data-step="logins"]');
  await logins.locator("label", { hasText: /^Username/ }).locator("input").first().fill("tour-user");
  await crawlPage.waitForTimeout(200);
  check("a username alone is not a login yet", /1 of 5/.test(await text()));
  await logins.locator("label", { hasText: /^Password/ }).locator("input").first().fill("not-a-real-password");
  await crawlPage.waitForTimeout(300);
  check("with a password it is, and the run is next", /2 of 5/.test(await text()) && /Press Discover/.test(await text()), (await text()).slice(0, 160));
  check("the tour starts no crawl of its own", (await sent()).length === 0, JSON.stringify(await sent()));
  check("and keeps nothing typed", !JSON.stringify(await crawlPage.evaluate(() => window.__cvStore.getState().doc)).includes("not-a-real-password"));

  await crawlPage.locator('[data-region="crawl-start"]').click();
  await crawlPage.waitForTimeout(400);
  check("pressing Discover starts the run, once", JSON.stringify(await sent()) === JSON.stringify(["start_collection"]), JSON.stringify(await sent()));
  check("and ticks the run off", /3 of 5/.test(await text()) && /Add to diagram/.test(await text()), (await text()).slice(0, 160));

  await crawlPage.evaluate(() => {
    window.__cvEmit("corelens://collection", { kind: "started", runId: "col-tour", targets: 1 });
    window.__cvEmit("corelens://collection", { kind: "finished", runId: "col-tour", devices: 2, failed: 0, cancelled: false });
  });
  await crawlPage.waitForTimeout(600);
  check("when it ends, the review is next", /3 of 5/.test(await text()) && (await crawlPage.locator("tr", { hasText: "TOUR-CORE" }).count()) >= 1);

  await crawlPage.locator("button", { hasText: /^Add 2 to diagram$/ }).click();
  await crawlPage.waitForTimeout(400);
  check("listing the changes ticks the review off", /4 of 5/.test(await text()) && /press Apply/.test(await text()), (await text()).slice(0, 160));
  check("with nothing drawn yet", (await crawlPage.evaluate(() => window.__cvStore.getState().doc.pages.flatMap((p) => p.nodes).filter((n) => n.type === "device").length)) === 0);

  await crawlPage.locator("button", { hasText: /^Apply \d+ changes?$/ }).click();
  await crawlPage.waitForTimeout(500);
  const drawn = await crawlPage.evaluate(() => window.__cvStore.getState().doc.pages.flatMap((p) => p.nodes).filter((n) => n.type === "device").map((n) => n.data.label).sort());
  check("applying draws the devices", JSON.stringify(drawn) === JSON.stringify(["TOUR-CORE", "TOUR-EDGE"]), JSON.stringify(drawn));
  check("and finishes the tour", /5 of 5/.test(await text()) && /That is your first crawl/.test(await text()), (await text()).slice(0, 200));
  check("each step kept on the project, in order",
    JSON.stringify(await crawlPage.evaluate(() => window.__cvStore.getState().doc.guide.done)) === JSON.stringify(["seed", "login", "run", "review", "diagram"]));
  check("with one run started in all, by the person", JSON.stringify(await sent()) === JSON.stringify(["start_collection"]), JSON.stringify(await sent()));

  await tour.getByRole("button", { name: "Hide the tour" }).click();
  await crawlPage.waitForTimeout(200);
  check("the tour hides", (await tour.count()) === 0);

  await crawlPage.locator('[data-region="help"]').first().click();
  await crawlPage.waitForTimeout(500);
  const again = crawlPage.locator('.cv-helpscreen [data-action="tour-again"]');
  check("Help offers the tour again", (await again.count()) === 1 && (await again.innerText()) === "Show the tour again");
  await again.click();
  await crawlPage.waitForTimeout(500);
  const guideNow = await crawlPage.evaluate(() => window.__cvStore.getState().doc.guide);
  check("which closes Help and shows it from the start", (await crawlPage.locator(".cv-helpscreen").count()) === 0 && (await tour.count()) === 1
    && guideNow.kind === "crawl" && guideNow.hidden === undefined, JSON.stringify(guideNow));
  check("ticking again only what is true now: the form, the run's result, the diagram", /4 of 5/.test(await text()) && /tick the devices to keep/.test(await text()), (await text()).slice(0, 200));
  check("Discover is open beside it", await crawlPage.locator('[data-step="seeds"]').first().isVisible());
  check("and showing it again starts nothing", JSON.stringify(await sent()) === JSON.stringify(["start_collection"]), JSON.stringify(await sent()));
  await crawlPage.close();
}

await browser.close();
console.log(failures ? `\n${failures} check(s) failed` : "\nall checks passed");
process.exit(failures ? 1 : 0);
