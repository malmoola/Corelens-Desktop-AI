import { existsSync, readdirSync, statSync } from 'fs';
import { fileURLToPath } from 'url';
import { describe, expect, it } from 'vitest';
import { readText } from './sourceText.fixture';

/**
 * A Windows server is reached over SSH and no other way. The earlier
 * transport, its crate, its setting, its inspector switch and its terminal
 * tab are gone, and none of them comes back by a merge or a half-finished
 * change: this fails on the first name of theirs found in the source.
 */
const root = fileURLToPath(new URL('../..', import.meta.url));
const read = (p: string) => readText(`${root}/${p}`);

/** The folders whose source is built into the application or drives it. */
const SOURCE = ['src', 'src-tauri/src', 'src-tauri/examples', 'src-tauri/fixtures', 'crates', 'isolation', 'e2e', 'scripts', '.github'];
const SKIPPED = new Set(['node_modules', 'target', 'dist']);
const THIS = 'src/lib/windowsOverSshOnly.test.ts';

/** What named the removed parts: the crate, the setting, the component, the command. */
const GONE = ['corelens-winrm', 'corelens_winrm', 'windowsHttpServers', 'WindowsTransport', 'windows_open', 'windowsOpen', 'HTTP_SERVERS', 'http_allowed'];
/** The removed transport and the sign-in it carried, in any spelling. */
const WORDS = /winrm|wsman|ntlm|\bmd4\b/i;
/**
 * Where the transport's name is still written, and why: it is a port a
 * sweep names and a sign that a host is a Windows computer, and a plan is
 * refused a line that touches that service on a server. None of them
 * speaks it.
 */
const NAMED_ONLY = new Set([
  'crates/corelens-probe/src/ports.rs',
  'crates/corelens-discover/src/windowshost.rs',
  'src-tauri/src/plan/line.rs',
  'src-tauri/src/plan/rules.rs',
]);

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

const all = SOURCE.filter((d) => existsSync(`${root}/${d}`)).flatMap(files).filter((f) => f !== THIS);

describe('a Windows server is reached over SSH and no other way', () => {
  it('has no crate for another transport', () => {
    expect(existsSync(`${root}/crates/corelens-winrm`)).toBe(false);
    for (const manifest of ['Cargo.toml', 'src-tauri/Cargo.toml', 'Cargo.lock']) {
      expect(read(manifest), manifest).not.toMatch(/corelens-winrm|name = "md4"/);
    }
  });

  it('names the removed crate, setting, component and command nowhere in the source', () => {
    expect(all.length).toBeGreaterThan(500);
    const found: string[] = [];
    for (const file of all) {
      const text = read(file);
      for (const word of GONE) if (text.includes(word)) found.push(`${file}: ${word}`);
    }
    expect(found).toEqual([]);
  });

  it('speaks no other remote-management protocol and holds no sign-in of its kind', () => {
    const found = all.filter((f) => !NAMED_ONLY.has(f) && WORDS.test(read(f)));
    expect(found).toEqual([]);
    // The files that name it do so as a port, a sign or a refusal: none
    // builds a request for it.
    for (const file of NAMED_ONLY) {
      expect(read(file), file).not.toMatch(/schemas\.microsoft\.com|<s:Envelope|Authorization:/);
    }
  });

  it('keeps the read tool and sends it over SSH', () => {
    const tools = read('crates/corelens-mcp/src/tools.rs');
    expect(tools).toContain('name: "run_windows_read"');
    expect(tools).toMatch(/Signs in to a Windows server over SSH/);
    const session = read('src-tauri/src/windows/session.rs');
    expect(session).toContain('corelens_discover::ssh');
    expect(read('src-tauri/src/windows/mod.rs')).toContain('pub const OVER: &str = "ssh";');
    // The terminal's session on a server is an SSH session like any other.
    expect(read('src-tauri/src/terminal.rs')).not.toMatch(/Line::Windows/);
  });

  it('offers nothing to choose about how a server is reached', () => {
    const inspector = read('src/components/inspector/WindowsServer.tsx');
    expect(inspector).not.toMatch(/<input|setSetting/);
    expect(read('src/lib/ipc.ts')).toMatch(/transport\?: 'ssh' \| ''/);
  });
});
