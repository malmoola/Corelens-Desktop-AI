// The diagram's keys act on the diagram only while it is what is in use:
// not from another screen with the diagram hidden behind it, not while a
// menu or a dialog is open over it, and not instead of copying text that
// was selected to be copied.
//
//     npm run dev            # in another terminal
//     node e2e/keysscope.mjs
import { chromium, settle as idle } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const canvas = { gridEnabled: false, snapEnabled: false, minimap: false, nodeStyle: "glyph" };
const dev = (id, label, x, y, address) => ({ id, type: "device", position: { x, y }, width: 76, height: 76,
  data: { label, deviceType: "access-switch", tags: [], addresses: [{ id: `${id}-a`, label: "Management", address, isPrimary: true }], locked: false, maintenance: false, showDetails: true } });
const project = {
  meta: { id: "keys", name: "Keys", customer: "", site: "", createdAt: NOW, updatedAt: NOW },
  document: { activePageId: "p1", probes: [], pages: [{ id: "p1", name: "Core", canvas,
    nodes: [dev("a", "SW-A", 0, 0, "192.0.2.1"), dev("b", "SW-B", 300, 0, "192.0.2.2"), dev("c", "SW-C", 150, 260, "192.0.2.3")],
    edges: [{ id: "e1", source: "a", target: "b", sourceHandle: "r", targetHandle: "l", type: "live",
      data: { sourcePortLabel: "", targetPortLabel: "", label: "", direction: "none", enabled: true, maintenance: false, pathType: "straight", healthRule: { type: "manual" } } }] }] },
};

const browser = await chromium.launch();
const page = await (await browser.newContext({ viewport: { width: 1500, height: 950 } })).newPage();
await page.addInitScript(({ p }) => {
  let next = 1;
  window.__saves = 0;
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback() { return next++; },
    invoke(cmd) {
      if (cmd === "plugin:event|listen") return Promise.resolve(next++);
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "load_project") return Promise.resolve({ meta, document_version: 1, document: p.document });
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1", welcomeSeen: "1" });
      if (cmd === "vault_status") return Promise.resolve({ exists: true, unlocked: true, credentials: 0, minimumPassphrase: 12 });
      if (cmd === "save_project") { window.__saves += 1; return Promise.resolve(null); }
      if (cmd === "describe_subnet") return Promise.resolve(null);
      return Promise.resolve([]);
    },
  };
}, { p: project });
page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
await page.goto(URL, { waitUntil: "networkidle" });
await idle(page);
await page.locator(".cv-project-open").first().click();
await idle(page);

const st = (fn, arg) => page.evaluate(fn, arg);
const settle = () => idle(page);
const devices = () => st(() => window.__cvStore.getState().doc.pages[0].nodes.map((n) => n.id).sort().join(","));
const where = (id) => st((id) => { const n = window.__cvStore.getState().doc.pages[0].nodes.find((x) => x.id === id); return n ? `${Math.round(n.position.x)},${Math.round(n.position.y)}` : "gone"; }, id);
const selected = () => st(() => window.__cvStore.getState().doc.pages[0].nodes.filter((n) => n.selected).map((n) => n.id).sort().join(","));
const named = (label) => page.locator(".react-flow__node", { hasText: label }).first();
const rail = (label) => page.locator(".cv-nav-item", { hasText: new RegExp(`^${label}$`) });
// The keyboard on nothing in particular: where it is after a click on a
// part of the screen that is not a control.
const offEverything = () => st(() => { if (document.activeElement instanceof HTMLElement) document.activeElement.blur(); });

await named("SW-A").click();
await settle();
check("(the fixture: three devices, one of them selected)", (await devices()) === "a,b,c" && (await selected()) === "a", `${await devices()} / ${await selected()}`);

// ------------------------------------- another screen, the diagram behind it
for (const screen of ["Addresses", "Racks", "Inventory"]) {
  await rail(screen).click();
  await settle();
  const hidden = await st(() => { const el = document.querySelector(".cv-canvas"); return !el || el.getBoundingClientRect().width === 0; });
  await offEverything();
  await page.keyboard.press("Delete");
  await page.keyboard.press("Backspace");
  await settle();
  check(`on ${screen}, with the diagram behind it, Delete removes nothing from the diagram`, hidden && (await devices()) === "a,b,c", `hidden=${hidden} ${await devices()}`);
  const before = await where("a");
  await page.keyboard.press("ArrowRight");
  await page.keyboard.press("Shift+ArrowDown");
  await settle();
  check(`and the arrow keys move nothing on it`, (await where("a")) === before, `${before} -> ${await where("a")}`);
  await page.keyboard.press("Control+a");
  await settle();
  check(`nor does Ctrl+A select what cannot be seen`, (await selected()) === "a", await selected());
}
// What is the project's stays the project's on any screen: save, and undo.
{
  const saves = await st(() => window.__saves);
  await st(() => window.__cvStore.setState({ dirty: true }));
  await page.keyboard.press("Control+s");
  await settle();
  check("Ctrl+S still saves the project from another screen", (await st(() => window.__saves)) === saves + 1, `${saves} -> ${await st(() => window.__saves)}`);
}
await rail("Diagram").click();
await settle();

// ------------------------------------------------------ a menu open over it
{
  await named("SW-A").click();
  await settle();
  const before = await where("a");
  await named("SW-A").click({ button: "right" });
  await settle();
  const open = (await page.locator(".cv-menu").count()) === 1;
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("ArrowRight");
  await settle();
  check("with a menu open, the arrow keys do not move the device under it", open && (await where("a")) === before, `open=${open} ${before} -> ${await where("a")}`);
  await page.keyboard.press("Delete");
  await settle();
  check("and Delete does not remove it", (await devices()) === "a,b,c", await devices());
  await page.keyboard.press("Escape");
  await settle();
}

// ---------------------------------------------------- a dialog open over it
{
  await named("SW-B").click();
  await settle();
  // The keyboard shortcuts' own dialog, opened and then the keyboard put
  // on its close button, as a click there would.
  await page.keyboard.press("?");
  await settle();
  const dialog = page.locator('[role="dialog"]').first();
  const shown = (await dialog.count()) === 1;
  await dialog.locator("button").first().focus().catch(() => {});
  await page.keyboard.press("Delete");
  await settle();
  check("with a dialog open, Delete does not remove the selection behind it", shown && (await devices()) === "a,b,c", `shown=${shown} ${await devices()}`);
  await page.keyboard.press("Escape");
  await settle();
}

// --------------------------------------------- text selected to be copied
{
  await named("SW-C").click();
  await settle();
  await st(() => window.__cvStore.getState().setStatusMessage(""));
  // Some words of the inspector's, selected as a drag across them would.
  const picked = await st(() => {
    const el = document.querySelector(".cv-inspector .cv-help, .cv-inspector h2, .cv-inspector h3");
    if (!el) return "";
    // First, as the press that begins a drag across text does: letting go
    // of the keyboard afterwards takes the selection with it in WebKit.
    if (document.activeElement instanceof HTMLElement) document.activeElement.blur();
    const range = document.createRange();
    range.selectNodeContents(el);
    const sel = window.getSelection();
    sel.removeAllRanges();
    sel.addRange(range);
    return sel.toString();
  });
  // Whether the key was taken from the browser, which is what stops the
  // text reaching the clipboard. Armed first, read after the key.
  const arm = () => st(() => {
    window.__taken = undefined;
    const seen = (e) => {
      if (e.key.toLowerCase() !== "c") return;
      window.removeEventListener("keydown", seen, true);
      setTimeout(() => { window.__taken = e.defaultPrevented; }, 0);
    };
    window.addEventListener("keydown", seen, true);
  });
  await arm();
  await page.keyboard.press("Control+c");
  await settle();
  const taken = await st(() => window.__taken);
  const said = await st(() => window.__cvStore.getState().statusMessage ?? "");
  check("Ctrl+C with text selected copies the text, not the selected device", picked.length > 0 && taken === false && !/^Copied/.test(said), `picked=${JSON.stringify(picked.slice(0, 30))} prevented=${taken} said=${JSON.stringify(said)}`);
  await st(() => window.getSelection().removeAllRanges());
  // And with no text selected it copies the device, as it always did.
  await arm();
  await page.keyboard.press("Control+c");
  await settle();
  const tookDevice = await st(() => window.__taken);
  check("with no text selected it copies the device", tookDevice === true && /^Copied 1 object/.test(await st(() => window.__cvStore.getState().statusMessage ?? "")), `prevented=${tookDevice} ${await st(() => window.__cvStore.getState().statusMessage ?? "")}`);
}

// --------------------------------- Space: the hand on the diagram, or a press
// Space held grabs the diagram. It is also how a button is pressed from the
// keyboard, and the hand took every Space pressed anywhere in an open
// project: no button, tab or menu item could be pressed with it.
{
  // Counts the presses of whatever has the keyboard, without letting them act.
  const counting = () => st(() => {
    const a = document.activeElement;
    window.__pressed = 0;
    const count = (e) => { window.__pressed += 1; e.preventDefault(); e.stopImmediatePropagation(); };
    a.addEventListener("click", count, { capture: true });
    window.__stopCounting = () => a.removeEventListener("click", count, { capture: true });
    return `${a.tagName} ${(a.getAttribute("aria-label") || a.textContent || "").trim().slice(0, 30)}`;
  });
  const pressed = () => st(() => { window.__stopCounting?.(); return window.__pressed; });
  const grabbing = async () => (await page.locator(".cv-canvas.is-panning").count()) === 1;
  const onControl = () => st(() => Boolean(document.activeElement?.closest?.('button, a[href], summary, [role="tab"], [role="button"]')));
  /** Space held, what it did while down, then let go. */
  const space = async () => {
    await page.keyboard.down("Space");
    await settle();
    const grabbed = await grabbing();
    await page.keyboard.up("Space");
    await settle();
    return { grabbed, pressed: await pressed() };
  };

  // A control the keyboard was moved to with Tab.
  await rail("Diagram").click();
  await settle();
  await offEverything();
  for (let n = 0; n < 6 && !(await onControl()); n += 1) await page.keyboard.press("Tab");
  const tabbedTo = await counting();
  let did = await space();
  check("Space presses the button the keyboard was moved to with Tab", (await onControl()) && did.pressed === 1, `${tabbedTo}: ${JSON.stringify(did)}`);
  check("and does not grab the diagram meanwhile", did.grabbed === false, JSON.stringify(did));

  // A menu is opened by its summary, which is neither a button nor a link.
  await offEverything();
  for (let n = 0; n < 80 && !(await st(() => document.activeElement?.tagName === "SUMMARY")); n += 1) await page.keyboard.press("Tab");
  const menu = await st(() => { const a = document.activeElement; return a?.tagName === "SUMMARY" ? (a.textContent || a.getAttribute("aria-label") || "").trim().slice(0, 30) : null; });
  await page.keyboard.press("Space");
  await settle();
  check("Space opens the menu the keyboard was moved to", menu !== null && (await st(() => document.activeElement?.closest("details")?.open === true)), `menu=${JSON.stringify(menu)}`);
  await page.keyboard.press("Escape");
  await settle();
  await st(() => { const d = document.activeElement?.closest("details"); if (d) d.open = false; });
  await settle();

  // A button that only kept the focus after a click: Space is still the hand.
  await page.locator('.cv-topbar [data-region="save"]').click();
  await settle();
  const clicked = await counting();
  did = await space();
  check("over a button that was clicked with the mouse, Space still grabs the diagram", did.grabbed === true && did.pressed === 0, `${clicked}: ${JSON.stringify(did)}`);
  check("and lets go of it with the key", (await grabbing()) === false);
  // Nothing focused at all: the hand, as ever.
  await offEverything();
  await page.keyboard.down("Space");
  await settle();
  const bare = await grabbing();
  await page.keyboard.up("Space");
  await settle();
  check("with the keyboard on nothing, Space grabs the diagram", bare === true);

  // Another screen: there is no diagram to grab, and Space is a press there
  // however the button came by the focus.
  await rail("Addresses").click();
  await settle();
  const railButton = await counting();
  did = await space();
  check("on another screen Space presses the focused button", did.pressed === 1 && did.grabbed === false, `${railButton}: ${JSON.stringify(did)}`);
  await rail("Diagram").click();
  await settle();

  // A dialog over the diagram.
  await offEverything();
  await page.keyboard.press("?");
  await settle();
  const dialog = page.locator('[role="dialog"]').first();
  await dialog.locator("button").first().focus();
  const inDialog = await counting();
  did = await space();
  check("in a dialog Space presses the focused button", did.pressed === 1 && did.grabbed === false, `${inDialog}: ${JSON.stringify(did)}`);
  await page.keyboard.press("Escape");
  await settle();

  // Presenting: Space is the next page, as PageDown is.
  const at = () => st(() => { const s = window.__cvStore.getState(); return s.doc.pages.findIndex((p) => p.id === s.doc.activePageId); });
  await st(() => {
    const s = window.__cvStore.getState();
    const first = s.doc.activePageId;
    s.addPage("Second");
    window.__cvStore.getState().setActivePage(first);
    window.__cvStore.getState().setPresenting(true);
  });
  await settle();
  await offEverything();
  const from = await at();
  await page.keyboard.press("Space");
  await settle();
  check("while presenting, Space turns to the next page", from === 0 && (await at()) === 1, `${from} -> ${await at()}`);
  await page.keyboard.press("Escape");
  await settle();
  await st(() => {
    const s = window.__cvStore.getState();
    const [first, second] = s.doc.pages;
    s.setActivePage(first.id);
    window.__cvStore.getState().removePage(second.id);
  });
  await settle();
  check("(the fixture is as it was: one page, three devices)", (await st(() => window.__cvStore.getState().doc.pages.length)) === 1 && (await devices()) === "a,b,c" && (await st(() => window.__cvStore.getState().presenting)) === false);
}

// ----------------------------------------------- the diagram itself, as ever
{
  await named("SW-C").click();
  await settle();
  await offEverything();
  await page.keyboard.press("Delete");
  await settle();
  check("on the diagram, Delete removes the selected device", (await devices()) === "a,b", await devices());
  await page.keyboard.press("Control+z");
  await settle();
  check("and Ctrl+Z brings it back", (await devices()) === "a,b,c", await devices());
  await named("SW-C").click();
  await settle();
  const before = await where("c");
  await page.keyboard.press("ArrowRight");
  await settle();
  check("the arrow keys nudge it", (await where("c")) !== before, `${before} -> ${await where("c")}`);
  // Undo from another screen takes back what was done on the diagram.
  await offEverything();
  await page.keyboard.press("Delete");
  await settle();
  const without = await devices();
  await rail("Addresses").click();
  await settle();
  await offEverything();
  await page.keyboard.press("Control+z");
  await settle();
  check("Ctrl+Z still undoes from another screen", without === "a,b" && (await devices()) === "a,b,c", `${without} -> ${await devices()}`);
  await rail("Diagram").click();
  await settle();
}

await browser.close();
console.log(failures ? `\n${failures} check(s) failed` : "\nall checks passed");
process.exit(failures ? 1 : 0);
