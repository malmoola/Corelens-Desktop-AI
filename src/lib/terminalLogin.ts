/**
 * What the terminal's Connect form logs in with: a saved login chosen by
 * its vault id, a user name and password typed for this one session, or,
 * over telnet, nothing, where the device asks on the screen.
 *
 * Read before anything is sent, so a login that cannot work is refused in
 * the form with its reason. Pure: the password is looked at here and
 * returned nowhere, so nothing built from this can carry it.
 */

export type LoginProblem = 'needLogin' | 'needUser' | 'needPassword' | 'badUser' | 'badPassword';

export type ConnectPlan =
  /** A saved login, by its vault id. */
  | { ok: true; how: 'saved'; credentialId: string }
  /** What was typed: the user name as it is sent, empty for a password
   *  typed alone. The password stays with the caller. */
  | { ok: true; how: 'typed'; username: string }
  /** Telnet with nothing chosen or typed: the device asks. */
  | { ok: true; how: 'ask' }
  | { ok: false; problem: LoginProblem };

/** More than any device takes. The backend holds the same two limits. */
export const TYPED_USER_MAX = 256;
export const TYPED_PASSWORD_MAX = 1024;

/** A character no login is typed with: a line end in a user name would be
 *  typed at a telnet login as a second line. */
// eslint-disable-next-line no-control-regex -- control characters are what is being refused
const CONTROL = /[\u0000-\u001f\u007f-\u009f]/;
// eslint-disable-next-line no-control-regex -- as above
const LINE_END = /[\r\n\u0000]/;

/**
 * Which login a session is opened with, or why it cannot be.
 *
 * Something typed is what is used: the form empties the saved login when a
 * field is typed into and the typed fields when a saved login is chosen, so
 * there is one source at a time. SSH needs a user name and a password.
 * Telnet also takes a password alone, for a device that asks for a password
 * and no user name, and nothing at all.
 */
export function planConnect(o: { telnet: boolean; credentialId?: string; username: string; password: string }): ConnectPlan {
  const username = o.username.trim();
  if (username === '' && o.password === '') {
    const credentialId = o.credentialId?.trim();
    if (credentialId) return { ok: true, how: 'saved', credentialId };
    return o.telnet ? { ok: true, how: 'ask' } : { ok: false, problem: 'needLogin' };
  }
  if (CONTROL.test(username) || [...username].length > TYPED_USER_MAX) return { ok: false, problem: 'badUser' };
  if (LINE_END.test(o.password) || new TextEncoder().encode(o.password).length > TYPED_PASSWORD_MAX) {
    return { ok: false, problem: 'badPassword' };
  }
  if (username === '' && !o.telnet) return { ok: false, problem: 'needUser' };
  if (username !== '' && o.password === '') return { ok: false, problem: 'needPassword' };
  return { ok: true, how: 'typed', username };
}
