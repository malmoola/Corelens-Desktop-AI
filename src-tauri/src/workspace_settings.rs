//! Settings that belong to a customer's workspace.
//!
//! A third tier beside this computer's settings (`app_settings`) and each
//! project's (`project_settings`), and deliberately kept out of
//! `get_settings`. That merge is sound only because its two tiers never
//! share a key; a workspace key may also exist for the whole computer —
//! `aiLocalOnly` is both, and where it is used the two combine with OR — so
//! folding this tier in would make one of them silently win. Instead each
//! workspace key is read where it is used, through [`workspace_setting`]
//! for the open project's workspace, and written only through
//! [`set_for`], which knows every key and what it may hold.
//!
//! A workspace's settings go with it when it is deleted.

use std::collections::HashMap;

use rusqlite::{params, Connection, OptionalExtension};

use crate::commands::{open_project, open_workspace, AppState};
use crate::vault_commands::db_err;

type CmdResult<T> = Result<T, String>;

/// The workspace's own local-only switch, combined with this computer's.
pub const LOCAL_ONLY: &str = "aiLocalOnly";
/// Whether a connected assistant may use Corelens while one of the
/// workspace's projects is open.
pub const MCP_ALLOWED: &str = "mcpAllowed";
/// The folder of the workspace's own documents.
pub const LIBRARY_FOLDER: &str = "aiLibraryFolder";

/// Every key this tier stores. Anything else is refused.
pub const WORKSPACE_KEYS: [&str; 3] = [LOCAL_ONLY, MCP_ALLOWED, LIBRARY_FOLDER];

/// The table. Idempotent: run on every start.
pub fn table(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS workspace_settings (
            workspace_id TEXT NOT NULL,
            key TEXT NOT NULL,
            value TEXT NOT NULL,
            PRIMARY KEY (workspace_id, key)
        );",
    )
}

/// Schema 25: the workspace settings tier.
///
/// Every workspace that exists when a database is upgraded keeps what it
/// had before this tier: an assistant connected to Corelens could reach
/// its projects, so the bridge is marked allowed for each of them. A
/// workspace made after this starts with it not allowed, as does every
/// workspace of a database created by this version, which never runs
/// this step.
pub fn schema_25(conn: &Connection) -> rusqlite::Result<()> {
    table(conn)?;
    conn.execute("INSERT OR IGNORE INTO workspace_settings (workspace_id, key, value) SELECT id, ?1, '1' FROM workspaces", params![MCP_ALLOWED])?;
    Ok(())
}

/// The app setting that keeps the notice after an upgrade, listing the
/// workspaces that kept the bridge allowed, until it is dismissed.
pub const ALLOWED_NOTICE: &str = "mcpAllowedNotice";

/// Schema 28: the notice that names the workspaces an upgrade left letting
/// assistants in.
///
/// Schema 25 kept every workspace that existed as it was, the bridge
/// allowed; a person who would rather some customers stayed out of reach
/// is told which, once. Marked only where some workspace allows it, and
/// never on a database created by this version, which runs no step.
pub fn schema_28(conn: &Connection) -> rusqlite::Result<()> {
    table(conn)?;
    let any: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM workspace_settings WHERE key = ?1 AND value = '1')",
        params![MCP_ALLOWED],
        |r| r.get(0),
    )?;
    if any {
        conn.execute(
            "INSERT OR IGNORE INTO app_settings (key, value) VALUES (?1, '1')",
            params![ALLOWED_NOTICE],
        )?;
    }
    Ok(())
}

/// The workspaces whose projects an assistant may use, by name, Unassigned
/// first and then by name as the project screen orders them.
pub fn allowing(conn: &Connection) -> rusqlite::Result<Vec<crate::workspaces::Workspace>> {
    let mut all = crate::workspaces::list(conn)?.workspaces;
    all.retain(|w| is_on(conn, &w.id, MCP_ALLOWED).unwrap_or(false));
    Ok(all)
}

/// Every setting one workspace has stored. A key with nothing stored is
/// absent: off, or no folder.
pub fn settings_of(
    conn: &Connection,
    workspace: &str,
) -> rusqlite::Result<HashMap<String, String>> {
    let mut stmt =
        conn.prepare("SELECT key, value FROM workspace_settings WHERE workspace_id = ?1")?;
    let rows = stmt.query_map(params![workspace], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })?;
    let mut out: HashMap<String, String> = rows.collect::<rusqlite::Result<_>>()?;
    // A key from a later version, read by this one, is not this one's.
    out.retain(|k, _| WORKSPACE_KEYS.contains(&k.as_str()));
    Ok(out)
}

/// One workspace's value of one key, if it has one.
pub fn value_of(conn: &Connection, workspace: &str, key: &str) -> rusqlite::Result<Option<String>> {
    conn.query_row(
        "SELECT value FROM workspace_settings WHERE workspace_id = ?1 AND key = ?2",
        params![workspace, key],
        |r| r.get(0),
    )
    .optional()
}

/// Whether a switch of this tier is on in a workspace.
pub fn is_on(conn: &Connection, workspace: &str, key: &str) -> rusqlite::Result<bool> {
    Ok(value_of(conn, workspace, key)?.as_deref() == Some("1"))
}

/// What a value is kept as: `None` clears the key. A switch is on as "1"
/// and off as nothing; a folder must be one that can be opened.
fn normalise(key: &str, value: Option<&str>) -> Result<Option<String>, String> {
    let value = value.map(str::trim).filter(|v| !v.is_empty());
    match key {
        LOCAL_ONLY | MCP_ALLOWED => match value {
            None | Some("0") => Ok(None),
            Some("1") => Ok(Some("1".into())),
            Some(_) => Err(format!("{key} is either on (1) or off (0).")),
        },
        LIBRARY_FOLDER => match value {
            None => Ok(None),
            Some(p) if p.chars().any(char::is_control) || !std::path::Path::new(p).is_dir() => {
                Err("That is not a folder Corelens can open.".into())
            }
            Some(p) => Ok(Some(p.to_string())),
        },
        _ => Err(format!("{key} is not a workspace setting.")),
    }
}

/// Writes one of a workspace's settings, or clears it. An unknown key, a
/// value the key cannot hold or a workspace that is gone is refused, and
/// nothing is written.
pub fn set(
    conn: &Connection,
    workspace: &str,
    key: &str,
    value: Option<&str>,
) -> Result<(), String> {
    if !WORKSPACE_KEYS.contains(&key) {
        return Err(format!("{key} is not a workspace setting."));
    }
    let value = normalise(key, value)?;
    if !crate::workspaces::exists(conn, workspace).map_err(|e| e.to_string())? {
        return Err("That workspace no longer exists.".into());
    }
    match value {
        Some(v) => conn.execute(
            "INSERT INTO workspace_settings (workspace_id, key, value) VALUES (?1, ?2, ?3)
             ON CONFLICT(workspace_id, key) DO UPDATE SET value = excluded.value",
            params![workspace, key, v],
        ),
        None => conn.execute(
            "DELETE FROM workspace_settings WHERE workspace_id = ?1 AND key = ?2",
            params![workspace, key],
        ),
    }
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// Removes every setting of a workspace, as deleting it does.
pub fn forget(conn: &Connection, workspace: &str) -> rusqlite::Result<usize> {
    conn.execute(
        "DELETE FROM workspace_settings WHERE workspace_id = ?1",
        params![workspace],
    )
}

/// Removes the settings of workspaces that are gone.
pub fn purge_orphans(conn: &Connection) -> rusqlite::Result<usize> {
    table(conn)?;
    conn.execute(
        "DELETE FROM workspace_settings WHERE workspace_id NOT IN (SELECT id FROM workspaces)",
        [],
    )
}

/// The open project's workspace's value of `key`; none on the start
/// screen, where no workspace is open, and none where the workspace has
/// not set it.
///
/// This is how a workspace key is read where it is used. It never falls
/// back to this computer's value of the same name: how the two combine is
/// decided by each caller.
#[cfg_attr(not(test), allow(dead_code))]
pub fn workspace_setting(state: &AppState, key: &str) -> Option<String> {
    let workspace = open_workspace(state)?;
    let conn = state.db.lock().ok()?;
    value_of(&conn, &workspace, key).ok().flatten()
}

/// Refuses a workspace other than the open project's. With no project
/// open — the start screen, where workspaces are listed and arranged —
/// any workspace may be read and set.
fn not_another_workspace(state: &AppState, workspace: &str) -> CmdResult<()> {
    if open_project(state).is_none() {
        return Ok(());
    }
    match open_workspace(state) {
        Some(open) if open == workspace => Ok(()),
        _ => Err("That belongs to a workspace other than the open project's.".into()),
    }
}

/// A workspace's settings, for the page.
pub fn get_for(state: &AppState, workspace: &str) -> CmdResult<HashMap<String, String>> {
    not_another_workspace(state, workspace)?;
    let conn = state.db.lock().map_err(db_err)?;
    if !crate::workspaces::exists(&conn, workspace).map_err(db_err)? {
        return Err("That workspace no longer exists.".into());
    }
    settings_of(&conn, workspace).map_err(db_err)
}

/// Writes one of a workspace's settings for the page and returns them
/// all. This computer's settings are never touched.
pub fn set_for(
    state: &AppState,
    workspace: &str,
    key: &str,
    value: Option<&str>,
) -> CmdResult<HashMap<String, String>> {
    if !WORKSPACE_KEYS.contains(&key) {
        return Err(format!("{key} is not a workspace setting."));
    }
    not_another_workspace(state, workspace)?;
    let conn = state.db.lock().map_err(db_err)?;
    set(&conn, workspace, key, value)?;
    crate::applog::info("workspaces", &format!("workspace setting {key} changed"));
    settings_of(&conn, workspace).map_err(db_err)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;
    use crate::workspaces::{self, UNASSIGNED};
    use std::sync::{Arc, Mutex};

    fn mem() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        c.pragma_update(None, "foreign_keys", "ON").unwrap();
        db::migrate_for_tests(&c);
        c
    }

    fn state_with(conn: Connection) -> AppState {
        let (engine, _rx) = corelens_probe::Engine::new(4);
        AppState {
            engine,
            db: Mutex::new(conn),
            session_id: Mutex::new(None),
            project_id: Mutex::new(None),
            jobs: Arc::new(crate::jobs::Jobs::default()),
            vault_key: Mutex::new(None),
            limiter: crate::ratelimit::RateLimiter::default(),
            sessions: Arc::new(crate::terminal::Sessions::default()),
            export_targets: crate::commands::ExportTargets::default(),
            open_project: Mutex::new(None),
            open_workspace: Mutex::new(None),
            ledger_keys: crate::mcp::ledger_sign::SigningKeys::in_memory(),
            licence: Arc::new(crate::licence::Licensing::permitting()),
            drafts: Default::default(),
        }
    }

    fn open(state: &AppState, project: Option<&str>, workspace: Option<&str>) {
        *state.open_project.lock().unwrap() = project.map(Into::into);
        *state.open_workspace.lock().unwrap() = workspace.map(Into::into);
    }

    fn folder() -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("cl-ws-settings-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// Each key is written, read back and cleared; a switch holds only on
    /// or off, and a folder only one that exists.
    #[test]
    fn a_workspace_key_is_written_read_and_cleared() {
        let c = mem();
        let ws = workspaces::create(&c, "Example Corp").unwrap();
        assert!(
            settings_of(&c, &ws.id).unwrap().is_empty(),
            "a new workspace has nothing set: local only and the bridge off"
        );
        assert!(!is_on(&c, &ws.id, MCP_ALLOWED).unwrap());

        set(&c, &ws.id, LOCAL_ONLY, Some("1")).unwrap();
        set(&c, &ws.id, MCP_ALLOWED, Some(" 1 ")).unwrap();
        let docs = folder();
        set(&c, &ws.id, LIBRARY_FOLDER, Some(&docs.to_string_lossy())).unwrap();
        let all = settings_of(&c, &ws.id).unwrap();
        assert_eq!(all.len(), 3);
        assert_eq!(all[LOCAL_ONLY], "1");
        assert_eq!(all[MCP_ALLOWED], "1");
        assert_eq!(all[LIBRARY_FOLDER], docs.to_string_lossy());
        assert!(is_on(&c, &ws.id, LOCAL_ONLY).unwrap());

        set(&c, &ws.id, LOCAL_ONLY, Some("0")).unwrap();
        set(&c, &ws.id, MCP_ALLOWED, None).unwrap();
        set(&c, &ws.id, LIBRARY_FOLDER, Some("  ")).unwrap();
        assert!(
            settings_of(&c, &ws.id).unwrap().is_empty(),
            "off and empty are cleared, not stored"
        );

        assert!(set(&c, &ws.id, LOCAL_ONLY, Some("yes"))
            .unwrap_err()
            .contains("on (1) or off (0)"));
        assert!(set(
            &c,
            &ws.id,
            LIBRARY_FOLDER,
            Some(&docs.join("missing").to_string_lossy())
        )
        .unwrap_err()
        .contains("not a folder"));
        assert!(
            settings_of(&c, &ws.id).unwrap().is_empty(),
            "a refused value writes nothing"
        );
        assert!(set(&c, "gone", LOCAL_ONLY, Some("1"))
            .unwrap_err()
            .contains("no longer exists"));
        assert_eq!(
            c.query_row("SELECT count(*) FROM workspace_settings", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            0
        );
        let _ = std::fs::remove_dir_all(&docs);
    }

    /// A key that is not one of this tier's is refused, whatever it is
    /// called elsewhere, and nothing is written.
    #[test]
    fn an_unknown_key_is_refused() {
        let state = state_with(mem());
        for key in [
            "aiProvider",
            "mcpEnabled",
            "backupFolder",
            "welcomeSeen",
            "",
            "aiLocalOnly ",
        ] {
            let err = set_for(&state, UNASSIGNED, key, Some("1")).unwrap_err();
            assert!(err.contains("not a workspace setting"), "{key}: {err}");
        }
        let c = state.db.lock().unwrap();
        assert_eq!(
            c.query_row("SELECT count(*) FROM workspace_settings", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            0
        );
        assert!(
            db::all_settings(&c).unwrap().is_empty(),
            "nor anything in this computer's settings"
        );
    }

    /// The open project's workspace is what `workspace_setting` reads; the
    /// start screen reads nothing. While a project is open, no other
    /// workspace is reachable.
    #[test]
    fn the_open_workspace_is_read_and_no_other_while_a_project_is_open() {
        let c = mem();
        let a = workspaces::create(&c, "Example Corp").unwrap();
        let b = workspaces::create(&c, "Other Org").unwrap();
        let state = state_with(c);

        // The start screen: any workspace, and nothing is open to read.
        set_for(&state, &a.id, LOCAL_ONLY, Some("1")).unwrap();
        set_for(&state, &b.id, MCP_ALLOWED, Some("1")).unwrap();
        assert_eq!(workspace_setting(&state, LOCAL_ONLY), None);

        open(&state, Some("pa"), Some(&a.id));
        assert_eq!(workspace_setting(&state, LOCAL_ONLY).as_deref(), Some("1"));
        assert_eq!(
            workspace_setting(&state, MCP_ALLOWED),
            None,
            "B's switch is not A's"
        );
        assert_eq!(get_for(&state, &a.id).unwrap()[LOCAL_ONLY], "1");
        assert!(get_for(&state, &b.id)
            .unwrap_err()
            .contains("other than the open project's"));
        assert!(set_for(&state, &b.id, MCP_ALLOWED, None)
            .unwrap_err()
            .contains("other than the open project's"));
        assert_eq!(get_for(&state, &a.id).unwrap().len(), 1);

        open(&state, Some("pb"), Some(&b.id));
        assert_eq!(workspace_setting(&state, LOCAL_ONLY), None);
        assert_eq!(workspace_setting(&state, MCP_ALLOWED).as_deref(), Some("1"));
        let after = set_for(&state, &b.id, LOCAL_ONLY, Some("1")).unwrap();
        assert_eq!(after.len(), 2, "the write returns the workspace's settings");

        open(&state, None, None);
        assert!(get_for(&state, "gone")
            .unwrap_err()
            .contains("no longer exists"));
    }

    /// No workspace write reaches this computer's settings: the app's
    /// local-only switch, its provider and its Ollama address stay as they
    /// were, whichever way the workspace's switch is turned.
    #[test]
    fn a_workspace_write_never_changes_the_app_value() {
        let c = mem();
        let ws = workspaces::create(&c, "Example Corp").unwrap();
        db::set_setting(&c, "aiProvider", Some("anthropic")).unwrap();
        db::set_setting(&c, "aiOllamaBaseUrl", Some("http://192.0.2.10:11434")).unwrap();
        db::set_setting(&c, "aiLibraryFolder", Some("/app/documents")).unwrap();
        let state = state_with(c);
        for app_local_only in [None, Some("1")] {
            {
                let c = state.db.lock().unwrap();
                db::set_setting(&c, LOCAL_ONLY, app_local_only).unwrap();
            }
            let before = db::all_settings(&state.db.lock().unwrap()).unwrap();
            let docs = folder();
            for (key, value) in [
                (LOCAL_ONLY, Some("1")),
                (MCP_ALLOWED, Some("1")),
                (LIBRARY_FOLDER, Some(docs.to_str().unwrap())),
                (LOCAL_ONLY, None),
                (MCP_ALLOWED, Some("0")),
                (LIBRARY_FOLDER, None),
            ] {
                set_for(&state, &ws.id, key, value).unwrap();
                assert_eq!(
                    db::all_settings(&state.db.lock().unwrap()).unwrap(),
                    before,
                    "{key} = {value:?} changed an app setting"
                );
            }
            set_for(&state, &ws.id, LOCAL_ONLY, Some("1")).unwrap();
            assert_eq!(
                db::all_settings(&state.db.lock().unwrap())
                    .unwrap()
                    .get(LOCAL_ONLY)
                    .map(String::as_str),
                app_local_only
            );
            set_for(&state, &ws.id, LOCAL_ONLY, None).unwrap();
            let _ = std::fs::remove_dir_all(&docs);
        }
    }

    /// The tier stays out of `get_settings`' merge: a workspace's value
    /// never shows as, or hides, the app's.
    #[test]
    fn the_tier_is_not_in_the_settings_merge() {
        let c = mem();
        let ws = workspaces::create(&c, "Example Corp").unwrap();
        set(&c, &ws.id, LOCAL_ONLY, Some("1")).unwrap();
        set(&c, &ws.id, MCP_ALLOWED, Some("1")).unwrap();
        db::save_project_into(&c, &project("pa"), None, Some(&ws.id)).unwrap();
        let mut all = db::all_settings(&c).unwrap();
        all.extend(db::project_settings(&c, "pa").unwrap());
        assert!(
            !all.contains_key(LOCAL_ONLY) && !all.contains_key(MCP_ALLOWED),
            "{all:?}"
        );
    }

    fn project(id: &str) -> db::ProjectPackage {
        db::ProjectPackage {
            meta: db::ProjectMeta {
                id: id.into(),
                name: id.into(),
                customer: String::new(),
                site: String::new(),
                ticket: String::new(),
                engineer: String::new(),
                description: String::new(),
                created_at: 1,
                updated_at: 1,
                archived: false,
            },
            document_version: 1,
            document: serde_json::json!({}),
        }
    }

    /// Deleting a workspace removes its settings and no other's; settings
    /// left by a workspace that went some other way are purged at start.
    #[test]
    fn a_deleted_workspace_takes_its_settings_with_it() {
        let c = mem();
        let data = folder();
        let going = workspaces::create(&c, "Example Corp").unwrap();
        let staying = workspaces::create(&c, "Other Org").unwrap();
        for ws in [&going.id, &staying.id, &UNASSIGNED.to_string()] {
            set(&c, ws, LOCAL_ONLY, Some("1")).unwrap();
            set(&c, ws, MCP_ALLOWED, Some("1")).unwrap();
        }
        db::save_project_into(&c, &project("pa"), None, Some(&going.id)).unwrap();
        workspaces::delete(&c, &data, &going.id).unwrap();
        let n = |ws: &str| -> i64 {
            c.query_row(
                "SELECT count(*) FROM workspace_settings WHERE workspace_id = ?1",
                params![ws],
                |r| r.get(0),
            )
            .unwrap()
        };
        assert_eq!(n(&going.id), 0);
        assert_eq!(n(&staying.id), 2);
        assert_eq!(n(UNASSIGNED), 2);

        // A workspace removed under the rows' feet, as an earlier failure
        // could leave it.
        c.execute("DELETE FROM workspaces WHERE id = ?1", params![staying.id])
            .unwrap();
        assert_eq!(n(&staying.id), 2);
        db::purge_orphans(&c).unwrap();
        assert_eq!(n(&staying.id), 0);
        assert_eq!(n(UNASSIGNED), 2, "Unassigned keeps its own");

        // A workspace made again under a deleted one's name starts afresh.
        let again = workspaces::create(&c, "Example Corp").unwrap();
        assert!(settings_of(&c, &again.id).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&data);
    }

    /// A database created by this version has every workspace with
    /// nothing set, Unassigned included.
    #[test]
    fn a_new_database_starts_with_nothing_set() {
        let c = mem();
        assert!(settings_of(&c, UNASSIGNED).unwrap().is_empty());
        assert_eq!(
            c.query_row("SELECT count(*) FROM workspace_settings", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            0
        );
    }

    /// A key a later version stores is left alone and never handed out.
    #[test]
    fn a_key_from_a_later_version_is_not_read() {
        let c = mem();
        c.execute("INSERT INTO workspace_settings (workspace_id, key, value) VALUES (?1, 'somethingLater', 'x')", params![UNASSIGNED]).unwrap();
        assert!(settings_of(&c, UNASSIGNED).unwrap().is_empty());
    }
}
