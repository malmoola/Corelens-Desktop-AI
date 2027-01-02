// An SSH session on a Windows server in the terminal, against a stubbed
// backend that records what the page sends: the menu entry is on a device
// drawn as a server and not on a switch; it asks for the session by the
// device's id and nothing else, so no login crosses from the page and no
// login of a network device is offered; the tab is the server's; the
// inspector's button opens one too; and an ended session is opened again
// the same way.
// Invented names and documentation-range addresses only.
import { chromium, settle, until } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const device = (id, label, deviceType, address, x) => ({
  id, type: "device", position: { x, y: 200 },
  data: {
    label, hostname: label, deviceType, tags: [],
    addresses: [{ id: `${id}-a`, label: "Mgmt", address, isPrimary: true }],
    locked: false, maintenance: false, showDetails: true,
  },
});

const project = {
  meta: { id: "p1", name: "Servers", customer: "", site: "", ticket: "", engineer: "", description: "", createdAt: NOW, updatedAt: NOW, archived: false },
  documentVersion: 1,
  document: {
    nodes: [
      device("sw", "EDGE-A", "access-switch", "192.0.2.1", 100),
      device("srv", "SRV-A", "server", "192.0.2.20", 420),
    ],
    edges: [], probes: [], canvas: {}, credentialDefaults: {},
  },
};

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1700, height: 1200 } });
await page.addInitScript(({ p }) => {
  const listeners = {}, callbacks = {};
  let next = 1, sessions = 0;
  window.__calls = [];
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
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1", ...window.__kept });
      if (cmd === "set_setting") { (window.__kept ??= {})[args.key] = args.value ?? undefined; return Promise.resolve(); }
      if (cmd === "vault_status") return Promise.resolve({ exists: true, unlocked: true, credentials: 1, minimumPassphrase: 12, keptInKeychain: true });
      if (cmd === "list_credentials") return Promise.resolve([{ id: "cred-w", label: "Servers", kind: "windows", username: "EXAMPLE\\reader", detail: "", hasSecondSecret: false }]);
      if (cmd === "server_open" && window.__refuse) return Promise.reject(window.__refuse);
      if (cmd === "server_open") return Promise.resolve(`ssh-${++sessions}`);
      if (cmd === "api_certificates_waiting") return Promise.resolve(window.__waiting ?? []);
      if (cmd === "api_certificate_decide") { window.__waiting = []; window.__refuse = undefined; return Promise.resolve(); }
      if (cmd === "app_info") return Promise.resolve({ version: "2.35.0", dataDir: "/nowhere", documentVersion: 1 });
      if (cmd === "mcp_status") return Promise.resolve({ enabled: false, listening: false, error: null, executable: "x", setups: [] });
      if (cmd === "ai_settings") return Promise.resolve({ chatEnabled: false, agreed: false, provider: "anthropic", models: { anthropic: "x", openai: "x", ollama: "x" }, keys: { anthropic: false, openai: false } });
      if (cmd === "ai_chat_history") return Promise.resolve({ rows: [], session: { inputTokens: 0, outputTokens: 0 }, running: false });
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
const ENTRY = "Session on this Windows server";
// A device's Connect menu, opened by the pointer.
const connectMenu = async (id) => {
  await page.keyboard.press("Escape");
  await page.locator(`.react-flow__node[data-id="${id}"]`).click({ button: "right" });
  await settle(page);
  await page.locator(".cv-menu > button.has-submenu", { hasText: "Connect" }).hover();
  await settle(page);
  return page.locator(".cv-context-menu button, .cv-menu button", { hasText: ENTRY });
};

check("a switch's Connect menu has no entry for a Windows server", (await (await connectMenu("sw")).count()) === 0);
{
  const entry = await connectMenu("srv");
  check("a server's Connect menu has it", (await entry.count()) === 1);
  await entry.first().click();
  await settle(page);
}
{
  const asked = await calls("server_open");
  check("it asks for the session by the device's id, and sends no login or address",
    asked.length === 1 && asked[0].deviceId === "srv" && !("login" in asked[0]) && !("credentialId" in asked[0]) && !("address" in asked[0]), JSON.stringify(asked));
}
await until(() => page.locator(".xterm").count(), (n) => n > 0);
{
  const tabs = await page.evaluate(() => window.__cvStore.getState().sshSessions.map((s) => [s.label, s.status, !!s.server, s.nodeId, s.credentialId ?? null]));
  check("its tab is that server's, and holds no login of its own", tabs.length === 1 && tabs[0][0] === "SRV-A" && tabs[0][1] === "open" && tabs[0][2] && tabs[0][3] === "srv" && tabs[0][4] === null, JSON.stringify(tabs));
  check("no SSH login of a network device was asked for it", (await calls("ssh_open")).length === 0);
}

// What the server writes is shown; what is typed goes to the session.
await page.evaluate(() => window.__say("corelens://ssh", { kind: "data", id: "ssh-1", bytes: btoa("PS C:\\> ") }));
await settle(page);
check("what the server writes is on the screen", /PS C:\\>/.test(await page.locator(".xterm-rows").first().innerText()));
await page.locator(".xterm").first().click();
await page.keyboard.type("x");
await settle(page);
check("a key typed goes to that session", (await calls("ssh_send")).some((c) => c.id === "ssh-1"), JSON.stringify(await calls("ssh_send")));

// Ended, then opened again from its own tab: the same way, in the same tab.
await page.evaluate(() => window.__say("corelens://ssh", { kind: "closed", id: "ssh-1", reason: "The device closed the session." }));
await settle(page);
await page.locator(".xterm").first().click();
await page.keyboard.press("Enter");
await until(async () => (await calls("server_open")).length, (n) => n === 2);
{
  const asked = await calls("server_open");
  const tabs = await page.evaluate(() => window.__cvStore.getState().sshSessions.map((s) => [s.id, s.status, !!s.server]));
  check("an ended session is opened again by its device, in its own tab, and not as a device's SSH session",
    asked.length === 2 && asked[1].deviceId === "srv" && !("credentialId" in asked[1]) && tabs.length === 1 && tabs[0][0] === "ssh-2" && tabs[0][1] === "open" && tabs[0][2]
    && (await calls("ssh_open")).length === 0, JSON.stringify([asked, tabs]));
}

// The inspector's button, under how Corelens connects to a Windows server.
await page.keyboard.press("Escape");
await page.locator('.react-flow__node[data-id="srv"]').click();
await settle(page);
{
  let button = page.locator('[data-action="server-open"]');
  for (const tab of ["Identity", "Status", "Ports", "Checks", "Notes"]) {
    if (await button.count()) break;
    await page.locator('.cv-inspector-tabs button[role="tab"]', { hasText: new RegExp(`^${tab}$`) }).click();
    await settle(page);
  }
  check("the server's inspector has the button", (await button.count()) === 1);
  await page.evaluate(() => { document.querySelector('[data-region="windows-server"]').open = true; });
  await settle(page);

  // How this server is reached: SSH until something else is chosen, and
  // unencrypted HTTP only once the question is answered with yes.
  const way = page.locator('[data-field="windows-way"]');
  const kept = async () => (await calls("set_setting")).filter((c) => c.key === "windowsWinRmServers").map((c) => c.value);
  check("a server is reached over SSH until something else is chosen", (await way.inputValue()) === "ssh");
  await way.selectOption("https");
  await until(async () => (await kept()).length, (n) => n === 1);
  check("WinRM over HTTPS is kept for this server's address alone", (await kept()).at(-1) === '{"192.0.2.20":"https"}', JSON.stringify(await kept()));
  await way.selectOption("http");
  await page.getByRole("button", { name: "Cancel", exact: true }).last().click();
  await settle(page);
  check("HTTP refused in the question is not kept", (await kept()).length === 1 && (await way.inputValue()) === "https", JSON.stringify(await kept()));
  await way.selectOption("http");
  await page.getByRole("button", { name: "Use HTTP for this server" }).click();
  await until(async () => (await kept()).length, (n) => n === 2);
  await settle(page);
  check("HTTP is kept once it is answered with yes, and its warning stays", (await kept()).at(-1) === '{"192.0.2.20":"http"}' && (await page.locator('[data-hint="windows-http-warning"]').count()) === 1);
  await way.selectOption("ssh");
  await until(async () => (await kept()).length, (n) => n === 3);
  check("back on SSH nothing is kept", (await kept()).at(-1) == null, JSON.stringify(await kept()));

  await button.click();
  await until(async () => (await calls("server_open")).length, (n) => n === 3);
  check("it opens a session on that server", (await calls("server_open")).at(-1)?.deviceId === "srv");
}

// A server over WinRM whose certificate this computer does not accept by
// itself: shown with its names and fingerprint where the session was asked
// for, and the session opens once that certificate is approved.
{
  const print = "ab".repeat(32);
  await page.evaluate((fingerprint) => {
    window.__refuse = "SRV-A: the certificate waits for your approval, so no login was sent.";
    window.__waiting = [{ kind: "winrm", host: "192.0.2.20", port: 5986, certificate: { fingerprint, subject: "CN=srv-a.example.net", issuer: "CN=Example Root", validFrom: "2027-01-01 00:00 UTC", validUntil: "2028-01-01 00:00 UTC", expired: false } }];
  }, print);
  await page.locator('[data-region="windows-server"] button').first().click();
  await settle(page);
  const row = page.locator('[data-region="api-certificates"] tr[data-host="192.0.2.20"]').first();
  const said = await row.innerText().catch(() => "");
  check("a WinRM certificate that waits is shown with its names and fingerprint", /WinRM/.test(said) && /srv-a\.example\.net/.test(said) && /Example Root/.test(said) && said.includes(print), said);
  await row.locator('[data-action="api-certificate-approve"]').click();
  await settle(page);
  check("approving it names that certificate and no other", JSON.stringify((await calls("api_certificate_decide")).at(-1)) === JSON.stringify({ kind: "winrm", host: "192.0.2.20", port: 5986, fingerprint: print, approve: true }), JSON.stringify(await calls("api_certificate_decide")));
  check("and the list is empty after it", (await page.locator('[data-region="api-certificates"] tr[data-host]').count()) === 0);
}

await browser.close();
console.log(failures ? `\n${failures} failed` : "\nall passed");
process.exit(failures ? 1 : 0);
