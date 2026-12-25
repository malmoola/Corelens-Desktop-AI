// Parallel links folded into one "N links" line: three links between two
// devices drawn as one line with a count, in the colour of the worst of them;
// a click opens them; a box round the devices catches the links; with the
// page's switch off, or on a page saved before it, each is drawn; a diagnosis
// through one of them opens the fold; a picture export follows the switch.
//
//     npm run dev            # in another terminal
//     node e2e/bundles.mjs
import { chromium, settle } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

// The links' port labels (Gi0/1…) do not fit the devices' own port naming,
// so they name no port the device has and the links may fold; a link on a
// named port, or a crawled link on an interface, is always drawn.
const dev = (id, label, x, y) => ({ id, type: "device", position: { x, y }, width: 76, height: 76,
  data: { label, deviceType: "router", tags: [], addresses: [], locked: false, maintenance: false, showDetails: false, portCount: 8, portNaming: "Gi1/0/{n}" } });
const wire = (id, source, target, port = "") => ({ id, source, target, type: "live",
  data: { sourcePortLabel: port, targetPortLabel: port, label: "", direction: "none", width: 2, enabled: true, maintenance: false, pathType: "bezier", healthRule: { type: "manual", manualStatus: id === "e3" ? "down" : "healthy" } } });
const base = { gridEnabled: false, snapEnabled: false, minimap: false, nodeStyle: "glyph" };
const page = (id, name, canvas) => ({ id, name, canvas,
  nodes: [dev(`${id}a`, `EDGE-${id}`, 0, 0), dev(`${id}b`, `CORE-${id}`, 420, 0), dev(`${id}c`, `ACCESS-${id}`, 420, 300)],
  edges: [wire("e1", `${id}a`, `${id}b`, "Gi0/1"), wire("e2", `${id}a`, `${id}b`, "Gi0/2"), wire("e3", `${id}b`, `${id}a`, "Gi0/3"), wire("e4", `${id}b`, `${id}c`)].map((e) => ({ ...e, id: `${id}-${e.id}` })) });
const project = {
  meta: { id: "fold", name: "Folded links", customer: "", site: "", createdAt: NOW, updatedAt: NOW },
  document: { activePageId: "p1", probes: [], pages: [page("p1", "Folded", { ...base, foldParallel: true }), page("p2", "Saved before", base)] },
};

const browser = await chromium.launch();
const tab = await (await browser.newContext({ viewport: { width: 1400, height: 900 } })).newPage();
await tab.addInitScript(({ p }) => {
  let next = 1;
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback() { return next++; },
    invoke(cmd) {
      if (cmd === "plugin:event|listen") return Promise.resolve(next++);
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "load_project") return Promise.resolve({ meta, document_version: 2, document: p.document });
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1" });
      return Promise.resolve([]);
    },
  };
}, { p: project });
tab.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
await tab.goto(URL, { waitUntil: "networkidle" });
await settle(tab);
await tab.locator(".cv-project-open").first().click();
await tab.waitForSelector(".react-flow__node");
await settle(tab);

const st = (fn, arg) => tab.evaluate(fn, arg);
const drawn = () => st(() => [...document.querySelectorAll(".react-flow__edge")].map((e) => e.getAttribute("data-id")).sort());
const chip = () => tab.locator(".cv-link-fold");

// ------------------------------------------------------------- folded
{
  const ids = await drawn();
  check("three links between two devices are drawn as one line", ids.length === 2 && ids.includes("fold:p1a|p1b"), JSON.stringify(ids));
  check("…labelled with how many", (await chip().count()) === 1 && (await chip().innerText()) === "3 links", await chip().innerText().catch(() => ""));
  const look = await st(() => {
    const g = document.querySelector('.react-flow__edge[data-id="fold:p1a|p1b"]');
    return { double: g?.querySelector('[data-kind="bundle"]') !== null, status: document.querySelector(".cv-link-fold")?.getAttribute("data-status") };
  });
  check("…as a single line, not a port-channel's double one", look.double === false, JSON.stringify(look));
  check("…in the colour of the worst of them", look.status === "down", JSON.stringify(look));
  check("the document still holds all three", (await st(() => window.__cvStore.getState().doc.pages[0].edges.length)) === 4);
}

// ------------------------------------------------------------- a box round them
{
  // Drawn across the folded line, between the devices and clear of both.
  const a = await tab.locator('.react-flow__node[data-id="p1a"]').boundingBox();
  const b = await tab.locator('.react-flow__node[data-id="p1b"]').boundingBox();
  const midX = (a.x + a.width + b.x) / 2;
  const lineY = a.y + a.height / 2;
  await tab.mouse.move(midX - 60, lineY - 30);
  await tab.mouse.down();
  await tab.mouse.move(midX - 20, lineY + 30, { steps: 12 });
  await tab.mouse.up();
  await settle(tab);
  const sel = await st(() => window.__cvStore.getState().doc.pages[0].edges.filter((e) => e.selected).map((e) => e.id).sort());
  check("a box across the folded line catches every link it holds", ["p1-e1", "p1-e2", "p1-e3"].every((id) => sel.includes(id)), JSON.stringify(sel));
  check("…and, selected, they are drawn each on its own", (await drawn()).includes("p1-e2") && !(await drawn()).includes("fold:p1a|p1b"), JSON.stringify(await drawn()));
  await st(() => window.__cvStore.getState().selectNone());
  await settle(tab);
  check("let go of, they fold again", (await drawn()).includes("fold:p1a|p1b"), JSON.stringify(await drawn()));
}

// ------------------------------------------------------------- a click opens them
{
  await chip().click();
  await settle(tab);
  const ids = await drawn();
  check("a click on the count opens them, each drawn", ["p1-e1", "p1-e2", "p1-e3"].every((id) => ids.includes(id)) && !ids.includes("fold:p1a|p1b"), JSON.stringify(ids));
  const back = tab.locator(".cv-link-unfold");
  check("…with a way to fold them again", (await back.count()) === 1);
  await back.click();
  await settle(tab);
  check("…which folds them", (await drawn()).includes("fold:p1a|p1b"), JSON.stringify(await drawn()));
}

// ------------------------------------------------------------- a diagnosis through one
{
  await st(() => {
    const hop = (device, inPort, outPort) => ({ device, inPort, outPort, checks: [] });
    window.__cvStore.getState().showDiagnosis({
      id: "dx", scope: { kind: "path", src: "EDGE-p1", dst: "CORE-p1" }, depth: "quick", symptom: null, startedMs: 0, finishedMs: 0, cancelled: false,
      summary: [], devices: [], causes: [], findings: [], passed: [], notChecked: [], plan: [], diff: null, playbooks: [],
      path: { src: "EDGE-p1", dst: "CORE-p1", hops: [hop("EDGE-p1", "", "Gi0/2"), hop("CORE-p1", "Gi0/2", "")], firstBreak: null, probe: [], note: "" },
    });
  });
  await settle(tab);
  const ids = await drawn();
  check("a diagnosis through one of the links opens the fold", ids.includes("p1-e2") && !ids.includes("fold:p1a|p1b"), JSON.stringify(ids));
  await st(() => window.__cvStore.getState().clearDiagnosis());
  await settle(tab);
  check("…and cleared, they fold again", (await drawn()).includes("fold:p1a|p1b"), JSON.stringify(await drawn()));
}

// ------------------------------------------------------------- the switch off
// The page's one switch for it is on the canvas's right-click menu.
{
  const choose = async (label) => {
    const bare = await tab.evaluate(() => {
      const r = document.querySelector(".react-flow__pane").getBoundingClientRect();
      for (let y = r.top + 40; y < r.bottom - 40; y += 30)
        for (let x = r.left + 40; x < r.right - 40; x += 30)
          if (document.elementFromPoint(x, y)?.classList.contains("react-flow__pane")) return { x, y };
      return null;
    });
    await tab.mouse.click(bare.x, bare.y, { button: "right" });
    await settle(tab);
    const item = tab.locator(".cv-menu button", { hasText: label });
    const found = (await item.count()) === 1;
    if (found) await item.click();
    else await tab.keyboard.press("Escape");
    await settle(tab);
    return found;
  };
  const said = () => st(() => window.__cvStore.getState().statusMessage ?? "");
  check("the canvas menu of a folded page offers to draw every parallel link", await choose("Draw every parallel link"));
  const ids = await drawn();
  check("with the page's switch off, all three are drawn", ids.length === 4 && (await chip().count()) === 0, JSON.stringify(ids));
  check("…and the page's setting and the status line say so",
    (await st(() => window.__cvStore.getState().doc.pages[0].canvas.foldParallel)) === false && /Every parallel link on this page is drawn/.test(await said()), await said());
  check("the menu then offers to fold them", await choose("Fold parallel links"));
  check("folded again from the menu, they are one line", (await drawn()).includes("fold:p1a|p1b") && (await chip().count()) === 1, JSON.stringify(await drawn()));
  check("…and the status line says what stays drawn and what an export carries",
    /one line labelled with how many there are/.test(await said()) && /port-channel/.test(await said()) && /Visio and draw\.io files carry every link/.test(await said()), await said());
}

// ------------------------------------------------------------- a page saved before
{
  await st(() => window.__cvStore.getState().setActivePage("p2"));
  await settle(tab);
  const ids = await drawn();
  check("a page saved without the switch draws every link, as it did", ids.length === 4 && (await chip().count()) === 0, JSON.stringify(ids));
  const flag = await st(() => window.__cvStore.getState().doc.pages[1].canvas.foldParallel);
  check("…and opening it wrote nothing into it", flag === undefined, String(flag));
  const made = await st(() => { const s = window.__cvStore.getState(); s.addPage("New"); const pg = s.doc.pages ?? window.__cvStore.getState().doc.pages; return window.__cvStore.getState().doc.pages.at(-1).canvas.foldParallel; });
  check("a new page folds parallel links", made === true, String(made));
}

// ------------------------------------------------------------- exports
{
  const out = await st(async () => {
    const { renderDiagramSvg } = await import("/src/lib/diagram.ts");
    const { visioExport } = await import("/src/lib/visioExport.ts");
    const s = window.__cvStore.getState();
    const pg = s.doc.pages[0];
    const svg = (fold) => renderDiagramSvg({ meta: { name: "x" }, nodes: pg.nodes, edges: pg.edges, nodeStatus: () => "healthy", linkStatus: () => "healthy", includeTitleBlock: false, nodeStyle: "glyph", foldParallel: fold, now: new Date(0) });
    const drawing = visioExport("x", [pg]);
    const connectors = JSON.stringify(drawing).match(/"from"\s*:/g)?.length ?? null;
    return { on: svg(true).includes("3 links"), off: svg(false).includes("3 links"), connectors, keys: Object.keys(drawing.pages?.[0] ?? {}) };
  });
  check("the picture export follows the page's switch", out.on === true && out.off === false, JSON.stringify(out));
  check("the Visio drawing carries every link, folded or not", out.connectors === 4, JSON.stringify(out));
}
await browser.close();
console.log(failures ? `\n${failures} failed` : "\nall checks passed");
process.exit(failures ? 1 : 0);
