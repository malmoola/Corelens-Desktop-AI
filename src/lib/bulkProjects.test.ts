import { describe, expect, it } from 'vitest';

import { BULK_FORMS, bulkFile, bulkName } from './bulkProjects';
import { emptyDocument, parseProjectPackage } from '../state/store';

const source = (vault?: unknown) => ({
  pkg: { meta: { id: 'p1', name: 'Main Site / North', customer: '', site: '', ticket: '', engineer: '', description: '', createdAt: 1, updatedAt: 1, archived: false }, documentVersion: 1, document: emptyDocument() },
  workspace: { name: 'Example Customer', localOnly: false, assistants: true },
  vault,
});

describe('several projects in one of three forms', () => {
  it('offers exactly the three forms a project offers inside it', () => {
    expect(BULK_FORMS).toEqual(['package', 'withCredentials', 'versionControl']);
  });

  it('names each file after its project, the credentials form saying so', () => {
    expect(bulkName('Main Site / North', 'package')).toBe('main-site-north');
    expect(bulkName('Main Site / North', 'withCredentials')).toBe('main-site-north-with-credentials');
    expect(bulkName('???', 'versionControl')).toBe('project');
  });

  it('a package carries its workspace and never a vault', async () => {
    const f = await bulkFile(source({ credentials: [] }), 'package');
    const json = JSON.parse(f.json) as Record<string, unknown>;
    expect(f.yaml).toBeNull();
    expect(json.vault).toBeUndefined();
    expect(json.workspace).toEqual({ name: 'Example Customer', localOnly: false, assistants: true });
  });

  it('a package with credentials carries the vault read for it', async () => {
    const f = await bulkFile(source({ credentials: [{ id: 'c1' }] }), 'withCredentials');
    expect((JSON.parse(f.json) as { vault: unknown }).vault).toEqual({ credentials: [{ id: 'c1' }] });
  });

  it('a project with no saved login is written as a package without credentials, whichever was asked for', async () => {
    const f = await bulkFile(source({ vaultVersion: 1, salt: 's', verifier: 'v', credentials: [] }), 'withCredentials');
    expect(f.name).toBe('main-site-north');
    expect('vault' in (JSON.parse(f.json) as object)).toBe(false);
  });

  it('a file whose sealed credentials are empty is read as one that carries none', () => {
    const text = (credentials: unknown[]) => JSON.stringify({ ...source().pkg, vault: { vaultVersion: 1, salt: 's', verifier: 'v', credentials } });
    expect(parseProjectPackage(text([])).vault).toBeUndefined();
    expect(parseProjectPackage(text([{ id: 'c1' }])).vault).toBeDefined();
  });

  it('a folder for version control has its readable copy and never a vault', async () => {
    const f = await bulkFile(source({ credentials: [{ id: 'c1' }] }), 'versionControl');
    expect(f.yaml).toContain('Main Site / North');
    expect((JSON.parse(f.json) as Record<string, unknown>).vault).toBeUndefined();
  });
});

describe('a file read for import that is not a project', () => {
  it('says why in plain words, never the engine’s parse error', async () => {
    const { vi } = await import('vitest');
    const { ipc } = await import('./ipc');
    const { readProjectFiles } = await import('./bulkProjects');
    const { t } = await import('../i18n');
    vi.spyOn(ipc, 'logClientError').mockResolvedValue();
    const read = vi.spyOn(ipc, 'readImport').mockImplementation(async (path: string) =>
      path.endsWith('notes.txt') ? 'this is a note, not a project' : JSON.stringify({ meta: {}, document: null }));
    const [text, empty] = await readProjectFiles(['/example/notes.txt', '/example/empty.json']);
    expect(text?.problem).toBe(t('problem.notAProjectFile'));
    expect(empty?.problem).toBe(t('problem.noProjectName'));
    for (const f of [text, empty]) expect(f?.problem).not.toMatch(/JSON|Unexpected|metadata/);
    read.mockRestore();
  });
});

describe('the passphrase of several files', () => {
  it('is tried on each before anything is made, and says which it does not open', async () => {
    const { vi } = await import('vitest');
    const { ipc } = await import('./ipc');
    const { loginsNotOpened } = await import('./bulkProjects');
    const file = (name: string, vault?: unknown) => ({ path: `/example/${name}`, problem: null, pkg: { ...source().pkg, meta: { ...source().pkg.meta, name }, vault } }) as never;
    const tried = vi.spyOn(ipc, 'importVault').mockImplementation(async (vault) => {
      if (vault === 'other') throw 'That passphrase does not unlock this vault.';
      return { count: 1, ids: {} };
    });
    const files = [file('Alpha', 'mine'), file('Beta', 'other'), file('Gamma')];
    expect(await loginsNotOpened(files, 'a phrase')).toEqual({ names: ['Beta'], why: 'That passphrase does not unlock this vault' });
    expect(tried.mock.calls.map((c) => c[2])).toEqual([true, true]);
    expect(await loginsNotOpened([files[0]!, files[2]!], 'a phrase')).toBeNull();
    tried.mockRestore();
  });
});
