/**
 * What a failure says to a person, in plain words and once.
 *
 * A command's refusal arrives as a string the application wrote for the
 * person, and is said as it is; so is an `Error` the page throws with its
 * own words (a {@link Refusal}, or a plain `Error`). An exception the
 * engine raises (a parse, type or range error, a fetch that failed, a
 * DOMException) carries the engine's own text (`JSON Parse error:
 * Unexpected identifier`): the plain words given are said instead, and that
 * text goes to the app's log, where a support request can find it.
 */
import { t } from '../i18n';
import { BackendUnavailable, ipc } from './ipc';

/** A refusal in words written for a person, thrown by the page itself. */
export class Refusal extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'Refusal';
  }
}

/** The kinds of exception only the engine raises. */
const ENGINE = new Set(['SyntaxError', 'TypeError', 'RangeError', 'ReferenceError', 'EvalError', 'URIError', 'InternalError', 'AggregateError']);

const engines = (e: unknown): boolean =>
  (typeof DOMException !== 'undefined' && e instanceof DOMException) || (e instanceof Error && ENGINE.has(e.name));

/** {@link problemText} as the reason in a sentence of its own ("… could
 *  not be saved: {why}"), its plain words a reason rather than a sentence. */
export function problemWhy(e: unknown): string {
  return problemText(e, t('problem.unexpectedWhy'));
}

export function problemText(e: unknown, plain: string = t('problem.unexpected')): string {
  if (typeof e === 'string' && e.trim()) return e.trim();
  if (e instanceof Refusal || e instanceof BackendUnavailable) return e.message;
  if (e instanceof Error && !engines(e) && e.message.trim()) return e.message.trim();
  const err = e instanceof Error ? e : null;
  void ipc.logClientError({
    where: plain.slice(0, 80),
    kind: err?.name || 'Error',
    message: err?.message ?? (typeof e === 'object' && e !== null ? JSON.stringify(e) : String(e)),
    stack: err?.stack ?? '',
  });
  return plain;
}
