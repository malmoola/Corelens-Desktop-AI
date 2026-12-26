// The size a layout leaves a diagram, and the hops of a large one, driven
// through the real app. What is held: "Lay out as a mesh" brings a strewn
// diagram together, its separate parts and its unlinked devices beside the
// rest, with nothing on anything else; asked for again it moves nothing
// further apart; the sheet is refitted to the drawing after the mesh and
// the hub and spoke layout, so Fit view shows the drawing and not the
// largest sheet any layout left; one undo brings the places and the sheet
// back. And on a diagram of three hundred links crossing each other twenty
// thousand times, every hop is drawn, the links learn of theirs over several
// turns instead of in one, and hops switched off and on come back the same.
// A page with more crossings than are drawn with hops draws no more than
// its limit and says so once; a page with more links than hops are found
// for draws none and says so, when it is opened and when hops are switched
// on for it. A layout undone takes the view back with it, and Fit leaves the
// breadcrumb of the folded fans its corner. A layout asked for again says the page is already laid out
// that way. And a page on which every cable was written
// ten times over draws each cable as one line with its count, hops over
// each once, and is arranged by every layout as the page with one of each is.
// Invented names only.
//
//     npm run dev            # in another terminal
//     node e2e/layoutsize.mjs
import { chromium, settle } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const SIZE = 76;
const device = (id, label, x, y, deviceType = "access-switch") => ({
  id, type: "device", position: { x, y }, width: SIZE, height: SIZE,
  data: { label, deviceType, tags: [], addresses: [], locked: false, maintenance: false, showDetails: false },
});
const link = (id, source, target, pathType = "bezier", ends = {}, ports = ["", ""]) => ({
  id, source, target, type: "live", ...ends,
  data: { sourcePortLabel: ports[0], targetPortLabel: ports[1], label: "", pathType, direction: "none", width: 2,
    color: "#2fbf6b", enabled: true, maintenance: false, healthRule: { type: "manual", manualStatus: "unknown" } },
});
const packageOf = (id, name, nodes, edges) => ({
  meta: { id, name, customer: "", site: "", ticket: "", engineer: "", description: "", createdAt: NOW, updatedAt: NOW, archived: false },
  documentVersion: 1,
  document: { nodes, edges, probes: [], canvas: { nodeStyle: "glyph" } },
});

const browser = await chromium.launch();
/** A page with one project behind a stubbed backend, opened. `overview`
 *  off is the view setting "Draw a large page as an overview when far out"
 *  switched off before the project opens: a page of five hundred devices or
 *  more is then drawn as devices and links at every zoom, which is where
 *  hops are. */
const open = async (p, { overview = true } = {}) => {
  const page = await browser.newPage({ viewport: { width: 1500, height: 950 } });
  await page.addInitScript(({ p, overview }) => {
    if (!overview) localStorage.setItem("corelens.view.farView", "0");
    let next = 1;
    window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
    window.__TAURI_INTERNALS__ = {
      transformCallback() { return next++; },
      invoke(cmd) {
        if (cmd === "plugin:event|listen") return Promise.resolve(next++);
        const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "",
          description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
        if (cmd === "list_projects") return Promise.resolve([meta]);
        if (cmd === "load_project") return Promise.resolve({ meta, document_version: p.documentVersion, document: p.document });
        if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1" });
        return Promise.resolve([]);
      },
    };
    // Each time links are redrawn with hops in them, how many were: one
    // entry for each turn the page took over it.
    window.__hopTurns = [];
    new MutationObserver((records) => {
      const paths = new Set();
      for (const r of records) {
        // A hop is an arc in the link's path; on a page drawn only where it
        // is in sight the line stops at each hop, whose arc is in a path of
        // its own beside it, and the link says how many it is drawn with.
        if (r.type === "attributes" && r.target.classList?.contains("react-flow__edge-path") && ((r.target.getAttribute("d") ?? "").includes("A") || r.target.hasAttribute("data-hops"))) paths.add(r.target);
      }
      if (paths.size) window.__hopTurns.push(paths.size);
    }).observe(document, { subtree: true, attributes: true, attributeFilter: ["d"] });
  }, { p, overview });
  page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
  await page.goto(URL, { waitUntil: "networkidle" });
  await settle(page);
  await page.locator(".cv-project-open").first().click();
  await page.waitForSelector(".react-flow__node");
  await settle(page);
  return page;
};

// ------------------------------------------------------------ the mesh
// A switch with twenty-four devices on it and another with twelve, linked;
// two devices linked only to each other; five linked to nothing. Strewn over
// tens of thousands of pixels, as devices are after being found one by one.
{
  const nodes = [device("sw-a", "SW-A", 0, 0, "core-switch"), device("sw-b", "SW-B", 21000, 900, "distribution-switch")];
  const edges = [link("ab", "sw-a", "sw-b")];
  for (let i = 0; i < 24; i++) {
    nodes.push(device(`a${i}`, `HOST-A${i}`, (i % 8) * 2600 - 9000, 1500 + Math.floor(i / 8) * 2100, "workstation"));
    edges.push(link(`la${i}`, "sw-a", `a${i}`));
  }
  for (let i = 0; i < 12; i++) {
    nodes.push(device(`b${i}`, `HOST-B${i}`, 15000 + (i % 6) * 1900, -4000 - Math.floor(i / 6) * 1700, "workstation"));
    edges.push(link(`lb${i}`, "sw-b", `b${i}`));
  }
  nodes.push(device("p1", "PAIR-1", -14000, -9000, "router"), device("p2", "PAIR-2", -12500, -9800, "router"));
  edges.push(link("pp", "p1", "p2"));
  for (let i = 0; i < 5; i++) nodes.push(device(`alone${i}`, `ALONE-${i}`, 9000 + i * 3100, 12000 - i * 700, "server"));

  const page = await open(packageOf("size", "Size", nodes, edges));
  const st = (fn, arg) => page.evaluate(fn, arg);
  const places = () => st(() => Object.fromEntries(window.__cvStore.getState().doc.pages[0].nodes.map((n) => [n.id, { x: n.position.x, y: n.position.y }])));
  const sheet = () => st(() => window.__cvStore.getState().doc.pages[0].canvas.sheetRect ?? null);
  const extent = (at) => {
    const xs = Object.values(at).map((p) => p.x), ys = Object.values(at).map((p) => p.y);
    return { x: Math.min(...xs), y: Math.min(...ys), w: Math.max(...xs) - Math.min(...xs) + SIZE, h: Math.max(...ys) - Math.min(...ys) + SIZE };
  };
  const overlaps = (at) => {
    const list = Object.values(at);
    let n = 0;
    for (let i = 0; i < list.length; i++) for (let j = i + 1; j < list.length; j++) {
      if (Math.abs(list[i].x - list[j].x) < SIZE && Math.abs(list[i].y - list[j].y) < SIZE) n++;
    }
    return n;
  };
  const nearest = (at, id) => Math.min(...Object.entries(at).filter(([other]) => other !== id).map(([, p]) => Math.hypot(p.x - at[id].x, p.y - at[id].y)));
  /** The sheet is the drawing's: every device on it, and no further from
   *  its edge than the margin and the step the sheet is sized in allow. */
  const fitted = (rect, at) => {
    const e = extent(at);
    const slack = 2 * 120 + 2 * 60;
    return rect !== null && rect.x <= e.x && rect.y <= e.y && rect.x + rect.w >= e.x + e.w && rect.y + rect.h >= e.y + e.h
      && rect.w <= Math.max(1584, e.w + slack) && rect.h <= Math.max(1224, e.h + slack);
  };
  // The layouts are in the canvas strip, behind the chevron beside Arrange
  // by layer.
  const menu = async (label) => {
    await page.keyboard.press("Escape");
    await page.locator('[data-region="layout-menu"]').click();
    await settle(page);
    const item = page.locator(".cv-layout-menu .cv-dropdown-menu button", { hasText: label });
    const found = (await item.count()) > 0 && (await item.first().isVisible());
    if (found) await item.first().click();
    else await page.locator('[data-region="layout-menu"]').click();
    await settle(page);
    return found;
  };
  /** How much of the window's width the drawing takes after Fit view. */
  const shownWidth = async () => {
    await st(() => window.__cvStore.getState().requestFit());
    await settle(page);
    return st(() => {
      const pane = document.querySelector(".react-flow__pane").getBoundingClientRect();
      const boxes = [...document.querySelectorAll(".react-flow__node")].map((n) => n.getBoundingClientRect());
      const left = Math.min(...boxes.map((b) => b.left)), right = Math.max(...boxes.map((b) => b.right));
      const top = Math.min(...boxes.map((b) => b.top)), bottom = Math.max(...boxes.map((b) => b.bottom));
      return Math.max((right - left) / pane.width, (bottom - top) / pane.height);
    });
  };

  const strewn = await places();
  check("the diagram starts strewn over tens of thousands of pixels", extent(strewn).w > 30000, JSON.stringify(extent(strewn)));

  check("the strip's layout menu offers the mesh layout", await menu("Lay out as a mesh"));
  const first = await places();
  const e1 = extent(first);
  check("it brings the diagram together", e1.w < 5000 && e1.h < 5000, JSON.stringify(e1));
  check("with no device on another", overlaps(first) === 0, String(overlaps(first)));
  const far = ["alone0", "alone1", "alone2", "alone3", "alone4", "p1", "p2"].map((id) => [id, Math.round(nearest(first, id))]);
  check("the unlinked devices and the separate pair are beside the rest", far.every(([, d]) => d < 700), JSON.stringify(far));
  check("the linked pair is still a pair", Math.hypot(first.p1.x - first.p2.x, first.p1.y - first.p2.y) < 500);
  check("and the sheet is the drawing's", fitted(await sheet(), first), JSON.stringify({ sheet: await sheet(), drawing: e1 }));
  const shown = await shownWidth();
  check("so Fit view shows the drawing, not an empty sheet", shown > 0.5, shown.toFixed(2));

  await menu("Lay out as a mesh");
  const second = await places();
  const e2 = extent(second);
  check("asked for again, it grows neither way", e2.w <= e1.w * 1.05 + 2 && e2.h <= e1.h * 1.05 + 2, JSON.stringify({ first: e1, second: e2 }));
  const moved = Object.keys(second).filter((id) => second[id].x !== first[id].x || second[id].y !== first[id].y);
  check("and leaves every device exactly where it was", moved.length === 0, moved.join(","));
  const again = await st(() => window.__cvStore.getState().statusMessage ?? "");
  check("and the status line says the page is already laid out this way", again === "This page is already laid out this way. Nothing was moved.", again);
  await menu("Lay out as a mesh");
  const third = await places();
  check("and again", JSON.stringify(third) === JSON.stringify(first) && overlaps(third) === 0);
  // One device moved by hand: the page is not as the layout left it, and
  // the layout is worked out again about the device, which stays.
  await st((at) => window.__cvStore.getState().onNodesChange([{ type: "position", id: "a3", position: at, dragging: false }]), { x: first.a3.x + 700, y: first.a3.y + 500 });
  await settle(page);
  await menu("Lay out as a mesh");
  const fourth = await places();
  check("a device moved by hand stays where it was put", fourth.a3.x === first.a3.x + 700 && fourth.a3.y === first.a3.y + 500, JSON.stringify(fourth.a3));
  check("and the rest are laid out about it", Object.keys(fourth).some((id) => id !== "a3" && (fourth[id].x !== first[id].x || fourth[id].y !== first[id].y)) && overlaps(fourth) === 0);

  // A sheet left far larger than the drawing by something earlier.
  const huge = { x: -60000, y: -60000, w: 120000, h: 120000 };
  for (const [label, name] of [["Lay out as hub and spoke", "hub and spoke"], ["Lay out as a mesh", "mesh"]]) {
    await st((sheetRect) => window.__cvStore.getState().setCanvas({ sheetRect }), huge);
    await settle(page);
    // Something to move: the mesh is where the last press left it.
    if (name === "mesh") { await menu("Lay out as hub and spoke"); await st((sheetRect) => window.__cvStore.getState().setCanvas({ sheetRect }), huge); await settle(page); }
    await menu(label);
    const at = await places();
    check(`the ${name} layout leaves the sheet the size of its drawing`, fitted(await sheet(), at), JSON.stringify({ sheet: await sheet(), drawing: extent(at) }));
    const width = await shownWidth();
    check(`and Fit view shows the ${name} drawing`, width > 0.5, width.toFixed(2));
    await page.evaluate(() => document.activeElement?.blur());
    await page.keyboard.press("Control+z");
    await settle(page);
    const back = await sheet();
    check(`one undo brings back the sheet it had`, back !== null && back.w === huge.w && back.h === huge.h, JSON.stringify(back));
  }
  await page.close();
}

// --------------------------------------- the view on either side of a layout
// Two cores, eight distribution switches and twenty access switches on each,
// in the rows a list of them is imported in: the first row holds the cores
// and the distribution switches, right under the sheet's upper edge, and the
// page is taller than the window, so that Fit puts that edge at the top.
{
  const nodes = [device("core-1", "CORE-1", 120, 120, "core-switch"), device("core-2", "CORE-2", 350, 120, "core-switch")];
  const edges = [];
  for (let d = 0; d < 8; d++) {
    nodes.push(device(`dist-${d}`, `DIST-${d}`, 580 + d * 230, 120, "distribution-switch"));
    edges.push(link(`u${d}a`, "core-1", `dist-${d}`), link(`u${d}b`, "core-2", `dist-${d}`));
    for (let k = 0; k < 20; k++) {
      nodes.push(device(`acc-${d}-${k}`, `ACC-${d}-${k}`, 120 + ((d * 20 + k) % 8) * 230, 420 + Math.floor((d * 20 + k) / 8) * 210));
      edges.push(link(`a${d}-${k}`, `dist-${d}`, `acc-${d}-${k}`));
    }
  }
  const page = await open(packageOf("view", "View", nodes, edges));
  const view = () => page.evaluate(() => {
    const m = new DOMMatrix(getComputedStyle(document.querySelector(".react-flow__viewport")).transform);
    return { x: Math.round(m.e), y: Math.round(m.f), zoom: Math.round(m.a * 1000) / 1000 };
  });
  const same = (a, b) => Math.abs(a.x - b.x) <= 1 && Math.abs(a.y - b.y) <= 1 && Math.abs(a.zoom - b.zoom) < 0.002;
  const rest = async () => { await settle(page); await page.waitForTimeout(450); await settle(page); };
  const covered = () => page.evaluate(() => {
    const bar = document.querySelector(".cv-canvas-crumbs")?.getBoundingClientRect();
    if (!bar) return null;
    return [...document.querySelectorAll(".react-flow__node")].filter((n) => {
      const b = n.getBoundingClientRect();
      return b.width > 0 && b.left < bar.right && b.right > bar.left && b.top < bar.bottom && b.bottom > bar.top;
    }).map((n) => n.getAttribute("data-id"));
  });
  // From close up, where nothing is folded: it is the fit that folds the
  // fans, and the breadcrumb comes after it.
  await page.evaluate(() => window.__cvStore.getState().requestFit());
  await rest();
  for (let i = 0; i < 8; i++) await page.locator('[data-region="zoom-in"]').first().click().catch(() => {});
  await rest();
  check("close up nothing is folded, and there is no breadcrumb", (await covered()) === null, JSON.stringify(await view()));
  await page.locator('[data-region="fit-view"]').click();
  await rest();
  check("fitted, the breadcrumb says what is folded and lies on no device", (await covered())?.length === 0, JSON.stringify(await covered()));
  await page.locator('[data-region="fit-view"]').click();
  await rest();
  const before = await view();
  check("nor does it with Fit pressed again", (await covered())?.length === 0, JSON.stringify(await covered()));

  await page.locator('[data-region="arrange-layers"]').click();
  await rest();
  const laid = await view();
  check("Arrange by layer shows the whole drawing, in another view", !same(before, laid), JSON.stringify({ before, laid }));
  await page.evaluate(() => document.activeElement?.blur());
  await page.keyboard.press("Control+z");
  await rest();
  check("undone, the view is the one the page had before it", same(await view(), before), JSON.stringify({ before, now: await view() }));
  await page.keyboard.press("Control+y");
  await rest();
  check("done again, it is the layout's", same(await view(), laid), JSON.stringify({ laid, now: await view() }));
  // A view moved in since is somebody's own.
  await page.mouse.move(700, 500);
  await page.mouse.wheel(0, 300);
  await rest();
  const own = await view();
  await page.keyboard.press("Control+z");
  await rest();
  check("a view moved since the layout stays where it was put", !same(own, laid) && same(await view(), own), JSON.stringify({ own, now: await view() }));
  await page.close();
}

// ------------------------------------------------------------ the hops
// A hundred and fifty links across and a hundred and fifty down, each from
// one device to another: every one of the first crosses every one of the
// second, well clear of both links' ends.
{
  const N = 150;
  const STEP = 120;
  const FIRST = 600;
  const END = FIRST + N * STEP + 600;
  const nodes = [];
  const edges = [];
  for (let i = 0; i < N; i++) {
    const at = FIRST + i * STEP;
    nodes.push(device(`rw${i}`, `ROW-W${i}`, 0, at), device(`re${i}`, `ROW-E${i}`, END, at));
    edges.push(link(`row${i}`, `rw${i}`, `re${i}`, "straight", { sourceHandle: "r", targetHandle: "l" }));
    nodes.push(device(`cn${i}`, `COL-N${i}`, at, 0), device(`cs${i}`, `COL-S${i}`, at, END));
    edges.push(link(`col${i}`, `cn${i}`, `cs${i}`, "straight", { sourceHandle: "b", targetHandle: "t" }));
  }
  // Six hundred devices: fitted, the page would be drawn as an overview,
  // which draws no hop. The hops are held on the links themselves.
  const page = await open(packageOf("hops", "Hops", nodes, edges), { overview: false });
  const st = (fn, arg) => page.evaluate(fn, arg);
  const drawn = () => st(() => {
    // The page is one drawn only where it is in sight: its hops are in a
    // path of their own beside each line, counted by the link, and no arc
    // is in a line.
    const paths = [...document.querySelectorAll(".react-flow__edge-path")];
    const hops = paths.map((e) => Number(e.getAttribute("data-hops") ?? 0));
    const arcs = paths.reduce((n, e) => n + ((e.getAttribute("d") ?? "").match(/A/g) ?? []).length, 0);
    return { links: paths.length, hops: hops.reduce((a, b) => a + b, 0), hopping: hops.filter((n) => n > 0).length, most: Math.max(0, ...hops), least: Math.min(...hops.filter((n) => n > 0), Infinity), arcs, beside: [...document.querySelectorAll(".cv-edge-hops")].reduce((n, e) => n + ((e.getAttribute("d") ?? "").match(/A/g) ?? []).length, 0) };
  });
  // Every link is drawn whatever part of the page the window shows.
  await st(() => window.__cvStore.getState().requestFit());
  await settle(page);
  const all = await drawn();
  check("every link is drawn", all.links === 2 * N, JSON.stringify(all));
  check("each link across hops over each link down, and no link down hops", all.hops === N * N && all.hopping === N && all.most === N && all.least === N, JSON.stringify(all));
  check("on a page of this size the hops are drawn beside the line, which has no arc in it", all.arcs === 0 && all.beside === N * N, JSON.stringify(all));
  const turns = await st(() => window.__hopTurns);
  check("the links learn of their hops over several turns, not all at once", turns.length >= 3 && Math.max(...turns) < N, JSON.stringify(turns));

  await st(() => window.__cvStore.getState().setCanvas({ lineJumps: false }));
  await settle(page);
  check("hops switched off, none is drawn", (await drawn()).hops === 0, JSON.stringify(await drawn()));
  await st(() => window.__cvStore.getState().setCanvas({ lineJumps: true }));
  await settle(page);
  check("and switched on again, all are back", (await drawn()).hops === N * N, JSON.stringify(await drawn()));

  // One link down moved a little: the links across follow it, each with as
  // many hops as before.
  await st(() => {
    const s = window.__cvStore.getState();
    s.onNodesChange([
      { type: "position", id: "cn7", position: { x: 600 + 7 * 120 + 40, y: 0 }, dragging: false },
      { type: "position", id: "cs7", position: { x: 600 + 7 * 120 + 40, y: s.doc.pages[0].nodes.find((n) => n.id === "cs7").position.y }, dragging: false },
    ]);
  });
  await settle(page);
  const after = await drawn();
  check("a link moved, every hop over it moves with it and none is lost", after.hops === N * N && after.hopping === N, JSON.stringify(after));
  const row = await st(() => {
    const d = document.querySelector('.react-flow__edge[data-id="row3"] .cv-edge-hops')?.getAttribute("d") ?? "";
    return [...d.matchAll(/A[^MA]*? ([\d.]+),[\d.]+/g)].map((m) => Number(m[1])).slice(6, 9);
  });
  // The hop that was over the eighth link down now ends 40 px further on.
  check("the hop is where the link now is", row.length === 3 && Math.abs(row[1] - row[0] - (STEP + 40)) < 1 && Math.abs(row[2] - row[1] - (STEP - 40)) < 1, JSON.stringify(row));
  await page.close();
}

// ------------------------------------------------- more than are drawn
// A hundred and thirty links across a hundred and ninety down: 24,700
// crossings, more than a page is drawn with hops for.
{
  const ROWS = 130, COLS = 190, STEP = 60, FIRST = 400;
  const nodes = [];
  const edges = [];
  for (let i = 0; i < ROWS; i++) {
    nodes.push(device(`rw${i}`, `ROW-W${i}`, 0, FIRST + i * STEP), device(`re${i}`, `ROW-E${i}`, FIRST + COLS * STEP + 400, FIRST + i * STEP));
    edges.push(link(`row${i}`, `rw${i}`, `re${i}`, "straight", { sourceHandle: "r", targetHandle: "l" }));
  }
  for (let i = 0; i < COLS; i++) {
    nodes.push(device(`cn${i}`, `COL-N${i}`, FIRST + i * STEP, 0), device(`cs${i}`, `COL-S${i}`, FIRST + i * STEP, FIRST + ROWS * STEP + 400));
    edges.push(link(`col${i}`, `cn${i}`, `cs${i}`, "straight", { sourceHandle: "b", targetHandle: "t" }));
  }
  const page = await open(packageOf("limit", "Limit", nodes, edges), { overview: false });
  const st = (fn, arg) => page.evaluate(fn, arg);
  const SAID = "more crossings than are drawn with hops";
  const drawn = () => st(() => {
    const hops = [...document.querySelectorAll(".react-flow__edge-path")].map((e) => Number(e.getAttribute("data-hops") ?? 0));
    return { links: hops.length, hops: hops.reduce((a, b) => a + b, 0), most: Math.max(0, ...hops), counts: [...new Set(hops)].sort((a, b) => a - b) };
  });
  await st(() => window.__cvStore.getState().requestFit());
  await settle(page);
  const all = await drawn();
  check("every link of the crowded page is drawn", all.links === ROWS + COLS, JSON.stringify(all));
  check("with no more hops than a page is drawn with", all.hops <= 24000 && all.hops > 24000 - COLS, JSON.stringify(all));
  check("each link with all of its hops or with none", all.counts.every((n) => n === 0 || n === COLS), JSON.stringify(all.counts));
  const said = await st(() => window.__cvStore.getState().statusMessage ?? "");
  check("and the status line says that some crossings are drawn plain", said.includes(SAID), said);
  // Said once: the page searched again, still over its limit, says nothing more.
  await st(() => window.__cvStore.getState().setStatusMessage(null));
  await st((x) => {
    const s = window.__cvStore.getState();
    const south = s.doc.pages[0].nodes.find((n) => n.id === "cs7").position.y;
    s.onNodesChange([
      { type: "position", id: "cn7", position: { x: x + 20, y: 0 }, dragging: false },
      { type: "position", id: "cs7", position: { x: x + 20, y: south }, dragging: false },
    ]);
  }, FIRST + 7 * STEP);
  await settle(page);
  const after = await drawn();
  check("a link moved, the page is still within its limit", after.hops <= 24000 && after.hops > 24000 - COLS, JSON.stringify(after));
  check("and it is not said a second time", ((await st(() => window.__cvStore.getState().statusMessage)) ?? "") === "");
  check("nor was it said that the page has too many links for hops", !said.includes("links drawn"), said);
  await page.close();
}

// ------------------------------------------------ too many links for hops
// Fifty devices, each linked to every other: 1,225 links, more than hops
// are found for.
{
  const COUNT = 50, PER_ROW = 10;
  const nodes = [];
  const edges = [];
  for (let i = 0; i < COUNT; i++) nodes.push(device(`m${i}`, `MESH-${i}`, (i % PER_ROW) * 420 + (Math.floor(i / PER_ROW) % 2) * 130, Math.floor(i / PER_ROW) * 380 + (i % PER_ROW) * 23));
  for (let i = 0; i < COUNT; i++) for (let j = i + 1; j < COUNT; j++) edges.push(link(`m${i}-${j}`, `m${i}`, `m${j}`, "straight"));
  const page = await open(packageOf("many-links", "Many links", nodes, edges));
  const st = (fn, arg) => page.evaluate(fn, arg);
  const SAID = "This page has more than 1,200 links drawn, and past that many none is drawn with hops";
  const message = () => st(() => window.__cvStore.getState().statusMessage ?? "");
  const drawn = () => st(() => {
    const paths = [...document.querySelectorAll(".react-flow__edge-path")].map((e) => e.getAttribute("d") ?? "");
    return { links: paths.length, hops: paths.reduce((sum, d) => sum + (d.match(/A/g) ?? []).length, 0) };
  });
  await st(() => window.__cvStore.getState().setSettings({ foldFans: false }));
  await st(() => window.__cvStore.getState().requestFit());
  await settle(page);
  const all = await drawn();
  check("every link of the page with too many is drawn, and none with a hop", all.links === edges.length && all.links > 1200 && all.hops === 0, JSON.stringify(all));
  check("and the status line says why", (await message()).includes(SAID), await message());
  // Said once: a device moved, the page as large as it was.
  await st(() => window.__cvStore.getState().setStatusMessage(null));
  await st(() => window.__cvStore.getState().onNodesChange([{ type: "position", id: "m7", position: { x: 7 * 420 + 40, y: 7 * 23 + 30 }, dragging: false }]));
  await settle(page);
  check("a device moved, it is not said a second time", (await message()) === "", await message());
  // Hops switched off say nothing; switched on again from the menu, the
  // press is answered.
  const menu = async (label) => {
    const bare = await page.evaluate(() => {
      const r = document.querySelector(".react-flow__pane").getBoundingClientRect();
      for (let y = r.top + 12; y < r.bottom - 12; y += 14)
        for (let x = r.left + 12; x < r.right - 12; x += 14)
          if (document.elementFromPoint(x, y)?.classList.contains("react-flow__pane")) return { x, y };
      return null;
    });
    if (!bare) return false;
    await page.mouse.click(bare.x, bare.y, { button: "right" });
    await settle(page);
    const item = page.locator(".cv-menu button", { hasText: label });
    const found = (await item.count()) > 0;
    if (found) await item.first().click();
    else await page.keyboard.press("Escape");
    await settle(page);
    return found;
  };
  check("the canvas menu switches hops off", await menu("Stop hopping crossed links"));
  check("which says nothing", (await message()) === "", await message());
  check("and on again", await menu("Hop crossed links"));
  check("and the status line says why none is drawn", (await message()).includes(SAID) && (await drawn()).hops === 0, await message());
  await page.close();
}

// --------------------------------------------- a cable written ten times
// Two switches under a firewall, eight hosts on each, and a link from the
// first switch's last host across to the second switch's first: every link
// names its ports and is on the page ten times, as a discovery drawn onto
// one page ten times left it. Beside it, the same page with one of each.
{
  const COPIES = 10;
  const build = (copies) => {
    const nodes = [device("fw", "FW-A", 1200, 0, "firewall")];
    const edges = [];
    const cable = (id, source, target, a, b) => {
      for (let k = 0; k < copies; k++) edges.push(link(k === 0 ? id : `${id}~${k}`, source, target, "bezier", {}, [a, b]));
    };
    for (let s = 0; s < 2; s++) {
      nodes.push(device(`sw${s}`, `SW-${s}`, 400 + s * 1600, 500, "access-switch"));
      cable(`up${s}`, "fw", `sw${s}`, `internal${s + 1}`, "Port 24");
      for (let h = 0; h < 8; h++) {
        nodes.push(device(`h${s}${h}`, `HOST-${s}${h}`, s * 1700 + h * 190, 1100 + (h % 2) * 200, "workstation"));
        cable(`a${s}${h}`, `sw${s}`, `h${s}${h}`, `Port ${h + 1}`, "");
      }
    }
    // Across the first switch's fan to a host of the second, and back.
    cable("x1", "sw0", "h17", "Port 20", "eth1");
    cable("x2", "sw1", "h00", "Port 21", "eth1");
    return { nodes, edges };
  };
  const once = build(1);
  const many = build(COPIES);
  const seen = async (p) => {
    const page = await open(p);
    const st = (fn, arg) => page.evaluate(fn, arg);
    await st(() => window.__cvStore.getState().setSettings({ foldFans: false }));
    await st(() => window.__cvStore.getState().requestFit());
    await settle(page);
    const drawn = () => st(() => {
      const paths = [...document.querySelectorAll(".react-flow__edge-path")].map((e) => e.getAttribute("d") ?? "");
      return {
        lines: paths.length,
        hops: paths.reduce((sum, d) => sum + (d.match(/A/g) ?? []).length, 0),
        counts: [...document.querySelectorAll(".cv-link-fold.is-same")].map((e) => e.textContent.trim()),
        links: window.__cvStore.getState().doc.pages[0].edges.length,
      };
    });
    const places = () => st(() => Object.fromEntries(window.__cvStore.getState().doc.pages[0].nodes.map((n) => [n.id, { x: n.position.x, y: n.position.y }])));
    return { page, st, drawn, places };
  };
  const a = await seen(packageOf("once", "Once", once.nodes, once.edges));
  const b = await seen(packageOf("many", "Many", many.nodes, many.edges));
  const single = await a.drawn();
  const tenfold = await b.drawn();
  check("the page with one of each cable draws a line for each and counts none", single.lines === once.edges.length && single.counts.length === 0, JSON.stringify(single));
  check("the page with ten of each keeps every link", tenfold.links === once.edges.length * COPIES, String(tenfold.links));
  check("and draws one line for each cable", tenfold.lines === once.edges.length, JSON.stringify({ lines: tenfold.lines, cables: once.edges.length }));
  check("each saying how many links it stands for", tenfold.counts.length === once.edges.length && tenfold.counts.every((c) => c === `${COPIES} links`), JSON.stringify(tenfold.counts.slice(0, 4)));
  check("the lines cross, and hop, as on the page with one of each", single.hops > 0 && tenfold.hops === single.hops, JSON.stringify({ single: single.hops, tenfold: tenfold.hops }));

  for (const [name, run] of [
    ["Arrange by layer", () => window.__cvStore.getState().flowLayout()],
    ["the hub and spoke layout", () => window.__cvStore.getState().autoLayout("radial")],
    ["the mesh layout", () => window.__cvStore.getState().autoLayout("force")],
    ["Tidy", () => window.__cvStore.getState().tidyLayout()],
  ]) {
    await a.st(run);
    await b.st(run);
    await settle(a.page);
    await settle(b.page);
    const [pa, pb] = [await a.places(), await b.places()];
    const [da, db] = [await a.drawn(), await b.drawn()];
    check(`${name} puts the devices where it puts them with one of each cable`, JSON.stringify(pa) === JSON.stringify(pb));
    check(`and draws the same lines and hops`, db.lines === da.lines && db.hops === da.hops && db.counts.length === once.edges.length, JSON.stringify({ once: da.hops, many: db.hops, lines: db.lines }));
  }
  // One of the copies deleted: the line stays, standing for one fewer.
  await b.st(() => window.__cvStore.getState().onEdgesChange([{ type: "remove", id: "up0" }]));
  await settle(b.page);
  const fewer = await b.drawn();
  check("with the first link of a cable deleted, the next is drawn in its place",
    fewer.links === once.edges.length * COPIES - 1 && fewer.lines === once.edges.length && fewer.counts.includes(`${COPIES - 1} links`), JSON.stringify({ links: fewer.links, lines: fewer.lines, counts: fewer.counts.slice(0, 3) }));
  await a.page.close();
  await b.page.close();
}

await browser.close();
console.log(failures === 0 ? "\nall checks passed" : `\n${failures} check(s) failed`);
process.exit(failures === 0 ? 0 : 1);
