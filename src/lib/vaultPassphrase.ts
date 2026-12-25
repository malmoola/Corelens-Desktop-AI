/**
 * Why a vault cannot be opened or made yet with what has been typed, or null
 * when it can: said beside the button that is off for that reason, in every
 * form that makes a vault or opens one. Twelve characters is the vault's
 * minimum; a button that only went grey looked broken.
 */
import { t } from '../i18n';

export function vaultWaitingFor(form: { exists: boolean; minimum: number; passphrase: string; again: string }): string | null {
  const { exists, minimum, passphrase, again } = form;
  if (!passphrase) return t('vaultGate.typeIt');
  if (exists) return null;
  if (passphrase.length < minimum) return t('vaultGate.tooShort', { more: t('plural.moreCharacter', { count: minimum - passphrase.length }), minimum });
  if (!again) return t('vaultGate.typeAgain');
  if (again !== passphrase) return t('vaultGate.differ');
  return null;
}
