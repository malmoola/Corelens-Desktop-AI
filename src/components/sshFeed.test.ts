import { beforeEach, describe, expect, it } from 'vitest';

import { useStore, type SshTab } from '../state/store';
import { dispose, hold, onSessionEvent, watchEarlyEnds, type Held } from './sshFeed';

/** A screen that only remembers what was written to it. */
function screen(id: string): { held: Held; written: () => string } {
  const lines: string[] = [];
  const held = {
    term: { write: (text: string) => { lines.push(text); }, dispose: () => undefined },
    colour: { pending: '', flush: () => '', feed: (text: string) => text },
    decoder: new TextDecoder(),
    id,
  } as unknown as Held;
  return { held, written: () => lines.join('') };
}

const tab = (id: string, more: Partial<SshTab> = {}): SshTab => ({ id, address: '192.0.2.10', label: 'EXAMPLE-SW', status: 'open', ...more });
const tabNow = (id: string) => useStore.getState().sshSessions.find((x) => x.id === id);
const bytes = (text: string) => btoa(text);

describe('a session that ends', () => {
  beforeEach(() => {
    for (const open of useStore.getState().sshSessions) dispose(open.id);
    useStore.setState({ sshSessions: [], sshActive: null });
    watchEarlyEnds();
  });

  // The page learns a session's id when the call that opened it answers. A
  // device that hung up before then had its hang-up dropped, and its tab
  // was opened reading "open" over a session that had gone.
  it('before its tab was opened is shown as closed, with why and what the device said', () => {
    onSessionEvent({ kind: 'data', id: 'ssh-early', bytes: bytes('% All lines are in use\r\n') });
    onSessionEvent({ kind: 'closed', id: 'ssh-early', reason: 'The device closed the session.' });
    useStore.getState().openSshTab(tab('ssh-early', { credentialId: 'cred-1' }));

    expect(tabNow('ssh-early')?.status).toBe('closed');
    expect(tabNow('ssh-early')?.reason).toBe('The device closed the session.');
    const { held, written } = screen('ssh-early');
    hold(held);
    expect(written()).toContain('% All lines are in use');
    expect(written()).toContain('The device closed the session.');
    expect(written()).toContain('Press Enter to reconnect.');
  });

  it('in an ended tab opened again is closed there too', () => {
    useStore.getState().openSshTab(tab('ssh-old', { credentialId: 'cred-1', status: 'closed' }));
    onSessionEvent({ kind: 'closed', id: 'ssh-new', reason: 'The device closed the session.' });
    useStore.getState().reopenSshTab('ssh-old', 'ssh-new');
    expect(tabNow('ssh-new')?.status).toBe('closed');
  });

  it('while its tab is open closes the tab, as before', () => {
    useStore.getState().openSshTab(tab('ssh-open', { credentialId: 'cred-1' }));
    const { held, written } = screen('ssh-open');
    hold(held);
    onSessionEvent({ kind: 'closed', id: 'ssh-open', reason: 'Closed.' });
    expect(tabNow('ssh-open')?.status).toBe('closed');
    expect(written()).toContain('Press Enter to reconnect.');
  });

  it('after its tab was closed by hand leaves nothing for a later tab of that id', () => {
    useStore.getState().openSshTab(tab('ssh-shut'));
    useStore.getState().forgetSshTab('ssh-shut');
    onSessionEvent({ kind: 'closed', id: 'ssh-shut', reason: 'Closed.' });
    useStore.getState().openSshTab(tab('ssh-shut'));
    expect(tabNow('ssh-shut')?.status).toBe('open');
  });

  // Nothing of a typed login is kept, so there is nothing to reconnect with.
  it('with a typed login says the login is typed again, not that Enter reconnects', () => {
    useStore.getState().openSshTab(tab('ssh-typed', { typed: true }));
    const { held, written } = screen('ssh-typed');
    hold(held);
    onSessionEvent({ kind: 'closed', id: 'ssh-typed', reason: 'The device closed the session.' });
    expect(written()).toContain('Press Enter to type the login again.');
    expect(written()).not.toContain('Press Enter to reconnect.');
  });

  it('over telnet with a typed login reconnects with the device asking', () => {
    useStore.getState().openSshTab(tab('telnet-typed', { typed: true, telnet: true }));
    const { held, written } = screen('telnet-typed');
    hold(held);
    onSessionEvent({ kind: 'closed', id: 'telnet-typed', reason: 'The device closed the session.' });
    expect(written()).toContain('Press Enter to reconnect.');
  });
});
