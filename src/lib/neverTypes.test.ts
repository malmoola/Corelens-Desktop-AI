/**
 * The assistants read a terminal; they never type into one. Nothing under
 * the backend's AI and MCP modules names the command that sends keystrokes
 * or the session's instruction channel, and in the window only the terminal
 * panel calls the send IPC. A source scan, so that the next file added
 * there is held to it too.
 */
import { readdirSync } from 'node:fs';
import { describe, expect, it } from 'vitest';
import { readText } from './sourceText.fixture';

const root = new URL('../../', import.meta.url);

function files(dir: string, keep: (name: string) => boolean): string[] {
  return readdirSync(new URL(dir, root), { recursive: true, encoding: 'utf8' })
    .map((f) => f.replaceAll('\\', '/'))
    .filter(keep)
    .map((f) => `${dir}${f}`);
}

const read = (path: string) => readText(new URL(path, root));

describe('the assistants never type into a terminal', () => {
  it('no backend AI or MCP module names ssh_send or the session instructions', () => {
    const rust = [...files('src-tauri/src/ai/', (f) => f.endsWith('.rs')), ...files('src-tauri/src/mcp/', (f) => f.endsWith('.rs'))];
    expect(rust.length).toBeGreaterThan(5);
    const naming = rust.filter((f) => /\bssh_send\b|\bInstruction::/.test(read(f)));
    expect(naming).toEqual([]);
  });

  it('only the terminal panel calls the send IPC', () => {
    // Every source file of the window, so that an AI component, the change
    // approval dialog, Diagnose or a helper any of them imports is held to
    // it: the IPC wrapper defines the call and the terminal panel makes it.
    const page = files('src/', (f) => /\.tsx?$/.test(f) && !/\.test\.tsx?$/.test(f));
    expect(page).toContain('src/components/AiChat.tsx');
    expect(page).toContain('src/components/ChangeApproval.tsx');
    const sending = page.filter((f) => /\bsshSend\b|['"]ssh_send['"]/.test(read(f)));
    expect(sending.sort()).toEqual(['src/components/SshPanel.tsx', 'src/lib/ipc.ts']);
  });

  it('no AI component imports the terminal panel', () => {
    const ai = files('src/components/', (f) => /^(?:.*\/)?(?:Ai[A-Z]\w*|ChangeApproval|DiagnosePanel)\.tsx?$/.test(f) || /copilot/i.test(f));
    expect(ai).toContain('src/components/DiagnosePanel.tsx');
    const importing = ai.filter((f) => /from ['"][./]*(?:components\/)?SshPanel['"]/.test(read(f)));
    expect(importing).toEqual([]);
  });
});
