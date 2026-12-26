// What a pan of an imported, unarranged page has in the DOM at 100%: how
// many links are kept as elements, and how many of those have any of their
// line in the window. Against a build with VITE_BENCH=1.
//
//     CV_URL=http://localhost:4174/ node e2e/profile-imported.mjs
//
// Imported by nothing; the `profile-` prefix keeps it out of
// scripts/run-harnesses.sh.
import { importedProject } from "./bench-project.mjs";
import { launch, newBenchPage, openProject, paneCentre, quiet, zoomTo, emptySpot } from "./bench-lib.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const p = importedProject(Number(process.env.SIZE ?? 640), { lineJumps: process.env.JUMPS !== "0", labels: process.env.LABELS !== "0" });
const { browser, engine } = await launch(process.env.BROWSER || "chromium");
const { page } = await newBenchPage(browser, engine, p, { label: "imported" });
await page.goto(URL, { waitUntil: "networkidle" });
await openProject(page, { nodes: p.document.nodes.length, edges: p.document.edges.length }, { part: true });
await quiet(page, 500);
const centre = await paneCentre(page);
await zoomTo(page, 1, (await emptySpot(page, centre)) ?? centre);
await quiet(page, 800);
const seen = await page.evaluate(() => {
  const pane = document.querySelector(".react-flow").getBoundingClientRect();
  const links = [...document.querySelectorAll(".react-flow__edge")];
  let inSight = 0;
  for (const g of links) {
    const path = g.querySelector(":scope > path");
    if (!path) continue;
    const m = path.getScreenCTM();
    const len = path.getTotalLength();
    let hit = false;
    for (let d = 0; d <= len && !hit; d += 8) {
      const q = path.getPointAtLength(d).matrixTransform(m);
      hit = q.x >= pane.left && q.x <= pane.right && q.y >= pane.top && q.y <= pane.bottom;
    }
    if (hit) inSight++;
  }
  // A hop is an arc in the link's line or in the path of its hops beside it.
  const paths = [...document.querySelectorAll(".react-flow__edge-path, .cv-edge-hops")].map((e) => e.getAttribute("d") ?? "");
  const hopsOf = paths.map((d) => (d.match(/A/g) ?? []).length);
  // The hops that are themselves in the window.
  let hopsInSight = 0;
  for (const e of document.querySelectorAll(".react-flow__edge-path, .cv-edge-hops")) {
    const m = e.getScreenCTM();
    for (const a of (e.getAttribute("d") ?? "").match(/A[^MLQCA]*/g) ?? []) {
      const nums = (a.match(/-?\d*\.?\d+/g) ?? []).map(Number);
      const q = new DOMPoint(nums[nums.length - 2], nums[nums.length - 1]).matrixTransform(m);
      if (q.x >= pane.left - 200 && q.x <= pane.right + 200 && q.y >= pane.top - 200 && q.y <= pane.bottom + 200) hopsInSight++;
    }
  }
  return {
    drawn: paths.length, hops: hopsOf.reduce((a, b) => a + b, 0), mostOnOne: Math.max(0, ...hopsOf), hopsInSight,
    links: links.length, inSight, strays: document.querySelectorAll("[data-stray]").length,
    devices: document.querySelectorAll(".react-flow__node").length,
    sample: links[0]?.outerHTML.length, kids: links[0] && [...links[0].children].map((c) => `${c.tagName}.${c.getAttribute("class") ?? ""}:${(c.getAttribute("d") ?? "").length}:${c.getAttribute("style") ?? ""}`), svg: links[0]?.closest("svg")?.outerHTML.slice(0, 200),
    labels: document.querySelectorAll(".cv-edge-label").length,
  };
});
console.log(JSON.stringify(seen, null, 2));
if (process.env.SHOT) await page.screenshot({ path: process.env.SHOT });
if (process.env.CSS) { await page.addStyleTag({ content: process.env.CSS }); await quiet(page, 300); }
// HOP=line|tri|trap|quad|cubic|split: every hop in the page as it stands is drawn
// again as that shape in place of its arc, to say what the arc itself costs
// a frame. Only the pan of a pixel means anything after this: a link drawn
// again is drawn with its arcs.
if (process.env.HOP) {
  await page.evaluate((shape) => {
    for (const e of document.querySelectorAll(".react-flow__edge-path, .react-flow__edge-interaction, .cv-edge-hit path")) {
      const tokens = (e.getAttribute("d") ?? "").match(/[MLQCA][^MLQCA]*/g) ?? [];
      let at = null;
      let out = "";
      let apart = "";
      const line = e.classList.contains("react-flow__edge-path");
      for (const token of tokens) {
        const nums = (token.slice(1).match(/-?\d*\.?\d+/g) ?? []).map(Number);
        const end = { x: nums[nums.length - 2], y: nums[nums.length - 1] };
        if (token[0] === "A" && at) {
          const r = nums[0];
          const len = Math.hypot(end.x - at.x, end.y - at.y) || 1;
          const u = { x: (end.x - at.x) / len, y: (end.y - at.y) / len };
          const n = { x: u.y * r, y: -u.x * r };
          const mid = { x: (at.x + end.x) / 2, y: (at.y + end.y) / 2 };
          const f = (v) => Math.round(v * 100) / 100;
          if (shape === "split" && line) { out += `M${end.x},${end.y}`; apart += `M${at.x},${at.y}${token}`; }
          else if (shape === "line" || shape === "split") out += `L${end.x},${end.y}`;
          else if (shape === "tri") out += `L${f(mid.x + n.x)},${f(mid.y + n.y)}L${end.x},${end.y}`;
          else if (shape === "trap") out += `L${f(at.x + n.x * 0.8 + u.x * r * 0.5)},${f(at.y + n.y * 0.8 + u.y * r * 0.5)}L${f(end.x + n.x * 0.8 - u.x * r * 0.5)},${f(end.y + n.y * 0.8 - u.y * r * 0.5)}L${end.x},${end.y}`;
          else if (shape === "quad") out += `Q${f(mid.x + 2 * n.x)},${f(mid.y + 2 * n.y)} ${end.x},${end.y}`;
          else out += `C${f(at.x + 1.33 * n.x)},${f(at.y + 1.33 * n.y)} ${f(end.x + 1.33 * n.x)},${f(end.y + 1.33 * n.y)} ${end.x},${end.y}`;
        } else out += token;
        at = end;
      }
      e.setAttribute("d", out);
      // The hops in a path of their own beside the line.
      if (apart) {
        const hops = e.cloneNode(false);
        hops.setAttribute("d", apart);
        hops.removeAttribute("marker-end");
        hops.removeAttribute("marker-start");
        hops.setAttribute("class", "profile-hops");
        hops.style.fill = "none";
        hops.style.stroke = getComputedStyle(e).stroke;
        hops.style.strokeWidth = getComputedStyle(e).strokeWidth;
        e.after(hops);
      }
    }
  }, process.env.HOP);
}
// A pan that brings nothing into the window and takes nothing out of it
// (a pixel there and back), and one that does (six pixels a step): what a
// frame costs with the page as it stands, and what the links coming and
// going add to it.
const from = (await emptySpot(page, centre)) ?? centre;
const frames = () => page.evaluate(() => new Promise((done) => {
  let n = 0;
  const t0 = performance.now();
  const tick = () => { n += 1; if (performance.now() - t0 < 2000) requestAnimationFrame(tick); else done({ frames: n, ms: Math.round((performance.now() - t0) / n) }); };
  requestAnimationFrame(tick);
}));
for (const [what, step, held] of process.env.HOP ? [["a pixel there and back", 1, true]] : [["still", 0, true], ["the pointer moved a pixel there and back, nothing held", 1, false], ["a pixel there and back", 1, true], ["six pixels a step", 6, true]]) {
  await page.mouse.move(from.x, from.y);
  if (held) await page.mouse.down({ button: "middle" });
  const counting = frames();
  const t0 = Date.now();
  let moves = 0;
  while (Date.now() - t0 < 1900) {
    moves += 1;
    if (step === 1) await page.mouse.move(from.x + (moves % 2), from.y);
    else if (step > 1) { const o = moves % 120 < 60 ? moves % 60 : 60 - (moves % 60); await page.mouse.move(from.x - o * step, from.y - o * step / 2); }
    else await page.waitForTimeout(16);
  }
  const got = await counting;
  if (held) await page.mouse.up({ button: "middle" });
  console.log(`${what}: ${got.ms} ms a frame (${got.frames} frames in 2 s, ${moves} moves), ${await page.evaluate(() => [...document.querySelectorAll(".react-flow__edge-path, .cv-edge-hops")].reduce((n, e) => n + ((e.getAttribute("d") ?? "").match(/A/g) ?? []).length, 0))} hops drawn`);
  await quiet(page, 800);
}
await browser.close();
