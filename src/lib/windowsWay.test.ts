import { describe, expect, it } from 'vitest';
import { wayOf, withWay } from './windowsWay';

describe('how a Windows server is reached', () => {
  it('is SSH unless WinRM was chosen for that address', () => {
    for (const setting of [null, undefined, '', 'not json', '[]', '["192.0.2.20"]', '{"192.0.2.20":"other"}', '{"192.0.2.20":true}']) {
      expect(wayOf(setting, '192.0.2.20'), String(setting)).toBe('ssh');
    }
    expect(wayOf('{"192.0.2.20":"https"}', '192.0.2.21')).toBe('ssh');
    expect(wayOf('{"SRV-A.example.test":"http"}', ' srv-a.example.test ')).toBe('http');
  });

  it('changes one server and leaves the others', () => {
    const one = withWay(null, '192.0.2.20', 'https');
    const two = withWay(one, '192.0.2.21', 'http');
    expect([wayOf(two, '192.0.2.20'), wayOf(two, '192.0.2.21')]).toEqual(['https', 'http']);
    const back = withWay(two, '192.0.2.21', 'ssh');
    expect([wayOf(back, '192.0.2.20'), wayOf(back, '192.0.2.21')]).toEqual(['https', 'ssh']);
    expect(withWay(back, '192.0.2.20', 'ssh')).toBeNull();
    expect(withWay(null, ' ', 'http')).toBeNull();
  });
});
