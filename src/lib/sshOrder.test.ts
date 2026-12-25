import { describe, expect, it } from 'vitest';
import { beganAt, moveSession, nudgeSession } from './sshOrder';

const tabs = () => ['a', 'b', 'c', 'd'].map((id) => ({ id, label: id.toUpperCase() }));
const order = (l: { id: string }[]) => l.map((t) => t.id).join('');

describe('the order of the session tabs', () => {
  it('a tab dragged right takes the place of the one it is dropped on', () => {
    expect(order(moveSession(tabs(), 'a', 'c'))).toBe('bcad');
  });

  it('and dragged left, likewise', () => {
    expect(order(moveSession(tabs(), 'd', 'b'))).toBe('adbc');
  });

  it('to either end', () => {
    expect(order(moveSession(tabs(), 'a', 'd'))).toBe('bcda');
    expect(order(moveSession(tabs(), 'd', 'a'))).toBe('dabc');
  });

  it('the sessions themselves are the same objects, only elsewhere', () => {
    const had = tabs();
    const got = moveSession(had, 'a', 'c');
    expect(got.find((t) => t.id === 'a')).toBe(had[0]);
    expect(had.map((t) => t.id).join('')).toBe('abcd');
  });

  it('dropped on itself, or naming a tab that has gone, changes nothing', () => {
    const had = tabs();
    expect(moveSession(had, 'b', 'b')).toBe(had);
    expect(moveSession(had, 'gone', 'b')).toBe(had);
    expect(moveSession(had, 'b', 'gone')).toBe(had);
  });

  it('the keyboard moves one place, and stops at the ends', () => {
    const had = tabs();
    expect(order(nudgeSession(had, 'b', 1))).toBe('acbd');
    expect(order(nudgeSession(had, 'b', -1))).toBe('bacd');
    expect(nudgeSession(had, 'a', -1)).toBe(had);
    expect(nudgeSession(had, 'd', 1)).toBe(had);
  });
});

// Every session of a day to one device had one file, named 000000.
describe('the moment a session began, which names its log', () => {
  const at = new Date(2026, 11, 25, 4, 43, 9);
  it('is the time, to the second', () => {
    expect(beganAt([], '192.0.2.1', at)).toBe('20261225-044309');
  });
  it('is never one another session to the same address has', () => {
    const open = [{ address: '192.0.2.1', began: '20261225-044309' }, { address: '192.0.2.1', began: '20261225-044310' }, { address: '192.0.2.2', began: '20261225-044311' }];
    expect(beganAt(open, '192.0.2.1', at)).toBe('20261225-044311');
    expect(beganAt(open, '192.0.2.3', at)).toBe('20261225-044309');
  });
});
