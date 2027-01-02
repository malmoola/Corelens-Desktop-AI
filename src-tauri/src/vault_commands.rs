//! IPC for the credential vault.
//!
//! **No command returns a secret.** Credentials go in and references come
//! back; a stored password, community or key never crosses to the interface
//! again, in any form. A secret is visible while it is being typed and at no
//! other time. Someone who needs to know what is stored replaces it.
//!
//! That is an architectural promise rather than a rendering one, and a test
//! holds it: `no_command_returns_a_secret` reads this file and fails if any
//! command's return type could carry one.
//!
//! **A login belongs to one project, or to every project of one workspace.**
//! Every lookup names the project, the project is the one the window has
//! open, and a workspace's login is reached only through a project that is
//! in that workspace at the moment of asking. With none open nothing is
//! listed, saved or opened.
//!
//! The unlocked key lives in memory for the length of the app session and is
//! zeroed when it is dropped. It is never written anywhere.
//!
//! **A workspace's logins are sealed under a key of the workspace's own**,
//! which the database keeps only wrapped by the vault's key. One passphrase
//! still opens every workspace, and with the key kept in the keychain the
//! vault opens by itself, so this is no separation between customers while
//! the vault is open. What it gives is crypto-erase on delete: deleting a
//! workspace destroys its wrapped key, and its logins' ciphertext, wherever
//! a copy of it went, opens for nobody afterwards. A project's own logins,
//! and the ledger's signing key, stay under the vault's key.

use corelens_discover::snmp::{AuthKind, PrivKind, SnmpAuth};
use corelens_discover::ssh::{Credentials, Secret};
use corelens_discover::vault::{self, SealedSecret, VaultHeader, VaultKey};
use serde::Deserialize;
use tauri::State;

use crate::commands::AppState;
use crate::db;

type CmdResult<T> = Result<T, String>;

/// What every login command says with no project open.
const NO_PROJECT_OPEN: &str = "Open a project first: a saved login belongs to one project.";

/// What saving a login for every project of a workspace says in Unassigned.
const NOT_A_CUSTOMER: &str = "This project is in Unassigned, which is no customer's, so a login cannot be kept for every project of it. Save it for this project, or move the project into its customer's workspace first.";

/// The open project's login `id`, sealed: its own, or its workspace's. The
/// one way this file reaches a stored secret, so the one place the owner is
/// checked.
fn own_login(state: &AppState, id: &str) -> CmdResult<db::StoredCredential> {
    let conn = state.db.lock().map_err(db_err)?;
    let owner = db::may_use_credential(&conn, crate::commands::open_project(state).as_deref(), id)?;
    db::credential_of(&conn, &owner, id)
        .map_err(db_err)?
        .ok_or_else(|| "That saved credential no longer exists.".to_string())
}

pub fn db_err(e: impl std::fmt::Display) -> String {
    format!("Local database error: {e}")
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// What the interface is allowed to know about the vault.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultStatus {
    pub exists: bool,
    pub unlocked: bool,
    /// How many logins the open project may use, its workspace's
    /// included; none with no project open.
    pub credentials: usize,
    /// Every login on this machine, as a number only — what discarding the
    /// vault would discard.
    pub all_credentials: usize,
    /// Logins that belong to no project: left from before a login had an
    /// owner, or by a project deleted before deleting took them along.
    pub unowned_credentials: usize,
    /// Every project's FMC and ISE connections, those saved before they were
    /// a project's included: discarding the vault discards them too.
    pub manager_connections: usize,
    /// Whether the application's Meraki API key is among `all_credentials`.
    pub meraki_key: bool,
    pub minimum_passphrase: usize,
    /// Whether this machine keeps the vault key in its keychain.
    pub kept_in_keychain: bool,
    /// Whether keeping it there was turned off and not on again since: what
    /// a form that opens or makes the vault starts its tick from.
    pub keychain_declined: bool,
}

/// The setting that says the key is kept in the keychain, so the
/// keychain is only asked when it holds something — on macOS asking can show
/// a prompt.
const KEYCHAIN_SETTING: &str = "vaultKeyInKeychain";

fn kept_in_keychain(conn: &rusqlite::Connection) -> CmdResult<bool> {
    Ok(keychain_choice(conn)? == Some(true))
}

/// Whether this computer is to open the vault by itself, as it was last
/// left: `None` where nobody has said.
fn keychain_choice(conn: &rusqlite::Connection) -> CmdResult<Option<bool>> {
    Ok(db::all_settings(conn)
        .map_err(db_err)?
        .get(KEYCHAIN_SETTING)
        .map(|v| v == "1"))
}

/// Records that the key is not kept here because a person turned it off,
/// which a discarded vault does not undo.
fn decline_keychain(conn: &rusqlite::Connection) -> CmdResult<()> {
    db::set_setting(conn, KEYCHAIN_SETTING, Some("0")).map_err(db_err)
}

/// Keeps the unlocked vault's key in the system keychain, so the vault
/// opens by itself on this machine from now on.
#[tauri::command(async)]
pub fn remember_vault_key(state: State<'_, AppState>) -> CmdResult<()> {
    let guard = state.vault_key.lock().map_err(db_err)?;
    let key = guard
        .as_ref()
        .ok_or("Unlock the vault first; the key is kept only once it is open.")?;
    crate::keychain::remember(&crate::keychain::entry()?, key)?;
    let conn = state.db.lock().map_err(db_err)?;
    db::set_setting(&conn, KEYCHAIN_SETTING, Some("1")).map_err(db_err)
}

/// Removes the key from the keychain; the passphrase is needed again.
#[tauri::command(async)]
pub fn forget_vault_key(state: State<'_, AppState>) -> CmdResult<()> {
    crate::keychain::forget(&crate::keychain::entry()?)?;
    let conn = state.db.lock().map_err(db_err)?;
    decline_keychain(&conn)
}

/// Opens the vault with the kept key, when this machine keeps one.
/// `opened`, `off` (nothing kept here), or `stale` (what was kept no longer
/// opens this vault, and has been removed).
#[tauri::command(async)]
pub fn unlock_vault_from_keychain(state: State<'_, AppState>) -> CmdResult<String> {
    let header = {
        let conn = state.db.lock().map_err(db_err)?;
        if !kept_in_keychain(&conn)? {
            return Ok("off".into());
        }
        match db::vault_header(&conn).map_err(db_err)? {
            Some((salt, verifier)) => VaultHeader { salt, verifier },
            None => return Ok("off".into()),
        }
    };
    let outcome = crate::keychain::recall(&crate::keychain::entry()?, &header)?;
    Ok(match outcome {
        crate::keychain::Recalled::Opened(key) => {
            *state.vault_key.lock().map_err(db_err)? = Some(key);
            reseal_workspace_logins(&state);
            crate::mcp::ledger_sign::vault_opened(&state);
            "opened".into()
        }
        crate::keychain::Recalled::NothingKept | crate::keychain::Recalled::Stale => {
            let conn = state.db.lock().map_err(db_err)?;
            db::set_setting(&conn, KEYCHAIN_SETTING, None).map_err(db_err)?;
            "stale".into()
        }
    })
}

/// A saved credential as the interface sees it: everything except the secrets.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CredentialSummary {
    pub id: String,
    pub label: String,
    /// "ssh" or "snmp".
    pub kind: String,
    pub username: String,
    /// Algorithm words for SNMPv3. Not secret, and needed to show what a
    /// credential is configured for.
    pub detail: String,
    /// Whether a second secret is stored — an enable password, or an SNMPv3
    /// privacy password. Whether one exists is not itself a secret, and the
    /// interface needs it to render honestly.
    pub has_second_secret: bool,
    /// Kept for every project of the open project's workspace rather than
    /// for this project alone.
    pub for_workspace: bool,
    /// Offered only where it was chosen: see [`only_where_chosen`].
    pub only_where_chosen: bool,
}

#[tauri::command(async)]
pub fn vault_status(state: State<'_, AppState>) -> CmdResult<VaultStatus> {
    // Read before the database is taken: the vault comes first wherever
    // both are wanted.
    let unlocked = state.vault_key.lock().map_err(db_err)?.is_some();
    let conn = state.db.lock().map_err(db_err)?;
    let keychain = keychain_choice(&conn)?;
    let exists = db::vault_header(&conn).map_err(db_err)?.is_some();
    let credentials = match crate::commands::open_project(&state) {
        Some(project) => db::list_credentials(&conn, &project).map_err(db_err)?.len(),
        None => 0,
    };
    Ok(VaultStatus {
        exists,
        unlocked,
        credentials,
        all_credentials: db::count_credentials(&conn).map_err(db_err)?,
        unowned_credentials: db::unowned_credentials(&conn).map_err(db_err)?,
        manager_connections: crate::managers::count(&conn).map_err(db_err)?,
        meraki_key: crate::meraki::app_key_kept(&conn).map_err(db_err)?,
        minimum_passphrase: vault::MIN_PASSPHRASE,
        kept_in_keychain: keychain == Some(true),
        keychain_declined: keychain == Some(false),
    })
}

/// Creates the vault and leaves it unlocked for this session.
#[tauri::command(async)]
pub fn create_vault(state: State<'_, AppState>, passphrase: String) -> CmdResult<()> {
    create(&state, &passphrase)
}

/// [`create_vault`]; the ledger's signing key is made with the vault.
pub(crate) fn create(state: &AppState, passphrase: &str) -> CmdResult<()> {
    {
        // The vault before the database, wherever both are held.
        let mut slot = state.vault_key.lock().map_err(db_err)?;
        let conn = state.db.lock().map_err(db_err)?;
        if db::vault_header(&conn).map_err(db_err)?.is_some() {
            return Err("A vault already exists. Unlock it, or discard it and start again.".into());
        }
        let (header, key) = vault::create(passphrase).map_err(|e| e.to_string())?;
        db::create_vault(&conn, &header.salt, &header.verifier, now_ms()).map_err(db_err)?;
        *slot = Some(key);
    }
    crate::mcp::ledger_sign::vault_made(state);
    Ok(())
}

/// Opens the vault; every chain of the ledger is then signed, what was owed
/// while it was locked included.
#[tauri::command(async)]
pub fn unlock_vault(state: State<'_, AppState>, passphrase: String) -> CmdResult<()> {
    unlock(&state, &passphrase)
}

/// [`unlock_vault`]; a workspace's logins still under the vault's key are
/// sealed again under the workspace's own.
pub(crate) fn unlock(state: &AppState, passphrase: &str) -> CmdResult<()> {
    let header = {
        let conn = state.db.lock().map_err(db_err)?;
        db::vault_header(&conn)
            .map_err(db_err)?
            .ok_or("There is no vault yet. Create one before unlocking it.")?
    };
    let key = vault::unlock(
        passphrase,
        &VaultHeader {
            salt: header.0,
            verifier: header.1,
        },
    )
    .map_err(|e| e.to_string())?;
    *state.vault_key.lock().map_err(db_err)? = Some(key);
    reseal_workspace_logins(state);
    crate::mcp::ledger_sign::vault_opened(state);
    Ok(())
}

/// Locks the vault, dropping the key.
#[tauri::command]
pub fn lock_vault(state: State<'_, AppState>) -> CmdResult<()> {
    // Dropping it zeroes it — VaultKey is ZeroizeOnDrop.
    *state.vault_key.lock().map_err(db_err)? = None;
    Ok(())
}

/// Discards the vault and everything in it.
///
/// The only way past a forgotten passphrase, and destructive by necessity:
/// without the key the stored rows are unreadable, so keeping them would be
/// keeping rubbish, and leaving them would make a new vault look like it had
/// contents. Returns how many credentials went, for the confirmation.
///
/// The ledger's signing key is sealed with the vault key and goes with it;
/// the ledger records that it was destroyed, and the next key made says
/// which one it replaces.
#[tauri::command(async)]
pub fn discard_vault(state: State<'_, AppState>) -> CmdResult<usize> {
    discard(&state)
}

/// [`discard_vault`].
pub(crate) fn discard(state: &AppState) -> CmdResult<usize> {
    // The vault before the database, wherever both are held.
    let mut slot = state.vault_key.lock().map_err(db_err)?;
    let conn = state.db.lock().map_err(db_err)?;
    let removed = db::destroy_vault(&conn).map_err(db_err)?;
    // The FMC and ISE connections were sealed under the same key.
    let _ = crate::managers::discard(&conn);
    *slot = None;
    drop(slot);
    if !db::erase_deleted(&conn).unwrap_or(false) {
        crate::applog::warn("vault", "the discarded vault's rows are deleted; the write-ahead log could not be emptied yet and is at the next checkpoint");
    }
    if let Err(e) = crate::mcp::ledger_sign::vault_discarded(&state.ledger_keys, &conn) {
        crate::applog::warn("ledger", &e);
    }
    // A key kept for the vault that is gone goes with it.
    if kept_in_keychain(&conn)? {
        if let Ok(entry) = crate::keychain::entry() {
            let _ = crate::keychain::forget(&entry);
        }
        db::set_setting(&conn, KEYCHAIN_SETTING, None).map_err(db_err)?;
    }
    Ok(removed)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SaveCredential {
    /// Absent for a new credential.
    pub id: Option<String>,
    pub label: String,
    /// "ssh" or "snmp".
    pub kind: String,
    pub username: String,
    pub secret: String,
    /// Enable password, or SNMPv3 privacy password.
    pub second_secret: Option<String>,
    /// SNMPv3 algorithm words, for example "sha|aes 256"; for an API login,
    /// its HTTPS port.
    pub detail: Option<String>,
    /// Whose it is: `true` for every project of the open project's
    /// workspace, `false` for the open project alone. Absent, a login being
    /// changed stays whose it was and a new one is the project's.
    pub for_workspace: Option<bool>,
}

#[tauri::command(async)]
pub fn save_credential(
    state: State<'_, AppState>,
    credential: SaveCredential,
) -> CmdResult<String> {
    // Asked here, so every login command names the project it acts in.
    save(&state, crate::commands::open_project(&state), credential)
}

/// [`save_credential`].
///
/// A login whose owner the save changes moves: it is written under the new
/// owner and removed from the old in one transaction, so it is never in
/// both and never in neither.
fn save(state: &AppState, open: Option<String>, credential: SaveCredential) -> CmdResult<String> {
    let guard = state.vault_key.lock().map_err(db_err)?;
    let key = guard
        .as_ref()
        .ok_or_else(|| vault::VaultError::Locked.to_string())?;

    let id = credential
        .id
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());

    // Into the open project or its workspace, and only there. An id that
    // another project or another workspace also uses is that one's own row
    // and is not touched.
    let project = open.ok_or(NO_PROJECT_OPEN)?;
    let conn = state.db.lock().map_err(db_err)?;
    let was = db::may_use_credential(&conn, Some(&project), &id).ok();
    let owner = match credential.for_workspace {
        Some(true) => db::LoginOwner::Workspace(
            db::login_workspace(&conn, &project)
                .map_err(db_err)?
                .ok_or(NOT_A_CUSTOMER)?,
        ),
        Some(false) => db::LoginOwner::Project(project),
        None => was.clone().unwrap_or(db::LoginOwner::Project(project)),
    };
    let tx = conn.unchecked_transaction().map_err(db_err)?;
    // Sealed under the owner's key: a workspace's own, made here the first
    // time, in this transaction; a project's, the vault's.
    let (seal_key, sealed_by) = sealing_key(&tx, key, &owner)?;
    let sealed = vault::seal(&seal_key, &credential.secret).map_err(|e| e.to_string())?;
    let extra = match credential.second_secret.filter(|s| !s.is_empty()) {
        None => None,
        Some(s) => {
            let e = vault::seal(&seal_key, &s).map_err(|err| err.to_string())?;
            Some((e.nonce, e.ciphertext))
        }
    };
    let stored = db::StoredCredential {
        id: id.clone(),
        label: credential.label,
        kind: credential.kind,
        username: credential.username,
        secret: (sealed.nonce, sealed.ciphertext),
        extra,
        detail: credential.detail.unwrap_or_default(),
        workspace_key: sealed_by,
    };
    db::save_credential_of(&tx, &owner, &stored, now_ms()).map_err(db_err)?;
    if was.is_none() {
        offer_new_only_where_chosen(&tx, &stored).map_err(db_err)?;
    }
    if let Some(was) = was.filter(|w| *w != owner) {
        db::delete_credential_of(&tx, &was, &id).map_err(db_err)?;
    }
    tx.commit().map_err(db_err)?;
    Ok(id)
}

/// Removes the logins that belong to no project and no workspace. They
/// cannot be listed, used or handed to a project — a login is typed into the
/// project it is for — so the one thing left to do with them is this.
/// Returns how many went.
#[tauri::command(async)]
pub fn delete_unowned_credentials(state: State<'_, AppState>) -> CmdResult<usize> {
    let conn = state.db.lock().map_err(db_err)?;
    db::delete_unowned_credentials(&conn).map_err(db_err)
}

/// The saved credentials, without their secrets.
///
/// Works while locked, on purpose: knowing that a credential called "Core
/// switches" exists is not the same as knowing its password, and a list that
/// vanished when locked would make the vault unusable to reason about.
///
/// The open project's and its workspace's, and no other's. With no project
/// open there are none to list: the start screen is not a project.
#[tauri::command(async)]
pub fn list_credentials(state: State<'_, AppState>) -> CmdResult<Vec<CredentialSummary>> {
    list(&state, crate::commands::open_project(&state))
}

/// [`list_credentials`].
fn list(state: &AppState, open: Option<String>) -> CmdResult<Vec<CredentialSummary>> {
    let Some(project) = open else {
        return Ok(Vec::new());
    };
    let conn = state.db.lock().map_err(db_err)?;
    let rows = db::list_credentials(&conn, &project).map_err(db_err)?;
    let chosen = only_where_chosen(&conn).map_err(db_err)?;
    let mut out = Vec::with_capacity(rows.len());
    for (id, label, kind, username, detail, for_workspace) in rows {
        // Only to report whether one exists — the value is not read.
        let has_second_secret = db::credential(&conn, &project, &id)
            .map_err(db_err)?
            .map(|c| c.extra.is_some())
            .unwrap_or(false);
        out.push(CredentialSummary {
            only_where_chosen: chosen.contains(&id),
            id,
            label,
            kind,
            username,
            detail,
            has_second_secret,
            for_workspace,
        });
    }
    Ok(out)
}

/// The logins the person said are never tried in turn: each goes only to the
/// devices it was chosen for, by hand or by a saved-login rule. With none
/// marked, every login of a project is tried on a device that has none of
/// its own, which is what a login of more than the one device should not be.
fn only_where_chosen(
    conn: &rusqlite::Connection,
) -> rusqlite::Result<std::collections::BTreeSet<String>> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS credentials_only_where_chosen (id TEXT PRIMARY KEY);",
    )?;
    let mut stmt = conn.prepare("SELECT id FROM credentials_only_where_chosen")?;
    let rows = stmt.query_map([], |r| r.get(0))?;
    rows.collect()
}

/// A login new to this computer, typed or imported, is offered only where
/// it is chosen until the person says otherwise.
fn offer_new_only_where_chosen(
    conn: &rusqlite::Connection,
    login: &db::StoredCredential,
) -> rusqlite::Result<()> {
    if login.kind == "ssh" {
        only_where_chosen(conn)?;
        conn.execute(
            "INSERT OR IGNORE INTO credentials_only_where_chosen (id) VALUES (?1)",
            [&login.id],
        )?;
    }
    Ok(())
}

/// The setting that says the notice about earlier logins has been answered.
const EARLIER_LOGINS_TOLD: &str = "earlierLoginsTold";

/// How many SSH logins were saved before new ones came to be offered only
/// where they are chosen, and are still tried in turn: what the notice at
/// the first start says. None once it was answered, or where there was
/// nothing to say, so a login unticked later never brings it up.
#[tauri::command(async)]
pub fn credentials_tried_in_turn(state: State<'_, AppState>) -> CmdResult<usize> {
    earlier_logins(&state)
}

fn earlier_logins(state: &AppState) -> CmdResult<usize> {
    let conn = state.db.lock().map_err(db_err)?;
    let told = db::all_settings(&conn)
        .map_err(db_err)?
        .contains_key(EARLIER_LOGINS_TOLD);
    if told {
        return Ok(0);
    }
    only_where_chosen(&conn).map_err(db_err)?;
    let count: i64 = conn
        .query_row(
            "SELECT count(DISTINCT id) FROM credentials WHERE kind = 'ssh'
             AND id NOT IN (SELECT id FROM credentials_only_where_chosen)",
            [],
            |r| r.get(0),
        )
        .map_err(db_err)?;
    if count == 0 {
        db::set_setting(&conn, EARLIER_LOGINS_TOLD, Some("1")).map_err(db_err)?;
    }
    Ok(count as usize)
}

/// The notice answered: `only` marks every saved SSH login of this computer
/// as one to offer only where it was chosen; otherwise all stay as they are.
#[tauri::command(async)]
pub fn credentials_tried_in_turn_settle(state: State<'_, AppState>, only: bool) -> CmdResult<()> {
    settle_earlier_logins(&state, only)
}

fn settle_earlier_logins(state: &AppState, only: bool) -> CmdResult<()> {
    let conn = state.db.lock().map_err(db_err)?;
    only_where_chosen(&conn).map_err(db_err)?;
    if only {
        conn.execute(
            "INSERT OR IGNORE INTO credentials_only_where_chosen (id)
             SELECT DISTINCT id FROM credentials WHERE kind = 'ssh'",
            [],
        )
        .map_err(db_err)?;
    }
    db::set_setting(&conn, EARLIER_LOGINS_TOLD, Some("1")).map_err(db_err)
}

/// Marks a login as one to offer only where it was chosen, or as one to try
/// in turn again.
#[tauri::command(async)]
pub fn credential_only_where_chosen(
    state: State<'_, AppState>,
    id: String,
    only: bool,
) -> CmdResult<()> {
    mark_only_where_chosen(&state, crate::commands::open_project(&state), &id, only)
}

fn mark_only_where_chosen(
    state: &AppState,
    open: Option<String>,
    id: &str,
    only: bool,
) -> CmdResult<()> {
    let conn = state.db.lock().map_err(db_err)?;
    db::may_use_credential(&conn, open.as_deref(), id)?;
    only_where_chosen(&conn).map_err(db_err)?;
    conn.execute(
        if only {
            "INSERT OR IGNORE INTO credentials_only_where_chosen (id) VALUES (?1)"
        } else {
            "DELETE FROM credentials_only_where_chosen WHERE id = ?1"
        },
        [id],
    )
    .map_err(db_err)?;
    Ok(())
}

/// How many logins are kept for every project of a workspace: a number and
/// nothing of the logins themselves, so the question before a project moves
/// can say whether there is anything to say. It reads what is kept on this
/// computer and reaches nothing, so it asks no licence and answers while
/// the app is read-only.
#[tauri::command(async)]
pub fn workspace_login_count(state: State<'_, AppState>, workspace_id: String) -> CmdResult<usize> {
    login_count(&state, &workspace_id)
}

fn login_count(state: &AppState, workspace: &str) -> CmdResult<usize> {
    let conn = state.db.lock().map_err(db_err)?;
    db::workspace_login_count(&conn, workspace).map_err(db_err)
}

/// Deletes a login the open project may use: its own, or its workspace's,
/// which then goes for every project of that workspace.
#[tauri::command(async)]
pub fn delete_credential(state: State<'_, AppState>, id: String) -> CmdResult<()> {
    delete(&state, crate::commands::open_project(&state), &id)
}

/// [`delete_credential`].
fn delete(state: &AppState, open: Option<String>, id: &str) -> CmdResult<()> {
    let conn = state.db.lock().map_err(db_err)?;
    let owner = db::may_use_credential(&conn, open.as_deref(), id)?;
    db::delete_credential_of(&conn, &owner, id).map_err(db_err)?;
    let _ = conn.execute(
        "DELETE FROM credentials_only_where_chosen WHERE id = ?1",
        [id],
    );
    // No host is remembered as accepting a login that is gone.
    db::forget_accepted_logins_of(&conn, &owner, id).map_err(db_err)?;
    Ok(())
}

/// The vault as a portable bundle, still encrypted.
///
/// Exists so credentials can move to another machine deliberately. What comes
/// out is ciphertext and the salt needed to derive the key again — importing it
/// requires the same passphrase, so this is not a way to read secrets.
///
/// It is still the most dangerous thing the app can write: it is every stored
/// credential in one file, and its safety rests entirely on the passphrase. The
/// interface defaults to leaving it out and says so plainly.
///
/// Only the logins the open project may use travel — its own and its
/// workspace's — and of those only the ones `ids` names when it is given. A package exported from one project once carried
/// every credential the vault held, other projects' included.
///
/// The ledger's signing key is not carried: it stays in this machine's
/// keychain, so the record this machine signed is never signed anywhere else.
#[tauri::command(async)]
pub fn export_vault(
    state: State<'_, AppState>,
    ids: Option<Vec<String>>,
) -> CmdResult<serde_json::Value> {
    crate::licence::permit(&state, crate::licence::Action::Export)?;
    export_package(
        &state,
        crate::commands::open_project(&state),
        ids.as_deref(),
    )
}

/// [`export_vault`].
fn export_package(
    state: &AppState,
    open: Option<String>,
    ids: Option<&[String]>,
) -> CmdResult<serde_json::Value> {
    // Only with the vault open. It hands out ciphertext and the salt, which
    // is everything a passphrase would be guessed against — not something to
    // give to whoever reaches a locked app.
    let guard = state.vault_key.lock().map_err(db_err)?;
    let key = guard
        .as_ref()
        .ok_or_else(|| vault::VaultError::Locked.to_string())?;
    let conn = state.db.lock().map_err(db_err)?;
    let (salt, verifier) = db::vault_header(&conn)
        .map_err(db_err)?
        .ok_or("There is no vault to export.")?;

    let project = open.ok_or(NO_PROJECT_OPEN)?;
    let all: Vec<String> = db::list_credentials(&conn, &project)
        .map_err(db_err)?
        .into_iter()
        .map(|(id, ..)| id)
        .collect();
    let mut items = Vec::new();
    for id in chosen(&all, ids) {
        if let Some(c) = db::credential(&conn, &project, &id).map_err(db_err)? {
            // The package opens with the vault's passphrase alone, so a
            // workspace's login, sealed under its workspace's key, goes
            // sealed again under the vault's.
            let c = under_the_vault_key(&conn, key, c)?;
            items.push(serde_json::json!({
                "id": c.id,
                "label": c.label,
                "kind": c.kind,
                "username": c.username,
                "detail": c.detail,
                "secretNonce": c.secret.0,
                "secretCipher": c.secret.1,
                "extraNonce": c.extra.as_ref().map(|e| e.0.clone()),
                "extraCipher": c.extra.as_ref().map(|e| e.1.clone()),
            }));
        }
    }

    Ok(serde_json::json!({
        "vaultVersion": 1,
        "salt": salt,
        "verifier": verifier,
        "credentials": items,
    }))
}

/// Takes the credentials out of an exported project package.
///
/// The credentials in that file are sealed under the *exporting* machine's
/// key, so importing them needs that machine's passphrase — there is no way
/// around it, and no way to check the file is worth importing without it.
/// Each secret is opened with the imported key and resealed under this
/// vault's, so nothing on disk here is ever encrypted with someone else's
/// passphrase.
///
/// Requires the local vault to be unlocked: this writes into it.
///
/// With `check_only`, everything is opened and re-sealed but nothing is
/// written and no project is needed: the start screen asks this before it
/// makes the imported project, so a wrong passphrase is said where it was
/// typed, and then imports into the project it has just opened.
///
/// A package carries no ledger signing key, and an import brings none: the
/// key this machine signs with stays the one it made.
#[tauri::command(async)]
pub fn import_vault(
    state: State<'_, AppState>,
    vault: serde_json::Value,
    passphrase: String,
    check_only: Option<bool>,
) -> CmdResult<ImportedVault> {
    // Into the open project: an imported login is that project's. Asked
    // here and needed only for the writing, so a check works with none.
    let project = crate::commands::open_project(&state);
    import_into(
        &state,
        project,
        &vault,
        &passphrase,
        check_only == Some(true),
    )
}

/// What an import brought: how many logins, and the id each was exported
/// under mapped to the id it has here, so the project's references to
/// them — its own logins, its devices', its rules — can follow.
#[derive(Debug, Default, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportedVault {
    /// How many were added.
    pub count: usize,
    pub ids: std::collections::BTreeMap<String, String>,
    /// How many of the file's logins the workspace already keeps, the same
    /// in everything: not added a second time.
    pub already: usize,
    /// The names of those the workspace keeps with another password, key or
    /// user than the file's: left as they are.
    pub differ: Vec<String>,
    /// The names of those added although a login the same in everything was
    /// kept under another id: projects name a login by the id in the file.
    pub beside: Vec<String>,
}

fn import_into(
    state: &AppState,
    project: Option<String>,
    vault: &serde_json::Value,
    passphrase: &str,
    check_only: bool,
) -> CmdResult<ImportedVault> {
    let guard = state.vault_key.lock().map_err(db_err)?;
    let local = guard
        .as_ref()
        .ok_or_else(|| vault::VaultError::Locked.to_string())?;

    let bytes = |v: &serde_json::Value| -> Option<Vec<u8>> {
        v.as_array()?
            .iter()
            .map(|n| n.as_u64().and_then(|x| u8::try_from(x).ok()))
            .collect()
    };

    let header = vault::VaultHeader {
        salt: bytes(&vault["salt"]).ok_or("That package's credentials are damaged.")?,
        verifier: bytes(&vault["verifier"]).ok_or("That package's credentials are damaged.")?,
    };
    // Fails here, before anything is written, if the passphrase is wrong.
    let source = vault::unlock(passphrase, &header).map_err(|e| e.to_string())?;

    let items = vault["credentials"]
        .as_array()
        .ok_or("That package has no credentials to import.")?;

    // Every one opened and re-sealed before anything is written.
    let mut resealed = Vec::with_capacity(items.len());
    let mut ids = std::collections::BTreeMap::new();
    for item in items {
        let reseal = |nonce: &serde_json::Value,
                      cipher: &serde_json::Value|
         -> CmdResult<Option<(Vec<u8>, Vec<u8>)>> {
            let (Some(nonce), Some(ciphertext)) = (bytes(nonce), bytes(cipher)) else {
                return Ok(None);
            };
            let plain = vault::open(&source, &vault::SealedSecret { nonce, ciphertext })
                .map_err(|e| e.to_string())?;
            let sealed = vault::seal(local, &plain).map_err(|e| e.to_string())?;
            Ok(Some((sealed.nonce, sealed.ciphertext)))
        };

        let Some(secret) = reseal(&item["secretNonce"], &item["secretCipher"])? else {
            continue;
        };
        let extra = reseal(&item["extraNonce"], &item["extraCipher"])?;

        let text = |k: &str| item[k].as_str().unwrap_or_default().to_string();
        let stored = db::StoredCredential {
            // A fresh id: an import must not overwrite a local credential that
            // happens to share one, which two vaults seeded from the same
            // export would.
            id: uuid::Uuid::new_v4().to_string(),
            label: text("label"),
            kind: text("kind"),
            username: text("username"),
            secret,
            extra,
            detail: text("detail"),
            workspace_key: None,
        };
        if let Some(was) = item["id"].as_str().filter(|x| !x.is_empty()) {
            ids.insert(was.to_string(), stored.id.clone());
        }
        resealed.push(stored);
    }
    if check_only {
        return Ok(ImportedVault {
            count: resealed.len(),
            ..Default::default()
        });
    }

    let project = project.ok_or(NO_PROJECT_OPEN)?;
    let conn = state.db.lock().map_err(db_err)?;
    for stored in &resealed {
        db::save_credential(&conn, &project, stored, now_ms()).map_err(db_err)?;
        offer_new_only_where_chosen(&conn, stored).map_err(db_err)?;
    }
    Ok(ImportedVault {
        count: resealed.len(),
        ids,
        ..Default::default()
    })
}

/// What a file of one workspace's logins says it is, so that no other
/// JSON file is taken for one.
const WORKSPACE_LOGINS_FORMAT: &str = "corelens-workspace-logins";
const WORKSPACE_LOGINS_VERSION: u64 = 1;

/// Exporting or importing a workspace's logins in Unassigned.
const NO_WORKSPACE: &str = "This project is in Unassigned, which is no customer's, so no logins are kept for a whole workspace here. Move the project into its customer's workspace first.";
const NOTHING_TO_EXPORT: &str =
    "This workspace keeps no logins for all its projects, so there is nothing to export.";
const NOT_WORKSPACE_LOGINS: &str = "That file is not an export of a workspace's logins.";
const NEWER_WORKSPACE_LOGINS: &str = "That file of a workspace's logins was written by a newer Corelens. Update Corelens and import it again.";
const WRONG_EXPORT_PASSPHRASE: &str = "That passphrase does not open this file. It is the passphrase typed when the logins were exported, not this vault's.";
const CHANGED_FILE: &str =
    "This file has been changed or damaged since it was exported, so nothing in it was imported.";

/// One login as a workspace's export carries it. The whole list is sealed
/// as one text under the export passphrase, so nothing of it — not even a
/// name — is readable without that passphrase, and a list that was cut,
/// reordered or edited does not open. Its secrets are zeroed when it is
/// dropped.
#[derive(serde::Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CarriedLogin {
    id: String,
    label: String,
    kind: String,
    username: String,
    detail: String,
    secret: String,
    second_secret: Option<String>,
}

impl CarriedLogin {
    /// Whether `kept` is this login by its id.
    fn is_kept_as(&self, kept: &db::StoredCredential) -> bool {
        !self.id.trim().is_empty() && kept.id == self.id
    }

    /// Whether `kept` is the same in all that is shown of it.
    fn shows_as(&self, kept: &db::StoredCredential) -> bool {
        kept.label.trim() == self.label.trim()
            && kept.kind == self.kind
            && kept.username == self.username
            && kept.detail == self.detail
    }

    /// Whether its secrets are these; no second one and an empty one are
    /// alike.
    fn has_secrets(&self, first: &str, second: Option<&str>) -> bool {
        self.secret == first && self.second_secret.as_deref().unwrap_or("") == second.unwrap_or("")
    }
}

impl Drop for CarriedLogin {
    fn drop(&mut self) {
        use zeroize::Zeroize;
        self.secret.zeroize();
        if let Some(s) = self.second_secret.as_mut() {
            s.zeroize();
        }
    }
}

#[derive(serde::Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CarriedLogins {
    logins: Vec<CarriedLogin>,
}

/// A workspace's logins, sealed and ready to be written as a file. It
/// stays in Rust: the page is told only how many went.
#[derive(Debug)]
struct WorkspaceVaultExport {
    /// The file's text: the logins sealed under the export passphrase.
    contents: String,
    count: usize,
}

/// The logins kept for every project of the open project's workspace, in
/// a file of their own sealed under a passphrase the person gives here.
///
/// No project's own login goes, and nothing of any other workspace. Each
/// secret is opened with this vault's key and sealed again, with the rest
/// of the list, under a key derived from the export passphrase, so the
/// file opens with that passphrase alone and never with this vault's. The
/// file is the only place the logins leave by; the log says how many went,
/// once the file is written, and nothing else: not where it was written.
///
/// It is the one way a stored secret leaves sealed under anything but this
/// vault's key, so the vault being open is not enough: a key kept in the
/// keychain opens it with nobody typing anything. This vault's passphrase
/// is asked again, `vault_passphrase`, and checked against the vault as
/// unlocking checks it, before any secret is opened.
///
/// Open while the app is read-only: it reads what is kept and reaches no
/// device.
#[tauri::command(async)]
pub fn export_workspace_vault(
    state: State<'_, AppState>,
    vault_passphrase: String,
    passphrase: String,
    token: String,
) -> CmdResult<usize> {
    crate::licence::permit(&state, crate::licence::Action::Export)?;
    let vault_passphrase = zeroize::Zeroizing::new(vault_passphrase);
    let passphrase = zeroize::Zeroizing::new(passphrase);
    export_workspace_to(
        &state,
        crate::commands::open_project(&state),
        &vault_passphrase,
        &passphrase,
        &token,
    )
}

/// What exporting a workspace's logins says when the vault's passphrase
/// typed for it is not this vault's.
const WRONG_VAULT_PASSPHRASE: &str = "That is not this vault's passphrase. Exporting a workspace's logins asks for it again, even while the vault is open.";

/// Whether the passphrase typed is this vault's: what the export asks
/// before the save dialog, so a mistyped one is said where it was typed and
/// no file has been chosen for nothing. The export checks it again.
#[tauri::command(async)]
pub fn check_vault_passphrase(state: State<'_, AppState>, passphrase: String) -> CmdResult<()> {
    let passphrase = zeroize::Zeroizing::new(passphrase);
    vault_passphrase_holds(&state, &passphrase)
}

/// Whether `vault_passphrase` is this vault's, derived and checked as
/// unlocking it does, with the same cost to every guess. The key it
/// derives is dropped, and zeroed, here.
fn vault_passphrase_holds(state: &AppState, vault_passphrase: &str) -> CmdResult<()> {
    let (salt, verifier) = {
        let conn = state.db.lock().map_err(db_err)?;
        db::vault_header(&conn)
            .map_err(db_err)?
            .ok_or_else(|| vault::VaultError::Locked.to_string())?
    };
    // Derived with no lock held: it takes a moment.
    match vault::unlock(vault_passphrase, &VaultHeader { salt, verifier }) {
        Ok(_) => Ok(()),
        Err(vault::VaultError::WrongPassphrase) => Err(WRONG_VAULT_PASSPHRASE.into()),
        Err(e) => Err(e.to_string()),
    }
}

/// [`export_workspace_vault`]: seals the logins and writes the file where
/// the save dialog behind `token` pointed, which spends it. The page asks
/// for the dialog first, so a cancelled one seals nothing, and the sealed
/// text never passes through the page. The log says the logins were
/// exported only once the file is written.
fn export_workspace_to(
    state: &AppState,
    open: Option<String>,
    vault_passphrase: &str,
    passphrase: &str,
    token: &str,
) -> CmdResult<usize> {
    // Sealed before the dialog's token is spent, so a mistyped vault
    // passphrase can be typed again without choosing the file again.
    // Sealed and not written is not exported, and nothing is logged.
    let out = export_workspace(state, open, vault_passphrase, passphrase)?;
    let path = state.export_targets.take(token)?;
    std::fs::write(&path, out.contents.as_bytes())
        .map_err(|e| format!("Could not write {}: {e}", path.display()))?;
    let count = out.count;
    crate::applog::info("vault", &format!("exported {count} logins kept for a workspace to a file, sealed under an export passphrase"));
    Ok(count)
}

/// [`export_workspace_vault`], sealed and not written: nothing is opened
/// before [`vault_passphrase_holds`] has.
fn export_workspace(
    state: &AppState,
    open: Option<String>,
    vault_passphrase: &str,
    passphrase: &str,
) -> CmdResult<WorkspaceVaultExport> {
    use base64::Engine as _;
    let project = open.ok_or(NO_PROJECT_OPEN)?;
    if passphrase.chars().count() < vault::MIN_PASSPHRASE {
        return Err(vault::VaultError::PassphraseTooShort(vault::MIN_PASSPHRASE).to_string());
    }
    vault_passphrase_holds(state, vault_passphrase)?;
    let carried = {
        // The vault before the database, wherever both are held.
        let guard = state.vault_key.lock().map_err(db_err)?;
        let key = guard
            .as_ref()
            .ok_or_else(|| vault::VaultError::Locked.to_string())?;
        let conn = state.db.lock().map_err(db_err)?;
        let workspace = db::login_workspace(&conn, &project)
            .map_err(db_err)?
            .ok_or(NO_WORKSPACE)?;
        let mut logins = Vec::new();
        for c in db::workspace_credentials(&conn, &workspace).map_err(db_err)? {
            let key = &login_key(&conn, key, &c)?;
            let second_secret = match &c.extra {
                Some(e) => Some(open_secret(key, e)?),
                None => None,
            };
            logins.push(CarriedLogin {
                secret: open_secret(key, &c.secret)?,
                second_secret,
                id: c.id,
                label: c.label,
                kind: c.kind,
                username: c.username,
                detail: c.detail,
            });
        }
        CarriedLogins { logins }
    };
    if carried.logins.is_empty() {
        return Err(NOTHING_TO_EXPORT.into());
    }
    // Sealed with no lock held: deriving the export key takes a moment.
    let text = zeroize::Zeroizing::new(serde_json::to_string(&carried).map_err(|e| e.to_string())?);
    let sealed = vault::seal_under_passphrase(passphrase, &text).map_err(|e| e.to_string())?;
    let b64 = |b: &[u8]| base64::engine::general_purpose::STANDARD.encode(b);
    let file = serde_json::json!({
        "format": WORKSPACE_LOGINS_FORMAT,
        "version": WORKSPACE_LOGINS_VERSION,
        "salt": b64(&sealed.header.salt),
        "verifier": b64(&sealed.header.verifier),
        "nonce": b64(&sealed.sealed.nonce),
        "sealed": b64(&sealed.sealed.ciphertext),
    });
    // Not logged here: sealed is not yet exported. The write logs it.
    Ok(WorkspaceVaultExport {
        contents: serde_json::to_string_pretty(&file).map_err(|e| e.to_string())?,
        count: carried.logins.len(),
    })
}

/// The sealed parts of a workspace's logins file, or why it is not one.
fn workspace_logins_file(contents: &str) -> CmdResult<vault::PassphraseSealed> {
    use base64::Engine as _;
    let v: serde_json::Value = serde_json::from_str(contents).map_err(|_| NOT_WORKSPACE_LOGINS)?;
    if v["format"].as_str() != Some(WORKSPACE_LOGINS_FORMAT) {
        return Err(NOT_WORKSPACE_LOGINS.into());
    }
    match v["version"].as_u64() {
        Some(WORKSPACE_LOGINS_VERSION) => {}
        Some(n) if n > WORKSPACE_LOGINS_VERSION => return Err(NEWER_WORKSPACE_LOGINS.into()),
        _ => return Err(CHANGED_FILE.into()),
    }
    let part = |k: &str| -> CmdResult<Vec<u8>> {
        v[k].as_str()
            .and_then(|s| base64::engine::general_purpose::STANDARD.decode(s).ok())
            .ok_or_else(|| CHANGED_FILE.to_string())
    };
    Ok(vault::PassphraseSealed {
        header: VaultHeader {
            salt: part("salt")?,
            verifier: part("verifier")?,
        },
        sealed: SealedSecret {
            nonce: part("nonce")?,
            ciphertext: part("sealed")?,
        },
    })
}

/// Brings a workspace's logins, exported with
/// [`export_workspace_vault`], into the open project's workspace: each
/// becomes a login of every project of it.
///
/// Needs the passphrase the file was exported with, and this vault
/// unlocked, which may be a vault made a moment ago. Every login is opened
/// and sealed again under this vault's key before anything is written, and
/// all are written in one transaction, so a wrong passphrase or a changed
/// file writes nothing. A login keeps the id it was exported under where no
/// login on this machine has it, so the projects of that workspace that
/// name it find it; otherwise it is given a fresh one, and the answer maps
/// each exported id to the id it has here.
///
/// The file is held against the logins kept before it, never against its
/// own: two of one name with different passwords are two logins. One the
/// workspace already keeps is not added a second time, so the same file
/// imported twice adds nothing. One that is there under the same name with
/// another secret is left as it is and named in the answer. One the same in
/// everything but kept under another id, its own being free here, is added
/// beside it: a project shared from where the file was made names it by the
/// id in the file, and its document is never changed to suit one computer.
///
/// Open while the app is read-only: it reaches no device.
#[tauri::command(async)]
pub fn import_workspace_vault(
    state: State<'_, AppState>,
    contents: String,
    passphrase: String,
) -> CmdResult<ImportedVault> {
    let passphrase = zeroize::Zeroizing::new(passphrase);
    import_workspace(
        &state,
        crate::commands::open_project(&state),
        &contents,
        &passphrase,
    )
}

/// [`import_workspace_vault`].
fn import_workspace(
    state: &AppState,
    open: Option<String>,
    contents: &str,
    passphrase: &str,
) -> CmdResult<ImportedVault> {
    let project = open.ok_or(NO_PROJECT_OPEN)?;
    let file = workspace_logins_file(contents)?;
    // Opened with no lock held: deriving the key takes a moment.
    let text = vault::open_under_passphrase(passphrase, &file).map_err(|e| match e {
        vault::VaultError::WrongPassphrase => WRONG_EXPORT_PASSPHRASE.to_string(),
        _ => CHANGED_FILE.to_string(),
    })?;
    let carried: CarriedLogins = serde_json::from_str(&text).map_err(|_| CHANGED_FILE)?;
    drop(text);
    for login in &carried.logins {
        crate::applog::remember_secret(&login.secret);
        if let Some(s) = &login.second_secret {
            crate::applog::remember_secret(s);
        }
    }

    // The vault before the database, wherever both are held.
    let guard = state.vault_key.lock().map_err(db_err)?;
    let key = guard
        .as_ref()
        .ok_or_else(|| vault::VaultError::Locked.to_string())?;
    let conn = state.db.lock().map_err(db_err)?;
    let workspace = db::login_workspace(&conn, &project)
        .map_err(db_err)?
        .ok_or(NO_WORKSPACE)?;
    // Those kept before the file, each with its secrets opened: they are
    // compared here and go nowhere.
    let here = db::workspace_credentials(&conn, &workspace)
        .map_err(db_err)?
        .into_iter()
        .filter(|c| {
            carried
                .logins
                .iter()
                .any(|l| l.is_kept_as(c) || l.shows_as(c))
        })
        .map(|c| {
            let own_key = login_key(&conn, key, &c)?;
            let secret = zeroize::Zeroizing::new(open_secret(&own_key, &c.secret)?);
            let second = c
                .extra
                .as_ref()
                .map(|e| open_secret(&own_key, e).map(zeroize::Zeroizing::new))
                .transpose()?;
            Ok((c, secret, second))
        })
        .collect::<CmdResult<Vec<_>>>()?;
    let kept_as = |login: &CarriedLogin| here.iter().find(|(c, ..)| login.is_kept_as(c));
    let same_as = |login: &CarriedLogin| {
        here.iter().find(|(c, secret, second)| {
            login.shows_as(c) && login.has_secrets(secret, second.as_ref().map(|s| s.as_str()))
        })
    };
    // The logins kept that a login of the file already is: another of the
    // same name in the file is then not that one with another password.
    let taken: std::collections::HashSet<&str> = carried
        .logins
        .iter()
        .filter_map(|l| kept_as(l).or_else(|| same_as(l)))
        .map(|(c, ..)| c.id.as_str())
        .collect();
    let owner = db::LoginOwner::Workspace(workspace);
    let mut got = ImportedVault::default();
    let tx = conn.unchecked_transaction().map_err(db_err)?;
    // Under the workspace's own key, made here in this transaction if it
    // has none yet.
    let (seal_key, sealed_by) = sealing_key(&tx, key, &owner)?;
    for login in &carried.logins {
        let id_free = !login.id.trim().is_empty()
            && !db::credential_id_in_use(&tx, &login.id).map_err(db_err)?;
        let same = same_as(login);
        // The login it already is, by its id or, where that id cannot be
        // given to it here, by everything else.
        if let Some((known, secret, second)) = kept_as(login).or(if id_free { None } else { same })
        {
            if login.shows_as(known)
                && login.has_secrets(secret, second.as_ref().map(|s| s.as_str()))
            {
                got.already += 1;
            } else if !got.differ.contains(&known.label) {
                got.differ.push(known.label.clone());
            }
            if !login.id.trim().is_empty() {
                got.ids.insert(login.id.clone(), known.id.clone());
            }
            continue;
        }
        // One of the same name with another secret is left as it is: which of
        // the two is right is not known.
        if same.is_none() {
            let other = here
                .iter()
                .find(|(c, ..)| login.shows_as(c) && !taken.contains(c.id.as_str()));
            if let Some((other, ..)) = other {
                if !got.differ.contains(&other.label) {
                    got.differ.push(other.label.clone());
                }
                continue;
            }
        }
        let sealed = vault::seal(&seal_key, &login.secret).map_err(|e| e.to_string())?;
        let extra = match login.second_secret.as_deref().filter(|s| !s.is_empty()) {
            Some(s) => {
                let e = vault::seal(&seal_key, s).map_err(|e| e.to_string())?;
                Some((e.nonce, e.ciphertext))
            }
            None => None,
        };
        let id = if id_free {
            login.id.clone()
        } else {
            uuid::Uuid::new_v4().to_string()
        };
        let stored = db::StoredCredential {
            id: id.clone(),
            label: login.label.clone(),
            kind: login.kind.clone(),
            username: login.username.clone(),
            secret: (sealed.nonce, sealed.ciphertext),
            extra,
            detail: login.detail.clone(),
            workspace_key: sealed_by.clone(),
        };
        db::save_credential_of(&tx, &owner, &stored, now_ms()).map_err(db_err)?;
        offer_new_only_where_chosen(&tx, &stored).map_err(db_err)?;
        if !login.id.trim().is_empty() {
            got.ids.insert(login.id.clone(), id);
        }
        got.count += 1;
        if same.is_some() {
            got.beside.push(login.label.clone());
        }
    }
    tx.commit().map_err(db_err)?;
    let count = got.count;
    crate::applog::info(
        "vault",
        &format!("imported {count} logins into a workspace from an export"),
    );
    Ok(got)
}

/// Rebuilds SSH credentials from the vault, for use inside this process.
///
/// Deliberately not a command. It returns plaintext, so it is callable from
/// Rust and unreachable from the interface — the whole arrangement rests on
/// that distinction.
pub fn ssh_credentials(state: &AppState, id: &str) -> CmdResult<Credentials> {
    let guard = state.vault_key.lock().map_err(db_err)?;
    let key = guard
        .as_ref()
        .ok_or_else(|| vault::VaultError::Locked.to_string())?;
    let stored = own_login(state, id)?;
    let key = &login_key_of(state, key, &stored)?;

    let password = open_secret(key, &stored.secret)?;
    let enable_password = match &stored.extra {
        None => None,
        Some(e) => Some(Secret::new(open_secret(key, e)?)),
    };
    Ok(Credentials {
        username: stored.username,
        password: Secret::new(password),
        enable_password,
    })
}

/// The kind of a login saved for Windows servers. A kind of its own, so
/// that no discovery, backup or terminal offers a domain account to a
/// network device in turn.
pub(crate) const WINDOWS: &str = "windows";

/// What a device's own Windows login carries beside it: it is that
/// device's, and not offered to another server.
pub(crate) const OF_ONE_DEVICE: &str = "device";

/// A saved login for a Windows server: its id, its name in the vault and
/// its user name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WindowsLogin {
    pub id: String,
    pub label: String,
    pub username: String,
}

/// The logins saved for Windows servers that the project may use, its
/// workspace's among them; not one that is a single device's own.
pub(crate) fn windows_logins(state: &AppState, project: &str) -> CmdResult<Vec<WindowsLogin>> {
    let conn = state.db.lock().map_err(db_err)?;
    Ok(db::list_credentials(&conn, project)
        .map_err(db_err)?
        .into_iter()
        .filter(|(_, _, kind, _, detail, _)| kind == WINDOWS && detail != OF_ONE_DEVICE)
        .map(|(id, label, _, username, ..)| WindowsLogin {
            id,
            label,
            username,
        })
        .collect())
}

/// Whether a user name is written as Windows writes a domain account
/// (`DOMAIN\name`, `name@domain`).
fn is_domain_account(username: &str) -> bool {
    username.contains(['\\', '@'])
}

/// A saved Windows login opened.
pub(crate) struct OpenedLogin {
    pub username: String,
    pub password: zeroize::Zeroizing<String>,
    /// Changes whenever the login is saved again; says nothing of it.
    pub version: Vec<u8>,
}

/// A saved login as Windows takes it: the name and the password. Only one
/// saved for Windows servers: a network device's SSH login is never sent
/// to a server as a Windows login. Not a command, for the same reason as
/// `ssh_credentials`.
pub(crate) fn windows_credentials(state: &AppState, id: &str) -> CmdResult<OpenedLogin> {
    opened_login(state, id, &[WINDOWS])
}

/// A saved login of a name and a password, for a device's own API. Never
/// one saved for Windows servers: that is opened for a Windows server
/// alone.
pub(crate) fn password_login(state: &AppState, id: &str) -> CmdResult<OpenedLogin> {
    opened_login(state, id, &["ssh"])
}

fn opened_login(state: &AppState, id: &str, kinds: &[&str]) -> CmdResult<OpenedLogin> {
    let guard = state.vault_key.lock().map_err(db_err)?;
    let key = guard
        .as_ref()
        .ok_or_else(|| vault::VaultError::Locked.to_string())?;
    let stored = own_login(state, id)?;
    let key = &login_key_of(state, key, &stored)?;
    if !kinds.contains(&stored.kind.as_str()) {
        return Err("That saved credential is not a login with a name and a password.".into());
    }
    let password = zeroize::Zeroizing::new(open_secret(key, &stored.secret)?);
    Ok(OpenedLogin {
        username: stored.username,
        password,
        version: stored.secret.0,
    })
}

/// A saved SFTP login (kind `sftp`): the server a device is told to send
/// its configuration to under a backup over SNMP, and that Corelens then
/// reads the file from. A kind of its own so that it is never offered to a
/// device as an SSH login. Not a command, for the same reason as
/// `ssh_credentials`.
pub fn sftp_credentials(state: &AppState, id: &str) -> CmdResult<(String, Secret)> {
    let guard = state.vault_key.lock().map_err(db_err)?;
    let key = guard
        .as_ref()
        .ok_or_else(|| vault::VaultError::Locked.to_string())?;
    let stored = own_login(state, id)?;
    let key = &login_key_of(state, key, &stored)?;
    if stored.kind != "sftp" {
        return Err("That saved credential is not an SFTP login.".into());
    }
    let password = open_secret(key, &stored.secret)?;
    Ok((stored.username, Secret::new(password)))
}

/// A saved API login, for the API collectors: kind `api`, a FortiGate's,
/// an AOS-CX switch's or an FMC's REST login, or kind `panos_api`, a Palo
/// Alto's API key, which is sent to Palo Altos only. Not a command, for the
/// same reason as `ssh_credentials`.
pub fn api_credentials(state: &AppState, id: &str) -> CmdResult<corelens_collect::api::ApiLogin> {
    let guard = state.vault_key.lock().map_err(db_err)?;
    let key = guard
        .as_ref()
        .ok_or_else(|| vault::VaultError::Locked.to_string())?;
    let stored = own_login(state, id)?;
    let key = &login_key_of(state, key, &stored)?;
    let kind = match stored.kind.as_str() {
        "api" => corelens_collect::api::ApiKind::Rest,
        "panos_api" => corelens_collect::api::ApiKind::PanosKey,
        _ => return Err("That saved credential is not an API login.".into()),
    };
    // An API login's `detail` is its HTTPS port; blank is 443. A key has
    // no username.
    let port = stored.detail.trim().parse::<u16>().ok().filter(|p| *p != 0);
    let username = if kind == corelens_collect::api::ApiKind::PanosKey {
        String::new()
    } else {
        stored.username
    };
    Ok(corelens_collect::api::ApiLogin {
        username,
        secret: open_secret(key, &stored.secret)?,
        port,
        kind,
    })
}

/// What a periodic SNMP check notes its login's use as. Such a check may
/// run every second, so the ledger records it once per hourly roll-up
/// rather than per use.
pub const SNMP_UPTIME_CHECK: &str = "SNMP uptime check";

/// Notes that a saved credential was offered to `target`: in the local
/// log, rolled up by the hour, and in the ledger, a record per use (a
/// periodic check's once per roll-up). Best effort: a log that could not be
/// written never stops the job the credential was opened for.
///
/// `project` is the project the job that sent the login belongs to: a run
/// that goes on while another project is opened notes each use in its own
/// project, a workspace's login included, never in the one open by then.
/// `None` is for a use noted as the command that asked for it starts, and
/// takes the project open now.
///
/// A workspace's login is noted with its workspace too, so the workspace's
/// view of the log lists it; used where no project of that workspace is
/// open, it is noted in the workspace's log alone, and in the
/// application's chain naming that workspace.
pub fn note_use(
    state: &AppState,
    project: Option<&str>,
    credential_id: &str,
    purpose: &str,
    target: &str,
) {
    let noted = state.db.lock().ok().and_then(|conn| {
        let open = match project {
            Some(p) => Some(p.to_string()),
            None => crate::commands::open_project(state),
        };
        // A login no project and no workspace holds has no log to be
        // written to.
        let place = db::credential_use_place(&conn, open.as_deref(), credential_id)
            .ok()
            .flatten()?;
        let opened = db::record_credential_use_at(
            &conn,
            &place,
            credential_id,
            purpose,
            target,
            db::now_ms(),
        )
        .unwrap_or(true);
        let label = db::credential_use_label(&conn, &place, credential_id).unwrap_or_default();
        Some((place, label, opened))
    });
    let Some((place, label, opened)) = noted else {
        return;
    };
    let periodic = purpose == SNMP_UPTIME_CHECK;
    if !periodic || opened {
        if place.project.is_empty() {
            crate::device_ledger::workspace_credential_used(
                state,
                &place.workspace,
                credential_id,
                &label,
                purpose,
                target,
                periodic,
            );
        } else {
            crate::device_ledger::credential_used(
                state,
                Some(&place.project),
                credential_id,
                &label,
                purpose,
                target,
                periodic,
            );
        }
    }
}

/// The open project's workspace, when the log is asked for by workspace:
/// the view never reaches another workspace's, and Unassigned keeps no
/// logins, so it has no workspace log. `Ok(None)` is no such log.
fn use_log_workspace(conn: &rusqlite::Connection, project: &str) -> CmdResult<Option<String>> {
    db::login_workspace(conn, project).map_err(db_err)
}

/// Where saved credentials were used, newest first. Read on this
/// machine and never sent anywhere. With `workspace`, the log of the open
/// project's workspace: every use of its logins, from any of its projects
/// or from none.
#[tauri::command(async)]
pub fn list_credential_use(
    state: State<'_, AppState>,
    credential_id: Option<String>,
    limit: Option<i64>,
    workspace: Option<bool>,
) -> CmdResult<Vec<db::CredentialUseRow>> {
    use_rows(
        &state,
        crate::commands::open_project(&state),
        credential_id,
        limit,
        workspace,
    )
}

/// The log as `list_credential_use` reads it, `open` being the project open.
fn use_rows(
    state: &AppState,
    open: Option<String>,
    credential_id: Option<String>,
    limit: Option<i64>,
    workspace: Option<bool>,
) -> CmdResult<Vec<db::CredentialUseRow>> {
    let Some(project) = open else {
        return Ok(Vec::new());
    };
    let conn = state.db.lock().map_err(db_err)?;
    let limit = limit.unwrap_or(500).clamp(1, 5_000);
    if workspace == Some(true) {
        let Some(w) = use_log_workspace(&conn, &project)? else {
            return Ok(Vec::new());
        };
        return db::list_workspace_credential_use(&conn, &w, credential_id.as_deref(), limit)
            .map_err(db_err);
    }
    db::list_credential_use(&conn, &project, credential_id.as_deref(), limit).map_err(db_err)
}

/// Clears the open project's log, or with `workspace` its workspace's:
/// every line of a use of that workspace's logins.
#[tauri::command(async)]
pub fn clear_credential_use(
    state: State<'_, AppState>,
    workspace: Option<bool>,
) -> CmdResult<usize> {
    let Some(project) = crate::commands::open_project(&state) else {
        return Ok(0);
    };
    let conn = state.db.lock().map_err(db_err)?;
    if workspace == Some(true) {
        let Some(w) = use_log_workspace(&conn, &project)? else {
            return Ok(0);
        };
        return db::clear_workspace_credential_use(&conn, &w).map_err(db_err);
    }
    db::clear_credential_use(&conn, &project).map_err(db_err)
}

/// The columns of the credential use log's CSV, in order.
pub const CREDENTIAL_USE_COLUMNS: [&str; 9] = [
    "credential_id",
    "label",
    "purpose",
    "target",
    "first_time",
    "last_time",
    "first_ms",
    "last_ms",
    "uses",
];

/// One row of the JSON export: the row, and its times as ISO 8601.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct UseLine<'a> {
    first_time: String,
    last_time: String,
    #[serde(flatten)]
    row: &'a db::CredentialUseRow,
}

/// The log, oldest first, as `csv` or `json` (an array). Which login, its
/// label, what it was used for, where, when and how often: the log holds
/// no secret, so none can be written.
fn credential_use_export(rows: &[db::CredentialUseRow], format: &str) -> Result<String, String> {
    match format {
        "csv" => {
            let mut table: Vec<Vec<String>> = vec![CREDENTIAL_USE_COLUMNS
                .iter()
                .map(|c| c.to_string())
                .collect()];
            for r in rows.iter().rev() {
                table.push(vec![
                    r.credential_id.clone(),
                    r.label.clone(),
                    r.purpose.clone(),
                    r.target.clone(),
                    crate::tabular::iso_utc(r.first_ms),
                    crate::tabular::iso_utc(r.last_ms),
                    r.first_ms.to_string(),
                    r.last_ms.to_string(),
                    r.uses.to_string(),
                ]);
            }
            Ok(crate::tabular::to_csv(&table))
        }
        "json" => {
            let lines: Vec<UseLine> = rows
                .iter()
                .rev()
                .map(|r| UseLine {
                    first_time: crate::tabular::iso_utc(r.first_ms),
                    last_time: crate::tabular::iso_utc(r.last_ms),
                    row: r,
                })
                .collect();
            serde_json::to_string_pretty(&lines).map_err(|e| e.to_string())
        }
        other => Err(format!(
            "The use log exports as csv or json, not {other:?}."
        )),
    }
}

/// The open project's credential use log for a program to read, as `csv`
/// or `json`, or with `workspace` its workspace's. Another project's
/// lines, or another workspace's, are never in it.
#[tauri::command(async)]
pub fn export_credential_use(
    state: State<'_, AppState>,
    format: String,
    workspace: Option<bool>,
) -> CmdResult<String> {
    crate::licence::permit(&state, crate::licence::Action::Export)?;
    export_use(
        &state,
        crate::commands::open_project(&state),
        &format,
        workspace,
    )
}

/// The export as `export_credential_use` makes it, `open` being the project open.
fn export_use(
    state: &AppState,
    open: Option<String>,
    format: &str,
    workspace: Option<bool>,
) -> CmdResult<String> {
    let project = open.ok_or("Open the project whose log you want first.")?;
    let conn = state.db.lock().map_err(db_err)?;
    let rows = if workspace == Some(true) {
        let w = use_log_workspace(&conn, &project)?.ok_or(
            "This project is in no customer's workspace, so there is no workspace log to export.",
        )?;
        // Every line the workspace keeps: each of its projects keeps its
        // own most recent lines, and so does the workspace for uses in none.
        db::list_workspace_credential_use(&conn, &w, None, i64::MAX).map_err(db_err)?
    } else {
        db::list_credential_use(&conn, &project, None, db::CREDENTIAL_USE_KEPT).map_err(db_err)?
    };
    credential_use_export(&rows, format)
}

/// Every SSH login the open project has, in the order a run tries them after its first login:
/// the ids the page sent, in their order (the project's default and its
/// other logins), then every other one the project keeps, by label.
/// The login the run starts with is never repeated, and with no project open
/// nothing is added.
///
/// A login kept to the devices it is chosen for is not among them.
pub fn project_login_order(state: &AppState, sent: &[String], first: Option<&str>) -> Vec<String> {
    login_order_for_run(state, sent, first, false)
}

/// [`project_login_order`], with `every` the logins kept to chosen devices
/// too: for a session a person opens on one device with no login of its own.
fn login_order_for_run(
    state: &AppState,
    sent: &[String],
    first: Option<&str>,
    every: bool,
) -> Vec<String> {
    // Unreadable, no login is offered in turn: one of them may be marked.
    let Some(chosen_only) = state
        .db
        .lock()
        .ok()
        .and_then(|conn| only_where_chosen(&conn).ok())
    else {
        return Vec::new();
    };
    let kept: Vec<String> = match crate::commands::open_project(state) {
        Some(p) => match state.db.lock() {
            Ok(conn) => db::list_credentials(&conn, &p)
                .map(|rows| {
                    rows.into_iter()
                        // Never a domain account in turn: each network
                        // device it is offered to is a failed login on it.
                        .filter(|(_, _, kind, username, ..)| {
                            kind == "ssh" && !is_domain_account(username)
                        })
                        .map(|(id, ..)| id)
                        .collect()
                })
                .unwrap_or_default(),
            Err(_) => Vec::new(),
        },
        None => Vec::new(),
    };
    let mut order = login_order(sent, &kept, first);
    order.retain(|id| every || !chosen_only.contains(id));
    order
}

/// Whether the login may go to a device nobody chose it for.
pub fn tried_in_turn(state: &AppState, id: &str) -> bool {
    state
        .db
        .lock()
        .ok()
        .and_then(|conn| only_where_chosen(&conn).ok())
        .is_some_and(|chosen| !chosen.contains(id))
}

/// The SSH logins a project keeps, opened for a run to try after its first,
/// or how many were left out.
pub struct KeptLogins {
    /// Each with its id, in the order they are tried.
    pub logins: Vec<(String, Credentials)>,
    /// The run starts with a login that was typed and the vault is locked:
    /// how many of the logins the project keeps, those of its saved-login
    /// rules among them, are left out of it. `None` for any other run.
    pub left_out: Option<usize>,
}

/// The logins a discovery tries after its first, by either engine. A typed
/// login is enough to start with: while the vault is locked the kept ones
/// are left out rather than the run refused. A run that starts with a saved
/// login needs the vault, and is refused as before. `sent` are the ones the
/// page names first, `rules` those of the saved-login rules, and `but` is
/// one never offered to a device in turn, a jump server's own.
pub fn kept_logins_for_run(
    state: &AppState,
    chosen: Option<&str>,
    sent: &[String],
    rules: &[&str],
    but: Option<&str>,
) -> CmdResult<KeptLogins> {
    let chosen = chosen.map(str::trim).filter(|id| !id.is_empty());
    let kept: Vec<String> = project_login_order(state, sent, chosen)
        .into_iter()
        .filter(|id| but.map(str::trim) != Some(id.as_str()) && credential_exists(state, id))
        .collect();
    let locked = state.vault_key.lock().map_err(db_err)?.is_none();
    if chosen.is_none() && locked {
        let ruled = rules
            .iter()
            .map(|id| id.to_string())
            .filter(|id| credential_exists(state, id));
        let all: std::collections::BTreeSet<String> = kept.into_iter().chain(ruled).collect();
        return Ok(KeptLogins {
            logins: Vec::new(),
            left_out: Some(all.len()),
        });
    }
    Ok(KeptLogins {
        logins: kept
            .into_iter()
            .map(|id| ssh_credentials(state, &id).map(|login| (id, login)))
            .collect::<CmdResult<_>>()?,
        left_out: None,
    })
}

/// The login a device job starts with, then every other SSH login the open
/// project keeps, each opened and paired with its id so the one a device
/// accepts can be recorded. A kept login that has gone, or will not open, is
/// one fewer to try; the chosen one must open.
pub fn ssh_login_chain(state: &AppState, first: &str) -> CmdResult<Vec<(String, Credentials)>> {
    login_chain(state, first, false)
}

/// [`ssh_login_chain`], with `every` the logins kept to chosen devices too.
fn login_chain(
    state: &AppState,
    first: &str,
    every: bool,
) -> CmdResult<Vec<(String, Credentials)>> {
    let mut chain = vec![(first.to_string(), ssh_credentials(state, first)?)];
    for id in login_order_for_run(state, &[], Some(first), every) {
        if !credential_exists(state, &id) {
            continue;
        }
        if let Ok(c) = ssh_credentials(state, &id) {
            chain.push((id, c));
        }
    }
    Ok(chain)
}

/// The logins one host is about to be offered, in order, each with its
/// id, and where what comes of the offer is noted.
pub struct LoginChain {
    pub logins: Vec<(String, Credentials)>,
    /// Where in `logins` the login this host accepted last time is, when
    /// it is one of them.
    pub remembered_at: Option<usize>,
    memory: AcceptedLogins,
    host: String,
    port: u16,
}

impl LoginChain {
    /// The logins alone, in the order they are offered.
    pub fn credentials(&self) -> Vec<Credentials> {
        self.logins.iter().map(|(_, c)| c.clone()).collect()
    }

    /// Notes that the host, calling itself `name`, accepted the login at
    /// `taken`, for the next job to offer it first.
    pub fn accepted(&self, state: &AppState, taken: usize, name: Option<&str>) {
        if let Some((id, _)) = self.logins.get(taken) {
            self.memory
                .note(state, &self.host, &[self.port], self.port, name, Some(id));
        }
    }

    /// Notes that the host refused every login offered: where the one it
    /// accepted last time was among them, that no longer holds.
    pub fn refused_all(&self, state: &AppState) {
        if self.remembered_at.is_some() {
            self.memory
                .note(state, &self.host, &[self.port], self.port, None, None);
        }
    }
}

/// The login the device at `host` and `port` accepted last time, where the
/// project still has it. A device that took a login once is one it was for,
/// so this holds for a login offered only where it is chosen too.
pub fn login_accepted_at(
    state: &AppState,
    project: &str,
    (host, port): (&str, u16),
) -> Option<String> {
    let id = AcceptedLogins::load(state, project).of(host, &[port], None)?;
    let conn = state.db.lock().ok()?;
    let kept = db::list_credentials(&conn, project).ok()?;
    kept.iter()
        .any(|(k, _, kind, ..)| *k == id && kind == "ssh")
        .then_some(id)
}

/// `ssh_login_chain` for the device at `host` and `port`, with the login it accepted
/// last time, in any job, ahead of the project's others. `picked`: `first`
/// is the device's own login or one a person chose for this job, and stays
/// first; otherwise it only happens to lead the project's list, and the
/// remembered login goes ahead of it. Nothing is added: a login the
/// project no longer keeps is not offered for having been accepted once.
/// `project`: the one the logins are noted against; the open one when none
/// is named.
pub fn ssh_login_chain_for(
    state: &AppState,
    project: Option<&str>,
    first: &str,
    picked: bool,
    at: (&str, u16),
) -> CmdResult<LoginChain> {
    chain_at(
        state,
        project,
        ssh_login_chain(state, first)?,
        usize::from(picked),
        at,
    )
}

/// The SSH logins the project keeps, for one device a person opens a
/// session on that has no login of its own: the one it accepted last time,
/// then `first` (the project's default, where there is one), then the rest.
/// Those kept to chosen devices are among them only with `marked_too`, the
/// person having said yes to them for this device. `None` where no login is
/// left to offer.
pub fn ssh_login_chain_any(
    state: &AppState,
    project: Option<&str>,
    first: Option<&str>,
    marked_too: bool,
    at: (&str, u16),
) -> CmdResult<Option<LoginChain>> {
    let first = match first {
        Some(id) => Some(id.to_string()),
        None => login_order_for_run(state, &[], None, marked_too)
            .into_iter()
            .next()
            .or_else(|| {
                let open = crate::commands::open_project(state);
                login_accepted_at(state, project.or(open.as_deref())?, at)
            }),
    };
    let Some(first) = first else {
        return Ok(None);
    };
    chain_at(
        state,
        project,
        login_chain(state, &first, marked_too)?,
        0,
        at,
    )
    .map(Some)
}

/// The names of the SSH logins kept to chosen devices that `offered` leaves
/// out, for the person to be asked about.
pub fn marked_left_out(state: &AppState, offered: &[(String, Credentials)]) -> Vec<String> {
    let marked: Vec<String> = login_order_for_run(state, &[], None, true)
        .into_iter()
        .filter(|id| !tried_in_turn(state, id) && !offered.iter().any(|(o, _)| o == id))
        .collect();
    let (Some(project), Ok(conn)) = (crate::commands::open_project(state), state.db.lock()) else {
        return Vec::new();
    };
    db::list_credentials(&conn, &project)
        .unwrap_or_default()
        .into_iter()
        .filter(|(id, ..)| marked.contains(id))
        .map(|(_, label, ..)| label.chars().filter(|c| !c.is_control()).collect())
        .collect()
}

/// `logins` as the host at `at` is offered them: the one it accepted last
/// time goes ahead of all but the first `kept`.
fn chain_at(
    state: &AppState,
    project: Option<&str>,
    mut logins: Vec<(String, Credentials)>,
    kept: usize,
    (host, port): (&str, u16),
) -> CmdResult<LoginChain> {
    let project = project
        .map(str::to_string)
        .or_else(|| crate::commands::open_project(state))
        .unwrap_or_default();
    if let Some(id) = login_accepted_at(state, &project, (host, port)) {
        if !logins.iter().any(|(l, _)| *l == id) {
            if let Ok(c) = ssh_credentials(state, &id) {
                logins.push((id, c));
            }
        }
    }
    let memory = AcceptedLogins::load(state, &project);
    let remembered_at = memory.of(host, &[port], None).and_then(|last| {
        corelens_discover::ssh::remembered_login_first(&mut logins, kept, |(id, _)| *id == last)
            .then(|| logins.iter().position(|(id, _)| *id == last))
            .flatten()
    });
    Ok(LoginChain {
        logins,
        remembered_at,
        memory,
        host: host.to_string(),
        port,
    })
}

/// Which saved login each host of one project accepted last time: what a
/// job reads before it offers a host its logins, and where it notes the one
/// the host accepts. One memory for every job that logs in to devices, so a
/// login one of them found is the first the others offer.
///
/// A reference only: the saved login's id by the host's address and port,
/// two boxes behind one address being two hosts, and by the name the
/// device gave itself. A login typed for one run has no id and is
/// never remembered.
pub struct AcceptedLogins {
    project: String,
    by_host: std::sync::Mutex<std::collections::HashMap<String, String>>,
    /// The hosts noted, beside their login, as agreeing on none of the
    /// newer SSH algorithms.
    older_ssh: Vec<String>,
}

impl AcceptedLogins {
    /// What `project` has noted so far. Nothing when it cannot be read: the
    /// memory only reorders, and a job goes on in its usual order without it.
    pub fn load(state: &AppState, project: &str) -> AcceptedLogins {
        let (by_host, older_ssh) = match state.db.lock() {
            Ok(conn) => (
                db::accepted_logins(&conn, project).unwrap_or_default(),
                db::hosts_needing_older_ssh(&conn, project).unwrap_or_default(),
            ),
            Err(_) => Default::default(),
        };
        AcceptedLogins {
            project: project.to_string(),
            by_host: std::sync::Mutex::new(by_host),
            older_ssh,
        }
    }

    /// The hosts an earlier job found to agree on none of the newer SSH
    /// algorithms, as they were noted when this was loaded: a job offers
    /// each the older ones on its first connection.
    pub fn older_ssh_hosts(&self) -> Vec<String> {
        self.older_ssh.clone()
    }

    /// Notes, beside the login the device at `address` and `port` accepted, whether
    /// it needed the older SSH algorithms. Nothing is kept for a device
    /// with no login noted. Best effort, as `note` is.
    pub fn note_older_ssh(&self, state: &AppState, address: &str, port: u16, needed: bool) {
        let host = corelens_discover::ssh::login_memory_place(address, port);
        let Ok(conn) = state.db.lock() else { return };
        let _ = db::note_older_ssh(&conn, &self.project, &host, needed);
    }

    /// The id of the saved login the device at `address` accepted last time
    /// on one of `ports`, those the job tries in their order; failing that,
    /// the one the device called `name` accepted, which is the same device
    /// reached on another of its addresses.
    pub fn of(&self, address: &str, ports: &[u16], name: Option<&str>) -> Option<String> {
        let known = self.by_host.lock().ok()?;
        corelens_discover::ssh::login_memory_places(address, ports, name)
            .iter()
            .find_map(|place| known.get(place).cloned())
    }

    /// Every host with a login noted, and the login's id.
    pub fn all(&self) -> Vec<(String, String)> {
        self.by_host
            .lock()
            .map(|known| {
                known
                    .iter()
                    .map(|(h, id)| (h.clone(), id.clone()))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Notes what the device at `address` and `port`, calling itself `name`, accepted:
    /// the saved login `credential_id`, in place of what was noted before;
    /// or, with none, that what was noted no longer holds (it refused every
    /// login, or took one that is not a saved login). `ports`: those the
    /// job looked under ([`AcceptedLogins::of`]). A login kept under one of
    /// them that is looked at before `port`, and is not the one accepted, is
    /// dropped: a device that answers telnet alone was found under SSH's
    /// port every time and offered the login it refuses. So is the login
    /// that was found, where the device refused them all. Best effort, as
    /// the use log is: a note that could not be written never stops the job.
    pub fn note(
        &self,
        state: &AppState,
        address: &str,
        ports: &[u16],
        port: u16,
        name: Option<&str>,
        credential_id: Option<&str>,
    ) {
        use corelens_discover::ssh::{login_memory_key, login_memory_place, login_memory_places};
        let here = login_memory_place(address, port);
        let looked = login_memory_places(address, ports, None);
        let hosts: Vec<String> = std::iter::once(here.clone())
            .chain(name.map(login_memory_key))
            .filter(|h| !h.is_empty())
            .collect();
        let mut gone: Vec<String> = Vec::new();
        if let Ok(mut known) = self.by_host.lock() {
            match credential_id {
                Some(id) => gone.extend(
                    looked
                        .into_iter()
                        .take_while(|p| *p != here)
                        .filter(|p| known.get(p).is_some_and(|kept| kept != id)),
                ),
                None => gone.extend(looked.into_iter().find(|p| known.contains_key(p))),
            }
            for place in &gone {
                known.remove(place);
            }
            for host in &hosts {
                match credential_id {
                    Some(id) => known.insert(host.clone(), id.to_string()),
                    None => known.remove(host),
                };
            }
        }
        let Ok(conn) = state.db.lock() else { return };
        // A project deleted while its job ran keeps nothing.
        if !db::project_exists(&conn, &self.project).unwrap_or(false) {
            return;
        }
        for place in &gone {
            let _ = db::forget_accepted_login(&conn, &self.project, place);
        }
        for host in &hosts {
            let _ = match credential_id {
                Some(id) => {
                    db::remember_accepted_login(&conn, &self.project, host, id, db::now_ms())
                }
                None => db::forget_accepted_login(&conn, &self.project, host).map(|_| ()),
            };
        }
    }
}

/// Deletes the login `id` as the command does with `project` open.
#[cfg(test)]
pub(crate) fn delete_for_tests(state: &AppState, project: &str, id: &str) {
    delete(state, Some(project.to_string()), id).unwrap();
}

/// Saves an SSH login of `project` under `id`, sealed with the vault's key,
/// for a test that needs more than one.
#[cfg(test)]
pub(crate) fn save_login_for_tests(
    state: &AppState,
    project: &str,
    id: &str,
    username: &str,
    password: &str,
) {
    let sealed = {
        let key = state.vault_key.lock().unwrap();
        vault::seal(key.as_ref().expect("the vault is unlocked"), password).unwrap()
    };
    let login = db::StoredCredential {
        id: id.into(),
        label: username.into(),
        kind: "ssh".into(),
        username: username.into(),
        secret: (sealed.nonce, sealed.ciphertext),
        extra: None,
        detail: String::new(),
        workspace_key: None,
    };
    db::save_credential(&state.db.lock().unwrap(), project, &login, 1).unwrap();
}

/// The pure half of `project_login_order`.
pub fn login_order(sent: &[String], kept: &[String], first: Option<&str>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for id in sent.iter().chain(kept.iter()) {
        let id = id.trim();
        if id.is_empty() || Some(id) == first.map(str::trim) || out.iter().any(|o| o == id) {
            continue;
        }
        out.push(id.to_string());
    }
    out
}

/// Whether the open project still has this login.
///
/// A project's document stores login *ids*. An id can go stale — the login
/// was deleted, the project is a copy of another (a copy gets no logins), or
/// it was opened on a machine that never had it — and a stale id must never
/// be fatal to anything.
pub fn credential_exists(state: &AppState, id: &str) -> bool {
    own_login(state, id).is_ok()
}

/// What kind a saved credential is — `ssh` or `snmp` — without opening it.
pub fn credential_kind(state: &AppState, id: &str) -> CmdResult<String> {
    Ok(own_login(state, id)?.kind)
}

/// Rebuilds SNMP credentials from the vault. Also not a command, for the same
/// reason.
pub fn snmp_credentials(state: &AppState, id: &str) -> CmdResult<SnmpAuth> {
    let guard = state.vault_key.lock().map_err(db_err)?;
    let key = guard
        .as_ref()
        .ok_or_else(|| vault::VaultError::Locked.to_string())?;
    let stored = own_login(state, id)?;
    let key = &login_key_of(state, key, &stored)?;

    let secret = open_secret(key, &stored.secret)?;
    // "sha|aes 256" — algorithm words, which are not secret and so are stored
    // in clear beside the ciphertext.
    let (auth_word, priv_word) = stored.detail.split_once('|').unwrap_or(("sha", ""));

    if stored.username.is_empty() {
        return Ok(SnmpAuth::V2c { community: secret });
    }
    Ok(SnmpAuth::V3 {
        username: stored.username,
        auth_protocol: AuthKind::parse(auth_word).unwrap_or(AuthKind::Sha1),
        auth_password: secret,
        privacy: PrivKind::parse(priv_word),
        privacy_password: match &stored.extra {
            None => String::new(),
            Some(e) => open_secret(key, e)?,
        },
    })
}

pub fn open_secret(key: &VaultKey, parts: &(Vec<u8>, Vec<u8>)) -> CmdResult<String> {
    let secret = vault::open(
        key,
        &SealedSecret {
            nonce: parts.0.clone(),
            ciphertext: parts.1.clone(),
        },
    )
    .map_err(|e| e.to_string())?;
    // Every secret this process opens, the log is told about, so that no
    // line of it can carry one whatever a call site passes.
    crate::applog::remember_secret(&secret);
    Ok(secret)
}

// ------------------------------------------------- a key per workspace

/// A workspace's key, unwrapped with the vault's; `None` where it has none
/// yet. Zeroed when dropped.
fn workspace_key(
    conn: &rusqlite::Connection,
    vault_key: &VaultKey,
    workspace: &str,
) -> CmdResult<Option<VaultKey>> {
    match db::workspace_key_row(conn, workspace).map_err(db_err)? {
        None => Ok(None),
        Some((nonce, ciphertext)) => {
            vault::unwrap_key(vault_key, &SealedSecret { nonce, ciphertext }, workspace)
                .map(Some)
                .map_err(|e| e.to_string())
        }
    }
}

/// A workspace's key, made and stored wrapped the first time it is needed.
/// Called inside the transaction that seals with it, so a key that is made
/// and a login sealed under it are written together or not at all.
fn workspace_key_or_new(
    conn: &rusqlite::Connection,
    vault_key: &VaultKey,
    workspace: &str,
) -> CmdResult<VaultKey> {
    if let Some(key) = workspace_key(conn, vault_key, workspace)? {
        return Ok(key);
    }
    let key = vault::new_data_key().map_err(|e| e.to_string())?;
    let wrapped = vault::wrap_key(vault_key, &key, workspace).map_err(|e| e.to_string())?;
    db::store_workspace_key(
        conn,
        workspace,
        &wrapped.nonce,
        &wrapped.ciphertext,
        now_ms(),
    )
    .map_err(db_err)?;
    Ok(key)
}

/// The key a login of `owner` is sealed with from now on, and the
/// workspace to record as having sealed it: a workspace's own key, made on
/// first need; for a project, the vault's.
fn sealing_key(
    conn: &rusqlite::Connection,
    vault_key: &VaultKey,
    owner: &db::LoginOwner,
) -> CmdResult<(VaultKey, Option<String>)> {
    match owner {
        db::LoginOwner::Workspace(w) => {
            Ok((workspace_key_or_new(conn, vault_key, w)?, Some(w.clone())))
        }
        db::LoginOwner::Project(_) => Ok((vault_key.clone(), None)),
    }
}

/// The key a stored login's secrets are sealed with: the vault's, or its
/// workspace's, unwrapped with the vault's. A login said to be sealed by a
/// workspace that has no key is damaged: nothing can open it. Zeroed when
/// dropped.
pub(crate) fn login_key(
    conn: &rusqlite::Connection,
    vault_key: &VaultKey,
    stored: &db::StoredCredential,
) -> CmdResult<VaultKey> {
    match stored.workspace_key.as_deref() {
        None => Ok(vault_key.clone()),
        Some(w) => {
            workspace_key(conn, vault_key, w)?.ok_or_else(|| vault::VaultError::Corrupt.to_string())
        }
    }
}

/// [`login_key`], for a caller holding the vault and not the database,
/// which it takes after the vault as everywhere else.
pub(crate) fn login_key_of(
    state: &AppState,
    vault_key: &VaultKey,
    stored: &db::StoredCredential,
) -> CmdResult<VaultKey> {
    let conn = state.db.lock().map_err(db_err)?;
    login_key(&conn, vault_key, stored)
}

/// A login sealed under its workspace's key, sealed again under the
/// vault's, for a package that opens with the vault's passphrase. One
/// already under the vault's key is returned as it is.
fn under_the_vault_key(
    conn: &rusqlite::Connection,
    vault_key: &VaultKey,
    mut c: db::StoredCredential,
) -> CmdResult<db::StoredCredential> {
    if c.workspace_key.is_none() {
        return Ok(c);
    }
    let from = login_key(conn, vault_key, &c)?;
    let move_over = |parts: &(Vec<u8>, Vec<u8>)| -> CmdResult<(Vec<u8>, Vec<u8>)> {
        let plain = zeroize::Zeroizing::new(open_secret(&from, parts)?);
        let sealed = vault::seal(vault_key, &plain).map_err(|e| e.to_string())?;
        Ok((sealed.nonce, sealed.ciphertext))
    };
    c.secret = move_over(&c.secret)?;
    c.extra = c.extra.as_ref().map(move_over).transpose()?;
    c.workspace_key = None;
    Ok(c)
}

/// How far sealing the workspaces' logins again went.
#[derive(Debug, Default, PartialEq, Eq)]
struct Resealed {
    /// Logins now under their workspace's key.
    logins: usize,
    /// Workspaces whose logins all moved.
    workspaces: usize,
    /// Logins that did not open under the vault's key, left as they were.
    left: usize,
}

/// Seals every workspace's login still under the vault's key again under
/// its workspace's key: what a vault from before keys per workspace needs,
/// done at the first unlock after the upgrade, the first moment the key to
/// open them is in hand, and at every unlock after while one is left.
///
/// Nothing is lost to a crash part-way: each workspace's logins, and the
/// key made for them, are written in one transaction, so the workspace is
/// either wholly under its key or wholly as it was, and is tried again at
/// the next unlock. Each login is sealed, opened again and compared before
/// it replaces anything. The log says how many logins and workspaces moved,
/// and never which or what.
pub(crate) fn reseal_workspace_logins(state: &AppState) {
    // The vault before the database, wherever both are held.
    let Ok(guard) = state.vault_key.lock() else {
        return;
    };
    let Some(key) = guard.as_ref() else { return };
    let Ok(conn) = state.db.lock() else { return };
    match reseal_with(&conn, key, &mut |_| Ok(())) {
        Ok(done) => {
            if done.logins > 0 {
                crate::applog::info("vault", &format!("logins sealed again under their workspace's own key: {} in {} workspaces", done.logins, done.workspaces));
            }
            if done.left > 0 {
                crate::applog::warn("vault", &format!("logins of a workspace that did not open under the vault's key, left as they were: {}", done.left));
            }
        }
        Err(_) => crate::applog::warn("vault", "the workspaces' logins could not all be sealed again under their own keys; those left stay under the vault's key and are tried again at the next unlock"),
    }
}

/// [`reseal_workspace_logins`], with `after_each` called after each login
/// is written and before its workspace's transaction commits: where a test
/// stops it part-way, as a crash would.
fn reseal_with(
    conn: &rusqlite::Connection,
    vault_key: &VaultKey,
    after_each: &mut dyn FnMut(usize) -> CmdResult<()>,
) -> CmdResult<Resealed> {
    let mut by_workspace: std::collections::BTreeMap<String, Vec<db::StoredCredential>> =
        Default::default();
    for (workspace, stored) in db::workspace_logins_under_the_vault_key(conn).map_err(db_err)? {
        by_workspace.entry(workspace).or_default().push(stored);
    }
    let mut done = Resealed::default();
    for (workspace, logins) in by_workspace {
        let tx = conn.unchecked_transaction().map_err(db_err)?;
        let ws_key = workspace_key_or_new(&tx, vault_key, &workspace)?;
        let reseal = |parts: &(Vec<u8>, Vec<u8>)| -> CmdResult<(Vec<u8>, Vec<u8>)> {
            let plain = zeroize::Zeroizing::new(open_secret(vault_key, parts)?);
            let sealed = vault::seal(&ws_key, &plain).map_err(|e| e.to_string())?;
            let back =
                zeroize::Zeroizing::new(vault::open(&ws_key, &sealed).map_err(|e| e.to_string())?);
            if *back != *plain {
                return Err(vault::VaultError::Corrupt.to_string());
            }
            Ok((sealed.nonce, sealed.ciphertext))
        };
        let mut moved = 0;
        let mut left = 0;
        for stored in &logins {
            // A login the vault's key does not open was never readable;
            // it is left as it is rather than stopping the others.
            let (secret, extra) = match (
                reseal(&stored.secret),
                stored.extra.as_ref().map(reseal).transpose(),
            ) {
                (Ok(secret), Ok(extra)) => (secret, extra),
                _ => {
                    left += 1;
                    continue;
                }
            };
            if db::reseal_under_workspace_key(&tx, &workspace, &stored.id, &secret, extra.as_ref())
                .map_err(db_err)?
            {
                moved += 1;
                after_each(done.logins + moved)?;
            }
        }
        tx.commit().map_err(db_err)?;
        done.logins += moved;
        done.left += left;
        if left == 0 {
            done.workspaces += 1;
        }
    }
    Ok(done)
}

/// The credentials a package carries: those of `wanted` that exist, in the
/// vault's order. `None` means every one, which only a caller that said so
/// gets; an empty list is an empty list.
pub fn chosen(all: &[String], wanted: Option<&[String]>) -> Vec<String> {
    match wanted {
        None => all.to_vec(),
        Some(ids) => all
            .iter()
            .filter(|id| ids.iter().any(|w| w == *id))
            .cloned()
            .collect(),
    }
}

#[cfg(test)]
mod kept_login_tests {
    use super::kept_logins_for_run;

    /// Two SSH logins of the open project and one a saved-login rule names,
    /// for a run told of one of them twice.
    fn offered(chosen: Option<&str>, locked: bool) -> Result<(Vec<String>, Option<usize>), String> {
        let state = crate::mcp::roundtrip::app_state_as("unused", true);
        *state.open_project.lock().unwrap() = Some("p1".into());
        {
            let conn = state.db.lock().unwrap();
            for (id, kind) in [("cred-2", "ssh"), ("cred-snmp", "snmp")] {
                let mut login = crate::db::credential(&conn, "p1", "cred-1")
                    .unwrap()
                    .unwrap();
                login.id = id.into();
                login.kind = kind.into();
                crate::db::save_credential(&conn, "p1", &login, 1).unwrap();
            }
        }
        if locked {
            *state.vault_key.lock().unwrap() = None;
        }
        let sent = ["cred-2".to_string(), "gone".to_string()];
        kept_logins_for_run(
            &state,
            chosen,
            &sent,
            &["cred-2", "cred-snmp", "gone"],
            None,
        )
        .map(|k| (k.logins.into_iter().map(|(id, _)| id).collect(), k.left_out))
    }

    /// A typed login is enough to start a discovery with, by either engine:
    /// locked, the vault's logins are left out and counted. A saved login
    /// chosen for the run still needs the vault open.
    #[test]
    fn a_typed_login_starts_a_run_with_the_vault_locked_and_the_kept_ones_left_out() {
        assert_eq!(offered(None, true).unwrap(), (vec![], Some(3)));
        assert_eq!(offered(Some("  "), true).unwrap(), (vec![], Some(3)));
        let why = offered(Some("cred-1"), true).unwrap_err();
        assert!(why.contains("locked"), "{why}");
        assert_eq!(
            offered(None, false).unwrap(),
            (vec!["cred-2".to_string(), "cred-1".to_string()], None)
        );
        assert_eq!(
            offered(Some("cred-1"), false).unwrap(),
            (vec!["cred-2".to_string()], None)
        );
    }

    /// A login marked as only for where it is chosen is not offered in turn,
    /// by a discovery or any other job, even where the page names it; chosen
    /// for the run it still leads it, and unmarked it is as before.
    #[test]
    fn a_login_for_chosen_devices_only_is_never_tried_in_turn() {
        let state = crate::mcp::roundtrip::app_state_as("unused", true);
        let open = Some("p1".to_string());
        *state.open_project.lock().unwrap() = open.clone();
        {
            let conn = state.db.lock().unwrap();
            let mut login = crate::db::credential(&conn, "p1", "cred-1")
                .unwrap()
                .unwrap();
            login.id = "cred-2".into();
            crate::db::save_credential(&conn, "p1", &login, 1).unwrap();
        }
        let sent = ["cred-2".to_string()];
        let order = || super::project_login_order(&state, &sent, None);
        let mark = |id: &str, only| super::mark_only_where_chosen(&state, open.clone(), id, only);
        assert_eq!(order(), ["cred-2", "cred-1"]);

        mark("cred-2", true).unwrap();
        assert_eq!(order(), ["cred-1"]);
        let chain = |first| {
            super::ssh_login_chain(&state, first)
                .unwrap()
                .into_iter()
                .map(|(id, _)| id)
                .collect::<Vec<_>>()
        };
        assert_eq!(chain("cred-1"), ["cred-1"]);
        assert_eq!(chain("cred-2"), ["cred-2", "cred-1"]);
        assert!(super::list(&state, open.clone())
            .unwrap()
            .iter()
            .all(|l| l.only_where_chosen == (l.id == "cred-2")));

        // A device that accepted it is one it is for.
        let at = |port| {
            super::ssh_login_chain_for(&state, None, "cred-1", false, ("192.0.2.1", port))
                .unwrap()
                .logins
                .into_iter()
                .map(|(id, _)| id)
                .collect::<Vec<_>>()
        };
        assert_eq!(at(22), ["cred-1"]);
        // Opened on a device with no login of its own, the marked one goes
        // only as the project's default or once the person said yes to it.
        let any = |first, marked_too| {
            super::ssh_login_chain_any(&state, None, first, marked_too, ("192.0.2.1", 22))
                .unwrap()
                .unwrap()
                .logins
        };
        let ids = |first, marked_too| {
            let logins = any(first, marked_too).into_iter();
            logins.map(|(id, _)| id).collect::<Vec<_>>()
        };
        assert_eq!(ids(Some("cred-1"), false), ["cred-1"]);
        assert_eq!(ids(Some("cred-2"), false), ["cred-2", "cred-1"]);
        assert_eq!(ids(None, false), ["cred-1"]);
        assert_eq!(ids(Some("cred-1"), true), ["cred-1", "cred-2"]);
        assert_eq!(ids(None, true).len(), 2);
        assert_eq!(super::marked_left_out(&state, &any(None, false)).len(), 1);
        assert!(super::marked_left_out(&state, &any(None, true)).is_empty());
        // With nothing else to offer, nothing is offered: it is asked about.
        mark("cred-1", true).unwrap();
        let none = super::ssh_login_chain_any(&state, None, None, false, ("192.0.2.1", 22));
        assert!(none.unwrap().is_none());
        assert_eq!(super::marked_left_out(&state, &[]).len(), 2);
        mark("cred-1", false).unwrap();
        crate::db::remember_accepted_login(
            &state.db.lock().unwrap(),
            "p1",
            "192.0.2.1",
            "cred-2",
            1,
        )
        .unwrap();
        assert_eq!(at(22), ["cred-2", "cred-1"]);
        assert_eq!(ids(None, false), ["cred-2", "cred-1"], "it took it before");
        assert_eq!(at(2222), ["cred-1"], "another device of that address");

        mark("cred-2", false).unwrap();
        assert_eq!(order(), ["cred-2", "cred-1"]);
        assert!(mark("gone", true).is_err(), "another's, or none");
    }

    /// A login saved from now on goes only where it is chosen; those saved
    /// before stay as they were and are told of once, with the choice to
    /// change them all.
    #[test]
    fn a_new_login_goes_only_where_chosen_and_the_earlier_ones_are_asked_about_once() {
        let state = crate::mcp::roundtrip::app_state_as("unused", true);
        let open = Some("p1".to_string());
        *state.open_project.lock().unwrap() = open.clone();
        let order = || super::project_login_order(&state, &[], None);
        assert_eq!(super::earlier_logins(&state), Ok(1));
        let save = |kind: &str| {
            let login = serde_json::json!({ "label": "New", "kind": kind, "username": "u", "secret": "not-a-real-one" });
            super::save(&state, open.clone(), serde_json::from_value(login).unwrap()).unwrap()
        };
        let new = save("ssh");
        save("snmpv2c");
        let ticked = || {
            let all = super::list(&state, open.clone()).unwrap();
            let on = all.into_iter().filter(|l| l.only_where_chosen);
            on.map(|l| l.id).collect::<Vec<_>>()
        };
        assert_eq!(ticked(), std::slice::from_ref(&new));
        assert_eq!(order(), ["cred-1"]);
        assert_eq!(super::earlier_logins(&state), Ok(1), "the new one is none");

        // Unticked by the person and saved again, it stays unticked.
        super::mark_only_where_chosen(&state, open.clone(), &new, false).unwrap();
        let again = serde_json::json!({ "id": new, "label": "New", "kind": "ssh", "username": "v", "secret": "not-a-real-one" });
        super::save(&state, open.clone(), serde_json::from_value(again).unwrap()).unwrap();
        assert!(ticked().is_empty());

        super::settle_earlier_logins(&state, true).unwrap();
        assert!(order().is_empty());
        assert_eq!(super::earlier_logins(&state), Ok(0));
        super::mark_only_where_chosen(&state, open.clone(), "cred-1", false).unwrap();
        assert_eq!(super::earlier_logins(&state), Ok(0), "asked once");
    }

    /// Both engines take the kept logins from here, and open those of the
    /// saved-login rules only where none was left out.
    #[test]
    fn both_engines_start_by_the_one_rule() {
        for (file, head, rules) in [
            (
                include_str!("collection.rs"),
                "fn begin_collection(",
                "None => resolve_rules(",
            ),
            (
                include_str!("discovery.rs"),
                "pub async fn start_crawl(",
                "None => resolve_bindings_by_id(",
            ),
        ] {
            let body = &file[file.find(head).unwrap()..];
            let body = &body[..body.find("\n}\n").unwrap()];
            assert!(body.contains("kept_logins_for_run("), "{head}");
            assert!(body.contains(rules), "{head}");
            assert!(!body.contains("project_login_order("), "{head}");
        }
    }
}

#[cfg(test)]
mod import_tests {
    use super::{import_into, NO_PROJECT_OPEN};
    use crate::commands::AppState;
    use crate::db;
    use std::sync::{Arc, Mutex};

    /// An application with a vault, unlocked, holding one login of project
    /// `p1`. The test's own, so it needs nothing of any other feature's.
    fn state() -> AppState {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        db::migrate_for_tests(&conn);
        let (header, key) = corelens_discover::vault::create("fixture vault passphrase").unwrap();
        db::create_vault(&conn, &header.salt, &header.verifier, 1).unwrap();
        let sealed = corelens_discover::vault::seal(&key, "not-a-real-password").unwrap();
        let login = db::StoredCredential {
            id: "cred-1".into(),
            label: "reader".into(),
            kind: "ssh".into(),
            username: "reader".into(),
            secret: (sealed.nonce, sealed.ciphertext),
            extra: None,
            detail: String::new(),
            workspace_key: None,
        };
        db::save_credential(&conn, "p1", &login, 1).unwrap();
        let (engine, _rx) = corelens_probe::Engine::new(4);
        AppState {
            engine,
            db: Mutex::new(conn),
            session_id: Mutex::new(None),
            project_id: Mutex::new(None),
            jobs: Arc::new(crate::jobs::Jobs::default()),
            vault_key: Mutex::new(Some(key)),
            limiter: crate::ratelimit::RateLimiter::default(),
            sessions: Arc::new(crate::terminal::Sessions::default()),
            export_targets: crate::commands::ExportTargets::default(),
            open_project: Mutex::new(Some("p1".into())),
            open_workspace: Mutex::new(None),
            ledger_keys: crate::mcp::ledger_sign::SigningKeys::in_memory(),
            licence: Arc::new(crate::licence::Licensing::permitting()),
            drafts: Default::default(),
        }
    }

    /// A login is used in the project that holds it. A connection begun in
    /// one project and finished after another was opened wrote its use into
    /// the log of the project then open: a device of the last customer's,
    /// with no label, in the next customer's list of where logins were used.
    #[test]
    fn a_logins_use_is_logged_in_the_project_that_holds_it() {
        let state = state();
        *state.open_project.lock().unwrap() = Some("p2".into());
        super::note_use(&state, None, "cred-1", "Get device info", "192.0.2.7");
        let conn = state.db.lock().unwrap();
        assert!(
            db::list_credential_use(&conn, "p2", None, 10)
                .unwrap()
                .is_empty(),
            "nothing of p1's is in p2's log"
        );
        let own = db::list_credential_use(&conn, "p1", None, 10).unwrap();
        assert_eq!(
            own.len(),
            1,
            "it is in the log of the project the login is of"
        );
        assert_eq!(
            (own[0].target.as_str(), own[0].label.is_empty()),
            ("192.0.2.7", false)
        );
        // A login no project holds is logged nowhere.
        drop(conn);
        super::note_use(
            &state,
            None,
            "no-such-login",
            "Get device info",
            "192.0.2.8",
        );
        let conn = state.db.lock().unwrap();
        assert!(db::list_credential_use(&conn, "p2", None, 10)
            .unwrap()
            .is_empty());
    }

    /// The use log exports as CSV and JSON with the open project's rows
    /// only, every field coming back as it was written, and no secret.
    #[test]
    fn the_use_log_exports_round_trip_and_hold_only_the_open_projects_rows() {
        let state = state();
        {
            let conn = state.db.lock().unwrap();
            let other = db::StoredCredential {
                id: "cred-9".into(),
                label: "OTHER-CUSTOMER".into(),
                kind: "ssh".into(),
                username: "other".into(),
                secret: (vec![0; 12], vec![1; 16]),
                extra: None,
                detail: String::new(),
                workspace_key: None,
            };
            db::save_credential(&conn, "p2", &other, 1).unwrap();
            db::record_credential_use(
                &conn,
                "p1",
                "cred-1",
                "Backup, running config",
                "192.0.2.7",
                1_761_260_400_000,
            )
            .unwrap();
            db::record_credential_use(
                &conn,
                "p1",
                "cred-1",
                "=cmd|' /C calc'!A0",
                "-host\nsecond line",
                1_761_264_000_000,
            )
            .unwrap();
            db::record_credential_use(
                &conn,
                "p2",
                "cred-9",
                "Backup",
                "OTHER-CUSTOMER",
                1_761_262_000_000,
            )
            .unwrap();
        }
        let rows = {
            let conn = state.db.lock().unwrap();
            db::list_credential_use(&conn, "p1", None, 100).unwrap()
        };
        let mut oldest_first = rows.clone();
        oldest_first.reverse();

        let csv = super::credential_use_export(&rows, "csv").unwrap();
        let json = super::credential_use_export(&rows, "json").unwrap();
        for text in [&csv, &json] {
            assert!(
                !text.contains("OTHER-CUSTOMER"),
                "another project's row: {text}"
            );
            assert!(!text.contains("not-a-real-password"), "a secret: {text}");
        }
        assert!(
            csv.contains(",'=cmd|' /C calc'!A0,\"'-host\nsecond line\","),
            "{csv}"
        );

        let table = crate::tabular::parse_csv(&csv);
        assert_eq!(table[0], super::CREDENTIAL_USE_COLUMNS);
        let back: Vec<db::CredentialUseRow> = table[1..]
            .iter()
            .map(|r| db::CredentialUseRow {
                credential_id: r[0].clone(),
                label: r[1].clone(),
                purpose: r[2].clone(),
                target: r[3].clone(),
                first_ms: r[6].parse().unwrap(),
                last_ms: r[7].parse().unwrap(),
                uses: r[8].parse().unwrap(),
            })
            .collect();
        assert_eq!(back, oldest_first);
        assert_eq!(
            (table[1][4].as_str(), table[1][5].as_str()),
            ("2025-10-23T23:00:00Z", "2025-10-23T23:00:00Z")
        );

        let parsed: Vec<db::CredentialUseRow> = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, oldest_first);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value[1]["lastTime"], "2025-10-24T00:00:00Z");

        assert!(super::credential_use_export(&rows, "xml").is_err());
    }

    /// A package as `export_vault` writes it, from the fixture's vault.
    fn package(state: &crate::commands::AppState) -> serde_json::Value {
        let conn = state.db.lock().unwrap();
        let (salt, verifier) = db::vault_header(&conn).unwrap().unwrap();
        let c = db::credential(&conn, "p1", "cred-1").unwrap().unwrap();
        serde_json::json!({
            "salt": salt, "verifier": verifier,
            "credentials": [{ "id": c.id, "label": c.label, "kind": c.kind, "username": c.username, "detail": c.detail,
                "secretNonce": c.secret.0, "secretCipher": c.secret.1 }],
        })
    }
    fn count(state: &crate::commands::AppState, project: &str) -> usize {
        db::list_credentials(&state.db.lock().unwrap(), project)
            .unwrap()
            .len()
    }

    /// The start screen imports a package's logins before the project they
    /// belong to exists, so it first checks the passphrase with nothing
    /// open, then imports into the project it has just made.
    #[test]
    fn a_check_needs_no_project_and_writes_nothing_then_the_import_goes_into_the_open_one() {
        let state = state();
        let pkg = package(&state);

        let wrong = import_into(&state, None, &pkg, "not the exporting passphrase", true);
        assert!(wrong.is_err(), "a wrong passphrase is refused by the check");
        assert_eq!(
            import_into(&state, None, &pkg, "fixture vault passphrase", true).map(|x| x.count),
            Ok(1)
        );
        assert_eq!(
            count(&state, "p1") + count(&state, "fresh"),
            1,
            "a check writes nothing"
        );
        assert_eq!(
            import_into(&state, None, &pkg, "fixture vault passphrase", false),
            Err(NO_PROJECT_OPEN.to_string())
        );

        let got = import_into(
            &state,
            Some("fresh".into()),
            &pkg,
            "fixture vault passphrase",
            false,
        )
        .unwrap();
        assert_eq!(got.count, 1);
        assert_eq!(
            count(&state, "fresh"),
            1,
            "the login is the newly opened project's"
        );
        // Under a fresh id, and the answer says which: the project's
        // references to `cred-1` are pointed at it.
        let now = got.ids.get("cred-1").expect("the exported id is mapped");
        assert_ne!(now, "cred-1");
        assert!(db::credential(&state.db.lock().unwrap(), "fresh", now)
            .unwrap()
            .is_some());
        assert_eq!(count(&state, "p1"), 1, "and no other project's");
    }
}

#[cfg(test)]
mod lock_order_tests {
    /// Every function that holds the vault key and the database at once
    /// takes the vault first. Two that took them in opposite orders would
    /// each wait on the other for ever, and nothing would say why the window
    /// had stopped. Read from the source, so the next function written the
    /// other way round fails here rather than on somebody's desk.
    ///
    /// A database guard counts as held from the `let` that binds it to the
    /// end of the block it was bound in, or to a `drop` of it; one taken and
    /// used within a single statement is gone by the next.
    #[test]
    fn the_vault_is_locked_before_the_database_wherever_both_are_held() {
        let sources = [
            ("vault_commands.rs", include_str!("vault_commands.rs")),
            ("commands.rs", include_str!("commands.rs")),
            ("meraki.rs", include_str!("meraki.rs")),
            ("terminal.rs", include_str!("terminal.rs")),
            ("collection.rs", include_str!("collection.rs")),
            ("diagnose/mod.rs", include_str!("diagnose/mod.rs")),
            ("mcp/mod.rs", include_str!("mcp/mod.rs")),
            ("mcp/changes/mod.rs", include_str!("mcp/changes/mod.rs")),
            (
                "mcp/changes/decide.rs",
                include_str!("mcp/changes/decide.rs"),
            ),
            ("mcp/changes/model.rs", include_str!("mcp/changes/model.rs")),
            (
                "mcp/changes/propose.rs",
                include_str!("mcp/changes/propose.rs"),
            ),
            ("mcp/changes/run.rs", include_str!("mcp/changes/run.rs")),
            ("mcp/changes/save.rs", include_str!("mcp/changes/save.rs")),
            (
                "mcp/changes/rollback.rs",
                include_str!("mcp/changes/rollback.rs"),
            ),
            ("mcp/ledger_sign.rs", include_str!("mcp/ledger_sign.rs")),
        ];
        let mut wrong = Vec::new();
        let mut both = 0;
        for (file, source) in sources {
            let reading = read(file, source);
            both += reading.vault;
            wrong.extend(reading.wrong);
        }
        assert!(
            both > 5,
            "the sources were read: {both} places lock the vault"
        );
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    /// What the reading finds in one file: how many places lock the vault,
    /// the database guards it saw bound, and every vault lock taken while
    /// one of those was held.
    struct Reading {
        vault: usize,
        guards: Vec<String>,
        wrong: Vec<String>,
    }

    fn read(file: &str, source: &str) -> Reading {
        let mut reading = Reading {
            vault: 0,
            guards: Vec::new(),
            wrong: Vec::new(),
        };
        // (name of the guard, depth of the block it lives in)
        let mut held: Vec<(String, i32)> = Vec::new();
        let mut depth = 0i32;
        for (number, code) in statements(source) {
            if code.contains("vault_key.lock()") && !code.contains("fn the_vault_is_locked") {
                if !held.is_empty() {
                    reading.wrong.push(format!(
                        "{file}:{}: the vault is locked while `{}` holds the database",
                        number + 1,
                        held[0].0
                    ));
                }
                reading.vault += 1;
            }
            if let Some(rest) = code.strip_prefix("let ") {
                if code.contains(".db.lock()") && code.ends_with(';') {
                    let name = rest
                        .trim_start_matches("mut ")
                        .split([' ', ':', '='])
                        .next()
                        .unwrap_or("")
                        .to_string();
                    reading.guards.push(name.clone());
                    held.push((name, depth));
                }
            }
            held.retain(|(name, _)| !code.contains(&format!("drop({name})")));
            depth += code.matches('{').count() as i32 - code.matches('}').count() as i32;
            held.retain(|(_, at)| *at <= depth);
        }
        reading
    }

    /// The source as the statements the reading works on, each with the
    /// number of the line it starts on, its comments left out. rustfmt
    /// wraps a statement over several lines where it is long, and the
    /// reading looks for a guard's `let`, the lock and the `;` in one
    /// statement, so the wrapped pieces are joined again: a method chain
    /// continued on the next line (`state` / `.db` / `.lock()`), the
    /// arguments of a call or the items of a list until its bracket closes,
    /// a value wrapped after its `=`, a `let ... else {` up to the `};` that
    /// ends it, and a block opened at the end of a line that holds no
    /// statement of its own (a closure rustfmt gave braces to). A block
    /// that does hold statements (an `async` body, a closure of several
    /// lines) is not joined: the statements inside it are read one by one.
    fn statements(source: &str) -> Vec<(usize, String)> {
        let braces = |s: &str| s.matches('{').count() as i32 - s.matches('}').count() as i32;
        let brackets =
            |s: &str| s.matches(['(', '[']).count() as i32 - s.matches([')', ']']).count() as i32;
        let lines: Vec<String> = code_lines(source)
            .iter()
            .map(|l| l.trim().to_string())
            .collect();
        // The line that closes a block opened on line `at`, where no line
        // inside the block ends a statement.
        let expression_block_end = |at: usize| {
            let mut depth = 1;
            for (n, line) in lines.iter().enumerate().skip(at + 1) {
                depth += braces(line.as_str());
                if depth <= 0 {
                    return Some(n);
                }
                if line.ends_with(';') {
                    return None;
                }
            }
            None
        };
        let mut out: Vec<(usize, String)> = Vec::new();
        let mut join_through = None;
        for (number, code) in lines.iter().enumerate() {
            let code = code.as_str();
            let chained = code.starts_with('.') || code.starts_with('?');
            if let Some((_, last)) = out.last_mut() {
                let let_else =
                    last.starts_with("let ") && last.contains(" else \x7b") && braces(last) > 0;
                let in_call = brackets(last) > 0 && !last.ends_with('\x7b');
                let in_block = join_through.is_some_and(|end| number <= end);
                if chained || in_call || in_block || last.ends_with('=') || let_else {
                    if !chained && !code.is_empty() {
                        last.push(' ');
                    }
                    last.push_str(code);
                } else {
                    out.push((number, code.to_string()));
                }
            } else {
                out.push((number, code.to_string()));
            }
            if code.ends_with('\x7b') && !join_through.is_some_and(|end| number < end) {
                join_through = expression_block_end(number);
            }
        }
        out
    }

    /// The source line by line with its comments left out and the inside
    /// of every string and char literal taken out, so that a `//`, a
    /// bracket or a brace in a literal (`"http://"`, `split('(')`) is not
    /// read as code. A string or a block comment may go on over the end of
    /// a line; a lifetime is code.
    fn code_lines(source: &str) -> Vec<String> {
        #[derive(Clone, Copy)]
        enum In {
            Code,
            Str,
            /// A raw string, closed by a quote and this many `#`.
            Raw(usize),
            /// A block comment, nested this deep.
            Comment(usize),
        }
        let ident = |ch: char| ch.is_alphanumeric() || ch == '_';
        let mut state = In::Code;
        let mut out = Vec::new();
        for line in source.lines() {
            let c: Vec<char> = line.chars().collect();
            let starts_word = |at: usize| at == 0 || !ident(c[at - 1]);
            let mut code = String::new();
            let mut i = 0;
            while i < c.len() {
                let next = c.get(i + 1).copied();
                match state {
                    In::Str => {
                        if c[i] == '\\' {
                            i += 2;
                            continue;
                        }
                        if c[i] == '"' {
                            code.push('"');
                            state = In::Code;
                        }
                        i += 1;
                    }
                    In::Raw(hashes) => {
                        let closes = c[i] == '"'
                            && c[i + 1..].iter().take_while(|&&h| h == '#').count() >= hashes;
                        if closes {
                            code.push('"');
                            state = In::Code;
                            i += 1 + hashes;
                        } else {
                            i += 1;
                        }
                    }
                    In::Comment(deep) => {
                        if c[i] == '*' && next == Some('/') {
                            state = if deep == 1 {
                                In::Code
                            } else {
                                In::Comment(deep - 1)
                            };
                            i += 2;
                        } else if c[i] == '/' && next == Some('*') {
                            state = In::Comment(deep + 1);
                            i += 2;
                        } else {
                            i += 1;
                        }
                    }
                    In::Code => {
                        if c[i] == '/' && next == Some('/') {
                            break;
                        }
                        if c[i] == '/' && next == Some('*') {
                            state = In::Comment(1);
                            i += 2;
                            continue;
                        }
                        if c[i] == '"' {
                            code.push('"');
                            state = In::Str;
                            i += 1;
                            continue;
                        }
                        let raw_prefix = c[i] == 'r'
                            && (starts_word(i) || (c[i - 1] == 'b' && starts_word(i - 1)));
                        if raw_prefix {
                            let hashes = c[i + 1..].iter().take_while(|&&h| h == '#').count();
                            if c.get(i + 1 + hashes) == Some(&'"') {
                                code.push_str("r\"");
                                state = In::Raw(hashes);
                                i += 2 + hashes;
                                continue;
                            }
                        }
                        if c[i] == '\'' {
                            // A char literal, escaped or not; else a lifetime or a label.
                            let end = if next == Some('\\') {
                                c.iter()
                                    .enumerate()
                                    .skip(i + 3)
                                    .find(|(_, &ch)| ch == '\'')
                                    .map(|(at, _)| at)
                            } else if c.get(i + 2) == Some(&'\'') {
                                Some(i + 2)
                            } else {
                                None
                            };
                            if let Some(end) = end {
                                code.push_str("'_'");
                                i = end + 1;
                                continue;
                            }
                        }
                        code.push(c[i]);
                        i += 1;
                    }
                }
            }
            out.push(code);
        }
        out
    }

    /// The reading above does catch the thing it is for, in source laid
    /// out by hand and in source as rustfmt lays it out.
    #[test]
    fn the_reading_sees_a_database_guard_still_held() {
        let held_at = |source: &str| !read("f.rs", source).wrong.is_empty();
        assert!(held_at("fn f() {\n    let conn = state.db.lock().unwrap();\n    let key = state.vault_key.lock().unwrap();\n}\n"));
        assert!(!held_at("fn f() {\n    let row = {\n        let conn = state.db.lock().unwrap();\n        read(&conn)\n    };\n    let key = state.vault_key.lock().unwrap();\n}\n"));
        // A guard's chain wrapped one call per line.
        assert!(held_at("fn f() {\n    let conn = state\n        .db\n        .lock()\n        .map_err(|_| \"busy\".to_string())?;\n    let key = state.vault_key.lock().unwrap();\n}\n"));
        // The vault's lock wrapped the same way.
        assert!(held_at("fn f() {\n    let conn = state.db.lock().unwrap();\n    let key = host\n        .state\n        .vault_key\n        .lock()\n        .unwrap();\n}\n"));
        // A value wrapped after its `=`.
        assert!(held_at("fn f() {\n    let conn =\n        state.db.lock().map_err(|_| Unsigned::Failed(\"the database\".into()))?;\n    let key = state.vault_key.lock().unwrap();\n}\n"));
        // A guard bound with `let ... else`, its `else` on lines of its own.
        assert!(held_at("fn f() {\n    let Ok(conn) = state.db.lock() else {\n        return;\n    };\n    let key = state.vault_key.lock().unwrap();\n}\n"));
        // A closure rustfmt gave braces to is still one statement.
        assert_eq!(read("f.rs", "fn f() {\n    let load = || {\n        state\n            .db\n            .lock()\n            .ok()\n    };\n}\n").guards, ["load"]);
        // A block opened at the end of a line is read statement by statement.
        assert!(held_at("fn f() {\n    tokio::spawn(async move {\n        let conn = state.db.lock().unwrap();\n        let key = state.vault_key.lock().unwrap();\n    });\n}\n"));
        // So is a block opened after an `else`.
        assert!(held_at("fn f() {\n    let known = if again {\n        Default::default()\n    } else {\n        let conn = state.db.lock().unwrap();\n        let key = state.vault_key.lock().unwrap();\n        read(&conn)\n    };\n}\n"));
        // A string or a char that holds `//` or a bracket hides nothing after it.
        assert!(held_at("fn f() {\n    if !(url.starts_with(\"http://\") || url.starts_with(\"corelens://\")) {\n        return;\n    }\n    let conn = state.db.lock().unwrap();\n    let key = state.vault_key.lock().unwrap();\n}\n"));
        assert!(held_at("fn f() {\n    let head = format!(\"pub fn {name}(\");\n    let conn = state.db.lock().unwrap();\n    let key = state.vault_key.lock().unwrap();\n}\n"));
        assert!(held_at("fn f() {\n    let name = line.split('(').next();\n    let quote = '\"';\n    let open = r#\"a \"[\" b\"#;\n    let conn = state.db.lock().unwrap();\n    let key = state.vault_key.lock().unwrap();\n}\n"));
        // A string carried over a line end, and a comment after code.
        assert!(held_at("fn f<'a>(x: &'a str) {\n    let text = \"one (\\\n        two\";\n    let conn = state.db.lock().unwrap(); // [ not closed\n    let key = state.vault_key.lock().unwrap();\n}\n"));
        // Dropped before the vault is locked, a wrapped guard is no longer held.
        assert!(!held_at("fn f() {\n    let conn = state\n        .db\n        .lock()\n        .unwrap();\n    drop(conn);\n    let key = state.vault_key.lock().unwrap();\n}\n"));
        assert_eq!(
            read(
                "f.rs",
                "fn f() {\n    let Ok(conn) = state.db.lock() else {\n        return;\n    };\n}\n"
            )
            .guards,
            ["Ok(conn)"]
        );
    }
}

#[cfg(test)]
mod chosen_tests {
    use super::chosen;

    /// A project's package carries the credentials it refers to and no
    /// other; one it names that the vault no longer holds is simply absent.
    #[test]
    fn a_package_carries_the_credentials_its_project_refers_to_only() {
        let all: Vec<String> = ["cred-a", "cred-b", "cred-c"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let wanted: Vec<String> = ["cred-c", "cred-a", "cred-gone"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(chosen(&all, Some(&wanted)), ["cred-a", "cred-c"]);
        assert!(
            chosen(&all, Some(&[])).is_empty(),
            "a project with no logins exports none"
        );
        assert_eq!(
            chosen(&all, None),
            all,
            "only a caller that asked for everything gets everything"
        );
    }
}

#[cfg(test)]
mod tests {

    /// Every login the project keeps is tried, not just its default
    /// and the ones listed after it; the chosen first one is not repeated.
    #[test]
    fn every_login_the_project_keeps_follows_the_ones_sent() {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(
            super::login_order(&s(&["b", "c"]), &s(&["a", "b", "c", "d", "e"]), Some("a")),
            s(&["b", "c", "d", "e"])
        );
        assert_eq!(
            super::login_order(&s(&[]), &s(&["a", "d"]), None),
            s(&["a", "d"])
        );
        assert_eq!(
            super::login_order(&s(&["x", "x", " "]), &s(&[]), Some("y")),
            s(&["x"])
        );
    }

    /// The commands of this file, each as (name, return type).
    fn commands() -> Vec<(String, String)> {
        let source = include_str!("vault_commands.rs");
        let source = source.split("#[cfg(test)]").next().unwrap();
        source
            .split("#[tauri::command")
            .skip(1)
            .map(|block| {
                let signature: String = block.chars().take(600).collect();
                let name = signature
                    .split("pub fn ")
                    .nth(1)
                    .and_then(|s| s.split('(').next())
                    .unwrap_or("?")
                    .to_string();
                let returns = signature
                    .split("->")
                    .nth(1)
                    .and_then(|s| s.split('{').next())
                    .unwrap_or("")
                    .to_string();
                (name, returns)
            })
            .collect()
    }

    /// No command hands a stored secret to the interface, checked against the
    /// source rather than by inspection.
    ///
    /// A future edit that quietly returned plaintext from `list_credentials`
    /// or `vault_status` would look perfectly reasonable in review. This
    /// fails on it — and on a command written to show a secret on purpose,
    /// which is the thing that must not come back.
    #[test]
    fn no_command_returns_a_secret() {
        let commands = commands();
        // The check once split on an attribute spelling no command used, saw
        // no commands, and passed whatever they returned.
        assert!(
            commands.len() >= 12,
            "the commands were not found: {commands:?}"
        );
        assert!(
            commands.iter().any(|(n, _)| n == "list_credentials")
                && commands.iter().any(|(n, _)| n == "save_credential")
        );

        let mut offenders = Vec::new();
        for (name, returns) in &commands {
            for forbidden in [
                "Credentials",
                "SnmpAuth",
                "VaultKey",
                "SealedSecret",
                "StoredCredential",
                "Revealed",
                "Secret",
                "ApiLogin",
            ] {
                if returns.contains(forbidden) {
                    offenders.push(format!("{name} returns {forbidden}"));
                }
            }
            for word in ["reveal", "show_secret", "read_secret", "plaintext"] {
                if name.contains(word) {
                    offenders.push(format!("{name} is named for reading a secret"));
                }
            }
        }
        assert!(
            offenders.is_empty(),
            "a command returns something secret: {offenders:?}"
        );
    }

    /// What the interface is told about a login has no field a secret could
    /// travel in.
    #[test]
    fn what_a_listing_carries_has_no_secret_in_it() {
        let source = crate::source_scan::text(include_str!("vault_commands.rs"));
        let code = source.split("#[cfg(test)]").next().unwrap();
        let at = code
            .find("pub struct CredentialSummary")
            .expect("the listing's shape");
        let shape = &code[at..at + code[at..].find("\n}").unwrap()];
        for field in ["secret:", "password", "community", "cipher", "nonce"] {
            assert!(
                !shape.contains(&format!("pub {field}")),
                "CredentialSummary has a field `{field}`"
            );
        }
    }

    /// Every command that lists, saves, opens, deletes, exports or imports a
    /// login asks which project is open, and a workspace's login is reached
    /// only from a project in that workspace now.
    #[test]
    fn every_login_command_is_scoped_to_the_open_project() {
        let source = crate::source_scan::text(include_str!("vault_commands.rs"));
        let code = source.split("#[cfg(test)]").next().unwrap();
        for name in [
            "save_credential",
            "list_credentials",
            "delete_credential",
            "credential_only_where_chosen",
            "export_vault",
            "import_vault",
            "export_workspace_vault",
            "import_workspace_vault",
            "list_credential_use",
            "clear_credential_use",
            "export_credential_use",
        ] {
            let at = code
                .find(&format!("pub fn {name}("))
                .unwrap_or_else(|| panic!("{name} is missing"));
            let body = &code[at..at + code[at..].find("\n}\n").unwrap()];
            assert!(
                body.contains("open_project("),
                "{name} does not ask which project is open"
            );
        }
        // The notice about earlier logins is the computer's, not a
        // project's: it gives a number, and only ever narrows where they go.
        let notice = &code[code.find("fn earlier_logins(").unwrap()..];
        let notice = &notice[..notice.find("/// Marks a login as one").unwrap()];
        for named in ["label", "username", "secret", "DELETE"] {
            assert!(!notice.contains(named), "the notice reads {named}");
        }
        assert!(
            !code.contains("fn assign_credential"),
            "a login is not handed from one project to another"
        );

        // And what they do: a login kept for every project of workspace A
        // is refused while a project of B is open, and refused to a
        // project of A once that project has moved to B.
        let (state, a, b) = two_customers();
        let open = |p: &str| *state.open_project.lock().unwrap() = Some(p.to_string());
        let shared = super::save(
            &state,
            Some("pa1".into()),
            login(None, "api", WORKSPACE_SECRET, Some(true)),
        )
        .unwrap();
        assert!(super::list(&state, Some("pa1".into()))
            .unwrap()
            .iter()
            .any(|l| l.id == shared && l.for_workspace));
        open("pa2");
        assert_eq!(
            super::api_credentials(&state, &shared).unwrap().secret,
            WORKSPACE_SECRET,
            "every project of A uses it"
        );
        assert!(super::credential_exists(&state, &shared));

        for other in ["pb1", "pu"] {
            open(other);
            assert!(
                super::api_credentials(&state, &shared).is_err(),
                "{other} is not A's"
            );
            assert!(!super::credential_exists(&state, &shared));
            assert!(super::credential_kind(&state, &shared).is_err());
            assert!(super::ssh_login_chain(&state, &shared).is_err());
            assert!(super::list(&state, Some(other.into())).unwrap().is_empty());
            assert!(
                super::delete(&state, Some(other.into()), &shared).is_err(),
                "{other} cannot delete A's"
            );
        }
        // A save from B naming A's id is B's own login, and A's is untouched.
        open("pb1");
        super::save(
            &state,
            Some("pb1".into()),
            login(Some(&shared), "api", "fixture-other-customer-secret", None),
        )
        .unwrap();
        assert_eq!(
            super::api_credentials(&state, &shared).unwrap().secret,
            "fixture-other-customer-secret"
        );
        open("pa2");
        assert_eq!(
            super::api_credentials(&state, &shared).unwrap().secret,
            WORKSPACE_SECRET
        );
        // Unassigned is no customer's: nothing can be kept for all of it.
        assert_eq!(
            super::save(
                &state,
                Some("pu".into()),
                login(None, "ssh", "fixture-unassigned-secret", Some(true))
            ),
            Err(super::NOT_A_CUSTOMER.to_string())
        );

        // pa1 moves from A to B, with the window still on it.
        open("pa1");
        assert!(super::api_credentials(&state, &shared).is_ok());
        crate::workspaces::move_project(&state.db.lock().unwrap(), "pa1", &b).unwrap();
        assert!(
            super::api_credentials(&state, &shared).is_err(),
            "refused once its project is in B"
        );
        assert!(super::list(&state, Some("pa1".into()))
            .unwrap()
            .iter()
            .all(|l| l.id != shared));
        crate::workspaces::move_project(&state.db.lock().unwrap(), "pa1", &a).unwrap();

        // A changed login stays whose it was; saved for the project, it
        // moves down to the project, and back up when saved for the
        // workspace.
        super::save(
            &state,
            Some("pa1".into()),
            login(Some(&shared), "api", "fixture-workspace-secret-2", None),
        )
        .unwrap();
        open("pa2");
        assert_eq!(
            super::api_credentials(&state, &shared).unwrap().secret,
            "fixture-workspace-secret-2"
        );
        super::save(
            &state,
            Some("pa2".into()),
            login(
                Some(&shared),
                "api",
                "fixture-workspace-secret-3",
                Some(false),
            ),
        )
        .unwrap();
        open("pa1");
        assert!(
            super::api_credentials(&state, &shared).is_err(),
            "now pa2's alone"
        );
        super::save(
            &state,
            Some("pa2".into()),
            login(
                Some(&shared),
                "api",
                "fixture-workspace-secret-4",
                Some(true),
            ),
        )
        .unwrap();
        assert_eq!(
            super::api_credentials(&state, &shared).unwrap().secret,
            "fixture-workspace-secret-4"
        );
        assert_eq!(
            crate::db::list_credentials(&state.db.lock().unwrap(), "pa2")
                .unwrap()
                .len(),
            1,
            "never in both"
        );

        // Deleting it from any project of A deletes it for all of them.
        super::delete(&state, Some("pa1".into()), &shared).unwrap();
        open("pa2");
        assert!(!super::credential_exists(&state, &shared));
    }

    const WORKSPACE_SECRET: &str = "fixture-workspace-secret-1";

    fn login(
        id: Option<&str>,
        kind: &str,
        secret: &str,
        for_workspace: Option<bool>,
    ) -> super::SaveCredential {
        super::SaveCredential {
            id: id.map(str::to_string),
            label: "Example login".into(),
            kind: kind.into(),
            username: "reader".into(),
            secret: secret.into(),
            second_secret: None,
            detail: None,
            for_workspace,
        }
    }

    /// An unlocked vault and two customers' workspaces: A with pa1 and pa2,
    /// B with pb1, and pu in Unassigned. Returns A's and B's ids.
    fn two_customers() -> (crate::commands::AppState, String, String) {
        use std::sync::{Arc, Mutex};
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        crate::db::migrate_for_tests(&conn);
        let (header, key) = corelens_discover::vault::create(VAULT_PASSPHRASE).unwrap();
        crate::db::create_vault(&conn, &header.salt, &header.verifier, 1).unwrap();
        let a = crate::workspaces::create(&conn, "Customer A").unwrap().id;
        let b = crate::workspaces::create(&conn, "Customer B").unwrap().id;
        for (p, w) in [
            ("pa1", Some(&a)),
            ("pa2", Some(&a)),
            ("pb1", Some(&b)),
            ("pu", None),
        ] {
            let pkg: crate::db::ProjectPackage = serde_json::from_value(serde_json::json!({
                "meta": { "id": p, "name": p, "customer": "", "created_at": 1, "updated_at": 1 },
                "document_version": 1,
                "document": {}
            }))
            .unwrap();
            crate::db::save_project_into(&conn, &pkg, None, w.map(String::as_str)).unwrap();
        }
        let (engine, _rx) = corelens_probe::Engine::new(4);
        let state = crate::commands::AppState {
            engine,
            db: Mutex::new(conn),
            session_id: Mutex::new(None),
            project_id: Mutex::new(None),
            jobs: Arc::new(crate::jobs::Jobs::default()),
            vault_key: Mutex::new(Some(key)),
            limiter: crate::ratelimit::RateLimiter::default(),
            sessions: Arc::new(crate::terminal::Sessions::default()),
            export_targets: crate::commands::ExportTargets::default(),
            open_project: Mutex::new(Some("pa1".into())),
            open_workspace: Mutex::new(Some(a.clone())),
            ledger_keys: crate::mcp::ledger_sign::SigningKeys::in_memory(),
            licence: Arc::new(crate::licence::Licensing::permitting()),
            drafts: Default::default(),
        };
        (state, a, b)
    }

    /// A login saved for Windows servers is opened for a Windows server
    /// and never for a network device's own API.
    #[test]
    fn a_login_for_windows_servers_is_not_opened_for_a_devices_api() {
        let (state, _a, _b) = two_customers();
        let server = super::save(
            &state,
            Some("pa1".into()),
            login(None, "windows", "fixture-server-secret", Some(false)),
        )
        .unwrap();
        let switch = super::save(
            &state,
            Some("pa1".into()),
            login(None, "ssh", "fixture-switch-secret", Some(false)),
        )
        .unwrap();
        assert!(super::password_login(&state, &server).is_err());
        assert!(super::password_login(&state, &switch).is_ok());
        assert!(super::windows_credentials(&state, &server).is_ok());
        // Nor is a network device's login opened for a Windows server.
        assert!(super::windows_credentials(&state, &switch).is_err());
    }

    #[test]
    fn the_functions_that_do_return_secrets_are_not_commands() {
        // ssh_credentials and snmp_credentials exist and hand back plaintext;
        // the point is that they are plain Rust functions.
        let source = include_str!("vault_commands.rs");
        for name in [
            "fn ssh_credentials",
            "fn snmp_credentials",
            "fn sftp_credentials",
            "fn api_credentials",
            "fn own_login",
            "fn open_secret",
        ] {
            let at = source.find(name).expect("function missing");
            let before = &source[at.saturating_sub(200)..at];
            assert!(
                !before.contains("#[tauri::command"),
                "{name} has become reachable from the interface"
            );
        }
    }

    // ------------------------------------------- one workspace's logins

    const EXPORT_PASSPHRASE: &str = "fixture export passphrase";
    /// The passphrase [`two_customers`]'s vault was made with.
    const VAULT_PASSPHRASE: &str = "fixture vault passphrase";

    fn named(
        label: &str,
        kind: &str,
        secret: &str,
        second: Option<&str>,
        for_workspace: Option<bool>,
    ) -> super::SaveCredential {
        super::SaveCredential {
            id: None,
            label: label.into(),
            kind: kind.into(),
            username: "reader".into(),
            secret: secret.into(),
            second_secret: second.map(str::to_string),
            detail: Some("sha|aes 256".into()),
            for_workspace,
        }
    }

    /// Customer A keeps two logins for all its projects; pa1 has one of its
    /// own, B one for all its projects and pb1 one of its own. Returns the
    /// state, with pa1 open, and A's two ids.
    fn four_owners() -> (crate::commands::AppState, Vec<String>) {
        let (state, _a, _b) = two_customers();
        let a1 = super::save(
            &state,
            Some("pa1".into()),
            named(
                "CANARY-HOST-7 core",
                "ssh",
                "fixture-a-shared-pass",
                Some("fixture-a-shared-enable"),
                Some(true),
            ),
        )
        .unwrap();
        let a2 = super::save(
            &state,
            Some("pa2".into()),
            named(
                "A snmp",
                "snmp",
                "fixture-a-shared-community",
                None,
                Some(true),
            ),
        )
        .unwrap();
        super::save(
            &state,
            Some("pa1".into()),
            named(
                "A project own",
                "ssh",
                "fixture-pa1-own-pass",
                None,
                Some(false),
            ),
        )
        .unwrap();
        super::save(
            &state,
            Some("pb1".into()),
            named("B shared", "ssh", "fixture-b-shared-pass", None, Some(true)),
        )
        .unwrap();
        super::save(
            &state,
            Some("pb1".into()),
            named(
                "B project own",
                "ssh",
                "fixture-pb1-own-pass",
                None,
                Some(false),
            ),
        )
        .unwrap();
        *state.open_project.lock().unwrap() = Some("pa1".into());
        (state, vec![a1, a2])
    }

    /// Another computer: a vault made a moment ago under its own
    /// passphrase, with a customer's workspace holding qa1 and qa2 and qu
    /// in Unassigned, and qa1 open.
    fn fresh_machine() -> crate::commands::AppState {
        use std::sync::{Arc, Mutex};
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        crate::db::migrate_for_tests(&conn);
        let (header, key) =
            corelens_discover::vault::create("another machine's vault passphrase").unwrap();
        crate::db::create_vault(&conn, &header.salt, &header.verifier, 1).unwrap();
        let w = crate::workspaces::create(&conn, "Customer A here")
            .unwrap()
            .id;
        for (p, w) in [("qa1", Some(&w)), ("qa2", Some(&w)), ("qu", None)] {
            let pkg: crate::db::ProjectPackage = serde_json::from_value(serde_json::json!({
                "meta": { "id": p, "name": p, "customer": "", "created_at": 1, "updated_at": 1 },
                "document_version": 1,
                "document": {}
            }))
            .unwrap();
            crate::db::save_project_into(&conn, &pkg, None, w.map(String::as_str)).unwrap();
        }
        let (engine, _rx) = corelens_probe::Engine::new(4);
        crate::commands::AppState {
            engine,
            db: Mutex::new(conn),
            session_id: Mutex::new(None),
            project_id: Mutex::new(None),
            jobs: Arc::new(crate::jobs::Jobs::default()),
            vault_key: Mutex::new(Some(key)),
            limiter: crate::ratelimit::RateLimiter::default(),
            sessions: Arc::new(crate::terminal::Sessions::default()),
            export_targets: crate::commands::ExportTargets::default(),
            open_project: Mutex::new(Some("qa1".into())),
            open_workspace: Mutex::new(Some(w)),
            ledger_keys: crate::mcp::ledger_sign::SigningKeys::in_memory(),
            licence: Arc::new(crate::licence::Licensing::permitting()),
            drafts: Default::default(),
        }
    }

    /// A login's two secrets as the open project reaches it, each opened
    /// with the key it is sealed under: a workspace's own, or the vault's.
    fn opened(state: &crate::commands::AppState, id: &str) -> (String, Option<String>) {
        let stored = super::own_login(state, id).unwrap();
        let guard = state.vault_key.lock().unwrap();
        let key = &super::login_key_of(state, guard.as_ref().unwrap(), &stored).unwrap();
        (
            super::open_secret(key, &stored.secret).unwrap(),
            stored
                .extra
                .as_ref()
                .map(|e| super::open_secret(key, e).unwrap()),
        )
    }

    const EVERY_OTHER: [&str; 6] = [
        "fixture-pa1-own-pass",
        "A project own",
        "fixture-b-shared-pass",
        "B shared",
        "fixture-pb1-own-pass",
        "B project own",
    ];

    /// The same file brought in twice, or into the workspace it came from,
    /// adds no login a second time; one kept there under the same name with
    /// another password stays as it is and is named. One typed there by hand
    /// has an id no project of the file's knows, so the file's comes in
    /// beside it, once.
    #[test]
    fn a_login_the_workspace_already_keeps_is_not_added_again() {
        let (state, ids) = four_owners();
        let out = super::export_workspace(
            &state,
            Some("pa1".into()),
            VAULT_PASSPHRASE,
            EXPORT_PASSPHRASE,
        )
        .unwrap();
        let total = |s: &crate::commands::AppState| {
            crate::db::count_credentials(&s.db.lock().unwrap()).unwrap()
        };
        let before = total(&state);
        let got =
            super::import_workspace(&state, Some("pa1".into()), &out.contents, EXPORT_PASSPHRASE)
                .unwrap();
        assert_eq!((got.count, got.already), (0, 2));
        assert!(got.differ.is_empty(), "{:?}", got.differ);
        assert_eq!(total(&state), before);
        for id in &ids {
            assert_eq!(got.ids.get(id), Some(id));
        }

        // On another computer where the same logins were typed by hand, so
        // under ids of their own, one of them with another password.
        let there = fresh_machine();
        let (one, two) = {
            let conn = state.db.lock().unwrap();
            let w = crate::db::login_workspace(&conn, "pa1").unwrap().unwrap();
            let mut all = crate::db::workspace_credentials(&conn, &w).unwrap();
            let two = all.remove(1);
            (all.remove(0), two)
        };
        for (c, own_secret) in [(&one, false), (&two, true)] {
            let (secret, second) = opened(&state, &c.id);
            super::save(
                &there,
                Some("qa1".into()),
                super::SaveCredential {
                    id: None,
                    label: c.label.clone(),
                    kind: c.kind.clone(),
                    username: c.username.clone(),
                    secret: if own_secret {
                        "fixture-typed-here-0000".into()
                    } else {
                        secret
                    },
                    second_secret: second,
                    detail: Some(c.detail.clone()),
                    for_workspace: Some(true),
                },
            )
            .unwrap();
        }
        let got =
            super::import_workspace(&there, Some("qa1".into()), &out.contents, EXPORT_PASSPHRASE)
                .unwrap();
        // The one that is the same is added under the id the file has, which
        // no login there had: a project shared from the first computer names
        // it by that id. The one that differs is left and named.
        assert_eq!((got.count, got.already), (1, 0), "{got:?}");
        assert_eq!(got.beside, vec![one.label.clone()]);
        assert_eq!(got.differ, vec![two.label.clone()]);
        assert_eq!(total(&there), 3);
        assert_eq!(got.ids.get(&one.id), Some(&one.id));
        assert_eq!(opened(&there, &one.id), opened(&state, &one.id));
        assert_eq!(
            got.ids.get(&two.id),
            None,
            "a login with another secret is not the file's"
        );
        assert!(super::list(&there, Some("qa1".into()))
            .unwrap()
            .iter()
            .filter(|l| l.label == two.label)
            .all(|l| opened(&there, &l.id).0 == "fixture-typed-here-0000"));
        // And once only: brought in again, it is there.
        let got =
            super::import_workspace(&there, Some("qa1".into()), &out.contents, EXPORT_PASSPHRASE)
                .unwrap();
        assert_eq!((got.count, got.already), (0, 1), "{got:?}");
        assert!(got.beside.is_empty(), "{:?}", got.beside);
        assert_eq!(total(&there), 3);
    }

    /// Two logins of one name, kind and user with different passwords, which
    /// a run tries in turn, are two logins in the file and two where it is
    /// brought in: in a vault with nothing in it, in another workspace of
    /// the same computer, and beside one of them kept already.
    #[test]
    fn two_logins_of_one_name_with_different_passwords_both_arrive() {
        let (state, _a, _b) = two_customers();
        let core = |secret: &str| named("Core switches", "ssh", secret, None, Some(true));
        let old = super::save(&state, Some("pa1".into()), core("fixture-core-old")).unwrap();
        let new = super::save(&state, Some("pa1".into()), core("fixture-core-new")).unwrap();
        let file = super::export_workspace(
            &state,
            Some("pa1".into()),
            VAULT_PASSPHRASE,
            EXPORT_PASSPHRASE,
        )
        .unwrap()
        .contents;
        let import = |s: &crate::commands::AppState, project: &str| {
            *s.open_project.lock().unwrap() = Some(project.into());
            super::import_workspace(s, Some(project.into()), &file, EXPORT_PASSPHRASE).unwrap()
        };
        let secrets = |s: &crate::commands::AppState, got: &super::ImportedVault| {
            [&old, &new].map(|id| opened(s, &got.ids[id]).0)
        };
        let both = ["fixture-core-old", "fixture-core-new"].map(String::from);

        let there = fresh_machine();
        let got = import(&there, "qa1");
        assert_eq!((got.count, got.already), (2, 0), "{got:?}");
        assert!(got.differ.is_empty() && got.beside.is_empty(), "{got:?}");
        assert_eq!(
            opened(&there, &old).0,
            both[0],
            "under the ids projects name"
        );
        assert_eq!(opened(&there, &new).0, both[1]);

        // Another workspace of the same computer, where the ids are taken;
        // the second time each is found again, the second of the pair too.
        let got = import(&state, "pb1");
        assert_eq!((got.count, got.already), (2, 0), "{got:?}");
        assert_eq!(secrets(&state, &got), both);
        let again = import(&state, "pb1");
        assert_eq!((again.count, again.already), (0, 2), "{again:?}");
        assert!(again.differ.is_empty(), "{:?}", again.differ);
        assert_eq!(again.ids, got.ids);

        // The first of the two kept there already: the second is another
        // login, not the first with another password.
        let there = fresh_machine();
        super::save(&there, Some("qa1".into()), core("fixture-core-old")).unwrap();
        let got = import(&there, "qa1");
        assert!(got.differ.is_empty(), "{:?}", got.differ);
        assert_eq!(secrets(&there, &got), both);

        // Neither kept, and one there with a password of its own: that one
        // is named, once.
        let there = fresh_machine();
        super::save(&there, Some("qa1".into()), core("fixture-core-other")).unwrap();
        let got = import(&there, "qa1");
        assert_eq!((got.count, got.already), (0, 0), "{got:?}");
        assert_eq!(got.differ, vec!["Core switches".to_string()]);
    }

    /// The vault's passphrase is asked before a file is chosen, by the rule
    /// the export itself is held to.
    #[test]
    fn a_mistyped_vault_passphrase_is_said_before_a_file_is_chosen() {
        let (state, _) = four_owners();
        assert!(super::vault_passphrase_holds(&state, VAULT_PASSPHRASE).is_ok());
        assert_eq!(
            super::vault_passphrase_holds(&state, "not the vault's passphrase").unwrap_err(),
            super::WRONG_VAULT_PASSPHRASE
        );
    }

    /// A workspace's logins go into a fresh vault on another computer and
    /// come out there as that workspace's, every secret as it was typed,
    /// under the ids they had where no login there has them.
    #[test]
    fn a_workspaces_logins_round_trip_into_a_fresh_vault() {
        let (state, ids) = four_owners();
        let out = super::export_workspace(
            &state,
            Some("pa1".into()),
            VAULT_PASSPHRASE,
            EXPORT_PASSPHRASE,
        )
        .unwrap();
        assert_eq!(out.count, 2);

        let there = fresh_machine();
        let got =
            super::import_workspace(&there, Some("qa1".into()), &out.contents, EXPORT_PASSPHRASE)
                .unwrap();
        assert_eq!(got.count, 2);
        for id in &ids {
            assert_eq!(got.ids.get(id), Some(id), "an id free there is kept");
        }
        // Every project of the workspace there may use them, as the
        // workspace's; the project in Unassigned may not.
        *there.open_project.lock().unwrap() = Some("qa2".into());
        assert_eq!(
            opened(&there, &ids[0]),
            (
                "fixture-a-shared-pass".to_string(),
                Some("fixture-a-shared-enable".to_string())
            )
        );
        assert_eq!(
            opened(&there, &ids[1]),
            ("fixture-a-shared-community".to_string(), None)
        );
        assert!(super::ssh_credentials(&there, &ids[0]).is_ok());
        {
            // Sealed there under that workspace's own key, made there.
            let conn = there.db.lock().unwrap();
            assert!(crate::db::workspace_logins_under_the_vault_key(&conn)
                .unwrap()
                .is_empty());
            let keys: i64 = conn
                .query_row("SELECT count(*) FROM workspace_keys", [], |r| r.get(0))
                .unwrap();
            assert_eq!(keys, 1);
        }
        let listed = super::list(&there, Some("qa2".into())).unwrap();
        assert_eq!(listed.len(), 2);
        assert!(listed
            .iter()
            .all(|l| l.for_workspace && l.username == "reader" && l.detail == "sha|aes 256"));
        assert!(listed
            .iter()
            .any(|l| l.label == "A snmp" && l.kind == "snmp" && !l.has_second_secret));
        *there.open_project.lock().unwrap() = Some("qu".into());
        assert!(super::ssh_credentials(&there, &ids[0]).is_err());

        // A second import into the same workspace keeps the first, and adds
        // nothing beside it that could not be told from it.
        let again =
            super::import_workspace(&there, Some("qa1".into()), &out.contents, EXPORT_PASSPHRASE)
                .unwrap();
        assert_eq!((again.count, again.already), (0, 2));
        for id in &ids {
            assert_eq!(again.ids.get(id), Some(id));
        }
        assert_eq!(super::list(&there, Some("qa1".into())).unwrap().len(), 2);
    }

    /// The file holds the open project's workspace's logins and nothing of
    /// any project's own or of another workspace — and in the clear, not
    /// even the names of A's.
    #[test]
    fn a_workspace_export_holds_no_other_workspaces_or_projects_login() {
        let (state, _) = four_owners();
        let out = super::export_workspace(
            &state,
            Some("pa1".into()),
            VAULT_PASSPHRASE,
            EXPORT_PASSPHRASE,
        )
        .unwrap();
        for clear in ["fixture-", "CANARY-HOST-7", "A snmp", "reader", "sha|aes"]
            .iter()
            .chain(EVERY_OTHER.iter())
        {
            assert!(
                !out.contents.contains(clear),
                "{clear} is readable in the file"
            );
        }
        let text = corelens_discover::vault::open_under_passphrase(
            EXPORT_PASSPHRASE,
            &super::workspace_logins_file(&out.contents).unwrap(),
        )
        .unwrap();
        for other in EVERY_OTHER {
            assert!(!text.contains(other), "{other} is in the file");
        }
        for own in [
            "fixture-a-shared-pass",
            "fixture-a-shared-enable",
            "fixture-a-shared-community",
        ] {
            assert!(text.contains(own), "{own} is missing");
        }
        // From B, B's own shared login alone.
        *state.open_project.lock().unwrap() = Some("pb1".into());
        let b = super::export_workspace(
            &state,
            Some("pb1".into()),
            VAULT_PASSPHRASE,
            EXPORT_PASSPHRASE,
        )
        .unwrap();
        assert_eq!(b.count, 1);
        let text = corelens_discover::vault::open_under_passphrase(
            EXPORT_PASSPHRASE,
            &super::workspace_logins_file(&b.contents).unwrap(),
        )
        .unwrap();
        assert!(
            text.contains("fixture-b-shared-pass")
                && !text.contains("fixture-a-shared")
                && !text.contains("fixture-pb1-own-pass")
        );
    }

    /// Unassigned has no workspace's logins to export or to take in; a
    /// workspace with none says so; a locked vault and no project open are
    /// refused; an export passphrase is held to the vault's minimum.
    #[test]
    fn a_workspace_export_is_refused_where_there_is_nothing_to_take() {
        let (state, _) = four_owners();
        assert_eq!(
            super::export_workspace(
                &state,
                Some("pu".into()),
                VAULT_PASSPHRASE,
                EXPORT_PASSPHRASE
            )
            .unwrap_err(),
            super::NO_WORKSPACE
        );
        assert_eq!(
            super::export_workspace(&state, None, VAULT_PASSPHRASE, EXPORT_PASSPHRASE).unwrap_err(),
            super::NO_PROJECT_OPEN
        );
        assert!(
            super::export_workspace(&state, Some("pa1".into()), VAULT_PASSPHRASE, "short")
                .unwrap_err()
                .contains("at least")
        );
        let there = fresh_machine();
        assert_eq!(
            super::export_workspace(
                &there,
                Some("qa1".into()),
                "another machine's vault passphrase",
                EXPORT_PASSPHRASE
            )
            .unwrap_err(),
            super::NOTHING_TO_EXPORT
        );

        let out = super::export_workspace(
            &state,
            Some("pa1".into()),
            VAULT_PASSPHRASE,
            EXPORT_PASSPHRASE,
        )
        .unwrap();
        assert_eq!(
            super::import_workspace(&there, Some("qu".into()), &out.contents, EXPORT_PASSPHRASE)
                .unwrap_err(),
            super::NO_WORKSPACE
        );
        assert_eq!(
            super::import_workspace(&there, None, &out.contents, EXPORT_PASSPHRASE).unwrap_err(),
            super::NO_PROJECT_OPEN
        );
        *there.vault_key.lock().unwrap() = None;
        assert!(super::import_workspace(
            &there,
            Some("qa1".into()),
            &out.contents,
            EXPORT_PASSPHRASE
        )
        .unwrap_err()
        .contains("locked"));
        *state.vault_key.lock().unwrap() = None;
        assert!(super::export_workspace(
            &state,
            Some("pa1".into()),
            VAULT_PASSPHRASE,
            EXPORT_PASSPHRASE
        )
        .unwrap_err()
        .contains("locked"));
        assert_eq!(
            crate::db::count_credentials(&there.db.lock().unwrap()).unwrap(),
            0,
            "nothing was written"
        );
    }

    /// A wrong passphrase is refused, and so is this vault's own: the file
    /// opens with the passphrase it was exported under and no other.
    #[test]
    fn a_wrong_passphrase_imports_nothing() {
        let (state, _) = four_owners();
        let out = super::export_workspace(
            &state,
            Some("pa1".into()),
            VAULT_PASSPHRASE,
            EXPORT_PASSPHRASE,
        )
        .unwrap();
        let there = fresh_machine();
        for wrong in [
            "not the export passphrase",
            "fixture vault passphrase",
            "another machine's vault passphrase",
        ] {
            assert_eq!(
                super::import_workspace(&there, Some("qa1".into()), &out.contents, wrong)
                    .unwrap_err(),
                super::WRONG_EXPORT_PASSPHRASE
            );
        }
        assert_eq!(
            crate::db::count_credentials(&there.db.lock().unwrap()).unwrap(),
            0
        );
    }

    /// A file changed after it was written is refused whole: a byte of the
    /// sealed list, the nonce, the check or the salt, a part cut short or
    /// left out, or another file's sealed list put in its place.
    #[test]
    fn a_changed_file_imports_nothing() {
        use base64::Engine as _;
        let b64 = base64::engine::general_purpose::STANDARD;
        let (state, _) = four_owners();
        let out = super::export_workspace(
            &state,
            Some("pa1".into()),
            VAULT_PASSPHRASE,
            EXPORT_PASSPHRASE,
        )
        .unwrap();
        let other = {
            *state.open_project.lock().unwrap() = Some("pb1".into());
            super::export_workspace(
                &state,
                Some("pb1".into()),
                VAULT_PASSPHRASE,
                EXPORT_PASSPHRASE,
            )
            .unwrap()
        };
        let file: serde_json::Value = serde_json::from_str(&out.contents).unwrap();
        let flip = |part: &str, at: usize| {
            let mut f = file.clone();
            let mut bytes = b64.decode(f[part].as_str().unwrap()).unwrap();
            let i = at.min(bytes.len() - 1);
            bytes[i] ^= 0x01;
            f[part] = serde_json::Value::String(b64.encode(bytes));
            f.to_string()
        };
        let with = |part: &str, value: serde_json::Value| {
            let mut f = file.clone();
            f[part] = value;
            f.to_string()
        };
        let other_file: serde_json::Value = serde_json::from_str(&other.contents).unwrap();
        let there = fresh_machine();
        let cases = [
            (
                "a byte of the list",
                flip("sealed", 10),
                super::CHANGED_FILE,
            ),
            (
                "its last byte",
                flip("sealed", usize::MAX),
                super::CHANGED_FILE,
            ),
            ("the nonce", flip("nonce", 0), super::CHANGED_FILE),
            (
                "the check",
                flip("verifier", 30),
                super::WRONG_EXPORT_PASSPHRASE,
            ),
            ("the salt", flip("salt", 0), super::WRONG_EXPORT_PASSPHRASE),
            (
                "the list cut short",
                with("sealed", serde_json::Value::String(b64.encode([1u8, 2, 3]))),
                super::CHANGED_FILE,
            ),
            (
                "the check cut short",
                with(
                    "verifier",
                    serde_json::Value::String(b64.encode([1u8, 2, 3])),
                ),
                super::CHANGED_FILE,
            ),
            (
                "a part left out",
                with("nonce", serde_json::Value::Null),
                super::CHANGED_FILE,
            ),
            (
                "a part that is not base64",
                with(
                    "sealed",
                    serde_json::Value::String("not base64 at all!".into()),
                ),
                super::CHANGED_FILE,
            ),
            (
                "another file's list",
                with("sealed", other_file["sealed"].clone()),
                super::CHANGED_FILE,
            ),
            (
                "another kind of file",
                with(
                    "format",
                    serde_json::Value::String("corelens-project".into()),
                ),
                super::NOT_WORKSPACE_LOGINS,
            ),
            (
                "a newer version",
                with("version", serde_json::json!(2)),
                super::NEWER_WORKSPACE_LOGINS,
            ),
            (
                "no version",
                with("version", serde_json::Value::Null),
                super::CHANGED_FILE,
            ),
            (
                "not JSON",
                "{\"format\": ".to_string(),
                super::NOT_WORKSPACE_LOGINS,
            ),
        ];
        for (what, contents, why) in cases {
            assert_eq!(
                super::import_workspace(&there, Some("qa1".into()), &contents, EXPORT_PASSPHRASE)
                    .unwrap_err(),
                why,
                "{what}"
            );
        }
        assert_eq!(
            crate::db::count_credentials(&there.db.lock().unwrap()).unwrap(),
            0,
            "nothing was written"
        );
        // And the file as it was still imports.
        assert_eq!(
            super::import_workspace(&there, Some("qa1".into()), &out.contents, EXPORT_PASSPHRASE)
                .unwrap()
                .count,
            2
        );
    }

    /// The log says that logins went and came, how many, and nothing of
    /// them: no secret, no name, no user, no workspace, and nothing of an
    /// error. Checked with the two canaries: the secrets and secret shapes
    /// the scrubber knows, and a device's name seeded into a login's.
    #[test]
    fn no_secret_or_name_of_a_login_reaches_the_log() {
        let _turn = crate::applog::tests::TURN
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let tmp = tempfile::tempdir().unwrap();
        crate::applog::tests::into(tmp.path());
        let (state, _) = four_owners();
        super::save(
            &state,
            Some("pa1".into()),
            named(
                "192.0.2.77 edge",
                "api",
                "sk-ant-api03-FIXTUREfixtureFIXTUREfixture",
                None,
                Some(true),
            ),
        )
        .unwrap();
        super::save(&state, Some("pa1".into()), named("priv", "ssh", "-----BEGIN RSA PRIVATE KEY-----\nMIIfixturefixturefixture\n-----END RSA PRIVATE KEY-----", Some("$9$fixturefixturefixture"), Some(true))).unwrap();
        let file = tmp.path().join("192.0.2.77 edge logins.json");
        let token = state.export_targets.keep(file.clone());
        assert_eq!(
            super::export_workspace_to(
                &state,
                Some("pa1".into()),
                VAULT_PASSPHRASE,
                EXPORT_PASSPHRASE,
                &token
            )
            .unwrap(),
            4
        );
        let contents = std::fs::read_to_string(&file).unwrap();
        let there = fresh_machine();
        super::import_workspace(
            &there,
            Some("qa1".into()),
            &contents,
            "a wrong passphrase here",
        )
        .unwrap_err();
        super::import_workspace(&there, Some("qa1".into()), &contents, EXPORT_PASSPHRASE).unwrap();
        let all = crate::applog::tests::everything_written(tmp.path());
        let ours: Vec<&str> = all.lines().filter(|l| l.contains(" [vault] ")).collect();
        assert!(ours.iter().any(|l| l.ends_with("exported 4 logins kept for a workspace to a file, sealed under an export passphrase")), "{all}");
        assert!(
            ours.iter()
                .any(|l| l.ends_with("imported 4 logins into a workspace from an export")),
            "{all}"
        );
        // The log is the whole test process's, so another test may write
        // a line of its own meanwhile: these secrets are this test's alone.
        for s in [
            "fixture-a-shared",
            "fixture-pa1-own",
            "fixture-b-shared",
            "fixture-pb1-own",
            "sk-ant-api03-FIXTUREfixture",
            "MIIfixturefixture",
            "$9$fixturefixture",
            EXPORT_PASSPHRASE,
            "a wrong passphrase here",
        ] {
            assert!(!all.contains(s), "{s} reached the log: {all}");
        }
        for s in [
            "fixture",
            "sk-ant",
            "MII",
            "$9$",
            "CANARY",
            "192.0.2.77",
            "reader",
            "Customer A",
            "edge",
            "snmp",
            "passphrase here",
        ] {
            assert!(
                ours.iter().all(|l| !l.contains(s)),
                "{s} reached the log: {ours:?}"
            );
        }
    }

    /// Sealing the logins is not exporting them: the log says they were
    /// exported only once the file is written where the save dialog
    /// pointed. Sealed and never written, as when the dialog is cancelled
    /// or the write fails, nothing is said to have gone.
    #[test]
    fn the_log_says_exported_only_once_the_file_is_written() {
        let _turn = crate::applog::tests::TURN
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let tmp = tempfile::tempdir().unwrap();
        crate::applog::tests::into(tmp.path());
        let (state, _) = four_owners();
        let exported = |all: &str| {
            all.lines()
                .filter(|l| l.contains(" [vault] ") && l.contains("exported"))
                .count()
        };
        let before = exported(&crate::applog::tests::everything_written(tmp.path()));
        super::export_workspace(
            &state,
            Some("pa1".into()),
            VAULT_PASSPHRASE,
            EXPORT_PASSPHRASE,
        )
        .unwrap();
        assert_eq!(
            exported(&crate::applog::tests::everything_written(tmp.path())),
            before,
            "sealed, not yet written: nothing went"
        );

        // A token no dialog gave writes nothing and logs nothing.
        assert!(super::export_workspace_to(
            &state,
            Some("pa1".into()),
            VAULT_PASSPHRASE,
            EXPORT_PASSPHRASE,
            "no dialog gave this"
        )
        .is_err());
        assert_eq!(
            exported(&crate::applog::tests::everything_written(tmp.path())),
            before
        );
        // A write that fails logs nothing either.
        let token = state
            .export_targets
            .keep(tmp.path().join("no such folder").join("logins.json"));
        assert!(super::export_workspace_to(
            &state,
            Some("pa1".into()),
            VAULT_PASSPHRASE,
            EXPORT_PASSPHRASE,
            &token
        )
        .is_err());
        assert_eq!(
            exported(&crate::applog::tests::everything_written(tmp.path())),
            before
        );

        let file = tmp.path().join("logins.json");
        let token = state.export_targets.keep(file.clone());
        assert_eq!(
            super::export_workspace_to(
                &state,
                Some("pa1".into()),
                VAULT_PASSPHRASE,
                EXPORT_PASSPHRASE,
                &token
            )
            .unwrap(),
            2
        );
        let all = crate::applog::tests::everything_written(tmp.path());
        assert_eq!(exported(&all), before + 1, "{all}");
        assert!(all.lines().any(|l| l.ends_with("exported 2 logins kept for a workspace to a file, sealed under an export passphrase")), "{all}");
        // What was written is the sealed file, which opens elsewhere.
        let written = std::fs::read_to_string(&file).unwrap();
        assert_eq!(
            super::import_workspace(
                &fresh_machine(),
                Some("qa1".into()),
                &written,
                EXPORT_PASSPHRASE
            )
            .unwrap()
            .count,
            2
        );
        // The token is spent by the write.
        assert!(super::export_workspace_to(
            &state,
            Some("pa1".into()),
            VAULT_PASSPHRASE,
            EXPORT_PASSPHRASE,
            &token
        )
        .is_err());
    }

    /// The vault being open is not enough to export a workspace's logins:
    /// a key kept in the keychain opens it with nobody typing anything, and
    /// the export opens every secret and seals it under a passphrase the
    /// caller chooses. This vault's passphrase is asked again; any other
    /// opens nothing, writes nothing and leaves the dialog's token for a
    /// second try.
    #[test]
    fn a_workspaces_logins_are_exported_only_with_this_vaults_passphrase() {
        // The export writes a line to the process's log, which a test that
        // counts that log's lines has pointed at a file of its own: it waits
        // its turn rather than add a line to theirs.
        let _turn = crate::applog::tests::TURN
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let (state, _) = four_owners();
        for wrong in [
            "",
            "a wrong vault passphrase",
            EXPORT_PASSPHRASE,
            "another machine's vault passphrase",
        ] {
            assert_eq!(
                super::export_workspace(&state, Some("pa1".into()), wrong, EXPORT_PASSPHRASE)
                    .unwrap_err(),
                super::WRONG_VAULT_PASSPHRASE,
                "{wrong:?}"
            );
        }
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("logins.json");
        let token = state.export_targets.keep(file.clone());
        assert_eq!(
            super::export_workspace_to(
                &state,
                Some("pa1".into()),
                "a wrong vault passphrase",
                EXPORT_PASSPHRASE,
                &token
            )
            .unwrap_err(),
            super::WRONG_VAULT_PASSPHRASE
        );
        assert!(!file.exists(), "nothing is written");
        assert_eq!(
            super::export_workspace_to(
                &state,
                Some("pa1".into()),
                VAULT_PASSPHRASE,
                EXPORT_PASSPHRASE,
                &token
            )
            .unwrap(),
            2,
            "the token is still good"
        );
        // The command asks for it by name.
        let code = include_str!("vault_commands.rs")
            .split("#[cfg(test)]")
            .next()
            .unwrap();
        // Read without whitespace: rustfmt puts each parameter on a line
        // of its own.
        let squeezed = |s: &str| s.split_whitespace().collect::<String>();
        assert!(squeezed(code).contains(&squeezed(
            "pub fn export_workspace_vault(state: State<'_, AppState>, vault_passphrase: String,"
        )));
    }

    /// The count of a workspace's logins is only a number, and is answered
    /// while the app is read-only, with no licence asked.
    #[test]
    fn a_workspaces_login_count_is_a_number_and_asks_no_licence() {
        let state = crate::mcp::roundtrip::app_state_as("SW1", true);
        let w = crate::workspaces::create(&state.db.lock().unwrap(), "Customer A")
            .unwrap()
            .id;
        assert_eq!(super::login_count(&state, &w).unwrap(), 0);
        crate::db::save_credential_of(
            &state.db.lock().unwrap(),
            &crate::db::LoginOwner::Workspace(w.clone()),
            &crate::db::StoredCredential {
                id: "x".into(),
                label: "a label".into(),
                kind: "ssh".into(),
                username: "reader".into(),
                secret: (vec![1], vec![2]),
                extra: None,
                detail: String::new(),
                workspace_key: None,
            },
            1,
        )
        .unwrap();
        assert_eq!(super::login_count(&state, &w).unwrap(), 1);
        assert_eq!(
            super::login_count(&state, crate::workspaces::UNASSIGNED).unwrap(),
            0
        );
        let source = crate::source_scan::text(include_str!("vault_commands.rs"));
        let code = source.split("#[cfg(test)]").next().unwrap();
        let at = code.find("fn login_count(").unwrap();
        assert!(!code[at..at + code[at..].find("\n}\n").unwrap()].contains("licence"));
        let at = code.find("pub fn workspace_login_count(").unwrap();
        assert!(!code[at..at + code[at..].find("\n}\n").unwrap()].contains("licence"));
    }

    /// Exporting a workspace's logins asks the licence before the
    /// passphrase is checked, like every export; bringing them in reaches no
    /// device and does not ask.
    #[test]
    fn a_workspaces_logins_come_in_while_read_only_and_do_not_go_out() {
        let source = crate::source_scan::text(include_str!("vault_commands.rs"));
        let code = source.split("#[cfg(test)]").next().unwrap();
        let body = |f: &str| {
            let at = code.find(f).unwrap_or_else(|| panic!("{f} is missing"));
            &code[at..at + code[at..].find("\n}\n").unwrap()]
        };
        let out = body("fn export_workspace_vault(");
        let gate = out.find("licence::permit(").expect("the export is gated");
        assert!(gate < out.find("export_workspace_to(").unwrap());
        for f in ["fn import_workspace_vault(", "fn import_workspace("] {
            assert!(!body(f).contains("licence"), "{f} asks the licence");
        }
    }
}

#[cfg(test)]
mod workspace_key_tests {
    //! A key per workspace under the one passphrase: logins sealed under
    //! their workspace's key, an older vault sealed again at unlock without
    //! losing anything to a crash part-way, and a deleted workspace's key
    //! gone from the database file and its write-ahead log.

    use crate::commands::AppState;
    use crate::db;
    use corelens_discover::vault::{self, SealedSecret, VaultKey};
    use std::sync::{Arc, Mutex};

    const PASSPHRASE: &str = "fixture vault passphrase";
    const A_SECRET: &str = "fixture-ws-a-secret-0101";
    const A_ENABLE: &str = "fixture-ws-a-enable-0102";
    const A_SECOND: &str = "fixture-ws-a-secret-0103";
    const B_SECRET: &str = "fixture-ws-b-secret-0201";
    const OWN_SECRET: &str = "fixture-project-own-0301";

    fn state_over(conn: rusqlite::Connection, key: Option<VaultKey>, open: &str) -> AppState {
        let (engine, _rx) = corelens_probe::Engine::new(4);
        AppState {
            engine,
            db: Mutex::new(conn),
            session_id: Mutex::new(None),
            project_id: Mutex::new(None),
            jobs: Arc::new(crate::jobs::Jobs::default()),
            vault_key: Mutex::new(key),
            limiter: crate::ratelimit::RateLimiter::default(),
            sessions: Arc::new(crate::terminal::Sessions::default()),
            export_targets: crate::commands::ExportTargets::default(),
            open_project: Mutex::new(Some(open.to_string())),
            open_workspace: Mutex::new(None),
            ledger_keys: crate::mcp::ledger_sign::SigningKeys::in_memory(),
            licence: Arc::new(crate::licence::Licensing::permitting()),
            drafts: Default::default(),
        }
    }

    /// Workspaces A and B, projects pa (in A), pb (in B) and pu (in
    /// Unassigned), and a vault: (vault key, A's id, B's id).
    fn customers(conn: &rusqlite::Connection) -> (VaultKey, String, String) {
        let (header, key) = vault::create(PASSPHRASE).unwrap();
        db::create_vault(conn, &header.salt, &header.verifier, 1).unwrap();
        let a = crate::workspaces::create(conn, "Customer A").unwrap().id;
        let b = crate::workspaces::create(conn, "Customer B").unwrap().id;
        for (p, w) in [("pa", Some(&a)), ("pb", Some(&b)), ("pu", None)] {
            let pkg: db::ProjectPackage = serde_json::from_value(serde_json::json!({
                "meta": { "id": p, "name": p, "customer": "", "created_at": 1, "updated_at": 1 },
                "document_version": 1,
                "document": {}
            }))
            .unwrap();
            db::save_project_into(conn, &pkg, None, w.map(String::as_str)).unwrap();
        }
        (key, a, b)
    }

    fn typed(
        label: &str,
        secret: &str,
        enable: Option<&str>,
        for_workspace: bool,
    ) -> super::SaveCredential {
        super::SaveCredential {
            id: Some(format!("id-{label}")),
            label: label.into(),
            kind: "api".into(),
            username: format!("user-{label}"),
            secret: secret.into(),
            second_secret: enable.map(str::to_string),
            detail: None,
            for_workspace: Some(for_workspace),
        }
    }

    /// A login as a vault from before keys per workspace kept it: sealed
    /// under the vault's key, whoever's it is.
    fn legacy(
        conn: &rusqlite::Connection,
        key: &VaultKey,
        owner: db::LoginOwner,
        id: &str,
        secret: &str,
        enable: Option<&str>,
    ) {
        let s = vault::seal(key, secret).unwrap();
        let extra = enable.map(|e| {
            let e = vault::seal(key, e).unwrap();
            (e.nonce, e.ciphertext)
        });
        let login = db::StoredCredential {
            id: id.into(),
            label: id.into(),
            kind: "api".into(),
            username: format!("user-{id}"),
            secret: (s.nonce, s.ciphertext),
            extra,
            detail: String::new(),
            workspace_key: None,
        };
        db::save_credential_of(conn, &owner, &login, 1).unwrap();
    }

    fn row(conn: &rusqlite::Connection, owner: &db::LoginOwner, id: &str) -> db::StoredCredential {
        db::credential_of(conn, owner, id)
            .unwrap()
            .unwrap_or_else(|| panic!("{id} is gone"))
    }

    fn opens(key: &VaultKey, parts: &(Vec<u8>, Vec<u8>)) -> Option<String> {
        vault::open(
            key,
            &SealedSecret {
                nonce: parts.0.clone(),
                ciphertext: parts.1.clone(),
            },
        )
        .ok()
    }

    /// The secret a login gives where it is used, through the opener an
    /// API collector uses: the logins here are API logins so that the
    /// secret can be compared.
    fn used(state: &AppState, id: &str) -> String {
        super::api_credentials(state, id).unwrap().secret
    }

    fn keys_kept(conn: &rusqlite::Connection) -> i64 {
        conn.query_row("SELECT count(*) FROM workspace_keys", [], |r| r.get(0))
            .unwrap()
    }

    /// Each use of a workspace's login is a record in the chain of the
    /// project whose run sent it, whichever project is open by the time it
    /// is sent: another workspace's project (where the login is not
    /// reachable), or another project of the same workspace.
    #[test]
    fn a_workspace_logins_use_is_recorded_in_the_runs_project_whatever_is_open() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        db::migrate_for_tests(&conn);
        let (key, a, _) = customers(&conn);
        let pkg: db::ProjectPackage = serde_json::from_value(serde_json::json!({
            "meta": { "id": "pa2", "name": "pa2", "customer": "", "created_at": 1, "updated_at": 1 },
            "document_version": 1,
            "document": {}
        }))
        .unwrap();
        db::save_project_into(&conn, &pkg, None, Some(&a)).unwrap();
        let state = state_over(conn, Some(key), "pa");
        super::save(
            &state,
            Some("pa".into()),
            typed("a-shared", A_SECRET, None, true),
        )
        .unwrap();
        let uses = |project: &str| {
            let conn = state.db.lock().unwrap();
            crate::mcp::ledger::records(&conn, &crate::mcp::ledger::project_chain(project))
                .unwrap()
                .into_iter()
                .filter(|r| r.1 == crate::device_ledger::CREDENTIAL_USED)
                .count()
        };
        super::note_use(&state, Some("pa"), "id-a-shared", "Crawl", "192.0.2.7");
        *state.open_project.lock().unwrap() = Some("pb".into());
        super::note_use(&state, Some("pa"), "id-a-shared", "Crawl", "192.0.2.8");
        *state.open_project.lock().unwrap() = Some("pa2".into());
        super::note_use(&state, Some("pa"), "id-a-shared", "Crawl", "192.0.2.9");
        assert_eq!(uses("pa"), 3, "every use is in the run's project's chain");
        assert_eq!(
            (uses("pb"), uses("pa2")),
            (0, 0),
            "and none in the project open meanwhile"
        );
        let conn = state.db.lock().unwrap();
        assert_eq!(
            db::list_credential_use(&conn, "pa", None, 10)
                .unwrap()
                .len(),
            3
        );
        assert!(db::list_credential_use(&conn, "pa2", None, 10)
            .unwrap()
            .is_empty());
    }

    /// A workspace's login used while a project of another workspace is
    /// open (a credential test, a gateway read, a check: uses noted for the
    /// project open now) was logged nowhere. It is in its workspace's log,
    /// with its label and no secret, and never in the open project's or the
    /// other workspace's. A use from a project of the workspace is in that
    /// project's log and in the workspace's.
    #[test]
    fn a_workspace_logins_use_while_another_workspace_is_open_is_in_its_workspaces_log() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        db::migrate_for_tests(&conn);
        let (key, a, b) = customers(&conn);
        let state = state_over(conn, Some(key), "pa");
        super::save(
            &state,
            Some("pa".into()),
            typed("a-shared", A_SECRET, Some(A_ENABLE), true),
        )
        .unwrap();
        *state.open_project.lock().unwrap() = Some("pb".into());
        super::note_use(&state, None, "id-a-shared", "Credential test", "192.0.2.20");
        {
            let conn = state.db.lock().unwrap();
            assert!(
                db::list_credential_use(&conn, "pb", None, 10)
                    .unwrap()
                    .is_empty(),
                "nothing of A's is in B's project's log"
            );
            assert!(
                db::list_workspace_credential_use(&conn, &b, None, 10)
                    .unwrap()
                    .is_empty(),
                "nor in B's workspace log"
            );
            let rows = db::list_workspace_credential_use(&conn, &a, None, 10).unwrap();
            assert_eq!(rows.len(), 1, "the use is in its workspace's log");
            assert_eq!(
                (rows[0].label.as_str(), rows[0].target.as_str()),
                ("a-shared", "192.0.2.20")
            );
        }
        *state.open_project.lock().unwrap() = Some("pa".into());
        super::note_use(&state, None, "id-a-shared", "Credential test", "192.0.2.21");
        super::note_use(&state, Some("pa"), "id-a-shared", "Crawl", "192.0.2.22");
        let conn = state.db.lock().unwrap();
        assert_eq!(
            db::list_credential_use(&conn, "pa", None, 10)
                .unwrap()
                .len(),
            2,
            "a use in pa is in pa's log"
        );
        let rows = db::list_workspace_credential_use(&conn, &a, None, 10).unwrap();
        assert_eq!(
            rows.len(),
            3,
            "and in the workspace's, with the one from no project"
        );
        assert_eq!(
            db::list_workspace_credential_use(&conn, &a, Some("id-a-shared"), 10)
                .unwrap()
                .len(),
            3
        );
        let text = serde_json::to_string(&rows).unwrap();
        assert!(
            !text.contains(A_SECRET) && !text.contains(A_ENABLE),
            "no secret in the log: {text}"
        );
    }

    /// The use log read and exported by workspace: the open project's
    /// workspace's logins, from each of its projects and from none, never
    /// a project's own login and never another workspace's. A project in
    /// Unassigned has no workspace log. Clearing it, or deleting the
    /// workspace, takes its lines away.
    #[test]
    fn the_use_log_is_read_exported_and_cleared_by_workspace() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        db::migrate_for_tests(&conn);
        let (key, a, _b) = customers(&conn);
        let state = state_over(conn, Some(key), "pa");
        super::save(
            &state,
            Some("pa".into()),
            typed("a-shared", A_SECRET, None, true),
        )
        .unwrap();
        super::save(
            &state,
            Some("pa".into()),
            typed("a-own", OWN_SECRET, None, false),
        )
        .unwrap();
        super::save(
            &state,
            Some("pb".into()),
            typed("b-shared", B_SECRET, None, true),
        )
        .unwrap();
        super::note_use(&state, Some("pa"), "id-a-shared", "Crawl", "192.0.2.30");
        super::note_use(&state, Some("pa"), "id-a-own", "Crawl", "192.0.2.31");
        super::note_use(&state, Some("pb"), "id-b-shared", "Crawl", "192.0.2.32");
        *state.open_project.lock().unwrap() = Some("pu".into());
        super::note_use(&state, None, "id-a-shared", "Credential test", "192.0.2.33");
        *state.open_project.lock().unwrap() = Some("pa".into());

        let targets = |rows: Vec<db::CredentialUseRow>| {
            let mut t: Vec<String> = rows.into_iter().map(|r| r.target).collect();
            t.sort();
            t
        };
        assert_eq!(
            targets(
                super::use_rows(
                    &state,
                    crate::commands::open_project(&state),
                    None,
                    None,
                    None
                )
                .unwrap()
            ),
            ["192.0.2.30", "192.0.2.31"],
            "the project's own log"
        );
        assert_eq!(
            targets(
                super::use_rows(
                    &state,
                    crate::commands::open_project(&state),
                    None,
                    None,
                    Some(true)
                )
                .unwrap()
            ),
            ["192.0.2.30", "192.0.2.33"],
            "the workspace's"
        );
        assert!(
            super::use_rows(
                &state,
                crate::commands::open_project(&state),
                Some("id-a-own".into()),
                None,
                Some(true)
            )
            .unwrap()
            .is_empty(),
            "a project's own login is not the workspace's"
        );
        let csv = super::export_use(
            &state,
            crate::commands::open_project(&state),
            "csv",
            Some(true),
        )
        .unwrap();
        assert!(
            csv.contains("192.0.2.30")
                && csv.contains("192.0.2.33")
                && !csv.contains("192.0.2.31")
                && !csv.contains("192.0.2.32"),
            "{csv}"
        );
        let json = super::export_use(
            &state,
            crate::commands::open_project(&state),
            "json",
            Some(true),
        )
        .unwrap();
        let lines: Vec<serde_json::Value> = serde_json::from_str(&json).unwrap();
        assert_eq!(lines.len(), 2);
        assert!(lines.iter().all(|l| l["label"] == "a-shared"));
        for secret in [A_SECRET, B_SECRET, OWN_SECRET] {
            assert!(
                !csv.contains(secret) && !json.contains(secret),
                "no secret in an export"
            );
        }
        let project_csv =
            super::export_use(&state, crate::commands::open_project(&state), "csv", None).unwrap();
        assert!(
            !project_csv.contains("192.0.2.33"),
            "a use in no project is not in a project's export"
        );

        *state.open_project.lock().unwrap() = Some("pu".into());
        assert!(
            super::use_rows(
                &state,
                crate::commands::open_project(&state),
                None,
                None,
                Some(true)
            )
            .unwrap()
            .is_empty(),
            "Unassigned keeps no workspace log"
        );
        assert!(super::export_use(
            &state,
            crate::commands::open_project(&state),
            "csv",
            Some(true)
        )
        .is_err());

        {
            let conn = state.db.lock().unwrap();
            assert_eq!(db::clear_workspace_credential_use(&conn, &a).unwrap(), 2);
            assert!(db::list_workspace_credential_use(&conn, &a, None, 10)
                .unwrap()
                .is_empty());
            assert_eq!(
                db::list_credential_use(&conn, "pa", None, 10)
                    .unwrap()
                    .len(),
                1,
                "the project's own login's line stays"
            );
        }
        super::note_use(&state, Some("pb"), "id-b-shared", "Crawl", "192.0.2.34");
        let data = std::env::temp_dir().join(format!("cl-use-log-{}", std::process::id()));
        let conn = state.db.lock().unwrap();
        let b = db::login_workspace(&conn, "pb").unwrap().unwrap();
        assert_eq!(
            db::list_workspace_credential_use(&conn, &b, None, 10)
                .unwrap()
                .len(),
            2
        );
        crate::workspaces::delete(&conn, &data, &b).unwrap();
        assert!(
            db::list_workspace_credential_use(&conn, &b, None, 10)
                .unwrap()
                .is_empty(),
            "a deleted workspace's lines go with it"
        );
    }

    /// A project moved to another workspace takes its log with it: the
    /// lines of its uses of its old workspace's login are its own history,
    /// so clearing the old workspace's log from one of its projects leaves
    /// them, and that log no longer lists them. Deleting the old workspace
    /// still takes every line of its logins.
    #[test]
    fn clearing_a_workspaces_log_leaves_a_project_that_moved_out() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        db::migrate_for_tests(&conn);
        let (key, a, b) = customers(&conn);
        let pkg: db::ProjectPackage = serde_json::from_value(serde_json::json!({
            "meta": { "id": "pa2", "name": "pa2", "customer": "", "created_at": 1, "updated_at": 1 },
            "document_version": 1,
            "document": {}
        }))
        .unwrap();
        db::save_project_into(&conn, &pkg, None, Some(&a)).unwrap();
        let state = state_over(conn, Some(key), "pa");
        super::save(
            &state,
            Some("pa".into()),
            typed("a-shared", A_SECRET, None, true),
        )
        .unwrap();
        super::note_use(&state, Some("pa"), "id-a-shared", "Crawl", "192.0.2.50");
        super::note_use(&state, Some("pa2"), "id-a-shared", "Crawl", "192.0.2.51");
        {
            let conn = state.db.lock().unwrap();
            crate::workspaces::move_project(&conn, "pa2", &b).unwrap();
            let listed: Vec<String> = db::list_workspace_credential_use(&conn, &a, None, 10)
                .unwrap()
                .into_iter()
                .map(|r| r.target)
                .collect();
            assert_eq!(
                listed,
                ["192.0.2.50"],
                "A's log no longer lists a project now in B"
            );
            db::clear_workspace_credential_use(&conn, &a).unwrap();
            assert!(db::list_workspace_credential_use(&conn, &a, None, 10)
                .unwrap()
                .is_empty());
            assert!(
                db::list_credential_use(&conn, "pa", None, 10)
                    .unwrap()
                    .is_empty(),
                "A's own project's line is cleared"
            );
            assert_eq!(
                db::list_credential_use(&conn, "pa2", None, 10)
                    .unwrap()
                    .len(),
                1,
                "the moved project's own log keeps its line"
            );
        }
        let data = std::env::temp_dir().join(format!("cl-use-log-moved-{}", std::process::id()));
        let conn = state.db.lock().unwrap();
        crate::workspaces::delete(&conn, &data, &a).unwrap();
        let left: i64 = conn
            .query_row(
                "SELECT count(*) FROM credential_use WHERE workspace_id = ?1",
                [&a],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(left, 0, "deleting A takes every line of its logins");
    }

    /// A workspace's login used where none of its projects is open is
    /// recorded in the application's chain, naming the workspace. Deleting
    /// the workspace erases those bodies too: the device it was used on and
    /// the login's label do not outlive the customer's workspace, while the
    /// chain keeps only numbers, hashes and the reason, and still verifies.
    #[test]
    fn deleting_a_workspace_erases_its_logins_uses_from_the_applications_chain() {
        use crate::mcp::ledger::{self, APP_CHAIN};
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        db::migrate_for_tests(&conn);
        let (key, a, _b) = customers(&conn);
        let state = state_over(conn, Some(key), "pa");
        super::save(
            &state,
            Some("pa".into()),
            typed("a-shared", A_SECRET, None, true),
        )
        .unwrap();
        *state.open_project.lock().unwrap() = Some("pb".into());
        super::note_use(
            &state,
            None,
            "id-a-shared",
            "Crawl",
            "SW-A-EDGE (192.0.2.40)",
        );
        // A use from B's own project stays where it is.
        super::save(
            &state,
            Some("pb".into()),
            typed("b-shared", B_SECRET, None, true),
        )
        .unwrap();
        *state.open_project.lock().unwrap() = Some("pa".into());
        super::note_use(
            &state,
            None,
            "id-b-shared",
            "Crawl",
            "SW-B-EDGE (192.0.2.41)",
        );
        *state.open_project.lock().unwrap() = Some("pb".into());
        let app_text = |state: &AppState| {
            let conn = state.db.lock().unwrap();
            ledger::records(&conn, APP_CHAIN)
                .unwrap()
                .into_iter()
                .map(|r| r.3.to_string())
                .collect::<Vec<_>>()
                .join("\n")
        };
        let before = app_text(&state);
        assert!(
            before.contains("SW-A-EDGE") && before.contains(&a),
            "the use is recorded in the application's chain: {before}"
        );
        let data = std::env::temp_dir().join(format!("cl-ws-app-chain-{}", std::process::id()));
        {
            let conn = state.db.lock().unwrap();
            crate::workspaces::delete(&conn, &data, &a).unwrap();
        }
        let conn = state.db.lock().unwrap();
        let bodies: Vec<String> = {
            let mut q = conn.prepare("SELECT body FROM ledger_body").unwrap();
            let rows: Vec<String> = q
                .query_map([], |r| r.get(0))
                .unwrap()
                .map(Result::unwrap)
                .collect();
            rows
        };
        let all = bodies.join("\n");
        assert!(
            !all.contains("SW-A-EDGE") && !all.contains("192.0.2.40") && !all.contains("a-shared"),
            "a deleted workspace's login use outlived it: {all}"
        );
        assert!(
            all.contains("SW-B-EDGE"),
            "another workspace's use stays: {all}"
        );
        assert!(
            ledger::verify(&conn, APP_CHAIN).unwrap().ok(),
            "the application's chain still verifies"
        );
    }

    /// A workspace's login is sealed under a key of the workspace's own,
    /// which the vault's key does not open and another workspace's does
    /// not either; a project's own login stays under the vault's key. Each
    /// still opens where it is used, and redaction knows every one.
    #[test]
    fn a_workspace_login_is_sealed_under_its_workspaces_own_key() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        db::migrate_for_tests(&conn);
        let (key, a, b) = customers(&conn);
        let state = state_over(conn, Some(key.clone()), "pa");
        super::save(
            &state,
            Some("pa".into()),
            typed("a-shared", A_SECRET, Some(A_ENABLE), true),
        )
        .unwrap();
        super::save(
            &state,
            Some("pa".into()),
            typed("a-own", OWN_SECRET, None, false),
        )
        .unwrap();
        super::save(
            &state,
            Some("pb".into()),
            typed("b-shared", B_SECRET, None, true),
        )
        .unwrap();
        // Unassigned holds no workspace's login, and has no key.
        assert!(super::save(
            &state,
            Some("pu".into()),
            typed("u", "fixture-u-0401", None, true)
        )
        .is_err());

        let conn = state.db.lock().unwrap();
        assert_eq!(
            keys_kept(&conn),
            2,
            "one key for each workspace that keeps a login"
        );
        let shared = row(&conn, &db::LoginOwner::Workspace(a.clone()), "id-a-shared");
        assert_eq!(shared.workspace_key.as_deref(), Some(a.as_str()));
        assert_eq!(
            opens(&key, &shared.secret),
            None,
            "the vault's key does not open a workspace's login"
        );
        assert_eq!(opens(&key, shared.extra.as_ref().unwrap()), None);
        let a_key = super::login_key(&conn, &key, &shared).unwrap();
        assert_eq!(opens(&a_key, &shared.secret).as_deref(), Some(A_SECRET));
        let theirs = row(&conn, &db::LoginOwner::Workspace(b.clone()), "id-b-shared");
        assert_eq!(
            opens(&a_key, &theirs.secret),
            None,
            "A's key does not open B's"
        );
        let own = row(&conn, &db::LoginOwner::Project("pa".into()), "id-a-own");
        assert_eq!(own.workspace_key, None);
        assert_eq!(opens(&key, &own.secret).as_deref(), Some(OWN_SECRET));
        // A login is never written under another workspace's key.
        let mut stolen = theirs;
        stolen.id = "moved".into();
        assert!(
            db::save_credential_of(&conn, &db::LoginOwner::Workspace(a.clone()), &stolen, 2)
                .is_err()
        );
        drop(conn);

        assert_eq!(used(&state, "id-a-shared"), A_SECRET);
        assert!(
            super::api_credentials(&state, "id-b-shared").is_err(),
            "B's is not A's project's to use"
        );

        // Redaction knows every workspace's, whichever project is open, or none.
        for open in [Some("pa"), Some("pb"), None] {
            *state.open_project.lock().unwrap() = open.map(str::to_string);
            let known: Vec<String> = crate::mcp::vault_secrets(&state)
                .values()
                .map(|v| v.to_string())
                .collect();
            for s in [A_SECRET, A_ENABLE, B_SECRET, OWN_SECRET] {
                assert!(
                    known.iter().any(|k| k == s),
                    "{s} is not known to redaction with {open:?} open"
                );
            }
        }
    }

    /// An older vault: every login sealed under the vault's key, the
    /// database at the schema before this one. The upgrade changes no
    /// sealed byte; the first unlock seals each workspace's logins again
    /// under its workspace's key, and every login still opens. A second
    /// unlock has nothing left to do.
    #[test]
    fn a_vault_from_before_is_sealed_again_at_unlock_and_every_login_still_opens() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        db::migrate_for_tests(&conn);
        let (key, a, b) = customers(&conn);
        // Back to the shape of the schema before: no keys, no column.
        conn.execute_batch(
            "DROP TABLE workspace_keys;
             CREATE TABLE credentials_before (
                id TEXT NOT NULL, label TEXT NOT NULL, kind TEXT NOT NULL, username TEXT NOT NULL,
                secret_nonce BLOB NOT NULL, secret_cipher BLOB NOT NULL, extra_nonce BLOB, extra_cipher BLOB,
                detail TEXT NOT NULL DEFAULT '', created_ms INTEGER NOT NULL,
                project_id TEXT NOT NULL DEFAULT '', workspace_id TEXT NOT NULL DEFAULT '',
                PRIMARY KEY (project_id, workspace_id, id),
                CHECK ((project_id = '' OR workspace_id = '') AND workspace_id <> 'unassigned'));
             DROP TABLE credentials;
             ALTER TABLE credentials_before RENAME TO credentials;
             UPDATE schema_info SET version = 28;",
        )
        .unwrap();
        let put = |owner: (&str, &str), id: &str, secret: &str, enable: Option<&str>| {
            let s = vault::seal(&key, secret).unwrap();
            let e = enable.map(|e| vault::seal(&key, e).unwrap());
            conn.execute(
                "INSERT INTO credentials (id, label, kind, username, secret_nonce, secret_cipher, extra_nonce, extra_cipher, detail, created_ms, project_id, workspace_id)
                 VALUES (?1, ?1, 'api', 'reader', ?2, ?3, ?4, ?5, '', 1, ?6, ?7)",
                rusqlite::params![id, s.nonce, s.ciphertext, e.as_ref().map(|e| &e.nonce), e.as_ref().map(|e| &e.ciphertext), owner.0, owner.1],
            )
            .unwrap();
        };
        put(("", &a), "a-1", A_SECRET, Some(A_ENABLE));
        put(("", &a), "a-2", A_SECOND, None);
        put(("", &b), "b-1", B_SECRET, None);
        put(("pa", ""), "own", OWN_SECRET, None);
        let bytes = |c: &rusqlite::Connection| -> Vec<(String, Vec<u8>, Option<Vec<u8>>)> {
            c.prepare("SELECT id, secret_cipher, extra_cipher FROM credentials ORDER BY id")
                .unwrap()
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
                .unwrap()
                .map(Result::unwrap)
                .collect()
        };
        let before = bytes(&conn);

        db::migrate_for_tests(&conn);
        let version: i64 = conn
            .query_row("SELECT version FROM schema_info", [], |r| r.get(0))
            .unwrap();
        assert_eq!(version, db::SCHEMA_VERSION);
        assert_eq!(bytes(&conn), before, "the upgrade changes no sealed byte");
        assert_eq!(
            keys_kept(&conn),
            0,
            "no key is made before the vault is open"
        );
        assert!(
            db::workspace_logins_under_the_vault_key(&conn)
                .unwrap()
                .len()
                == 3
        );

        // The vault as the app finds it at start: locked.
        let state = state_over(conn, None, "pa");
        super::unlock(&state, PASSPHRASE).unwrap();
        {
            let conn = state.db.lock().unwrap();
            assert_eq!(keys_kept(&conn), 2);
            assert!(
                db::workspace_logins_under_the_vault_key(&conn)
                    .unwrap()
                    .is_empty(),
                "every workspace's login moved"
            );
            for (ws, id, secret) in [
                (&a, "a-1", A_SECRET),
                (&a, "a-2", A_SECOND),
                (&b, "b-1", B_SECRET),
            ] {
                let r = row(&conn, &db::LoginOwner::Workspace(ws.clone()), id);
                assert_eq!(r.workspace_key.as_deref(), Some(ws.as_str()));
                assert_eq!(
                    opens(&key, &r.secret),
                    None,
                    "{id} is no longer under the vault's key"
                );
                assert_eq!(
                    opens(&super::login_key(&conn, &key, &r).unwrap(), &r.secret).as_deref(),
                    Some(secret)
                );
            }
            let a1 = row(&conn, &db::LoginOwner::Workspace(a.clone()), "a-1");
            let a1_key = super::login_key(&conn, &key, &a1).unwrap();
            assert_eq!(
                opens(&a1_key, a1.extra.as_ref().unwrap()).as_deref(),
                Some(A_ENABLE),
                "the second secret moved with the first"
            );
            assert_eq!(opens(&key, a1.extra.as_ref().unwrap()), None);
            let own = row(&conn, &db::LoginOwner::Project("pa".into()), "own");
            assert_eq!(
                own.secret.1,
                before.iter().find(|r| r.0 == "own").unwrap().1,
                "a project's own login is untouched"
            );
        }
        assert_eq!(used(&state, "a-1"), A_SECRET);
        assert_eq!(used(&state, "a-2"), A_SECOND);
        assert_eq!(used(&state, "own"), OWN_SECRET);
        *state.open_project.lock().unwrap() = Some("pb".into());
        assert_eq!(used(&state, "b-1"), B_SECRET);

        let after = {
            let conn = state.db.lock().unwrap();
            bytes(&conn)
        };
        *state.vault_key.lock().unwrap() = None;
        super::unlock(&state, PASSPHRASE).unwrap();
        assert_eq!(
            bytes(&state.db.lock().unwrap()),
            after,
            "a second unlock seals nothing again"
        );
    }

    /// A copy of the database files as they are at this moment, as the
    /// disk would hold them if the power went now: the file and its
    /// write-ahead log, without the index the next open rebuilds.
    fn snapshot(from: &std::path::Path, to: &std::path::Path) {
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::copy(from, to).unwrap();
        let wal = |p: &std::path::Path| std::path::PathBuf::from(format!("{}-wal", p.display()));
        if wal(from).exists() {
            std::fs::copy(wal(from), wal(to)).unwrap();
        }
    }

    /// A crash while the logins are being sealed again loses nothing. Cut
    /// off in the first workspace, every login is still under the vault's
    /// key and opens, and no key was kept; cut off in the second, the first
    /// is wholly under its key and the second wholly as it was. Either way
    /// the next unlock finishes it.
    #[test]
    fn a_crash_part_way_through_sealing_again_loses_nothing() {
        for (stop_at, first_done) in [(1usize, false), (3usize, true)] {
            let tmp = tempfile::tempdir().unwrap();
            let path = tmp.path().join("corelens.db");
            let conn = db::open(&path).unwrap();
            let (key, a, b) = customers(&conn);
            // The workspaces in the order they are sealed: by id.
            let (first, second) = if a < b {
                (a.clone(), b.clone())
            } else {
                (b.clone(), a.clone())
            };
            let logins = [
                (&first, "f-1", A_SECRET, Some(A_ENABLE)),
                (&first, "f-2", A_SECOND, None),
                (&second, "s-1", B_SECRET, None),
                (&second, "s-2", OWN_SECRET, None),
            ];
            for (ws, id, secret, enable) in logins {
                legacy(
                    &conn,
                    &key,
                    db::LoginOwner::Workspace(ws.clone()),
                    id,
                    secret,
                    enable,
                );
            }

            let crashed = tmp.path().join("crashed").join("corelens.db");
            let outcome = super::reseal_with(&conn, &key, &mut |n| {
                if n == stop_at {
                    snapshot(&path, &crashed);
                    return Err("stopped here, as a crash would".into());
                }
                Ok(())
            });
            assert!(outcome.is_err());

            // What a crash at that moment leaves, opened as the next start
            // opens it.
            let after = db::open(&crashed).unwrap();
            assert_eq!(
                keys_kept(&after),
                if first_done { 1 } else { 0 },
                "stop at {stop_at}"
            );
            for (ws, id, secret, enable) in logins {
                let r = row(&after, &db::LoginOwner::Workspace(ws.clone()), id);
                let moved = first_done && *ws == first;
                assert_eq!(
                    r.workspace_key.is_some(),
                    moved,
                    "{id} after a stop at {stop_at}"
                );
                let k = super::login_key(&after, &key, &r).unwrap();
                assert_eq!(
                    opens(&k, &r.secret).as_deref(),
                    Some(secret),
                    "{id} after a stop at {stop_at}"
                );
                assert_eq!(
                    r.extra.as_ref().and_then(|e| opens(&k, e)).as_deref(),
                    enable
                );
            }
            // And the next unlock finishes the work.
            let state = state_over(after, None, "pa");
            super::unlock(&state, PASSPHRASE).unwrap();
            let conn = state.db.lock().unwrap();
            assert!(db::workspace_logins_under_the_vault_key(&conn)
                .unwrap()
                .is_empty());
            for (ws, id, secret, _) in logins {
                let r = row(&conn, &db::LoginOwner::Workspace(ws.clone()), id);
                assert_eq!(
                    opens(&super::login_key(&conn, &key, &r).unwrap(), &r.secret).as_deref(),
                    Some(secret)
                );
            }
        }
    }

    /// Sealing again writes one line, which says how many logins moved in
    /// how many workspaces and nothing of any: no secret, no name, no user,
    /// no workspace and no key.
    #[test]
    fn sealing_again_logs_how_many_and_nothing_of_them() {
        let _turn = crate::applog::tests::TURN
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let tmp = tempfile::tempdir().unwrap();
        crate::applog::tests::into(tmp.path());
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        db::migrate_for_tests(&conn);
        let (key, a, b) = customers(&conn);
        legacy(
            &conn,
            &key,
            db::LoginOwner::Workspace(a.clone()),
            "canary-login-192.0.2.91",
            A_SECRET,
            Some("sk-ant-api03-FIXTUREfixtureFIXTUREfixture"),
        );
        legacy(
            &conn,
            &key,
            db::LoginOwner::Workspace(b.clone()),
            "edge-sw-canary",
            B_SECRET,
            None,
        );
        let state = state_over(conn, None, "pa");
        super::unlock(&state, PASSPHRASE).unwrap();
        let wrapped: Vec<String> = {
            let conn = state.db.lock().unwrap();
            [&a, &b]
                .iter()
                .map(|w| {
                    db::workspace_key_row(&conn, w)
                        .unwrap()
                        .unwrap()
                        .1
                        .iter()
                        .map(|x| format!("{x:02x}"))
                        .collect()
                })
                .collect()
        };

        let all = crate::applog::tests::everything_written(tmp.path());
        let ours: Vec<&str> = all
            .lines()
            .filter(|l| l.contains(" [vault] ") && l.contains("sealed again"))
            .collect();
        assert!(
            ours.iter().any(|l| l.ends_with(
                "logins sealed again under their workspace's own key: 2 in 2 workspaces"
            )),
            "{all}"
        );
        for s in [
            A_SECRET,
            B_SECRET,
            "sk-ant-api03-FIXTURE",
            PASSPHRASE,
            "canary-login",
            "192.0.2.91",
            "edge-sw-canary",
            a.as_str(),
            b.as_str(),
            wrapped[0].as_str(),
            wrapped[1].as_str(),
        ] {
            assert!(!all.contains(s), "{s} reached the log: {all}");
        }
        for s in ["Customer", crate::mcp::redact::MARK, "fixture", "reader"] {
            assert!(
                ours.iter().all(|l| !l.contains(s)),
                "{s} reached the log: {ours:?}"
            );
        }
    }

    /// Deleting a workspace destroys its key: what it sealed, a copy of
    /// which may have gone anywhere, opens for nobody afterwards, and the
    /// wrapped key is in neither the database file nor its write-ahead
    /// log. The other workspace keeps its key and its logins.
    #[test]
    fn a_deleted_workspaces_key_is_gone_from_the_file_and_its_log() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("corelens.db");
        let conn = db::open(&path).unwrap();
        let (key, a, b) = customers(&conn);
        let state = state_over(conn, Some(key.clone()), "pa");
        super::save(
            &state,
            Some("pa".into()),
            typed("a-shared", A_SECRET, Some(A_ENABLE), true),
        )
        .unwrap();
        let wal = std::path::PathBuf::from(format!("{}-wal", path.display()));
        let holds = |file: &std::path::Path, needle: &[u8]| {
            std::fs::read(file)
                .map(|b| b.windows(needle.len()).any(|w| w == needle))
                .unwrap_or(false)
        };

        let (wrapped, copy) = {
            let conn = state.db.lock().unwrap();
            let wrapped = db::workspace_key_row(&conn, &a).unwrap().unwrap().1;
            let copy = row(&conn, &db::LoginOwner::Workspace(a.clone()), "id-a-shared");
            // In the file itself, so that its absence later means something.
            assert!(db::erase_deleted(&conn).unwrap());
            assert!(
                holds(&path, &wrapped),
                "the wrapped key was written to the file"
            );
            (wrapped, copy)
        };
        // And in the log too: B's key lands on the same page, which goes
        // to the write-ahead log with A's still on it.
        *state.open_project.lock().unwrap() = Some("pb".into());
        super::save(
            &state,
            Some("pb".into()),
            typed("b-shared", B_SECRET, None, true),
        )
        .unwrap();
        assert!(
            holds(&wal, &wrapped),
            "the page with the wrapped key is in the write-ahead log"
        );

        {
            let conn = state.db.lock().unwrap();
            crate::workspaces::delete(&conn, tmp.path(), &a).unwrap();
            assert!(db::workspace_key_row(&conn, &a).unwrap().is_none());
            assert_eq!(
                super::login_key(&conn, &key, &copy).unwrap_err(),
                vault::VaultError::Corrupt.to_string(),
                "nothing unwraps a key that is gone"
            );
        }
        assert!(
            !holds(&path, &wrapped),
            "the wrapped key is still in the database file"
        );
        assert!(
            !holds(&wal, &wrapped),
            "the wrapped key is still in the write-ahead log"
        );
        assert!(
            !holds(&path, &copy.secret.1) && !holds(&wal, &copy.secret.1),
            "the login's ciphertext is overwritten too"
        );
        assert_eq!(
            opens(&key, &copy.secret),
            None,
            "the vault's key never opened it"
        );

        assert_eq!(
            used(&state, "id-b-shared"),
            B_SECRET,
            "B keeps its key and its login"
        );
        let conn = state.db.lock().unwrap();
        assert!(db::workspace_key_row(&conn, &b).unwrap().is_some());
        // A key left by a workspace that went some other way goes at the
        // next start, as that workspace's logins do.
        db::store_workspace_key(&conn, "a-workspace-gone-before", &[7; 24], &[8; 48], 1).unwrap();
        crate::workspaces::purge_orphans(&conn).unwrap();
        assert_eq!(keys_kept(&conn), 1, "B's stays");
        assert!(db::workspace_key_row(&conn, "a-workspace-gone-before")
            .unwrap()
            .is_none());
    }

    /// Turning off that this computer opens the vault by itself is kept as
    /// said, a vault discarded and made again included; that nobody said is
    /// told apart from it.
    #[test]
    fn opening_the_vault_by_itself_stays_off_once_turned_off() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        db::migrate_for_tests(&conn);
        let (key, _, _) = customers(&conn);
        assert_eq!(super::keychain_choice(&conn).unwrap(), None);
        super::decline_keychain(&conn).unwrap();
        assert!(!super::kept_in_keychain(&conn).unwrap());
        let state = state_over(conn, Some(key), "pa");
        super::discard(&state).unwrap();
        super::create(&state, "another fixture passphrase").unwrap();
        assert_eq!(
            super::keychain_choice(&state.db.lock().unwrap()).unwrap(),
            Some(false)
        );
    }

    /// Discarding the vault discards every workspace's key with it, so a
    /// new vault makes keys of its own and works as before.
    #[test]
    fn a_discarded_vault_behaves_as_before() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        db::migrate_for_tests(&conn);
        let (key, a, _) = customers(&conn);
        let state = state_over(conn, Some(key), "pa");
        super::save(
            &state,
            Some("pa".into()),
            typed("a-shared", A_SECRET, None, true),
        )
        .unwrap();
        {
            // A project's SFTP server and its discoveries name a login.
            let conn = state.db.lock().unwrap();
            for key in ["sftpCredentialId", "scanApiCredentialId"] {
                db::set_project_setting(&conn, "pa", key, Some("id-a-shared")).unwrap();
            }
            db::set_project_setting(&conn, "pa", "sftpHost", Some("files.example.net")).unwrap();
        }
        assert_eq!(super::discard(&state).unwrap(), 1);
        {
            let kept = db::project_settings(&state.db.lock().unwrap(), "pa").unwrap();
            assert!(
                !kept.contains_key("sftpCredentialId") && !kept.contains_key("scanApiCredentialId"),
                "no setting names a login that is gone: {kept:?}"
            );
            assert_eq!(
                kept.get("sftpHost").map(String::as_str),
                Some("files.example.net"),
                "the server itself stays"
            );
        }
        assert_eq!(
            keys_kept(&state.db.lock().unwrap()),
            0,
            "the keys went with the vault that wrapped them"
        );
        assert!(super::api_credentials(&state, "id-a-shared").is_err());

        super::create(&state, "another fixture passphrase").unwrap();
        super::save(
            &state,
            Some("pa".into()),
            typed("a-shared", A_SECOND, None, true),
        )
        .unwrap();
        assert_eq!(used(&state, "id-a-shared"), A_SECOND);
        let conn = state.db.lock().unwrap();
        assert_eq!(keys_kept(&conn), 1);
        assert!(
            row(&conn, &db::LoginOwner::Workspace(a), "id-a-shared")
                .workspace_key
                .is_some(),
            "under the new vault's workspace key"
        );
    }

    /// A project's package still opens with the vault's passphrase alone:
    /// a workspace's login in it is sealed again under the vault's key on
    /// the way out, and imports into another vault as before.
    #[test]
    fn a_package_with_a_workspaces_login_imports_into_another_vault() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        db::migrate_for_tests(&conn);
        let (key, _, _) = customers(&conn);
        let state = state_over(conn, Some(key), "pa");
        super::save(
            &state,
            Some("pa".into()),
            typed("a-shared", A_SECRET, Some(A_ENABLE), true),
        )
        .unwrap();
        super::save(
            &state,
            Some("pa".into()),
            typed("a-own", OWN_SECRET, None, false),
        )
        .unwrap();
        let package = super::export_package(&state, Some("pa".into()), None).unwrap();
        assert_eq!(package["vaultVersion"], 1);
        assert_eq!(package["credentials"].as_array().unwrap().len(), 2);

        let there = rusqlite::Connection::open_in_memory().unwrap();
        db::migrate_for_tests(&there);
        let (there_key, _, _) = customers(&there);
        let there = state_over(there, Some(there_key.clone()), "pa");
        let got =
            super::import_into(&there, Some("pa".into()), &package, PASSPHRASE, false).unwrap();
        assert_eq!(got.count, 2);
        let mut opened: Vec<String> = Vec::new();
        for id in got.ids.values() {
            opened.push(used(&there, id));
            let conn = there.db.lock().unwrap();
            if let Some(e) = row(&conn, &db::LoginOwner::Project("pa".into()), id).extra {
                opened.push(opens(&there_key, &e).unwrap());
            }
        }
        opened.sort();
        assert_eq!(opened, [OWN_SECRET, A_ENABLE, A_SECRET]);
    }
}
