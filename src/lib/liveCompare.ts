/**
 * One capture compared with what its device answers now.
 *
 * The pure half says which captures can be asked of their device again and
 * why the others cannot, which device of the backup list a capture belongs
 * to, and which run was taken before another. The other half keeps the
 * comparison under way and its result while the Backups panel is not on
 * the screen: the device is asked by the backend, and the answer comes
 * back whichever tab is shown.
 *
 * What the device answered is never held here. The backend holds it in
 * memory under an id; this keeps the id and the difference to draw. The
 * login typed on the form is passed through to the one call and kept
 * nowhere.
 */
import { t } from '../i18n';
import { ipc, type CaptureHistoryRow, type CompareLiveInput, type CredentialInput, type KeptCapture, type LiveComparison } from './ipc';
import { kept } from './keptState';
import { stampOf } from './stamp';

/** A device a backup can be taken of, as far as a comparison needs it. */
export type ListedDevice = { name: string; address: string; site?: string; sshPort?: number; telnetPort?: number };

/**
 * Why a capture cannot be compared with its device now. The first four
 * are the capture's own and never change; the fifth is the project's; the
 * rest are how things stand on the form at this moment.
 */
export type WhyNot = 'session' | 'unnamed' | 'noCommands' | 'tooManyCommands' | 'noDevice' | 'viewOnly' | 'running' | 'noLogin';

/** The reasons that are the capture's own: no press of anything changes them. */
export const NEVER: ReadonlySet<WhyNot> = new Set(['session', 'unnamed', 'noCommands', 'tooManyCommands', 'noDevice']);

/** A device's name as its backup folder spells it: what is not a letter,
 *  a digit, a dot, a dash or an underscore is a dash there. */
const folderName = (name: string) => name.trim().replace(/[^A-Za-z0-9._-]+/g, '-').replace(/^[-.]+|[-.]+$/g, '').toLowerCase();

/**
 * The device of the backup list a capture belongs to: the one at the
 * address the capture's own record names, else the one called what the
 * capture's folder is called. Only a listed device is ever asked: a file
 * in the backup folder cannot name somewhere else to log in to.
 */
export function deviceFor(folder: string, row: Pick<CaptureHistoryRow, 'address'>, listed: readonly ListedDevice[]): ListedDevice | null {
  const address = row.address?.trim();
  if (address) {
    const at = listed.filter((d) => d.address.trim() === address);
    // Several devices on one address, each on its own port, are told apart
    // by the folder's name; the first of them is not asked for another.
    const one = at.length > 1 ? at.filter((d) => folderName(d.name) === folderName(folder)) : at;
    if (one.length === 1) return one[0]!;
    if (at.length > 1) return null;
  }
  const called = folderName(folder);
  const named = listed.filter((d) => folderName(d.name) === called);
  // Two devices of one name are told apart by address alone.
  return named.length === 1 ? named[0]! : null;
}

/** Why `row` cannot be compared with its device now, or `null` when it can. */
export function whyNot(
  row: Pick<CaptureHistoryRow, 'notAgain' | 'address'>,
  device: ListedDevice | null,
  form: { login: boolean; viewOnly: boolean; running: boolean },
): WhyNot | null {
  if (row.notAgain) return row.notAgain;
  if (!device) return 'noDevice';
  if (form.viewOnly) return 'viewOnly';
  if (form.running) return 'running';
  if (!form.login) return 'noLogin';
  return null;
}

/** A reason in words, for beside the row or over its button. */
export function whyNotText(why: WhyNot): string {
  switch (why) {
    case 'session':
      return t('backup.live.not.session');
    case 'unnamed':
      return t('backup.live.not.unnamed');
    case 'noCommands':
      return t('backup.live.not.noCommands');
    case 'tooManyCommands':
      return t('backup.live.not.tooManyCommands');
    case 'noDevice':
      return t('backup.live.not.noDevice');
    case 'viewOnly':
      return t('licence.viewOnly.refused');
    case 'running':
      return t('backup.live.not.running');
    case 'noLogin':
      return t('backup.live.not.noLogin');
  }
}

/** The run among `runs` that the one stamped `stamp` can be compared with:
 *  the last before it that took a capture of the same kind of all of its
 *  devices, or of the most of them. `null` where there is none: the run just before may be of other
 *  devices altogether. */
export function runBefore<R extends { stamp: string; previous: string | null }>(runs: readonly R[], stamp: string): R | null {
  const previous = runs.find((r) => r.stamp === stamp)?.previous;
  return previous ? (runs.find((r) => r.stamp === previous) ?? null) : null;
}

/** Where a comparison with a device stands. */
export type LiveState =
  | { phase: 'idle' }
  | { phase: 'running'; device: string; file: string; address: string }
  | { phase: 'failed'; device: string; file: string; message: string }
  | {
      phase: 'done';
      result: LiveComparison;
      /** The capture the answer was written as, once kept. */
      kept: KeptCapture | null;
      keeping: boolean;
      /** Why keeping did not write it, when it did not. */
      keepProblem: string | null;
    };

/** The comparison of the open project: one at a time, and gone with the project. */
export const liveCompare = kept<LiveState>(() => ({ phase: 'idle' }));

const message = (e: unknown) => (e instanceof Error ? e.message : String(e));

/** Lets go of an answer the backend holds for a result no longer shown. */
function letGo(state: LiveState) {
  if (state.phase === 'done' && !state.kept) void ipc.discardLiveCapture(state.result.id).catch(() => {});
}

/**
 * Asks the device for what `input`'s capture holds and keeps the
 * difference to show. The result is dropped if the project was closed, or
 * the comparison closed, before the device answered.
 */
export async function compareWithDevice(input: CompareLiveInput, credentials: CredentialInput): Promise<void> {
  letGo(liveCompare.get());
  const asked: LiveState = { phase: 'running', device: input.device, file: input.filename, address: input.address };
  liveCompare.set(asked);
  const still = () => liveCompare.get() === asked;
  try {
    const result = await ipc.compareCaptureLive(input, credentials, stampOf(new Date()));
    if (!still()) {
      void ipc.discardLiveCapture(result.id).catch(() => {});
      return;
    }
    liveCompare.set({ phase: 'done', result, kept: null, keeping: false, keepProblem: null });
  } catch (e) {
    if (still()) liveCompare.set({ phase: 'failed', device: input.device, file: input.filename, message: message(e) });
  }
}

/** Writes the answer shown as an ordinary capture. Gives back what was written. */
export async function keepAnswer(): Promise<KeptCapture | null> {
  const shown = liveCompare.get();
  if (shown.phase !== 'done' || shown.kept || shown.keeping) return null;
  const keeping: LiveState = { ...shown, keeping: true, keepProblem: null };
  liveCompare.set(keeping);
  try {
    const written = await ipc.keepLiveCapture(shown.result.id);
    if (liveCompare.get() === keeping) liveCompare.set({ ...keeping, keeping: false, kept: written });
    return written;
  } catch (e) {
    if (liveCompare.get() === keeping) liveCompare.set({ ...keeping, keeping: false, keepProblem: message(e) });
    return null;
  }
}

/** Closes the comparison shown; an answer not kept is let go of. */
export function closeLiveCompare() {
  const shown = liveCompare.get();
  if (shown.phase === 'running') return;
  letGo(shown);
  liveCompare.set({ phase: 'idle' });
}
