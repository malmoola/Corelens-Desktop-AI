// The start screen in its two states: before the first project, three ways
// in — map a network from a seed, a blank project, an import — and the
// samples drawn from their own devices; afterwards the projects, with the
// samples stepped back to a row of names. "Map a network" makes a project
// named after the seed's subnet and opens Discover with the seed filled in.
// Stubbed backend. Invented names only.
//
//     npm run dev            # in another terminal
//     node e2e/start.mjs
import { chromium, settle, openSettingsSection } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1500, height: 950 } });
await page.addInitScript(() => {
  const saved = new Map();
  let next = 1;
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback() { return next++; },
    invoke(cmd, args) {
      if (cmd === "plugin:event|listen") return Promise.resolve(next++);
      if (cmd === "list_projects") return Promise.resolve([...saved.values()].map((p) => p.meta));
      if (cmd === "save_project") { saved.set(args.package.meta.id, args.package); return Promise.resolve(null); }
      if (cmd === "load_project") return Promise.resolve(saved.get(args.id) ?? null);
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1", welcomeSeen: "1" });
      if (cmd === "vault_status") return Promise.resolve({ exists: false, unlocked: false, credentials: 0, minimumPassphrase: 12 });
      // This machine's own networks, as the system would report them.
      if (cmd === "local_networks") return Promise.resolve({
        interfaces: [{ name: "eth0", address: "192.0.2.10", prefix: 24, subnet: "192.0.2.0/24", hosts: 254, defaultRoute: true }],
        gateway: "192.0.2.1",
      });
      return Promise.resolve([]);
    },
  };
});
page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);

// --- before the first project ---------------------------------------------
{
  const cards = page.locator('[data-region="start-cards"] > *');
  check("three ways in", (await cards.count()) === 3, String(await cards.count()));
  const titles = await page.locator('[data-region="start-cards"] .cv-start-title').allInnerTexts();
  check("map a network, a blank project, an import", JSON.stringify(titles) === JSON.stringify(["Map a network", "Create a blank project", "Import a project"]), titles.join(" | "));
  check("no empty project list beside them", (await page.locator('[data-region="projects"]').count()) === 0);
  const thumbs = page.locator('.cv-start-samples .cv-sample [data-region="sample-thumb"]');
  check("each sample has a picture", (await thumbs.count()) === 4, String(await thumbs.count()));
  const dots = await thumbs.evaluateAll((els) => els.map((e) => e.querySelectorAll("circle").length));
  check("drawn from its own devices", dots.every((n) => n > 3) && new Set(dots).size > 1, JSON.stringify(dots));

  const seed = page.getByLabel("Address or name to start from");
  const go = page.locator('[data-region="start-map"] button[type="submit"]');
  check("Start discovery waits for a seed", await go.isDisabled());
  // This machine's gateway is offered, and only offered.
  const hint = page.locator('[data-hint="start-gateway"]');
  check("this machine's gateway is offered as the seed", /This machine's gateway is 192\.0\.2\.1\./.test(await hint.innerText().catch(() => "")),
    await hint.innerText().catch(() => "(none)"));
  check("and shown in the empty box", (await seed.getAttribute("placeholder")) === "192.0.2.1");
  check("but not typed in for the person", (await seed.inputValue()) === "" && await go.isDisabled());
  await hint.locator("button", { hasText: "Start from it" }).click();
  await settle(page);
  check("pressing it fills the seed", (await seed.inputValue()) === "192.0.2.1" && await go.isEnabled(), await seed.inputValue());
  check("and starts nothing: no project is made", await page.evaluate(() => window.__cvStore.getState().meta === null));
  check("the offer goes once something is in the box", (await hint.count()) === 0);
  await seed.fill("");
  check("and comes back when it is emptied", (await hint.count()) === 1);
  await seed.fill("not an address");
  check("and for a real one", await go.isDisabled());
  await seed.fill("192.0.2.1");
  check("an address will do", await go.isEnabled());
  await go.click();
  await settle(page);
  const name = await page.evaluate(() => window.__cvStore.getState().meta?.name ?? "");
  check("a project is made, named after the seed's subnet and the date", /^192\.0\.2\.0\/24 — \d{1,2} [A-Z][a-z]{2} \d{4}$/.test(name), name);
  check("and opens on Discover", (await page.locator(".cv-nav-item.is-current").innerText()) === "Discover");
  const typed = await page.locator(".cv-field", { hasText: "Seed devices" }).locator("input").inputValue();
  check("with the seed already filled in", typed === "192.0.2.1", typed);
}

// --- afterwards -------------------------------------------------------------
{
  await page.evaluate(() => window.__cvStore.getState().closeProject());
  await settle(page);
  check("with a project, the three cards give way to the list", (await page.locator('[data-region="start-cards"]').count()) === 0 && (await page.locator('[data-region="projects"] .cv-project-card').count()) === 1);
  const chips = page.locator(".cv-proj-samples .cv-sample.is-chip");
  check("and the samples step back to a row of names", (await chips.count()) === 4 && (await page.locator(".cv-proj-samples .cv-sample-desc").count()) === 0);
  await chips.filter({ hasText: "Campus wireless" }).click();
  await settle(page);
  check("a name still opens its sample", /Campus wireless/.test(await page.evaluate(() => window.__cvStore.getState().meta?.name ?? "")));
}

// --- whatever screen the project before was left on --------------------------
{
  const diagramShown = () => page.evaluate(() => {
    const flow = document.querySelector(".react-flow");
    return !!flow && flow.getBoundingClientRect().width > 300 && document.querySelector(".cv-screen-head") === null;
  });
  const marked = () => page.locator(".cv-nav-item.is-current").allInnerTexts();
  const leave = async (item) => {
    await page.locator(".cv-nav-item", { hasText: item }).click();
    await settle(page);
    const was = await marked();
    await page.evaluate(() => window.__cvStore.getState().closeProject());
    await settle(page);
    return was;
  };
  const was = await leave("Inventory");
  check("a project is left on Inventory", JSON.stringify(was) === JSON.stringify(["Inventory"]), JSON.stringify(was));
  await page.locator(".cv-proj-samples .cv-sample.is-chip").filter({ hasText: "Branch office" }).click();
  await settle(page);
  check("the sample opened next shows its diagram, not Inventory", await diagramShown(), JSON.stringify(await marked()));
  check("with the dock on its first tab", /^Monitored objects/.test(await page.locator('.cv-panel-tabs button[role="tab"].is-active').innerText().catch(() => "")));

  await leave("Settings");
  await page.locator(".cv-project-open").first().click();
  await settle(page);
  check("a project opened from the list shows its diagram, not Settings", await diagramShown(), JSON.stringify(await marked()));

  await page.locator(".cv-btn-help").click();
  await settle(page);
  check("the guide is in front", (await page.locator(".cv-screen-head").count()) === 1);
  await page.evaluate(() => window.__cvStore.getState().closeProject());
  await settle(page);
  await page.evaluate(() => window.__cvStore.getState().mapNetwork("192.0.2.129", null));
  await settle(page);
  check("Map a network opens on Discover, not behind the guide", JSON.stringify(await marked()) === JSON.stringify(["Discover"]) && await diagramShown(), JSON.stringify(await marked()));
  const typed = await page.locator(".cv-field", { hasText: "Seed devices" }).locator("input").inputValue().catch(() => "(no seed field)");
  check("with its seed filled in", typed === "192.0.2.129", typed);
}

// --- an install nobody has set up yet ----------------------------------------
{
  const fresh = await browser.newPage({ viewport: { width: 1440, height: 900 }, newInstall: true });
  await fresh.goto(URL, { waitUntil: "networkidle" });
  await settle(fresh);
  const shown = () => fresh.evaluate(() => ({ marked: [...document.querySelectorAll(".cv-nav-item.is-current")].map((e) => e.innerText.trim()), dock: document.querySelectorAll('.cv-panel-tabs button[role="tab"]').length }));
  const open = async (name) => {
    await fresh.locator(".cv-sample", { hasText: name }).first().click();
    await settle(fresh);
    return shown();
  };
  const leave = async () => { await fresh.evaluate(() => window.__cvStore.getState().closeProject()); await settle(fresh); };
  const diagramOnly = (s) => JSON.stringify(s.marked) === '["Diagram"]' && s.dock === 0;
  const first = await open("Campus wireless");
  check("the first project a new install opens is on its diagram, the dock folded", diagramOnly(first), JSON.stringify(first));
  // A tab asked for is for this project; the next opens on its diagram.
  await fresh.locator(".cv-nav-item", { hasText: "Monitor" }).click();
  await settle(fresh);
  check("Monitor opens the dock", (await shown()).dock > 0);
  await fresh.locator('[data-region="count-down"]').click();
  await settle(fresh);
  await leave();
  const second = await open("Branch office");
  check("and the next project is on its diagram again", diagramOnly(second), JSON.stringify(second));
  // Opened by its own button, it stays open for the projects after.
  await fresh.locator("button", { hasText: "Show status and events" }).first().click();
  await settle(fresh);
  await leave();
  const third = await open("Campus wireless");
  check("a dock the person opened is open for the next project", third.dock > 0, JSON.stringify(third));
  await fresh.close();
}

// A package written before a project had pages keeps its devices and links
// at the top of the document. It still imports, and draws.
{
  const fresh = await browser.newPage({ viewport: { width: 1500, height: 950 } });
  const errors = [];
  fresh.on("pageerror", (e) => errors.push(String(e).slice(0, 160)));
  await fresh.goto(URL, { waitUntil: "networkidle" });
  await settle(fresh);
  const device = (id, label, x) => ({ id, type: "device", position: { x, y: 0 }, width: 176, height: 96,
    data: { label, deviceType: "router", tags: [], addresses: [], locked: false, maintenance: false, showDetails: true } });
  const old = {
    meta: { id: "old", name: "Before pages", customer: "", site: "", ticket: "", engineer: "", description: "", createdAt: 1, updatedAt: 1, archived: false },
    documentVersion: 1,
    document: { nodes: [device("r1", "EDGE-1", 0), device("r2", "EDGE-2", 400)], edges: [], probes: [], canvas: {} },
  };
  await fresh.locator('input[type=file][accept*=".corelens"]').first().setInputFiles({ name: "before-pages.coreview", mimeType: "application/json", buffer: Buffer.from(JSON.stringify(old)) });
  await settle(fresh);
  const drawn = await fresh.locator(".react-flow__node").count();
  check("a package in the single-page shape imports and draws its devices", drawn === 2 && errors.length === 0, JSON.stringify({ drawn, errors: errors.slice(0, 2) }));
  await fresh.close();
}

// The application's settings are on the start screen; a project's are not.
{
  const fresh = await browser.newPage({ viewport: { width: 1500, height: 950 } });
  const errors = [];
  fresh.on("pageerror", (e) => errors.push(String(e).slice(0, 160)));
  await fresh.goto(URL, { waitUntil: "networkidle" });
  await settle(fresh);
  const button = fresh.locator('[data-action="app-settings"]');
  check("the start screen has a Settings button", (await button.count()) === 1 && /Settings/.test(await button.innerText()));
  await button.click();
  await settle(fresh);
  const nav = await fresh.locator(".cv-settings-nav-item").allInnerTexts();
  check("it opens the application's settings, and only those", JSON.stringify(nav) === JSON.stringify(["Display", "Terminal", "Licence", "Updates", "Shared projects", "Saved credentials", "Meraki API key", "AI", "Known advisories", "Audit", "Support"]), JSON.stringify(nav));
  check("in place of the projects", (await fresh.locator('[data-region="projects"]').count()) === 0 && (await fresh.locator('[data-region="settings-application"]').count()) === 1);
  check("saying where a project's own are", /inside that project/.test(await fresh.locator('[data-hint="settings-where"]').innerText()));
  await fresh.locator(".cv-settings-nav-item", { hasText: "AI" }).click();
  await settle(fresh);
  const now = await fresh.locator(".cv-settings-nav-item.is-current").innerText();
  check("its nav moves to a section", now === "AI", now);
  check("the button now leads back", /Back to projects/.test(await button.innerText()));
  // Settings shows one section at a time: each is shown in turn, and its
  // dropdowns measured.
  for (const id of await fresh.locator(".cv-settings-nav-item").evaluateAll((els) => els.map((el) => el.dataset.section))) {
    await openSettingsSection(fresh, id);
    const clipped = await fresh.locator('[data-region="settings-application"]').evaluate((root) => [...(root ?? document).querySelectorAll("select")].flatMap((el) => {
    const r = el.getBoundingClientRect();
    if (!r.width) return [];
    const cs = getComputedStyle(el);
    const c = document.createElement("canvas").getContext("2d");
    c.font = `${cs.fontWeight} ${cs.fontSize} ${cs.fontFamily}`;
    const text = el.selectedOptions[0]?.text ?? "";
    const need = c.measureText(text).width + parseFloat(cs.paddingLeft) + parseFloat(cs.paddingRight);
    return need > r.width + 1 ? [`"${text}" needs ${Math.round(need)} has ${Math.round(r.width)}`] : [];
  }));
    check(`no dropdown in the application's settings (${id}) is narrower than what it says`, clipped.length === 0, clipped.join(" | "));
  }
  await button.click();
  await settle(fresh);
  check("and back to the projects", (await fresh.locator('[data-region="settings-application"]').count()) === 0);
  check("with no error on the way", errors.length === 0, JSON.stringify(errors.slice(0, 2)));
  await fresh.close();
}

await browser.close();
console.log(failures === 0 ? "\nall checks passed" : `\n${failures} check(s) failed`);
process.exit(failures === 0 ? 0 : 1);
