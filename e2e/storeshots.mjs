// Screenshots for a store listing, at a Mac App Store size (2880×1800:
// 1440×900 at twice the pixels), from the application's own samples. The
// samples are invented names and documentation addresses; nothing else is
// shown. The backend is stubbed, as in the other harnesses, and the health
// of each check is given by hand so the diagram shows live state.
//
//     npm run dev            # in another terminal
//     OUT=/some/folder node e2e/storeshots.mjs
import { chromium } from "playwright";
import { mkdirSync } from "fs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const OUT = process.env.OUT ?? "store-shots";
mkdirSync(OUT, { recursive: true });

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1440, height: 900 }, deviceScaleFactor: 2 });
await page.addInitScript(() => {
  const listeners = {}, callbacks = {};
  let next = 1;
  let saved = null;
  window.__cvEmit = (event, payload) => {
    const id = listeners[event];
    if (id && callbacks[id]) callbacks[id]({ event, id, payload });
  };
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback(cb) { const id = next++; callbacks[id] = cb; return id; },
    invoke(cmd, args) {
      if (cmd === "plugin:event|listen") { listeners[args.event] = args.handler; return Promise.resolve(next++); }
      if (cmd === "list_projects") return Promise.resolve(saved ? [saved.meta] : []);
      if (cmd === "save_project") { saved = args.package; return Promise.resolve(null); }
      if (cmd === "load_project") return Promise.resolve(saved);
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1", welcomeSeen: "1" });
      if (cmd === "app_info") return Promise.resolve({ version: "2.22.16", dataDir: "", documentVersion: 1, edition: "store" });
      if (cmd === "vault_status") return Promise.resolve({ exists: false, unlocked: false, credentials: 0, minimumPassphrase: 12 });
      if (cmd === "start_validation") return Promise.resolve({ session_id: "s1", project_id: args.projectId, state: "running", probe_count: args.probes.length });
      return Promise.resolve([]);
    },
  };
});
page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));

const shot = async (name) => {
  await page.waitForTimeout(900);
  await page.screenshot({ path: `${OUT}/${name}.png` });
  console.log(`${OUT}/${name}.png`);
};
const mode = async (label) => {
  await page.locator(".cv-nav-item", { hasText: new RegExp(`^${label}$`) }).first().click();
  await page.waitForTimeout(800);
};

await page.goto(URL, { waitUntil: "networkidle" });
await shot("1-start");

await page.locator(".cv-sample", { hasText: "Data centre and hybrid" }).click();
await page.waitForTimeout(1500);
await page.evaluate(() => window.__cvStore.getState().requestFit());
// Live state: every check up but one, which is down, as in a maintenance
// window when one link has not come back.
await page.locator("button", { hasText: "Start checks" }).first().click();
await page.waitForTimeout(600);
await page.evaluate(() => {
  const s = window.__cvStore.getState();
  const probes = s.doc.probes ?? [];
  probes.forEach((p, i) => window.__cvEmit("corelens://engine", {
    kind: "sample", session_id: "s1",
    status: i === 3 ? "down" : "healthy",
    result: { probe_id: p.id, timestamp_ms: Date.now(), outcome: i === 3 ? "timeout" : "success", rtt_ms: i === 3 ? null : 1 + (i % 5), resolved: [], summary: i === 3 ? "Request timed out" : "Reply", error_message: null },
  }));
});
// Diagram on the rail: the diagram alone, the panel folded to its strip.
await mode("Diagram");
await page.evaluate(() => {
  const s = window.__cvStore.getState();
  s.setPaletteOpen(false);
  s.setInspectorOpen(false);
});
await page.waitForTimeout(500);
await page.evaluate(() => window.__cvStore.getState().requestFit());
await page.waitForTimeout(500);
// The page holds room to grow; the devices sit in its upper half. One step
// in, and the view moved down to them.
await page.locator('[data-region="zoom-in"]').click();
await page.waitForTimeout(400);
await page.mouse.move(900, 300);
await page.mouse.wheel(0, -1);
await shot("2-diagram-live");
await page.evaluate(() => {
  const s = window.__cvStore.getState();
  s.setPaletteOpen(true);
  s.setInspectorOpen(true);
});
// The same page with the monitoring panel open: what is checked, and how.
await mode("Monitor");
await shot("6-monitor");

await mode("Addresses");
await shot("4-addresses");

await browser.close();
