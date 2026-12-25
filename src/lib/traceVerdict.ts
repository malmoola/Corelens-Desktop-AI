/**
 * What a traceroute came to, in one answer: the target answered, or it
 * never did and this is the last hop that did.
 *
 * A trace to an address nothing answers at ends as thirty rows of stars.
 * The rows say what each hop did; whether the target was reached is what
 * the trace was run for, and the last row alone does not say it: a hop on
 * the way can answer last, a gateway can say there is no way on, and a
 * trace cut short ends on whichever router it had come to.
 */
import type { TracerouteHopDto } from './ipc';

export interface Traced {
  hops: readonly TracerouteHopDto[];
  /** What was asked for: an address or a name. */
  target: string;
  /** The address it was sent to, where the tool said which. */
  address: string | null;
  /** Whether it ran to its own end. */
  complete: boolean;
}

export type TraceVerdict =
  | { kind: 'reached'; hop: number }
  /** `silent`: the hops after the last answer. */
  | { kind: 'notReached'; last: { hop: number; at: string }; silent: number }
  /** Whether the last answer was the target's cannot be told: it was asked
   *  for by a name, and the address that stood for is not known. */
  | { kind: 'unknown'; last: { hop: number; at: string } }
  | { kind: 'nothing' };

const ADDRESS = /^(?:\d{1,3}(?:\.\d{1,3}){3}|[0-9a-f]*:[0-9a-f:.]+)$/i;

/** `addressOf`: the address in what was printed for a hop. */
export function traceVerdict({ hops, target, address, complete }: Traced, addressOf: (host: string) => string): TraceVerdict {
  // An answer is a reply that was timed: a name beside a lost probe is not one.
  const answers = hops.flatMap((h) => h.probes.filter((p) => p.host && p.rttMs !== null).map((p) => ({ hop: h.hop, at: p.host! })));
  const last = answers[answers.length - 1];
  if (!last) return { kind: 'nothing' };
  const silent = hops.filter((h) => h.hop > last.hop).length;
  const wanted = (address ?? target).trim().toLowerCase();
  if (!ADDRESS.test(wanted)) {
    // A trace that ran on past its last answer to its own end was still
    // looking for the target: the target did not answer.
    return complete && silent > 0 ? { kind: 'notReached', last, silent } : { kind: 'unknown', last };
  }
  const reached = answers.find((a) => addressOf(a.at).toLowerCase() === wanted);
  return reached ? { kind: 'reached', hop: reached.hop } : { kind: 'notReached', last, silent };
}
