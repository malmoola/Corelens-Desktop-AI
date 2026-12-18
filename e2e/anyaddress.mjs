// The terminal's Connect form: a session to an address that is not on the
// diagram, typed in, with a saved login chosen from the vault.
//
// What is checked: the address is read strictly before anything is sent
// (an empty field, a login in the address, a URL, something that is no
// address, a port out of range, no login chosen); a good address goes to
// ssh_open with the chosen login's id and the typed port and no device;
// telnet goes to telnet_open, and is not offered where the administrator
// has turned it off; the login stages and a changed host key are said for
// the address, the same as for a drawn device; a session that ended opens
// again to the same port; and nothing is written into the document.
//
// The backend is stubbed. Invented names and documentation addresses.
//
//     npm run dev            # in another terminal
//     node e2e/anyaddress.mjs
import { chromium, settle } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const project = {
  meta: { id: "anyaddr", name: "Any address", customer: "", site: "", ticket: "", engineer: "",
    description: "", createdAt: NOW, updatedAt: NOW, archived: false },
  documentVersion: 1,
  document: {
    activePageId: "p1", probes: [],
    pages: [{ id: "p1", name: "Core",
      canvas: { gridEnabled: true, snapEnabled: true, minimap: false, nodeStyle: "glyph" }, edges: [],
      nodes: [{ id: "a", type: "device", position: { x: 0, y: 0 }, width: 76, height: 76,
        data: { label: "CORE-SW1", hostname: "CORE-SW1", deviceType: "core-switch", tags: [], sshCredentialId: "cred-dev",
          addresses: [{ id: "x", label: "Mgmt", address: "192.0.2.10", isPrimary: true }] } }] }],
  },
};

const POLICY_OFF = {
  aiMode: null, aiProviders: null, updateCheckOff: false, telnetOff: true, changesOff: false, requireApprover: false,
  auditSyslog: null, sharedProjectsOff: false, mcpBridgeOff: false,
  entries: [{ key: "telnet", value: "off", origin: "/etc/corelens-desktop-ai/policy.json" }],
  problems: [], looked: ["/etc/corelens-desktop-ai/policy.json"],
};

const browser = await chromium.launch();

async function start(policy) {
  const page = await browser.newPage({ viewport: { width: 1700, height: 1100 } });
  await page.addInitScript(({ p, policy }) => {
    const listeners = {}, callbacks = {};
    let next = 1;
    let sessions = 0;
    window.__opened = [];
    window.__telnet = [];
    window.__calls = [];
    window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
    const say = (payload) => {
      for (const l of listeners["corelens://ssh"] ?? []) callbacks[l.handler]?.({ event: "corelens://ssh", id: l.eventId, payload });
    };
    window.__say = say;
    window.__TAURI_INTERNALS__ = {
      transformCallback(cb) { const id = next++; callbacks[id] = cb; return id; },
      invoke(cmd, args = {}) {
        window.__calls.push(cmd);
        if (cmd === "plugin:event|listen") {
          const eventId = next++;
          (listeners[args.event] ??= []).push({ eventId, handler: args.handler });
          return Promise.resolve(eventId);
        }
        if (cmd === "plugin:event|unlisten") return Promise.resolve();
        const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "",
          engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
        if (cmd === "list_projects") return Promise.resolve([meta]);
        if (cmd === "load_project") return Promise.resolve({ meta, document_version: p.documentVersion, document: p.document });
        if (cmd === "admin_policy") return Promise.resolve(policy ?? []);
        if (cmd === "vault_status") return Promise.resolve({ exists: true, unlocked: true, credentials: 3, minimumPassphrase: 12, keptInKeychain: true });
        // The vault: a login of the project's, a device's own, and an API key that is never offered to a shell.
        if (cmd === "list_credentials") return Promise.resolve([
          { id: "cred-ops", label: "Ops", kind: "ssh", username: "ops", detail: "", hasSecondSecret: false },
          { id: "cred-dev", label: "CORE-SW1 login", kind: "ssh", username: "netadmin", detail: "", hasSecondSecret: false },
          { id: "cred-api", label: "REST key", kind: "api", username: "", detail: "", hasSecondSecret: false },
        ]);
        if (cmd === "ssh_open") {
          window.__opened.push(args);
          if (args.address === "198.51.100.66") {
            return Promise.reject("The SSH host key for 198.51.100.66:22 is not the one Corelens remembered.\n\nRemembered: SHA256:AAAA\nPresented:  SHA256:BBBB");
          }
          sessions += 1;
          return Promise.resolve(`ssh-${sessions}`);
        }
        if (cmd === "telnet_open") {
          window.__telnet.push(args);
          sessions += 1;
          return Promise.resolve(`telnet-${sessions}`);
        }
        if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1" });
        if (cmd === "save_project") return Promise.resolve();
        return Promise.resolve([]);
      },
    };
  }, { p: project, policy });
  page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
  await page.goto(URL, { waitUntil: "networkidle" });
  await settle(page);
  await page.locator(".cv-project-open").first().click();
  await settle(page);
  if (await page.locator(".cv-recovery").count()) {
    await page.locator(".cv-recovery button", { hasText: "Keep what was saved" }).click();
    await settle(page);
  }
  await page.evaluate(() => window.__cvStore.getState().requestPanelTab("ssh"));
  await settle(page);
  return page;
}

// ------------------------------------------------------------ the form

const page = await start(null);
const form = page.locator('[data-region="ssh-connect"]');
check("with no session open, the SSH tab offers the Connect form", (await form.count()) === 1);
const address = form.locator('[data-field="connect-address"]');
const portField = form.locator('[data-field="connect-port"]');
const login = form.locator('select[aria-label="Saved login"]');
const go = form.locator('[data-action="connect-open"]');
const problem = () => form.locator(".cv-problem").innerText().catch(() => "");
const docBefore = await page.evaluate(() => JSON.stringify(window.__cvStore.getState().doc));

const logins = await login.locator("option").allInnerTexts();
check("the saved logins offered are the device logins of the vault, a device's own among them",
  JSON.stringify(logins) === JSON.stringify(["None", "Ops", "CORE-SW1 login"]), JSON.stringify(logins));

// ------------------------------------------------- refused before sending

await go.click();
await settle(page);
check("an empty address is refused and says so", /Type the address or host name/.test(await problem()), await problem());
for (const [typed, said] of [
  ["admin@198.51.100.20", /user name is never part of the address/],
  ["ssh://198.51.100.20", /without ssh:\/\//],
  ["198.51.100.20 198.51.100.21", /One address at a time/],
  ["198.51.100.300", /not an IPv4 or IPv6 address or a host name/],
  ["-oProxyCommand=evil", /not an IPv4 or IPv6 address or a host name/],
]) {
  await address.fill(typed);
  await go.click();
  await settle(page);
  check(`"${typed}" is refused with its reason`, said.test(await problem()), await problem());
}
await address.fill("198.51.100.20");
await portField.fill("70000");
await go.click();
await settle(page);
check("a port out of range is refused", /from 1 to 65535/.test(await problem()), await problem());
await portField.fill("2222");
await go.click();
await settle(page);
check("with no login chosen, SSH asks for one", /Choose a saved login/.test(await problem()), await problem());
check("and none of that sent anything", (await page.evaluate(() => window.__opened.length + window.__telnet.length)) === 0);

// ------------------------------------------------------------- SSH

await login.selectOption("cred-ops");
await go.click();
await settle(page);
const opened = await page.evaluate(() => window.__opened);
check("a typed address opens over SSH with the chosen login's id and the typed port",
  opened.length === 1 && opened[0].address === "198.51.100.20" && opened[0].credentialId === "cred-ops" && opened[0].port === 2222,
  JSON.stringify(opened));
check("as no device and through no neighbour", opened[0] && !("deviceId" in opened[0]) && !("via" in opened[0]), JSON.stringify(opened[0]));
check("no password crosses: only the login's id", opened[0] && !Object.keys(opened[0]).some((k) => /pass|secret/i.test(k)), JSON.stringify(opened[0]));
const tab = page.locator(".cv-ssh-tab", { hasText: "198.51.100.20:2222" });
check("its tab is named by the address and port", (await tab.count()) === 1, (await page.locator(".cv-ssh-tab").allInnerTexts()).join(" | "));
check("the form closes once the session is open", (await form.count()) === 0);

// The login stages are said for the address, as for a drawn device.
await page.evaluate(() => window.__say({ kind: "progress", address: "198.51.100.30", stage: "hostKey" }));
await settle(page);
const message = await page.locator(".cv-panel-message").textContent().catch(() => "");
check("a host-key stage names the address it is for", /198\.51\.100\.30/.test(message) && /host key/i.test(message), message);

// ------------------------------------------- a changed host key refused

await page.locator('[data-action="connect-toggle"]').click();
await settle(page);
check("beside open sessions the form opens from its button", (await form.count()) === 1);
await address.fill("198.51.100.66");
await login.selectOption("cred-dev");
await go.click();
await settle(page);
check("a host key that changed is refused with the store's own words, in the form",
  /not the one Corelens remembered/.test(await problem()), await problem());
check("and no tab opens for it", (await page.locator(".cv-ssh-tab", { hasText: "198.51.100.66" }).count()) === 0);

// ------------------------------------------------------------ IPv6, host name

await address.fill("[2001:db8::20]");
await portField.fill("");
await go.click();
await settle(page);
const v6 = await page.evaluate(() => window.__opened.at(-1));
check("an IPv6 address in brackets is dialled bare, on SSH's own port", v6?.address === "2001:db8::20" && v6?.port === undefined, JSON.stringify(v6));

// ------------------------------------------------------------ telnet

await page.locator('[data-action="connect-toggle"]').click();
await settle(page);
await address.fill("switch7.example.net");
await form.locator('[data-field="connect-protocol"]').selectOption("telnet");
await settle(page);
check("telnet says it is clear text", (await form.locator('[data-hint="connect-telnet"]').count()) === 1);
await login.selectOption("");
await go.click();
await settle(page);
const telnet = await page.evaluate(() => window.__telnet);
check("a host name over telnet with no login opens a telnet session on its own port",
  telnet.length === 1 && telnet[0].address === "switch7.example.net" && !("credentialId" in telnet[0]) && !("port" in telnet[0]),
  JSON.stringify(telnet));
check("in a tab that says telnet", (await page.locator(".cv-ssh-tab", { hasText: "switch7.example.net · telnet" }).count()) === 1);

// ------------------------------------------------ reopening the same way

await page.evaluate(() => window.__say({ kind: "closed", id: "ssh-1", reason: "The device closed the connection." }));
await settle(page);
await tab.locator('button[role="tab"]').click();
await settle(page);
await page.locator(".cv-ssh-screen:visible").click();
await page.keyboard.press("Enter");
await settle(page);
const again = await page.evaluate(() => window.__opened.at(-1));
check("Enter in an ended session opens it again to the same address, port and login",
  again?.address === "198.51.100.20" && again?.port === 2222 && again?.credentialId === "cred-ops", JSON.stringify(again));

// ------------------------------------------------ nothing drawn or kept

const docAfter = await page.evaluate(() => JSON.stringify(window.__cvStore.getState().doc));
check("nothing was written into the document", docAfter === docBefore);
check("and the project is not marked changed", (await page.evaluate(() => window.__cvStore.getState().dirty)) === false);
await page.close();

// ------------------------------------------------ telnet turned off

const managed = await start(POLICY_OFF);
const form2 = managed.locator('[data-region="ssh-connect"]');
const telnetOption = form2.locator('[data-field="connect-protocol"] option[value="telnet"]');
check("where the administrator turned telnet off, it is not offered", await telnetOption.evaluate((o) => o.disabled).catch(() => false));
check("and the form says the choice is managed", (await form2.locator('[data-managed="telnet"]').count()) === 1);
await form2.locator('[data-field="connect-address"]').fill("198.51.100.40");
await form2.locator('select[aria-label="Saved login"]').selectOption("cred-ops");
await form2.locator('[data-action="connect-open"]').click();
await settle(managed);
check("SSH still opens", (await managed.evaluate(() => window.__opened.length)) === 1 && (await managed.evaluate(() => window.__telnet.length)) === 0);

await browser.close();
console.log(failures === 0 ? "\nall checks passed" : `\n${failures} check(s) failed`);
process.exit(failures === 0 ? 0 : 1);
