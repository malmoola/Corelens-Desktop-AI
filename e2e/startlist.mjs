// The project list on the start screen, with folders and workspaces: a
// search from All projects that looks in every folder and says where each
// project is, names of any length kept inside their cards and headings,
// counts that follow the workspace chosen, a folder's error that goes with
// its form, a copy's line on its card, room for a card's text, the questions
// asked about a long name, a workspace whose projects are in folders, a
// notice that goes with the next action, the New project dialog from the
// keyboard, and how a project's checks last stood on its card. The
// backend is a stub that keeps folders and workspaces the way the Rust
// does. Invented names only.
//
//     npm run dev
//     node e2e/startlist.mjs
import { chromium, settle } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;
const LONG = "W".repeat(140);
const LONG_WS = "Q".repeat(80);

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const stub = ({ now, long, longWs }) => {
  const meta = (id, name, extra = {}) => ({ id, name, customer: "", site: "", ticket: "", engineer: "", description: "", created_at: now, updated_at: now, archived: false, ...extra });
  const db = {
    projects: [
      meta("p1", "Harbour Office", { customer: "Example Shipping Co", site: "Dock 4", ticket: "CHG-0001" }),
      meta("p2", "Harbour Office", { customer: "Example Shipping Co" }),
      meta("p3", "Cedar clinic"),
      meta("p4", long),
    ],
    workspaces: [
      { id: "w1", name: "Northwind Lab", createdMs: now, unassigned: false },
      { id: "w2", name: "Bluefin Retail", createdMs: now, unassigned: false },
      { id: "w3", name: longWs, createdMs: now, unassigned: false },
    ],
    placement: { p1: "w1", p2: "unassigned", p3: "unassigned", p4: "unassigned" },
    folders: [{ id: "f1", name: "Quay B", parentId: null }],
    folderPlacement: { p1: "f1", p2: "f1" },
    docs: {},
  };
  window.__db = db;
  window.__calls = [];
  window.__settings = {};
  let next = 1;
  const listeners = {}, callbacks = {};
  window.__cvEmit = (event, payload) => { for (const id of listeners[event] ?? []) callbacks[id]?.({ event, id, payload }); };
  const refuse = (m) => Promise.reject(new Error(m));
  const doc = { activePageId: "pg1", probes: [], pages: [{ id: "pg1", name: "Page 1", canvas: {}, nodes: [], edges: [] }] };
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback(cb) { const id = next++; callbacks[id] = cb; return id; },
    invoke(cmd, args = {}) {
      window.__calls.push({ cmd, args });
      if (cmd === "plugin:event|listen") { (listeners[args.event] ??= []).push(args.handler); return Promise.resolve(next++); }
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1", ...window.__settings });
      if (cmd === "delete_project") { db.projects = db.projects.filter((p) => p.id !== args.id); return Promise.resolve(null); }
      if (cmd === "set_project_archived") { db.projects = db.projects.map((p) => (p.id === args.id ? { ...p, archived: args.archived } : p)); return Promise.resolve(null); }
      if (cmd === "delete_workspace") {
        const held = db.projects.filter((p) => db.placement[p.id] === args.id).length;
        db.projects = db.projects.filter((p) => db.placement[p.id] !== args.id);
        db.workspaces = db.workspaces.filter((w) => w.id !== args.id);
        return Promise.resolve(held);
      }
      if (cmd === "create_workspace") { const w = { id: `w${next++}`, name: args.name, createdMs: now, unassigned: false }; db.workspaces.push(w); return Promise.resolve(w); }
      if (cmd === "kept_project_status") return Promise.resolve(db.kept?.[args.projectId] ?? null);
      if (cmd === "list_shared_projects") return Promise.resolve([]);
      if (cmd === "start_validation") return Promise.resolve({ session_id: "s1", project_id: args.projectId, state: "running", probe_count: args.probes.length });
      if (cmd === "vault_status") return Promise.resolve({ exists: false, unlocked: false, credentials: 0, minimumPassphrase: 12 });
      if (cmd === "list_projects") return Promise.resolve(db.projects);
      if (cmd === "load_project") {
        const m = db.projects.find((p) => p.id === args.id);
        return Promise.resolve(m ? { meta: m, document_version: 1, document: db.docs[args.id] ?? doc } : null);
      }
      if (cmd === "save_project") {
        const m = args.package.meta;
        if (!db.projects.some((p) => p.id === m.id)) db.placement[m.id] = args.workspaceId || "unassigned";
        db.projects = [meta(m.id, m.name), ...db.projects.filter((p) => p.id !== m.id)];
        db.docs[m.id] = args.package.document;
        return Promise.resolve(null);
      }
      if (cmd === "list_project_folders") return Promise.resolve({ folders: db.folders, placement: db.folderPlacement });
      if (cmd === "create_project_folder") {
        const name = String(args.name).trim();
        if (db.folders.some((f) => (f.parentId ?? null) === (args.parentId ?? null) && f.name.toLowerCase() === name.toLowerCase())) return refuse(`There is already a folder called “${name}” here.`);
        const f = { id: `f${next++}`, name, parentId: args.parentId ?? null };
        db.folders.push(f);
        return Promise.resolve(f);
      }
      if (cmd === "move_project_to_folder") {
        if (args.folderId) db.folderPlacement[args.id] = args.folderId; else delete db.folderPlacement[args.id];
        return Promise.resolve();
      }
      if (cmd === "list_workspaces") return Promise.resolve({ workspaces: [{ id: "unassigned", name: "Unassigned", createdMs: 0, unassigned: true }, ...db.workspaces], placement: db.placement });
      if (cmd === "get_workspace_settings") return Promise.resolve({});
      return Promise.resolve([]);
    },
  };
};

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1600, height: 1000 } });
page.setDefaultNavigationTimeout(120000);
page.setDefaultTimeout(5000);
page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
await page.addInitScript(stub, { now: NOW, long: LONG, longWs: LONG_WS });
await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);

const region = page.locator('[data-region="projects"]');
const search = page.locator(".cv-proj-search");
const card = (id) => region.locator(`li[data-project="${id}"]`);
const rail = page.locator('[data-region="project-folders"]');

/** One part of the list's checks; a part that cannot go on is a failure
 *  and the next part still runs. */
const section = async (name, run) => {
  try { await run(); } catch (e) { check(`${name}: could go on`, false, String(e).split("\n")[0]); await page.keyboard.press("Escape").catch(() => {}); }
};

// ------------------------------------------------- search from All projects
await section('search from All projects', async () => {
await search.fill("Harbour");
await settle(page);
check("a search from All projects finds the projects inside a folder",
  (await card("p1").count()) === 1 && (await card("p2").count()) === 1, (await region.innerText()).slice(0, 300));
check("and does not say nothing matches", !/No project matches that/.test(await region.innerText()));
check("each says which folder it is in", /in Quay B/.test(await card("p1").innerText()) && /in Quay B/.test(await card("p2").innerText()), await card("p1").innerText());
// Found below the folder that is open, a card's Move to… is about the
// folder the project is in, not the one open.
{
  const move = card("p1").locator('select.cv-pfolder-move:not([data-field="workspace-move"])');
  const offered = await move.evaluate((el) => [...el.options].map((o) => o.textContent));
  check("a project found in a folder can be moved back to the top, and is not offered the folder it is in",
    offered.includes("All projects") && !offered.includes("Quay B"), JSON.stringify(offered));
  if (offered.includes("All projects")) {
    await move.selectOption({ label: "All projects" });
    await settle(page);
    const moved = (await page.evaluate(() => window.__calls.filter((c) => c.cmd === "move_project_to_folder"))).at(-1)?.args;
    check("and choosing the top moves it there", moved?.id === "p1" && (moved.folderId ?? null) === null, JSON.stringify(moved));
    await page.evaluate(() => { window.__db.folderPlacement.p1 = "f1"; return window.__cvStore.getState().refreshProjects(); });
    await settle(page);
  }
}
await search.fill("Northwind");
await settle(page);
const nw = region.locator('li.cv-ws-group[data-workspace="w1"]');
check("a workspace's name finds its projects in folders, and its heading counts them",
  (await card("p1").count()) === 1 && /1 project/.test(await nw.innerText()), await nw.innerText().catch(() => "no heading"));
await search.fill("Cedar");
await settle(page);
check("a project at the top says no folder", (await card("p3").count()) === 1 && !/\bin\b Quay B/.test(await card("p3").innerText()));
await search.fill("");
await settle(page);
});

// --------------------------------- a workspace's name searched in a folder
// A search looks in the folder that is open. A workspace whose projects are
// filed elsewhere is not shown there as an empty one.
await section("a workspace's name searched in a folder", async () => {
await page.evaluate(() => { window.__db.folders.push({ id: "f9", name: "Tidewater", parentId: null }); return window.__cvStore.getState().refreshProjects(); });
await settle(page);
await rail.locator("button", { hasText: "Tidewater" }).click();
await settle(page);
await search.fill("Northwind");
await settle(page);
const said = await region.innerText();
check("a workspace's name searched in a folder that holds none of its projects shows no empty workspace",
  (await region.locator('li.cv-ws-group[data-workspace="w1"]').count()) === 0 && !/0 projects/.test(said), said.slice(0, 300));
check("the folder, which holds nothing, says so", /This folder is empty/.test(said), said.slice(0, 300));
await search.fill("");
// A folder that holds projects, none of them of the workspace searched for.
await rail.locator("button", { hasText: "Quay B" }).click();
await settle(page);
await search.fill("Bluefin");
await settle(page);
const inQuay = await region.innerText();
check("in a folder with projects of other workspaces, the name of one that has none there shows no empty workspace",
  (await region.locator("li.cv-ws-group").count()) === 0 && !/0 projects/.test(inQuay), inQuay.slice(0, 300));
check("and says that no project matches", /No project matches that/.test(inQuay), inQuay.slice(0, 300));
await search.fill("");
// Its own workspace chosen in the rail, whose heading is there whatever is found.
await rail.locator("button", { hasText: "Tidewater" }).click();
await rail.locator('[data-workspace="w1"]').click();
await settle(page);
await search.fill("northwind");
await settle(page);
const chosen = await region.innerText();
check("the chosen workspace's own name, searched in a folder that holds none of its projects, says that no project matches", /No project matches that/.test(chosen), chosen.slice(0, 300));
await rail.locator('[data-workspace="w1"]').click();
// Something is archived, of another workspace.
const archive = (archived) => page.evaluate((on) => { window.__db.projects = window.__db.projects.map((p) => (p.id === "p3" ? { ...p, archived: on } : p)); return window.__cvStore.getState().refreshProjects(); }, archived);
await archive(true);
await rail.locator("button", { hasText: "Archived" }).click();
await settle(page);
await search.fill("northwind");
await settle(page);
const shelved = await region.innerText();
check("and searched among the archived, where it has none, it says the same and shows no empty workspace", /No project matches that/.test(shelved) && (await region.locator("li.cv-ws-group").count()) === 0, shelved.slice(0, 300));
await search.fill("");
await archive(false);
await rail.locator("button", { hasText: "All projects" }).first().click();
await settle(page);
await page.evaluate(() => { window.__db.folders = window.__db.folders.filter((f) => f.id !== "f9"); return window.__cvStore.getState().refreshProjects(); });
await settle(page);
});

// ----------------------------------------------------------- long names
await section('long names', async () => {
const overflow = () => page.evaluate(() => ({ page: document.documentElement.scrollWidth, window: window.innerWidth, inner: document.querySelector(".cv-welcome")?.scrollWidth ?? 0 }));
for (const [w, h] of [[1600, 1000], [1280, 800]]) {
  await page.setViewportSize({ width: w, height: h });
  await settle(page);
  const o = await overflow();
  check(`a name of 140 letters keeps the page inside the window (${w}x${h})`, o.page <= o.window && o.inner <= o.window, JSON.stringify(o));
  const fits = await card("p4").evaluate((li) => {
    const box = li.getBoundingClientRect();
    const inside = [...li.querySelectorAll(".cv-project-title, button, select")].every((e) => {
      const r = e.getBoundingClientRect();
      return r.left >= box.left - 1 && r.right <= box.right + 1;
    });
    return { inside, right: Math.round(box.right), vw: window.innerWidth };
  });
  check(`its name and its buttons stay inside its card (${w}x${h})`, fits.inside && fits.right <= fits.vw, JSON.stringify(fits));
  const head = await page.locator(`li.cv-ws-group[data-workspace="w3"], li.cv-ws-group`).first().evaluate(() => {
    const ws = [...document.querySelectorAll("li.cv-ws-group")].find((li) => li.textContent.includes("QQQQ"));
    if (!ws) return null;
    const box = ws.getBoundingClientRect();
    const inside = [...ws.querySelectorAll("h3, button")].every((e) => { const r = e.getBoundingClientRect(); return r.left >= box.left - 1 && r.right <= box.right + 1; });
    return { inside };
  });
  // An empty workspace is listed only when chosen; the rail always is.
  const railItem = await rail.locator('[data-workspace="w3"]').evaluate((b) => {
    const side = b.closest(".cv-proj-side").getBoundingClientRect();
    const r = b.firstElementChild.getBoundingClientRect();
    return { inside: r.right <= side.right + 1, right: Math.round(r.right), side: Math.round(side.right) };
  });
  check(`a workspace of 80 letters stays inside the rail (${w}x${h})`, railItem.inside, JSON.stringify(railItem));
  if (head) check(`and inside its heading (${w}x${h})`, head.inside, JSON.stringify(head));
}
await page.setViewportSize({ width: 1600, height: 1000 });
await rail.locator('[data-workspace="w3"]').click();
await settle(page);
const wsHead = await region.locator('li.cv-ws-group[data-workspace="w3"]').evaluate((li) => {
  const box = li.getBoundingClientRect();
  return { inside: [...li.querySelectorAll("h3, button")].every((e) => { const r = e.getBoundingClientRect(); return r.left >= box.left - 1 && r.right <= box.right + 1; }), vw: window.innerWidth, right: Math.round(box.right), page: document.documentElement.scrollWidth };
});
check("a workspace of 80 letters chosen keeps its heading, Rename and Delete inside the list", wsHead.inside && wsHead.page <= wsHead.vw, JSON.stringify(wsHead));
await rail.locator('[data-workspace="w3"]').click();
await settle(page);
});

// ------------------------------------------------ the name fields' limit
await section("the name fields' limit", async () => {
await page.locator("button", { hasText: /^Create project$/ }).first().click();
await settle(page);
const create = page.locator('[role="dialog"][aria-label="Create project"]');
const nameField = create.locator("input").first();
const limit = Number(await nameField.getAttribute("maxlength"));
check("the project name has a limit", limit > 0 && limit <= 200, String(limit));
check("and says it in words", new RegExp(`Up to ${limit} characters`).test(await create.innerText()), await create.innerText());
await page.keyboard.press("Escape");
await settle(page);
await region.locator("button", { hasText: "New folder" }).click();
check("a folder's name says its limit too", /Up to 80 characters/.test(await region.locator(".cv-pfolder-new").innerText()));
});

// ------------------------------------------------- a folder's error goes with its form
await section("a folder's error goes with its form", async () => {
await region.locator('input[aria-label="Folder name"]').fill("quay b");
await region.locator("button", { hasText: "Create folder" }).click();
await settle(page);
check("a folder of a name that exists is refused, and says why", /already a folder called/.test(await region.innerText()));
await region.locator(".cv-pfolder-new button", { hasText: /^Cancel$/ }).click();
await settle(page);
check("Cancel takes the error away with the form", !/already a folder called/.test(await region.innerText()));
await region.locator("button", { hasText: "New folder" }).click();
await region.locator('input[aria-label="Folder name"]').fill("quay b");
await region.locator("button", { hasText: "Create folder" }).click();
await settle(page);
await page.locator('li[data-folder="f1"] button', { hasText: /^Rename$/ }).click();
await settle(page);
check("and so does starting to rename a folder", !/already a folder called/.test(await region.innerText()));
await page.keyboard.press("Escape");
await settle(page);
});

// ------------------------------------------- counts follow the workspace chosen
await section('counts follow the workspace chosen', async () => {
await rail.locator('[data-workspace="w2"]').click();
await settle(page);
const folderCard = region.locator('li[data-folder="f1"]');
check("with a workspace chosen that has nothing in the folder, the folder says 0 projects",
  /0 projects/.test(await folderCard.innerText()), await folderCard.innerText());
check("and so does the rail", (await rail.locator("button", { hasText: "Quay B" }).locator(".cv-proj-side-count").innerText()) === "0");
await rail.locator('[data-workspace="w1"]').click();
await settle(page);
check("a workspace with one project there says 1", /1 project\b/.test(await folderCard.innerText()), await folderCard.innerText());
await rail.locator('[data-workspace="w1"]').click();
await settle(page);
});

// ------------------------------------------------------- a copy's line
await section("a copy's line", async () => {
await card("p3").locator("button", { hasText: /^Duplicate$/ }).click();
await settle(page);
const copy = region.locator("li[data-project]", { has: page.locator(".cv-project-title", { hasText: /^Cedar clinic \(copy\)$/ }) });
check("a copy's card has its devices and pages line before it is opened",
  (await copy.locator('[data-region="project-health"]').count()) === 1 && /0 devices · 1 page/.test(await copy.innerText()), await copy.innerText().catch(() => "no card"));
});

// ------------------------------------------------------- room for the text
await section('room for the text', async () => {
await page.setViewportSize({ width: 1600, height: 1000 });
await settle(page);
const room = await card("p3").evaluate((li) => Math.round(li.querySelector(".cv-project-open").getBoundingClientRect().width));
await search.fill("Harbour");
await settle(page);
const roomP1 = await card("p1").evaluate((li) => Math.round(li.querySelector(".cv-project-open").getBoundingClientRect().width));
check("a card's name and lines have room beside its two menus and three buttons", Math.min(room, roomP1) >= 280, JSON.stringify({ room, roomP1 }));
const metaLines = await card("p1").evaluate((li) => {
  const m = li.querySelector(".cv-project-meta");
  const cs = getComputedStyle(m);
  return Math.round(m.getBoundingClientRect().height / (parseFloat(cs.lineHeight) || parseFloat(cs.fontSize) * 1.3));
});
check("its customer, site and ticket fit on one line", metaLines <= 1, String(metaLines));
await search.fill("");
await region.locator("button", { hasText: "New folder" }).click();
const heights = await region.locator(".cv-pfolder-new").evaluate((row) => [...row.querySelectorAll("button")].map((b) => {
  const one = parseFloat(getComputedStyle(b).lineHeight) || 16;
  return { text: b.textContent.trim(), lines: Math.round((b.clientHeight - parseFloat(getComputedStyle(b).paddingTop) - parseFloat(getComputedStyle(b).paddingBottom)) / one) };
}));
check("Create folder and Cancel sit on one line in their buttons", heights.every((b) => b.lines <= 1), JSON.stringify(heights));
});

// ------------------------------------- a long name in the questions asked about it
// Each dialog that names a project, a workspace or a folder: the whole name
// is inside it, and it does not scroll sideways.
await section("a long name in the questions asked about it", async () => {
  const fits = async (what, dialog) => {
    const got = await dialog.evaluate((el) => {
      const box = el.getBoundingClientRect();
      const range = document.createRange();
      const out = [];
      const walk = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
      for (let n = walk.nextNode(); n; n = walk.nextNode()) {
        if (n.parentElement.closest("select")) continue;
        range.selectNodeContents(n);
        for (const r of range.getClientRects()) if (r.right > box.right + 1) out.push(n.textContent.slice(0, 20));
      }
      return { sideways: el.scrollWidth - el.clientWidth, out: [...new Set(out)] };
    });
    check(`${what}: the name is read to its end inside the dialog`, got.sideways <= 0 && got.out.length === 0, JSON.stringify(got));
  };
  const dialog = page.locator('[role="dialog"]').last();
  await card("p4").locator("button", { hasText: /^Delete$/ }).click();
  await settle(page);
  await fits("Delete a project", dialog);
  await page.keyboard.press("Escape");
  await page.evaluate((name) => { window.__db.folders.push({ id: "f8", name, parentId: null }); return window.__cvStore.getState().refreshProjects(); }, LONG_WS);
  await settle(page);
  await region.locator('li[data-folder="f8"] button', { hasText: "Delete folder" }).click();
  await settle(page);
  await fits("Delete a folder", dialog);
  await page.keyboard.press("Escape");
  await page.evaluate(() => { window.__db.folders = window.__db.folders.filter((f) => f.id !== "f8"); return window.__cvStore.getState().refreshProjects(); });
  await settle(page);
  await card("p4").locator('[data-field="workspace-move"]').selectOption("w3");
  await settle(page);
  await fits("Move to a workspace", dialog);
  await page.keyboard.press("Escape");
  await rail.locator('[data-workspace="w3"]').click();
  await settle(page);
  await region.locator('[data-action="workspace-delete"]').click();
  await settle(page);
  await fits("Delete a workspace", dialog);
  await page.keyboard.press("Escape");
  await rail.locator('[data-workspace="w3"]').click();
  await settle(page);
  await page.locator('[data-action="bulk-export"]').click();
  await settle(page);
  await fits("Export projects", page.locator('[data-region="bulk-export"]'));
  await page.locator('[data-action="bulk-export"]').click();
  await settle(page);
});

// ------------------------------------- a workspace whose projects are in a folder
await section("a workspace whose projects are in a folder", async () => {
  await rail.locator('[data-workspace="w1"]').click();
  await settle(page);
  const head = await region.locator('li.cv-ws-group[data-workspace="w1"]').innerText();
  const text = await region.innerText();
  check("its heading counts the project it has in a folder", !/\b0 projects/.test(head) && /1 in a folder/.test(head), head);
  check("and what is under it names the folder rather than saying there is none", !/No project in this workspace yet/.test(text) && /Quay B/.test(await region.locator(".cv-ws-empty").innerText().catch(() => "")), text.slice(0, 400));
  await rail.locator("button", { hasText: "Archived" }).click();
  await settle(page);
  const archived = await region.innerText();
  check("among the archived it says that none of its projects is archived", !/No project in this workspace yet/.test(archived) && /None of this workspace’s projects is archived/.test(archived), archived);
  await rail.locator("button", { hasText: "All projects" }).first().click();
  await rail.locator('[data-workspace="w2"]').click();
  await settle(page);
  check("a workspace with nothing in it still says so", /No project in this workspace yet/.test(await region.innerText()), await region.innerText());
  await rail.locator('[data-workspace="w2"]').click();
  await rail.locator('[data-workspace="w1"]').click();
  await search.fill("nothing of that name");
  await settle(page);
  const none = await region.innerText();
  check("a search that finds nothing in it says that once", /No project matches that/.test(none) && !/No project in this workspace yet/.test(none), none);
  await search.fill("");
  await rail.locator('[data-workspace="w1"]').click();
  await settle(page);
});

// ---------------------------------------------------------- a folder's name searched
await section("a folder's name searched", async () => {
  await search.fill("Quay");
  await settle(page);
  const found = await region.innerText();
  check("a folder found by its name is not followed by nothing matching", (await region.locator('li[data-folder="f1"]').count()) === 1 && !/No project matches that/.test(found), found);
  await search.fill("");
  await settle(page);
});

// ------------------------------------------------------------- an empty menu
await section("an empty menu", async () => {
  const moves = region.locator('li[data-folder="f1"] select');
  check("the only folder there is has no Move to… with nothing in it", (await moves.count()) === 0, String(await moves.count()));
  await page.evaluate(() => { window.__db.folders.push({ id: "f7", name: "Tidewater", parentId: null }); return window.__cvStore.getState().refreshProjects(); });
  await settle(page);
  check("with another folder to go to, it has", (await moves.count()) === 1);
  await page.evaluate(() => { window.__db.folders = window.__db.folders.filter((f) => f.id !== "f7"); return window.__cvStore.getState().refreshProjects(); });
  await settle(page);
});

// ------------------------------------------------- the New project dialog
await section("the New project dialog", async () => {
  const create = page.locator('[role="dialog"][aria-label="Create project"]');
  const open = async () => { await page.locator("button", { hasText: /^Create project$/ }).first().click(); await settle(page); };
  const outside = () => page.mouse.click(8, 500);
  await open();
  await outside();
  await settle(page);
  check("a click outside an untouched New project dialog closes it", (await create.count()) === 0);
  await open();
  await create.locator("input").first().fill("Lantern Works");
  await create.locator("textarea").fill("Third floor");
  await outside();
  await settle(page);
  check("a click outside one that has been typed in leaves it and what was typed", (await create.count()) === 1 && (await create.locator("input").first().inputValue().catch(() => "")) === "Lantern Works");
  if ((await create.count()) === 0) { await open(); await create.locator("input").first().fill("Lantern Works"); await create.locator("textarea").fill("Third floor"); }
  await create.locator("textarea").press("Enter");
  await settle(page);
  check("Enter in the description is a new line", (await create.count()) === 1);
  await create.locator("input").first().press("Enter");
  await settle(page);
  const made = await page.evaluate(() => window.__cvStore.getState().meta?.name ?? null);
  check("Enter in the name creates the project", made === "Lantern Works", String(made));
  if (made === null) { await page.keyboard.press("Escape"); await page.evaluate(() => window.__cvStore.getState().createProject({ name: "Lantern Works" })); }
  await settle(page);
  const id = await page.evaluate(() => window.__cvStore.getState().meta.id);
  await page.evaluate(() => window.__cvStore.getState().closeProject());
  await settle(page);
  check("and its card has its devices and pages line from the start", /0 devices · 1 page/.test(await card(id).innerText()), await card(id).innerText());
});

// ------------------------------------------------- how the checks last stood
await section("how the checks last stood", async () => {
  const device = (id, label, x) => ({ id, type: "device", position: { x, y: 0 }, width: 76, height: 76,
    data: { label, deviceType: "access-switch", tags: [], locked: false, maintenance: false, showDetails: true, addresses: [{ id: `${id}-a`, label: "Management", address: "192.0.2.10", isPrimary: true }] } });
  await page.evaluate((nodes) => {
    const probes = nodes.map((n) => ({ id: `pr-${n.id}`, projectId: "p3", objectKind: "node", objectId: n.id, name: "Management", kind: "icmp", target: "192.0.2.10", enabled: true, intervalSeconds: 5, timeoutMs: 1000, failureThreshold: 3 }));
    window.__db.docs.p3 = { activePageId: "pg1", probes, pages: [{ id: "pg1", name: "Page 1", canvas: {}, nodes, edges: [] }] };
  }, [device("d1", "SW-1", 0), device("d2", "SW-2", 200), device("d3", "SW-3", 400)]);
  const health = () => card("p3").locator('[data-region="project-health"]').innerText().catch(() => "(no line)");
  await card("p3").locator(".cv-project-open").click();
  await settle(page);
  await page.evaluate(() => window.__cvStore.getState().closeProject());
  await settle(page);
  check("a project opened and closed has its devices line, and says no check has a result", /3 devices · 1 page/.test(await health()) && /No check result yet/.test(await health()) && !/\b0 down/.test(await health()), await health());
  const run = async (change) => {
    await card("p3").locator(".cv-project-open").click();
    await settle(page);
    await page.locator("button", { hasText: "Start checks" }).first().click();
    await settle(page);
    await page.evaluate(() => {
      const s = window.__cvStore.getState();
      s.doc.probes.forEach((p, i) => window.__cvEmit("corelens://engine", { kind: "sample", session_id: "s1", status: i === 0 ? "healthy" : "down",
        result: { probe_id: p.id, timestamp_ms: 1000 + i, outcome: i === 0 ? "success" : "timeout", rtt_ms: null, resolved: [], summary: "", error_message: null } }));
    });
    await settle(page);
    if (change) await page.evaluate(() => window.__cvStore.getState().updateMeta({ site: "Dock 9" }));
    await page.evaluate(() => window.__cvStore.getState().closeProject());
    await settle(page);
  };
  await run(false);
  const looked = await health();
  check("closed while the checks ran, its card says one is healthy and two are down, and when", /1 healthy/.test(looked) && /2 down/.test(looked) && /as of \d/.test(looked), looked);
  await run(true);
  const changed = await health();
  check("and so it does with a change not saved until the closing", /1 healthy/.test(changed) && /2 down/.test(changed), changed);
  await card("p3").locator(".cv-project-open").click();
  await settle(page);
  // Opened, the project says what its card does, as of then, and nothing of
  // it looks like the state now.
  {
    const card = looked.match(/as of (.*\d{2})/)?.[1]?.trim();
    const facts = page.locator('[data-region="diagram-summary"]');
    const said = await facts.innerText();
    check("opened, the project says when its checks last ran and how they stood, as its card does", !!card && said.includes(card) && /1 healthy · 0 warning · 2 down/.test(said) && !/\bnever\b/.test(said), said);
    check("and that nothing is being checked now, with no count or colour of a live state", /Not checking now/.test(said) && (await facts.locator(".cv-diagram-cell.is-hot").count()) === 0 && JSON.stringify(await facts.locator(".cv-diagram-cell b").allInnerTexts()) === '["0","0","0","3"]', said);
    const title = await facts.locator(".cv-project-details summary").evaluate((el) => {
      const lines = (q) => { const r = document.createRange(); r.selectNodeContents(el.querySelector(q)); return new Set([...r.getClientRects()].map((x) => Math.round(x.top))).size; };
      const hint = el.querySelector(".cv-fold-hint");
      return { title: lines(".cv-fold-title"), cut: hint.scrollWidth > hint.clientWidth + 1 };
    });
    check("Project details is on one line and its hint is read whole", title.title === 1 && !title.cut, JSON.stringify(title));
    if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/last-checks.png` });
    await page.evaluate(() => { const s = window.__cvStore.getState(); s.onNodesChange([{ type: "select", id: "d2", selected: true }]); });
    await settle(page);
    const one = await page.locator('[data-region="device-status"]').innerText();
    check("a device says how it was then, and that it is not being checked now", /Not being checked now\. Down when the checks last ran/.test(one) && !/Not checked yet/.test(one), one);
    await page.evaluate(() => window.__cvStore.getState().requestPanelTab("objects"));
    await settle(page);
    const row = await page.locator(".cv-nocheck-row").innerText().catch(() => "(no row)");
    check("and so does the list of what is monitored", /last ran, .*: 1 healthy · 0 warning · 2 down/.test(row) && !/have not run/.test(row), row);
  }
  await page.evaluate(() => { window.__cvStore.getState().updateMeta({ site: "Dock 10" }); return window.__cvStore.getState().closeProject(); });
  await settle(page);
  check("a change saved later with no checks running keeps what they last said", /2 down/.test(await health()), await health());
  await card("p3").locator(".cv-project-open").click();
  await settle(page);
  await page.evaluate(() => { window.__cvStore.getState().onNodesChange([{ type: "remove", id: "d3" }]); return window.__cvStore.getState().closeProject(); });
  await settle(page);
  check("with one of the devices they answered about deleted, it says how the others stood", /2 devices/.test(await health()) && /1 healthy/.test(await health()) && /1 down/.test(await health()) && /as of \d/.test(await health()), await health());
  // At any width the card can have.
  const lines = await card("p3").evaluate((el) => {
    const open = el.querySelector(".cv-project-open");
    const range = document.createRange();
    const parted = new Set();
    for (let w = 160; w <= 460; w += 10) {
      open.style.cssText = `flex: none; width: ${w}px`;
      const walk = document.createTreeWalker(el.querySelector(".cv-project-health"), NodeFilter.SHOW_TEXT);
      for (let n = walk.nextNode(); n; n = walk.nextNode()) for (const m of n.data.matchAll(/\d+ (?:devices?|pages?|healthy|warning|down)/g)) {
        range.setStart(n, m.index);
        range.setEnd(n, m.index + m[0].length);
        if (range.getClientRects().length > 1) parted.add(m[0]);
      }
    }
    open.style.cssText = "";
    return [...parted];
  });
  check("no count is parted from its word at the end of a line", lines.length === 0, JSON.stringify(lines));
});

// --------------------------------------------- a project kept in the shared folder
await section("a project kept in the shared folder", async () => {
  await page.evaluate(() => { window.__db.kept = { p2: { folder: "/shared/harbour-office", exists: true, updated_at: 1, lock: null } }; });
  await search.fill("Harbour");
  await settle(page);
  const dialog = page.locator('[data-region="project-delete"]');
  await card("p2").locator("button", { hasText: /^Delete$/ }).click();
  await settle(page);
  check("deleting it says that the team's copy stays in the shared folder", /copy in the shared folder stays/.test(await dialog.innerText()) && /\/shared\/harbour-office/.test(await dialog.innerText()), await dialog.innerText());
  await page.keyboard.press("Escape");
  await page.evaluate(() => { window.__db.kept.p2 = { folder: "/shared/harbour-office", exists: false, updated_at: null, lock: null }; });
  await card("p2").locator("button", { hasText: /^Delete$/ }).click();
  await settle(page);
  {
    const said = await dialog.innerText();
    check("where no copy can be read there, it does not promise one, and says that this may be the only one", !/copy in the shared folder stays/.test(said) && /\/shared\/harbour-office/.test(said) && /may be the only one/.test(said), said);
  }
  await page.keyboard.press("Escape");
  await card("p1").locator("button", { hasText: /^Delete$/ }).click();
  await settle(page);
  check("and deleting one that is not kept there says nothing of it", !/shared folder/.test(await dialog.innerText()), await dialog.innerText());
  await page.keyboard.press("Escape");
  await search.fill("");
  await settle(page);
});

// ------------------------------------------- a notice goes with the next action
await section("a notice goes with the next action", async () => {
  await rail.locator('[data-workspace="w2"]').click();
  await settle(page);
  await region.locator('[data-action="workspace-delete"]').click();
  await settle(page);
  await page.locator('[data-action="workspace-delete-confirm"]').click();
  await settle(page);
  const notice = page.locator('[data-region="workspace-notice"]');
  check("deleting a workspace says so", /Deleted the workspace Bluefin Retail/.test(await notice.innerText().catch(() => "")));
  await card("p3").locator("button", { hasText: /^Archive$/ }).click();
  await settle(page);
  check("and archiving a project after it takes that away", (await notice.count()) === 0);
});

// ----------------------------------- the workspace chosen, kept as a folder is
await section("the workspace chosen is there again after a project was open", async () => {
  await rail.locator('[data-workspace="w1"]').click();
  await settle(page);
  const inList = async () => ({ chosen: await rail.locator('[data-workspace="w1"]').getAttribute("aria-current"), marked: await rail.locator('[data-workspace="w1"].is-current').count(), other: await card("p3").count() });
  const was = await inList();
  await rail.locator("button", { hasText: "Quay B" }).click();
  await settle(page);
  await card("p1").locator(".cv-project-open").click();
  await page.waitForFunction(() => window.__cvStore.getState().meta?.id === "p1");
  await settle(page);
  await page.evaluate(() => window.__cvStore.getState().closeProject());
  await settle(page);
  check("the list comes back to the workspace it was on, and to its folder", was.chosen === "true" && (await rail.locator('[data-workspace="w1"].is-current').count()) === 1 && (await rail.locator("button.is-current", { hasText: "Quay B" }).count()) === 1, JSON.stringify({ was, now: await inList() }));
  // One made in another workspace is in the list it is closed to.
  await page.evaluate(() => window.__cvStore.getState().createProject({ name: "Reef Kiosk" }, undefined, { workspaceId: "w3" }));
  await page.evaluate(() => window.__cvStore.getState().closeProject());
  await settle(page);
  check("a project made in another workspace is not missing from it", (await region.locator("li[data-project]", { hasText: "Reef Kiosk" }).count()) === 1, (await region.innerText()).slice(0, 300));
  await rail.locator("button", { hasText: "All projects" }).first().click();
  await settle(page);
});

// ------------------------------------------- a card dropped on the side list
await section("a project dropped on a folder in the side list", async () => {
  await page.evaluate(() => { delete window.__db.folderPlacement.p3; window.__db.projects.find((p) => p.id === "p3").archived = false; return window.__cvStore.getState().refreshProjects(); });
  await settle(page);
  const filed = () => page.evaluate(() => window.__db.folderPlacement.p3 ?? null);
  await card("p3").locator(".cv-project-title").dragTo(rail.locator("button", { hasText: "Quay B" }));
  await settle(page);
  check("goes into that folder, as on the folder's own card", (await filed()) === "f1", String(await filed()));
  await rail.locator("button", { hasText: "Quay B" }).click();
  await settle(page);
  await card("p3").locator(".cv-project-title").dragTo(rail.locator("button", { hasText: "All projects" }).first());
  await settle(page);
  check("and dropped on All projects back to the top", (await filed()) === null, String(await filed()));
  check("with nothing left marked as a place to drop", (await rail.locator(".is-drop").count()) === 0);
  await rail.locator("button", { hasText: "All projects" }).first().click();
  await settle(page);
});

// ------------------------------------------------------- a narrow window
await section("folders and workspaces in a narrow window", async () => {
  await page.setViewportSize({ width: 1024, height: 700 });
  await settle(page);
  const at = await page.evaluate(() => {
    const box = (e) => e.getBoundingClientRect();
    const row = (q) => [...document.querySelectorAll(q)].map((e) => Math.round(box(e).top + box(e).height / 2));
    const side = document.querySelector('[data-region="project-folders"]');
    return {
      folders: row('[data-region="project-folders"] > .cv-proj-side-heading, [data-region="project-folders"] > .cv-proj-side-item'),
      workspaces: row('[data-region="project-workspaces"] > *'),
      side: Math.round(box(side).height), rowH: Math.round(box(side.querySelector(".cv-proj-side-item")).height),
      list: Math.round(box(document.querySelector('[data-region="projects"]')).top + document.querySelector(".cv-welcome").scrollTop),
    };
  });
  const spread = (ys) => Math.max(...ys) - Math.min(...ys);
  check("both run along a line, the workspaces' under the folders'", spread(at.folders) <= 4 && spread(at.workspaces) <= at.rowH + 14 && at.workspaces[0] > at.folders[0], JSON.stringify(at));
  check("and take two or three rows, so the projects come soon", at.side <= at.rowH * 4, JSON.stringify(at));
  if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/startlist-1024.png` });
  await page.setViewportSize({ width: 1600, height: 1000 });
  await settle(page);
});

// -------------------------------- the last project deleted while a folder is open
await section("the last project deleted while a folder is open", async () => {
  await rail.locator("button", { hasText: "Quay B" }).click();
  await settle(page);
  await page.evaluate(async () => { for (const p of [...window.__db.projects]) await window.__cvStore.getState().deleteProject(p.id); });
  await settle(page);
  await page.getByLabel("Address or name to start from").fill("192.0.2.1");
  await page.evaluate(() => { window.__calls = []; });
  await page.locator('[data-region="start-map"] button[type="submit"]').click();
  await settle(page);
  const filed = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "move_project_to_folder").map((c) => c.args));
  check("a network mapped then is at the top, not in a folder nobody was shown", filed.length === 0, JSON.stringify(filed));
});

await browser.close();
if (failures) {
  console.log(`\n${failures} check(s) failed`);
  process.exit(1);
}
console.log("\nall checks passed");
