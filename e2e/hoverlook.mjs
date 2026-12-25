// Moving the pointer over the diagram changes nothing but the link under it.
//
// "The picture fades out and becomes glare when I move the mouse around": on
// a dense page every few pixels of a sweep cross a link, and pointing at a
// link used to fade every other one. The diagram flickered between drawn
// and washed out for as long as the pointer moved. What a pointer may change
// is the look of the one thing it is on.
//
// A meshed page of switches with curved links, bundles and port labels, on
// the light ground and in Blueprint Classic. Checked while the pointer moves
// across it: no link, device or label other than the one pointed at changes
// its opacity or filter, the drawing keeps as much ink as it has at rest,
// and the link pointed at is still marked. Stubbed backend. Invented names
// only.
//
//     npm run dev            # in another terminal
//     node e2e/hoverlook.mjs
import { chromium, settle } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const COLS = 7;
const ROWS = 5;
const nodes = [];
const edges = [];
for (let r = 0; r < ROWS; r++)
  for (let c = 0; c < COLS; c++)
    nodes.push({
      id: `n${r}-${c}`, type: "device", position: { x: c * 220, y: r * 220 }, width: 76, height: 76,
      data: { label: `SW-${r}${c}`, deviceType: "access-switch", tags: [], addresses: [], showDetails: true },
    });
let k = 0;
for (let r = 0; r < ROWS - 1; r++)
  for (let c = 0; c < COLS; c++)
    for (const d of [-1, 0, 1, 2]) {
      const c2 = c + d;
      if (c2 < 0 || c2 >= COLS) continue;
      edges.push({
        id: `e${k}`, source: `n${r}-${c}`, target: `n${r + 1}-${c2}`, sourceHandle: "b", targetHandle: "t", type: "live",
        data: {
          sourcePortLabel: `Gi1/0/${c2 + 1}`, targetPortLabel: `Gi1/0/${c + 24}`, label: "", pathType: "bezier",
          linkKind: k % 3 === 0 ? "bundle" : undefined,
          direction: "none", width: 2, color: "#2fbf6b", enabled: true, maintenance: false,
          healthRule: { type: "manual", manualStatus: "healthy" },
        },
      });
      k++;
    }

const project = {
  meta: { id: "hoverlook", name: "Hover look", customer: "", site: "", ticket: "", engineer: "",
    description: "", createdAt: NOW, updatedAt: NOW, archived: false },
  documentVersion: 1,
  document: { nodes, edges, probes: [], canvas: {} },
};

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1500, height: 950 } });
await page.addInitScript(({ p }) => {
  localStorage.setItem("corelens.projects.v1", JSON.stringify({ [p.meta.id]: p }));
  let next = 1;
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback() { return next++; },
    invoke(cmd) {
      if (cmd === "plugin:event|listen") return Promise.resolve(next++);
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "",
        description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "load_project")
        return Promise.resolve({ meta, document_version: p.documentVersion, document: p.document });
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1" });
      return Promise.resolve([]);
    },
  };
}, { p: project });
page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));

// Screenshots are measured in a page of their own, so nothing is added to
// the one being measured.
const calc = await browser.newPage();
/** The share of the area's pixels that are ink: darker than the light page. */
const inkOf = (png) => calc.evaluate(async (b64) => {
  const blob = await (await fetch(`data:image/png;base64,${b64}`)).blob();
  const bm = await createImageBitmap(blob);
  const c = new OffscreenCanvas(bm.width, bm.height);
  const g = c.getContext("2d");
  g.drawImage(bm, 0, 0);
  const d = g.getImageData(0, 0, bm.width, bm.height).data;
  let ink = 0;
  for (let i = 0; i < d.length; i += 4)
    if (0.2126 * d[i] + 0.7152 * d[i + 1] + 0.0722 * d[i + 2] < 200) ink++;
  return ink / (d.length / 4);
}, png.toString("base64"));

/** Every drawn thing whose own opacity or filter is not the default, by id. */
const looks = () => page.evaluate(() => {
  const out = {};
  const items = document.querySelectorAll(
    ".react-flow__edge, .react-flow__edge-path, .react-flow__node, .cv-edge-port, .cv-edge-label, .cv-glyph-label");
  items.forEach((el, i) => {
    const cs = getComputedStyle(el);
    const key = `${el.closest("[data-id]")?.getAttribute("data-id") ?? ""}#${el.getAttribute("class")}#${i}`;
    if (cs.opacity !== "1" || cs.filter !== "none") out[key] = `${cs.opacity} ${cs.filter}`;
  });
  return out;
});

/** Points along links, where the pointer is on a link and not on a device. */
const pointsOnLinks = () => page.evaluate(() => {
  const out = [];
  // Along the middle of each link: a bundle is drawn as two lines, one after
  // the other in its path.
  for (const path of document.querySelectorAll(".cv-edge-hit path[data-id]")) {
    const id = path.getAttribute("data-id");
    const m = path.getScreenCTM();
    const len = path.getTotalLength();
    for (const f of [0.35, 0.5, 0.65]) {
      const p = path.getPointAtLength(len * f);
      const x = p.x * m.a + p.y * m.c + m.e;
      const y = p.x * m.b + p.y * m.d + m.f;
      if (x < 40 || y < 120 || x > window.innerWidth - 420 || y > window.innerHeight - 160) continue;
      const hit = document.elementFromPoint(x, y)?.closest?.(".cv-edge-hit [data-id], .react-flow__edge");
      if (hit?.getAttribute("data-id") === id) { out.push({ id, x, y }); break; }
    }
    if (out.length >= 8) break;
  }
  return out;
});

await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);
await page.locator(".cv-project-open").first().click();
await settle(page);
if (await page.locator(".cv-recovery").count()) {
  await page.locator(".cv-recovery button", { hasText: "Keep what was saved" }).click();
  await settle(page);
}

for (const look of ["light ground", "Blueprint Classic"]) {
  if (look === "light ground") await page.evaluate(() => window.__cvStore.getState().setSettings({ ground: "light" }));
  else await page.locator('[data-region="theme-toggle"]').click();
  await settle(page);
  check(`${look}: the diagram is drawn`, (await page.locator(".react-flow__edge").count()) === edges.length,
    String(await page.locator(".react-flow__edge").count()));

  const pane = await page.locator(".react-flow__pane").boundingBox();
  const clip = { x: pane.x + 20, y: pane.y + 60, width: Math.min(900, pane.width - 440), height: Math.min(640, pane.height - 200) };
  await page.mouse.move(pane.x + 5, pane.y + 5);
  await settle(page);
  const restInk = await inkOf(await page.screenshot({ clip }));
  const rest = await looks();

  const targets = await pointsOnLinks();
  check(`${look}: points on links can be found`, targets.length >= 4, String(targets.length));

  let worst = { ink: restInk, changed: [], id: null };
  let marked = 0;
  for (const at of targets) {
    // A sweep that ends on the link, as a hand moving across the page does.
    await page.mouse.move(at.x - 60, at.y - 45);
    await page.mouse.move(at.x, at.y, { steps: 5 });
    await settle(page);
    const now = await looks();
    // What belongs to the link pointed at may change; nothing else may.
    const changed = Object.keys({ ...rest, ...now })
      .filter((key) => rest[key] !== now[key] && !key.startsWith(`${at.id}#`));
    const ink = await inkOf(await page.screenshot({ clip }));
    if (changed.length > worst.changed.length || Math.abs(ink - restInk) > Math.abs(worst.ink - restInk))
      worst = { ink, changed, id: at.id };
    const band = await page.evaluate((id) => {
      const el = document.querySelector(`.cv-edge-hit path[data-id="${id}"]`);
      if (!el) return false;
      const cs = getComputedStyle(el);
      return cs.stroke !== "none" && cs.stroke !== "transparent" && !/rgba\(\d+, \d+, \d+, 0\)/.test(cs.stroke)
        && Number(cs.strokeOpacity) > 0;
    }, at.id);
    if (band) marked++;
  }

  check(`${look}: pointing at a link changes the look of nothing else`,
    worst.changed.length === 0,
    `${worst.changed.length} changed while on ${worst.id}: ${worst.changed.slice(0, 4).join(", ")}`);
  // The pointer's own highlight is one link's worth of ink; a fade of the
  // rest took over a third of the drawing away.
  const drift = Math.abs(worst.ink - restInk) / restInk;
  check(`${look}: the drawing keeps its ink while the pointer moves over it`, drift < 0.05,
    `${(restInk * 100).toFixed(2)}% at rest, ${(worst.ink * 100).toFixed(2)}% on ${worst.id} (${(drift * 100).toFixed(1)}% off)`);
  check(`${look}: the link pointed at is marked`, targets.length > 0 && marked === targets.length,
    `${marked} of ${targets.length}`);

  await page.mouse.move(pane.x + 5, pane.y + 5);
  await settle(page);
  const after = await looks();
  check(`${look}: moving off leaves the drawing as it was`, JSON.stringify(after) === JSON.stringify(rest));
}

await browser.close();
console.log(failures === 0 ? "\nall checks passed" : `\n${failures} check(s) failed`);
process.exit(failures === 0 ? 0 : 1);
