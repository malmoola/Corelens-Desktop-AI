import { describe, expect, it } from 'vitest';

import { t } from '../i18n';
import { earlierEngineNote, keptByEarlierEngine, parsersDisagreed } from './collectionLog';

describe('the command log of a run an earlier version kept', () => {
  it('has nothing to show for a run this version made', () => {
    expect(keptByEarlierEngine([])).toBe(false);
    expect(keptByEarlierEngine([{ engine: 'rust' }, { engine: 'snmp' }, { engine: 'api' }, { engine: null }, {}])).toBe(false);
    expect(keptByEarlierEngine([{ engine: 'rust', shadow: null }])).toBe(false);
  });

  it('is told apart by one line the earlier Python session engine carried, or one two parsers read', () => {
    expect(keptByEarlierEngine([{ engine: 'rust' }, { engine: 'sidecar' }])).toBe(true);
    expect(keptByEarlierEngine([{ engine: 'rust', shadow: 'match' }])).toBe(true);
  });

  it('names the earlier Python session engine as that, never by the stored word', () => {
    const note = earlierEngineNote({ engine: 'sidecar' });
    expect(note).toBe(t('collect.enginePython'));
    expect(note).toBe('Python (earlier version)');
    expect(note).not.toMatch(/sidecar/i);
  });

  it('names the engine of the other lines of such a run, and leaves blank what came another way', () => {
    expect(earlierEngineNote({ engine: 'rust' })).toBe(t('collect.engineRust'));
    expect(earlierEngineNote({ engine: 'snmp' })).toBe('');
    expect(earlierEngineNote({ engine: null })).toBe('');
    expect(earlierEngineNote({})).toBe('');
  });

  it('says how two parsers compared, after the engine', () => {
    expect(earlierEngineNote({ engine: 'sidecar', shadow: 'mismatch' })).toBe(`${t('collect.enginePython')} · ${t('collect.parsersCompared', { verdict: 'mismatch' })}`);
    expect(earlierEngineNote({ engine: null, shadow: 'match' })).toBe(t('collect.parsersCompared', { verdict: 'match' }));
    expect(earlierEngineNote({ engine: 'sidecar', shadow: 'mismatch' })).toContain('mismatch');
  });

  it('marks a line whose parsers disagreed or failed, and no other', () => {
    expect(parsersDisagreed({ shadow: 'mismatch' })).toBe(true);
    expect(parsersDisagreed({ shadow: 'error' })).toBe(true);
    expect(parsersDisagreed({ shadow: 'match' })).toBe(false);
    expect(parsersDisagreed({ engine: 'sidecar' })).toBe(false);
  });
});
