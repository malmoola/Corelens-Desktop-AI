import { describe, expect, it } from 'vitest';

import type { LedgerChainCheck } from '../lib/ipc';
import { canSignFromHere, chainLabel, chainVerdict } from './AuditVerify';

const when = () => 'then';
const chain = (over: Partial<LedgerChainCheck>): LedgerChainCheck => ({
  name: 'project:p1', records: 12, ok: false,
  chain: { checked: 12, broken: null, erased: [], pruned: null },
  problem: { kind: 'noSignedCheckpoint' }, lastSigned: null,
  checkpoints: 0, pinnedCheckpoints: 0, unsignedAfter: 12, owed: [], ...over,
});

describe('what the page says of a chain nothing signs', () => {
  it('is whole and not signed yet, where none was ever signed', () => {
    expect(chainVerdict(chain({ unsigned: 'notYet' }), when)).toMatch(/^Whole, and not signed yet: its 12 records/);
    expect(chainVerdict(chain({ unsigned: 'notYet', records: 1 }), when)).toMatch(/^Whole, and not signed yet: its 1 record is/);
  });
  it('is not intact where its checkpoint may have been removed, or nobody can tell', () => {
    expect(chainVerdict(chain({ unsigned: 'missing' }), when)).toMatch(/^Not intact: .*missing/);
    expect(chainVerdict(chain({ unsigned: 'unknown' }), when)).toMatch(/^Not intact: /);
    expect(chainVerdict(chain({}), when)).toMatch(/^Not intact: /);
  });
  it('is not intact where signatures are missing, whatever is left of them', () => {
    const left = chain({ unsigned: 'missing', problem: null, checkpoints: 1, lastSigned: { headSeq: 5, atMs: 1, reason: 'test', fingerprint: 'ab' } });
    expect(chainVerdict(left, when)).toMatch(/^Not intact: .*missing/);
    expect(canSignFromHere(left)).toBe(true);
    expect(canSignFromHere(chain({ unsigned: 'notYet' }))).toBe(false);
  });
  it('says what a checkpoint that is left contradicts first, which signing again could not mend', () => {
    const cut = chain({ unsigned: 'missing', problem: { kind: 'truncated', signedHeadSeq: 9, chainEndsAt: 5, atMs: 1 } });
    expect(chainVerdict(cut, when)).toMatch(/cut off the end/);
    expect(canSignFromHere(cut)).toBe(false);
  });
  it('is never plainly intact once it was signed from a record on', () => {
    const again = chain({ ok: true, problem: null, checkpoints: 1, signedFrom: { seq: 13, atMs: 1 }, lastSigned: { headSeq: 13, atMs: 1, reason: 'test', fingerprint: 'ab' } });
    expect(chainVerdict(again, when)).toMatch(/^Intact from record 13 on: signatures before it were missing/);
  });
  it('is broken first, whatever signs it', () => {
    const broken = { checked: 2, broken: { seq: 3, reason: { kind: 'altered' as const } }, erased: [], pruned: null };
    expect(chainVerdict(chain({ chain: broken, problem: null }), when)).toMatch(/^Broken at record 3/);
  });
});

describe('how a chain is named', () => {
  it('is the open project\'s, a named one\'s, or a deleted one\'s at the application\'s scope', () => {
    expect(chainLabel('app', 'app', {})).toBe('The application:');
    expect(chainLabel('project:p1', 'project', {})).toBe('This project:');
    expect(chainLabel('project:p1', 'workspace', { 'project:p1': 'Site A' })).toBe('Site A:');
    expect(chainLabel('project:p9', 'app', {})).toBe('A deleted project, p9:');
  });
});
