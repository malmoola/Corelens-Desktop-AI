/**
 * A project kept in a company folder is several engineers' project.
 *
 * Saved logins never leave the computer they were saved on; the project
 * says which login each device uses by its id. On a colleague's computer
 * none of those ids is known, and that is not the same as a login that was
 * deleted: tidying them out of the document there took every device's
 * login, every credential rule and every check's credential away from the
 * engineer whose they were, at the next save to the folder.
 */
import { afterEach, describe, expect, it } from 'vitest';

import { useStore } from './store';

const dev = (id: string, sshCredentialId: string) =>
  ({ id, type: 'device', position: { x: 0, y: 0 }, data: { label: id, deviceType: 'router', tags: [], addresses: [], sshCredentialId } }) as never;

function open(projectFolder: string | null) {
  useStore.setState((st) => ({
    doc: {
      ...st.doc,
      credentialDefaults: { ssh: 'cred-of-a-colleague' },
      pages: st.doc.pages.map((p, n) => (n === 0 ? { ...p, nodes: [dev('core', 'cred-of-a-colleague'), dev('edge', 'cred-held-here')] as never } : p)),
    },
    settings: { ...st.settings, projectFolder },
    dirty: false,
  }));
}
const loginOf = (id: string) => (useStore.getState().doc.pages[0]!.nodes.find((n) => n.id === id)!.data as { sshCredentialId?: string }).sshCredentialId;

afterEach(() => {
  useStore.setState((st) => ({ settings: { ...st.settings, projectFolder: null }, dirty: false }));
});

describe('logins a project points at that are not on this computer', () => {
  const here = [{ id: 'cred-held-here' }];

  it('are left in a project kept in a company folder', () => {
    open('/shared/site-a');
    const pruned = useStore.getState().pruneStaleCredentials(here);
    expect(pruned).toBe(0);
    expect(loginOf('core'), "a colleague's login was taken off the device").toBe('cred-of-a-colleague');
    expect(useStore.getState().doc.credentialDefaults?.ssh).toBe('cred-of-a-colleague');
    expect(useStore.getState().dirty, 'the shared copy would be written without them').toBe(false);
    expect(useStore.getState().loginsHeldElsewhere(here)).toBe(1);
  });

  it('are tidied out of a project that is this computer\'s alone, as before', () => {
    open(null);
    const pruned = useStore.getState().pruneStaleCredentials(here);
    expect(pruned).toBe(1);
    expect(loginOf('core')).toBeUndefined();
    expect(loginOf('edge')).toBe('cred-held-here');
    expect(useStore.getState().dirty).toBe(true);
    expect(useStore.getState().loginsHeldElsewhere(here)).toBe(0);
  });
});
