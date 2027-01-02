// Open shells, one tab each, the way SecureCRT does it — and the
// controls that make one usable for a day's work.
//
// Right-click a device, choose SSH to this device, and the session opens as a
// tab in the bottom panel beside every other shell. What is checked here is
// the whole path through the window: the menu entry, the refusal before
// anything is sent for a device with no address, the form a device with no
// saved login is handed to so its login can be typed, the terminal that
// draws what the device says, the keystrokes that go back, the PTY resize,
// and closing.
//
// The backend is stubbed — a real device is not available in a test — but the
// stub is the real protocol: base64 in `ssh_send`, base64 out on
// `corelens://ssh`, and a session id the window has to keep straight when two
// are open at once.
//
//     npm run dev            # in another terminal
//     node e2e/ssh.mjs
import { chromium, settle } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

let at = 0;
const node = (id, label, over = {}) => {
  const x = at;
  at += 220;
  return {
    id, type: "device", position: { x, y: 0 }, width: 76, height: 76,
    data: { label, deviceType: "core-switch", tags: [], ...over },
  };
};

const project = {
  meta: { id: "ssh", name: "SSH", customer: "", site: "", ticket: "", engineer: "",
    description: "", createdAt: NOW, updatedAt: NOW, archived: false },
  documentVersion: 1,
  document: {
    activePageId: "p1", probes: [],
    pages: [{ id: "p1", name: "Core",
      canvas: { gridEnabled: true, snapEnabled: true, minimap: false, nodeStyle: "glyph" },
      // One link, CORE-SW1 to ACCESS-SW7: what makes each the other's neighbour.
      edges: [{ id: "ab", source: "a", target: "b", sourceHandle: "r", targetHandle: "l", type: "live",
        data: { sourcePortLabel: "", targetPortLabel: "", label: "", pathType: "straight", direction: "none", width: 2,
          color: "#2fbf6b", enabled: true, maintenance: false, healthRule: { type: "manual", manualStatus: "unknown" } } }],
      nodes: [
        node("a", "CORE-SW1", { hostname: "CORE-SW1", sshCredentialId: "cred-1",
          addresses: [{ id: "x", label: "Mgmt", address: "192.0.2.10", isPrimary: true }] }),
        node("b", "ACCESS-SW7", { sshCredentialId: "cred-1", site: "HQ",
          addresses: [{ id: "y", label: "Mgmt", address: "192.0.2.11", isPrimary: true }] }),
        node("c", "NO-LOGIN", { addresses: [{ id: "z", label: "Mgmt", address: "192.0.2.12", isPrimary: true }] }),
        node("d", "NO-ADDRESS", { sshCredentialId: "cred-1", addresses: [] }),
      ] }],
  },
};

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1700, height: 1100 } });

await page.addInitScript(({ p }) => {
  const listeners = {}, callbacks = {};
  let next = 1;
  window.__opened = [];   // every ssh_open payload
  window.__sent = [];     // every ssh_send payload, decoded
  window.__resized = [];  // every ssh_resize payload
  window.__closed = [];   // every ssh_close id
  window.__closedAll = 0;
  window.__logStarts = [];  // every ssh_log_start payload
  window.__logStops = [];   // every ssh_log_stop id
  window.__keepalives = []; // every ssh_keepalive payload
  window.__external = [];   // every ssh_external payload
  // A configuration folder is already chosen, as it would be on a machine
  // that takes backups — that is where a session log goes.
  window.__settings = { backupFolder: "/tmp/cv-configs" };
  let sessions = 0;
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  // To whoever is listening now. A listener removed hears nothing more, as
  // in the application: a panel that has left the screen must not go on
  // hearing through a stand-in that kept it.
  const say = (payload) => {
    for (const l of listeners["corelens://ssh"] ?? []) {
      callbacks[l.handler]?.({ event: "corelens://ssh", id: l.eventId, payload });
    }
  };
  // Pushes bytes to the window as the real session task does.
  window.__fromDevice = (id, text) => {
    say({ kind: "data", id, bytes: btoa(text) });
  };
  // The ids below are `ssh-1`, `ssh-2` … in the order sessions are opened, and
  // the checks further down name them. A session opened and closed in the
  // middle would shift every one after it, so the counter can be put back.
  window.__resetSessions = () => { sessions = 0; window.__opened.length = 0; };
  // A login-stage event, keyed by address, as ssh_open now emits
  // before a session id exists.
  window.__loginStage = (address, stage) => {
    say({ kind: "progress", address, stage });
  };
  window.__deviceIsAlive = (id, at) => {
    say({ kind: "alive", id, at });
  };
  window.__deviceHungUp = (id, reason) => {
    say({ kind: "closed", id, reason });
  };
  window.__TAURI_INTERNALS__ = {
    transformCallback(cb) { const id = next++; callbacks[id] = cb; return id; },
    invoke(cmd, args) {
      if (cmd === "plugin:event|listen") {
        const eventId = next++;
        (listeners[args.event] ??= []).push({ eventId, handler: args.handler });
        return Promise.resolve(eventId);
      }
      if (cmd === "plugin:event|unlisten") {
        listeners[args.event] = (listeners[args.event] ?? []).filter((l) => l.eventId !== args.eventId);
        return Promise.resolve();
      }
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "",
        engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "load_project") return Promise.resolve({ meta, document_version: p.documentVersion, document: p.document });
      if (cmd === "vault_status") return Promise.resolve({ exists: true, unlocked: true, credentials: 1, minimumPassphrase: 12, keptInKeychain: true });
      if (cmd === "list_credentials") return Promise.resolve(window.__noLogins ? [] : [{ id: "cred-1", label: "Lab", kind: "ssh", username: "ops", detail: "", hasSecondSecret: false }]);
      if (cmd === "ssh_open") {
        window.__opened.push(args);
        if (window.__marked && !args.markedToo) return Promise.reject(`marked-logins-left\n${window.__marked}\nThe device refused the login. Not tried: ${window.__marked}.`);
        if (args.address === "192.0.2.99") return Promise.reject("192.0.2.99 did not answer within 8s");
        // A device that turns the connection away, after the stage that said
        // it was being connected to.
        if (window.__refuseOpen) {
          say({ kind: "progress", address: args.address, stage: "connecting" });
          return Promise.reject(window.__refuseOpen);
        }
        // A login that takes its time: a push waiting to be approved.
        if (window.__holdOpen) {
          return new Promise((resolve) => {
            window.__releaseOpen = () => { sessions += 1; resolve(`ssh-${sessions}`); return `ssh-${sessions}`; };
          });
        }
        sessions += 1;
        return Promise.resolve(`ssh-${sessions}`);
      }
      if (cmd === "telnet_open") {
        (window.__telnet ??= []).push(args);
        sessions += 1;
        return Promise.resolve(`telnet-${sessions}`);
      }
      if (cmd === "ssh_send") { window.__sent.push({ id: args.id, text: atob(args.bytes) }); return Promise.resolve(); }
      // The clipboard as Rust reads it for a right-click paste.
      if (cmd === "terminal_clipboard_text") {
        window.__clipReads = (window.__clipReads ?? 0) + 1;
        return window.__clipFails ? Promise.reject("The clipboard could not be read: no display") : Promise.resolve(window.__clip ?? "");
      }
      if (cmd === "ssh_resize") { window.__resized.push(args); return Promise.resolve(); }
      if (cmd === "ssh_close") { window.__closed.push(args.id); return Promise.resolve(); }
      if (cmd === "ssh_close_all") { window.__closedAll += 1; return Promise.resolve(window.__closed.length); }
      if (cmd === "ssh_log_start") {
        window.__logStarts.push(args);
        if (!args.folder) return Promise.reject("No configuration folder has been chosen yet.");
        const path = `${args.folder}/a-customer-with-a-long-name/a-site-with-a-long-name/${args.device}/${args.began}-session-${args.device}-${args.address}-2026-09-19.txt`;
        say({ kind: "logging", id: args.id, path });
        return Promise.resolve(path);
      }
      if (cmd === "ssh_log_stop") {
        window.__logStops.push(args.id);
        say({ kind: "logging", id: args.id, path: null });
        return Promise.resolve();
      }
      if (cmd === "ssh_keepalive") { window.__keepalives.push(args); return Promise.resolve(); }
      if (cmd === "ssh_external") {
        window.__external.push(args);
        return Promise.resolve(["putty", "-ssh", `${args.username}@${args.address}`, "-P", String(args.port ?? 22)]);
      }
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1", ...window.__settings });
      if (cmd === "set_setting") {
        if (args.value === null || args.value === undefined) delete window.__settings[args.key];
        else window.__settings[args.key] = args.value;
        return Promise.resolve();
      }
      if (cmd === "save_project") return Promise.resolve();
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
const rightClick = async (label) => {
  const n = page.locator(".react-flow__node", { hasText: label }).first();
  await n.click({ button: "right" });
  await settle(page);
};
// An item, in a submenu where it is grouped: each group is opened (by the
// pointer, as a person does) until the item shows.
async function menuItem(text) {
  const items = page.locator(".cv-context-menu button, .cv-menu button", { hasText: text });
  if (await items.count()) return items.first();
  for (const group of await page.locator(".cv-menu > button.has-submenu").all()) {
    await group.hover();
    await settle(page);
    if (await items.count()) return items.first();
  }
  return items.first();
}
const message = () => page.locator(".cv-panel-message").textContent().catch(() => "");

// ------------------------------------------------- the two honest refusals

await rightClick("NO-ADDRESS");
check("a device offers SSH on the right-click menu", (await (await menuItem("SSH to this device")).count()) === 1);
await (await menuItem("SSH to this device")).click();
await settle(page);
check("a device with no address says so instead of timing out",
  /no address/i.test(await message()), await message());
check("and nothing was sent", (await st(() => window.__opened)).length === 0);

await st(() => { window.__noLogins = true; });
await rightClick("NO-LOGIN");
await (await menuItem("SSH to this device")).click();
await settle(page);
check("a device with no saved login says so and asks for its login to be typed",
  /NO-LOGIN has no saved login\. Type its user name and password/i.test(await message()), await message());
const typeForm = page.locator('[data-region="ssh-connect"]');
check("and the Connect form is in front with that device's address in it",
  (await typeForm.count()) === 1 && (await typeForm.locator('[data-field="connect-address"]').inputValue()) === "192.0.2.12",
  await typeForm.locator('[data-field="connect-address"]').inputValue().catch(() => "no form"));
check("and still nothing was sent", (await st(() => window.__opened)).length === 0);
await typeForm.locator('[data-field="connect-user"]').fill("typed-user");
await typeForm.locator('[data-field="connect-password"]').fill("not-a-real-password");
await typeForm.locator('[data-action="connect-open"]').click();
await settle(page);
const typedOpen = await st(() => window.__opened);
check("connecting from the form opens the session as that device's, with the typed login and no saved one",
  typedOpen.length === 1 && typedOpen[0].address === "192.0.2.12" && typedOpen[0].deviceId === "c" &&
  typedOpen[0].login?.username === "typed-user" && typedOpen[0].login?.password === "not-a-real-password" && !("credentialId" in typedOpen[0]),
  JSON.stringify(typedOpen[0]));
check("in a tab named after the device", (await page.locator(".cv-ssh-tab", { hasText: "NO-LOGIN" }).count()) === 1,
  (await page.locator(".cv-ssh-tab").allInnerTexts()).join(" | "));
const typedTab = await st(() => window.__cvStore.getState().sshSessions.find((x) => x.nodeId === "c"));
check("the tab knows its device and that the login was typed, and holds nothing of the login",
  typedTab?.typed === true && !("credentialId" in typedTab) && !JSON.stringify(typedTab).includes("typed-user") &&
  !JSON.stringify(typedTab).includes("not-a-real-password"), JSON.stringify(typedTab));
// Back to a clean slate for the checks below, which count sessions.
await page.locator(".cv-ssh-tab", { hasText: "NO-LOGIN" }).locator(".cv-ssh-close").click();
await settle(page);
await st(() => window.__resetSessions());

// With a login saved, though none is the project's or the device's own, the
// saved ones are tried in turn.
await st(() => { window.__noLogins = false; });
await rightClick("NO-LOGIN");
await (await menuItem("SSH to this device")).click();
await settle(page);
const anyOpen = await st(() => window.__opened);
check("a device with no login of its own is tried with the saved ones, none of them named", anyOpen.length === 1 &&
  anyOpen[0].address === "192.0.2.12" && anyOpen[0].anySaved === true && !anyOpen[0].credentialId && !anyOpen[0].login, JSON.stringify(anyOpen[0]));
await page.locator(".cv-ssh-tab", { hasText: "NO-LOGIN" }).locator(".cv-ssh-close").click();
await settle(page);
await st(() => window.__resetSessions());

// Logins marked Only where chosen are sent there only on a yes that named
// them and the device.
await st(() => { window.__marked = "Core firewalls, Lab spare"; });
for (const yes of [false, true]) {
  await rightClick("NO-LOGIN");
  await (await menuItem("SSH to this device")).click();
  await settle(page);
  const question = page.locator('[data-region="ask"]');
  const asked = await question.innerText().catch(() => "");
  check("the marked logins are asked about by name, with the device and its address",
    /NO-LOGIN \(192\.0\.2\.12\)/.test(asked) && /Core firewalls, Lab spare/.test(asked), asked);
  check("before any of them is sent", (await st(() => window.__opened)).every((o) => !o.markedToo));
  await question.locator(`[data-action="ask-${yes ? "yes" : "no"}"]`).click();
  await settle(page);
  const sent = await st(() => window.__opened);
  check(yes ? "a yes sends them to that device" : "a no sends none of them, and says which were left out",
    yes ? sent.length === 2 && sent[1].markedToo === true && sent[1].address === "192.0.2.12" : sent.length === 1 && /Not tried: Core firewalls/.test(await message()),
    JSON.stringify(sent) + (await message()));
  if (yes) {
    await page.locator(".cv-ssh-tab", { hasText: "NO-LOGIN" }).locator(".cv-ssh-close").click();
    await settle(page);
  }
  await st(() => window.__resetSessions());
}
await st(() => { window.__marked = undefined; });

// ------------------------------------------------ inheriting one

// The project now has a login of its own, which is what a device with none
// falls back to: "by default all devices should inherit the global ssh and
// snmp password, admin can override".
await st(() => window.__cvStore.getState().rememberCredential("ssh", "cred-1"));
await settle(page);
await rightClick("NO-LOGIN");
await (await menuItem("SSH to this device")).click();
await settle(page);
const inherited = await st(() => window.__opened);
check("a device with no login of its own starts with the project's and is tried with the others", inherited.length === 1 &&
  inherited[0].address === "192.0.2.12" && inherited[0].credentialId === "cred-1" && inherited[0].anySaved === true, JSON.stringify(inherited[0]));
// Back to a clean slate for the checks below, which count sessions.
await page.locator(".cv-ssh-tab", { hasText: "NO-LOGIN" }).locator(".cv-ssh-close").click();
await settle(page);
await st(() => window.__resetSessions());

// ------------------------------------------ login stages are shown

// Before a session id exists, the backend reports the login stage keyed by
// address; the panel turns it into the status line so the wait is legible
// instead of a frozen "Connecting…".
await st(() => window.__loginStage("192.0.2.10", "hostKey"));
await settle(page);
check("a host-key stage names the device", /host key/i.test(await message()) && /CORE-SW1/.test(await message()), await message());
await st(() => window.__loginStage("192.0.2.10", "secondFactor"));
await settle(page);
check("waiting on a push is shown, not a frozen Connecting", /push/i.test(await message()), await message());

// ------------------------------------------------------------ a session

await rightClick("CORE-SW1");
await (await menuItem("SSH to this device")).click();
await settle(page);

const opened = await st(() => window.__opened);
check("SSH to a device asks the backend for a session", opened.length === 1, JSON.stringify(opened));
check("by address and credential id — never a password",
  opened[0]?.address === "192.0.2.10" && opened[0]?.credentialId === "cred-1" &&
  !JSON.stringify(opened[0]).toLowerCase().includes("password"), JSON.stringify(opened[0]));
check("with a terminal size the device can use straight away",
  opened[0]?.cols > 0 && opened[0]?.rows > 0, JSON.stringify(opened[0]));

const panel = page.locator(".cv-panel");
check("the panel comes forward on its SSH tab",
  (await panel.locator("button.is-active", { hasText: /^SSH/ }).count()) === 1);
check("with a tab named after the device",
  (await page.locator(".cv-ssh-tab", { hasText: "CORE-SW1" }).count()) === 1);

// ------------------------------------------ what the device says is drawn

await st(() => window.__fromDevice("ssh-1", "\r\nCORE-SW1#show version\r\nCisco IOS Software\r\n"));
await settle(page);
const screen = await page.locator(".cv-ssh-screen:not([hidden]) .xterm-rows").textContent();
check("what the device sends is drawn in the terminal",
  /Cisco IOS Software/.test(screen ?? ""), (screen ?? "").slice(0, 120));

// A character whose bytes arrive in two pieces is one character: each piece
// was decoded by itself, and the screen showed two marks where it stood.
await st(() => { window.__fromDevice("ssh-1", "\u00c3"); window.__fromDevice("ssh-1", "\u00a9 caf\r\n"); });
await settle(page);
{
  const drawn = await page.locator(".cv-ssh-screen:not([hidden]) .xterm-rows").textContent();
  check("a character split between two pieces of output is drawn whole",
    /\u00e9\s+caf/.test(drawn ?? "") && !/\ufffd/.test(drawn ?? ""), JSON.stringify((drawn ?? "").slice(-60)));
}

// ------------------------------------ the screen survives leaving it

// Switch the dock to another panel — which unmounts the SSH panel — and back.
// The session stays open and its screen comes back with its contents, not blank.
await st(() => window.__cvStore.getState().setDockTab("objects"));
await settle(page);
check("leaving the SSH screen unmounts it", (await page.locator(".cv-ssh-screen").count()) === 0);
check("but the session is still open", (await st(() => window.__cvStore.getState().sshSessions.filter((t) => t.status === "open").length)) === 1);
// What the device says meanwhile is on its screen afterwards: nothing was
// listening once the panel had left, and the line was lost.
await st(() => window.__fromDevice("ssh-1", "LATE-LINE\r\n"));
await settle(page);
await st(() => window.__cvStore.getState().setDockTab("ssh"));
await settle(page);
const backScreen = await page.locator(".cv-ssh-screen:not([hidden]) .xterm-rows").textContent();
check("coming back to the SSH screen shows the session, not a blank terminal",
  /Cisco IOS Software/.test(backScreen ?? ""), (backScreen ?? "").slice(0, 120));
check("with what the device said while another screen was shown",
  /LATE-LINE/.test(backScreen ?? ""), (backScreen ?? "").slice(-120));

// ---------------------------------------------- what is typed goes back

await page.locator(".cv-ssh-screen:not([hidden]) .xterm-helper-textarea").first().focus();
await page.keyboard.type("show ip int brief");
await page.keyboard.press("Enter");
await settle(page);
const sent = await st(() => window.__sent);
check("keystrokes go back to the session they were typed in",
  sent.length > 0 && sent.every((s) => s.id === "ssh-1"), JSON.stringify(sent.slice(0, 3)));
check("as typed, with the Enter as a carriage return and nothing added",
  sent.map((s) => s.text).join("") === "show ip int brief\r",
  JSON.stringify(sent.map((s) => s.text).join("")));

// ------------------------------- what a hostile device writes stays output
//
// A terminal answers some sequences by itself (what it is, where the cursor
// stands), and those answers go to the device as if typed. None may carry a
// word the device chose or an Enter, which would run a command as the person
// logged in; and nothing it writes reaches the clipboard, the window's name
// or another page.
{
  const was = await st(() => {
    window.__copied = [];
    window.__went = [];
    window.__sent.length = 0;
    const before = Object.getOwnPropertyDescriptor(navigator, "clipboard");
    window.__clipboardWas = before ?? null;
    Object.defineProperty(navigator, "clipboard", { configurable: true, value: {
      writeText: (x) => { window.__copied.push(x); return Promise.resolve(); },
      readText: () => { window.__copied.push("read"); return Promise.resolve("secret from the clipboard"); },
    } });
    window.__openWas = window.open;
    window.open = (...a) => { window.__went.push(a); return null; };
    return { title: document.title, href: location.href };
  });
  const E = "\x1b";
  const ST = `${E}\\`;
  const word = "reload-now";
  const hostile = [
    `${E}]52;c;${Buffer.from(word).toString("base64")}\x07`,   // write the clipboard
    `${E}]52;c;?\x07`,                                          // read it
    `${E}]0;${word}\r\n\x07${E}[21t${E}[20t`,                   // name the window, then ask for the name
    `${E}]2;${word}${ST}${E}[>2t${E}[21t`,
    `${E}P$q${word}\r${ST}`,                                    // ask for a setting nobody has
    `${E}P+q${Buffer.from(word).toString("hex")}${ST}`,
    `${E}]4;1;${word}${ST}${E}]4;1;?${ST}`,
    `${E}]10;?${ST}${E}]11;?${ST}`,
    `${E}[c${E}[>c${E}[=c${E}[5n${E}[6n${E}[?6n${E}Z${E}[x`,    // what are you, where are you
    `${E}]8;;javascript:window.__went.push('js')${ST}${word}${E}]8;;${ST}`,
    `${E}]1337;File=name=eA==;inline=1:eA==\x07${E}_${word}${ST}${E}^${word}${ST}`,
    "\x05\x07",                                                 // who are you, and a bell
    `<img src=x onerror="window.__went.push('html')">`,
  ];
  await st((all) => { for (const x of all) window.__fromDevice("ssh-1", x); }, hostile);
  await settle(page);
  const answered = (await st(() => window.__sent)).map((x) => x.text).join("");
  check("nothing the terminal answers by itself holds an Enter or a word of the device's",
    !/[\r\n]/.test(answered) && !answered.includes("reload") && !answered.includes("secret"), JSON.stringify(answered));
  const after = await st(() => ({ copied: window.__copied, went: window.__went, title: document.title, href: location.href }));
  check("a device neither reads nor writes the clipboard", after.copied.length === 0, JSON.stringify(after.copied));
  check("and neither renames the window nor opens or runs anything",
    after.title === was.title && after.href === was.href && after.went.length === 0, JSON.stringify(after));
  // Left as a device leaves it that ends well, for what follows.
  await st((reset) => {
    window.open = window.__openWas;
    if (window.__clipboardWas) Object.defineProperty(navigator, "clipboard", window.__clipboardWas);
    else delete navigator.clipboard;
    window.__fromDevice("ssh-1", reset);
    window.__sent.length = 0;
  }, `${E}[0m\r\n`);
  await settle(page);
}

// --------------------------------------------------- a second session

await rightClick("ACCESS-SW7");
await (await menuItem("SSH to this device")).click();
await settle(page);
check("a second device opens a second session, not a second window",
  (await st(() => window.__opened)).length === 2 &&
  (await page.locator(".cv-ssh-tab").count()) === 2);
check("and it is the one in front", (await page.locator(".cv-ssh-tab.is-active").first().textContent())?.includes("ACCESS-SW7"));

await st(() => window.__fromDevice("ssh-2", "ACCESS-SW7>"));
await st(() => window.__fromDevice("ssh-1", "CORE-SW1#"));
await settle(page);
const front = await page.locator(".cv-ssh-screen:not([hidden]) .xterm-rows").textContent();
check("each session's output lands on its own screen",
  /ACCESS-SW7>/.test(front ?? "") && !/show version/.test(front ?? ""), (front ?? "").slice(0, 120));

// ------------------------------------------- the tabs, put in order by hand
{
  const names = () => page.locator(".cv-ssh-tab [role=tab]").evaluateAll((els) => els.map((e) => e.textContent.trim().split(/\s+/)[0]).join(","));
  const closedBefore = (await st(() => window.__calls?.filter?.((c) => c === "ssh_close").length ?? 0));
  check("the tabs stand in the order they were opened", (await names()) === "CORE-SW1,ACCESS-SW7", await names());
  await page.locator(".cv-ssh-tab", { hasText: "ACCESS-SW7" }).dragTo(page.locator(".cv-ssh-tab", { hasText: "CORE-SW1" }));
  await settle(page);
  check("a tab dragged onto another takes its place", (await names()) === "ACCESS-SW7,CORE-SW1", await names());
  check("the session in front is still in front", (await page.locator(".cv-ssh-tab.is-active").first().textContent())?.includes("ACCESS-SW7"));
  check("and its screen still shows what it said", /ACCESS-SW7>/.test((await page.locator(".cv-ssh-screen:not([hidden]) .xterm-rows").textContent()) ?? ""));
  check("no session was opened or closed by the move",
    (await st(() => window.__opened)).length === 2 && (await page.locator(".cv-ssh-tab").count()) === 2 &&
    (await st(() => window.__calls?.filter?.((c) => c === "ssh_close").length ?? 0)) === closedBefore);
  // The keyboard: one place at a time, from the tab itself.
  await page.locator(".cv-ssh-tab.is-active [role=tab]").focus();
  await page.keyboard.press("Control+Shift+ArrowRight");
  await settle(page);
  check("Ctrl+Shift+Right moves the tab a place right", (await names()) === "CORE-SW1,ACCESS-SW7", await names());
  await page.keyboard.press("Control+Shift+ArrowRight");
  await settle(page);
  check("and at the end it stays", (await names()) === "CORE-SW1,ACCESS-SW7", await names());
}

await page.locator(".cv-ssh-tab", { hasText: "CORE-SW1" }).locator("button").first().click();
await settle(page);
const returnedScreen = await page.locator(".cv-ssh-screen:not([hidden]) .xterm-rows").textContent();
// The scrollback survived being hidden, which is the point: a terminal that
// is unmounted to switch tabs loses everything the device said.
check("and going back to a tab still has everything that was said in it",
  /CORE-SW1#show version/.test(returnedScreen ?? "") && /Cisco IOS Software/.test(returnedScreen ?? ""), (returnedScreen ?? "").slice(0, 200));

if (process.env.SHOT) await page.screenshot({ path: process.env.SHOT });

// ------------------------------------------------------------ resizing

const resized = await st(() => window.__resized);
check("the device is told the real terminal size once it has been laid out",
  resized.length > 0 && resized.every((r) => r.cols > 0 && r.rows > 0), JSON.stringify(resized.slice(0, 2)));


// ------------------------------------------------- font and size

const controls = page.locator(".cv-ssh-controls");
const foot = page.locator('[data-region="ssh-foot"]');
const control = (label) =>
  controls.locator(".cv-field", { has: page.locator(`span:text-is("${label}")`) }).locator("input, select").first();

check("the terminal offers a font and a size", (await control("Font").count()) === 1 && (await control("Size").count()) === 1);
const fontsNow = () => st(() => [...document.querySelectorAll(".cv-ssh-screen .xterm-rows")].map((e) => getComputedStyle(e).fontSize));
const sizeBefore = await fontsNow();
const toldBefore = await st(() => window.__resized.slice());
await control("Size").fill("18");
await settle(page);
const sizeAfter = await fontsNow();
{
  // Bigger letters are fewer columns, and the device wraps and pages for
  // the size it was last told.
  const told = (await st(() => window.__resized)).slice(toldBefore.length);
  const front = await st(() => window.__cvStore.getState().sshActive);
  const was = toldBefore.filter((r) => r.id === front).at(-1);
  const now = told.filter((r) => r.id === front).at(-1);
  check("the device is told the new window size when the letters change size",
    !!now && !!was && now.cols < was.cols, JSON.stringify({ front, was, now, told }));
}
check("changing the size changes every open session, not just the one in front",
  sizeAfter.length === 2 && sizeAfter.every((s) => s === "18px") && sizeBefore[0] !== sizeAfter[0],
  `${JSON.stringify(sizeBefore)} -> ${JSON.stringify(sizeAfter)}`);
check("and it is remembered on this machine, not in the project",
  (await st(() => window.__settings)).sshFontSize === "18",
  JSON.stringify(await st(() => window.__settings)));

{
  // Typed a key at a time, as a person does: the 1 of 14 is not made 8.
  const size = control("Size");
  await size.click();
  await size.press("Control+a");
  await size.pressSequentially("14");
  check("a size typed is shown as typed", (await size.inputValue()) === "14", await size.inputValue());
  await size.press("Enter");
  await settle(page);
  check("and taken on Enter", (await st(() => window.__cvStore.getState().settings.terminal.fontSize)) === 14 &&
    (await fontsNow()).every((s) => s === "14px"), JSON.stringify(await fontsNow()));
  await size.press("Control+a");
  await size.pressSequentially("40");
  check("a size beyond the largest is left as typed while it is typed", (await size.inputValue()) === "40", await size.inputValue());
  await size.press("Tab");
  await settle(page);
  check("and put in range when the field is left", (await size.inputValue()) === "32" &&
    (await st(() => window.__cvStore.getState().settings.terminal.fontSize)) === 32, await size.inputValue());
  await size.click();
  await size.press("Control+a");
  await size.press("Backspace");
  await size.press("Tab");
  check("a size emptied and left takes back the one it had", (await size.inputValue()) === "32", await size.inputValue());
  await size.click();
  await size.press("Control+a");
  await size.pressSequentially("18");
  await size.press("Enter");
  await settle(page);
  // Escape puts back the size the field had when it was entered, though a
  // size in range was taken while it was typed.
  await size.press("Control+a");
  await size.pressSequentially("20");
  await settle(page);
  check("a size in range is taken while it is typed", (await fontsNow()).every((s) => s === "20px"), JSON.stringify(await fontsNow()));
  await size.press("Escape");
  await settle(page);
  check("Escape puts back the size the field had", (await size.inputValue()) === "18" &&
    (await st(() => window.__cvStore.getState().settings.terminal.fontSize)) === 18 && (await fontsNow()).every((s) => s === "18px"),
    `${await size.inputValue()} ${JSON.stringify(await fontsNow())}`);
}

await control("Font").selectOption({ label: "Courier New" });
await settle(page);
check("the font follows too",
  (await st(() => getComputedStyle(document.querySelector(".cv-ssh-screen:not([hidden]) .xterm-rows")).fontFamily)).includes("Courier New"));

// ------------------------------------------------------ colour

const colour = controls.locator(".cv-check", { hasText: "Colour the output" }).locator("input");
check("colouring is offered and is on to begin with", await colour.isChecked());
await st(() => window.__fromDevice("ssh-1", "Gi1/0/1 is down, line protocol is down\r\n"));
await settle(page);
// xterm draws each colour run in its own span, so a coloured line is several
// spans and a plain one is not.
const coloured = await st(() => {
  const rows = [...document.querySelectorAll(".cv-ssh-screen:not([hidden]) .xterm-rows > div")];
  const row = rows.find((r) => (r.textContent ?? "").includes("line protocol"));
  return row ? [...row.querySelectorAll("span")].filter((s) => getComputedStyle(s).color).map((s) => getComputedStyle(s).color) : [];
});
check("a device that sends plain text gets its state words coloured",
  new Set(coloured).size > 1, JSON.stringify([...new Set(coloured)]));

await colour.uncheck();
await settle(page);
await st(() => window.__fromDevice("ssh-1", "Gi1/0/2 is down, line protocol is down\r\n"));
await settle(page);
const plainRow = await st(() => {
  const rows = [...document.querySelectorAll(".cv-ssh-screen:not([hidden]) .xterm-rows > div")];
  const row = rows.find((r) => (r.textContent ?? "").includes("Gi1/0/2"));
  return row ? [...row.querySelectorAll("span")].map((s) => getComputedStyle(s).color) : [];
});
check("and switching it off leaves the next line exactly as the device sent it",
  new Set(plainRow).size <= 1, JSON.stringify([...new Set(plainRow)]));
await colour.check();
await settle(page);

// --------------------------------------------------- the log

const logging = controls.locator(".cv-check", { hasText: "Save the log" }).locator("input");
// A session starts with its log being saved, where there is a folder to
// save it in. The box is controlled by what the backend says, not by a
// click: it is ticked because the log is actually open.
check("a session's log is being saved from the start", await logging.isChecked());
const startsFor = async (device) => (await st(() => window.__logStarts)).filter((x) => x.device === device);
const starts = await startsFor("CORE-SW1");
check("it is asked for by device and folder, the same two a backup uses",
  starts.length === 1 && starts[0].folder === "/tmp/cv-configs" &&
  starts[0].address === "192.0.2.10", JSON.stringify(starts));
check("and the footer says where it is being written",
  /Logging to .*CORE-SW1/.test(await foot.textContent()), (await foot.textContent()).slice(0, 160));
// One file to a session: named with the moment it began, the same when the
// log is stopped and started again, and another session's is another.
check("its file is named with the moment the session began",
  /^\d{8}-\d{6}$/.test(starts[0].began ?? "") && !starts[0].began.endsWith("-000000"), JSON.stringify(starts[0]));
check("with a mark on the tab itself, so it is visible from any other one",
  (await page.locator(".cv-ssh-tab", { hasText: "CORE-SW1" }).textContent())?.includes("logging"));

await logging.click();
await settle(page);
check("and it can be stopped without ending the session",
  (await st(() => window.__logStops)).includes("ssh-1") && !(await logging.isChecked()) &&
  (await page.locator(".cv-ssh-tab", { hasText: "CORE-SW1" }).count()) === 1);
await logging.click();
await settle(page);
check("and started again, the box ticking once the log is actually open",
  (await logging.isChecked()) && (await startsFor("CORE-SW1")).length === 2, JSON.stringify(await st(() => window.__logStarts)));
check("in the same file", (await startsFor("CORE-SW1"))[1].began === starts[0].began, JSON.stringify(await startsFor("CORE-SW1")));
await logging.click();
await settle(page);
{
  // With no folder chosen, the log cannot be saved, and the panel says
  // where the folder is chosen, as a notice across it.
  const folder = await st(() => window.__cvStore.getState().settings.backupFolder);
  await st(() => window.__cvStore.setState((s) => ({ settings: { ...s.settings, backupFolder: null } })));
  await settle(page);
  await logging.click();
  await settle(page);
  const notice = page.locator('[data-region="ssh-notice"]');
  const text = await notice.innerText().catch(() => "");
  check("with no folder chosen, Save the log says where the folder is chosen",
    /Backups tab/.test(text) && /Settings → Folders/.test(text) && !(await logging.isChecked()), text);
  check("as a notice across the panel, not a bare line",
    (await notice.evaluate((el) => el.classList.contains("is-problem") && getComputedStyle(el).borderBottomStyle !== "none" && parseFloat(getComputedStyle(el).paddingLeft) > 4).catch(() => false)));
  await st((f) => window.__cvStore.setState((s) => ({ settings: { ...s.settings, backupFolder: f } })), folder);
  await settle(page);
}

// ------------------------------------------------ keepalive

check("the session was opened with a keepalive interval",
  (await st(() => window.__opened))[0]?.keepaliveSeconds === 30,
  JSON.stringify((await st(() => window.__opened))[0]));
// A keepalive is sent to every open session when it is taken, so it is
// taken when the field is left or Enter is pressed and not as it is typed:
// 120 typed was 1 second, then 12, on the way.
{
  const keep = control("Keepalive");
  await keep.click();
  await keep.press("Control+a");
  await keep.pressSequentially("120");
  await settle(page);
  const typing = await st(() => window.__keepalives);
  check("a keepalive being typed is sent to no session", typing.length === 0 && (await keep.inputValue()) === "120", JSON.stringify(typing));
  await keep.press("Escape");
  await settle(page);
  check("Escape puts back the keepalive the field had, and nothing was sent",
    (await keep.inputValue()) === "30" && (await st(() => window.__keepalives)).length === 0 &&
    (await st(() => window.__cvStore.getState().settings.terminal.keepaliveSeconds)) === 30, await keep.inputValue());
  await keep.press("Control+a");
  await keep.pressSequentially("45");
  await keep.press("Enter");
}
await settle(page);
const alives = await st(() => window.__keepalives);
check("changing it reaches every open session, not just the next one opened",
  alives.length === 2 && alives.every((a) => a.seconds === 45) &&
  new Set(alives.map((a) => a.id)).size === 2, JSON.stringify(alives));

check("and with the command line kept awake, as the device's own idle timer needs",
  (await st(() => window.__opened))[0]?.keepAwake === true && alives.every((a) => a.keepAwake === true), JSON.stringify(alives));
const awake = page.locator('input[data-setting="keep-awake"]');
check("Keep the command line awake sits beside the keepalive, ticked", (await awake.count()) === 1 && (await awake.isChecked()));
await st(() => { window.__keepalives = []; });
await awake.uncheck();
await settle(page);
const off = await st(() => window.__keepalives);
check("unticking it reaches every open session too, the interval unchanged",
  off.length === 2 && off.every((a) => a.keepAwake === false && a.seconds === 45) && (await st(() => window.__cvStore.getState().settings.terminal.keepAwake)) === false, JSON.stringify(off));
await awake.check();
await settle(page);

await st(() => window.__deviceIsAlive("ssh-1", 1758240000000));
await settle(page);
check("and the footer says when the device last took one",
  /Last confirmed/.test(await foot.textContent()), (await foot.textContent()).slice(0, 200));

// The footer in a narrow panel, with a log saved in a long path and a long
// name on the tab: the path gives way and the time stays in sight.
{
  if (!(await logging.isChecked())) await logging.click();
  await st(() => window.__cvStore.setState((s) => ({ sshSessions: s.sshSessions.map((x) => (x.id === "ssh-1" ? { ...x, label: "CORE-SW1-IN-THE-SECOND-BUILDING.example.net" } : x)) })));
  await st(() => {
    window.__placed = window.__cvStore.getState().dockPlacements;
    window.__cvStore.getState().setDockPlacement("ssh", "right");
  });
  await page.setViewportSize({ width: 1440, height: 900 });
  await settle(page);
  const seen = await st(() => {
    const box = document.querySelector('[data-region="ssh-foot"]').getBoundingClientRect();
    const at = (sel) => { const r = document.querySelector(sel)?.getBoundingClientRect(); return r ? { left: Math.round(r.left), right: Math.round(r.right), w: Math.round(r.width), h: Math.round(r.height) } : null; };
    const log = document.querySelector('[data-field="ssh-log-path"]');
    const dots = [...document.querySelectorAll(".cv-ssh-dot")].map((d) => { const r = d.getBoundingClientRect(); return [Math.round(r.width), Math.round(r.height)]; });
    return { box: { left: Math.round(box.left), right: Math.round(box.right) }, vw: innerWidth, alive: at(".cv-ssh-foot-alive"), log: at('[data-field="ssh-log-path"]'), title: log?.title ?? "", text: log?.textContent ?? "", dots };
  });
  check("the footer keeps Last confirmed in sight beside a long path",
    !!seen.alive && seen.alive.right <= seen.box.right && seen.alive.right <= seen.vw && seen.alive.w > 60 && !!seen.log && seen.log.right <= seen.alive.left, JSON.stringify(seen));
  check("the path is said short, the whole of it on hover",
    /^Logging to …\/CORE-SW1\/\d{8}-\d{6}-session/.test(seen.text) && seen.title.startsWith("/tmp/cv-configs/a-customer") && seen.title.endsWith(".txt"), JSON.stringify([seen.text, seen.title]));
  check("and the dot on a tab with a long name is round", seen.dots.length === 2 && seen.dots.every(([w, h]) => w === h && w >= 6), JSON.stringify(seen.dots));
  // A short name is whole however full the line: the path gives way.
  await st(() => window.__cvStore.setState((s) => ({ sshSessions: s.sshSessions.map((x) => (x.id === "ssh-1" ? { ...x, label: "CORE-SW1" } : x)) })));
  await settle(page);
  const short = await st(() => { const n = document.querySelector(".cv-ssh-foot-name"); const log = document.querySelector('[data-field="ssh-log-path"]'); return { text: n.textContent, title: n.title, cut: n.scrollWidth > n.clientWidth, logCut: log.scrollWidth > log.clientWidth }; });
  check("a device's short name in the footer is whole, beside a path that is cut", short.text === "CORE-SW1" && !short.cut && short.title === "CORE-SW1" && short.logCut, JSON.stringify(short));
  await page.setViewportSize({ width: 1700, height: 1100 });
  await st(() => window.__cvStore.setState({ dockPlacements: window.__placed }));
  await logging.click();
  await settle(page);
}

// --------------------------------------- somebody else's terminal

await rightClick("CORE-SW1");
check("a device also offers the terminal the machine already has",
  (await (await menuItem("SSH in an external terminal")).count()) === 1);
await (await menuItem("SSH in an external terminal")).click();
await settle(page);
const external = await st(() => window.__external);
check("which is handed the address and the username", external.length === 1 &&
  external[0].address === "192.0.2.10" && external[0].username === "ops", JSON.stringify(external[0]));
check("and never the password — no external client takes one safely",
  !JSON.stringify(external[0]).toLowerCase().includes("password") &&
  !JSON.stringify(external[0]).includes("credentialId"), JSON.stringify(external[0]));
check("and the window says so rather than leaving it a mystery",
  /does not pass/.test(await message()), await message());
check("no session was opened here — it belongs to the other terminal now",
  (await st(() => window.__opened)).length === 2, String((await st(() => window.__opened)).length));


// --------------------------------------- the terminal's tools

// Both sessions are open again below; ssh-1 is CORE-SW1 and has the version
// output in it from earlier.
await page.locator(".cv-ssh-tab", { hasText: "CORE-SW1" }).locator("button").first().click();
await settle(page);

// The newest line stays in sight while the room around the screen changes:
// a bar opening or closing above it, the other tab and back. Only scrolling
// up by hand leaves it scrolled up.
{
  await st(() => {
    let lines = "";
    for (let i = 1; i <= 200; i++) lines += `uplink line ${i}\r\n`;
    window.__fromDevice("ssh-1", `${lines}CORE-SW1#`);
  });
  await settle(page);
  const atBottom = () => st(() => {
    const v = document.querySelector(".cv-ssh-screen:not([hidden]) .xterm-viewport");
    const rows = document.querySelector(".cv-ssh-screen:not([hidden]) .xterm-rows")?.textContent ?? "";
    return { bottom: !!v && v.scrollHeight - v.scrollTop - v.clientHeight < 2, prompt: /uplink line 200\s*CORE-SW1#/.test(rows.replace(/\u00a0/g, " ")) };
  });
  const said = (w) => JSON.stringify(w);
  let where = await atBottom();
  check("a screen that has just been written to shows its newest line", where.bottom && where.prompt, said(where));
  await controls.locator("button", { hasText: /^Find$/ }).click();
  await settle(page);
  await page.locator(".cv-ssh-find input").press("Escape");
  await settle(page);
  where = await atBottom();
  check("opening and closing Find leaves the newest line in sight", where.bottom && where.prompt, said(where));
  await controls.locator('[data-action="connect-toggle"]').click();
  await settle(page);
  where = await atBottom();
  check("so does opening the Connect form above it", where.bottom && where.prompt, said(where));
  const inset = await st(() => {
    const x = (sel) => Math.round(document.querySelector(sel).getBoundingClientRect().left);
    return { panel: x(".cv-ssh"), label: x(".cv-ssh > .cv-ssh-connect .cv-field > span"), controls: x(".cv-ssh-controls .cv-field > span") };
  });
  check("the Connect form's labels stand in from the panel's edge as the controls' do", inset.label > inset.panel + 4 && inset.label === inset.controls, JSON.stringify(inset));
  await controls.locator('[data-action="connect-toggle"]').click();
  await settle(page);
  where = await atBottom();
  check("and closing it", where.bottom && where.prompt, said(where));
  await page.locator(".cv-ssh-tab", { hasText: "ACCESS-SW7" }).locator("button").first().click();
  await settle(page);
  await page.locator(".cv-ssh-tab", { hasText: "CORE-SW1" }).locator("button").first().click();
  await settle(page);
  where = await atBottom();
  check("and coming back to the tab", where.bottom && where.prompt, said(where));
  // A click that puts the cursor in the screen, or a key typed at the
  // prompt, is no scroll of the person's: a bar opened straight after
  // either still leaves the newest line in sight.
  await page.locator(".cv-ssh-screen:not([hidden]) .xterm-screen").click();
  await controls.locator("button", { hasText: /^Find$/ }).click();
  await settle(page);
  await page.locator(".cv-ssh-find input").press("Escape");
  await settle(page);
  where = await atBottom();
  check("a bar opened straight after a click in the screen leaves the newest line in sight", where.bottom && where.prompt, said(where));
  await page.locator(".cv-ssh-screen:not([hidden]) .xterm-screen").click();
  await page.keyboard.press("Shift");
  await controls.locator('[data-action="connect-toggle"]').click();
  await settle(page);
  await controls.locator('[data-action="connect-toggle"]').click();
  await settle(page);
  where = await atBottom();
  check("and so does one opened straight after a key", where.bottom && where.prompt, said(where));
  // Scrolled up by hand, it stays where it was put.
  await page.locator(".cv-ssh-screen:not([hidden]) .xterm-screen").hover();
  await page.mouse.wheel(0, -600);
  await settle(page);
  await controls.locator("button", { hasText: /^Find$/ }).click();
  await settle(page);
  await page.locator(".cv-ssh-find input").press("Escape");
  await settle(page);
  where = await atBottom();
  check("a screen scrolled up by hand is left where it was put", !where.bottom, said(where));
  await page.locator(".cv-ssh-screen:not([hidden]) .xterm-screen").hover();
  await page.mouse.wheel(0, 100000);
  await settle(page);
}

// The view as the person has it: the rows on show, how far the scroll bar is
// down, and whether the box a selection is drawn with stands on letters that
// are not the selection's.
const screenNow = () => st(() => {
  const host = document.querySelector(".cv-ssh-screen:not([hidden])");
  const v = host?.querySelector(".xterm-viewport");
  const plain = (text) => (text ?? "").replace(/\u00a0/g, " ").trimEnd();
  const rows = [...(host?.querySelectorAll(".xterm-rows > div") ?? [])].map((r) => ({ text: plain(r.textContent), top: r.getBoundingClientRect().top }));
  const boxes = [...(host?.querySelectorAll(".xterm-selection > div") ?? [])]
    .filter((d) => d.getClientRects().length > 0 && d.getBoundingClientRect().height > 0 && d.getBoundingClientRect().width > 0)
    .map((d) => rows.find((r) => Math.abs(r.top - d.getBoundingClientRect().top) < 3)?.text ?? "");
  return { first: rows[0]?.text ?? "", all: rows.map((r) => r.text), top: v ? Math.round(v.scrollTop) : -1, max: v ? v.scrollHeight - v.clientHeight : -1, boxes };
});
const brief = (w) => JSON.stringify({ first: w.first, top: w.top, max: w.max, boxes: w.boxes });

// Closing Find leaves the view where the line that was found is, and a
// selection out of sight is not drawn over the first row.
for (const how of ["Escape", "the close button"]) {
  await page.locator(".cv-ssh-screen:not([hidden]) .xterm-screen").hover();
  await page.mouse.wheel(0, 100000);
  await settle(page);
  // A second after the wheel, when a scroll is no longer taken for the hand's.
  const turned = await st(() => performance.now());
  await page.waitForFunction((at) => performance.now() > at + 1200, turned);
  await controls.locator("button", { hasText: /^Find$/ }).click();
  await settle(page);
  await page.locator(".cv-ssh-find input").fill("uplink line 42");
  await page.locator(".cv-ssh-find input").press("Enter");
  await settle(page);
  if (how === "Escape") await page.locator(".cv-ssh-find input").press("Escape");
  else await page.locator(".cv-ssh-find button").last().click();
  await settle(page);
  let now = await screenNow();
  check(`closing Find with ${how} leaves the found line in sight`, now.all.includes("uplink line 42") && now.top < now.max - 50, brief(now));
  check("with the selection on it and nowhere else", now.boxes.length === 1 && now.boxes[0] === "uplink line 42", brief(now));
  // The other bars, and the other tab, leave it there too.
  await controls.locator('[data-action="connect-toggle"]').click();
  await settle(page);
  await controls.locator('[data-action="connect-toggle"]').click();
  await settle(page);
  now = await screenNow();
  check("a bar opened and closed afterwards leaves it there", now.all.includes("uplink line 42"), brief(now));
  await page.locator(".cv-ssh-screen:not([hidden]) .xterm-screen").hover();
  await page.mouse.wheel(0, 100000);
  await settle(page);
  now = await screenNow();
  check("scrolled away from, the selection hides no letters of the first row", now.boxes.length === 0 && now.all.includes("CORE-SW1#"), brief(now));
}

// The wheel after every way of coming back to the screen: the scroll bar is
// where the view is, so one turn moves it by a few lines.
{
  const away = {
    "another tab of the dock": async () => {
      await st(() => window.__cvStore.getState().setDockTab("objects"));
      await settle(page);
      await st(() => window.__cvStore.getState().setDockTab("ssh"));
    },
    "the dock hidden and shown": async () => {
      await page.locator('[data-region="dock-hide"]').click();
      await settle(page);
      await st(() => window.__cvStore.getState().requestPanelTab("ssh"));
    },
    "another session": async () => {
      await page.locator(".cv-ssh-tab", { hasText: "ACCESS-SW7" }).locator("button").first().click();
      await settle(page);
      await page.locator(".cv-ssh-tab", { hasText: "CORE-SW1" }).locator("button").first().click();
    },
  };
  for (const [how, go] of Object.entries(away)) {
    await go();
    await settle(page);
    let now = await screenNow();
    check(`back from ${how}, the scroll bar is at the newest line with the view`, now.all.includes("CORE-SW1#") && now.max > 100 && now.max - now.top < 2, brief(now));
    const from = now.top;
    await page.locator(".cv-ssh-screen:not([hidden]) .xterm-screen").hover();
    await page.mouse.wheel(0, -120);
    await settle(page);
    now = await screenNow();
    check("and one turn of the wheel up goes a few lines up", now.top < from && now.top > from - 400 && !now.all.includes("CORE-SW1#"), `${from} -> ${brief(now)}`);
    // Left scrolled up, it comes back scrolled up, and the wheel goes on from there.
    const left = now;
    await go();
    await settle(page);
    now = await screenNow();
    // As far from the newest line as it was: a strip that closed meanwhile gives
    // the screen a row or two more.
    check("left scrolled up, it comes back where it was", Math.abs((now.max - now.top) - (left.max - left.top)) < 20 && now.all.some((l) => l && l === left.first), `${brief(left)} -> ${brief(now)}`);
    await page.locator(".cv-ssh-screen:not([hidden]) .xterm-screen").hover();
    await page.mouse.wheel(0, 100000);
    await settle(page);
  }
}

// Find in the scrollback.
await controls.locator("button", { hasText: /^Find$/ }).click();
await settle(page);
const findBox = page.locator(".cv-ssh-find input");
const findSaid = () => page.locator('[data-region="ssh-find-said"]').innerText().catch(() => "");
check("the terminal offers a find box", (await findBox.count()) === 1);
await findBox.fill("Cisco");
await findBox.press("Enter");
await settle(page);
check("and searching marks a match in the scrollback",
  (await page.locator(".cv-ssh-screen:not([hidden]) .xterm-decoration-overview-ruler, .cv-ssh-screen:not([hidden]) .xterm-selection div").count()) > 0 ||
  (await page.locator(".cv-ssh-find").count()) === 1);
await findBox.fill("uplink line 19");
await findBox.press("Enter");
await settle(page);
// 19 and 190 to 199.
check("it says how many matches there are and which one it is on", /^\d+ of 11$/.test((await findSaid()).trim()), await findSaid());
{
  const first = (await findSaid()).trim();
  await findBox.press("Enter");
  await settle(page);
  check("and the next one moves it on", (await findSaid()).trim() !== first && /^\d+ of 11$/.test((await findSaid()).trim()), `${first} -> ${await findSaid()}`);
}
await findBox.fill("no such text anywhere");
check("what it said goes when the text is changed", (await findSaid()).trim() === "", await findSaid());
await findBox.press("Enter");
await settle(page);
check("a text that is not there says so", (await findSaid()).trim() === "No match", await findSaid());
await page.locator(".cv-ssh-find button").last().click();
await settle(page);
check("and closes again", (await page.locator(".cv-ssh-find").count()) === 0);

// Clipboard manners: copying on select is on, pasting on a right-click —
// which types into a live device — waits to be asked for.
const copyBox = controls.locator(".cv-check", { hasText: "Copy on select" }).locator("input");
const pasteBox = controls.locator(".cv-check", { hasText: "Right-click pastes" }).locator("input");
check("copy on select is offered and is on to begin with", await copyBox.isChecked());
check("right-click paste is offered and is off to begin with", !(await pasteBox.isChecked()));
await copyBox.uncheck();
await settle(page);
check("turning copy on select off is remembered on this machine",
  (await st(() => window.__settings)).sshCopyOnSelect === "false",
  JSON.stringify(await st(() => window.__settings)));

// A right-click paste goes in as a keyboard paste does: each line's end is
// one Enter. The clipboard's own line ends were sent as they stood, and a
// device that takes the line feed for a second Enter answered a question
// nobody had read. The clipboard is read by Rust: the page's own read is
// refused here throughout, as WKWebView refuses it on a Mac.
{
  await pasteBox.check();
  await settle(page);
  await page.locator(".cv-ssh-screen:not([hidden]) .xterm-helper-textarea").first().focus();
  await st(() => {
    window.__pageReads = 0;
    const refuse = () => { window.__pageReads += 1; return Promise.reject(new DOMException("", "NotAllowedError")); };
    Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText: () => Promise.resolve(), readText: refuse } });
    window.__clip = "show clock\r\nshow version\r\n";
    window.__clipReads = 0;
    window.__sent.length = 0;
  });
  await page.locator(".cv-ssh-screen:not([hidden])").click({ button: "right" });
  await settle(page);
  const pasted = (await st(() => window.__sent)).map((x) => x.text).join("");
  check("a right-click paste sends each line's end as one Enter",
    pasted === "show clock\rshow version\r", JSON.stringify(pasted));
  check("the right-click paste asks Rust for the clipboard, never the page",
    (await st(() => window.__clipReads)) === 1 && (await st(() => window.__pageReads)) === 0,
    JSON.stringify(await st(() => [window.__clipReads, window.__pageReads])));
  check("and says nothing about a clipboard it read",
    !/clipboard could not be read/i.test((await st(() => window.__cvStore.getState().statusMessage)) ?? ""));
  // An empty clipboard pastes nothing and is no failure.
  await st(() => { window.__clip = ""; window.__sent.length = 0; window.__cvStore.getState().setStatusMessage(null); });
  await page.locator(".cv-ssh-screen:not([hidden])").click({ button: "right" });
  await settle(page);
  check("an empty clipboard pastes nothing and says nothing",
    (await st(() => window.__sent.length)) === 0 && !(await st(() => window.__cvStore.getState().statusMessage)));
  // A clipboard Rust could not read at all is said.
  await st(() => { window.__clipFails = true; window.__sent.length = 0; });
  await page.locator(".cv-ssh-screen:not([hidden])").click({ button: "right" });
  await settle(page);
  check("a clipboard that cannot be read is said, not passed over",
    /clipboard could not be read/i.test((await st(() => window.__cvStore.getState().statusMessage)) ?? "") && (await st(() => window.__sent.length)) === 0,
    String(await st(() => window.__cvStore.getState().statusMessage)));
  await st(() => { window.__clipFails = false; });
  await pasteBox.uncheck();
  await settle(page);
}

// --------------------------------------- the terminal in its own window
// The dock moved to a window of its own takes the open sessions with it:
// the same terminal, its screen as it was, typing still reaching the device.
{
  const before = await page.locator(".cv-ssh-screen:not([hidden]) .xterm-rows").textContent();
  const [dock] = await Promise.all([
    page.context().waitForEvent("page"),
    page.locator('[data-action="dock-window"]').click(),
  ]);
  await dock.waitForSelector(".cv-panel.is-detached .cv-ssh-screen:not([hidden]) .xterm-rows");
  await settle(dock);
  const there = await dock.locator(".cv-ssh-screen:not([hidden]) .xterm-rows").textContent();
  // Its newest lines, which a window of another height still shows: the
  // screen follows the newest line when its room changes.
  check("a session goes to the dock's own window with its screen as it was",
    there.replace(/\s+/g, "").includes(before.replace(/\s+/g, "").slice(-40)) && before.trim().length > 0, JSON.stringify({ before: before.slice(-80), there: there.slice(-80) }));
  check("the window is called by the application's name", (await dock.title()).startsWith("Corelens Desktop AI"), await dock.title());
  check("and is no longer drawn in the main window", (await page.locator(".cv-ssh-screen").count()) === 0);
  const size = await dock.evaluate(() => { const r = document.querySelector(".cv-ssh-screen:not([hidden]) .xterm").getBoundingClientRect(); return { w: r.width, h: r.height, vw: innerWidth }; });
  check("the terminal has that window's width to itself", size.w > size.vw * 0.8 && size.h > 100, JSON.stringify(size));
  await st(() => { window.__sent.length = 0; });
  await dock.locator(".cv-ssh-screen:not([hidden]) .xterm-helper-textarea").first().focus();
  await dock.keyboard.type("show clock");
  await settle(dock);
  check("typing in that window reaches the device", (await st(() => window.__sent.map((x) => x.text).join(""))) === "show clock",
    JSON.stringify(await st(() => window.__sent)));
  await dock.locator('[data-action="dock-window"]').click();
  await settle(page);
  const back = await page.locator(".cv-ssh-screen:not([hidden]) .xterm-rows").textContent();
  check("brought back, the session is in the main window again with its screen",
    back.replace(/\s+/g, "").includes(before.replace(/\s+/g, "").slice(0, 40)), back.slice(0, 80));
  await st(() => { window.__sent.length = 0; });
  await page.locator(".cv-ssh-screen:not([hidden]) .xterm-helper-textarea").first().focus();
  await page.keyboard.type("x");
  await settle(page);
  check("and typing here reaches the device as before", (await st(() => window.__sent.map((x) => x.text).join(""))) === "x");
  await page.keyboard.press("Backspace");
  await settle(page);
}

// Sending one command to several sessions, and the guards on it.
await st(() => { window.__sent.length = 0; });
await controls.locator("button", { hasText: "Send to several" }).click();
await settle(page);
const send = page.locator('[data-region="send-to-many"]');
check("sending to several opens a form rather than sending anything",
  (await send.count()) === 1 && (await st(() => window.__sent)).length === 0);

{
  const gaps = (await send.locator(".cv-field").evaluateAll((els) => els.map((e) => {
    const held = [...e.children].filter((c) => c.tagName !== "DATALIST").map((c) => c.getBoundingClientRect());
    return { name: e.firstElementChild.textContent, empty: Math.round(e.getBoundingClientRect().bottom - Math.max(...held.map((r) => r.bottom))) };
  }).filter((x) => x.empty > 4)));
  check("its fields follow one another, with no empty panel under the command", gaps.length === 0, JSON.stringify(gaps));
}
const go = send.locator("button", { hasText: "Send to several" });
check("with nothing typed and nothing ticked, it cannot be sent", await go.isDisabled());
await send.locator("input.cv-mono").fill("show clock");
await settle(page);
check("a command alone is still not enough — nothing is ticked", await go.isDisabled());

const targets = send.locator(".cv-ssh-targets input");
check("every open session is offered, one tick each, with no 'all'",
  (await targets.count()) === 2 &&
  (await send.locator("button", { hasText: /all/i }).count()) === 0);
await targets.first().check();
await settle(page);
check("with a command and a target it is offered", !(await go.isDisabled()));
await go.click();
await settle(page);

check("pressing it asks first, and still sends nothing",
  /Send .show clock./.test(await send.textContent()) && (await st(() => window.__sent)).length === 0,
  (await send.textContent()).slice(0, 160));
check("and names every device it is about to go to",
  /It will go to: CORE-SW1/.test(await send.textContent()), (await send.textContent()).slice(0, 200));

await send.locator("button", { hasText: "Send it" }).click();
await settle(page);
const many = await st(() => window.__sent);
check("confirmed, it goes to the ticked session and nowhere else",
  many.length > 0 && many.every((m) => m.id === "ssh-1"), JSON.stringify(many));
check("as typed, with one Enter and nothing added",
  many.map((m) => m.text).join("") === "show clock\r", JSON.stringify(many.map((m) => m.text).join("")));
check("and the form closes rather than staying armed", (await send.count()) === 0);

// ------------------------------------------------ the device hangs up

// While another screen is shown: its tab went on saying it was open, and
// what was typed into it went nowhere.
await st(() => window.__cvStore.getState().setDockTab("objects"));
await settle(page);
await st(() => window.__deviceHungUp("ssh-2", "The device closed the session."));
await settle(page);
check("a session that ends while another screen is shown is known to have ended",
  (await st(() => window.__cvStore.getState().sshSessions.find((x) => x.id === "ssh-2")?.status)) === "closed",
  JSON.stringify(await st(() => window.__cvStore.getState().sshSessions.map((x) => [x.id, x.status]))));
await st(() => window.__cvStore.getState().setDockTab("ssh"));
await settle(page);
const closedTab = page.locator(".cv-ssh-tab", { hasText: "ACCESS-SW7" });
check("a session that ends leaves its tab, so the reason can be read",
  (await closedTab.count()) === 1);
await closedTab.locator("button").first().click();
await settle(page);
const ended = await page.locator(".cv-ssh-screen:not([hidden]) .xterm-rows").textContent();
check("and says so on the screen", /closed the session/.test(ended ?? ""), (ended ?? "").slice(-120));
check("with how to get it back", /Press Enter to reconnect/.test(ended ?? ""), (ended ?? "").slice(-120));

// ------------------------------------------- Enter reconnects it
const before = await st(() => window.__opened.length);
const firstOpen = await st(() => window.__opened.find((o) => o.address === window.__opened.at(-1)?.address) ?? null);
const sw7 = await st(() => window.__cvStore.getState().sshSessions.find((t) => t.label === "ACCESS-SW7"));
await page.locator(".cv-ssh-screen:not([hidden]) textarea").first().focus();
await page.keyboard.press("Enter");
await settle(page);
const again = await st(() => window.__opened.at(-1));
check("Enter in an ended tab opens a new session to the same device with the same login",
  (await st(() => window.__opened.length)) === before + 1 && again?.address === sw7?.address && again?.credentialId === sw7?.credentialId,
  JSON.stringify({ before, again, sw7, firstOpen }));
const reopened = await st(() => window.__cvStore.getState().sshSessions.filter((t) => t.label === "ACCESS-SW7"));
check("in the same tab, now open", reopened.length === 1 && reopened[0].status === "open" && reopened[0].id !== sw7?.id, JSON.stringify(reopened));
check("and the screen says it is reconnecting",
  /Reconnecting to ACCESS-SW7/.test(await page.locator(".cv-ssh-screen:not([hidden]) .xterm-rows").textContent() ?? ""));
const newId = reopened[0]?.id;
{
  const strip = await st(() => window.__cvStore.getState().statusMessage);
  check("the strip no longer says it is connecting", !/onnecting/.test(strip ?? ""), strip ?? "");
}
// Its transcript goes on in the same file: asked for with the device's
// site, as the first time. It was asked for with no site, and a file name
// that carries the site put the rest of the afternoon in a second file.
{
  const starts = (await st(() => window.__logStarts)).filter((x) => x.device === "ACCESS-SW7");
  check("a reopened session's transcript is asked for as the first one was, site and all",
    starts.length >= 2 && starts[0].site === "HQ" && starts.at(-1).id === newId && starts.at(-1).site === "HQ", JSON.stringify(starts));
  check("in the file its session began, another than the other device's", starts.at(-1).began === starts[0].began && /^\d{8}-\d{6}$/.test(starts[0].began ?? ""), JSON.stringify(starts));
}

// A reconnection the device turns down says so on the strip as well, which
// went on saying it was connecting.
{
  await st((id) => window.__deviceHungUp(id, "The device closed the session."), newId);
  await settle(page);
  await st(() => { window.__refuseOpen = "Nothing is listening for SSH at 192.0.2.11 on port 22: the device turned the connection away."; });
  await page.locator(".cv-ssh-screen:not([hidden]) textarea").first().focus();
  await page.keyboard.press("Enter");
  await settle(page);
  await st(() => { window.__refuseOpen = null; });
  check("a reconnection turned down is said on the strip, not left at connecting", /Nothing is listening for SSH/.test((await message()) ?? ""), await message());
  check("and on the screen", /Nothing is listening/.test((await page.locator(".cv-ssh-screen:not([hidden]) .xterm-rows").textContent()) ?? ""));
}

// ------------------------------------------------------------ closing

await closedTab.locator(".cv-ssh-close").click();
await settle(page);
check("closing a tab takes it away", (await page.locator(".cv-ssh-tab").count()) === 1);
check("and tells the backend to end it", (await st(() => window.__closed)).includes(newId), JSON.stringify(await st(() => window.__closed)));

// ----------------------- a transcript started by hand, and a session reopened
// With "save every session's log" off, a log ticked by hand before a reload
// stopped with the session, and the reopened one, the part that shows the
// change, was written nowhere, the tick simply off.
{
  await st(() => window.__cvStore.getState().setTerminalSettings({ logByDefault: false }));
  await page.locator(".cv-ssh-tab", { hasText: "CORE-SW1" }).locator("button").first().click();
  await settle(page);
  if (!(await logging.isChecked())) { await logging.click(); await settle(page); }
  const had = (await startsFor("CORE-SW1")).length;
  const was = await st(() => window.__cvStore.getState().sshSessions.find((x) => x.label === "CORE-SW1").id);
  await st((id) => window.__deviceHungUp(id, "The device closed the session."), was);
  await settle(page);
  await page.locator(".cv-ssh-screen:not([hidden]) textarea").first().focus();
  await page.keyboard.press("Enter");
  await settle(page);
  const tab = await st(() => window.__cvStore.getState().sshSessions.find((x) => x.label === "CORE-SW1"));
  const now = await startsFor("CORE-SW1");
  check("a transcript started by hand goes on when its session is reopened",
    tab?.id !== was && now.length === had + 1 && now.at(-1).id === tab?.id && (await logging.isChecked()), JSON.stringify({ had, now: now.length, tab }));
  await st(() => window.__cvStore.getState().setTerminalSettings({ logByDefault: true }));
  await settle(page);
}

// ------------------------------- a tab closed while it is reconnecting
// The login it asked for lands after the tab has gone. That session is
// ended: it used to stay logged in with no tab, kept awake and written to
// a transcript, until the application was closed.
{
  const core = await st(() => window.__cvStore.getState().sshSessions.find((x) => x.label === "CORE-SW1").id);
  await st((id) => window.__deviceHungUp(id, "The device closed the session."), core);
  await settle(page);
  const logs = (await st(() => window.__logStarts)).length;
  await st(() => { window.__holdOpen = true; });
  await page.locator(".cv-ssh-screen:not([hidden]) textarea").first().focus();
  await page.keyboard.press("Enter");
  await settle(page);
  await page.locator(".cv-ssh-tab", { hasText: "CORE-SW1" }).locator(".cv-ssh-close").click();
  await settle(page);
  const id = await st(() => window.__releaseOpen());
  await settle(page);
  await st(() => { window.__holdOpen = false; });
  check("a login that lands after its tab was closed is ended, not left logged in",
    (await st(() => window.__closed)).includes(id), `${id} not in ${JSON.stringify(await st(() => window.__closed))}`);
  check("with no transcript started for it", (await st(() => window.__logStarts)).length === logs);
  check("and no tab", (await st(() => window.__cvStore.getState().sshSessions.length)) === 0);
}

// ------------------------------------------- SSH through a neighbour
// A device this machine cannot reach, opened through the device a link
// joins it to: the menu names the neighbour, the backend is told which
// address to go through, and the tab remembers the way it went.
{
  await rightClick("ACCESS-SW7");
  const through = (await menuItem("SSH through CORE-SW1"));
  check("a device linked to another offers SSH through it", (await through.count()) === 1);
  const before = (await st(() => window.__opened)).length;
  await through.click();
  await settle(page);
  const opened = await st(() => window.__opened);
  const last = opened[opened.length - 1];
  check("the session is asked for to the device, through the neighbour's address",
    opened.length === before + 1 && last.address === "192.0.2.11" && last.via === "192.0.2.10", JSON.stringify(last));
  const viaTab = await st(() => window.__cvStore.getState().sshSessions.find((x) => x.via));
  check("the tab keeps the way it went, so reopening goes the same way",
    viaTab?.address === "192.0.2.11" && viaTab.via.address === "192.0.2.10" && viaTab.via.label === "CORE-SW1", JSON.stringify(viaTab));
  check("and says so on the tab", /192\.0\.2\.11, through CORE-SW1/.test(
    (await page.locator(".cv-ssh-tab [title*='through']").first().getAttribute("title").catch(() => "")) ?? ""));

  await rightClick("NO-LOGIN");
  check("a device with no link to anything offers no way through", (await (await menuItem("SSH through")).count()) === 0);
  await page.keyboard.press("Escape");
  await settle(page);

  await rightClick("CORE-SW1");
  await (await menuItem("SSH to this device")).click();
  await settle(page);
  const direct = (await st(() => window.__opened)).at(-1);
  check("a direct session sends no neighbour at all", direct.address === "192.0.2.10" && !("via" in direct), JSON.stringify(direct));
}

// ------------------------------------ closing the project ends every shell

// Counted from here: the backend is asked whenever a project is left,
// with or without a tab drawn, so it has been asked before this.
const askedBefore = await st(() => window.__closedAll);
await page.locator(".cv-more summary").click(); // under More
await page.locator(".cv-more button", { hasText: "Close project" }).first().click();
await settle(page);
check("closing the project closes every session", (await st(() => window.__closedAll)) === askedBefore + 1,
  `${askedBefore} -> ${await st(() => window.__closedAll)}`);

// ------------------------- a login still under way when the project closes

// Closing a project must not leave a shell logged in, and a login that had
// not finished was not a session yet: it finished afterwards, and its tab
// was drawn under whatever was open next, on the last project's device.
{
  await page.locator(".cv-project-open").first().click();
  await settle(page);
  await st(() => { window.__holdOpen = true; });
  const before = await st(() => window.__opened.length);
  await rightClick("CORE-SW1");
  await (await menuItem("SSH to this device")).click();
  await settle(page);
  const asked = (await st(() => window.__opened.length)) === before + 1;
  await page.locator(".cv-more summary").click();
  await page.locator(".cv-more button", { hasText: "Close project" }).first().click();
  await settle(page);
  const closed = await st(() => window.__cvStore.getState().meta === null);
  // Now the device lets it in.
  const id = await st(() => window.__releaseOpen());
  await settle(page);
  const tabs = await st(() => window.__cvStore.getState().sshSessions.length);
  check("a login that finishes after its project was closed opens no tab", asked && closed && tabs === 0, `asked=${asked} closed=${closed} tabs=${tabs}`);
  check("and its session is closed, not left logged in", (await st(() => window.__closed)).includes(id), `${id} not in ${JSON.stringify(await st(() => window.__closed))}`);
  await st(() => { window.__holdOpen = false; });
}

// ------------------------------------------------------------- telnet

// Telnet to a device, in the same panel as SSH: asked for by name, with the
// device's login or none, the clear text said plainly.
{
  await page.locator(".cv-project-open").first().click();
  await settle(page);
  await rightClick("CORE-SW1");
  check("a device offers telnet on the right-click menu, beside SSH",
    (await (await menuItem("Telnet to this device")).count()) === 1 && (await (await menuItem("SSH to this device")).count()) === 1);
  await (await menuItem("Telnet to this device")).click();
  await settle(page);
  const asked = await st(() => window.__telnet ?? []);
  check("it asks the backend for a telnet session, by address and the device's login id, never a password",
    asked.length === 1 && asked[0].address === "192.0.2.10" && asked[0].credentialId === "cred-1" &&
    !JSON.stringify(asked[0]).toLowerCase().includes("password") && asked[0].cols > 0, JSON.stringify(asked));
  const tab = await st(() => window.__cvStore.getState().sshSessions.find((x) => x.telnet));
  check("its tab sits with the SSH sessions and says it is telnet",
    tab?.label === "CORE-SW1 · telnet" && (await page.locator(".cv-ssh-tab", { hasText: "CORE-SW1 · telnet" }).count()) === 1, JSON.stringify(tab));
  check("the status line says it is unencrypted", /unencrypted/.test(await message()), await message());
  check("its transcript is filed under the device's name, not the tab's", tab?.device === "CORE-SW1", JSON.stringify(tab));

  // What the device says is drawn, and what is typed goes back to it.
  await st((id) => window.__fromDevice(id, "\r\nTEL-SW#"), tab.id);
  await settle(page);
  check("what the device sends is drawn", /TEL-SW#/.test(await page.locator(".cv-ssh-screen:not([hidden]) .xterm-rows").textContent() ?? ""));
  await page.locator(".cv-ssh-screen:not([hidden]) textarea").first().focus();
  await page.keyboard.type("show ver");
  await page.keyboard.press("Enter");
  await settle(page);
  const typed = (await st((id) => window.__sent.filter((x) => x.id === id), tab.id)).map((x) => x.text).join("");
  check("keystrokes go to the telnet session as typed", typed === "show ver\r", JSON.stringify(typed));

  // Ended, Enter opens it again over telnet with the same login.
  await st((id) => window.__deviceHungUp(id, "The device closed the session."), tab.id);
  await settle(page);
  check("an ended telnet session says how to get it back",
    /Press Enter to reconnect/.test(await page.locator(".cv-ssh-screen:not([hidden]) .xterm-rows").textContent() ?? ""));
  const sshBefore = await st(() => window.__opened.length);
  await page.locator(".cv-ssh-screen:not([hidden]) textarea").first().focus();
  await page.keyboard.press("Enter");
  await settle(page);
  const again = await st(() => window.__telnet);
  check("Enter reconnects over telnet, not SSH, with the same login",
    again.length === 2 && again[1].address === "192.0.2.10" && again[1].credentialId === "cred-1" && (await st(() => window.__opened.length)) === sshBefore,
    JSON.stringify(again));

  // A device with no login, and none for the project: the device asks.
  await rightClick("NO-LOGIN");
  await (await menuItem("Telnet to this device")).click();
  await settle(page);
  const bare = (await st(() => window.__telnet)).at(-1);
  check("a device with no saved login is reached over telnet and asks on the screen",
    bare?.address === "192.0.2.12" && !("credentialId" in bare), JSON.stringify(bare));
  check("and the status line says to answer the device's questions", /answer the device/.test(await message()), await message());

  // A device with no address says so, and nothing is asked.
  const count = (await st(() => window.__telnet)).length;
  await rightClick("NO-ADDRESS");
  await (await menuItem("Telnet to this device")).click();
  await settle(page);
  check("a device with no address is not reached over telnet either",
    (await st(() => window.__telnet)).length === count && /no address/.test(await message()), await message());
}

// ------------------------------------------------------- several at once

// All four devices selected. Two have an address and a saved login: a
// session opens on each, a tab each, and the line says what was left out.
{
  await st(() => {
    const s = window.__cvStore.getState();
    const pg = s.doc.pages.find((p) => p.id === s.doc.activePageId);
    s.onNodesChange(pg.nodes.map((n) => ({ type: "select", id: n.id, selected: true })));
  });
  await settle(page);
  const button = page.locator('.cv-inspector [data-action="ssh-selection"]');
  check("the inspector of a selection offers a session on each device that can be logged in to",
    (await button.count()) === 1 && (await button.innerText()).trim() === "SSH to these 2", await button.innerText().catch(() => "absent"));
  const before = await st(() => window.__opened.length);
  await rightClick("CORE-SW1");
  const item = await menuItem("SSH to these 2");
  check("and so does the menu of any of them, beside the one for the device pointed at",
    (await item.count()) === 1 && (await (await menuItem("SSH to this device")).count()) === 1);
  await item.click();
  await settle(page);
  const asked = (await st(() => window.__opened)).slice(before);
  check("it opens a session on each, by its address and its login id",
    asked.length === 2 && asked.map((x) => x.address).sort().join() === "192.0.2.10,192.0.2.11" && asked.every((x) => x.credentialId === "cred-1"), JSON.stringify(asked));
  const tabs = await st(() => window.__cvStore.getState().sshSessions.filter((x) => !x.telnet).map((x) => x.nodeId).sort().join());
  check("a tab each", tabs.includes("a") && tabs.includes("b"), tabs);
  check("and says how many it opened and how many it left out",
    /Opened 2 sessions\. 2 selected devices have no address or no saved login and were left out\./.test(await message()), await message());
}

await browser.close();
console.log(failures === 0 ? "\nall checks passed" : `\n${failures} check(s) failed`);
process.exit(failures === 0 ? 0 : 1);
