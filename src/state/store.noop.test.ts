/**
 * A setter that changes nothing wakes nobody.
 *
 * The store notifies its listeners whenever a setter hands back anything
 * other than the state itself, and an empty object counts as a change. Every
 * device, every link and the canvas hold a selector on the store, so one such
 * write runs all of them; the folding setter runs each time the zoom crosses
 * the line where fans fold.
 */
import { afterEach, beforeEach, describe, expect, it } from 'vitest';

import { useStore } from './store';

let calls = 0;
let stop: () => void = () => {};
const initial = useStore.getState();

beforeEach(() => {
  calls = 0;
  stop = useStore.subscribe(() => {
    calls += 1;
  });
});

afterEach(() => {
  stop();
  useStore.setState(initial, true);
});

describe('a setter that changes nothing', () => {
  it('leaves the folded fans alone when the list is the same', () => {
    useStore.getState().setAutoCollapsed(['a', 'b']);
    calls = 0;
    useStore.getState().setAutoCollapsed(['a', 'b']);
    expect(calls, 'the same list notified the subscribers').toBe(0);
    useStore.getState().setAutoCollapsed([]);
    calls = 0;
    useStore.getState().setAutoCollapsed([]);
    expect(calls, 'an empty list over an empty list notified the subscribers').toBe(0);
  });

  it('still notifies when the list changes', () => {
    useStore.getState().setAutoCollapsed(['a']);
    expect(calls).toBe(1);
    expect(useStore.getState().autoCollapsed).toEqual(['a']);
  });

  it('does not notify for a login the project already has', () => {
    useStore.getState().addProjectSsh('cred-one');
    calls = 0;
    useStore.getState().addProjectSsh('cred-one');
    expect(calls).toBe(0);
    expect(useStore.getState().dirty).toBe(true);
  });

  it('does not notify when there are no logins to forget', () => {
    const s = useStore.getState();
    useStore.setState({ doc: { ...s.doc, credentialDefaults: undefined } });
    calls = 0;
    useStore.getState().forgetCredential('snmp');
    expect(calls).toBe(0);
  });
});
