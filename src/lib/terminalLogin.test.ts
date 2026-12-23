import { describe, expect, it } from 'vitest';

import { planConnect, TYPED_PASSWORD_MAX, TYPED_USER_MAX } from './terminalLogin';

const nothing = { username: '', password: '' };

describe('what the Connect form logs in with', () => {
  it('uses a typed user name and password over SSH', () => {
    expect(planConnect({ telnet: false, username: ' typed-user ', password: ' not a real password ' }))
      .toEqual({ ok: true, how: 'typed', username: 'typed-user' });
  });

  it('carries the password nowhere in what it answers', () => {
    const plan = planConnect({ telnet: false, username: 'typed-user', password: 'not-a-real-password' });
    expect(JSON.stringify(plan)).not.toContain('not-a-real-password');
  });

  it('asks for a login over SSH when nothing is typed or chosen', () => {
    expect(planConnect({ telnet: false, ...nothing })).toEqual({ ok: false, problem: 'needLogin' });
    expect(planConnect({ telnet: false, credentialId: '  ', ...nothing })).toEqual({ ok: false, problem: 'needLogin' });
  });

  it('refuses SSH with a user name and no password, and with a password and no user name', () => {
    expect(planConnect({ telnet: false, username: 'typed-user', password: '' })).toEqual({ ok: false, problem: 'needPassword' });
    expect(planConnect({ telnet: false, username: '', password: 'not-a-real-password' })).toEqual({ ok: false, problem: 'needUser' });
    expect(planConnect({ telnet: false, username: '   ', password: 'not-a-real-password' })).toEqual({ ok: false, problem: 'needUser' });
  });

  it('takes a password alone over telnet, as a line password', () => {
    expect(planConnect({ telnet: true, username: '', password: 'not-a-real-password' }))
      .toEqual({ ok: true, how: 'typed', username: '' });
  });

  it('lets the device ask over telnet when nothing is typed or chosen', () => {
    expect(planConnect({ telnet: true, ...nothing })).toEqual({ ok: true, how: 'ask' });
    expect(planConnect({ telnet: true, username: '  ', password: '' })).toEqual({ ok: true, how: 'ask' });
  });

  it('refuses telnet with a user name and no password', () => {
    expect(planConnect({ telnet: true, username: 'typed-user', password: '' })).toEqual({ ok: false, problem: 'needPassword' });
  });

  it('uses the saved login when nothing is typed', () => {
    expect(planConnect({ telnet: false, credentialId: 'cred-ops', ...nothing })).toEqual({ ok: true, how: 'saved', credentialId: 'cred-ops' });
    expect(planConnect({ telnet: true, credentialId: 'cred-ops', ...nothing })).toEqual({ ok: true, how: 'saved', credentialId: 'cred-ops' });
  });

  it('uses what was typed where a saved login is still named beside it', () => {
    expect(planConnect({ telnet: false, credentialId: 'cred-ops', username: 'typed-user', password: 'not-a-real-password' }))
      .toEqual({ ok: true, how: 'typed', username: 'typed-user' });
  });

  it('refuses a user name with a control character in it, or far too long', () => {
    for (const username of ['typed\r\nuser', 'typed\nuser', 'typed\tuser', 'typed\u0007user', 'typed\u0085user', 'x'.repeat(TYPED_USER_MAX + 1)]) {
      for (const telnet of [false, true]) {
        expect(planConnect({ telnet, username, password: 'not-a-real-password' })).toEqual({ ok: false, problem: 'badUser' });
      }
    }
    expect(planConnect({ telnet: false, username: 'x'.repeat(TYPED_USER_MAX), password: 'not-a-real-password' }).ok).toBe(true);
  });

  it('refuses a password with a line end in it, or far too long', () => {
    for (const password of ['not-a-real\r\npassword', 'not-a-real\npassword', 'not\u0000real', 'x'.repeat(TYPED_PASSWORD_MAX + 1)]) {
      expect(planConnect({ telnet: true, username: 'typed-user', password })).toEqual({ ok: false, problem: 'badPassword' });
      expect(planConnect({ telnet: true, username: '', password })).toEqual({ ok: false, problem: 'badPassword' });
    }
    // Anything else a keyboard types is a password.
    expect(planConnect({ telnet: false, username: 'typed-user', password: 'not a real\tpassword é' }).ok).toBe(true);
  });
});
