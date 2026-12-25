/**
 * "Show in folder" belongs to the message that named the file.
 *
 * The status line is set from more than a hundred places, most of them with
 * a plain `set`. The path a message wrote is kept with that message, so a
 * line that came later, from anywhere, never shows a button that leads to
 * the file before it.
 */
import { afterEach, describe, expect, it } from 'vitest';

import { statusWrittenPath, useStore } from './store';

const initial = useStore.getState();
afterEach(() => useStore.setState(initial, true));

const written = () => statusWrittenPath(useStore.getState());

describe('the path beside the status message', () => {
  it('is there for the message that named it', () => {
    useStore.getState().setStatusMessage('Saved /tmp/out/site-a-diagram.svg', '/tmp/out/site-a-diagram.svg');
    expect(written()).toBe('/tmp/out/site-a-diagram.svg');
  });

  it('is gone when the next message names no file', () => {
    useStore.getState().setStatusMessage('Saved /tmp/out/site-a-diagram.svg', '/tmp/out/site-a-diagram.svg');
    useStore.getState().setStatusMessage('The export could not be written.');
    expect(written()).toBeNull();
  });

  it('is not inherited by a message set past the setter', () => {
    useStore.getState().setStatusMessage('Saved /tmp/out/site-a-diagram.svg', '/tmp/out/site-a-diagram.svg');
    useStore.setState({ statusMessage: 'Validation stopped.' });
    expect(written()).toBeNull();
  });

  it('goes with the message when it is dismissed, and a message with no path has none', () => {
    useStore.getState().setStatusMessage('Saved /tmp/out/site-a-diagram.svg', '/tmp/out/site-a-diagram.svg');
    useStore.getState().setStatusMessage(null);
    expect(written()).toBeNull();
    expect(useStore.getState().statusWritten).toBeNull();
    useStore.getState().setStatusMessage('Copied 2 objects', null);
    expect(written()).toBeNull();
  });
});
