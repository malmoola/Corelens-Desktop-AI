// A device's own SSH and telnet port, from the inspector's field to every
// login that is about it, against a stubbed backend that records what the
// page sends: the field says 22 while the device keeps none, is typed in a
// key at a time and written only where the port is another; SSH, telnet, the external client, Get
// device info and a session through a neighbour dial it, and an ended
// session opened again dials the port the device keeps by then; Backups has
// two devices on one address as two, each with its port; Diagnose is
// started on a project saved with the port; and a change's approval card
// shows the port with the address.
// Invented names and documentation-range addresses only.
import { chromium, settle, until } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const device = (id, label, address, x, over = {}) => ({
  id, type: "device", position: { x, y: 200 },
  data: {
    label, hostname: label, deviceType: "access-switch", tags: [],
    addresses: [{ id: `${id}-a`, label: "Mgmt", address, isPrimary: true }],
    locked: false, maintenance: false, showDetails: true, ...over,
  },
});

const project = {
  meta: { id: "p1", name: "Ports", customer: "", site: "", ticket: "", engineer: "", description: "", createdAt: NOW, updatedAt: NOW, archived: false },
  documentVersion: 1,
  document: {
    // Two boxes behind one address, and a third device linked to the second.
    nodes: [
      device("a", "EDGE-A", "192.0.2.1", 100),
      device("b", "EDGE-B", "192.0.2.1", 420, { sshPort: 2202, telnetPort: 2323 }),
      device("c", "INNER-C", "192.0.2.3", 740),
    ],
    edges: [{ id: "e1", source: "b", target: "c", data: { healthRule: { type: "manual" }, label: "" } }],
    probes: [], canvas: {}, credentialDefaults: { ssh: "cred-1" },
  },
};

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1700, height: 1200 } });
await page.addInitScript(({ p }) => {
  const listeners = {}, callbacks = {};
  let next = 1, sessions = 0;
  window.__calls = [];
  window.__runPorts = {};
  window.__say = (event, payload) => {
    for (const l of listeners[event] ?? []) callbacks[l.handler]?.({ event, id: l.eventId, payload });
  };
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback(cb) { const id = next++; callbacks[id] = cb; return id; },
    invoke(cmd, args = {}) {
      if (cmd === "plugin:event|listen") {
        const eventId = next++;
        (listeners[args.event] ??= []).push({ eventId, handler: args.handler });
        return Promise.resolve(eventId);
      }
      if (cmd === "plugin:event|unlisten") {
        listeners[args.event] = (listeners[args.event] ?? []).filter((l) => l.eventId !== args.eventId);
        return Promise.resolve();
      }
      window.__calls.push({ cmd, args: JSON.parse(JSON.stringify(args)) });
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "load_project") return Promise.resolve({ meta, document_version: 1, document: p.document });
      if (cmd === "save_project") return Promise.resolve();
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1", backupFolder: "/tmp/corelens-e2e-not-a-real-folder" });
      if (cmd === "vault_status") return Promise.resolve({ exists: true, unlocked: true, credentials: 1, minimumPassphrase: 12, keptInKeychain: true });
      if (cmd === "list_credentials") return Promise.resolve([{ id: "cred-1", label: "Lab", kind: "ssh", username: "ops", detail: "", hasSecondSecret: false }]);
      if (cmd === "device_run_port") return Promise.resolve(window.__runPorts[`${args.address}|${args.telnet}`] ?? null);
      if (cmd === "ssh_open" || cmd === "telnet_open") return Promise.resolve(`s-${++sessions}`);
      if (cmd === "ssh_external") return Promise.resolve(["terminal"]);
      if (cmd === "get_device_info") return Promise.resolve({ commands: ["show version"], hostname: null, vendor: null, model: null, serials: [], software: null, evidence: {}, addresses: [] });
      if (cmd === "ssh_log_start") return Promise.resolve("/tmp/x");
      if (cmd === "app_info") return Promise.resolve({ version: "2.32.0", dataDir: "/nowhere", documentVersion: 1 });
      if (cmd === "mcp_status") return Promise.resolve({ enabled: false, listening: false, error: null, executable: "x", setups: [] });
      if (cmd === "ai_settings") return Promise.resolve({ chatEnabled: false, agreed: false, provider: "anthropic", models: { anthropic: "x", openai: "x", ollama: "x" }, keys: { anthropic: false, openai: false } });
      if (cmd === "ai_chat_history") return Promise.resolve({ rows: [], session: { inputTokens: 0, outputTokens: 0 }, running: false });
      if (cmd === "diagnose_start") return Promise.resolve("d-1");
      if (cmd === "ssh_send" || cmd === "ssh_resize" || cmd === "ssh_close" || cmd === "ssh_keepalive") return Promise.resolve();
      return Promise.resolve([]);
    },
  };
}, { p: project });
page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));

await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);
await page.locator(".cv-project-open").first().click();
await settle(page);

const calls = (cmd) => page.evaluate((c) => window.__calls.filter((x) => x.cmd === c).map((x) => x.args), cmd);
const last = async (cmd) => (await calls(cmd)).at(-1);
const dataOf = (id) => page.evaluate((i) => window.__cvStore.getState().doc.pages.flatMap((pg) => pg.nodes).find((n) => n.id === i).data, id);
const select = async (id) => {
  await page.keyboard.press("Escape");
  await page.locator(`.react-flow__node[data-id="${id}"]`).click();
  await settle(page);
};
// An entry of a device's menu, in a submenu where it is grouped: each group
// is opened by the pointer until the entry shows.
const menu = async (id, item) => {
  await page.keyboard.press("Escape");
  await page.locator(`.react-flow__node[data-id="${id}"]`).click({ button: "right" });
  await settle(page);
  const items = page.locator(".cv-context-menu button, .cv-menu button", { hasText: item });
  if (!(await items.count())) {
    for (const group of await page.locator(".cv-menu > button.has-submenu").all()) {
      await group.hover();
      await settle(page);
      if (await items.count()) break;
    }
  }
  await items.first().click();
  await settle(page);
};
const identity = async () => {
  await page.locator('.cv-inspector-tabs button[role="tab"]', { hasText: /^Identity$/ }).click();
  await settle(page);
};
const ssh = page.locator('[data-field="device-ssh-port"]');
const telnet = page.locator('[data-field="device-telnet-port"]');
// As a person types: the field emptied, a key at a time, then Enter.
const typeIn = async (field, text, then = "Enter") => {
  await field.click();
  await field.press("ControlOrMeta+a");
  await field.press("Delete");
  await field.pressSequentially(text);
  if (then) await field.press(then);
  await settle(page);
};

// ------------------------------------------------------- the inspector's field
await select("a");
await identity();
check("a device that keeps no port shows 22 and 23 as what an empty field stands for",
  (await ssh.inputValue()) === "" && (await ssh.getAttribute("placeholder")) === "22" && (await telnet.getAttribute("placeholder")) === "23",
  `${await ssh.inputValue()} ${await ssh.getAttribute("placeholder")}`);
await select("b");
check("one that keeps its own shows it", (await ssh.inputValue()) === "2202" && (await telnet.inputValue()) === "2323");
await select("c");
await typeIn(ssh, "22");
check("22 typed is written as nothing", !("sshPort" in (await dataOf("c"))), JSON.stringify((await dataOf("c")).sshPort));
for (const port of [2222, 2202, 2203]) {
  await typeIn(ssh, String(port));
  check(`${port} typed a key at a time is kept as ${port}`, (await dataOf("c")).sshPort === port && (await ssh.inputValue()) === String(port), `${(await dataOf("c")).sshPort} ${await ssh.inputValue()}`);
}
await typeIn(telnet, "2323");
check("so is 2323 in the telnet port", (await dataOf("c")).telnetPort === 2323 && (await telnet.inputValue()) === "2323", `${(await dataOf("c")).telnetPort} ${await telnet.inputValue()}`);
await typeIn(telnet, "");
await typeIn(ssh, "2299", "Escape");
await ssh.blur();
check("Escape puts the port back", (await dataOf("c")).sshPort === 2203 && (await ssh.inputValue()) === "2203");
await typeIn(ssh, "2204", null);
check("nothing is kept of a port half typed", (await dataOf("c")).sshPort === 2203);
await page.locator('.react-flow__node[data-id="a"]').click();
await settle(page);
check("one typed is kept when another device is chosen", (await dataOf("c")).sshPort === 2204 && !("sshPort" in (await dataOf("a"))), `${(await dataOf("c")).sshPort} ${(await dataOf("a")).sshPort}`);
await select("c");
await typeIn(ssh, "");
check("and emptied it is gone, not nought", !("sshPort" in (await dataOf("c"))) && (await ssh.getAttribute("aria-invalid")) === null);
await typeIn(ssh, "70000", null);
check("a number that is no port is refused", (await ssh.getAttribute("aria-invalid")) === "true" && !("sshPort" in (await dataOf("c"))));
await ssh.press("Enter");
await settle(page);
check("and no part of it is kept", !("sshPort" in (await dataOf("c"))) && (await ssh.inputValue()) === "", JSON.stringify((await dataOf("c")).sshPort));
await typeIn(ssh, "2203");

// A device a run logged in to elsewhere, which keeps no port of its own.
await page.evaluate(() => { window.__runPorts["192.0.2.1|false"] = 2201; });
await select("a");
await until(() => ssh.getAttribute("placeholder"), (v) => v === "2201", { timeout: 10_000 });
check("the empty field says the port its run logged in on", (await ssh.getAttribute("placeholder")) === "2201");
await typeIn(ssh, "22");
check("and 22 typed against it is kept, or the run's would be dialled", (await dataOf("a")).sshPort === 22);
await typeIn(ssh, "");
// The same on a device that keeps the very port its run logged in on.
await page.evaluate(() => { window.__runPorts["192.0.2.1|false"] = 2202; });
await select("b");
await until(() => ssh.getAttribute("placeholder"), (v) => v === "2202", { timeout: 10_000 });
await typeIn(ssh, "22");
check("22 typed over the port a run logged in on is kept too", (await dataOf("b")).sshPort === 22, JSON.stringify((await dataOf("b")).sshPort));
await typeIn(ssh, "2202");
{
  const asked = await last("device_run_port");
  check("the run's port is asked of the device itself, not of its address alone", asked?.nodeId === "b", JSON.stringify(asked));
}
await page.evaluate(() => { window.__runPorts = {}; });

// ------------------------------------------------------------------ sessions
await select("b");
await page.locator(".cv-inspector-actions button", { hasText: /^SSH$/ }).click();
await settle(page);
check("the inspector's SSH button dials the device's port", (await last("ssh_open"))?.port === 2202 && (await last("ssh_open"))?.address === "192.0.2.1", JSON.stringify(await last("ssh_open")));
await menu("a", "SSH to this device");
check("the other box on that address is not dialled on it", (await last("ssh_open"))?.deviceId === "a" && (await last("ssh_open"))?.port === undefined, JSON.stringify(await last("ssh_open")));
await menu("b", "Telnet to this device");
check("Telnet dials the device's telnet port", (await last("telnet_open"))?.port === 2323, JSON.stringify(await last("telnet_open")));
await menu("b", "SSH in an external terminal");
check("the external client is given it", (await last("ssh_external"))?.port === 2202, JSON.stringify(await last("ssh_external")));
await menu("b", "Get device info");
check("so is Get device info", (await last("get_device_info"))?.port === 2202, JSON.stringify(await last("get_device_info")));
await menu("c", "SSH through EDGE-B");
{
  const through = await last("ssh_open");
  check("through a neighbour, each of the two has its own port", through?.via === "192.0.2.1" && through?.viaPort === 2202 && through?.port === 2203, JSON.stringify(through));
}

// An ended session opened again, after the port was put right on the device.
{
  await page.evaluate(() => window.__cvStore.setState({ sshSessions: [], sshActive: null }));
  await select("b");
  await page.locator(".cv-inspector-actions button", { hasText: /^SSH$/ }).click();
  await settle(page);
  const id = await page.evaluate(() => window.__cvStore.getState().sshActive);
  await page.evaluate((i) => window.__say("corelens://ssh", { kind: "closed", id: i, reason: "The device closed the session." }), id);
  await settle(page);
  await identity();
  await ssh.fill("2204");
  await settle(page);
  // As a person opens an ended session again: Enter in its terminal.
  await page.locator(".cv-ssh-terminal, .xterm").last().click();
  await page.keyboard.press("Enter");
  await settle(page);
  check("a session opened again dials the port the device keeps by then", (await last("ssh_open"))?.port === 2204, JSON.stringify(await last("ssh_open")));
  await ssh.fill("2202");
  await settle(page);
}

// ------------------------------------------------------------------- backups
await page.locator("button", { hasText: "Backups" }).first().click();
await settle(page);
{
  const rows = page.locator(".cv-backup-columns .cv-discover-table tbody tr");
  const said = await rows.allInnerTexts();
  check("two devices on one address are two rows, the port beside the address", said.some((r) => /EDGE-A\s+192\.0\.2\.1\s/.test(r)) && said.some((r) => /EDGE-B\s+192\.0\.2\.1:2202/.test(r)), JSON.stringify(said));
  // Handed over by a discovery, which names the SSH port alone: the row of
  // the device drawn there, which keeps a telnet port as well.
  await page.evaluate(() => window.__cvStore.getState().requestBackup([{ address: "192.0.2.1", name: "EDGE-B", sshPort: 2202 }]));
  await settle(page);
  check("a device handed over from a discovery is its own row, ticked, and no second one",
    (await rows.count()) === said.length && (await page.getByLabel("Back up EDGE-B", { exact: true }).count()) === 1 && (await page.getByLabel("Back up EDGE-B", { exact: true }).isChecked()) && !(await page.getByLabel("Back up EDGE-A", { exact: true }).isChecked()),
    JSON.stringify(await rows.allInnerTexts()));
  for (const name of ["EDGE-A", "EDGE-B"]) await page.getByLabel(`Back up ${name}`, { exact: true }).check();
  check("and are ticked apart", !(await page.getByLabel("Back up INNER-C", { exact: true }).isChecked()));
  await page.locator(".cv-field", { has: page.locator('span:text-is("Credentials")') }).locator("select").first().selectOption("cred-1");
  await settle(page);
  await page.locator(".cv-panel button", { hasText: /^Back up/ }).first().click();
  await settle(page);
  const sent = (await last("start_backup"))?.input;
  check("each is backed up on its own port, the form's for the one that keeps none",
    sent?.port === 22 && sent.targets.length === 2 && sent.targets.find((x) => x.name === "EDGE-B")?.sshPort === 2202 && sent.targets.find((x) => x.name === "EDGE-B")?.telnetPort === 2323 && !("sshPort" in sent.targets.find((x) => x.name === "EDGE-A")), JSON.stringify(sent));
  // One of the two fails: that one is backed up again, and not the other.
  await page.evaluate(() => {
    const e = (payload) => window.__say("corelens://backup", payload);
    e({ kind: "started", value: { devices: 2 } });
    e({ kind: "saved", value: { name: "EDGE-A", address: "192.0.2.1", port: 22, path: "/tmp/a.txt", bytes: 10, unchanged: false } });
    e({ kind: "failed", value: { name: "EDGE-B", address: "192.0.2.1", port: 2202, reason: "did not answer" } });
    e({ kind: "finished", value: { saved: 1, failed: 1, cancelled: false } });
  });
  await settle(page);
  await page.locator('[data-action="backup-retry-failed"]').click();
  await settle(page);
  const again = (await last("start_backup"))?.input;
  check("the one that failed is the one backed up again", again?.targets.length === 1 && again.targets[0].name === "EDGE-B" && again.targets[0].sshPort === 2202, JSON.stringify(again?.targets));
  await page.evaluate(() => window.__say("corelens://backup", { kind: "finished", value: { saved: 1, failed: 0, cancelled: false } }));
  await settle(page);
}

// ------------------------------------------------------------------ diagnose
await select("b");
await identity();
await page.evaluate(() => { window.__calls = []; });
await ssh.fill("2205");
await page.locator('[data-action="diagnose-open"]').first().click();
await settle(page);
await page.locator('[data-region="diagnose"] [data-action="diagnose-run"]').click();
await settle(page);
{
  const all = await page.evaluate(() => window.__calls);
  const started = all.findIndex((c) => c.cmd === "diagnose_start");
  const saved = all.slice(0, started).filter((c) => c.cmd === "save_project").at(-1);
  const doc = saved?.args.package?.document ?? saved?.args.project?.document;
  const port = doc?.pages.flatMap((pg) => pg.nodes).find((n) => n.id === "b")?.data.sshPort;
  check("Diagnose starts on a project saved with the port typed a moment before", started >= 0 && port === 2205, `${started} ${JSON.stringify(Object.keys(saved?.args ?? {}))} ${port}`);
}

// ------------------------------------------------------------ the approval card
await page.evaluate((now) => {
  const target = (seq, device, over) => ({
    seq, device, address: "192.0.2.1", platform: "ciscoIos", platformName: "Cisco IOS / IOS-XE",
    commands: ["interface GigabitEthernet1/0/24", " description LAB"], verifyCommands: [], verifyRatings: [],
    assessment: { class: "low", hardBlocks: [], summary: "Changes a description." }, predicted: [], predictedIsModel: true,
    rollbackPlan: "", status: "pending", message: "", snapshot: "", actual: [], push: [], verification: [], rollback: [], readBack: [], confirmByMs: null, updatedMs: now, checkPlan: null, checks: null, ...over,
  });
  window.__say("corelens://change", {
    id: "ab12cd34", projectId: "p1", kind: "change", source: "chat", proposer: "Corelens chat", reason: "label it", createdMs: Date.now(), deadlineMs: Date.now() + 600000,
    status: "pending", decidedMs: null, decidedBy: "", note: "", parent: null, request: {},
    targets: [target(0, "EDGE-A", { port: 22 }), target(1, "EDGE-B", { port: 2202 }), target(2, "OLD", {})],
  });
}, NOW);
await settle(page);
{
  const places = await page.locator('.cv-change-target [data-field="change-place"]').allInnerTexts();
  check("a change's card shows the port with the address wherever it is not 22", places.length === 3 && /^192\.0\.2\.1 ·/.test(places[0]) && /^192\.0\.2\.1:2202 ·/.test(places[1]) && /^192\.0\.2\.1 ·/.test(places[2]), JSON.stringify(places));
}

await browser.close();
console.log(failures ? `\n${failures} failed` : "\nall passed");
process.exit(failures ? 1 : 0);
