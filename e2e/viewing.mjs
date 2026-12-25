// Getting around a diagram, driven through the real app:
// zoom to the selection, saved views, presentation, and the minimap
// coloured by health. Invented names only.
//
//     npm run dev            # in another terminal
//     node e2e/viewing.mjs
import { chromium, settle } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const device = (id, label, x, y) => ({
  id, type: "device", position: { x, y }, width: 76, height: 76,
  data: { label, deviceType: "router", tags: [], addresses: [], locked: false, maintenance: false, showDetails: false },
});
const project = {
  meta: { id: "viewing", name: "Viewing", customer: "", site: "", ticket: "", engineer: "", description: "",
    createdAt: NOW, updatedAt: NOW, archived: false },
  documentVersion: 1,
  document: {
    nodes: [device("near", "LAB-NEAR", 0, 0), device("far", "LAB-FAR", 3000, 2000), device("mid", "LAB-MID", 1500, 1000)],
    edges: [], probes: [], canvas: {},
  },
};

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1500, height: 950 } });
// Every Export section open, as this harness drives exports in them.
await page.addInitScript(() => { window.__cvExportGroupsOpen = true; });
/** The backend the page meets, in whichever window it is opened. */
const backend = ({ p }) => {
  localStorage.setItem("corelens.projects.v1", JSON.stringify({ [p.meta.id]: p }));
  let next = 1;
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback() { return next++; },
    invoke(cmd, args) {
      // The window's own full screen, which a presentation is shown on.
      if (cmd === "window_full_screen") return Promise.resolve(window.__full === true);
      if (cmd === "plugin:window|set_fullscreen") { window.__full = args.value; (window.__fullScreen ??= []).push(args); return Promise.resolve(null); }
      if (cmd === "plugin:event|listen") return Promise.resolve(next++);
      if (cmd === "plugin:dialog|save") return Promise.resolve("/tmp/corelens-viewing-test.svg");
      if (cmd === "pick_export_target") return Promise.resolve({ token: `t-${next++}`, path: args.folder ? `${args.folder}/${args.filename}` : `/tmp/${args.filename}` });
      if (cmd === "pick_export_folder") return Promise.resolve({ token: `f-${next++}`, path: args.folder ?? "/tmp/picked" });
      if (cmd === "save_export") {
        const bytes = Uint8Array.from(atob(args.contentsB64), (c) => c.charCodeAt(0));
        (window.__exports ??= []).push(new TextDecoder().decode(bytes));
        return Promise.resolve(null);
      }
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "",
        description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "load_project") return Promise.resolve({ meta, document_version: p.documentVersion, document: p.document });
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1", minimap: "true" });
      // What the app was asked to open outside itself.
      if (cmd === "open_external_url") { (window.__opened ??= []).push(args.url); return Promise.resolve(null); }
      return Promise.resolve([]);
    },
  };
};
await page.addInitScript(backend, { p: project });
page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));

await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);
await page.locator(".cv-project-open").first().click();
await settle(page);
if (await page.locator(".cv-recovery").count()) {
  await page.locator(".cv-recovery button", { hasText: "Keep what was saved" }).click();
  await settle(page);
}

const viewport = () => page.locator(".react-flow__viewport").evaluate((el) => {
  const m = new DOMMatrixReadOnly(getComputedStyle(el).transform);
  return { x: Math.round(m.e), y: Math.round(m.f), zoom: +m.a.toFixed(3) };
});
const centreOf = (id) => page.evaluate((i) => {
  const r = document.querySelector(`.react-flow__node[data-id="${i}"]`).getBoundingClientRect();
  const pane = document.querySelector(".react-flow__pane").getBoundingClientRect();
  return { dx: Math.round(r.x + r.width / 2 - (pane.x + pane.width / 2)), dy: Math.round(r.y + r.height / 2 - (pane.y + pane.height / 2)) };
}, id);
const canvasMenu = async (label) => {
  const bare = await page.evaluate(() => {
    const r = document.querySelector(".react-flow__pane").getBoundingClientRect();
    for (let y = r.top + 40; y < r.bottom - 40; y += 30)
      for (let x = r.left + 40; x < r.right - 40; x += 30)
        if (document.elementFromPoint(x, y)?.classList.contains("react-flow__pane")) return { x, y };
    return null;
  });
  await page.mouse.click(bare.x, bare.y, { button: "right" });
  await settle(page);
  const item = page.locator(".cv-menu button", { hasText: label });
  const found = (await item.count()) > 0;
  if (found) await item.first().click();
  else await page.keyboard.press("Escape");
  await settle(page);
  return found;
};

// ------------------------------------------------------------- zoom to selection
// Selected the way React Flow selects: at the fitted zoom the device is a few
// pixels across, and a click on it is a test of the mouse, not of this.
await page.evaluate(() => window.__cvStore.getState().onNodesChange([{ type: "select", id: "far", selected: true }]));
await settle(page);
await page.mouse.move(5, 5);
await page.keyboard.press("Shift+F");
await settle(page);
let c = await centreOf("far");
check("Shift+F centres the selected device", Math.abs(c.dx) < 30 && Math.abs(c.dy) < 30, JSON.stringify(c));
check("and zooms in on it", (await viewport()).zoom >= 1.5, JSON.stringify(await viewport()));

// ------------------------------------------------------------- saved views
const atFar = await viewport();
check("the canvas menu saves this view", await canvasMenu("Save this view"));
const saved = await page.evaluate(() => {
  const d = window.__cvStore.getState().doc;
  const pg = d.pages.find((p) => p.id === d.activePageId) ?? d.pages[0];
  return pg.canvas.viewpoints ?? [];
});
check("as View 1 on the page, where the viewport was",
  saved.length === 1 && saved[0].name === "View 1" && Math.round(saved[0].x) === atFar.x && +saved[0].zoom.toFixed(3) === atFar.zoom,
  JSON.stringify({ saved, atFar }));
await page.keyboard.press("f");
await settle(page);
check("fitting the sheet moves away from it", JSON.stringify(await viewport()) !== JSON.stringify(atFar));
await page.keyboard.press("Alt+1");
await settle(page);
const back = await viewport();
check("Alt+1 comes back to it", Math.abs(back.x - atFar.x) <= 1 && Math.abs(back.y - atFar.y) <= 1 && back.zoom === atFar.zoom,
  JSON.stringify({ back, atFar }));
check("the canvas menu can forget it", await canvasMenu("Forget View 1"));
const left = await page.evaluate(() => {
  const d = window.__cvStore.getState().doc;
  return (d.pages.find((p) => p.id === d.activePageId) ?? d.pages[0]).canvas.viewpoints ?? [];
});
check("and then it is gone", left.length === 0, JSON.stringify(left));

// ------------------------------------------------------------- minimap health
check("the minimap is drawn plain by default", (await page.locator(".cv-minimap.is-health").count()) === 0);
check("the canvas menu colours it by health", await canvasMenu("Colour the minimap by health"));
check("which it then is", (await page.locator(".cv-minimap.is-health").count()) === 1);
check("with each device carrying its status", (await page.locator(".cv-minimap .cv-mm-unknown").count()) === 3,
  `${await page.locator(".cv-minimap .cv-mm-unknown").count()}`);

// A section is the ground its devices stand on: an outline in the overview,
// where it was a block over everything inside it.
{
  await page.evaluate(() => window.__cvStore.getState().addNode({ id: "sec", type: "device", position: { x: -100, y: -100 }, width: 3400, height: 2400, data: { label: "Server room", deviceType: "zone", tags: [], addresses: [] } }));
  await settle(page);
  const drawn = await page.evaluate(() => {
    const el = document.querySelector(".cv-minimap .cv-mm-area");
    const cs = el ? getComputedStyle(el) : null;
    return cs && { fill: cs.fill, stroke: cs.stroke, width: cs.strokeWidth };
  });
  const clear = (c) => c === "none" || c === "transparent" || /, 0\)$/.test(c ?? "");
  check("a section in the overview is an outline and not a block", !!drawn && clear(drawn.fill) && !clear(drawn.stroke), JSON.stringify(drawn));
  await page.evaluate(() => window.__cvStore.getState().undo());
  await settle(page);
}

// ------------------------------------------------------------- presentation
await page.evaluate(() => window.__cvStore.getState().addPage("Second page"));
await settle(page);
await page.evaluate(() => {
  const s = window.__cvStore.getState();
  s.setActivePage(s.doc.pages[0].id);
});
await settle(page);
await page.mouse.move(5, 5);
await page.keyboard.press("F5");
// The window is asked for full screen, which answers in its own time;
// leaving presentation before it has been entered leaves the window full screen.
await page.waitForFunction(() => window.__full === true);
await settle(page);
const chrome = () => page.evaluate(() => ({
  presenting: document.querySelector(".cv-workspace")?.classList.contains("is-presenting"),
  topbar: [...document.querySelectorAll(".cv-topbar-wrap")].some((e) => e.getBoundingClientRect().height > 0),
  palette: [...document.querySelectorAll(".cv-palette")].some((e) => e.getBoundingClientRect().width > 0),
  inspector: [...document.querySelectorAll(".cv-inspector")].some((e) => e.getBoundingClientRect().width > 0),
  tabs: [...document.querySelectorAll(".cv-page-tabs")].some((e) => e.getBoundingClientRect().height > 0),
  canvasWidth: document.querySelector(".cv-canvas")?.getBoundingClientRect().width ?? 0,
}));
let ch = await chrome();
check("F5 presents", ch.presenting === true, JSON.stringify(ch));
check("with the toolbar, panels and page tabs gone", !ch.topbar && !ch.palette && !ch.inspector && !ch.tabs, JSON.stringify(ch));
check("and the diagram filling the window", ch.canvasWidth >= 1400, JSON.stringify(ch));
const activeName = () => page.evaluate(() => {
  const d = window.__cvStore.getState().doc;
  return (d.pages.find((p) => p.id === d.activePageId) ?? d.pages[0]).name;
});
const first = await activeName();
await page.keyboard.press("PageDown");
await settle(page);
check("Page Down goes to the next page", (await activeName()) === "Second page", `${first} -> ${await activeName()}`);
await page.keyboard.press("ArrowLeft");
await settle(page);
check("the left arrow goes back", (await activeName()) === first, await activeName());
await page.keyboard.press("Delete");
await settle(page);
const stillThree = await page.evaluate(() => {
  const d = window.__cvStore.getState().doc;
  return (d.pages.find((p) => p.id === d.activePageId) ?? d.pages[0]).nodes.length;
});
check("editing keys do nothing while presenting", stillThree === 3, `${stillThree}`);
await page.keyboard.press("Escape");
await settle(page);
ch = await chrome();
check("Esc leaves presentation, and the chrome comes back", ch.presenting === false && ch.topbar, JSON.stringify(ch));

// ------------------------------------------------------------- presenting shows the page and changes nothing
// The page is fitted to the screen on the way in, whatever the view was;
// while it is presented nothing on it can be changed, by the pointer, a
// menu or a key; F fits it again and stays; and leaving puts back the view
// the person had.
{
  const st = (fn, arg) => page.evaluate(fn, arg);
  const view = () => st(() => {
    const m = new DOMMatrixReadOnly(getComputedStyle(document.querySelector(".react-flow__viewport")).transform);
    return { k: Math.round(m.a * 1000) / 1000, x: Math.round(m.e), y: Math.round(m.f) };
  });
  /** The page as it is kept: every object and link, and the steps to undo. */
  const kept = () => st(() => {
    const s = window.__cvStore.getState();
    const pg = s.doc.pages.find((p) => p.id === s.doc.activePageId) ?? s.doc.pages[0];
    return JSON.stringify({
      pages: s.doc.pages.length,
      nodes: pg.nodes.map((n) => [n.id, Math.round(n.position.x), Math.round(n.position.y), n.width, n.height, n.data.label, Boolean(n.data.locked)]),
      edges: pg.edges.map((e) => [e.id, e.source, e.target]),
      past: s.past.length,
    });
  });
  const presenting = () => st(() => ({
    on: document.querySelector(".cv-workspace")?.classList.contains("is-presenting") === true,
    full: window.__full === true,
  }));
  /** Whether every device is on screen, and how much of the window they span. */
  const shown = () => st(() => {
    const boxes = [...document.querySelectorAll(".react-flow__node")].map((n) => n.getBoundingClientRect());
    const inside = boxes.every((b) => b.left >= 0 && b.top >= 0 && b.right <= window.innerWidth && b.bottom <= window.innerHeight);
    const w = Math.max(...boxes.map((b) => b.right)) - Math.min(...boxes.map((b) => b.left));
    const h = Math.max(...boxes.map((b) => b.bottom)) - Math.min(...boxes.map((b) => b.top));
    return { count: boxes.length, inside, span: Math.max(w / window.innerWidth, h / window.innerHeight) };
  });
  const fitted = (v) => v.count === 3 && v.inside && v.span > 0.5;
  const at = async (id) => {
    const b = await page.locator(`.react-flow__node[data-id="${id}"]`).boundingBox();
    return { x: b.x + b.width / 2, y: b.y + b.height / 2, r: b.width / 2 };
  };
  const menuItems = () => page.locator(".cv-menu button").allInnerTexts().then((all) => all.map((x) => x.trim()));

  // Something to undo, two devices selected, and a view zoomed in on one.
  await st(() => {
    const s = window.__cvStore.getState();
    s.commit();
    s.updateNodeData("mid", { label: "LAB-MIDDLE" });
    // A device with a link kept on it: its runbook.
    s.updateNodeData("far", { link: "https://wiki.example/runbook" });
    s.onNodesChange([{ type: "select", id: "near", selected: true }, { type: "select", id: "mid", selected: true }, { type: "select", id: "far", selected: false }]);
  });
  await settle(page);
  const pane = await page.locator(".react-flow__pane").boundingBox();
  await page.mouse.move(pane.x + pane.width / 2, pane.y + pane.height / 2);
  for (let i = 0; i < 8; i++) await page.mouse.wheel(0, -120);
  await settle(page);
  const before = await view();
  const was = await kept();
  check("before presenting, the view is zoomed in past the page", !fitted(await shown()), JSON.stringify(await shown()));

  const present = async () => {
    await page.keyboard.press("F5");
    await page.waitForFunction(() => window.__full === true);
    await page.waitForFunction(() => {
      const boxes = [...document.querySelectorAll(".react-flow__node")].map((n) => n.getBoundingClientRect());
      return boxes.length === 3 && boxes.every((b) => b.left >= 0 && b.top >= 0 && b.right <= window.innerWidth && b.bottom <= window.innerHeight);
    }, null, { timeout: 5000 }).catch(() => {});
    await settle(page);
  };
  await present();
  check("presenting fits the page to the screen, whatever the view was", fitted(await shown()), JSON.stringify(await shown()));

  // The page alone: what was selected is drawn as everything else is, and
  // nothing of the window's floats over it. The screen is the window's own
  // full screen: the page's takes F and Escape for itself on some engines.
  const drawnSelected = () => st(() => ({
    nodes: document.querySelectorAll(".react-flow__node.selected").length,
    handles: document.querySelectorAll(".react-flow__resize-control").length,
    links: document.querySelectorAll(".react-flow__edge.selected").length,
    askAi: [...document.querySelectorAll(".cv-ask-ai, .cv-ai-chat")].filter((e) => e.getBoundingClientRect().width > 0).length,
    page: document.fullscreenElement !== null,
  }));
  {
    const d = await drawnSelected();
    check("while presenting, nothing is drawn selected", d.nodes === 0 && d.handles === 0 && d.links === 0, JSON.stringify(d));
    check("…and Ask AI is not over the page", d.askAi === 0, JSON.stringify(d));
    check("…and it is the window that is full screen, so the page hears every key", !d.page && (await presenting()).full, JSON.stringify(d));
  }

  // By the pointer: a device dragged, a link drawn from a ring, a name and
  // the bare canvas double-clicked.
  const mid = await at("mid");
  const v0 = await view();
  await page.mouse.move(mid.x, mid.y, { steps: 3 });
  await page.mouse.down();
  await page.mouse.move(mid.x + 90, mid.y + 60, { steps: 10 });
  await page.mouse.up();
  await settle(page);
  check("a device dragged while presenting stays where it is", (await kept()) === was, await kept());
  const v1 = await view();
  check("…and the drag moves the view instead", Math.abs(v1.x - v0.x - 90) <= 2 && Math.abs(v1.y - v0.y - 60) <= 2 && v1.k === v0.k, JSON.stringify([v0, v1]));
  {
    const a = await at("mid"), b = await at("near");
    await page.mouse.move(a.x, a.y, { steps: 3 });
    await settle(page);
    check("no ring to draw a link from is offered", (await page.locator(".cv-link-band, .cv-link-grip").count()) === 0, String(await page.locator(".cv-link-band, .cv-link-grip").count()));
    // Where the ring is: a sixth further out than the device's own box.
    await page.mouse.move(a.x - a.r * 1.1, a.y, { steps: 3 });
    await settle(page);
    await page.mouse.down();
    await page.mouse.move(b.x, b.y, { steps: 12 });
    await page.mouse.up();
    await settle(page);
    check("a drag from a device's ring to another draws no link", (await kept()) === was, await kept());
  }
  {
    const a = await at("far");
    await page.mouse.dblclick(a.x, a.y + a.r + 14);
    await settle(page);
    await page.mouse.dblclick(a.x - 200, a.y - 200);
    await settle(page);
    const editors = await page.locator(".cv-inline-edit").count();
    check("a double-click opens nothing to type into, on a name or on the canvas", editors === 0 && (await kept()) === was, `${editors} ${await kept()}`);
  }

  // By a menu: the canvas's and a device's are presenting's own.
  {
    const a = await at("far");
    await page.mouse.click(a.x - 200, a.y - 200, { button: "right" });
    await settle(page);
    const onCanvas = await menuItems();
    check("a right-click on the canvas offers what presenting has, and nothing that edits", (await page.locator(".cv-menu").count()) === 1 && onCanvas.length === 4 && /^Fit the page/.test(onCanvas[0]) && onCanvas.some((x) => /^Stop presenting/.test(x)) && !onCanvas.some((x) => /Add|Paste|Delete|Duplicate|Lock/.test(x)), JSON.stringify(onCanvas));
    await page.keyboard.press("Escape");
    await settle(page);
    if (process.env.BROWSER === "webkit") {
      // While the page fills the screen WebKit has Escape for itself: it
      // ends the full screen at once, and the page is told only that it has
      // ended. The presentation ends with it, menu and all. (In the Linux
      // application the window fills the screen and Escape is the page's.)
      check("in WebKit Esc leaves the full screen, and the presentation and its menu with it", (await page.locator(".cv-menu").count()) === 0 && !(await presenting()).on && !(await presenting()).full, JSON.stringify(await presenting()));
      await present();
    } else {
      check("Esc closes the menu and stays in the presentation", (await page.locator(".cv-menu").count()) === 0 && (await presenting()).on, JSON.stringify(await presenting()));
      // Left by the system's own means, with the menu open.
      await page.mouse.click(a.x - 200, a.y - 200, { button: "right" });
      await settle(page);
      await st(() => { window.__full = false; window.dispatchEvent(new Event("resize")); });
      await page.waitForFunction(() => window.__full !== true);
      await settle(page);
      check("a presentation the system ends takes its open menu with it", (await page.locator(".cv-menu").count()) === 0 && !(await presenting()).on, JSON.stringify(await presenting()));
      await present();
    }
    await page.mouse.click(a.x, a.y, { button: "right" });
    await settle(page);
    const onDevice = await menuItems();
    check("a right-click on a device offers the same", (await page.locator(".cv-menu").count()) === 1 && JSON.stringify(onDevice) === JSON.stringify(onCanvas), JSON.stringify(onDevice));
    // A press elsewhere on the page closes it.
    await page.mouse.click(a.x - 200, a.y - 200);
    await settle(page);
    check("a press on the page closes the menu", (await page.locator(".cv-menu").count()) === 0);
    check("nothing was selected or changed by any of it", (await kept()) === was, await kept());
  }

  // Following a link is looking, not changing: the link kept on a device
  // still opens at a click. A press on it that moves the view opens nothing.
  {
    const badge = page.locator('.react-flow__node[data-id="far"] .cv-glyph-link');
    check("a device's link is shown on it while presenting", (await badge.count()) === 1, String(await badge.count()));
    const b = await badge.boundingBox();
    const on = { x: b.x + b.width / 2, y: b.y + b.height / 2 };
    await page.mouse.click(on.x, on.y);
    await settle(page);
    const opened = await st(() => window.__opened ?? []);
    check("a click on a device's link opens it while presenting", JSON.stringify(opened) === JSON.stringify(["https://wiki.example/runbook"]), JSON.stringify(opened));
    check("…and changes nothing, and stays in the presentation", (await kept()) === was && (await presenting()).on, await kept());
    const v = await view();
    await page.mouse.move(on.x, on.y);
    await page.mouse.down();
    await page.mouse.move(on.x + 60, on.y + 40, { steps: 8 });
    await page.mouse.up();
    await settle(page);
    const moved = await view();
    check("a drag begun on the link moves the view", Math.abs(moved.x - v.x - 60) <= 2 && Math.abs(moved.y - v.y - 40) <= 2, JSON.stringify([v, moved]));
    check("…and opens nothing", (await st(() => (window.__opened ?? []).length)) === 1, JSON.stringify(await st(() => window.__opened)));
  }

  // By a key: delete, duplicate, cut, paste, undo, arrange, nudge, rename.
  for (const key of ["Delete", "Backspace", "Control+d", "Control+x", "Control+v", "Control+z", "Control+Alt+l", "Control+Alt+t", "Control+a", "F2", "Enter", "Control+g", "l"]) {
    await page.keyboard.press(key);
  }
  await settle(page);
  check("no key changes the page while presenting", (await kept()) === was && (await page.locator(".cv-inline-edit").count()) === 0, await kept());

  // The wheel still zooms, and F fits the page again without leaving.
  {
    const a = await at("mid");
    await page.mouse.move(a.x, a.y);
    for (let i = 0; i < 6; i++) await page.mouse.wheel(0, -120);
    await settle(page);
    check("the wheel still zooms while presenting", !fitted(await shown()), JSON.stringify(await shown()));
    await page.keyboard.press("f");
    await settle(page);
    const now = await presenting();
    check("F fits the page again", fitted(await shown()), JSON.stringify(await shown()));
    check("…and stays in the presentation, on the whole screen", now.on && now.full, JSON.stringify(now));
    for (let i = 0; i < 6; i++) await page.mouse.wheel(0, -120);
    await settle(page);
    await page.mouse.click(a.x, a.y, { button: "right" });
    await settle(page);
    await page.locator(".cv-menu button", { hasText: /^Fit the page/ }).click();
    await settle(page);
    check("Fit the page in the menu does the same", fitted(await shown()) && (await presenting()).on, JSON.stringify(await shown()));
  }

  // Leaving puts back the view the person had.
  await page.mouse.click(pane.x + 40, pane.y + 40, { button: "right" });
  await settle(page);
  await page.locator(".cv-menu button", { hasText: /^Stop presenting/ }).click();
  await page.waitForFunction(() => window.__full !== true);
  await settle(page);
  const after = await view();
  check("Stop presenting leaves it", !(await presenting()).on, JSON.stringify(await presenting()));
  check("…with the view the person had before", after.k === before.k && Math.abs(after.x - before.x) <= 2 && Math.abs(after.y - before.y) <= 2, JSON.stringify([before, after]));
  check("…and the page as it was", (await kept()) === was, await kept());
  const again = await st(() => window.__cvStore.getState().doc.pages[0].nodes.filter((n) => n.selected).map((n) => n.id).sort().join(","));
  check("…with what was selected selected again", again === "mid,near", again);
  // And what was refused there works again here.
  await page.keyboard.press("Control+z");
  await settle(page);
  const label = await st(() => window.__cvStore.getState().doc.pages[0].nodes.find((n) => n.id === "mid").data.label);
  check("out of the presentation, Undo works again", label === "LAB-MID", String(label));
  await st(() => window.__cvStore.getState().selectNone());
  await st(() => window.__cvStore.getState().requestFit());
  await settle(page);
}

// ------------------------------------------------------------- far zoom
{
  // Below 500 objects the canvas never drops detail: this three-device page
  // keeps it at any zoom.
  const pb0 = await page.locator(".react-flow__pane").boundingBox();
  await page.mouse.move(pb0.x + pb0.width / 2, pb0.y + pb0.height / 2);
  for (let i = 0; i < 40; i++) await page.mouse.wheel(0, 120);
  await settle(page);
  check("a small page keeps its detail however far out it is zoomed",
    (await page.locator(".cv-canvas.is-far").count()) === 0, `zoom ${(await viewport()).zoom}`);
  // A large page: 600 more devices, far off to one side.
  await page.evaluate(() => {
    const st = window.__cvStore.getState();
    const d = st.doc;
    const extra = Array.from({ length: 600 }, (_, i) => ({
      id: `bulk${i}`, type: "device", position: { x: 8000 + (i % 30) * 160, y: 8000 + Math.floor(i / 30) * 140 },
      width: 76, height: 76,
      data: { label: `BULK-${i}`, deviceType: "access-switch", tags: [], addresses: [], locked: false, maintenance: false, showDetails: false },
    }));
    window.__cvStore.setState({ doc: { ...d, pages: d.pages.map((p, i) => (i === 0 ? { ...p, nodes: [...p.nodes, ...extra] } : p)) } });
  });
  await settle(page);
  await page.evaluate(() => window.__cvStore.getState().onNodesChange([{ type: "select", id: "mid", selected: true }]));
  await page.mouse.move(5, 5);
  await page.keyboard.press("Shift+F");
  await settle(page);
  await page.evaluate(() => window.__cvStore.getState().selectNone());
  const zoomNow = async () => (await viewport()).zoom;
  // A rendered box, not the element's own display: hidden by its parent, a
  // label still reports its own display as "block".
  const labelShown = () => page.locator('.react-flow__node[data-id="mid"] .cv-glyph-label').evaluate((el) => el.getClientRects().length > 0);
  const paneBox = await page.locator(".react-flow__pane").boundingBox();
  await page.mouse.move(paneBox.x + paneBox.width / 2, paneBox.y + paneBox.height / 2);
  for (let i = 0; i < 40 && (await zoomNow()) >= 0.35; i++) await page.mouse.wheel(0, 120);
  await settle(page);
  check("zoomed out past 0.4, the canvas draws without detail",
    (await zoomNow()) < 0.4 && (await page.locator(".cv-canvas.is-far").count()) === 1, `zoom ${await zoomNow()}`);
  check("a device's name is not drawn", !(await labelShown()));
  // Whichever device's grab area is really under the pointer at this zoom —
  // one may have been carried under the toolbar by the zoom.
  const target = await page.evaluate(() => {
    for (const id of ["mid", "near", "far"]) {
      const hit = document.querySelector(`.react-flow__node[data-id="${id}"] .cv-glyph-hit`);
      if (!hit) continue;
      const r = hit.getBoundingClientRect();
      const x = r.x + r.width / 2;
      const y = r.y + r.height / 2;
      if (document.elementFromPoint(x, y) === hit) return { id, x, y };
    }
    return null;
  });
  check("a device is on screen to drag", target !== null);
  if (target) {
    const posOf = (id) => page.evaluate((i) => window.__cvStore.getState().doc.pages[0].nodes.find((n) => n.id === i).position, target.id);
    const from = await posOf();
    await page.mouse.move(target.x, target.y);
    await page.mouse.down();
    await page.mouse.move(target.x + 60, target.y + 30, { steps: 8 });
    await page.mouse.up();
    await settle(page);
    const to = await posOf();
    check("but a device can still be dragged", Math.round(to.x) !== Math.round(from.x), JSON.stringify({ id: target.id, from, to }));
  }
  for (let i = 0; i < 40 && (await zoomNow()) < 0.6; i++) await page.mouse.wheel(0, -120);
  await settle(page);
  check("zoomed back in, the detail returns",
    (await page.locator(".cv-canvas.is-far").count()) === 0 && (await labelShown()), `zoom ${await zoomNow()}`);
}

// ------------------------------------------------------------- print-friendly export
{
  const exportMenu = page.locator("details.cv-dropdown", { has: page.locator("summary", { hasText: "Export" }) });
  const exportSvg = async (printFriendly) => {
    if (!(await exportMenu.evaluate((d) => d.open))) await exportMenu.locator("summary").click();
    await settle(page);
    const box = page.locator(".cv-dropdown-menu label", { hasText: "Print-friendly" }).locator("input");
    if ((await box.isChecked()) !== printFriendly) await box.click();
    await page.locator(".cv-dropdown-menu button", { hasText: "Diagram as SVG" }).click();
    await settle(page);
    return page.evaluate(() => (window.__exports ?? []).at(-1) ?? "");
  };
  const grey = (c) => /^#([0-9a-f]{2})\1\1$/i.test(c);
  const colourful = await exportSvg(false);
  const colours = colourful.match(/#[0-9a-fA-F]{6}\b/g) ?? [];
  check("an ordinary export has colour in it", colours.some((c) => !grey(c)), `${colours.length} colours`);
  const printed = await exportSvg(true);
  const printedColours = printed.match(/#[0-9a-fA-F]{6}\b/g) ?? [];
  check("a print-friendly export has only greys", printedColours.length > 0 && printedColours.every(grey),
    JSON.stringify([...new Set(printedColours.filter((c) => !grey(c)))]));
  check("on white paper", /<rect width="100%" height="100%" fill="#ffffff"\/>/.test(printed));
  if (process.env.PRINT_OUT) (await import("node:fs")).writeFileSync(process.env.PRINT_OUT, printed);
}

// ------------------------------------------------------------- an export fitted to the diagram
// Page: Fit the diagram sizes the file to the drawing and a margin, on the
// ground chosen, however large the page on screen is.
{
  // A page of its own, far larger than what is drawn on it: three devices
  // near its middle, one of them named by its address.
  await page.evaluate(() => {
    const s = window.__cvStore.getState();
    s.addPage("Small drawing");
    const dev = (id, label, x, y, address) => ({
      id, type: "device", position: { x, y }, width: 76, height: 76,
      data: { label, deviceType: "router", tags: [], addresses: address ? [{ id: `${id}-a`, label: "Management", address, isPrimary: true }] : [], locked: false, maintenance: false, showDetails: Boolean(address) },
    });
    s.addNode(dev("fit-near", "LAB-NEAR", 1400, 1000));
    s.addNode(dev("fit-mid", "LAB-MID", 1700, 1000, "192.0.2.20"));
    s.addNode(dev("fit-far", "203.0.113.5", 1700, 1250, "203.0.113.5"));
    s.setCanvas({ sheetRect: { x: 0, y: 0, w: 3200, h: 2400 }, growPage: false });
    s.setSettings({ ground: "light" });
  });
  await settle(page);
  check("the page on screen is far larger than what is drawn on it", await page.evaluate(() => {
    const s = window.__cvStore.getState();
    const pg = s.doc.pages.find((p) => p.id === s.doc.activePageId);
    return pg.name === "Small drawing" && pg.nodes.length === 3 && pg.canvas.sheetRect.w === 3200;
  }));
  const exportMenu = page.locator("details.cv-dropdown", { has: page.locator("summary", { hasText: "Export" }) });
  const exportOn = async (paper) => {
    if (!(await exportMenu.evaluate((d) => d.open))) await exportMenu.locator("summary").click();
    await settle(page);
    const friendly = page.locator(".cv-dropdown-menu label", { hasText: "Print-friendly" }).locator("input");
    if (await friendly.isChecked()) await friendly.click();
    await page.locator('[data-field="export-paper"]').selectOption(paper);
    await settle(page);
    await page.locator(".cv-dropdown-menu button", { hasText: "Diagram as SVG" }).click();
    await settle(page);
    const svg = await page.evaluate(() => (window.__exports ?? []).at(-1) ?? "");
    const size = /<svg[^>]* width="([\d.]+)" height="([\d.]+)"/.exec(svg);
    const shift = /<g(?: clip-path="[^"]*")? transform="translate\((-?[\d.]+), (-?[\d.]+)\)">/.exec(svg);
    return { svg, w: Number(size?.[1] ?? 0), h: Number(size?.[2] ?? 0), dx: Number(shift?.[1] ?? NaN), dy: Number(shift?.[2] ?? NaN) };
  };
  const fit = await exportOn("fit");
  // The drawing is 376 wide and 326 high, with its names under it.
  check("Fit the diagram: the file is the size of the drawing and a margin, not of the page on screen", fit.w > 0 && fit.w <= 1000 && fit.h <= 760, `${fit.w} x ${fit.h}`);
  const left = 1400 + fit.dx, top = 1000 + fit.dy, right = fit.w - (1776 + fit.dx), bottom = fit.h - (1326 + fit.dy);
  check("…with a margin round the drawing on every side", left >= 40 && top >= 40 && right >= 40 && bottom >= 40, JSON.stringify({ left, top, right, bottom }));
  check("…close to it at the top and the left", left <= 140 && top <= 260, JSON.stringify({ left, top }));
  check("…on the ground chosen", /<rect width="100%" height="100%" fill="#ffffff"\/>/.test(fit.svg), /<rect width="100%" height="100%" fill="[^"]*"\/>/.exec(fit.svg)?.[0] ?? "no ground");
  check("…with everything drawn in it", ["LAB-NEAR", "LAB-MID", "203.0.113.5", "192.0.2.20"].every((x) => fit.svg.includes(`>${x}<`)), fit.svg.length + " characters");
  const twice = fit.svg.split(">203.0.113.5<").length - 1;
  check("a device named by its address has it written once, as on the canvas", twice === 1, `${twice} times`);
  const a4 = await exportOn("a4");
  check("on a paper, the file is still that paper", Math.abs(a4.w / a4.h - 297 / 210) < 0.02 || Math.abs(a4.h / a4.w - 297 / 210) < 0.02, `${a4.w} x ${a4.h}`);
}

// ------------------------------------------------------------- presenting and the window's full screen
// Some web views take F and Escape for themselves while an element of the
// page is in full screen, and end the full screen at each. So the window is
// put in full screen and no element is, by a call that names the main window
// alone; and one the desktop takes out of full screen ends the presentation.
{
  const there = await browser.newContext({
    userAgent: "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Safari/605.1.15",
    viewport: { width: 1400, height: 860 },
  });
  const linux = await there.newPage();
  linux.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
  await linux.addInitScript(backend, { p: project });
  // The screen keeps its size whatever size the window is given here.
  await linux.addInitScript(() => Object.defineProperty(window, "screen", { value: { width: 1600, height: 1000 } }));
  await linux.goto(URL, { waitUntil: "networkidle" });
  await settle(linux);
  await linux.locator(".cv-project-open").first().click();
  await settle(linux);
  if (await linux.locator(".cv-recovery").count()) {
    await linux.locator(".cv-recovery button", { hasText: "Keep what was saved" }).click();
    await settle(linux);
  }
  const state = () => linux.evaluate(() => ({
    presenting: document.querySelector(".cv-workspace")?.classList.contains("is-presenting") === true,
    element: document.fullscreenElement !== null,
    asked: (window.__fullScreen ?? []).map((a) => `${a.label}:${a.value}`).join(),
  }));
  await linux.mouse.move(5, 5);
  await linux.keyboard.press("F5");
  await settle(linux);
  let s = await state();
  check("F5 puts the window in full screen, and no element of the page", s.presenting && !s.element && s.asked === "main:true", JSON.stringify(s));
  await linux.setViewportSize({ width: 1600, height: 1000 });
  await settle(linux);
  for (const key of ["f", "Shift+F"]) {
    await linux.keyboard.press(key);
    await settle(linux);
  }
  s = await state();
  check("F fits the page and the presentation goes on", s.presenting && s.asked === "main:true", JSON.stringify(s));
  await linux.keyboard.press("Escape");
  await settle(linux);
  s = await state();
  check("Esc leaves it, and the window comes out of full screen", !s.presenting && s.asked === "main:true,main:false", JSON.stringify(s));
  await linux.keyboard.press("F5");
  await settle(linux);
  await linux.evaluate(() => { window.__full = false; });
  await linux.setViewportSize({ width: 1400, height: 860 });
  await settle(linux);
  s = await state();
  check("taken out of full screen by the desktop, it is left too", !s.presenting && s.asked.endsWith("main:true,main:false"), JSON.stringify(s));
  await there.close();
}

await browser.close();
console.log(failures === 0 ? "\nall checks passed" : `\n${failures} check(s) failed`);
process.exit(failures === 0 ? 0 : 1);
