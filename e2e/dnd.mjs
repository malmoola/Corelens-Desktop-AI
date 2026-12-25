// The palette, used the way a person uses it: a shape dragged on to a
// page that has devices arrives; the first shape dragged on to a page with
// nothing on it lands under the pointer and leaves the zoom where it was,
// and so does one placed from the canvas's own menu or written by a
// double-click, where the view is not taken to it; the first press after a
// drop is a press like any other; and the search box
// filters every group of the palette and says so when nothing matches.
//
// xdotool cannot drive HTML5 drag-and-drop, but Playwright can: it dispatches
// real input through CDP, so dragstart/dragover/drop fire exactly as they do
// for a user. This is the check that was missing when the drop handler shipped.
//
//   node e2e/dnd.mjs
import { chromium, scratchDir, settle } from "./harness.mjs";
import { packageFromArgv } from "./fixture.mjs";

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const pkg = packageFromArgv();
const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1600, height: 1000 } });
const errors = [];
page.on("pageerror", (e) => errors.push(e.message));
// Browser-mode storage is keyed by meta.id; openProject looks it up by that,
// so the key and the id have to agree or the row renders and opens nothing.
await page.addInitScript((p) => {
  localStorage.setItem("corelens.projects.v1", JSON.stringify({ [p.meta.id]: p }));
}, pkg);
// A press the engine does not tell in full, where a check asks for one: kept
// from everything on the page, this listener being the window's first.
await page.addInitScript(() => {
  window.addEventListener("pointerdown", (e) => {
    if (!window.__loseNextPress || !e.isTrusted) return;
    window.__loseNextPress = false;
    window.__lost += 1;
    e.stopImmediatePropagation();
  }, true);
});
await page.goto(process.env.CV_URL ?? "http://localhost:5173/", { waitUntil: "networkidle" });
await settle(page);
await page.locator(".cv-project-open").first().click();
await page.waitForSelector(".react-flow__node");
await settle(page);

const st = (fn, arg) => page.evaluate(fn, arg);
const pane = () => page.locator(".react-flow__pane").boundingBox();
const view = () => st(() => {
  const m = new DOMMatrixReadOnly(getComputedStyle(document.querySelector(".react-flow__viewport")).transform);
  return { x: Math.round(m.e), y: Math.round(m.f), zoom: Math.round(m.a * 1000) / 1000 };
});
const zoomSaid = async () => (await page.locator('[data-region="zoom-level"]').innerText()).replace(/\s+/g, " ").trim();
/** Drags a palette item to a point of the canvas, and gives the point. */
const drag = async (label, x, y) => {
  const box = await pane();
  const to = { x: box.x + x, y: box.y + y };
  await page.locator(".cv-palette-item", { hasText: label }).first().hover();
  await page.mouse.down();
  await page.mouse.move(to.x - 20, to.y - 20, { steps: 20 });
  await page.mouse.move(to.x, to.y, { steps: 10 });
  await page.mouse.up();
  await settle(page);
  return to;
};
/** Where the object labelled so is drawn in the window. */
const drawnAt = (label) => page.locator(".react-flow__node", { hasText: label }).last().boundingBox();
/** Whether a drawn box has its corner at the point, as a dropped shape does. */
const cornerAt = (box, at) => Boolean(box) && Math.abs(box.x - at.x) <= 2 && Math.abs(box.y - at.y) <= 2;
/** A project with one page and nothing on it, open. */
const emptyProject = async () => {
  await st(() => window.__cvStore.getState().closeProject());
  await settle(page);
  await st(() => window.__cvStore.getState().createProject({ name: "Nothing drawn yet" }));
  await page.waitForSelector(".react-flow__pane");
  await settle(page);
};

// --- on to a page that has devices -----------------------------------------
const before = await page.locator(".react-flow__node").count();
await drag("Firewall", 720, 140);
const after = await page.locator(".react-flow__node").count();
check("a shape dragged from the palette on to the canvas makes a device", after === before + 1, JSON.stringify({ before, after, errors }));

// --- the first shape on a page with nothing on it --------------------------
await emptyProject();
{
  const was = await view();
  check("a page with nothing on it opens at 100 %", was.zoom === 1 && /^100 ?%$/.test(await zoomSaid()), `${JSON.stringify(was)} ${await zoomSaid()}`);
  const at = await drag("Firewall", 500, 200);
  const now = await view();
  check("the first shape dropped leaves the zoom where it was", now.zoom === 1 && /^100 ?%$/.test(await zoomSaid()), `${JSON.stringify(now)} ${await zoomSaid()}`);
  check("and the view where it was", now.x === was.x && now.y === was.y, `${JSON.stringify(was)} then ${JSON.stringify(now)}`);
  const box = await drawnAt("Firewall");
  check("and lands under the pointer", cornerAt(box, at), `${JSON.stringify(box)} for a drop at ${JSON.stringify(at)}`);
  check("at its own size", Boolean(box) && Math.round(box.width) === 76 && Math.round(box.height) === 76, JSON.stringify(box));
  const second = await drag("Router", 820, 420);
  check("the second lands under the pointer too", cornerAt(await drawnAt("Router"), second) && (await view()).zoom === 1, JSON.stringify(await drawnAt("Router")));
}

// The same from the canvas's own menu, and by writing on the page. A
// double-click writes and does nothing else: it used to double the zoom as
// well, and what was being written about went off the screen.
for (const [how, place, byCorner] of [
  ["a note added from the canvas's menu", async (at) => {
    await page.mouse.click(at.x, at.y, { button: "right" });
    await settle(page);
    await page.locator(".cv-menu button", { hasText: /^Add note$/ }).click();
  }, true],
  ["text written by a double-click", async (at) => { await page.mouse.dblclick(at.x, at.y); }, false],
]) {
  await emptyProject();
  const box = await pane();
  const at = { x: box.x + 520, y: box.y + 260 };
  /** The point of the page under the pointer, for a view. */
  const under = (v) => ({ x: Math.round((at.x - box.x - v.x) / v.zoom), y: Math.round((at.y - box.y - v.y) / v.zoom) });
  const was = await view();
  await place(at);
  await settle(page);
  // Out of the name it opens to be typed, where it does.
  await page.keyboard.press("Escape");
  await settle(page);
  const now = await view();
  const drawn = await page.locator(".react-flow__node").first().boundingBox();
  check(`${how}, the first thing on its page, leaves the spot it was put at under the pointer`, JSON.stringify(under(now)) === JSON.stringify(under(was)), `${JSON.stringify(was)} then ${JSON.stringify(now)}`);
  check("and the view as it was", now.zoom === 1 && now.x === was.x && now.y === was.y, `${JSON.stringify(was)} then ${JSON.stringify(now)}`);
  const holds = Boolean(drawn) && drawn.x <= at.x + 2 && at.x <= drawn.x + drawn.width && drawn.y <= at.y + 2 && at.y <= drawn.y + drawn.height;
  check("and is drawn there", byCorner ? cornerAt(drawn, at) : holds, `${JSON.stringify(drawn)} for ${JSON.stringify(at)}`);
}

// --- a double-click on what is drawn ----------------------------------------
// On a device's name it renames, on a link it writes on the line: neither
// moves the view either.
{
  await emptyProject();
  await drag("Firewall", 420, 160);
  await drag("Server", 420, 420);
  await st(() => {
    const s = window.__cvStore.getState();
    const [a, b] = s.doc.pages[0].nodes;
    s.addEdge({ id: "e1", source: a.id, target: b.id, type: "live", data: { sourcePortLabel: "", targetPortLabel: "", label: "", pathType: "straight", enabled: true, maintenance: false, healthRule: { type: "manual" } } });
  });
  await settle(page);
  for (const [what, spot] of [
    ["a device's name", async () => page.locator(".react-flow__node", { hasText: "Firewall" }).locator(".cv-glyph-label").boundingBox()],
    ["a link", async () => page.locator('.cv-edge-hit path[data-id="e1"]').first().boundingBox()],
  ]) {
    const was = await view();
    const b = await spot();
    // A third of the way along: the middle of a link has its handle.
    await page.mouse.dblclick(b.x + b.width / 2, b.y + (what === "a link" ? b.height / 3 : b.height / 2));
    await settle(page);
    const writing = await st(() => ["INPUT", "TEXTAREA"].includes(document.activeElement?.tagName ?? ""));
    check(`a double-click on ${what} opens it to be written`, writing, await st(() => document.activeElement?.outerHTML.slice(0, 120)));
    await page.keyboard.press("Escape");
    await settle(page);
    const now = await view();
    check("and leaves the view where it was", now.zoom === was.zoom && now.x === was.x && now.y === was.y, `${JSON.stringify(was)} then ${JSON.stringify(now)}`);
  }
}

// --- the first press after a shape is dropped --------------------------------
// WebKitGTK, which draws the window on Linux, tells the first press after an
// HTML drag as `mousedown` with no `pointerdown` before it. Here the page is
// told the same: the one `pointerdown` after a drop is kept from it, ahead
// of everything that listens.
{
  await emptyProject();
  await drag("Firewall", 420, 160);
  const links = () => st(() => window.__cvStore.getState().doc.pages[0].edges.length);
  for (const [what, act, done] of [
    ["a link dragged from a device's ring", async () => {
      const a = await drawnAt("Firewall"), b = await drawnAt("Server");
      await page.mouse.move(a.x + a.width / 2, a.y + a.height / 2, { steps: 3 });
      await settle(page);
      await page.mouse.move(a.x + a.width / 2, a.y, { steps: 2 });
      await settle(page);
      await page.mouse.down();
      await page.mouse.move(b.x + b.width / 2, b.y + b.height / 2, { steps: 12 });
      await page.mouse.up();
    }, async () => (await links()) === 1],
    ["a box dragged on empty canvas", async () => {
      const box = await pane();
      await page.mouse.move(box.x + 300, box.y + 60);
      await page.mouse.down();
      await page.mouse.move(box.x + 700, box.y + 640, { steps: 12 });
      await page.mouse.up();
    }, async () => (await st(() => window.__cvStore.getState().doc.pages[0].nodes.filter((n) => n.selected).length)) >= 2],
  ]) {
    await drag("Server", what.startsWith("a link") ? 420 : 640, 460);
    await st(() => { window.__lost = 0; window.__loseNextPress = true; });
    await act();
    await settle(page);
    check(`(the press was told as mousedown alone: ${what})`, (await st(() => window.__lost)) === 1, String(await st(() => window.__lost)));
    check(`${what} as the first press after a drop does what it does at any other time`, await done(), JSON.stringify(await st(() => ({ links: window.__cvStore.getState().doc.pages[0].edges.length, selected: window.__cvStore.getState().doc.pages[0].nodes.filter((n) => n.selected).length }))));
  }
}

// --- pasted on to a page with nothing on it --------------------------------
// What is copied is one project's and is dropped when the project is closed,
// so a paste on to a page with nothing on it is on a later page of the
// project the copy was taken in. It leaves the view where it was, as a
// paste does on any page.
{
  await emptyProject();
  await drag("Firewall", 420, 220);
  await drag("Router", 620, 220);
  const box = await pane();
  await page.mouse.click(box.x + 300, box.y + 520);
  await page.keyboard.press("Control+a");
  await page.keyboard.press("Control+c");
  await settle(page);
  check("two devices are copied", /Copied 2 objects/.test(await st(() => window.__cvStore.getState().statusMessage ?? "")), await st(() => window.__cvStore.getState().statusMessage));
  for (const [how, paste] of [
    ["Ctrl+V", async () => { await page.keyboard.press("Control+v"); }],
    ["Paste in place from the canvas's menu", async () => {
      await page.mouse.click(box.x + 300, box.y + 520, { button: "right" });
      await settle(page);
      await page.locator(".cv-menu button", { hasText: /^Paste in place/ }).click();
    }],
  ]) {
    await st(() => window.__cvStore.getState().addPage());
    await settle(page);
    await page.mouse.click(box.x + 300, box.y + 520);
    await settle(page);
    const was = await view();
    await paste();
    await settle(page);
    const now = await view();
    const pasted = await st(() => { const s = window.__cvStore.getState(); return s.doc.pages.find((p) => p.id === s.doc.activePageId).nodes.length; });
    check(`${how} on a page with nothing on it puts the copies there`, pasted === 2, String(pasted));
    check("and leaves the zoom and the view where they were", now.zoom === was.zoom && now.x === was.x && now.y === was.y, `${JSON.stringify(was)} then ${JSON.stringify(now)}`);
  }
  await emptyProject();
  check("what was copied in one project is not there to be pasted in the next", (await st(() => window.__cvStore.getState().canPaste())) === false);
}

// --- the search box ---------------------------------------------------------
{
  const search = page.locator(".cv-palette-search");
  const items = () => page.locator(".cv-palette .cv-palette-item").allInnerTexts().then((all) => all.map((s) => s.trim()));
  const groups = () => page.locator(".cv-palette .cv-palette-group > h3").allInnerTexts().then((all) => all.map((s) => s.trim().toLowerCase()));
  const none = page.locator('.cv-palette [data-region="palette-none"]');
  const all = await items();
  check("every group is listed before anything is typed", all.includes("Firewall") && all.includes("Note") && all.includes("Sticky note") && (await none.count()) === 0, JSON.stringify(all.slice(0, 6)));
  // A stencil pack installed: its row is a group of the palette like the others.
  await st(() => window.__cvStore.setState({ stencilPacks: [{ name: "Zeta kit" }] }));
  await settle(page);
  const packs = page.locator(".cv-palette summary", { hasText: "Built-in stencil packs" });
  check("an installed stencil pack has a row in the palette", (await packs.count()) === 1);

  await search.fill("zzzz");
  await settle(page);
  check("a search nothing matches lists nothing", (await items()).length === 0 && (await groups()).length === 0, JSON.stringify({ items: await items(), groups: await groups() }));
  check("and says so, with what was typed", (await none.count()) === 1 && /No shape matches “zzzz”/.test(await none.innerText()), await none.innerText({ timeout: 1000 }).catch(() => "(no line)"));
  check("with no row of stencil packs under that line, none of them being called so", (await packs.count()) === 0, `${await packs.count()} row(s)`);
  await search.fill("zeta");
  await settle(page);
  check("a search for a pack's name lists the packs' row, and does not say nothing matches", (await packs.count()) === 1 && (await none.count()) === 0 && (await items()).length === 0, JSON.stringify({ rows: await packs.count(), none: await none.count(), items: await items() }));
  await search.fill("zzzz");
  await settle(page);
  check("without unfolding the row for a folder of icons nobody has loaded", !(await page.locator('[data-region="icon-library"]').evaluate((d) => d.open)));

  await search.fill("sticky");
  await settle(page);
  check("the notes are searched like every other group", JSON.stringify(await items()) === JSON.stringify(["Sticky note"]) && (await none.count()) === 0, JSON.stringify(await items()));
  await search.fill("NOTE");
  await settle(page);
  check("whatever the case", JSON.stringify(await items()) === JSON.stringify(["Note", "Change note", "Sticky note"]), JSON.stringify(await items()));
  await search.fill("vlan");
  await settle(page);
  check("and so are the boundaries", (await items()).some((s) => /VLAN/i.test(s)) && !(await items()).includes("Note"), JSON.stringify(await items()));

  await search.fill("");
  await settle(page);
  check("emptied, everything is listed again and the line is gone", JSON.stringify(await items()) === JSON.stringify(all) && (await none.count()) === 0, `${(await items()).length} of ${all.length}`);
}

check("nothing failed in the page on the way", errors.length === 0, JSON.stringify(errors.slice(0, 2)));
const shot = process.argv[3] || `${scratchDir("dnd")}/dnd.png`;
await page.screenshot({ path: shot });
console.log(`screenshot: ${shot}`);
await browser.close();
console.log(failures === 0 ? "\nall checks passed" : `\n${failures} check(s) failed`);
process.exit(failures === 0 ? 0 : 1);
