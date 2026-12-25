// Two copies of one project, and neither written over the other in
// silence. A project kept in a company folder that was changed on this
// computer and in the folder since the two last matched is asked about,
// and the copy not chosen is kept as a project of its own. A save from a
// window whose project another window has saved since is refused, said on
// a banner, and answered there. Stubbed backend; invented names only.
//
//     npm run dev            # in another terminal
//     node e2e/copies.mjs
import { chromium, settle as idle } from "./harness.mjs";
import { walkKeyboard, stayedInside } from "./kept-keyboard.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;
const ROOT = "/home/example/Company/Network projects";

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const device = (id, label) => ({
  id, type: "device", position: { x: 0, y: 0 }, width: 76, height: 76,
  data: { label, deviceType: "access-switch", tags: [], addresses: [], locked: false, maintenance: false, showDetails: true },
});
const meta = (id, name, updatedAt) =>
  ({ id, name, customer: "Example Co", site: "Branch 12", ticket: "", engineer: "", description: "", createdAt: NOW, updatedAt, archived: false });
const doc = (label) => ({ nodes: [device("n1", label)], edges: [], probes: [], canvas: {} });

// Two kept projects, each changed here (NOW + 9000) and in the folder
// (NOW + 5000) since the copy this machine last saw of the folder (NOW).
const local = [
  { meta: meta("p-one", "Core upgrade", NOW + 9000), documentVersion: 1, document: doc("DRAWN-HERE-1") },
  { meta: meta("p-two", "Branch refresh", NOW + 9000), documentVersion: 1, document: doc("DRAWN-HERE-2") },
];
const shared = {
  [`${ROOT}/core-upgrade`]: { meta: meta("p-one", "Core upgrade", NOW + 5000), documentVersion: 1, document: doc("FROM-FOLDER-1") },
  [`${ROOT}/branch-refresh`]: { meta: meta("p-two", "Branch refresh", NOW + 5000), documentVersion: 1, document: doc("FROM-FOLDER-2") },
};
const colleague = { engineer: "casey", machine: "desk-9" };
const lock = { engineer: "alex", machine: "desk-7", since_ms: NOW - 60000, seen_ms: NOW, mine: false, stale: false };

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1500, height: 1000 } });
await page.addInitScript(({ local, shared, lock, colleague, ROOT, NOW }) => {
  // What is stored on this machine, as the backend holds it.
  const camel = (m) => ({ ...m, createdAt: m.createdAt ?? m.created_at, updatedAt: m.updatedAt ?? m.updated_at });
  const snake = (m) => ({ ...m, created_at: m.createdAt, updated_at: m.updatedAt });
  const saved = new Map(local.map((p) => [p.meta.id, p]));
  const perProject = { "p-one": { projectFolder: `${ROOT}/core-upgrade` }, "p-two": { projectFolder: `${ROOT}/branch-refresh` } };
  const seen = { "p-one": NOW, "p-two": NOW };
  window.__calls = [];
  window.__saved = saved;
  // Another window of the application saves the project: the stored copy
  // is no longer the one this window read.
  window.__otherWindowSaves = (id, label, at) => {
    const p = saved.get(id);
    const relabel = (nodes) => nodes.map((n, i) => (i === 0 ? { ...n, data: { ...n.data, label } } : n));
    const document = p.document.pages
      ? { ...p.document, pages: p.document.pages.map((pg, i) => (i === 0 ? { ...pg, nodes: relabel(pg.nodes) } : pg)) }
      : { ...p.document, nodes: relabel(p.document.nodes) };
    saved.set(id, { ...p, meta: { ...p.meta, updatedAt: at }, document });
  };
  // A colleague's machine saves the kept project in the folder.
  window.__savedBy = {};
  window.__colleagueSaves = (id, label, at) => {
    const f = folderOf(id);
    shared[f] = { ...shared[f], meta: { ...shared[f].meta, updatedAt: at, updated_at: at }, document: { nodes: [{ ...local[0].document.nodes[0], data: { ...local[0].document.nodes[0].data, label } }], edges: [], probes: [], canvas: {} } };
    window.__savedBy[f] = colleague;
  };
  window.__inFolder = (id) => shared[folderOf(id)];
  let next = 1;
  const folderOf = (id) => perProject[id]?.projectFolder;
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback() { return next++; },
    invoke(cmd, args = {}) {
      window.__calls.push({ cmd, args });
      if (cmd === "plugin:event|listen") return Promise.resolve(next++);
      if (cmd === "list_projects") return Promise.resolve([...saved.values()].map((p) => snake(p.meta)));
      if (cmd === "save_project") {
        const m = camel(args.package.meta);
        const stored = saved.get(m.id)?.meta.updatedAt;
        // Only over the copy the window names, when it names one.
        if (args.knownUpdatedAt != null && stored !== undefined && stored !== args.knownUpdatedAt) return Promise.resolve(stored);
        saved.set(m.id, { meta: m, documentVersion: 1, document: args.package.document });
        return Promise.resolve(null);
      }
      if (cmd === "load_project") { const p = saved.get(args.id); return Promise.resolve(p ? { meta: snake(p.meta), document_version: 1, document: p.document } : null); }
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1", sharedProjectsFolder: ROOT, ...(args.projectId ? perProject[args.projectId] ?? {} : {}) });
      if (cmd === "list_shared_projects") return Promise.resolve(Object.entries(shared).map(([folder, p]) => ({ folder, ...p.meta, updated_at: p.meta.updatedAt, lock: null })));
      if (cmd === "kept_project_status") {
        const f = folderOf(args.projectId);
        if (!f) return Promise.resolve(null);
        const p = shared[f];
        return Promise.resolve({ folder: f, exists: Boolean(p), updated_at: p ? p.meta.updatedAt : null, seen_at: seen[args.projectId] ?? null, saved_by: window.__savedBy[f] ?? null, set_aside: [], lock: f.endsWith("core-upgrade") ? lock : null });
      }
      if (cmd === "note_kept_seen") { seen[args.projectId] = args.updatedAt; return Promise.resolve(); }
      // The workspace list is not read here (it answers nothing), as when
      // it failed to load: the backend's answer says the kept project's
      // workspace, the one it made at least as strict as the copy.
      if (cmd === "read_kept_project") { const p = shared[folderOf(args.projectId)]; return p ? Promise.resolve({ text: JSON.stringify(p), placed: { workspaceId: `w-of-${args.projectId}`, made: false, madeLocalOnly: false, keptAssistantsOut: false } }) : Promise.reject("missing"); }
      if (cmd === "keep_project") {
        const f = folderOf(args.projectId);
        if (!f) return Promise.reject("This project is not kept in a shared folder.");
        const before = shared[f]?.meta.updatedAt ?? null;
        // Over the copy this machine last read, and no other.
        if (before !== null && before !== args.knownUpdatedAt) return Promise.resolve({ folder: f, refused: before, refused_by: window.__savedBy[f] ?? null, unreadable_kept: null, lock: null });
        shared[f] = JSON.parse(args.json);
        delete window.__savedBy[f];
        seen[args.projectId] = shared[f].meta.updatedAt;
        return Promise.resolve({ folder: f, refused: null, refused_by: null, unreadable_kept: null, lock: null });
      }
      if (cmd === "keep_project_lock") return Promise.resolve(folderOf(args.projectId) ? { engineer: "me", machine: "here", since_ms: 1, seen_ms: 2, mine: true, stale: false } : null);
      if (cmd === "vault_status") return Promise.resolve({ exists: false, unlocked: false, credentials: 0, minimumPassphrase: 12 });
      return Promise.resolve([]);
    },
  };
}, { local, shared, lock, colleague, ROOT, NOW });
page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
await page.goto(URL, { waitUntil: "networkidle" });
await idle(page);

const st = (fn, arg) => page.evaluate(fn, arg);
const settle = () => idle(page);
const calls = (cmd) => page.evaluate((c) => window.__calls.filter((x) => x.cmd === c).map((x) => x.args), cmd);
/** What answering the question asked for, from the press until the
 *  opening it answered was done: without the autosave the app runs a moment
 *  after a project opens (the canvas measuring what it drew counts as a
 *  change). Where the answer ends is known from the app, not from reading
 *  before the autosave's timer runs out. */
const markAnswers = () => st(() => {
  const store = window.__cvStore;
  const { answerCopyQuestion: answer, openProject: open } = store.getState();
  if (answer.__marked) return;
  window.__answered = [];
  window.__opened = [];
  const marked = (...a) => { window.__answered.push(window.__calls.length); return answer(...a); };
  marked.__marked = true;
  const opening = async (...a) => {
    try { return await open(...a); } finally { window.__opened.push(window.__calls.length); }
  };
  store.setState({ answerCopyQuestion: marked, openProject: opening });
});
await markAnswers();
/** The calls made by the last answer, or null if no opening ended after it. */
const answerCalls = (cmd) => page.evaluate((c) => {
  const from = window.__answered.at(-1);
  const to = window.__opened.find((n) => n >= from);
  if (from === undefined || to === undefined) return null;
  return window.__calls.slice(from, to).filter((x) => x.cmd === c).map((x) => x.args);
}, cmd);
/** Every write to the folder since the last answer, the opening's own and
 *  any after it (the autosave), in the order they were sent. */
const writesSinceAnswer = () => page.evaluate(() => {
  const from = window.__answered.at(-1) ?? 0;
  return window.__calls.slice(from).filter((x) => x.cmd === "keep_project").map((x) => x.args);
});
const openId = () => st(() => window.__cvStore.getState().meta?.id ?? null);
const firstLabel = () => st(() => window.__cvStore.getState().doc.pages[0]?.nodes[0]?.data.label ?? null);
const storedProjects = () => st(() => [...window.__saved.values()].map((p) => ({ id: p.meta.id, name: p.meta.name, label: p.document.nodes?.[0]?.data.label ?? p.document.pages?.[0]?.nodes?.[0]?.data.label })));
const question = page.locator('[data-region="copy-question"]');
const questionKeys = async (what) => {
  const walked = await walkKeyboard(page, '[data-region="copy-question"] .cv-modal');
  check(what, stayedInside(walked), JSON.stringify(walked));
};
const card = (name) => page.locator(".cv-project-card", { hasText: name }).first().locator(".cv-project-open");

// ------------------------------------------- both changed: asked, not picked
await card("Core upgrade").click();
await settle(800);
check("a kept project changed here and in the folder is asked about", (await question.count()) === 1);
check("naming the project", /Two copies of “Core upgrade”/.test(await question.locator("h2").textContent()), await question.locator("h2").textContent());
{
  const lines = await question.locator("li").allInnerTexts();
  check("saying when each was changed, and who has the folder's open", lines.length === 2 && /on this computer/.test(lines[0]) && /in the shared folder/.test(lines[1]) && /alex on desk-7/.test(lines[1]), lines.join(" | "));
  check("and that the other is kept", /kept as a separate project/.test(await question.innerText()));
  const buttons = await question.locator("button").allInnerTexts();
  check("with the two answers, and a way to give neither", JSON.stringify(buttons) === JSON.stringify(["Do not open", "Use the shared copy", "Use this computer’s copy"]), buttons.join(" | "));
}
check("nothing is opened until it is answered", (await openId()) === null);
check("and nothing written", (await calls("save_project")).length === 0 && (await calls("keep_project")).length === 0);
// The dialog is inside the window, on top, and holds the keyboard's first stop.
{
  const inside = await st(() => { const d = document.querySelector('[data-region="copy-question"] .cv-modal').getBoundingClientRect(); return d.left >= 0 && d.top >= 0 && d.right <= innerWidth && d.bottom <= innerHeight; });
  const focused = await st(() => document.activeElement?.textContent ?? "");
  check("the question is inside the window, the keyboard on the button that changes nothing", inside && focused === "Do not open", `inside=${inside} focus=${focused}`);
}
await questionKeys("Tab and Shift+Tab stay inside the question about the two copies");

// ---------------------------------------------------------------- put off
await page.keyboard.press("Escape");
await settle();
check("Escape puts the question off: nothing is opened", (await question.count()) === 0 && (await openId()) === null);
check("the start screen says so", /“Core upgrade” was not opened\. Both copies are as they were/.test(await page.locator("body").innerText()));
check("and nothing was written, on either side", (await calls("save_project")).length === 0 && (await calls("keep_project")).length === 0 && (await calls("note_kept_seen")).length === 0);
await card("Core upgrade").click();
await settle();
check("opened again, it is asked again", (await question.count()) === 1 && (await openId()) === null);

// ------------------------------------------------ answered: the shared copy
await question.locator("button", { hasText: "Use the shared copy" }).click();
await settle(900);
check("the shared copy opens", (await openId()) === "p-one" && (await firstLabel()) === "FROM-FOLDER-1", `${await openId()} ${await firstLabel()}`);
check("the question is gone", (await question.count()) === 0);
{
  const all = await storedProjects();
  const aside = all.find((p) => p.id !== "p-one" && /^Core upgrade \(this computer's copy, /.test(p.name));
  check("this computer's copy is kept as a project of its own", aside?.label === "DRAWN-HERE-1", JSON.stringify(all));
  const into = (await calls("save_project")).find((a) => a.package.meta.id === aside?.id)?.workspaceId;
  check("in the workspace the backend says the project is in, not one guessed from the page's list", into === "w-of-p-one", String(into));
  check("the folder's copy is noted as read", (await calls("note_kept_seen")).some((a) => a.projectId === "p-one" && a.updatedAt === NOW + 5000));
  check("and the folder is not written to", (await answerCalls("keep_project"))?.length === 0, JSON.stringify(await calls("keep_project")));
  // A write after the opening (the autosave) is of the shared copy that was
  // opened, never this computer's, and each goes over the copy the folder
  // held, the one read first: nothing in the folder is replaced unseen.
  const later = (await writesSinceAnswer()).map((w) => {
    const pkg = JSON.parse(w.json);
    return { projectId: w.projectId, label: pkg.document.pages?.[0]?.nodes?.[0]?.data.label, at: pkg.meta.updatedAt, over: w.knownUpdatedAt };
  });
  check("and what is written there later is the shared copy, over the copy it read", later.every((w, i) =>
    w.projectId === "p-one" && w.label === "FROM-FOLDER-1" && w.over === (i === 0 ? NOW + 5000 : later[i - 1].at)), JSON.stringify(later));
  check("the status line says what was done", /Opened the shared copy\. This computer's copy is now the project/.test(await st(() => window.__cvStore.getState().statusMessage ?? "")), await st(() => window.__cvStore.getState().statusMessage ?? ""));
}
await st(() => window.__cvStore.getState().closeProject());
await settle();
check("the copy set aside is on the start screen", (await page.locator(".cv-project-card", { hasText: "this computer's copy" }).count()) === 1);
// Opened again, with nothing changed on either side: no question.
await card("Core upgrade").click();
await settle(800);
check("opened again with neither side changed, nothing is asked", (await question.count()) === 0 && (await openId()) === "p-one");
await st(() => window.__cvStore.getState().closeProject());
await settle();

// --------------------------------------------- answered: this computer's copy
await card("Branch refresh").click();
await settle(800);
check("(the second project is asked about too)", (await question.count()) === 1 && !/has it open/.test(await question.innerText()));
await question.locator("button", { hasText: "Use this computer’s copy" }).click();
await settle(1200);
check("this computer's copy opens", (await openId()) === "p-two" && (await firstLabel()) === "DRAWN-HERE-2", `${await openId()} ${await firstLabel()}`);
{
  const all = await storedProjects();
  const aside = all.find((p) => p.id !== "p-two" && /^Branch refresh \(shared copy, /.test(p.name));
  check("the folder's copy is kept as a project of its own", aside?.label === "FROM-FOLDER-2", JSON.stringify(all));
  const into = (await calls("save_project")).find((a) => a.package.meta.id === aside?.id)?.workspaceId;
  check("a stricter shared copy kept aside lands in the workspace the backend made strict, never in Unassigned", into === "w-of-p-two", String(into));
  const kept = ((await answerCalls("keep_project")) ?? []).filter((a) => a.projectId === "p-two");
  check("and the folder is written with the copy chosen, at once", kept.length === 1 && JSON.parse(kept[0].json).document.pages[0].nodes[0].data.label === "DRAWN-HERE-2", `${kept.length} write(s)`);
  check("knowing which copy it replaced", kept[0]?.knownUpdatedAt === NOW + 5000, String(kept[0]?.knownUpdatedAt));
  // The canvas measures what it has just drawn, which counts as a change
  // and is saved by itself a moment later: two saves close together from
  // one window, neither of them refused.
  await settle(3600);
  check("and the project settles saved, its own saves not refused", (await st(() => window.__cvStore.getState().dirty)) === false && (await page.locator('[data-region="save-conflict"]').count()) === 0,
    `dirty=${await st(() => window.__cvStore.getState().dirty)} ${await st(() => window.__cvStore.getState().statusMessage ?? "")}`);
}

// ------------------------------ a colleague saves while the project is open here
{
  const ahead = page.locator('[data-region="shared-ahead"]');
  const label = () => st(() => window.__inFolder("p-two").document.pages?.[0]?.nodes[0].data.label ?? window.__inFolder("p-two").document.nodes[0].data.label);
  await st(([at]) => window.__colleagueSaves("p-two", "FROM-CASEY", at), [NOW + 30000]);
  await st(() => window.__cvStore.getState().addPage("Drawn while Casey saved"));
  await question.waitFor({ timeout: 15000 });
  check("an autosave leaves the colleague's copy in the folder", (await label()) === "FROM-CASEY", await label());
  check("and asks at once, naming who saved it", /saved by casey on desk-9/.test(await question.innerText()), await question.innerText());
  check("the work is saved on this computer meanwhile", await st(() => window.__saved.get("p-two").document.pages.some((p) => p.name === "Drawn while Casey saved")));
  check("the keyboard is on Not now, so nothing typed on answers it", (await st(() => document.activeElement?.textContent)) === "Not now");
  if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/copies-ahead-question.png` });
  await page.keyboard.press("Escape");
  await settle();
  check("put off, a banner says where the work is", /saved on this computer only: casey on desk-9 saved this project in the shared folder/.test(await ahead.innerText()));
  if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/copies-ahead-banner.png` });
  await st(() => window.__cvStore.getState().addPage("And more"));
  await page.waitForFunction(() => window.__saved.get("p-two").document.pages.some((p) => p.name === "And more"), null, { timeout: 15000 });
  await settle();
  check("autosave goes on here, leaves the folder alone and does not ask again", (await label()) === "FROM-CASEY" && (await question.count()) === 0 && (await ahead.count()) === 1);
  await ahead.locator("button").click();
  await settle();
  await question.locator("button", { hasText: "Use this computer’s copy" }).click();
  await page.waitForFunction(() => window.__inFolder("p-two").document.pages?.some((p) => p.name === "And more"), null, { timeout: 15000 }).catch(() => undefined);
  await settle();
  const all = await storedProjects();
  check("chosen, this computer's copy is in the folder, and the colleague's is a project of its own here",
    await st(() => Boolean(window.__inFolder("p-two").document.pages?.some((p) => p.name === "And more"))) && all.some((p) => p.id !== "p-two" && p.label === "FROM-CASEY"), JSON.stringify(all));
  check("which the write says it replaced", (await calls("keep_project")).some((a) => a.chosen === true && a.knownUpdatedAt === NOW + 30000));
  check("and the banner is gone", (await ahead.count()) === 0 && (await question.count()) === 0);
}

// -------------------------------------------- a save another window got to first
const banner = page.locator('[data-region="save-conflict"]');
const edit = () => st(() => window.__cvStore.getState().addPage("Drawn in this window"));
{
  const before = (await calls("save_project")).length;
  await edit();
  await st(() => window.__cvStore.getState().saveProject());
  await settle();
  const sent = (await calls("save_project")).slice(before, before + 1);
  // The page just added is drawn, which is a change of its own that
  // autosave writes a moment later.
  await settle(3400);
  const stored = await st(() => window.__saved.get("p-two").meta.updatedAt);
  const all = (await calls("save_project")).slice(before);
  // Each names the stamp the one before it wrote.
  const chained = all.every((a, i) => i === 0 || a.knownUpdatedAt === all[i - 1].package.meta.updated_at);
  check("a save names the copy the window last read or wrote", sent.length === 1 && typeof sent[0].knownUpdatedAt === "number" && chained, JSON.stringify(all.map((a) => [a.knownUpdatedAt, a.package.meta.updated_at])));
  const held = await st(() => window.__cvStore.getState().meta.updatedAt);
  check("and is written when that is the copy stored", (await banner.count()) === 0 && (await st(() => window.__cvStore.getState().dirty)) === false && stored === held,
    `banner=${await banner.count()} dirty=${await st(() => window.__cvStore.getState().dirty)} stored=${stored} held=${held}`);
}
const THEIRS = NOW + 60000;
await st(([at]) => window.__otherWindowSaves("p-two", "OTHER-WINDOW", at), [THEIRS]);
await st(() => window.__cvStore.getState().addPage("More in this window"));
await page.keyboard.press("Control+s");
await settle(700);
check("a save over a copy another window saved since is refused, on a banner", (await banner.count()) === 1, await st(() => window.__cvStore.getState().statusMessage ?? ""));
check("which says when the other saved", /Not saved: this project was saved from another window at /.test(await banner.locator("span").textContent()));
check("the other window's save is untouched", (await st(() => window.__saved.get("p-two").document.pages[0].nodes[0].data.label)) === "OTHER-WINDOW" && (await st(() => window.__saved.get("p-two").meta.updatedAt)) === THEIRS);
check("and this window's work still counts as unsaved", (await st(() => window.__cvStore.getState().dirty)) === true);
{
  const buttons = await banner.locator("button").allInnerTexts();
  check("the banner offers the two ways on", JSON.stringify(buttons) === JSON.stringify(["Save this window’s over it", "Open the other, keep this as a copy"]), buttons.join(" | "));
  // Autosave does not keep knocking, and closing does not throw the work away.
  const tries = (await calls("save_project")).length;
  await settle(3200);
  check("autosave does not keep trying", (await calls("save_project")).length === tries, `${tries} -> ${(await calls("save_project")).length}`);
  await st(() => window.__cvStore.getState().closeProject());
  await settle();
  check("the project is not closed with its work unsaved", (await openId()) === "p-two" && /Not closed/.test(await st(() => window.__cvStore.getState().statusMessage ?? "")));
}

// "Save this window's over it"
await banner.locator("button", { hasText: "Save this window’s over it" }).click();
await settle(800);
{
  const last = (await calls("save_project")).at(-1);
  check("saving this window's names the copy it was shown, and is written", last.knownUpdatedAt === THEIRS && (await banner.count()) === 0 && (await st(() => window.__cvStore.getState().dirty)) === false, `${last.knownUpdatedAt}`);
  const pages = await st(() => window.__saved.get("p-two").document.pages.map((p) => p.name));
  check("what is stored is this window's work", pages.includes("More in this window"), pages.join(","));
}

// "Open the other, keep this as a copy"
const THEIRS2 = NOW + 120000;
await st(([at]) => window.__otherWindowSaves("p-two", "OTHER-AGAIN", at), [THEIRS2]);
await st(() => window.__cvStore.getState().addPage("Only in this window"));
await page.keyboard.press("Control+s");
await settle(700);
check("(refused again)", (await banner.count()) === 1);
await banner.locator("button", { hasText: "Open the other, keep this as a copy" }).click();
await settle(1200);
{
  const all = await st(() => [...window.__saved.values()].map((p) => ({ id: p.meta.id, name: p.meta.name, pages: (p.document.pages ?? []).map((x) => x.name) })));
  const aside = all.find((p) => /^Branch refresh \(this window's copy, /.test(p.name));
  check("this window's work is kept as a project of its own", Boolean(aside) && aside.pages.includes("Only in this window"), JSON.stringify(all.map((p) => p.name)));
  check("and what the other window saved is what is open", (await openId()) === "p-two" && (await st(() => window.__cvStore.getState().meta.updatedAt)) === THEIRS2 && (await banner.count()) === 0);
  check("with the page that was only in this window not in it", !(await st(() => window.__cvStore.getState().doc.pages.map((p) => p.name))).includes("Only in this window"));
  check("the status line says where the work went", /What was in this window is now the project/.test(await st(() => window.__cvStore.getState().statusMessage ?? "")));
}

await browser.close();
console.log(failures ? `\n${failures} check(s) failed` : "\nall checks passed");
process.exit(failures ? 1 : 0);
