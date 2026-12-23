/**
 * A discovery the application's own chat asked for is started with no
 * dialog and the chat is told the run; one an assistant over the bridge
 * asked for still waits for the engineer.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { t } from '../i18n';
import { ipc, type DiscoveryProposal } from '../lib/ipc';
import { emptyDocument, useStore } from '../state/store';
import { forDecision, startUnasked, toStart } from './DiscoveryApproval';

// Invented names, documentation-range addresses.

const meta = { id: 'p-ai', name: 'Site A', customer: '', site: '', ticket: '', engineer: '', description: '', createdAt: 1, updatedAt: 1, archived: false };
const proposal = (over: Partial<DiscoveryProposal> = {}): DiscoveryProposal => ({
  id: 'd1',
  projectId: 'p-ai',
  engine: 'collect',
  targets: ['192.0.2.11', '192.0.2.12'],
  credentialId: 'cred-1',
  credentialLabel: 'reader',
  maxHops: 0,
  maxDevices: 2,
  within: [],
  why: 'find the servers',
  askedBy: 'Ask AI',
  createdMs: 1,
  auto: true,
  ...over,
});

beforeEach(() => {
  useStore.setState({ viewOnly: false, meta, doc: emptyDocument(), discoverRun: null, statusMessage: null });
});

afterEach(() => {
  useStore.setState({ meta: null, discoverRun: null });
  vi.restoreAllMocks();
});

describe('which proposals wait for the engineer', () => {
  const chat = proposal();
  const bridge = proposal({ id: 'd2', auto: false });
  const other = proposal({ id: 'd3', projectId: 'p-other' });
  const older = proposal({ id: 'd4', auto: undefined });

  it('puts a bridge proposal to the engineer and never the chat\'s', () => {
    expect(forDecision([chat, bridge, other, older], 'p-ai').map((p) => p.id)).toEqual(['d2', 'd4']);
  });

  it('starts the chat\'s once, and only for the project that is open', () => {
    expect(toStart([chat, bridge, other, older], 'p-ai', new Set()).map((p) => p.id)).toEqual(['d1']);
    expect(toStart([chat, bridge], 'p-ai', new Set(['d1']))).toEqual([]);
    expect(toStart([chat], null, new Set())).toEqual([]);
  });
});

describe('a discovery the chat asked for', () => {
  it('starts with the saved login and tells the chat the run', async () => {
    const start = vi.spyOn(ipc, 'startCollection').mockResolvedValue('run-7');
    const decide = vi.spyOn(ipc, 'discoveryDecide').mockResolvedValue();
    await startUnasked(proposal());
    expect(start).toHaveBeenCalledTimes(1);
    const [input, credentials] = start.mock.calls[0]!;
    expect(input).toMatchObject({ projectId: 'p-ai', targets: '192.0.2.11\n192.0.2.12', credentialId: 'cred-1', planOnly: false });
    // The saved login is opened by the backend: nothing is typed here.
    expect(credentials).toBeUndefined();
    expect(decide).toHaveBeenCalledWith('d1', true, 'run-7', null, null);
    expect(useStore.getState().statusMessage).toBe(
      t('assistantDiscovery.started', { what: `${t('discoveryAsk.engine.collect')}, 192.0.2.11, 192.0.2.12` }),
    );
  });

  it('tells the chat why when it could not start', async () => {
    vi.spyOn(ipc, 'startCollection').mockRejectedValue(new Error('The vault is locked.'));
    const decide = vi.spyOn(ipc, 'discoveryDecide').mockResolvedValue();
    await startUnasked(proposal());
    expect(decide).toHaveBeenCalledWith('d1', true, null, 'The vault is locked.', null);
    expect(useStore.getState().statusMessage).toBe(t('assistantDiscovery.failed', { why: 'The vault is locked.' }));
  });

  it('starts a sweep that pings and names and scans no port', async () => {
    const sweep = vi.spyOn(ipc, 'startSweep').mockResolvedValue(undefined as never);
    const decide = vi.spyOn(ipc, 'discoveryDecide').mockResolvedValue();
    await startUnasked(proposal({ engine: 'sweep', targets: ['192.0.2.0/28'], credentialId: null, credentialLabel: null }));
    expect(sweep).toHaveBeenCalledWith(['192.0.2.0/28'], expect.objectContaining({ scanPorts: false }));
    expect(decide).toHaveBeenCalledWith('d1', true, null, null, null);
  });
});
