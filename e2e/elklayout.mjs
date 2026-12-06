// The layered (ELK) layout, driven through the real app: chosen from the
// Arrange menu, run in its worker, devices moved top-down by tier, a
// locked device left where it is, one Undo putting everything back, and
// Stop ending a run that has not finished with nothing moved.
// Invented names and documentation addresses only.
//
//     npm run dev            # in another terminal
//     node e2e/elklayout.mjs
import { chromium, settle } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const device = (id, x, y, deviceType, over = {}) => ({
  id, type: "device", position: { x, y }, width: 76, height: 76,
  data: { label: id.toUpperCase(), deviceType, tags: [], addresses: [], locked: false, maintenance: false, showDetails: false, ...over },
});
const link = (id, source, target) => ({
  id, source, target, type: "live",
  data: { sourcePortLabel: "", targetPortLabel: "", label: "", pathType: "straight", direction: "none", width: 2,
    color: "#2fbf6b", enabled: true, maintenance: false, healthRule: { type: "manual", manualStatus: "unknown" } },
});

// A firewall pair, a core pair, two distribution switches and four
// dual-homed access switches, scattered the way a crawl leaves them. The
// second core is locked.
const nodes = [
  device("fw1", 700, 600, "firewall"), device("fw2", 100, 500, "firewall"),
  device("core1", 900, 60, "core-switch"), device("core2", 420, 380, "core-switch", { locked: true }),
  device("dist1", 60, 60, "distribution-switch"), device("dist2", 1000, 520, "distribution-switch"),
  device("acc1", 300, 40, "access-switch"), device("acc2", 640, 200, "access-switch"),
  device("acc3", 200, 300, "access-switch"), device("acc4", 860, 330, "access-switch"),
];
const edges = [
  link("f1", "fw1", "core1"), link("f2", "fw2", "core2"), link("f3", "fw1", "core2"), link("f4", "fw2", "core1"),
  link("c1", "core1", "dist1"), link("c2", "core2", "dist1"), link("c3", "core1", "dist2"), link("c4", "core2", "dist2"),
  ...["acc1", "acc2", "acc3", "acc4"].flatMap((a) => [link(`${a}-1`, "dist1", a), link(`${a}-2`, "dist2", a)]),
];
const project = {
  meta: { id: "elk", name: "Layered", createdAt: NOW, updatedAt: NOW },
  document: { nodes, edges, probes: [], canvas: {} },
};

const browser = await chromium.launch();

async function open({ hangWorker = false } = {}) {
  const page = await browser.newPage({ viewport: { width: 1500, height: 950 } });
  await page.addInitScript(({ p }) => {
    let next = 1;
    window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
    window.__TAURI_INTERNALS__ = {
      transformCallback() { return next++; },
      invoke(cmd) {
        if (cmd === "plugin:event|listen") return Promise.resolve(next++);
        const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "",
          description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
        if (cmd === "list_projects") return Promise.resolve([meta]);
        if (cmd === "load_project") return Promise.resolve({ meta, document_version: 1, document: p.document });
        if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1" });
        return Promise.resolve([]);
      },
    };
  }, { p: project });
  page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
  // A worker that never answers: the run stays going until it is stopped.
  // Only the worker's own file: the module that names its address (`?url`)
  // is left alone.
  if (hangWorker) await page.route((u) => /elk-worker[^/]*\.js$/.test(u.pathname) && u.search === "", (route) => route.fulfill({ contentType: "text/javascript", body: "self.onmessage = function () {};" }));
  await page.goto(URL, { waitUntil: "networkidle" });
  await settle(page);
  await page.locator(".cv-project-open").first().click();
  await settle(page);
  return page;
}

const where = (page) => page.evaluate(() =>
  Object.fromEntries(window.__cvStore.getState().doc.pages[0].nodes.map((n) => [n.id, { x: Math.round(n.position.x), y: Math.round(n.position.y) }])));
const status = (page) => page.evaluate(() => window.__cvStore.getState().statusMessage ?? "");
const busy = (page) => page.evaluate(() => window.__cvStore.getState().elkBusy);
const chooseElk = async (page) => {
  await page.locator('[data-region="arrange-menu"]').click();
  await settle(page);
  const item = page.locator('[data-region="layout-elk"]');
  check("the Arrange menu offers Layered (ELK)", (await item.count()) === 1 && /Layered \(ELK\)/.test(await item.innerText()));
  check("with a hint saying what it does", /crossing links/.test((await item.getAttribute("title")) ?? ""));
  await item.click();
};

// ----------------------------------------------------------- a whole run
{
  const page = await open();
  const before = await where(page);
  await chooseElk(page);
  let done = false;
  for (let i = 0; i < 100 && !done; i += 1) {
    await settle(page);
    done = !(await busy(page)) && /^Laid out .* with ELK\./.test(await status(page));
  }
  check("the layout finishes and says so", done, await status(page));
  const after = await where(page);
  const moved = Object.keys(before).filter((id) => before[id].x !== after[id].x || before[id].y !== after[id].y);
  check("the devices moved", moved.length >= 8, `${moved.length} moved`);
  check("the locked core did not move", after.core2.x === before.core2.x && after.core2.y === before.core2.y, JSON.stringify(after.core2));
  check("the firewalls sit above the cores, the cores above distribution, distribution above access",
    after.fw1.y < after.core1.y && after.core1.y < after.dist1.y && after.dist1.y < after.acc1.y,
    JSON.stringify({ fw1: after.fw1.y, core1: after.core1.y, dist1: after.dist1.y, acc1: after.acc1.y }));
  check("each tier is one row", after.core1.y === after.core2.y && after.dist1.y === after.dist2.y && new Set(["acc1", "acc2", "acc3", "acc4"].map((a) => after[a].y)).size === 1);
  check("the devices on screen moved too",
    await page.locator('.react-flow__node[data-id="acc1"]').evaluate((el, y) => el.style.transform.includes(`${y}px`), after.acc1.y));
  await page.evaluate(() => document.activeElement?.blur());
  await page.mouse.click(1300, 800);
  await page.keyboard.press("Control+z");
  await settle(page);
  const undone = await where(page);
  check("one Undo puts every device back", JSON.stringify(undone) === JSON.stringify(before), JSON.stringify(undone));
  await page.close();
}

// ------------------------------------------------------------- stopping
{
  const page = await open({ hangWorker: true });
  const before = await where(page);
  await chooseElk(page);
  // The worker never answers, so the page does not come to rest: wait for
  // the run to have started (the Stop button appears with elkBusy, after
  // the status line is set) instead.
  await page.locator('[data-region="elk-stop"]').waitFor();
  check("while it runs, the status line says so", /Laying out with ELK/.test(await status(page)), await status(page));
  const stop = page.locator('[data-region="elk-stop"]');
  check("and a Stop button is shown", (await stop.count()) === 1);
  await page.locator('[data-region="arrange-menu"]').click();
  await page.locator('[data-region="layout-elk"]').waitFor();
  check("Layered (ELK) cannot be started twice", await page.locator('[data-region="layout-elk"]').isDisabled());
  await page.keyboard.press("Escape");
  if (await stop.count()) await stop.click();
  await settle(page);
  check("Stop ends the run", !(await busy(page)) && (await stop.count()) === 0);
  check("and says nothing was moved", /stopped\. Nothing was moved/.test(await status(page)), await status(page));
  check("nothing moved", JSON.stringify(await where(page)) === JSON.stringify(before));
  check("nothing was added to undo", await page.evaluate(() => window.__cvStore.getState().past.length === 0));
  await page.close();
}

await browser.close();
console.log(failures ? `${failures} failed` : "all passed");
process.exit(failures ? 1 : 0);
