import { existsSync, readdirSync, statSync } from 'fs';
import { fileURLToPath } from 'url';
import { describe, expect, it } from 'vitest';
import { readText } from './sourceText.fixture';

/**
 * This version does not work on Windows servers, and no part of that work
 * is left in the tree: not its crate, not its module, not the assistant's
 * tool, not its setting. Checked here so that none of it comes back by a
 * merge or a half-finished change.
 */
const root = fileURLToPath(new URL('../..', import.meta.url));
const read = (p: string) => readText(`${root}/${p}`);

/** The folders whose source is built into the application or drives it. */
const SOURCE = ['src', 'src-tauri/src', 'src-tauri/fixtures', 'crates', 'isolation', 'e2e', 'scripts', '.github'];
const SKIPPED = new Set(['node_modules', 'target', 'dist']);
/** What named the removed parts: the crate, the tool, the setting, the component. */
const GONE = ['corelens-winrm', 'corelens_winrm', 'run_windows_read', 'windowsHttpServers', 'WindowsTransport'];
const THIS = 'src/lib/noWindowsServers.test.ts';

function files(dir: string): string[] {
  const out: string[] = [];
  for (const name of readdirSync(`${root}/${dir}`)) {
    if (SKIPPED.has(name)) continue;
    const path = `${dir}/${name}`;
    if (statSync(`${root}/${path}`).isDirectory()) out.push(...files(path));
    else if (/\.(rs|ts|tsx|js|mjs|json|toml|ya?ml|css|sh|ps1)$/.test(name)) out.push(path);
  }
  return out;
}

describe('working on Windows servers is no part of this version', () => {
  it('has neither the crate nor the module', () => {
    expect(existsSync(`${root}/crates/corelens-winrm`)).toBe(false);
    expect(existsSync(`${root}/src-tauri/src/windows`)).toBe(false);
    expect(existsSync(`${root}/src-tauri/src/windows.rs`)).toBe(false);
    expect(read('src-tauri/src/main.rs')).not.toMatch(/^\s*mod windows;/m);
  });

  it('names the crate in no manifest and in no lock file', () => {
    for (const manifest of ['Cargo.toml', 'src-tauri/Cargo.toml', 'Cargo.lock']) {
      expect(read(manifest), manifest).not.toMatch(/corelens-winrm/);
    }
  });

  it('names the crate, the tool, the setting and the component nowhere in the source', () => {
    const all = SOURCE.filter((d) => existsSync(`${root}/${d}`)).flatMap(files).filter((f) => f !== THIS);
    expect(all.length).toBeGreaterThan(500);
    const found: string[] = [];
    for (const file of all) {
      const text = read(file);
      for (const word of GONE) if (text.includes(word)) found.push(`${file}: ${word}`);
    }
    expect(found).toEqual([]);
  });

  it('offers a plan no step for a Windows server, and refuses one that has it', () => {
    expect(read('src-tauri/src/plan/model.rs')).not.toMatch(/\bWindows\b/);
    const tools = read('crates/corelens-mcp/src/tools.rs');
    expect(tools).toContain('"enum": ["config", "command", "certificate", "check"]');
    const rules = read('src-tauri/src/plan/rules.rs');
    expect(rules).toContain('does not work on Windows servers');
    expect(read('src-tauri/src/plan/mod.rs').match(/rules::for_windows\(/g)).toHaveLength(2);
  });

  it('offers no login for a Windows server to be saved', () => {
    expect(read('src/components/VaultSettings.tsx')).not.toMatch(/value="windows"/);
    expect(read('src-tauri/src/vault_commands.rs')).toContain('if credential.kind == NOT_USED');
  });
});
