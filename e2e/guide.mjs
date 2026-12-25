// The guided sample: opened from the project screen, its tour ticks
// each step off as it is done, through the real app with the bridge stubbed.
// Then the first-crawl tour that comes with Map a network: seed, login, run,
// review and diagram, each ticked from what was done, with nothing sent to a
// device until Discover is pressed; and Help shows the tour again.
// Invented names and documentation addresses.
//
//     npm run dev            # in another terminal
//     node e2e/guide.mjs
import { chromium, settle } from "./harness.mjs";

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
await settle(page);
await page.locator(".cv-sample", { hasText: "Guided tour" }).click();
await settle(page);

const guide = page.getByRole("complementary", { name: "Guided tour" });
check("the guided sample opens with its tour", (await guide.count()) === 1 && /0 of 6/.test(await guide.textContent()));
check("starting at the first step, explained", /Click Core switch/.test(await guide.textContent()));

// The tour's card is furniture over the drawing: the view a sample opens at
// leaves it a place, at every size of window, with nothing under it.
const underTour = (p) => p.evaluate(() => {
  const box = (e) => { const r = e.getBoundingClientRect(); return { l: r.left, t: r.top, r: r.right, b: r.bottom }; };
  const over = (a, b) => a.l < b.r && b.l < a.r && a.t < b.b && b.t < a.b;
  const pane = box(document.querySelector(".react-flow"));
  const card = box(document.querySelector(".cv-tour"));
  const nodes = [...document.querySelectorAll(".react-flow__node")].map((n) => ({ name: n.innerText.split("\n")[0], ...box(n) }));
  return { under: nodes.filter((n) => over(n, card)).map((n) => n.name), out: nodes.filter((n) => n.l < pane.l || n.t < pane.t || n.r > pane.r || n.b > pane.b).map((n) => n.name) };
});
for (const size of [{ width: 1600, height: 1000 }, { width: 1440, height: 900 }, { width: 1280, height: 760 }]) {
  const at = await browser.newPage({ viewport: size });
  await at.goto(URL, { waitUntil: "networkidle" });
  await settle(at);
  await at.locator(".cv-sample", { hasText: "Guided tour" }).click();
  await settle(at);
  const got = await underTour(at);
  check(`at ${size.width} x ${size.height} no device of the sample is under the tour's card, and all are in sight`, got.under.length === 0 && got.out.length === 0, JSON.stringify(got));
  await at.close();
}

const st = (fn, arg) => page.evaluate(fn, arg);
await st(() => {
  const s = window.__cvStore.getState();
  const core = s.doc.pages[0].nodes.find((n) => n.data.label === "Core switch");
  s.onNodesChange(s.doc.pages[0].nodes.map((n) => ({ type: "select", id: n.id, selected: n.id === core.id })));
});
await settle(page);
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
await settle(page);
check("reading a link does too, and its ports show the errors it hides", /2 of 6/.test(await guide.textContent()) && /790 CRC/.test(await page.locator(".cv-inspector").textContent()), (await guide.textContent()).slice(0, 80));
if (process.env.SHOT) await page.screenshot({ path: process.env.SHOT });

await page.locator("button", { hasText: "Start checks" }).first().click();
await settle(page);
await st(() => {
  const s = window.__cvStore.getState();
  const emit = (e) => window.__cvEmit("corelens://engine", e);
  s.doc.probes.forEach((p, i) => emit({ kind: "sample", session_id: "s1", status: p.target === "127.0.0.1" ? "healthy" : "down",
    result: { probe_id: p.id, timestamp_ms: 1000 + i, outcome: p.target === "127.0.0.1" ? "success" : "timeout", rtt_ms: null, resolved: [], summary: "", error_message: null } }));
});
await settle(page);
check("validation and its answers tick off two more", /4 of 6/.test(await guide.textContent()));

await page.keyboard.press("Control+k");
await settle(page);
check("opening search is the fifth", /5 of 6/.test(await guide.textContent()));
{
  // As the step says it: what is typed, then Enter, ends on the device.
  const drawn = () => st(() => window.__cvStore.getState().doc.pages[0].nodes.length);
  const before = await drawn();
  await page.keyboard.type("acc sw");
  await settle(page);
  await page.keyboard.press("Enter");
  await settle(page);
  const chosen = await st(() => window.__cvStore.getState().doc.pages[0].nodes.filter((n) => n.selected).map((n) => n.data.label));
  check("what the step says to type goes to the device, and adds nothing to the drawing", JSON.stringify(chosen) === '["Access switch 1"]' && (await drawn()) === before, JSON.stringify({ chosen, before, now: await drawn() }));
}

// The tour is furniture: on the light ground its own text stays readable.
await st(() => window.__cvStore.getState().setSettings({ ground: "light" }));
await settle(page);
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
await settle(page);

const kept = await st(() => window.__cvStore.getState().doc.guide.done);
check("what was done is kept on the project", JSON.stringify(kept) === JSON.stringify(["select", "link", "validate", "answer", "search"]), JSON.stringify(kept));
const card = await guide.boundingBox();
await guide.getByRole("button", { name: "Hide the tour" }).click();
await settle(page);
check("and the tour hides for good", (await guide.count()) === 0 && (await st(() => window.__cvStore.getState().doc.guide.hidden)) === true);

// Shown again on a project somebody is at work in, it leaves the view alone.
{
  const view = () => st(() => document.querySelector(".react-flow__viewport").style.transform);
  const before = await view();
  // Moves the drawing so that the device last gone to is where the card was.
  const device = await page.locator(".react-flow__node", { hasText: "Access switch 1" }).first().boundingBox();
  await page.keyboard.down("Space");
  await page.mouse.move(device.x + device.width / 2, device.y + device.height / 2);
  await page.mouse.down();
  await page.mouse.move(card.x + card.width / 2, card.y + card.height / 2, { steps: 8 });
  await page.mouse.up();
  await page.keyboard.up("Space");
  await settle(page);
  const near = await view();
  const under = async () => (await underTour(page)).under;
  await page.locator('[data-region="help"]').first().click();
  await settle(page);
  await page.locator('.cv-helpscreen [data-action="tour-again"]').click();
  await settle(page);
  check("shown again from Help, the tour is there and the view the person had is kept", near !== before && (await guide.count()) === 1 && (await under()).length > 0 && (await view()) === near, JSON.stringify({ before, near, now: await view(), under: await under() }));
}

// ------------------------------------------------ the first-crawl tour
{
  const crawlPage = await browser.newPage({ viewport: { width: 1600, height: 1000 } });
  const backend = (more) => {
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
          devices: [device("TOUR-CORE", "192.0.2.10", "switch", 0), device("TOUR-EDGE", "192.0.2.1", "router", 1), ...Array.from({ length: more }, (_, i) => device(`TOUR-ACC-${i + 1}`, `192.0.2.${20 + i}`, "switch", 1))] });
        return Promise.resolve([]);
      },
    };
  };
  await crawlPage.addInitScript(backend, 0);
  crawlPage.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
  await crawlPage.goto(URL, { waitUntil: "networkidle" });
  await settle(crawlPage);
  const tour = crawlPage.locator('.cv-tour[data-tour="crawl"]');
  const text = async () => (await tour.textContent()) ?? "";
  // Anything that would reach a device: a crawl, a collection, checks, a sweep, a backup.
  const sent = () => crawlPage.evaluate(() => window.__calls.filter((c) => /^(start_|run_|probe_|ping|connect_|open_ssh|backup)/.test(c)));

  await crawlPage.locator('[data-region="start-map"] input').fill("192.0.2.10");
  await crawlPage.locator('[data-region="start-map"] button[type="submit"]').click();
  await settle(crawlPage);
  check("Map a network opens its project with the first-crawl tour", (await tour.count()) === 1
    && JSON.stringify(await crawlPage.evaluate(() => window.__cvStore.getState().doc.guide)) === JSON.stringify({ kind: "crawl", done: ["seed"] }),
    JSON.stringify(await crawlPage.evaluate(() => window.__cvStore.getState().doc.guide)));
  check("Discover holds the seed it was given", (await crawlPage.locator('[data-step="seeds"] input').first().inputValue()) === "192.0.2.10");
  check("so the seed is ticked off and the login is next, explained", /1 of 5/.test(await text()) && /Under How to log in/.test(await text()), (await text()).slice(0, 160));
  check("and nothing has been sent to a device", (await sent()).length === 0, JSON.stringify(await sent()));

  const logins = crawlPage.locator('[data-step="logins"]');
  await logins.locator("label", { hasText: /^Username/ }).locator("input").first().fill("tour-user");
  await settle(crawlPage);
  check("a username alone is not a login yet", /1 of 5/.test(await text()));
  await logins.locator("label", { hasText: /^Password/ }).locator("input").first().fill("not-a-real-password");
  await settle(crawlPage);
  check("with a password it is, and the run is next", /2 of 5/.test(await text()) && /Press Discover/.test(await text()), (await text()).slice(0, 160));
  check("the tour starts no crawl of its own", (await sent()).length === 0, JSON.stringify(await sent()));
  check("and keeps nothing typed", !JSON.stringify(await crawlPage.evaluate(() => window.__cvStore.getState().doc)).includes("not-a-real-password"));

  await crawlPage.locator('[data-region="crawl-start"]').click();
  await settle(crawlPage);
  check("pressing Discover starts the run, once", JSON.stringify(await sent()) === JSON.stringify(["start_collection"]), JSON.stringify(await sent()));
  check("and ticks the run off", /3 of 5/.test(await text()) && /Add to diagram/.test(await text()), (await text()).slice(0, 160));

  await crawlPage.evaluate(() => {
    window.__cvEmit("corelens://collection", { kind: "started", runId: "col-tour", targets: 1 });
    window.__cvEmit("corelens://collection", { kind: "finished", runId: "col-tour", devices: 2, failed: 0, cancelled: false });
  });
  await settle(crawlPage);
  check("when it ends, the review is next", /3 of 5/.test(await text()) && (await crawlPage.locator("tr", { hasText: "TOUR-CORE" }).count()) >= 1);

  await crawlPage.locator("button", { hasText: /^Add 2 to diagram$/ }).click();
  await settle(crawlPage);
  check("listing the changes ticks the review off", /4 of 5/.test(await text()) && /press Apply/.test(await text()), (await text()).slice(0, 160));
  check("with nothing drawn yet", (await crawlPage.evaluate(() => window.__cvStore.getState().doc.pages.flatMap((p) => p.nodes).filter((n) => n.type === "device").length)) === 0);

  await crawlPage.locator("button", { hasText: /^Apply \d+ changes?$/ }).click();
  await settle(crawlPage);
  const drawn = await crawlPage.evaluate(() => window.__cvStore.getState().doc.pages.flatMap((p) => p.nodes).filter((n) => n.type === "device").map((n) => n.data.label).sort());
  check("applying draws the devices", JSON.stringify(drawn) === JSON.stringify(["TOUR-CORE", "TOUR-EDGE"]), JSON.stringify(drawn));
  check("none of them under the tour's card, and all in sight", await (async () => { const got = await underTour(crawlPage); return got.under.length === 0 && got.out.length === 0; })(), JSON.stringify(await underTour(crawlPage)));
  check("and finishes the tour", /5 of 5/.test(await text()) && /That is your first crawl/.test(await text()), (await text()).slice(0, 200));
  check("each step kept on the project, in order",
    JSON.stringify(await crawlPage.evaluate(() => window.__cvStore.getState().doc.guide.done)) === JSON.stringify(["seed", "login", "run", "review", "diagram"]));
  check("with one run started in all, by the person", JSON.stringify(await sent()) === JSON.stringify(["start_collection"]), JSON.stringify(await sent()));

  await tour.getByRole("button", { name: "Hide the tour" }).click();
  await settle(crawlPage);
  check("the tour hides", (await tour.count()) === 0);

  await crawlPage.locator('[data-region="help"]').first().click();
  await settle(crawlPage);
  const again = crawlPage.locator('.cv-helpscreen [data-action="tour-again"]');
  check("Help offers the tour again", (await again.count()) === 1 && (await again.innerText()) === "Show the tour again");
  await again.click();
  await settle(crawlPage);
  const guideNow = await crawlPage.evaluate(() => window.__cvStore.getState().doc.guide);
  check("which closes Help and shows it from the start", (await crawlPage.locator(".cv-helpscreen").count()) === 0 && (await tour.count()) === 1
    && guideNow.kind === "crawl" && guideNow.hidden === undefined, JSON.stringify(guideNow));
  check("ticking again only what is true now: the form, the run's result, the diagram", /4 of 5/.test(await text()) && /tick the devices to keep/.test(await text()), (await text()).slice(0, 200));
  check("Discover is open beside it", await crawlPage.locator('[data-step="seeds"]').first().isVisible());
  check("and showing it again starts nothing", JSON.stringify(await sent()) === JSON.stringify(["start_collection"]), JSON.stringify(await sent()));

  // A discovery large enough to fill the canvas it is drawn on.
  for (const size of [{ width: 1600, height: 1000 }, { width: 1440, height: 900 }]) for (const more of [10, 28]) {
    const at = await browser.newPage({ viewport: size });
    await at.addInitScript(backend, more);
    await at.goto(URL, { waitUntil: "networkidle" });
    await settle(at);
    await at.locator('[data-region="start-map"] input').fill("192.0.2.10");
    await at.locator('[data-region="start-map"] button[type="submit"]').click();
    await settle(at);
    const login = at.locator('[data-step="logins"]');
    await login.locator("label", { hasText: /^Username/ }).locator("input").first().fill("tour-user");
    await login.locator("label", { hasText: /^Password/ }).locator("input").first().fill("not-a-real-password");
    await at.locator('[data-region="crawl-start"]').click();
    await settle(at);
    await at.evaluate((n) => {
      window.__cvEmit("corelens://collection", { kind: "started", runId: "col-tour", targets: 1 });
      window.__cvEmit("corelens://collection", { kind: "finished", runId: "col-tour", devices: n, failed: 0, cancelled: false });
    }, 2 + more);
    await settle(at);
    await at.locator("button", { hasText: /^Add \d+ to diagram$/ }).click();
    await settle(at);
    await at.locator("button", { hasText: /^Apply \d+ changes?$/ }).click();
    await settle(at);
    const got = await underTour(at);
    check(`at ${size.width} x ${size.height} none of the ${2 + more} devices a first discovery draws is under the tour's card, and all are in sight`, got.under.length === 0 && got.out.length === 0, JSON.stringify(got));
    if (process.env.SHOTS) await at.screenshot({ path: `${process.env.SHOTS}/tour-${size.width}-${more}.png` });
    await at.close();
  }

  // A mapped network whose tour was never hidden opens as any other does:
  // none of that tour's steps is on the drawing.
  {
    const opensAt = async (guide) => {
      await crawlPage.evaluate(async (guide) => {
        const store = window.__cvStore;
        store.setState({ dirty: false });
        await store.getState().closeProject();
        const nodes = Array.from({ length: 84 }, (_, i) => ({ id: `m${i}`, type: "device", position: { x: (i % 12) * 170, y: Math.floor(i / 12) * 190 }, width: 76, height: 76,
          data: { label: `MAP-SW${i}`, deviceType: "access-switch", tags: [], locked: false, maintenance: false, showDetails: true, addresses: [] } }));
        const edges = nodes.slice(12).map((n, i) => ({ id: `l${i}`, source: `m${i % 12}`, target: n.id, data: {} }));
        const canvas = { gridEnabled: true, snapEnabled: true, minimap: true, nodeStyle: "glyph" };
        await store.getState().createProject({ name: "Mapped" }, { activePageId: "p1", probes: [], pages: [{ id: "p1", name: "Page 1", canvas, nodes, edges }], ...(guide ? { guide } : {}) });
      }, guide);
      await settle(crawlPage);
      return crawlPage.evaluate(() => document.querySelector(".react-flow__viewport").style.transform);
    };
    const plain = await opensAt(null);
    const toured = await opensAt({ kind: "crawl", done: ["seed", "login", "run", "review", "diagram"] });
    check("a mapped network with its tour still shown opens at the view it has without one", (await tour.count()) === 1 && toured === plain, JSON.stringify({ plain, toured }));
  }
  await crawlPage.close();
}

await browser.close();
console.log(failures ? `\n${failures} check(s) failed` : "\nall checks passed");
process.exit(failures ? 1 : 0);
