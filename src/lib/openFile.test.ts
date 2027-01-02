import { afterEach, expect, it, vi } from 'vitest';

import { answerQuestion } from './ask';
import { ipc } from './ipc';
import { openFile } from './openFile';

afterEach(() => vi.restoreAllMocks());

const backend = (server: string | null) =>
  vi.spyOn(ipc, 'openAttachment').mockImplementation((_path, _reveal, network) => Promise.resolve(network ? null : server));

it('opens a file of this computer without a question', async () => {
  const sent = backend(null);
  await openFile('/home/x/a.pdf', false);
  expect(sent.mock.calls).toEqual([['/home/x/a.pdf', false, false]]);
});

it.each([true, false])('opens a file on another computer only on a yes (%s)', async (yes) => {
  const sent = backend('files.example.test');
  const done = openFile('//files.example.test/share/a.pdf', true);
  await vi.waitFor(() => expect(sent).toHaveBeenCalledTimes(1));
  await new Promise((r) => setTimeout(r));
  expect(sent).toHaveBeenCalledTimes(1);
  answerQuestion(yes);
  await done;
  expect(sent.mock.calls.slice(1)).toEqual(yes ? [['//files.example.test/share/a.pdf', true, true]] : []);
});
