/**
 * Each time the status line is said counts, the same words included.
 *
 * What times the line (state/statusLifetime) restarts on a count that
 * moved, not on words that changed: a refusal said again nine seconds
 * after the first, in the same words, is a new line with its own time, and
 * used to go a second later with the first one's.
 */
import { afterEach, describe, expect, it } from 'vitest';

import { useStore } from './store';

const initial = useStore.getState();
afterEach(() => useStore.setState(initial, true));

const said = () => useStore.getState().statusSaid;

describe('how often the status line was said', () => {
  it('counts the same words said again', () => {
    const before = said();
    useStore.getState().setStatusMessage('Give a login first.');
    useStore.getState().setStatusMessage('Give a login first.');
    expect(said()).toBe(before + 2);
  });

  it('counts a line set past the setter, in either form', () => {
    const before = said();
    useStore.setState({ statusMessage: 'Validation stopped.' });
    useStore.setState(() => ({ statusMessage: 'Validation stopped.' }));
    expect(said()).toBe(before + 2);
  });

  it('does not count what says nothing', () => {
    useStore.getState().setStatusMessage('Saved.');
    const before = said();
    useStore.setState({ paletteOpen: !useStore.getState().paletteOpen });
    useStore.getState().setStatusMessage(null);
    expect(said()).toBe(before);
  });
});
