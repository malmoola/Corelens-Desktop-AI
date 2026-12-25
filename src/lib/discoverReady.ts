/**
 * What Discover's run bar says before any run: what still keeps the
 * Discover button from starting, or that nothing does.
 *
 * The button is off while a seed or a login is missing, while the vault
 * that holds a login the run would use is locked, while a port is not a
 * port, and while a jump server is ticked without its address or its own
 * login. The line names whichever of those it is, the missing seed and
 * login first because the form asks for them first: it never says the run
 * is ready while the button beside it cannot be pressed.
 *
 * A typed login is enough by itself. While the vault is locked the logins
 * the project keeps are left out of such a run, which is said before it and
 * after, and only a saved login chosen for the run keeps it waiting: the
 * backend refuses that one and leaves out the others by the same rule.
 */
import { t } from '../i18n';

export interface DiscoverReady {
  /** A seed is typed. */
  seed: boolean;
  /** A login is typed or chosen. */
  login: boolean;
  /** The vault is locked and a login kept in it was chosen for the run. */
  vaultLocked: boolean;
  /** Every port the run would dial is a port. */
  portsOk: boolean;
  /** A jump server is ticked, and its address or its login is missing. */
  jumpIncomplete: boolean;
}

/** What a run would take from the vault. */
export interface FromVault {
  /** There is a vault, and it is locked. */
  shut: boolean;
  /** A saved login chosen in the form: the run's own, the jump server's, the
   *  API's, or one of its SNMP rows'. */
  chosen: boolean;
  /** How many others the project keeps that the run would try as well: its
   *  SSH logins, those of its saved-login rules, and its SNMP ones. */
  kept: number;
}

/** Whether the run waits for the vault, and how many kept logins it would
 *  leave out instead. */
export function fromVault({ shut, chosen, kept }: FromVault): { waits: boolean; leftOut: number } {
  return { waits: shut && chosen, leftOut: shut && !chosen ? kept : 0 };
}

/** Whether Discover can start with the form as it is. */
export function canDiscover(form: DiscoverReady): boolean {
  return form.seed && form.login && !form.vaultLocked && form.portsOk && !form.jumpIncomplete;
}

export function readyLine(form: DiscoverReady): string {
  if (!form.seed && !form.login) return t('crawl.ready');
  if (!form.seed) return t('crawl.readyNeedSeed');
  if (!form.login) return t('crawl.readyNeedLogin');
  if (form.vaultLocked) return t('crawl.readyNeedVault');
  if (!form.portsOk) return t('discover.portProblem');
  if (form.jumpIncomplete) return t('discover.jumpServerIncomplete');
  return t('crawl.readyGo');
}

/**
 * What the run bar says: what went wrong or how the last run ended, and
 * under it, while the button is off, what the button waits for. A bar that
 * only told of the last run left a grey button with no reason for it: a
 * typed login is gone once another screen was looked at. With nothing to
 * tell of, the reason is the one line there is.
 */
export function runBar(form: DiscoverReady, said: string | null, running: boolean, leftOut = { now: 0, ofRun: 0 }): { line: string; needs: string | null; note: string | null } {
  // Of the run under way or just ended, else of the one that would start.
  const ofRun = leftOut.ofRun > 0 && (running || said !== null) ? t('crawl.keptWereLeftOut', { count: leftOut.ofRun }) : null;
  const ofNext = leftOut.now > 0 && !running && canDiscover(form) ? t('crawl.keptLeftOut', { count: leftOut.now }) : null;
  const note = ofRun ?? ofNext;
  if (running) return { line: said ?? t('crawl.running'), needs: null, note };
  if (said === null) return { line: readyLine(form), needs: null, note };
  return { line: said, needs: canDiscover(form) ? null : readyLine(form), note };
}
