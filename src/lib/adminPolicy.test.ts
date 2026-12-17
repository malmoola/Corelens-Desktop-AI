import { describe, expect, it } from 'vitest';
import { bridgeOff, managedBy, normalisePolicy, providerAllowed } from './adminPolicy';

const sample = {
  aiMode: 'local-only',
  aiProviders: ['ollama'],
  updateCheckOff: true,
  telnetOff: false,
  changesOff: false,
  requireApprover: true,
  auditSyslog: { host: 'syslog.example.test', port: 514, transport: 'udp' },
  sharedProjectsOff: false,
  mcpBridgeOff: false,
  entries: [
    { key: 'aiMode', value: 'local-only', origin: '/etc/corelens-desktop-ai/policy.json' },
    { key: 'updateCheck', value: 'off', origin: '/etc/corelens-desktop-ai/policy.json' },
  ],
  problems: [],
  looked: ['/etc/corelens-desktop-ai/policy.json'],
};

describe('the administrator policy on the page', () => {
  it('is none when the backend answers anything but a policy', () => {
    expect(normalisePolicy(null)).toBeNull();
    expect(normalisePolicy([])).toBeNull();
    expect(normalisePolicy({})).toBeNull();
    expect(normalisePolicy('off')).toBeNull();
  });

  it('reads the keys it sets and where they came from', () => {
    const p = normalisePolicy(sample);
    expect(p?.aiMode).toBe('local-only');
    expect(p?.updateCheckOff).toBe(true);
    expect(managedBy(p, 'updateCheck')?.origin).toBe('/etc/corelens-desktop-ai/policy.json');
    expect(managedBy(p, 'telnet')).toBeUndefined();
  });

  it('allows only the providers the policy allows', () => {
    const p = normalisePolicy(sample);
    expect(providerAllowed(p, 'ollama')).toBe(true);
    expect(providerAllowed(p, 'local')).toBe(false);
    expect(providerAllowed(p, 'anthropic')).toBe(false);
    expect(providerAllowed(null, 'anthropic')).toBe(true);
    expect(providerAllowed(normalisePolicy({ ...sample, aiMode: 'off', aiProviders: null }), 'ollama')).toBe(false);
  });

  it('holds the bridge off by its own key or with AI off', () => {
    expect(bridgeOff(null)).toBe(false);
    expect(bridgeOff(normalisePolicy({ ...sample, aiProviders: null }))).toBe(false);
    expect(bridgeOff(normalisePolicy({ ...sample, aiProviders: ['ollama', 'anthropic'] }))).toBe(false);
    expect(bridgeOff(normalisePolicy({ ...sample, mcpBridgeOff: true }))).toBe(true);
    expect(bridgeOff(normalisePolicy({ ...sample, aiMode: 'off' }))).toBe(true);
  });

  it('holds the bridge off when only providers on this computer are allowed', () => {
    expect(bridgeOff(normalisePolicy(sample))).toBe(true);
    expect(bridgeOff(normalisePolicy({ ...sample, aiProviders: ['ollama', 'local'] }))).toBe(true);
    expect(bridgeOff(normalisePolicy({ ...sample, aiProviders: [] }))).toBe(true);
  });
});
