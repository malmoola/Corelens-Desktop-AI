import { afterEach, describe, expect, it, vi } from 'vitest';
import { createErrorReporter, describeError, describeRejection, SAME_ERROR_MS, watchUnhandled, WINDOW_WAIT_MS, type ClientErrorReport } from './unhandled';

describe('a promise nobody caught', () => {
  it('describes whatever was thrown in one line, and never throws itself', () => {
    expect(describeRejection(new Error('Local database error: locked'))).toBe('Local database error: locked');
    expect(describeRejection('That device has no address to connect to.')).toBe('That device has no address to connect to.');
    expect(describeRejection({ message: 'refused' })).toBe('refused');
    expect(describeRejection({ code: 7 })).toBe('{"code":7}');
    expect(describeRejection(undefined)).toBe('Something failed.');
    const cyclic: Record<string, unknown> = {};
    cyclic.self = cyclic;
    expect(describeRejection(cyclic)).toBe('Something failed.');
  });

  it('hears the window\'s unhandledrejection and can stop hearing it', () => {
    const listeners = new Map<string, (e: Event) => void>();
    const target = {
      addEventListener: (type: string, fn: EventListenerOrEventListenerObject) => listeners.set(type, fn as (e: Event) => void),
      removeEventListener: (type: string) => listeners.delete(type),
    } as unknown as Window;
    const heard: string[] = [];
    const stop = watchUnhandled(target, (line) => heard.push(line));
    listeners.get('unhandledrejection')!({ reason: new Error('no vault') } as unknown as Event);
    expect(heard).toEqual(['no vault']);
    stop();
    expect(listeners.has('unhandledrejection')).toBe(false);
  });
});

describe('an error in the page, for the app\'s log', () => {
  afterEach(() => vi.useRealTimers());

  it('sends an Error\'s name, message and stack, and of anything else only what it was', () => {
    const e = new TypeError("Cannot read properties of null (reading 'host')");
    expect(describeError('The tools', e)).toEqual({ where: 'The tools', kind: 'TypeError', message: e.message, stack: e.stack });
    // A command's refusal quotes what it was about; its text is not sent.
    expect(describeError('promise', 'Could not log in to CORE-SW1 (192.0.2.10)')).toEqual({ where: 'promise', kind: 'string', message: '', stack: '' });
    expect(describeError('promise', null).kind).toBe('null');
    expect(describeError('window', new Error('x'.repeat(50_000))).message).toHaveLength(2000);
  });

  it('sends a render error once though React and the window both hear it, under the part\'s name', () => {
    vi.useFakeTimers();
    const sent: ClientErrorReport[] = [];
    const r = createErrorReporter((x) => sent.push(x), () => Date.now());
    const first = new TypeError('boom');
    // In development the window hears the failed render, twice, before the boundary.
    r.window('window', first);
    r.window('window', new TypeError('boom'));
    r.boundary('The tools', new TypeError('boom'));
    r.boundary('The tools', first);
    vi.advanceTimersByTime(WINDOW_WAIT_MS * 2);
    expect(sent.map((x) => x.where)).toEqual(['The tools']);
    // The same failure again, while the panel keeps failing, is not sent again.
    r.boundary('The tools', new TypeError('boom'));
    expect(sent).toHaveLength(1);
    vi.advanceTimersByTime(SAME_ERROR_MS);
    r.boundary('The tools', new TypeError('boom'));
    expect(sent).toHaveLength(2);
  });

  it('sends a rejection and an uncaught exception from the window, and stops hearing both', () => {
    vi.useFakeTimers();
    const listeners = new Map<string, (e: Event) => void>();
    const target = {
      addEventListener: (type: string, fn: EventListenerOrEventListenerObject) => listeners.set(type, fn as (e: Event) => void),
      removeEventListener: (type: string) => listeners.delete(type),
    } as unknown as Window;
    const sent: ClientErrorReport[] = [];
    const heard: string[] = [];
    const stop = watchUnhandled(target, (line) => heard.push(line), createErrorReporter((x) => sent.push(x)));
    listeners.get('unhandledrejection')!({ reason: new RangeError('rejected') } as unknown as Event);
    listeners.get('error')!({ error: new SyntaxError('thrown'), message: 'Uncaught SyntaxError: thrown' } as unknown as Event);
    listeners.get('error')!({ error: null, message: 'Script error.' } as unknown as Event);
    vi.advanceTimersByTime(WINDOW_WAIT_MS);
    expect(heard).toEqual(['rejected']);
    expect(sent.map((x) => [x.where, x.kind, x.message])).toEqual([
      ['promise', 'RangeError', 'rejected'],
      ['window', 'SyntaxError', 'thrown'],
      ['window', 'ErrorEvent', 'Script error.'],
    ]);
    stop();
    expect(listeners.size).toBe(0);
  });

  it('never lets a failed report become another error', () => {
    const r = createErrorReporter(() => { throw new Error('the bridge is gone'); });
    expect(() => r.boundary('The tools', new Error('x'))).not.toThrow();
  });
});
