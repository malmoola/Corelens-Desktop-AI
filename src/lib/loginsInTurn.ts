/**
 * Which saved logins a run tries after its first, as `project_login_order`
 * in `src-tauri/src/vault_commands.rs` decides it, so a form says what the
 * run will do. A login kept to chosen devices is not tried in turn, and
 * neither is a domain account.
 */
import type { CredentialSummary } from './ipc';

const domainAccount = (username: string): boolean => /[\\@]/.test(username);

export function loginsInTurn(
  saved: readonly CredentialSummary[],
  first: string | null | undefined,
): { inTurn: CredentialSummary[]; held: CredentialSummary[] } {
  const others = saved.filter((c) => c.kind === 'ssh' && c.id !== first && !domainAccount(c.username ?? ''));
  return { inTurn: others.filter((c) => !c.onlyWhereChosen), held: others.filter((c) => c.onlyWhereChosen) };
}
