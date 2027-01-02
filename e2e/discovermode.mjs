// Discover as a mode — the crawl form in four steps (where to start,
// how to log in, what to read and keep, Advanced), the engine's own view (the
// old Collect tab) folded under Advanced, Ping sweep as Discover's second tab,
// and the Discover button at the end; which controls belong to which
// engine; the older SSH algorithms, offered with the collector, and the
// tick that forbids them for devices not named; a jump server with a saved
// login of its own; the collector's retries and pacing under Advanced,
// sent with a run and kept with the project; and the subnets a crawl stays
// inside, filled from the project without its public ranges.
// Stubbed backend; nothing is sent to a network.
import { chromium, settle } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const project = {
  meta: { id: "discovermode", name: "Discover mode", customer: "", site: "", ticket: "", engineer: "", description: "", createdAt: NOW, updatedAt: NOW, archived: false },
  documentVersion: 1,
  document: { nodes: [], edges: [], probes: [], canvas: {} },
};
// An edge firewall as a crawl draws it: a private inside, two public WAN
// ports and a link-local port, each a connected route.
const edgeFirewall = {
  id: "fw-edge", type: "device", position: { x: 120, y: 120 },
  data: {
    label: "edge-fw", deviceType: "firewall", tags: [],
    addresses: [{ id: "fw-edge-a", label: "Management", address: "10.20.0.1", isPrimary: true }],
    inventory: { routes: [
      { family: 4, protocol: "connected", prefix: "10.20.0.0/24", interface: "internal" },
      { family: 4, protocol: "connected", prefix: "203.0.113.0/24", interface: "wan1" },
      { family: 4, protocol: "connected", prefix: "198.51.100.0/22", interface: "wan2" },
      { family: 4, protocol: "connected", prefix: "169.254.1.0/24", interface: "ha" },
    ] },
  },
};

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1500, height: 950 } });
await page.addInitScript(({ p }) => {
  localStorage.setItem("corelens.projects.v1", JSON.stringify({ [p.meta.id]: p }));
  localStorage.setItem("corelens.view.panelOpen", "1");
  let next = 1;
  window.__calls = [];
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback() { return next++; },
    invoke(cmd, args = {}) {
      window.__calls.push({ cmd, args });
      if (cmd === "plugin:event|listen") return Promise.resolve(next++);
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "load_project") return Promise.resolve({ meta, document_version: p.documentVersion, document: p.document });
      // A scan remembered from before, where the harness asks for one.
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1", ...(localStorage.getItem("harness.scanSubnets") ? { scanSubnets: localStorage.getItem("harness.scanSubnets") } : {}), ...(localStorage.getItem("harness.scanPace") ? { scanPace: localStorage.getItem("harness.scanPace") } : {}) });
      // A locked vault that holds the project's login, where the harness asks for one.
      if (cmd === "unlock_vault") { localStorage.setItem("harness.vault", "open"); return Promise.resolve(null); }
      if (cmd === "vault_status" && localStorage.getItem("harness.vault")) return Promise.resolve({ exists: true, unlocked: localStorage.getItem("harness.vault") === "open", credentials: 1, minimumPassphrase: 12 });
      if (cmd === "list_credentials" && localStorage.getItem("harness.logins")) return Promise.resolve(JSON.parse(localStorage.getItem("harness.logins")));
      if (cmd === "list_credentials" && localStorage.getItem("harness.vault")) return Promise.resolve([{ id: "cred-site", label: "Site login", kind: localStorage.getItem("harness.vaultKind") ?? "ssh", username: "reader", detail: "", hasSecondSecret: false }]);
      if (cmd === "app_info") return Promise.resolve({ version: "2.30.0", dataDir: "/nowhere", documentVersion: 1 });
      if (cmd === "start_collection") return Promise.resolve(`col-${next++}`);
      // One saved SSH login, and the vault open, only once the harness asks
      // for them: the jump server's own login is chosen from it.
      if (cmd === "vault_status" && localStorage.getItem("harness.jumpLogin") === "on") return Promise.resolve({ exists: true, unlocked: true, credentials: 1, minimumPassphrase: 12 });
      if (cmd === "list_credentials" && localStorage.getItem("harness.jumpLogin") === "on") return Promise.resolve([{ id: "cred-ssh-jump", label: "Jump login", kind: "ssh", username: "jumper", detail: "", hasSecondSecret: false }]);
      // A kept run, where the harness collects one again.
      if (cmd === "list_collection_runs") return Promise.resolve(window.__colRuns ?? []);
      if (cmd === "list_crawl_runs" || cmd === "list_credentials") return Promise.resolve([]);
      // The sweep's subnet list asks what a subnet holds; an array back is not an answer.
      if (cmd === "describe_subnet") return Promise.resolve({ network: "192.0.2.0", broadcast: "192.0.2.255", prefix: 24, hosts: 254 });
      return Promise.resolve([]);
    },
  };
}, { p: project });
page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);
await page.locator(".cv-project-open").first().click();
await settle(page);

const st = (fn, arg) => page.evaluate(fn, arg);
const step = (name) => page.locator(`.cv-step[data-step="${name}"]`);
const labelsIn = async (name) => (await step(name).locator("label > span, legend, .cv-subnets-label").allTextContents()).map((s) => s.trim());

// ------------------------------------------------------------- the mode

const discoverTabs = page.locator('.cv-tab-group[data-group="discover"] button[role="tab"]');
check("Discover's dock group is Discover devices and Ping sweep, in that order",
  JSON.stringify(await discoverTabs.allInnerTexts()) === JSON.stringify(["Discover devices", "Ping sweep"]), (await discoverTabs.allInnerTexts()).join(" | "));
check("and no Collect tab", (await page.locator('.cv-panel button[role="tab"]', { hasText: /^Collect$/ }).count()) === 0);
await page.locator(".cv-nav-item", { hasText: /^Discover$/ }).click();
await settle(page);
check("the rail's Discover opens Discover devices", (await st(() => window.__cvStore.getState().dockTab)) === "crawl");
const form = page.locator(".cv-discover");
check("with the form", (await form.count()) === 1);

// ------------------------------------------------------------- four steps

const heads = await form.locator(".cv-step-head").allInnerTexts();
check("the form is four numbered steps",
  JSON.stringify(heads.map((h) => h.replace(/\s+/g, " ").trim())) === JSON.stringify(["1 Where to start", "2 How to log in", "3 What to read and keep", "4 Advanced: the engine, the collector’s options and its runs"]), heads.join(" | "));
const seeds = await labelsIn("seeds");
check("1 holds the seeds, how far, and what to log in to",
  // Probe address carries its engine's tag inside its label while the collector is chosen.
  ["Seed devices", "Hops", "Probe address", "Stay inside these subnets", "Log in to"].every((l) => seeds.some((s) => s === l || (l === "Probe address" && s.startsWith(l)))), seeds.join(", "));
check("and the From CSV and Fill from this project buttons",
  (await step("seeds").locator("label.cv-seed-csv").count()) === 1 && (await step("seeds").locator("button.cv-fill-from-project").count()) === 1);
const logins = await labelsIn("logins");
check("2 holds the login, the port and the transport",
  ["Username", "Password", "Enable", "Port", "Reach devices over"].every((l) => logins.includes(l)), logins.join(", "));
check("the second login, the rules and SNMP",
  (await step("logins").locator("details.cv-backup-creds").count()) === 1 && (await step("logins").locator(".cv-cred-rules").count()) === 1 && (await step("logins").locator("details.cv-snmp").count()) === 1);
check("and the push-factor tick", (await step("logins").locator("label.cv-check", { hasText: /Duo or another push factor/ }).count()) === 1);
const options = await labelsIn("options");
check("3 holds how hard to push and what else to read",
  ["At once", "Give up after", "Retries", "Also read from each device"].every((l) => options.includes(l)), options.join(", "));
check("and the diagnostic tick", (await step("options").locator("label.cv-support-capture").count()) === 1);
check("the Discover button comes after the steps, not inside one",
  (await form.locator(".cv-discover-run button", { hasText: /^Discover$/ }).count()) === 1 && (await form.locator(".cv-step .cv-discover-run").count()) === 0);
check("and is disabled until there is a seed and a login", await form.locator(".cv-discover-run button", { hasText: /^Discover$/ }).isDisabled());
check("and the run bar asks for both", /Type a seed and a login/.test((await form.locator(".cv-discover-run-summary").textContent()) ?? ""));
check("with the collector, as shipped, the field for older SSH algorithms is offered", (await page.locator('[data-region="legacy-ssh"]').count()) === 1);
check("and a jump server, off until ticked", (await page.locator('[data-region="jump-server"]').count()) === 1 && !(await page.locator('[data-region="jump-server"] input[type="checkbox"]').isChecked()));
{
  const title = await step("seeds").locator("label", { hasText: "Seed devices" }).locator("input").getAttribute("title");
  check("the seed field's help says the collector works on as many devices at once as At once says, not one", /as many devices at once as At once says/.test(title) && !/one device at a time/.test(title), title);
}

// ------------------------------------------------------------- Advanced

const adv = page.locator("details.cv-discover-advanced");

// A kept run collected again from the run timeline under Advanced: its
// login was typed at the time, so Discover's form holds its scope until
// the login is typed again and Discover pressed. The input sent is
// returned, and the form is left as it was found.
const collectAgainTyped = async (scopeOver = {}) => {
  if (!(await adv.evaluate((el) => el.open))) { await adv.locator("summary").click(); await settle(page); }
  const seedBox = step("seeds").locator("label", { hasText: "Seed devices" }).locator("input");
  const user = step("logins").locator("label", { hasText: "Username" }).first().locator("input");
  const pass = step("logins").locator("label", { hasText: "Password" }).first().locator("input");
  const was = { seed: await seedBox.inputValue(), user: await user.inputValue(), pass: await pass.inputValue() };
  const scope = { targets: "192.0.2.20", port: 22, lightOnly: false, loginClasses: [], hopThrough: false, fallbackCredentialIds: [], scanSubnets: [], legacySshHosts: [], bindings: [], ...scopeOver };
  await st((sc) => {
    window.__colRuns = [{ id: "col-kept", projectId: "dm", seed: sc.targets, startedMs: 1756000000000, finishedMs: 1756000009000, status: "finished", planOnly: false, diagnosticDir: null, source: "live", devices: 1, scope: sc }];
    window.__cvStore.setState((s) => ({ runsEnded: s.runsEnded + 1 }));
  }, scope);
  await adv.locator('[data-region="run-timeline"] li[data-run="col-kept"] .cv-timeline-run').click();
  await adv.locator('[data-action="collect-again"]').click();
  await settle(page);
  const before = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection").length);
  const held = (await seedBox.inputValue()) === scope.targets && (await page.locator('[data-hint="collect-again-pending"]').count()) === 1;
  await user.fill("reader");
  await pass.fill("not-a-real-password");
  await form.locator(".cv-discover-run button", { hasText: /^Discover$/ }).click();
  await page.waitForFunction((n) => window.__calls.filter((c) => c.cmd === "start_collection").length > n, before);
  const input = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection").pop()?.args.input ?? null);
  await st(() => {
    window.__colRuns = undefined;
    window.__cvStore.getState().setDiscoverRun(null);
    window.__cvStore.getState().setCollectionRun({ busy: false, live: [], finished: null, again: null });
    window.__cvStore.setState((s) => ({ runsEnded: s.runsEnded + 1 }));
  });
  await seedBox.fill(was.seed);
  await user.fill(was.user);
  await pass.fill(was.pass);
  await settle(page);
  return { held, input };
};
check("Advanced starts folded", (await adv.evaluate((el) => el.open)) === false);
check("so the engine choice is out of sight", await page.locator('[data-field="discover-engine"]').isHidden());
await adv.locator("summary").click();
await settle(page);
check("unfolded, it offers the engine", await page.locator('[data-field="discover-engine"]').isVisible());
check("named as the discovery engine", /^Discovery engine$/.test((await page.locator("label", { has: page.locator('[data-field="discover-engine"]') }).locator("span").first().textContent()).trim()));
check("and no session engine to choose for a run: there is one", (await page.locator('[data-field="run-session-engine"]').count()) === 0 && !/session engine/i.test(await adv.locator('[data-region="discover-engine-note"]').textContent()));
check("the collector by default", (await page.locator('[data-field="discover-engine"]').inputValue()) === "collector");
check("a dry run and the SNMP walks", (await adv.locator("button", { hasText: /^Dry run$/ }).count()) === 1 && (await adv.getByLabel("Open SNMP walk files").count()) === 1);
check("its heading says what it holds", ((await adv.locator("summary").innerText()) ?? "").replace(/\s+/g, " ").trim() === "4 Advanced: the engine, the collector’s options and its runs", await adv.locator("summary").innerText());
check("the collector's options, and captured output to import", (await adv.locator('[data-region="collector-options"]').count()) === 1 && (await adv.locator('[data-region="import-captures"]').count()) === 1);
check("and the collector's runs, which were the Collect tab, on the run timeline, with no form of their own to start one", (await adv.locator('[data-region="collect"] [data-field="collect-targets"]').count()) === 0 && (await adv.locator('[data-region="collect"] button', { hasText: /^(Start collection|Preview plan)$/ }).count()) === 0);
check("and the engine's own view — the old Collect tab, its runs on the run timeline", (await adv.locator('[data-region="collect"]').count()) === 1 && (await adv.locator('[data-region="collect"] [data-region="run-timeline"]').count()) === 1 && (await adv.locator('[data-region="collect-runs"]').count()) === 0);
check("which the store remembers as open", (await st(() => window.__cvStore.getState().discoverAdvanced)) === true);

// ------------------------------------------------------------- every control works with the engine chosen, or says why not

{
  const engine = page.locator('[data-field="discover-engine"]');
  const chip = (label) => step("seeds").locator(".cv-chip", { hasText: new RegExp(`^${label}$`) });
  for (const which of ["collector", "classic"]) {
    await engine.selectOption(which);
    await settle(page);
    const before = await chip("Servers").getAttribute("aria-pressed");
    await chip("Servers").click();
    await settle(page);
    check(`${which}: a "Log in to" chip toggles when pressed`, (await chip("Servers").getAttribute("aria-pressed")) !== before && !(await chip("Servers").isDisabled()), `${before} → ${await chip("Servers").getAttribute("aria-pressed")}`);
    await chip("Servers").click();
    const everything = step("seeds").locator('[data-region="follow-anywhere"] input');
    const note = () => step("seeds").locator('[data-region="follow-anywhere-note"]').textContent();
    check(`${which}: Discover everything sits under the subnets, off by default`, (await everything.count()) === 1 && !(await everything.isChecked()) && !(await everything.isDisabled()) && /only the addresses you start from|outside/.test(await note()), await note());
    await everything.check();
    await settle(page);
    check(`${which}: ticked, the note says neighbours are followed wherever they are`, (await everything.isChecked()) && /wherever they are/.test(await note()), await note());
    await everything.uncheck();
    await step("logins").locator("select.cv-input", { has: page.locator('option[value="sshThenTelnet"]') }).selectOption("sshThenTelnet");
    await settle(page);
    check(`${which}: Reach devices over takes a choice, and the telnet warning follows`, (await step("logins").locator("select.cv-input", { has: page.locator('option[value="sshThenTelnet"]') }).inputValue()) === "sshThenTelnet" && (await step("logins").locator(".cv-transport-warning").count()) === 1);
    await step("logins").locator("select.cv-input", { has: page.locator('option[value="sshThenTelnet"]') }).selectOption("ssh");
    const backup = step("logins").locator("details.cv-backup-creds");
    if (!(await backup.evaluate((d) => d.open))) await backup.locator("summary").click();
    await backup.locator("input").first().fill("second-reader");
    check(`${which}: the second login takes a username`, (await backup.locator("input").first().inputValue()) === "second-reader" && !(await backup.locator("input").first().isDisabled()));
    await backup.locator("input").first().fill("");
  }
  await engine.selectOption("collector");
  await settle(page);
  const push = step("logins").locator("label.cv-check", { hasText: /Duo or another push factor/ });
  // The collector honours the tick: one login at a time across its slots.
  check("with the collector the push-factor tick is the person's own to set, off by default and with no note while off", !(await push.locator("input").isChecked()) && !(await push.locator("input").isDisabled()) && (await push.locator('[data-region="push-note"]').count()) === 0);
  await push.locator("input").check();
  await settle(page);
  const pushNote = await push.locator('[data-region="push-note"]').textContent().catch(() => "");
  check("ticked, the note says the collector logs in one device at a time, waits 90 seconds, and that a device can ask more than once", (await push.locator("input").isChecked()) && /one device at a time/.test(pushNote) && /90 seconds/.test(pushNote) && /more than one approval/.test(pushNote) && !/classic crawler/.test(pushNote), pushNote);
  const optionsNote = await step("options").locator('[data-region="options-classic-note"]').textContent();
  check("the note beside the options names only Also read from each device as the classic crawler's", /Also read from each device/.test(optionsNote) && /classic crawler/.test(optionsNote) && !/At once|Give up after|Retries|four devices at once/.test(optionsNote), optionsNote);
  const engineNote = page.locator('[data-region="discover-engine-note"]');
  const lists = async () => engineNote.locator("[data-engine-list]").evaluateAll((els) => els.map((e) => [e.dataset.engineList, e.getAttribute("aria-current")]));
  check("Advanced lists what both engines use, what only the collector uses and what only the classic crawler uses, the collector's marked", JSON.stringify(await lists()) === JSON.stringify([["both", null], ["collector", "true"], ["classic", null]]), JSON.stringify(await lists()));
  const both = await engineNote.locator('[data-engine-list="both"]').textContent();
  const classicOnly = await engineNote.locator('[data-engine-list="classic"]').textContent();
  check("the push-factor tick, At once, Give up after and Retries are listed for both engines, not the classic crawler alone", /push-factor tick/.test(both) && /At once, Give up after and Retries/.test(both) && !/push-factor tick|At once/.test(classicOnly), `${both} | ${classicOnly}`);
  check("and none of it says the collector works one device at a time or four at once", (await engineNote.count()) === 1 && !/one device at a time|four devices at once/.test(await engineNote.textContent()));
  check("ranges among the seeds and the dry run are listed for both engines, not the classic crawler alone", /Ranges among the seeds/.test(both) && /Dry run/.test(both) && !/Ranges among the seeds|Dry run/.test(classicOnly), `${both} | ${classicOnly}`);
  check("and the plan preview, which logs in, for the collector", /Preview the plan/.test(await engineNote.locator('[data-engine-list="collector"]').textContent()));
  const atOnce = step("options").locator("label", { hasText: "At once" });
  check("with the collector, At once, Give up after and Retries carry no classic tag and can be set", (await atOnce.locator("[data-engine-tag]").count()) === 0 && (await step("options").locator("label", { hasText: /^(At once|Give up after|Retries)/ }).locator("[data-engine-tag]").count()) === 0 && !(await atOnce.locator("select").isDisabled()));
  check("Also read from each device still carries the classic crawler's tag", (await step("options").locator('fieldset.cv-crawl-details > [data-engine-tag="classic"]').count()) === 1);
  // Probe address goes to the classic crawler alone: with the collector it
  // is off, tagged, and named in the list of what only the classic crawler uses.
  const probeAddress = step("seeds").locator('[data-field="discover-probe-address"]');
  // A locator given to `has` is looked for inside the label, so it names
  // the field alone, not the step the label is in.
  const probeLabel = step("seeds").locator("label", { has: page.locator('[data-field="discover-probe-address"]') });
  check("with the collector, Probe address is off and carries the classic crawler's tag", (await probeAddress.isDisabled()) && (await probeLabel.locator('[data-engine-tag="classic"]').count()) === 1 && /classic crawler/.test((await probeLabel.getAttribute("title")) ?? ""), (await probeLabel.textContent()) ?? "");
  check("and it is listed among what only the classic crawler uses", /Probe address/.test(classicOnly) && !/Probe address/.test(both), classicOnly);
  // More than 8 at once: nothing holds the collector to fewer, and the
  // form says nothing of a limit.
  await atOnce.locator("select").selectOption("16");
  await settle(page);
  const cap = step("options").locator('[data-region="at-once-cap"]');
  check("16 at once with the collector carries no note of a lower limit", (await atOnce.locator("select").inputValue()) === "16" && (await cap.count()) === 0 && !/at most 8/.test(await step("options").textContent()), await step("options").textContent());
  check("and the list of what both engines use says the collector takes up to 32 at once, with no lower limit for some devices", /takes up to 32 at once/.test(both) && !/at most 8/.test(both), both);
  await atOnce.locator("select").selectOption("2");
  await step("options").locator("label", { hasText: "Give up after" }).locator("select").selectOption("120");
  await step("options").locator("label", { hasText: "Retries" }).locator("select").selectOption("2");
  await settle(page);
  check("and says nothing at 2", (await cap.count()) === 0);
  await step("seeds").locator("label", { hasText: "Seed devices" }).locator("input").fill("192.0.2.10");
  await step("logins").locator("label", { hasText: "Username" }).first().locator("input").fill("reader");
  await step("logins").locator("label", { hasText: "Password" }).first().locator("input").fill("not-a-real-password");
  await settle(page);
  {
    const summary = (await form.locator(".cv-discover-run-summary").textContent()) ?? "";
    check("with a seed and a login typed, the run bar no longer asks for them", !/Type a seed/.test(summary) && /Ready to discover/.test(summary), summary);
    // The run bar says what the button beside it waits for: with a port
    // that is no port, Discover cannot be pressed and the bar says why,
    // never that the run is ready.
    const bar = () => form.locator(".cv-discover-run-summary").textContent();
    const go = form.locator(".cv-discover-run button", { hasText: /^Discover$/ });
    const loginPort = step("logins").locator("label", { hasText: /^Port/ }).locator("input");
    const portWas = await loginPort.inputValue();
    await loginPort.fill("70000");
    await settle(page);
    check("with a port that is no port, the run bar names the port and does not say the run is ready",
      (await go.isDisabled()) && /The port must be a number from 1 to 65535/.test((await bar()) ?? "") && !/Ready to discover/.test((await bar()) ?? ""), (await bar()) ?? "");
    await loginPort.fill(portWas);
    await settle(page);
    check("and with the port back it says ready again, the button with it", !(await go.isDisabled()) && /Ready to discover/.test((await bar()) ?? ""), (await bar()) ?? "");
  }
  const startsBefore = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection").length);
  await form.locator(".cv-discover-run button", { hasText: /^Discover$/ }).click();
  await settle(page);
  const sent = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection"));
  const paced = sent[sent.length - 1]?.args.input ?? null;
  check("Discover sends the collector the push factor, At once, Give up after and Retries", sent.length === startsBefore + 1 && paced?.secondFactor === true && paced?.atOnce === 2 && paced?.perHostTimeoutSecs === 120 && paced?.retries === 2, JSON.stringify(paced));
  // The stub sends no events: the run is let go, and the form put back as it was.
  await st(() => window.__cvStore.getState().setDiscoverRun(null));
  await push.locator("input").uncheck();
  await atOnce.locator("select").selectOption("4");
  await step("options").locator("label", { hasText: "Give up after" }).locator("select").selectOption("300");
  await step("options").locator("label", { hasText: "Retries" }).locator("select").selectOption("1");
  await step("seeds").locator("label", { hasText: "Seed devices" }).locator("input").fill("");
  await settle(page);

  // The collector's retries and pacing, under Advanced: off by default,
  // sent with a run as set, and kept with the project.
  const pace = adv.locator('[data-region="collector-pace"]');
  const paceField = (name) => pace.locator(`[data-field="pace-${name}"]`);
  check("Advanced holds the collector's retries and pacing, four controls under one legend",
    (await pace.count()) === 1 && /Retries and pacing/.test(await pace.locator("legend").textContent()) && (await pace.locator("select").count()) === 4);
  check("each at what a run did before: no retry of a timeout, no gaps, no pause",
    (await paceField("session-retries").inputValue()) === "0" && (await paceField("login-gap").inputValue()) === "0" && (await paceField("jump-gap").inputValue()) === "0" && (await paceField("command-pause").inputValue()) === "0");
  check("with the collector chosen they carry no engine tag", (await pace.locator("[data-engine-tag]").count()) === 0);
  check("the retry's help says a refused login is never sent again with the same credential",
    /never sent again with the same credential/.test((await pace.locator('label:has([data-field="pace-session-retries"])').getAttribute("title")) ?? ""));
  {
    // One choice for the computer, kept as a preference and not with the run.
    const wait = form.locator('[data-field="device-wait"]');
    check("a slow device is waited for half a minute unless another wait is chosen", (await wait.count()) === 1 && (await wait.inputValue()) === "30");
    await wait.selectOption("120");
    await settle(page);
    const kept = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "set_setting" && c.args?.key === "deviceWaitSecs").map((c) => c.args.value));
    check("the wait chosen is kept as this computer's", JSON.stringify(kept) === '["120"]' && (await wait.inputValue()) === "120", JSON.stringify(kept));
    await wait.selectOption("30");
    await settle(page);
    const back = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "set_setting" && c.args?.key === "deviceWaitSecs").map((c) => c.args.value));
    check("the usual wait is kept as nothing", back.length === 2 && back[1] === null, JSON.stringify(back));
    check("both engines are said to use it", /Wait for a slow device/.test(await engineNote.locator('[data-engine-list="both"]').textContent()));
  }
  check("the list of what only the collector uses names them", /Retries and pacing under Advanced/.test(await engineNote.locator('[data-engine-list="collector"]').textContent()));
  {
    const startsBefore = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection").length);
    await step("seeds").locator("label", { hasText: "Seed devices" }).locator("input").fill("192.0.2.10");
    await settle(page);
    await form.locator(".cv-discover-run button", { hasText: /^Discover$/ }).click();
    await settle(page);
    const sent = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection"));
    const plain = sent[sent.length - 1]?.args.input ?? {};
    check("left as they are, a run is sent none of them",
      sent.length === startsBefore + 1 && !("sessionRetries" in plain) && !("loginGapSecs" in plain) && !("jumpGapSecs" in plain) && !("commandPauseMs" in plain), JSON.stringify(plain));
    await st(() => window.__cvStore.getState().setDiscoverRun(null));
    await settle(page);
  }
  await paceField("session-retries").selectOption("2");
  await paceField("login-gap").selectOption("5");
  await paceField("jump-gap").selectOption("2");
  await paceField("command-pause").selectOption("250");
  await settle(page);
  check("the choices read as times", (await paceField("login-gap").locator("option:checked").textContent()) === "5 s" && (await paceField("command-pause").locator("option:checked").textContent()) === "250 ms");
  {
    await form.locator(".cv-discover-run button", { hasText: /^Discover$/ }).click();
    await settle(page);
    const sent = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection"));
    const set = sent[sent.length - 1]?.args.input ?? {};
    check("set, Discover sends the collector the retries, both gaps and the pause",
      set.sessionRetries === 2 && set.loginGapSecs === 5 && set.jumpGapSecs === 2 && set.commandPauseMs === 250 && set.atOnce === 4 && set.retries === 1, JSON.stringify(set));
    await st(() => window.__cvStore.getState().setDiscoverRun(null));
    await settle(page);
  }
  {
    // The login port can be emptied while a new one is typed, and a port
    // outside 1 to 65535 holds Discover back with a word saying why.
    const portBox = step("logins").locator("label", { hasText: /^Port/ }).locator("input");
    const discoverButton = form.locator(".cv-discover-run button", { hasText: /^Discover$/ });
    await portBox.click();
    await portBox.press("Control+a");
    await portBox.press("Backspace");
    await settle(page);
    check("the port field can be emptied", (await portBox.inputValue()) === "", await portBox.inputValue());
    check("and while it is empty Discover waits, saying the port is needed", (await discoverButton.isDisabled()) && (await step("logins").locator('[data-hint="port-problem"]').count()) === 1);
    await portBox.pressSequentially("8022");
    await settle(page);
    check("a port typed into the emptied field is that port", (await portBox.inputValue()) === "8022", await portBox.inputValue());
    const startsBefore = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection").length);
    await discoverButton.click();
    await settle(page);
    const sent = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection"));
    check("and Discover sends it", sent.length === startsBefore + 1 && sent[sent.length - 1]?.args.input?.port === 8022, JSON.stringify(sent[sent.length - 1]?.args.input?.port));
    await st(() => window.__cvStore.getState().setDiscoverRun(null));
    await settle(page);
    await portBox.fill("70000");
    await settle(page);
    check("a port above 65535 holds Discover back", (await discoverButton.isDisabled()) && /1 to 65535/.test(await step("logins").locator('[data-hint="port-problem"]').textContent().catch(() => "")));
    await portBox.fill("22");
    await settle(page);
    check("and 22 lets it go again", !(await discoverButton.isDisabled()) && (await step("logins").locator('[data-hint="port-problem"]').count()) === 0);
    // Dry run, pressed with Advanced open, brings its result into sight
    // rather than leaving it far below.
    await adv.locator("button", { hasText: /^Dry run$/ }).scrollIntoViewIfNeeded();
    await adv.locator("button", { hasText: /^Dry run$/ }).click();
    await settle(page);
    const dry = page.locator('section.cv-dry-run');
    await dry.waitFor();
    await page.waitForTimeout(400);
    const seen = await dry.evaluate((el) => {
      const r = el.getBoundingClientRect();
      let s = el.parentElement;
      while (s && !["auto", "scroll"].includes(getComputedStyle(s).overflowY)) s = s.parentElement;
      const v = s ? s.getBoundingClientRect() : { top: 0, bottom: innerHeight };
      return { top: Math.round(r.top), viewTop: Math.round(v.top), viewBottom: Math.round(v.bottom), inSight: r.top >= v.top - 1 && r.top < v.bottom - 20 };
    });
    check("Dry run's result is scrolled into sight", seen.inSight, JSON.stringify(seen));
    await dry.locator('button[aria-label="Close the dry run"]').click();
    await settle(page);
  }
  {
    const kept = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "set_setting" && c.args.key === "scanPace").pop()?.args.value ?? null);
    const read = kept ? JSON.parse(kept) : {};
    check("and they are kept with the scan's settings, as numbers alone",
      read.sessionRetries === 2 && read.loginGapSecs === 5 && read.jumpGapSecs === 2 && read.commandPauseMs === 250 && read.concurrency === 4 && Object.values(read).every((v) => typeof v === "number"), String(kept));
  }
  {
    // A run collected again from the timeline is sent them too.
    const { held, input: fromAgain } = await collectAgainTyped();
    check("a run collected again carries the same retries and pacing",
      held && fromAgain?.targets === "192.0.2.20" && fromAgain.sessionRetries === 2 && fromAgain.loginGapSecs === 5 && fromAgain.jumpGapSecs === 2 && fromAgain.commandPauseMs === 250, JSON.stringify(fromAgain));
  }
  for (const name of ["session-retries", "login-gap", "jump-gap", "command-pause"]) await paceField(name).selectOption("0");
  await step("seeds").locator("label", { hasText: "Seed devices" }).locator("input").fill("");
  await settle(page);
  check("put back, nothing of the pace is kept", await page.evaluate(() => { const w = window.__calls.filter((c) => c.cmd === "set_setting" && c.args.key === "scanPace").pop(); return w !== undefined && (w.args.value === null || w.args.value === undefined); }));

  await engine.selectOption("classic");
  await settle(page);
  check("with the classic crawler the push-factor tick is the operator's own", !(await push.locator("input").isDisabled()) && (await push.locator("input").isChecked()) === false);
  check("the engine note is still there, the classic crawler's list marked", JSON.stringify(await lists()) === JSON.stringify([["both", null], ["collector", null], ["classic", "true"]]), JSON.stringify(await lists()));
  check("and no classic tag shows where it applies", (await step("options").locator('[data-engine-tag]').count()) === 0);
  check("with the classic crawler, Probe address can be set and carries no tag", !(await probeAddress.isDisabled()) && (await probeLabel.locator("[data-engine-tag]").count()) === 0 && (await probeLabel.getAttribute("title")) === null);
  await engine.selectOption("collector");
  await settle(page);
}

// ------------------------------------------------------------- the dry run under the collector

{
  const dry = adv.locator('button[data-region="dry-run"]');
  await step("logins").locator("label", { hasText: "Username" }).first().locator("input").fill("");
  await step("logins").locator("label", { hasText: "Password" }).first().locator("input").fill("");
  await settle(page);
  check("with no seed the dry run waits for one", await dry.isDisabled());
  await step("seeds").locator("label", { hasText: "Seed devices" }).locator("input").fill("192.0.2.10, 198.51.100.0/29, 10.0.0.0/8");
  await settle(page);
  check("under the collector, the dry run can be pressed", !(await dry.isDisabled()));
  const startsBefore = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection").length);
  await dry.click();
  await settle(page);
  const panel = page.locator('section.cv-dry-run[data-engine="collector"]');
  check("it describes the collector's run", (await panel.count()) === 1, String(await page.locator("section.cv-dry-run").count()));
  const items = await panel.locator("li[data-kind]").evaluateAll((els) => els.map((e) => [e.dataset.kind, e.textContent]));
  check("the address with its logins, the typed one first", items[0]?.[0] === "address" && /would be dialled with no login given/.test(items[0][1]), JSON.stringify(items[0]));
  check("the range swept whole on the login port", items[1]?.[0] === "range" && /all 6 addresses would be checked on the login port first/.test(items[1][1]), JSON.stringify(items[1]));
  check("a range larger than a /20 refused, as the collector refuses the run", items[2]?.[0] === "invalid" && /larger than a \/20/.test(items[2][1]) && /refuses the run/.test(items[2][1]), JSON.stringify(items[2]));
  check("no command list: each device's catalog names its commands", (await panel.locator(".cv-dry-run-commands").count()) === 0 && /catalog/.test(await panel.locator('[data-region="dry-run-commands-note"]').textContent()));
  check("and its pace", /4 at once/.test(await panel.textContent()));
  check("nothing was sent for the dry run", (await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection").length)) === startsBefore);
  const preview = panel.locator('button[data-region="preview-plan"]');
  check("the preview that logs in is offered apart, and waits for a login", (await preview.count()) === 1 && (await preview.isDisabled()) && /Logs in to each seed/.test(await panel.textContent()));
  await step("logins").locator("label", { hasText: "Username" }).first().locator("input").fill("reader");
  await step("logins").locator("label", { hasText: "Password" }).first().locator("input").fill("not-a-real-password");
  // A ticked subnet's Scan box: a real run sweeps it and logs in to what answers; a preview does not.
  await page.locator('input[aria-label="Stay inside these subnets 1"]').fill("192.0.2.0/24");
  await settle(page);
  await page.locator('input[aria-label="Scan 192.0.2.0/24"]').check();
  await settle(page);
  await preview.click();
  await settle(page);
  const sent = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection"));
  const input = sent[sent.length - 1]?.args.input ?? null;
  check("Preview the plan starts a collection that only plans", sent.length === startsBefore + 1 && input?.planOnly === true && input?.targets === "192.0.2.10, 198.51.100.0/29, 10.0.0.0/8", JSON.stringify(input));
  check("and logs in to the seeds alone: a ticked subnet is not swept for it", !(input?.scanSubnets?.length), JSON.stringify(input?.scanSubnets));
  check("which the run in the store knows is a preview", (await st(() => window.__cvStore.getState().discoverRun?.planOnly)) === true);
  await st(() => window.__cvStore.getState().setDiscoverRun(null));
  await page.locator('input[aria-label="Scan 192.0.2.0/24"]').uncheck();
  await page.locator('input[aria-label="Stay inside these subnets 1"]').fill("");
  await step("seeds").locator("label", { hasText: "Seed devices" }).locator("input").fill("");
  await step("logins").locator("label", { hasText: "Username" }).first().locator("input").fill("");
  await step("logins").locator("label", { hasText: "Password" }).first().locator("input").fill("");
  await settle(page);
}


// What used to open the Collect tab opens Discover devices with Advanced unfolded.
await adv.locator("summary").click();
await settle(page);
check("folded again", (await adv.evaluate((el) => el.open)) === false);
await page.locator('.cv-panel button[role="tab"]', { hasText: "Ping sweep" }).click();
await settle(page);
check("Ping sweep is Discover's second tab", (await st(() => window.__cvStore.getState().dockTab)) === "discover" && (await page.locator(".cv-discover-form").count()) > 0);
await st(() => window.__cvStore.getState().requestPanelTab("collect"));
await settle(page);
check("asking for Collect lands on Discover devices", (await st(() => window.__cvStore.getState().dockTab)) === "crawl");
check("with Advanced unfolded", (await adv.evaluate((el) => el.open)) === true && (await adv.locator('[data-region="collect"]').count()) === 1);
check("and the rail still says Discover", (await page.locator(".cv-nav-item.is-current").innerText()) === "Discover");

// The tall dock and the folded state hold across the dock's other tabs.
await page.locator('.cv-panel button[role="tab"]', { hasText: "Monitored objects" }).click();
await settle(page);
await page.locator('.cv-panel button[role="tab"]', { hasText: "Discover devices" }).click();
await settle(page);
check("Advanced stays as it was left across a tab change", (await adv.evaluate((el) => el.open)) === true);

// ------------------------------------------------------------- a message that sends the person here, with the way

// With no run kept, Path-Trace and Where is have nothing to read. Each says
// to run Discover devices first and offers the button that opens it; the
// first used to name a tick the default engine switches off.
for (const [tabName, says] of [["Path-Trace", /Run Discover devices first/], ["Where is", /Crawl a network first/]]) {
  await page.locator('.cv-panel button[role="tab"]', { hasText: tabName }).click();
  await settle(page);
  const open = page.locator('.cv-panel [data-action="open-discover"]');
  const said = (await open.locator("xpath=..").innerText().catch(() => "")) ?? "";
  check(`${tabName}, with no run kept, says to run Discover devices first`, says.test(said) && !/with .Routing table. ticked first/.test(said), said);
  check("and offers the way there", (await open.count()) === 1 && (await open.innerText().catch(() => "")).trim() === "Open Discover devices");
  await open.click();
  await settle(page);
  check("which opens Discover devices", (await st(() => window.__cvStore.getState().dockTab)) === "crawl" && (await form.count()) === 1);
}

// ------------------------------------------------------------- older SSH algorithms, with the collector

const reopen = async () => {
  await page.reload({ waitUntil: "networkidle" });
  await settle(page);
  await page.locator(".cv-project-open").first().click();
  await settle(page);
  await page.locator(".cv-nav-item", { hasText: /^Discover$/ }).click();
  await settle(page);
};
const openDiscover = async () => {
  await reopen();
  if (!(await page.locator("details.cv-discover-advanced").evaluate((el) => el.open))) await page.locator("details.cv-discover-advanced summary").click();
  await settle(page);
};
const lastStart = () => page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection").pop()?.args.input ?? null);

await openDiscover();
{
  const legacy = page.locator('[data-region="legacy-ssh"]');
  check("as shipped, a field names the devices offered the older SSH algorithms",
    (await legacy.count()) === 1 && /Offer the older SSH algorithms at once to these devices/.test(await legacy.textContent()), await legacy.textContent().catch(() => ""));
  const said = (await legacy.textContent().catch(() => "")) ?? "";
  check("empty by default", (await legacy.locator("input").inputValue()) === "");
  check("it says a device that agrees on nothing newer is connected to again with the older ones, and that its log says so",
    /agrees on none of the newer SSH algorithms is connected to again with the older ones, and its log says so/.test(said), said);
  check("and that an address named is offered them at once, saving the first refused connection",
    /An address named here is offered the older ones at once, which saves that first refused connection/.test(said), said);
  check("it no longer says the older ones are never chosen without the list", !/never picks them by itself/.test(said) && !/only to the addresses named here/.test(said), said);
  check("it says nothing of a session engine: there is one, and nothing to tell apart", (await legacy.locator('[data-hint="legacy-ssh-switch"]').count()) === 0 && !/session engine/i.test(said), said);
  check("and says the tick below can forbid the second connection", /unless the tick below forbids it/.test(said), said);
  const forbid = page.locator('[data-region="forbid-older-ssh"]');
  check("beside it, a tick forbids a second connection with the older algorithms, off by default",
    (await forbid.count()) === 1 && /Never connect a second time with the older SSH algorithms/.test(await forbid.textContent()) && !(await forbid.locator("input").isChecked()), await forbid.textContent().catch(() => ""));
  check("its title says what it does, and that a device named is still offered them",
    /is not connected to a second time with the older ones/.test((await forbid.getAttribute("title")) ?? "") && /still offered them at once/.test((await forbid.getAttribute("title")) ?? ""), (await forbid.getAttribute("title")) ?? "");
  await legacy.locator("input").fill("192.0.2.12, 192.0.2.13");
  check("it takes addresses", (await legacy.locator("input").inputValue()) === "192.0.2.12, 192.0.2.13");
  await step("seeds").locator("label", { hasText: "Seed devices" }).locator("input").fill("192.0.2.10");
  await step("logins").locator("label", { hasText: "Username" }).first().locator("input").fill("reader");
  await step("logins").locator("label", { hasText: "Password" }).first().locator("input").fill("not-a-real-password");
  await settle(page);
  const before = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection").length);
  await form.locator(".cv-discover-run button", { hasText: /^Discover$/ }).click();
  await settle(page);
  const after = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection").length);
  const input = await lastStart();
  check("Discover sends the addresses named, and no run engine or jump server",
    after === before + 1 && JSON.stringify(input?.legacySshHosts) === JSON.stringify(["192.0.2.12", "192.0.2.13"]) && !("sessionEngineOverride" in (input ?? {})) && !("jumpServer" in (input ?? {})), JSON.stringify(input));
  check("and, the tick left alone, that the second connection is not forbidden", input?.forbidOlderSsh === false, JSON.stringify(input?.forbidOlderSsh));
  await st(() => window.__cvStore.getState().setDiscoverRun(null));
  await settle(page);
  await forbid.locator("input").check();
  await settle(page);
  check("ticked, it is kept with the scan's settings", await page.evaluate(() => window.__calls.some((c) => c.cmd === "set_setting" && c.args.key === "scanForbidOlderSsh" && c.args.value === "true")));
  const again = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection").length);
  await form.locator(".cv-discover-run button", { hasText: /^Discover$/ }).click();
  await settle(page);
  const forbidden = await lastStart();
  check("and Discover sends it with the run, the addresses named still named",
    (await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection").length)) === again + 1 && forbidden?.forbidOlderSsh === true && JSON.stringify(forbidden?.legacySshHosts) === JSON.stringify(["192.0.2.12", "192.0.2.13"]), JSON.stringify(forbidden));
  await st(() => window.__cvStore.getState().setDiscoverRun(null));
  await settle(page);
  // A run collected again goes through the same collector, so the tick
  // and the addresses hold for it too, beside the ones it was sent before.
  {
    const { held, input: fromAgain } = await collectAgainTyped({ legacySshHosts: ["192.0.2.40"] });
    check("a run collected again carries the tick and the addresses as well, after its own", held && fromAgain?.forbidOlderSsh === true && JSON.stringify(fromAgain?.legacySshHosts) === JSON.stringify(["192.0.2.40", "192.0.2.12", "192.0.2.13"]), JSON.stringify(fromAgain));
  }
  await forbid.locator("input").uncheck();
  await settle(page);
  check("unticked, nothing of it is kept", await page.evaluate(() => { const w = window.__calls.filter((c) => c.cmd === "set_setting" && c.args.key === "scanForbidOlderSsh").pop(); return w !== undefined && (w.args.value === null || w.args.value === undefined); }));
  await page.locator('[data-field="discover-engine"]').selectOption("classic");
  await settle(page);
  check("and neither is shown for the classic crawler", (await page.locator('[data-region="legacy-ssh"]').count()) === 0 && (await page.locator('[data-region="forbid-older-ssh"]').count()) === 0);
  await page.locator('[data-field="discover-engine"]').selectOption("collector");
  await settle(page);
}

// ------------------------------------------------------------- a jump server

// Offered with the collector, off until ticked, its login a saved one of
// its own; sent with a run, beside the addresses offered the older SSH
// algorithms, which may be separated by spaces as well as commas.
await openDiscover();
{
  const legacy = page.locator('[data-region="legacy-ssh"]');
  await legacy.locator("input").fill("192.0.2.12 192.0.2.13");
  await step("seeds").locator("label", { hasText: "Seed devices" }).locator("input").fill("192.0.2.10");
  await step("logins").locator("label", { hasText: "Username" }).first().locator("input").fill("reader");
  await step("logins").locator("label", { hasText: "Password" }).first().locator("input").fill("not-a-real-password");
  await settle(page);
  const jumpRegion = page.locator('[data-region="jump-server"]');
  check("a jump server is offered, off by default", (await jumpRegion.count()) === 1 && !(await jumpRegion.locator('input[type="checkbox"]').isChecked()));
  await st(() => localStorage.setItem("harness.jumpLogin", "on"));
  await jumpRegion.locator('input[type="checkbox"]').check();
  await settle(page);
  const discoverButton = form.locator(".cv-discover-run button", { hasText: /^Discover$/ });
  check("ticked with no address and no login, Discover waits and says what is missing", (await discoverButton.isDisabled()) && (await jumpRegion.locator('[data-hint="jump-incomplete"]').count()) === 1);
  await jumpRegion.locator("label", { hasText: /^Jump server/ }).locator("input").fill("192.0.2.5");
  await jumpRegion.locator("label", { hasText: "Devices reached through it" }).locator("input").fill("198.51.100.0/24");
  await settle(page);
  check("with an address but still no login of its own, Discover still waits", await discoverButton.isDisabled());
  check("it says nothing is typed on it and each device's own key is checked", /Nothing is typed on the jump server/.test(await jumpRegion.textContent()) && /own host key is checked/.test(await jumpRegion.textContent()));
  check("and nothing of a session engine: there is one", !/session engine/i.test(await jumpRegion.textContent()), await jumpRegion.textContent());
  check("its login is chosen from the saved logins, apart from the devices'", (await jumpRegion.locator("select").count()) === 1);
  await jumpRegion.locator("select").selectOption("cred-ssh-jump");
  await settle(page);
  check("with its login chosen, Discover can start and the hint is gone", !(await discoverButton.isDisabled()) && (await jumpRegion.locator('[data-hint="jump-incomplete"]').count()) === 0);
  const before = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection").length);
  await form.locator(".cv-discover-run button", { hasText: /^Discover$/ }).click();
  await settle(page);
  const starts = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection"));
  const input = starts[starts.length - 1]?.args.input ?? null;
  check("Discover sends its collection, naming no session engine", starts.length === before + 1 && input?.planOnly === false && !("sessionEngineOverride" in (input ?? {})) && !("sessionShadow" in (input ?? {})), JSON.stringify(input));
  check("and the jump server: its address, port and reach, its login by id only", input?.jumpServer?.host === "192.0.2.5" && input?.jumpServer?.port === 22 && input?.jumpServer?.reach === "198.51.100.0/24" && input?.jumpServer?.credentialId === "cred-ssh-jump" && !("password" in (input?.jumpServer ?? {})), JSON.stringify(input?.jumpServer));
  check("and the addresses allowed the older SSH algorithms", JSON.stringify(input?.legacySshHosts) === JSON.stringify(["192.0.2.12", "192.0.2.13"]), JSON.stringify(input?.legacySshHosts));
}
await st(() => localStorage.removeItem("harness.jumpLogin"));
await openDiscover();
check("opened again, the older SSH field and the jump server are still offered", (await page.locator('[data-region="legacy-ssh"]').count()) === 1 && (await page.locator('[data-region="jump-server"]').count()) === 1);

// ------------------------------------------------------------- the pace a project kept

// A project whose runs were paced opens with that pace, at once, Give up
// after and Retries included.
await st(() => localStorage.setItem("harness.scanPace", JSON.stringify({ concurrency: 8, perHostTimeoutSecs: 600, retries: 3, sessionRetries: 1, loginGapSecs: 10, jumpGapSecs: 5, commandPauseMs: 500 })));
await openDiscover();
{
  const pace = page.locator('[data-region="collector-pace"]');
  const value = (name) => pace.locator(`[data-field="pace-${name}"]`).inputValue();
  check("a kept pace comes back in Advanced",
    (await value("session-retries")) === "1" && (await value("login-gap")) === "10" && (await value("jump-gap")) === "5" && (await value("command-pause")) === "500",
    JSON.stringify([await value("session-retries"), await value("login-gap"), await value("jump-gap"), await value("command-pause")]));
  check("and in the run's options above",
    (await step("options").locator("label", { hasText: "At once" }).locator("select").inputValue()) === "8"
    && (await step("options").locator("label", { hasText: "Give up after" }).locator("select").inputValue()) === "600"
    && (await step("options").locator("label", { hasText: "Retries" }).locator("select").inputValue()) === "3");
}
await st(() => localStorage.removeItem("harness.scanPace"));

// ------------------------------------------------------------- the subnets a crawl stays inside, and the public ranges among them

// A range remembered from an earlier scan is kept as it was, public or
// not, and its row says what listing it does.
await st(() => localStorage.setItem("harness.scanSubnets", "10.20.0.0/24,203.0.113.0/24"));
await reopen();
{
  const rows = step("seeds").locator(".cv-subnets .cv-subnet-row");
  const values = () => rows.locator("input.cv-input").evaluateAll((els) => els.map((e) => e.value));
  const noteOf = async (i) => ((await rows.nth(i).locator('[data-note="subnet"]').count()) ? (await rows.nth(i).locator('[data-note="subnet"]').textContent()) : null);
  check("a remembered scan's subnets are all restored, the public one included", JSON.stringify(await values()) === JSON.stringify(["10.20.0.0/24", "203.0.113.0/24"]), JSON.stringify(await values()));
  check("the private row carries no note", (await noteOf(0)) === null, String(await noteOf(0)));
  check("the public row says a neighbour there is logged in to only because it is listed, and a scan's answer is not", /Public range: a neighbour here is logged in to only because it is listed\. An address that only answered a scan of it is not/.test((await noteOf(1)) ?? ""), String(await noteOf(1)));
  check("and is not marked as a mistake", (await rows.nth(1).locator(".cv-subnet-problem").count()) === 0 && (await rows.nth(1).locator("input.is-bad").count()) === 0);
}
await st(() => localStorage.removeItem("harness.scanSubnets"));
await reopen();
{
  // The project gains an edge firewall with a private inside and public WAN ports.
  await st((node) => window.__cvStore.setState((s) => ({ doc: { ...s.doc, pages: s.doc.pages.map((p, i) => (i === 0 ? { ...p, nodes: [...p.nodes, node] } : p)) } })), edgeFirewall);
  await settle(page);
  const rows = step("seeds").locator(".cv-subnets .cv-subnet-row");
  const values = () => rows.locator("input.cv-input").evaluateAll((els) => els.map((e) => e.value).filter(Boolean));
  await step("seeds").locator("button.cv-fill-from-project").click();
  await settle(page);
  check("Fill from this project puts the firewall in the seeds", /10\.20\.0\.1/.test(await step("seeds").locator("label", { hasText: "Seed devices" }).locator("input").inputValue()));
  check("and only its private subnet in the limits", JSON.stringify(await values()) === JSON.stringify(["10.20.0.0/24"]), JSON.stringify(await values()));
  const status = (await st(() => window.__cvStore.getState().statusMessage)) ?? "";
  check("it says how many public ranges it left out, which, and that one can be typed",
    /Left out 2 public ranges \(198\.51\.100\.0\/22, 203\.0\.113\.0\/24\)/.test(status) && /type one under Stay inside these subnets/.test(status), status);
  check("with no note under a private row", (await step("seeds").locator('.cv-subnets [data-note="subnet"]').count()) === 0);
  // One typed by hand stays, valid, with the note.
  await step("seeds").locator(".cv-subnets button", { hasText: /^Add subnet$/ }).click();
  await rows.last().locator("input.cv-input").fill("203.0.113.0/24");
  await settle(page);
  check("a public range typed by hand is kept", JSON.stringify(await values()) === JSON.stringify(["10.20.0.0/24", "203.0.113.0/24"]), JSON.stringify(await values()));
  check("valid, and saying devices there are logged in to only because it is listed",
    (await rows.last().locator(".cv-subnet-problem").count()) === 0 && /only because it is listed/.test(await rows.last().locator('[data-note="subnet"]').textContent().catch(() => "")));
  await step("seeds").locator("button.cv-fill-from-project").click();
  await settle(page);
  const again = (await st(() => window.__cvStore.getState().statusMessage)) ?? "";
  check("filling again leaves it there and reports only the range still left out",
    JSON.stringify(await values()) === JSON.stringify(["10.20.0.0/24", "203.0.113.0/24"]) && /Left out 1 public range \(198\.51\.100\.0\/22\)/.test(again), again);
  check("the first fill counted what went in, and the second says nothing new did rather than counting the project again",
    /^Filled in \d+ seeds? and 1 subnet from this project\./.test(status) && /^Nothing new to fill in: /.test(again) && !/Filled in/.test(again), `${status} | ${again}`);
}

// ------------------------------------------------------------- a login kept in a locked vault

await st(() => localStorage.setItem("harness.vault", "locked"));
await reopen();
{
  await st(() => window.__cvStore.getState().rememberCredential("ssh", "cred-site"));
  await step("seeds").locator("label", { hasText: "Seed devices" }).locator("input").fill("192.0.2.10");
  await settle(page);
  await step("logins").locator(".cv-cred-project input").check();
  await settle(page);
  const bar = () => form.locator(".cv-discover-run-summary").textContent();
  const go = form.locator(".cv-discover-run button", { hasText: /^Discover$/ });
  check("with the login in a locked vault, the bar names the vault and Discover waits",
    (await go.isDisabled()) && /The vault holding this project’s saved logins is locked/.test((await bar()) ?? "") && !/Ready to discover/.test((await bar()) ?? ""), (await bar()) ?? "");
  const unlock = step("logins").locator('[data-action="unlock-vault"]').first();
  const near = await page.evaluate(() => {
    const tick = document.querySelector('.cv-step[data-step="logins"] .cv-cred-project').getBoundingClientRect();
    const button = document.querySelector('.cv-step[data-step="logins"] [data-action="unlock-vault"]')?.getBoundingClientRect();
    return button ? Math.round(button.top - tick.bottom) : null;
  });
  check("with the way to open it beside the saved login", near !== null && near < 60, String(near));
  await unlock.click();
  await step("logins").locator('input[type="password"][autocomplete="current-password"]').first().fill("an-example-passphrase");
  await step("logins").locator("button", { hasText: /^Unlock and use the saved login$/ }).click();
  await settle(page);
  check("once it is open the bar is ready, the saved login still chosen",
    !(await go.isDisabled()) && /Ready to discover/.test((await bar()) ?? "") && (await step("logins").locator(".cv-cred-project input").isChecked()) && (await step("logins").locator('[data-action="unlock-vault"]').count()) === 0, (await bar()) ?? "");
}
// A typed login is enough by itself: what the project keeps in the locked
// vault is left out, which the bar says before the run and goes on saying of
// it, and nothing of it is sent.
for (const engine of ["collector", "classic"]) {
  await st(() => { localStorage.setItem("harness.vault", "locked"); localStorage.setItem("harness.vaultKind", "ssh"); });
  await reopen();
  await st(() => window.__cvStore.getState().rememberCredential("ssh", "cred-site"));
  await step("seeds").locator("label", { hasText: "Seed devices" }).locator("input").fill("192.0.2.10");
  await step("logins").locator("label", { hasText: "Username" }).first().locator("input").fill("reader");
  await step("logins").locator("label", { hasText: "Password" }).first().locator("input").fill("not-a-real-password");
  await form.locator('[data-step="advanced"] > summary').click();
  await form.locator('[data-field="discover-engine"]').selectOption(engine);
  await settle(page);
  const line = async () => (await form.locator(".cv-discover-run-summary").textContent()) ?? "";
  const note = async () => (await form.locator('[data-hint="run-kept-left-out"]').textContent().catch(() => "")) ?? "";
  const go = form.locator(".cv-discover-run button", { hasText: /^Discover$/ });
  check(`${engine}: a typed login starts a run with the vault locked, and the kept login left out is said beforehand`,
    !(await go.isDisabled()) && /Ready to discover/.test(await line()) && /only the login typed is offered, and the login this project keeps is left out/.test(await note()), `${await line()} | ${await note()}`);
  await form.locator('[data-region="dry-run"]').click();
  await settle(page);
  const plan = form.locator('[data-region="dry-run-logins-note"]');
  const dry = `${await plan.textContent().catch(() => "")} ${await form.locator(".cv-dry-run").textContent().catch(() => "")}`;
  check(`${engine}: the dry run says so too and lists only what is typed`, /the login this project keeps is left out/.test(dry) && /reader \(typed above\)/.test(dry) && !/Site login/.test(dry), dry.slice(0, 400));
  const command = engine === "collector" ? "start_collection" : "start_crawl";
  const earlier = (await st((c) => window.__calls.filter((x) => x.cmd === c).length, command));
  await go.click();
  await settle(page);
  const sent = await st((c) => window.__calls.filter((x) => x.cmd === c).map((x) => x.args), command);
  check(`${engine}: Discover sends it with the login typed and no saved one chosen`, sent.length === earlier + 1 && sent.at(-1).credentials?.username === "reader" && !sent.at(-1).input.credentialId, JSON.stringify(sent.at(-1)).slice(0, 300));
  check(`${engine}: and the bar says of the run that the kept login was left out`, /the login this project keeps was left out of it/.test(await note()), await note());
}
// The project's own SNMP login is one of those left out; one chosen in an
// SNMP row is a login the run was given, and waits for the vault.
await st(() => { localStorage.setItem("harness.vault", "locked"); localStorage.setItem("harness.vaultKind", "snmp"); });
await reopen();
{
  await st(() => window.__cvStore.setState((s) => ({ doc: { ...s.doc, credentialDefaults: { snmp: ["cred-site"] } } })));
  await step("seeds").locator("label", { hasText: "Seed devices" }).locator("input").fill("192.0.2.10");
  await step("logins").locator("label", { hasText: "Username" }).first().locator("input").fill("reader");
  await step("logins").locator("label", { hasText: "Password" }).first().locator("input").fill("not-a-real-password");
  await settle(page);
  const bar = async () => (await form.locator(".cv-discover-run-summary").textContent()) ?? "";
  const go = form.locator(".cv-discover-run button", { hasText: /^Discover$/ });
  const snmp = form.locator("details.cv-snmp").first();
  if (await snmp.evaluate((el) => el.open)) await snmp.locator("summary").first().click();
  await settle(page);
  check("with SNMP not asked for, a typed login is enough while the vault is locked", !(await go.isDisabled()) && /Ready to discover/.test(await bar()), await bar());
  await snmp.locator("summary").first().click();
  await settle(page);
  check("with SNMP asked for, the project's own SNMP login is left out of the run and that said",
    !(await go.isDisabled()) && /Ready to discover/.test(await bar()) && /the login this project keeps is left out/.test((await form.locator('[data-hint="run-kept-left-out"]').textContent().catch(() => "")) ?? ""), await bar());
}
await st(() => { localStorage.removeItem("harness.vault"); localStorage.removeItem("harness.vaultKind"); });

// --------------------------------------------- logins kept to chosen devices

// The tick says how many logins the run tries. Those marked Only where
// chosen are not among them, and the form says so.
for (const marked of [true, false]) {
  await st((on) => {
    localStorage.setItem("harness.vault", "open");
    const login = (id, label) => ({ id, label, kind: "ssh", username: id, detail: "", hasSecondSecret: false, onlyWhereChosen: on });
    localStorage.setItem("harness.logins", JSON.stringify([login("cred-site", "Site login"), login("cred-two", "Second login"), login("cred-three", "Third login")]));
  }, marked);
  await reopen();
  await st(() => window.__cvStore.getState().rememberCredential("ssh", "cred-site"));
  await step("seeds").locator("label", { hasText: "Seed devices" }).locator("input").fill("192.0.2.10");
  await form.locator('[data-step="advanced"] > summary').click();
  await settle(page);
  const said = await step("logins").locator(".cv-cred-project").first().textContent();
  const held = (await step("logins").locator('[data-hint="logins-held"]').first().textContent({ timeout: 1000 }).catch(() => "")) ?? "";
  await step("logins").locator(".cv-cred-project input").first().check();
  await form.locator('[data-region="dry-run"]').click();
  await settle(page);
  const dry = (await form.locator(".cv-dry-run").textContent().catch(() => "")) ?? "";
  if (marked) {
    check("with the others kept to chosen devices, the tick promises the first login alone", /Start with this project.s saved login — Site login/.test(said), said);
    check("and the form says the other two are not tried, and where that is changed", /2 other saved logins are marked Only where chosen, so they are not tried\. Change that in Settings/.test(held), held);
    check("and the dry run lists the first alone", /Site login/.test(dry) && !/Second login|Third login/.test(dry), dry.slice(0, 400));
  } else {
    check("unmarked, the tick counts all three and nothing is said to be left out", /Use all 3 of this project.s saved logins — starting with Site login/.test(said) && held === "", `${said} | ${held}`);
    check("and the dry run lists the others", /Second login/.test(dry) && /Third login/.test(dry), dry.slice(0, 400));
  }
}
await st(() => { localStorage.removeItem("harness.vault"); localStorage.removeItem("harness.logins"); });

// ------------------------------------------------------------- back on the tab after a run

{
  await reopen();
  await step("seeds").locator("label", { hasText: "Seed devices" }).locator("input").fill("192.0.2.10");
  await step("logins").locator("label", { hasText: "Username" }).first().locator("input").fill("reader");
  await step("logins").locator("label", { hasText: "Password" }).first().locator("input").fill("not-a-real-password");
  await st(() => window.__cvStore.getState().setPendingCrawlResult({ devices: [], notVisited: [], label: "Collected 7 devices, 0 failed." }));
  await settle(page);
  const needs = form.locator('[data-hint="run-needs"]');
  const said = form.locator(".cv-discover-run-summary");
  check("with a seed and a login the bar says how the run ended and asks for nothing", /Collected 7 devices/.test((await said.textContent()) ?? "") && (await needs.count()) === 0);
  await page.locator(".cv-nav-item", { hasText: /^Diagram$/ }).click();
  await settle(page);
  await page.locator(".cv-nav-item", { hasText: /^Discover$/ }).click();
  await settle(page);
  check("back after a look at the diagram, the typed login gone, the bar still says how the run ended and names the login the button waits for",
    /Collected 7 devices/.test((await said.textContent()) ?? "") && /a login, then Discover/.test((await needs.textContent().catch(() => "")) ?? "") && (await form.locator(".cv-discover-run button", { hasText: /^Discover$/ }).isDisabled()),
    `${await said.textContent()} | ${await needs.textContent().catch(() => "none")}`);
}

await browser.close();
if (failures) {
  console.log(`\n${failures} check(s) failed`);
  process.exit(1);
}
console.log("\nall discover-mode checks passed");
