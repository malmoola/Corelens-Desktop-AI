// What a link is, drawn into its stroke: a bundle doubled, a tunnel dashed,
// a logical hop dotted, a transit circuit heavier. Port chips show always,
// or on hover, when they wait to be asked for; a crowded device says how many links it has;
// chips that would land on each other are pushed apart; a traced path points
// its links the way it goes. Stubbed backend. Invented names only.
//
//     npm run dev            # in another terminal
//     node e2e/linkkinds.mjs
import { chromium, settle } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const dev = (id, label, x, y, deviceType = "access-switch") => ({
  id, type: "device", position: { x, y }, width: 76, height: 76,
  data: { label, deviceType, tags: [], addresses: [], locked: false, maintenance: false, showDetails: false },
});
const link = (id, source, target, over = {}) => ({
  id, source, target, sourceHandle: "b", targetHandle: "t", type: "live",
  data: {
    sourcePortLabel: "", targetPortLabel: "", label: "", pathType: "straight", direction: "none",
    width: 2, color: "#7c8fa3", enabled: true, maintenance: false, lineStyle: "solid",
    healthRule: { type: "manual", manualStatus: "unknown" }, ...over,
  },
});

const project = {
  meta: { id: "lk", name: "Link kinds", customer: "", site: "", ticket: "", engineer: "", description: "", createdAt: NOW, updatedAt: NOW, archived: false },
  documentVersion: 1,
  document: {
    nodes: [
      // Pairs, one per kind.
      dev("c1", "CAB-A", 0, 0), dev("c2", "CAB-B", 300, 0),
      dev("b1", "BUN-A", 0, 200), dev("b2", "BUN-B", 300, 200),
      dev("t1", "TUN-A", 0, 400, "router"), dev("t2", "TUN-B", 300, 400, "router"),
      dev("l1", "L3-A", 0, 600, "router"), dev("l2", "L3-B", 300, 600, "router"),
      dev("w1", "WAN-A", 0, 800, "router"), dev("w2", "WAN-B", 300, 800, "router"),
      // A hub with five links: crowded.
      dev("hub", "HUB-1", 900, 0, "core-switch"),
      dev("h1", "LEAF-1", 700, 400), dev("h2", "LEAF-2", 800, 400), dev("h3", "LEAF-3", 900, 400),
      dev("h4", "LEAF-4", 1000, 400), dev("h5", "LEAF-5", 1100, 400),
      // Two devices side by side, each with a link straight down: each chip
      // sits beside its own line, and the right-hand one's reaches the left.
      dev("p1", "PUSH-1", 1400, 0), dev("p2", "PUSH-2", 1480, 0),
      dev("q1", "PUSH-3", 1400, 300), dev("q2", "PUSH-4", 1480, 300),
      // A path of three for the arrows.
      dev("r1", "PATH-1", 0, 1000, "router"), dev("r2", "PATH-2", 300, 1000, "router"), dev("r3", "PATH-3", 600, 1000, "router"),
    ],
    edges: [
      link("ec", "c1", "c2"),
      link("eb", "b1", "b2", { notes: "Discovered: Po1 ↔ Po1 — 2 bundled ports: Gi1/0/1, Gi1/0/2" }),
      link("et", "t1", "t2", { overlay: true }),
      link("el", "l1", "l2", { layer3: true }),
      link("ew", "w1", "w2", { cableType: "wan" }),
      ...[1, 2, 3, 4, 5].map((i) => link(`eh${i}`, "hub", `h${i}`, { sourcePortLabel: `Te1/1/${i}`, targetPortLabel: `Gi0/${i}` })),
      link("ep1", "p1", "q1", { sourcePortLabel: "GigabitEthernet1/0/11" }),
      link("ep2", "p2", "q2", { sourcePortLabel: "GigabitEthernet1/0/12" }),
      link("er1", "r1", "r2"), link("er2", "r2", "r3"),
    ],
    probes: [], canvas: {},
  },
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
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "load_project") return Promise.resolve({ meta, document_version: p.documentVersion, document: p.document });
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1", welcomeSeen: "1" });
      return Promise.resolve([]);
    },
  };
}, { p: project });
page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);
await page.locator(".cv-project-open").first().click();
await settle(page);

const path = (id) => page.locator(`.react-flow__edge[data-id="${id}"] .react-flow__edge-path`).first();
const styleOf = (id) => path(id).evaluate((el) => ({
  dash: el.style.strokeDasharray, width: parseFloat(el.style.strokeWidth), lines: (el.getAttribute("d").match(/M/g) ?? []).length, end: el.getAttribute("marker-end"), start: el.getAttribute("marker-start"),
}));
const st = (fn, arg) => page.evaluate(fn, arg);

// --- each kind in the stroke --------------------------------------------
{
  const c = await styleOf("ec");
  const b = await styleOf("eb");
  const t = await styleOf("et");
  const l = await styleOf("el");
  const w = await styleOf("ew");
  check("a cable is a plain solid line", !c.dash && c.lines === 1, JSON.stringify(c));
  check("a bundle is doubled: two thin lines side by side", b.lines === 2 && b.width < c.width, JSON.stringify(b));
  // WebKit keeps a mask as a picture made at the zoom it was first asked
  // for: a line drawn through one was gone after a zoom but for slivers.
  check("and nothing on the canvas is drawn through a mask", (await page.locator(".react-flow mask").count()) === 0);
  check("a tunnel is dashed", t.dash.replace(/px/g, "") === "6, 4", JSON.stringify(t));
  check("a logical hop is dotted", l.dash.replace(/px/g, "") === "1.5, 3", JSON.stringify(l));
  check("a transit circuit is heavier than a cable", w.width > c.width, `${w.width} vs ${c.width}`);
}

// --- the inspector names the kind and can change it --------------------
{
  await st(() => window.__cvStore.getState().select(null, "ec"));
  await settle(page);
  const kind = page.getByLabel("Kind", { exact: true });
  check("the link inspector offers a kind", (await kind.count()) === 1);
  check("which says what Auto worked out", (await kind.locator("option").first().textContent()) === "Auto — Cable");
  await kind.selectOption("bundle");
  await settle(page);
  const now = await styleOf("ec");
  check("choosing Bundle doubles the line", now.lines === 2, JSON.stringify(now));
  await kind.selectOption("auto");
  await settle(page);
  check("and Auto puts it back", (await styleOf("ec")).lines === 1);
  await st(() => window.__cvStore.getState().select(null, null));
  await settle(page);
}

// --- a crowded device ---------------------------------------------------
// Port labels show always by default, at every zoom, a crowded device's too;
// the strip's Ports menu sets them to show on hover, when they wait to be
// asked for, or not at all.
const zoomNow = () => page.evaluate(() => Number(/scale\(([^)]+)\)/.exec(document.querySelector(".react-flow__viewport").style.transform)?.[1] ?? 1));
const chip = (text) => page.locator(".cv-edge-port", { hasText: text }).first();
const shown = async (text) => (await chip(text).evaluate((el) => getComputedStyle(el).visibility).catch(() => "absent")) === "visible";
const portsMode = async (mode) => {
  await page.locator('[data-region="ports-menu"]').click();
  await page.locator(`[data-region="ports-${mode}"]`).click();
  await settle(page);
};
{
  // Fitted, the canvas is well under 120 %.
  await page.keyboard.press("f");
  await settle(page);
  check("a device with five links says so under its name", (await page.locator('[data-id="hub"] [data-region="node-links"]').textContent()) === "5 links");
  check("a device with one link says nothing", (await page.locator('[data-id="h1"] [data-region="node-links"]').count()) === 0);
  check("shown always (the default), a crowded device's port chips show zoomed out", (await shown("Te1/1/3")) && (await shown("Te1/1/5")));
  check("the far end's chip, at a device with one link, shows", await shown("Gi0/3"));
  // Zoomed out, where the chips are drawn larger, each one shown lies
  // beside its own link, a few pixels off the line on the screen at most,
  // and in the half of the link at its own device.
  {
    await page.keyboard.press("Control+-");
    await settle(page);
    await page.waitForTimeout(300);
    const placed = await page.evaluate(() => {
      const k = Number(/scale\(([^)]+)\)/.exec(document.querySelector(".react-flow__viewport").style.transform)?.[1] ?? 1);
      const out = [];
      for (const chip of document.querySelectorAll(".cv-edge-port")) {
        if (getComputedStyle(chip).visibility !== "visible") continue;
        const m = /translate\(([-\d.]+)px, ([-\d.]+)px\)\s*$/.exec(chip.style.transform);
        const line = document.querySelector(`.react-flow__edge[data-id="${chip.getAttribute("data-edge")}"] .react-flow__edge-path`);
        if (!m || !line) continue;
        const r = chip.getBoundingClientRect();
        const box = { x: Number(m[1]), y: Number(m[2]), w: r.width / k, h: r.height / k };
        const len = line.getTotalLength();
        let gap = Infinity;
        let at = 0;
        for (let l = 0; l <= len; l += 1) {
          const p = line.getPointAtLength(l);
          const g = Math.hypot(Math.max(0, Math.abs(p.x - box.x) - box.w / 2), Math.max(0, Math.abs(p.y - box.y) - box.h / 2));
          if (g < gap) { gap = g; at = l / len; }
        }
        out.push({ text: chip.textContent, end: chip.getAttribute("data-end"), gap: Math.round(gap * k * 10) / 10, at: Math.round(at * 100) / 100, k });
      }
      return out;
    });
    const off = placed.filter((c) => c.gap > 6 || (c.end === "source" ? c.at >= 0.5 : c.at <= 0.5));
    check("zoomed out, every port chip shown lies beside its own link, at its own end", placed.length >= 10 && off.length === 0, JSON.stringify({ zoom: placed[0]?.k, off, count: placed.length }));
    await page.keyboard.press("f");
    await settle(page);
  }
  await portsMode("hover");
  check("shown on hover, its port chips wait to be asked for", !(await shown("Te1/1/3")));
  check("and so does every other link's", !(await shown("Gi0/3")));
  await st(() => window.__cvStore.getState().select(null, "eh3"));
  await settle(page);
  check("selecting the link shows its chip", await shown("Te1/1/3"));
  check("but not the others'", !(await shown("Te1/1/2")));
  await st(() => window.__cvStore.getState().select("hub", null));
  await settle(page);
  check("selecting the device shows all of its chips", (await shown("Te1/1/1")) && (await shown("Te1/1/5")));
  await st(() => window.__cvStore.getState().select(null, null));
  await settle(page);
  // Pointed at, with nothing selected: a device shows the chips at its end
  // of each of its links, a link shows its own, and neither shows anyone
  // else's. They go again when the pointer does.
  {
    const centreOf = async (id) => { const b = await page.locator(`.react-flow__node[data-id="${id}"]`).boundingBox(); return { x: b.x + b.width / 2, y: b.y + b.height / 2 }; };
    const away = async () => { const pane = await page.locator(".react-flow__pane").boundingBox(); await page.mouse.move(pane.x + pane.width - 30, pane.y + pane.height - 30, { steps: 3 }); await settle(page); };
    await away();
    check("with nothing pointed at, the hub's chips wait", !(await shown("Te1/1/1")) && !(await shown("Te1/1/5")));
    const hubAt = await centreOf("hub");
    await page.mouse.move(hubAt.x, hubAt.y, { steps: 4 });
    await settle(page);
    check("pointing at a device shows the chips at its end of its links", (await shown("Te1/1/1")) && (await shown("Te1/1/3")) && (await shown("Te1/1/5")));
    check("…and not the chips at their far ends", !(await shown("Gi0/3")) && !(await shown("Gi0/1")));
    const leaf = await centreOf("h3");
    await page.mouse.move(leaf.x, leaf.y, { steps: 6 });
    await settle(page);
    check("moved to the device at one far end, that device's chip shows", await shown("Gi0/3"));
    check("…and the first one's chips wait again", !(await shown("Te1/1/1")) && !(await shown("Te1/1/3")) && !(await shown("Te1/1/5")));
    await away();
    check("and with the pointer off every device, none shows", !(await shown("Te1/1/3")));
    // A link, at the middle of its line.
    const mid = await page.evaluate(() => {
      const path = document.querySelector('.react-flow__edge[data-id="eh3"] .react-flow__edge-path');
      const p = path.getPointAtLength(path.getTotalLength() / 2);
      const m = path.getScreenCTM();
      return { x: p.x * m.a + m.e, y: p.y * m.d + m.f };
    });
    await page.mouse.move(mid.x - 30, mid.y, { steps: 2 });
    await page.mouse.move(mid.x, mid.y, { steps: 4 });
    await settle(page);
    check("pointing at a link shows its own chips", await shown("Te1/1/3"));
    check("…and not the links' beside it", !(await shown("Te1/1/2")) && !(await shown("Te1/1/4")));
    await away();
    check("and they wait again when the pointer leaves it", !(await shown("Te1/1/3")));
  }
  // Close up the count goes; shown on hover, the chips still wait.
  const hub = await page.locator('[data-id="hub"]').boundingBox();
  await page.mouse.move(hub.x + hub.width / 2, hub.y + hub.height / 2);
  for (let i = 0; i < 8; i += 1) {
    await page.keyboard.press("Control+=");
    await settle(page);
  }
  await settle(page);
  check("zoomed in past 120 % the canvas says so", (await page.locator(".cv-canvas.is-close").count()) === 1);
  // The pointer was left on the hub to zoom about it, and a device pointed
  // at shows its chips: off every device and link, they wait.
  check("shown on hover, the chips show close up for the device the pointer is on", await shown("Te1/1/4"));
  {
    const spot = await page.evaluate(() => {
      const pane = document.querySelector(".react-flow__pane").getBoundingClientRect();
      const taken = [...document.querySelectorAll(".react-flow__node, .cv-edge-hit path")].map((n) => n.getBoundingClientRect());
      for (let y = pane.top + 40; y < pane.bottom - 40; y += 30) {
        for (let x = pane.left + 40; x < pane.right - 40; x += 30) {
          if (taken.every((b) => x < b.left - 40 || x > b.right + 40 || y < b.top - 40 || y > b.bottom + 40)) return { x, y };
        }
      }
      return null;
    });
    await page.mouse.move(spot.x, spot.y, { steps: 4 });
    await settle(page);
  }
  check("and shown on hover, the chips still wait close up", !(await shown("Te1/1/4")));
  check("and the count is gone", !(await page.locator('[data-id="hub"] [data-region="node-links"]').isVisible()));
  await portsMode("hidden");
  check("hidden, no chip is drawn at all", (await page.locator(".cv-edge-port").count()) === 0);
  await portsMode("always");
  check("shown always again, every chip shows close up", await shown("Te1/1/4"));
  await page.keyboard.press("f");
  await settle(page);
  // The same by the wheel: the canvas follows once the wheel has stopped,
  // and what it shows then is what the keys gave.
  check("fitted again, the chips still show", (await shown("Te1/1/4")) && (await page.locator(".cv-canvas.is-close").count()) === 0);
  const hub2 = await page.locator('[data-id="hub"]').boundingBox();
  await page.mouse.move(hub2.x + hub2.width / 2, hub2.y + hub2.height / 2);
  for (let i = 0; i < 30 && (await zoomNow()) <= 1.3; i += 1) {
    await page.mouse.wheel(0, -100);
    await settle(page);
  }
  await settle(page);
  check("zoomed in past 120 % by the wheel, the canvas says so once it stops", (await zoomNow()) > 1.2 && (await page.locator(".cv-canvas.is-close").count()) === 1, String(await zoomNow()));
  check("and every chip shows", await shown("Te1/1/4"));
  check("and the count is gone", !(await page.locator('[data-id="hub"] [data-region="node-links"]').isVisible()));
  for (let i = 0; i < 30 && (await zoomNow()) >= 1.1; i += 1) {
    await page.mouse.wheel(0, 100);
    await settle(page);
  }
  await settle(page);
  check("and back out below it by the wheel, the chips still show", (await page.locator(".cv-canvas.is-close").count()) === 0 && (await shown("Te1/1/4")), String(await zoomNow()));
  await page.keyboard.press("f");
  await settle(page);
}

// --- chips pushed apart ---------------------------------------------------
{
  await settle(page);
  // A long interface name is written in its short form; the full name is
  // the chip's tooltip.
  check("a port chip writes the interface's short name, the full one in its tooltip",
    (await chip("Gi1/0/11").count()) === 1 && (await chip("Gi1/0/11").getAttribute("title")) === "GigabitEthernet1/0/11"
      && (await page.locator(".cv-edge-port", { hasText: "GigabitEthernet" }).count()) === 0);
  const a = await chip("Gi1/0/11").boundingBox();
  const b = await chip("Gi1/0/12").boundingBox();
  const overlap = a && b && a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height;
  check("the chips of neighbouring devices do not land on each other", a && b && !overlap, JSON.stringify({ a, b }));
}

// --- arrows only on a traced path ---------------------------------------
{
  check("an undirected link carries no arrow", !(await styleOf("er1")).end && !(await styleOf("er1")).start);
  await st(() => window.__cvStore.getState().setCanvasPath(new Map([["er2", -1], ["er1", -1]])));
  await settle(page);
  const one = await styleOf("er1");
  const two = await styleOf("er2");
  // The path runs r3 → r2 → r1, against both links' drawn direction.
  check("on a traced path a link points the way the path goes", !!one.start && !one.end && !!two.start && !two.end, JSON.stringify({ one, two }));
  check("a link off the path is left alone", !(await styleOf("ec")).end && !(await styleOf("ec")).start);
  await st(() => window.__cvStore.getState().setCanvasPath(null));
  await settle(page);
  check("and the arrows go with the path", !(await styleOf("er1")).start);
}

await browser.close();
console.log(failures === 0 ? "\nall checks passed" : `\n${failures} check(s) failed`);
process.exit(failures === 0 ? 0 : 1);
