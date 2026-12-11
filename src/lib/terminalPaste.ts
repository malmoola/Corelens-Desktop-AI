/**
 * What the terminal's right-click paste types: the clipboard's text, or
 * null when the clipboard could not be read at all. An empty clipboard is
 * the empty string, which pastes nothing and is not a failure.
 *
 * Read by Rust, never by the page. A web view lets the page read the
 * clipboard only inside a paste the engine itself started: WKWebView on
 * the Mac refuses `navigator.clipboard.readText` from a right-click, and
 * asks or refuses elsewhere. The keyboard's paste is the terminal's own and
 * does not come here.
 */
import { ipc } from './ipc';

export async function clipboardForPaste(): Promise<string | null> {
  try {
    return await ipc.terminalClipboardText();
  } catch {
    return null;
  }
}
