import { existsSync, readdirSync, statSync } from 'fs';
import { fileURLToPath } from 'url';
import { describe, expect, it } from 'vitest';
import { readText } from './sourceText.fixture';

/**
 * A Windows server is reached over SSH. WinRM is used for a server only
 * where a person chose it in that server's inspector, and nothing else in
 * the application can choose it.
 */
const root = fileURLToPath(new URL('../..', import.meta.url));
const read = (p: string) => readText(`${root}/${p}`);

/** The folders whose source is built into the application or drives it. */
const SOURCE = ['src', 'src-tauri/src', 'src-tauri/examples', 'src-tauri/fixtures', 'crates', 'isolation', 'e2e', 'scripts', '.github'];
const SKIPPED = new Set(['node_modules', 'target', 'dist']);
const THIS = 'src/lib/windowsWays.test.ts';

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

/** The files that may speak WinRM: its crate, the one module that dials it, and what shows the choice. */
const SPEAKS = (f: string) => f.startsWith('crates/corelens-winrm/') || f.startsWith('src-tauri/src/windows/');

describe('a Windows server is reached over SSH unless WinRM was chosen for it', () => {
  it('speaks WinRM in its crate and the Windows module only', () => {
    expect(all.length).toBeGreaterThan(500);
    const found = all.filter((f) => !SPEAKS(f) && /corelens_winrm::(Session|Transport|Trust)/.test(read(f)));
    expect(found).toEqual([]);
    const envelopes = all.filter((f) => !f.startsWith('crates/corelens-winrm/') && /<s:Envelope|schemas\.microsoft\.com\/wbem/.test(read(f)));
    expect(envelopes).toEqual([]);
  });

  it('takes the way from the project setting, which only the inspector writes', () => {
    const naming = all.filter((f) => !/\.test\.tsx?$/.test(f) && !f.startsWith('e2e/') && read(f).includes('windowsWinRmServers'));
    expect(naming.sort()).toEqual([
      'src-tauri/src/windows/way.rs',
      'src/components/inspector/WindowsWay.tsx',
      'src/lib/ipc.ts',
      'src/lib/windowsWay.ts',
    ]);
    expect(read('src-tauri/src/windows/way.rs')).toMatch(/unwrap_or\(Over::Ssh\)/);
  });

  it('keeps the read tool over SSH by default, with no argument for another way', () => {
    const tools = read('crates/corelens-mcp/src/tools.rs');
    expect(tools).toContain('name: "run_windows_read"');
    expect(tools).toMatch(/Signs in to a Windows server over SSH/);
    expect(read('src-tauri/src/windows/session.rs')).toContain('corelens_discover::ssh');
  });
});
