import { describe, expect, it } from 'vitest';
import type { CredentialSummary } from './ipc';
import { loginsInTurn } from './loginsInTurn';

const login = (id: string, more: Partial<CredentialSummary> = {}): CredentialSummary =>
  ({ id, label: id, kind: 'ssh', username: 'reader', detail: '', hasSecondSecret: false, ...more });

describe('the logins a run tries after its first', () => {
  it('are the others, apart from those kept to chosen devices', () => {
    const saved = [login('a', { onlyWhereChosen: true }), login('b'), login('c', { onlyWhereChosen: true }), login('s', { kind: 'snmpv2c' })];
    const { inTurn, held } = loginsInTurn(saved, 'a');
    expect(inTurn.map((c) => c.id)).toEqual(['b']);
    expect(held.map((c) => c.id)).toEqual(['c']);
  });

  it('never include a domain account', () => {
    const saved = [login('a'), login('d', { username: 'EXAMPLE\\reader' }), login('e', { username: 'reader@example.test', onlyWhereChosen: true })];
    expect(loginsInTurn(saved, 'a')).toEqual({ inTurn: [], held: [] });
  });
});
