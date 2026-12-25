import { useCallback, useEffect, useRef, useState, type KeyboardEvent } from 'react';

import { ipc, type VaultStatus } from '../lib/ipc';
import { useStore } from '../state/store';
import { t } from '../i18n';
import { vaultWaitingFor } from '../lib/vaultPassphrase';

/**
 * The step in front of every "save this password": is there a vault, and is it
 * open?
 *
 * This was written once inside `CredentialPicker` and then needed a second
 * time by the per-device override. Two copies of *create the vault, or unlock
 * it, and offer to hand the key to the operating system* is two chances to get
 * the security-shaped half of it wrong, so there is one copy and both use it.
 */
export interface VaultState {
  /** A vault file exists on this machine. */
  exists: boolean;
  /** It is open, so credentials can be read and written. */
  unlocked: boolean;
  /** The shortest passphrase the backend will accept for a new vault. */
  minimum: number;
  /** Whether this computer opens the vault by itself, as it was last left:
   *  `null` where nobody has said. */
  byItself: boolean | null;
}

/** The vault as the backend tells it. */
export const vaultState = (v: VaultStatus): VaultState => ({
  exists: v.exists,
  unlocked: v.unlocked,
  minimum: v.minimumPassphrase,
  byItself: v.keptInKeychain ? true : v.keychainDeclined ? false : null,
});

/** Before the backend has answered, and where it cannot. */
export const NO_VAULT: VaultState = { exists: false, unlocked: false, minimum: 12, byItself: null };

/** The vault's state, refreshed whenever anything in it changes.
 *
 *  `refresh` resolves with what it read rather than only setting state: a
 *  caller that has just asked "is the vault open?" needs the answer now, and
 *  the rendered copy is a render behind. Another chooser on the same form may
 *  have made the vault a moment ago. */
export function useVaultState(): { vault: VaultState; refresh: () => Promise<VaultState> } {
  const [vault, setVault] = useState<VaultState>(NO_VAULT);
  const refresh = useCallback(
    () =>
      ipc
        .vaultStatus()
        .then((v) => {
          const next = vaultState(v);
          setVault(next);
          return next;
        })
        .catch(() => NO_VAULT),
    [],
  );
  const vaultRevision = useStore((s) => s.vaultRevision);
  useEffect(() => {
    void refresh();
  }, [refresh, vaultRevision]);
  return { vault, refresh };
}

/** How the backend begins a refusal of a kept login while the vault is shut. */
const SHUT = /^The vault is locked\b/;

/**
 * Lets go of a form's "The vault is locked" once it is not.
 *
 * The refusal is about the vault and not about what was asked: with the
 * vault opened, on that form or in Settings, it told a person to do what had
 * just been done. Any other problem stays until the form is used again.
 */
export function useVaultRefusal(problem: string | null | undefined, clear: () => void) {
  const vaultRevision = useStore((s) => s.vaultRevision);
  const refused = !!problem && SHUT.test(problem);
  const letGo = useRef(clear);
  useEffect(() => { letGo.current = clear; });
  useEffect(() => {
    if (!refused) return;
    let live = true;
    void ipc.vaultStatus().then((v) => { if (live && v.unlocked) letGo.current(); }).catch(() => undefined);
    return () => { live = false; };
  }, [refused, vaultRevision]);
}

/**
 * What an import of saved logins asks for while this computer's own vault is
 * not open: that vault, there and then. The logins are sealed with its key
 * on the way in, so no passphrase of the file's can bring them in before.
 */
export function VaultForImport({ vault, onOpened, onCancel }: { vault: VaultState; onOpened: () => void; onCancel: () => void }) {
  const [problem, setProblem] = useState<string | null>(null);
  return (
    <div data-region="vault-for-import">
      <p className="cv-help" role="alert">{t('vaultGate.forImport')}</p>
      <VaultPassphraseForm vault={vault} verb={t('vaultGate.importVerb')} onOpened={onOpened} onCancel={onCancel} onProblem={setProblem} />
      {problem && <p className="cv-problem">{problem}</p>}
    </div>
  );
}

/**
 * Make the vault if there is none, unlock it if it is shut — then hand back.
 *
 * `onOpened` runs with the vault open, which is when the thing that put this
 * form up can finally do what it was asked to do.
 */
export function VaultPassphraseForm({
  vault,
  onOpened,
  onCancel,
  onProblem,
  disabled = false,
  verb = 'save',
}: {
  vault: VaultState;
  onOpened: () => void;
  onCancel: () => void;
  onProblem: (message: string | null) => void;
  disabled?: boolean;
  /** What the button says it will do once the vault is open — "save" here,
   *  "keep" where the surrounding form has always called it keeping. */
  verb?: string;
}) {
  const [passphrase, setPassphrase] = useState('');
  const [again, setAgain] = useState('');
  const { exists, unlocked, minimum, byItself } = vault;
  // As it was last left. A vault being made may be offered to open by
  // itself where nobody has said otherwise; one that is only being opened
  // is no reason for this computer to begin keeping its key.
  const [ticked, setTicked] = useState<boolean | null>(null);
  const keepKey = ticked ?? byItself ?? !exists;

  /** Why the button is not offered yet, or null. */
  const waitingFor = vaultWaitingFor({ exists, minimum, passphrase, again });
  const ready = waitingFor === null;

  const open = () => {
    onProblem(null);
    // Keeping the key in the system keychain is a step of its own, and an
    // optional one. A keychain that refuses (a Linux desktop with no Secret
    // Service) used to fail the whole of this: the vault was made and open,
    // what was being saved was not saved, and the next press answered "A
    // vault already exists". It answers with why, and the vault is open.
    // Taken off where the key was kept, it is let go of there and then.
    const keep = (): Promise<string | null> =>
      keepKey || byItself
        ? (keepKey ? ipc.rememberVaultKey() : ipc.forgetVaultKey()).then(() => null, (e: unknown) => {
          const why = e instanceof Error ? e.message : String(e);
          return keepKey ? t('vaultGate.keyNotKept', { why }) : t('vaultGate.keyNotForgotten', { why });
        })
        : Promise.resolve(null);
    const step: Promise<string | null> = unlocked
      ? Promise.resolve(null)
      : exists
        ? ipc.unlockVault(passphrase).then(keep)
        : passphrase !== again
          ? Promise.reject(new Error(t('vaultGate.differ')))
          : ipc.createVault(passphrase).then(keep);
    void step
      .then((notKept) => {
        setPassphrase('');
        setAgain('');
        // Every view of the vault reads it again: it has just been made or opened.
        useStore.getState().bumpVault();
        onOpened();
        if (notKept) useStore.getState().setStatusMessage(notKept);
      })
      .catch((e: unknown) => {
        onProblem(e instanceof Error ? e.message : String(e));
        // And after a failure, so what the form offers next is for the
        // vault as it now is.
        useStore.getState().bumpVault();
      });
  };

  /**
   * Enter in a passphrase field is this form's own: it opens the vault
   * when the form is ready to, and is never passed on. The form is shown
   * inside others (a Connect form, a login being saved), where an Enter
   * left to the browser would also submit the one around it: a session
   * dialled, or a form sent, by a key meant for the vault.
   */
  const onEnter = (e: KeyboardEvent<HTMLInputElement>) => {
    if (e.key !== 'Enter') return;
    e.preventDefault();
    if (ready && !disabled) open();
  };

  return (
    <div className="cv-keep-cred-form">
      <p className="cv-help">
        {exists
          ? 'The vault is locked. Its passphrase opens it; the credential goes in there, and only its id is written on the project.'
          : `Saved credentials live in an encrypted vault. Choose a passphrase for it — at least ${minimum} characters. It is never stored, and there is no recovery, because a recovery path is a second way in.`}
      </p>
      <label className="cv-field">
        <span>{t('vaultGate.vaultPassphrase')}</span>
        <input className="cv-input" type="password" value={passphrase} disabled={disabled}
          autoComplete={exists ? 'current-password' : 'new-password'}
          onChange={(e) => setPassphrase(e.target.value)}
          onKeyDown={onEnter} />
      </label>
      {!exists && (
        <label className="cv-field">
          <span>{t('vaultGate.again')}</span>
          <input className="cv-input" type="password" value={again} autoComplete="new-password" disabled={disabled}
            onChange={(e) => setAgain(e.target.value)}
            onKeyDown={onEnter} />
        </label>
      )}
      {/* And the point of the exercise: without this the passphrase is
          typed once per session instead of once ever. */}
      <label className="cv-check cv-check-inline"
        title={t('vaultGate.theKeyThatOpens')}>
        <input type="checkbox" checked={keepKey} disabled={disabled} onChange={(e) => setTicked(e.target.checked)} />
        {t('vaultGate.openTheVaultBy')}
      </label>
      {/* The buttons have a line of their own, and what is still missing is
          said under them: they stay where they are as it comes and goes. */}
      <div className="cv-keep-cred-actions">
        <button type="button" className="cv-btn cv-btn-start" onClick={open}
          disabled={disabled || !ready} title={waitingFor ?? undefined}>
          {exists ? `Unlock and ${verb}` : `Create vault and ${verb}`}
        </button>
        <button type="button" className="cv-btn" onClick={() => { onProblem(null); onCancel(); }}>
          Cancel
        </button>
      </div>
      {waitingFor && <p className="cv-help cv-vault-waiting">{waitingFor}</p>}
    </div>
  );
}
