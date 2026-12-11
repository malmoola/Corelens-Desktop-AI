/**
 * The terminal's right-click paste reads the clipboard through Rust. The
 * page's own clipboard read is refused by WKWebView outside a native paste
 * gesture, which is what a right-click is not, so a paste that went through
 * it failed on every Mac.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const read = vi.fn<() => Promise<string>>();
vi.mock('./ipc', () => ({ ipc: { terminalClipboardText: () => read() } }));

import { clipboardForPaste } from './terminalPaste';

const pageRead = vi.fn(() => Promise.reject(new Error('NotAllowedError: the request is not allowed')));

beforeEach(() => {
  read.mockReset();
  pageRead.mockClear();
  // A window whose clipboard refuses every read, as WKWebView's does.
  vi.stubGlobal('window', { navigator: { clipboard: { readText: pageRead } } });
});

afterEach(() => {
  vi.unstubAllGlobals();
});

describe('the terminal right-click paste', () => {
  it('pastes what Rust read from the clipboard where the page may not read it', async () => {
    read.mockResolvedValue('show version\nshow clock\n');
    await expect(clipboardForPaste()).resolves.toBe('show version\nshow clock\n');
    expect(read).toHaveBeenCalledTimes(1);
    expect(pageRead).not.toHaveBeenCalled();
  });

  it('works with no page clipboard at all', async () => {
    vi.stubGlobal('window', { navigator: {} });
    read.mockResolvedValue('terminal length 0');
    await expect(clipboardForPaste()).resolves.toBe('terminal length 0');
  });

  it('an empty clipboard is nothing to paste, not a failure', async () => {
    read.mockResolvedValue('');
    await expect(clipboardForPaste()).resolves.toBe('');
  });

  it('a clipboard Rust could not read is a failure, said as one', async () => {
    read.mockRejectedValue('The clipboard could not be read: no display');
    await expect(clipboardForPaste()).resolves.toBeNull();
    expect(pageRead).not.toHaveBeenCalled();
  });
});
