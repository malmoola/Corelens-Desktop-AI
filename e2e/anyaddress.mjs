// The terminal's Connect form: a session to an address that is not on the
// diagram, typed in, with a user name and password typed beside it or a
// saved login chosen from the vault.
//
// What is checked: the address is read strictly before anything is sent
// (an empty field, a login in the address, a URL, something that is no
// address, a port out of range, no login typed or chosen); a good address
// goes to ssh_open with the chosen login's id and the typed port and no
// device; a typed user name and password go to ssh_open as that one
// session's login, with no saved login's id, and the password is out of
// the form as soon as it is sent, whether the session opens or is refused,
// and is nowhere in the store, the document, the page or the browser's
// storage; typing takes the saved choice away and choosing a saved login
// empties what was typed; telnet goes to telnet_open, with a typed login,
// a password alone, or nothing, and is not offered where the administrator
// has turned it off; a typed login works with the vault locked; the login
// stages and a changed host key are said for the address, the same as for
// a drawn device; a session that ended opens again to the same port, and
// one whose login was typed brings the form back instead, sending nothing;
// and nothing is written into the document.
//
// The backend is stubbed. Invented names and documentation addresses; the
// password is an obviously fake one.
//
//     npm run dev            # in another terminal
//     node e2e/anyaddress.mjs
import { chromium, settle } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;
const FAKE = "not-a-real-password";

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

// `noVault`: no vault was ever made on this computer, so there is nothing
// to unlock and nothing saved.
async function start(policy, vaultLocked = false, noVault = false) {
  const page = await browser.newPage({ viewport: { width: 1700, height: 1100 } });
  await page.addInitScript(({ p, policy, vaultLocked, noVault }) => {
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
        if (cmd === "vault_status") return Promise.resolve(noVault
          ? { exists: false, unlocked: false, credentials: 0, minimumPassphrase: 12, keptInKeychain: false }
          : { exists: true, unlocked: !vaultLocked, credentials: 3, minimumPassphrase: 12, keptInKeychain: !vaultLocked });
        // The vault: a login of the project's, a device's own, and an API key that is never offered to a shell.
        if (cmd === "list_credentials") return Promise.resolve(vaultLocked || noVault ? [] : [
          { id: "cred-ops", label: "Ops", kind: "ssh", username: "ops", detail: "", hasSecondSecret: false },
          { id: "cred-dev", label: "CORE-SW1 login", kind: "ssh", username: "netadmin", detail: "", hasSecondSecret: false },
          { id: "cred-api", label: "REST key", kind: "api", username: "", detail: "", hasSecondSecret: false },
        ]);
        if (cmd === "ssh_open") {
          window.__opened.push(args);
          if (args.address === "198.51.100.66") {
            return Promise.reject("The SSH host key for 198.51.100.66:22 is not the one Corelens remembered.\n\nRemembered: SHA256:AAAA\nPresented:  SHA256:BBBB");
          }
          // A device that refuses whatever login it is offered.
          if (args.address === "198.51.100.77") return Promise.reject("198.51.100.77 refused the login. Check the user name and password.");
          // A login that takes its time: the session opens when the harness says.
          if (args.address === "198.51.100.88") {
            sessions += 1;
            const id = `ssh-${sessions}`;
            return new Promise((resolve) => { window.__releaseSlow = () => resolve(id); });
          }
          sessions += 1;
          return Promise.resolve(`ssh-${sessions}`);
        }
        if (cmd === "telnet_open") {
          window.__telnet.push(args);
          sessions += 1;
          return Promise.resolve(`telnet-${sessions}`);
        }
        // A settings table for the form's earlier addresses, and every write to it.
        window.__settings ??= {};
        window.__settingWrites ??= [];
        if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1", ...window.__settings });
        if (cmd === "set_setting") {
          window.__settingWrites.push(args);
          if (args.value === null || args.value === undefined) delete window.__settings[args.key];
          else window.__settings[args.key] = args.value;
          return Promise.resolve();
        }
        if (cmd === "save_project") return Promise.resolve();
        return Promise.resolve([]);
      },
    };
  }, { p: project, policy, vaultLocked, noVault });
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
const user = form.locator('[data-field="connect-user"]');
const pass = form.locator('[data-field="connect-password"]');
const go = form.locator('[data-action="connect-open"]');
const problem = () => form.locator(".cv-problem").innerText().catch(() => "");
const docBefore = await page.evaluate(() => JSON.stringify(window.__cvStore.getState().doc));

// The address field offers the project's devices by name and address.
const offered = async () => form.locator('[data-region="connect-offers"] option').evaluateAll((os) => os.map((o) => ({ value: o.value, label: o.label })));
check("the address field offers the project's devices by name and address",
  (await address.getAttribute("list")) !== null && JSON.stringify((await offered())[0]) === JSON.stringify({ value: "192.0.2.10", label: "CORE-SW1" }),
  JSON.stringify(await offered()));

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
check("with no login typed or chosen, SSH asks for one",
  /Type a user name and password, or choose a saved login/.test(await problem()), await problem());
check("the form has a user name field and a password field that hides what is typed",
  (await user.count()) === 1 && (await pass.getAttribute("type")) === "password");
await user.fill("typed-user");
await go.click();
await settle(page);
check("a user name with no password is refused over SSH", /Type the password for that user name/.test(await problem()), await problem());
await user.fill("");
await pass.fill(FAKE);
await go.click();
await settle(page);
check("and a password with no user name", /Type the user name/.test(await problem()), await problem());
await user.fill("typed\tuser");
await go.click();
await settle(page);
check("and a user name with a character no login is typed with", /cannot be typed at a login/.test(await problem()), await problem());
check("and none of that sent anything", (await page.evaluate(() => window.__opened.length + window.__telnet.length)) === 0);

// ------------------------------------------------ one source at a time

await login.selectOption("cred-dev");
await settle(page);
check("choosing a saved login empties what was typed",
  (await user.inputValue()) === "" && (await pass.inputValue()) === "", `${await user.inputValue()} | ${(await pass.inputValue()).length}`);
await user.fill("typed-user");
await settle(page);
check("typing a user name sets the saved login to None", (await login.inputValue()) === "", await login.inputValue());
await login.selectOption("cred-dev");
await pass.fill(FAKE);
await settle(page);
check("and so does typing a password", (await login.inputValue()) === "", await login.inputValue());
await pass.fill("");

// ------------------------------------------------------------- SSH

await login.selectOption("cred-ops");
await go.click();
await settle(page);
const opened = await page.evaluate(() => window.__opened);
check("a typed address opens over SSH with the chosen login's id and the typed port",
  opened.length === 1 && opened[0].address === "198.51.100.20" && opened[0].credentialId === "cred-ops" && opened[0].port === 2222,
  JSON.stringify(opened));
check("as no device and through no neighbour", opened[0] && !("deviceId" in opened[0]) && !("via" in opened[0]), JSON.stringify(opened[0]));
check("no password crosses: only the login's id",
  opened[0] && !Object.keys(opened[0]).some((k) => /pass|secret/i.test(k)) && !("login" in opened[0]), JSON.stringify(opened[0]));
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

// ------------------------------------------------ a typed login, refused

// Everything the page keeps: its store (what is data in it), the document,
// what is on the screen and what the browser stores for it.
const kept = () => page.evaluate(() => {
  const seen = new WeakSet();
  const flat = (value) => JSON.stringify(value, (_, v) => {
    if (typeof v === "function") return undefined;
    if (v && typeof v === "object") {
      if (seen.has(v)) return undefined;
      seen.add(v);
    }
    return v;
  }) ?? "";
  const state = window.__cvStore.getState();
  return [
    flat(state), flat(state.doc), document.body.innerText,
    flat({ ...localStorage }), flat({ ...sessionStorage }),
    [...document.querySelectorAll("input")].map((i) => i.value).join("\n"),
  ].join("\n");
});

await address.fill("198.51.100.77");
await portField.fill("2022");
await user.fill("  typed-user ");
await pass.fill(FAKE);
await go.click();
await settle(page);
const refusedCall = await page.evaluate(() => window.__opened.at(-1));
check("a typed user name and password go to ssh_open as that session's login, with the typed port",
  refusedCall?.address === "198.51.100.77" && refusedCall?.port === 2022 &&
  JSON.stringify(refusedCall?.login) === JSON.stringify({ username: "typed-user", password: FAKE }), JSON.stringify(refusedCall));
check("with no saved login's id beside it, as no device and through no neighbour",
  refusedCall && !("credentialId" in refusedCall) && !("deviceId" in refusedCall) && !("via" in refusedCall), JSON.stringify(refusedCall));
check("a refused login is said in the form", /refused the login/.test(await problem()), await problem());
check("and the password is out of its field, to be typed again", (await pass.inputValue()) === "");
check("with the user name still there", (await user.inputValue()).trim() === "typed-user", await user.inputValue());
check("nothing the page keeps holds the password after a refusal", !(await kept()).includes(FAKE));
check("and no tab opens for it", (await page.locator(".cv-ssh-tab", { hasText: "198.51.100.77" }).count()) === 0);

// ------------------------------------------------ a typed login, opened

await address.fill("198.51.100.21");
await portField.fill("2222");
await pass.fill(FAKE);
await go.click();
await settle(page);
const typedCall = await page.evaluate(() => window.__opened.at(-1));
check("a typed login opens a session over SSH",
  typedCall?.address === "198.51.100.21" && typedCall?.port === 2222 && !("credentialId" in typedCall) &&
  JSON.stringify(typedCall?.login) === JSON.stringify({ username: "typed-user", password: FAKE }), JSON.stringify(typedCall));
check("the login carries the user name and the password and nothing else",
  typedCall && JSON.stringify(Object.keys(typedCall.login)) === JSON.stringify(["username", "password"]), JSON.stringify(typedCall?.login));
const typedTab = page.locator(".cv-ssh-tab", { hasText: "198.51.100.21:2222" });
check("in a tab named by the address and port", (await typedTab.count()) === 1);
const typedSession = await page.evaluate(() => window.__cvStore.getState().sshSessions.find((x) => x.address === "198.51.100.21"));
check("the tab says the login was typed and names no saved login",
  typedSession?.typed === true && !("credentialId" in typedSession), JSON.stringify(typedSession));
const after = await kept();
check("nothing the page keeps holds the password after the session opened", !after.includes(FAKE));
check("nor the user name that was typed", !after.includes("typed-user"));
check("the status line does not hold it either",
  !((await page.locator(".cv-panel-message").textContent().catch(() => "")) ?? "").includes(FAKE));
await page.locator('[data-action="connect-toggle"]').click();
await settle(page);
check("the form opened again has no user name and no password in it",
  (await user.inputValue()) === "" && (await pass.inputValue()) === "");

// The addresses opened from the form are offered again after the
// project's devices, and kept with the project as addresses alone.
{
  const offers = await offered();
  check("the form opened again offers the addresses it opened before, after the devices",
    offers[0]?.value === "192.0.2.10" && offers.some((o) => o.value === "198.51.100.21" && o.label === "Connected to before"),
    JSON.stringify(offers));
  check("but not one whose session was refused", !offers.some((o) => o.value === "198.51.100.77"), JSON.stringify(offers));
  const writes = await page.evaluate(() => window.__settingWrites);
  check("only the recent addresses are written to settings", writes.length > 0 && writes.every((w) => w.key === "sshRecentAddresses"), JSON.stringify(writes.map((w) => w.key)));
  const stored = await page.evaluate(() => window.__settings.sshRecentAddresses ?? "");
  const list = (() => { try { return JSON.parse(stored); } catch { return null; } })();
  check("as a list of addresses, newest first",
    Array.isArray(list) && list[0] === "198.51.100.21" && list.every((a) => typeof a === "string" && /^[0-9A-Za-z.:-]+$/.test(a)), stored);
  const everyWrite = JSON.stringify(writes);
  check("and no write to settings holds the password, the user name or a port",
    !everyWrite.includes(FAKE) && !everyWrite.includes("typed-user") && !everyWrite.includes("2222") && !everyWrite.includes("2022"), everyWrite);
}

// A session that opens after another project was opened adds its address
// to neither project's list.
{
  await address.fill("198.51.100.88");
  await login.selectOption("cred-dev");
  await go.click();
  await settle(page);
  const before = await page.evaluate(() => window.__settingWrites.length);
  await page.evaluate(() => {
    const s = window.__cvStore.getState();
    window.__keptMeta = s.meta;
    window.__cvStore.setState({ meta: { ...s.meta, id: "elsewhere" } });
  });
  await page.evaluate(() => window.__releaseSlow());
  await settle(page);
  const late = await page.evaluate((n) => window.__settingWrites.slice(n), before);
  check("a session that opens after the project changed writes no recent address", late.length === 0, JSON.stringify(late));
  await page.evaluate(() => window.__cvStore.setState({ meta: window.__keptMeta }));
  await settle(page);
  if ((await form.count()) === 0 || !(await form.isVisible())) {
    await page.locator('[data-action="connect-toggle"]').click();
    await settle(page);
  }
}

// ------------------------------------------------------------ IPv6, host name

await address.fill("[2001:db8::20]");
await portField.fill("");
await login.selectOption("cred-dev");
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
  telnet.length === 1 && telnet[0].address === "switch7.example.net" && !("credentialId" in telnet[0]) && !("login" in telnet[0]) && !("port" in telnet[0]),
  JSON.stringify(telnet));
check("in a tab that says telnet", (await page.locator(".cv-ssh-tab", { hasText: "switch7.example.net · telnet" }).count()) === 1);

// Telnet with a login typed, and with a password alone.
await page.locator('[data-action="connect-toggle"]').click();
await settle(page);
await address.fill("198.51.100.50");
await form.locator('[data-field="connect-protocol"]').selectOption("telnet");
await user.fill("typed-user");
await go.click();
await settle(page);
check("over telnet too, a user name with no password is refused", /Type the password for that user name/.test(await problem()), await problem());
await pass.fill(FAKE);
await go.click();
await settle(page);
const telnetTyped = await page.evaluate(() => window.__telnet.at(-1));
check("a typed login over telnet goes to telnet_open as that session's login",
  telnetTyped?.address === "198.51.100.50" && !("credentialId" in telnetTyped) &&
  JSON.stringify(telnetTyped?.login) === JSON.stringify({ username: "typed-user", password: FAKE }), JSON.stringify(telnetTyped));
const telnetSaid = (await page.locator(".cv-panel-message").textContent().catch(() => "")) ?? "";
check("and the status line says the login was typed and that telnet is not encrypted, without the login",
  /with the login typed/.test(telnetSaid) && /unencrypted/.test(telnetSaid) && !telnetSaid.includes(FAKE) && !telnetSaid.includes("typed-user"), telnetSaid);
await page.locator('[data-action="connect-toggle"]').click();
await settle(page);
await address.fill("198.51.100.51");
await form.locator('[data-field="connect-protocol"]').selectOption("telnet");
await pass.fill(FAKE);
await go.click();
await settle(page);
const linePassword = await page.evaluate(() => window.__telnet.at(-1));
check("a password typed alone goes over telnet with an empty user name, for a line password",
  linePassword?.address === "198.51.100.51" && JSON.stringify(linePassword?.login) === JSON.stringify({ username: "", password: FAKE }),
  JSON.stringify(linePassword));
check("nothing the page keeps holds the password after telnet", !(await kept()).includes(FAKE));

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

// A session whose login was typed kept nothing to log in with again: Enter
// brings the form back with where it went, and sends nothing.
const sentBefore = await page.evaluate(() => window.__opened.length + window.__telnet.length);
await page.evaluate((id) => window.__say({ kind: "closed", id, reason: "The device closed the connection." }), typedSession.id);
await settle(page);
await typedTab.locator('button[role="tab"]').click();
await settle(page);
await page.locator(".cv-ssh-screen:visible").click();
await page.keyboard.press("Enter");
await settle(page);
check("Enter in an ended session whose login was typed opens the form with its address and port",
  (await form.count()) === 1 && (await address.inputValue()) === "198.51.100.21" && (await portField.inputValue()) === "2222",
  `${await address.inputValue().catch(() => "no form")} ${await portField.inputValue().catch(() => "")}`);
check("with the password empty, and the user name too", (await pass.inputValue()) === "" && (await user.inputValue()) === "");
check("over SSH", (await form.locator('[data-field="connect-protocol"]').inputValue()) === "ssh");
check("and sends nothing", (await page.evaluate(() => window.__opened.length + window.__telnet.length)) === sentBefore);

// Connecting again from the form opens in the ended tab: one tab for the
// address, its screen kept, not a dead one beside a live one.
{
  const tabKey = typedSession?.tabKey;
  await user.fill("typed-user");
  await pass.fill(FAKE);
  await go.click();
  await settle(page);
  const same = await page.evaluate(() => window.__cvStore.getState().sshSessions.filter((x) => x.address === "198.51.100.21"));
  check("connecting again from the form reuses the ended tab", same.length === 1 && same[0].status === "open" &&
    same[0].tabKey === tabKey && same[0].id !== typedSession?.id, JSON.stringify(same));
  check("and it is the tab in front", (await page.evaluate(() => window.__cvStore.getState().sshActive)) === same[0]?.id);
  check("one tab of that name on the strip", (await page.locator(".cv-ssh-tab", { hasText: "198.51.100.21:2222" }).count()) === 1,
    (await page.locator(".cv-ssh-tab").allInnerTexts()).join(" | "));
}

// An address typed that is a drawn device's is that device's session: its
// name on the tab, and the device named to the backend.
{
  if ((await form.count()) === 0) {
    await page.locator('[data-action="connect-toggle"]').click();
    await settle(page);
  }
  await address.fill("192.0.2.10");
  await portField.fill("2262");
  await login.selectOption("cred-ops");
  await go.click();
  await settle(page);
  const call = await page.evaluate(() => window.__opened.at(-1));
  check("an address typed that a drawn device has opens as that device's session", call?.address === "192.0.2.10" && call?.deviceId === "a", JSON.stringify(call));
  const named = await page.evaluate(() => window.__cvStore.getState().sshSessions.find((x) => x.address === "192.0.2.10"));
  check("in a tab named after the device", named?.label === "CORE-SW1" && named?.nodeId === "a", JSON.stringify(named));
}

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
await managed.locator('[data-action="connect-toggle"]').click();
await settle(managed);
await form2.locator('[data-field="connect-address"]').fill("198.51.100.41");
await form2.locator('[data-field="connect-user"]').fill("typed-user");
await form2.locator('[data-field="connect-password"]').fill(FAKE);
await form2.locator('[data-action="connect-open"]').click();
await settle(managed);
const managedTyped = await managed.evaluate(() => window.__opened.at(-1));
check("and so does SSH with a typed login",
  managedTyped?.address === "198.51.100.41" && managedTyped?.login?.username === "typed-user" && (await managed.evaluate(() => window.__telnet.length)) === 0,
  JSON.stringify(managedTyped));
await managed.close();

// ------------------------------------------------ the vault locked

const locked = await start(null, true);
const form3 = locked.locator('[data-region="ssh-connect"]');
check("with the vault locked no saved login can be chosen",
  await form3.locator('select[aria-label="Saved login"]').isDisabled());
{
  const shown = await form3.locator('select[aria-label="Saved login"]').evaluate((el) => el.selectedOptions[0]?.textContent ?? "");
  check("and the field says the vault is locked", shown === "Vault locked", shown);
}
await form3.locator('[data-field="connect-address"]').fill("198.51.100.60");
await form3.locator('[data-field="connect-user"]').fill("typed-user");
await form3.locator('[data-field="connect-password"]').fill(FAKE);
// The vault opened where the login is chosen: Enter in its passphrase
// field opens the vault. It does not also press Connect on the form the
// field stands in, which would dial the address with whatever is typed.
{
  await form3.locator('[data-action="unlock-vault"]').click();
  const passphrase = form3.locator('.cv-keep-cred-form input[type="password"]').first();
  await passphrase.waitFor();
  const before = await locked.evaluate(() => ({ opened: window.__opened.length, unlocks: window.__calls.filter((c) => c === "unlock_vault").length }));
  // Nothing typed yet: Enter has nothing to open the vault with, and still dials nothing.
  await passphrase.press("Enter");
  await settle(locked);
  const empty = await locked.evaluate(() => ({ opened: window.__opened.length, unlocks: window.__calls.filter((c) => c === "unlock_vault").length }));
  check("Enter in an empty vault passphrase field neither opens the vault nor presses Connect",
    empty.opened === before.opened && empty.unlocks === before.unlocks, `${JSON.stringify(before)} ${JSON.stringify(empty)}`);
  await passphrase.fill("not-a-real-passphrase");
  await passphrase.press("Enter");
  await settle(locked);
  const after = await locked.evaluate(() => ({ opened: window.__opened.length, unlocks: window.__calls.filter((c) => c === "unlock_vault").length }));
  check("Enter with the passphrase typed opens the vault, once", after.unlocks === before.unlocks + 1, `${JSON.stringify(before)} ${JSON.stringify(after)}`);
  check("and does not press Connect on the form around it: no session is opened", after.opened === before.opened, `${JSON.stringify(before)} ${JSON.stringify(after)}`);
}

await form3.locator('[data-action="connect-open"]').click();
await settle(locked);
const lockedCall = await locked.evaluate(() => window.__opened.at(-1));
check("and a typed login still opens a session",
  lockedCall?.address === "198.51.100.60" && JSON.stringify(lockedCall?.login) === JSON.stringify({ username: "typed-user", password: FAKE }) &&
  (await locked.locator(".cv-ssh-tab", { hasText: "198.51.100.60" }).count()) === 1, JSON.stringify(lockedCall));

await locked.close();

// ------------------------------------------------ no vault yet

const none = await start(null, false, true);
const form4 = none.locator('[data-region="ssh-connect"]');
{
  const select = form4.locator('select[aria-label="Saved login"]');
  const shown = await select.evaluate((el) => el.selectedOptions[0]?.textContent ?? "");
  check("where no vault was ever made the field says so, and does not call it locked", shown === "No vault yet", shown);
  check("no saved login can be chosen, there being none", await select.isDisabled());
  const why = (await select.getAttribute("title")) ?? "";
  check("and it says how one comes to be, with nothing to unlock", /saving a login makes/i.test(why) && !/unlock/i.test(why), why);
}

await browser.close();
console.log(failures === 0 ? "\nall checks passed" : `\n${failures} check(s) failed`);
process.exit(failures === 0 ? 0 : 1);
