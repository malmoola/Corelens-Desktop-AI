/**
 * The isolation frame's rules: the command table cannot fall
 * behind the backend, and what the rules let through and refuse.
 */
import { readdirSync } from 'fs';
import { join } from 'path';
import { describe, expect, it } from 'vitest';
import { readText } from './sourceText.fixture';

interface Rules {
  COMMANDS: Record<string, string[]>;
  PLUGINS: string[];
  check: (message: unknown) => string | null;
  guard: (message: Record<string, unknown>) => Record<string, unknown>;
}

const root = new URL('../../', import.meta.url);
const read = (path: string) => readText(new URL(path, root));

const rules: Rules = (() => {
  const scope: { corelensIsolation?: Rules } = {};
  // The file as the frame loads it, run against a stand-in for `window`.
  new Function('window', read('isolation/rules.js'))(scope);
  return scope.corelensIsolation!;
})();

/** Every `#[tauri::command]` and the names the page sends its arguments by. */
function backendCommands(): Map<string, string[]> {
  const out = new Map<string, string[]>();
  const dir = new URL('src-tauri/src/', root);
  // Modules in folders of their own (`mcp/`) register commands too.
  const files = readdirSync(dir, { recursive: true, encoding: 'utf8' }).filter((f) => f.endsWith('.rs'));
  for (const file of files) {
    const src = readText(new URL(file.replaceAll('\\', '/'), dir));
    const re = /#\[tauri::command[^\]]*\]\s*(?:#\[[^\]]*\]\s*)*pub (?:async )?fn (\w+)\s*(?:<[^>]*>)?\(([\s\S]*?)\)\s*(?:->|\{)/g;
    for (const m of src.matchAll(re)) {
      const params = m[2]!.replace(/\/\/[^\n]*/g, '').split(/,(?![^<]*>)/).map((p) => p.trim()).filter((p) => p.includes(':'));
      const args = params
        .filter((p) => !/State<|AppHandle|Window/.test(p))
        .map((p) => p.split(':')[0]!.trim().replace(/^mut\s+/, '').replace(/^_/, '').replace(/_([a-z0-9])/g, (_, c: string) => c.toUpperCase()));
      out.set(m[1]!, args);
    }
  }
  return out;
}

describe('the isolation rules', () => {
  it('know every command the backend registers, by its own argument names', () => {
    const backend = backendCommands();
    const handler = /generate_handler!\[([\s\S]*?)\]/.exec(read('src-tauri/src/main.rs'))![1]!;
    const registered = handler.split(',').map((s) => s.trim().split('::').pop()!).filter(Boolean);
    expect(Object.keys(rules.COMMANDS).sort()).toEqual([...registered].sort());
    for (const name of registered) expect(rules.COMMANDS[name], name).toEqual(backend.get(name));
  });

  it('let the app\'s own calls through untouched', () => {
    const ok = { cmd: 'start_crawl', callback: 1, error: 2, options: {}, payload: { input: { seed: '192.0.2.1' }, credentials: { username: 'u', password: 'p' }, fallbackCredentials: [] } };
    expect(rules.check(ok)).toBeNull();
    expect(rules.guard(ok)).toBe(ok);
    expect(rules.check({ cmd: 'list_projects', callback: 1, error: 2, payload: {} })).toBeNull();
    expect(rules.check({ cmd: 'plugin:dialog|open', callback: 1, error: 2, payload: { options: { multiple: false } } })).toBeNull();
  });

  // On a Mac the page has no print of its own: the application replaces
  // `window.print` with this command. Refused here, Print did nothing.
  it('let the page print', () => {
    expect(rules.check({ cmd: 'plugin:webview|print', callback: 1, error: 2, payload: {} })).toBeNull();
    const granted: string[] = JSON.parse(readText(join(process.cwd(), 'src-tauri/capabilities/default.json'))).permissions;
    expect(granted).toContain('core:webview:allow-print');
  });

  // A presentation is shown on the window's full screen. Refused here, or
  // not granted, it would stay in its frame.
  it('let a presentation fill the screen, and the main window do nothing else', () => {
    const at = (payload: unknown, cmd = 'plugin:window|set_fullscreen') => rules.check({ cmd, callback: 1, error: 2, payload });
    expect(at({ label: 'main', value: true })).toBeNull();
    expect(at({ label: 'main', value: false })).toBeNull();
    for (const bad of [undefined, null, [], {}, { label: 'panel-crash', value: true }, { label: 'main', value: 'yes' }, { label: 'main', value: true, monitor: 1 }]) {
      expect(at(bad), JSON.stringify(bad)).toMatch(/main window, on or off/);
    }
    for (const cmd of ['set_position', 'set_size', 'close', 'hide', 'set_always_on_top', 'set_simple_fullscreen', 'set_fullscreen_on_monitor']) {
      expect(at({ label: 'main', value: true }, `plugin:window|${cmd}`), cmd).toMatch(/no use for/);
    }
    expect(rules.check({ cmd: 'window_full_screen', callback: 1, error: 2, payload: {} })).toBeNull();
    const capability = JSON.parse(readText(join(process.cwd(), 'src-tauri/capabilities/default.json'))) as { windows: string[]; permissions: string[] };
    expect(capability.windows).toEqual(['main']);
    expect(capability.permissions.filter((p) => p.startsWith('core:window:'))).toEqual(['core:window:allow-set-title', 'core:window:allow-set-fullscreen']);
  });

  it('refuse what the page has no business sending', () => {
    const at = (payload: unknown, cmd = 'save_export') => rules.check({ cmd, callback: 1, error: 2, payload });
    expect(rules.check({ cmd: 'drop_everything', callback: 1, error: 2, payload: {} })).toMatch(/no command called drop_everything/);
    // A rollback is only ever planned, as a proposal to approve; the command
    // that once carried one out from the page is gone.
    expect(rules.check({ cmd: 'change_rollback', callback: 1, error: 2, payload: { id: 'c0ffee01', seq: 0 } })).toMatch(/no command called change_rollback/);
    expect(rules.check({ cmd: 'change_plan_rollback', callback: 1, error: 2, payload: { id: 'c0ffee01', seq: 0 } })).toBeNull();
    expect(rules.check({ cmd: 'plugin:shell|execute', callback: 1, error: 2, payload: {} })).toMatch(/no use for plugin:shell\|execute/);
    expect(at({ token: 't', contentsB64: '', extra: 1 })).toMatch(/sends "extra"/);
    expect(at([1, 2])).toMatch(/not named/);
    expect(at(JSON.parse('{"token":"t","contentsB64":{"__proto__":{"polluted":true}}}'))).toMatch(/__proto__/);
    let deep: unknown = 'x';
    for (let i = 0; i < 80; i += 1) deep = [deep];
    expect(at({ token: deep, contentsB64: '' })).toMatch(/nested too deeply/);
    expect(rules.check(null)).toMatch(/names no command/);
  });

  it('send a refusal on as ipc_refused, keeping the callbacks so the call fails', () => {
    const out = rules.guard({ cmd: 'save_export', callback: 7, error: 8, options: { headers: {} }, payload: { token: 't', injected: true } });
    expect(out).toMatchObject({ cmd: 'ipc_refused', callback: 7, error: 8, payload: { command: 'save_export' } });
    expect(String((out.payload as { reason: string }).reason)).toMatch(/injected/);
    expect(rules.check(out)).toBeNull();
  });

  it('never throw, whatever arrives', () => {
    const shapes: unknown[] = [undefined, 0, 'x', [], {}, { cmd: 1 }, { cmd: 'save_export', payload: 5 }, { cmd: 'save_export', payload: new Uint8Array(4) }, { cmd: 'plugin:event|listen', payload: { event: 'e', handler: 1 } }];
    for (let i = 0; i < 2000; i += 1) {
      const cmds = Object.keys(rules.COMMANDS);
      const random = (depth: number): unknown => {
        const r = Math.random();
        if (depth > 3 || r < 0.3) return [null, true, 1.5, 'text', ''][Math.floor(Math.random() * 5)];
        if (r < 0.6) return Array.from({ length: Math.floor(Math.random() * 4) }, () => random(depth + 1));
        return Object.fromEntries(Array.from({ length: Math.floor(Math.random() * 4) }, () => [Math.random().toString(36).slice(2, 7), random(depth + 1)]));
      };
      shapes.push({ cmd: cmds[Math.floor(Math.random() * cmds.length)], callback: 1, error: 2, payload: random(0) });
    }
    for (const s of shapes) expect(() => rules.guard(s as Record<string, unknown>)).not.toThrow();
  });
});
