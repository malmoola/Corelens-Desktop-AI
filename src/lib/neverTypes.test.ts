/**
 * The assistants read a terminal; they never type into one. Nothing under
 * the backend's AI and MCP modules names the command that sends keystrokes
 * or the session's instruction channel, and no AI or copilot component of
 * the window calls the send IPC. A source scan, so that the next file added
 * there is held to it too.
 */
import { readdirSync, readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';

const root = new URL('../../', import.meta.url);

function files(dir: string, keep: (name: string) => boolean): string[] {
  return readdirSync(new URL(dir, root), { recursive: true, encoding: 'utf8' })
    .map((f) => f.replaceAll('\\', '/'))
    .filter(keep)
    .map((f) => `${dir}${f}`);
}

const read = (path: string) => readFileSync(new URL(path, root), 'utf8');

describe('the assistants never type into a terminal', () => {
  it('no backend AI or MCP module names ssh_send or the session instructions', () => {
    const rust = [...files('src-tauri/src/ai/', (f) => f.endsWith('.rs')), ...files('src-tauri/src/mcp/', (f) => f.endsWith('.rs'))];
    expect(rust.length).toBeGreaterThan(5);
    const naming = rust.filter((f) => /\bssh_send\b|\bInstruction::/.test(read(f)));
    expect(naming).toEqual([]);
  });

  it('no AI or copilot component calls the send IPC', () => {
    const page = [
      ...files('src/components/', (f) => /^(?:.*\/)?Ai[A-Z]\w*\.tsx?$/.test(f) || /copilot/i.test(f)),
      ...files('src/lib/', (f) => /copilot/i.test(f) && !f.endsWith('.test.ts')),
    ];
    expect(page).toContain('src/components/AiChat.tsx');
    const sending = page.filter((f) => /\bsshSend\b|['"]ssh_send['"]/.test(read(f)));
    expect(sending).toEqual([]);
  });
});
