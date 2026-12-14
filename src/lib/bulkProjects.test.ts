import { describe, expect, it } from 'vitest';

import { BULK_FORMS, bulkFile, bulkName } from './bulkProjects';
import { emptyDocument } from '../state/store';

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

  it('a package carries its workspace and never a vault', () => {
    const f = bulkFile(source({ credentials: [] }), 'package');
    const json = JSON.parse(f.json) as Record<string, unknown>;
    expect(f.yaml).toBeNull();
    expect(json.vault).toBeUndefined();
    expect(json.workspace).toEqual({ name: 'Example Customer', localOnly: false, assistants: true });
  });

  it('a package with credentials carries the vault read for it', () => {
    const f = bulkFile(source({ credentials: [{ id: 'c1' }] }), 'withCredentials');
    expect((JSON.parse(f.json) as { vault: unknown }).vault).toEqual({ credentials: [{ id: 'c1' }] });
  });

  it('a folder for version control has its readable copy and never a vault', () => {
    const f = bulkFile(source({ credentials: [{ id: 'c1' }] }), 'versionControl');
    expect(f.yaml).toContain('Main Site / North');
    expect((JSON.parse(f.json) as Record<string, unknown>).vault).toBeUndefined();
  });
});
