//! Customer workspaces: the level above projects.
//!
//! Every project is in exactly one workspace. A workspace is how the work
//! for one customer is kept together and apart from every other customer's:
//! deleting one removes all of its projects with everything they left in
//! the database and in the data folder, and its own settings
//! (workspace_settings.rs).
//!
//! "Unassigned" is the workspace a project is in until someone puts it
//! somewhere. It always exists, cannot be renamed or deleted, and is not a
//! customer: it is where a new project goes when the page names no
//! workspace, and where a project lands whose workspace has gone.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

/// The id of the workspace that is no customer's.
pub const UNASSIGNED: &str = "unassigned";
/// Its name as stored. The page shows its own translation by the id.
pub const UNASSIGNED_NAME: &str = "Unassigned";

const NAME_MAX: usize = 80;

/// The table, and Unassigned in it. Idempotent: run on every start.
pub fn tables(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS workspaces (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            created_ms INTEGER NOT NULL
        );
        -- A backstop for the check in `create` and `rename`, which also
        -- folds case outside ASCII.
        CREATE UNIQUE INDEX IF NOT EXISTS idx_workspaces_name ON workspaces(name COLLATE NOCASE);",
    )?;
    conn.execute(
        "INSERT OR IGNORE INTO workspaces (id, name, created_ms) VALUES (?1, ?2, 0)",
        params![UNASSIGNED, UNASSIGNED_NAME],
    )?;
    Ok(())
}

/// Schema 20: every project gets a workspace.
///
/// One workspace per distinct customer named on the projects, trimmed and
/// ignoring case, spelt as on the earliest project that names it; a
/// project with no customer goes into Unassigned. Runs once: a database
/// whose projects already have the column is left alone.
pub fn schema_20(conn: &Connection) -> rusqlite::Result<()> {
    tables(conn)?;
    let has_column: bool = conn.query_row(
        "SELECT count(*) FROM pragma_table_info('projects') WHERE name = 'workspace_id'",
        [],
        |r| r.get::<_, i64>(0),
    )? > 0;
    if has_column {
        return Ok(());
    }
    conn.execute(
        &format!(
            "ALTER TABLE projects ADD COLUMN workspace_id TEXT NOT NULL DEFAULT '{UNASSIGNED}'"
        ),
        [],
    )?;
    let projects: Vec<(String, String)> = {
        let mut stmt = conn.prepare("SELECT id, customer FROM projects ORDER BY created_at, id")?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    let mut made: BTreeMap<String, String> = existing_keys(conn)?;
    let now = crate::db::now_ms();
    for (project, customer) in projects {
        let name = customer.trim();
        if name.is_empty() {
            continue;
        }
        let key = name_key(name);
        let id = match made.get(&key) {
            Some(id) => id.clone(),
            None => {
                let id = uuid::Uuid::new_v4().to_string();
                conn.execute(
                    "INSERT INTO workspaces (id, name, created_ms) VALUES (?1, ?2, ?3)",
                    params![id, name, now],
                )?;
                made.insert(key, id.clone());
                id
            }
        };
        conn.execute(
            "UPDATE projects SET workspace_id = ?2 WHERE id = ?1",
            params![project, id],
        )?;
    }
    Ok(())
}

/// One workspace as the page lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Workspace {
    pub id: String,
    pub name: String,
    pub created_ms: i64,
    /// Unassigned: no customer's, and neither renamed nor deleted.
    pub unassigned: bool,
}

/// Every workspace, Unassigned first and the rest by name, and the
/// workspace of each project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceTree {
    pub workspaces: Vec<Workspace>,
    pub placement: BTreeMap<String, String>,
}

/// How a name is compared: trimmed, and ignoring case.
fn name_key(name: &str) -> String {
    name.trim().to_lowercase()
}

/// A name as it is kept: trimmed, not empty, not absurd.
fn workspace_name(raw: &str) -> Result<String, String> {
    let name = raw.trim();
    if name.is_empty() {
        return Err("A workspace needs a name.".into());
    }
    if name.chars().count() > NAME_MAX {
        return Err(format!(
            "A workspace name can be at most {NAME_MAX} characters."
        ));
    }
    if name.chars().any(char::is_control) {
        return Err("A workspace name cannot hold control characters.".into());
    }
    Ok(name.to_string())
}

/// Every name already taken, by key, with the workspace that has it.
fn existing_keys(conn: &Connection) -> rusqlite::Result<BTreeMap<String, String>> {
    let mut stmt = conn.prepare("SELECT id, name FROM workspaces")?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    let mut out = BTreeMap::new();
    for row in rows {
        let (id, name) = row?;
        out.insert(name_key(&name), id);
    }
    Ok(out)
}

fn check_name_free(conn: &Connection, name: &str, except: Option<&str>) -> Result<(), String> {
    match existing_keys(conn)
        .map_err(|e| e.to_string())?
        .get(&name_key(name))
    {
        Some(id) if Some(id.as_str()) != except => {
            Err(format!("There is already a workspace called {name}."))
        }
        _ => Ok(()),
    }
}

pub fn exists(conn: &Connection, id: &str) -> rusqlite::Result<bool> {
    Ok(conn.query_row(
        "SELECT count(*) FROM workspaces WHERE id = ?1",
        params![id],
        |r| r.get::<_, i64>(0),
    )? > 0)
}

/// The workspace a project is in, or none if there is no such project.
pub fn workspace_of(conn: &Connection, project: &str) -> rusqlite::Result<Option<String>> {
    conn.query_row(
        "SELECT workspace_id FROM projects WHERE id = ?1",
        params![project],
        |r| r.get(0),
    )
    .optional()
}

pub fn list(conn: &Connection) -> rusqlite::Result<WorkspaceTree> {
    let mut stmt = conn.prepare("SELECT id, name, created_ms FROM workspaces")?;
    let rows = stmt.query_map([], |r| {
        let id: String = r.get(0)?;
        Ok(Workspace {
            unassigned: id == UNASSIGNED,
            id,
            name: r.get(1)?,
            created_ms: r.get(2)?,
        })
    })?;
    let mut workspaces: Vec<Workspace> = rows.collect::<rusqlite::Result<_>>()?;
    workspaces.sort_by(|a, b| {
        b.unassigned
            .cmp(&a.unassigned)
            .then_with(|| name_key(&a.name).cmp(&name_key(&b.name)))
    });
    let mut stmt = conn.prepare("SELECT id, workspace_id FROM projects")?;
    let placement = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(WorkspaceTree {
        workspaces,
        placement,
    })
}

pub fn create(conn: &Connection, name: &str) -> Result<Workspace, String> {
    let name = workspace_name(name)?;
    check_name_free(conn, &name, None)?;
    let id = uuid::Uuid::new_v4().to_string();
    let created_ms = crate::db::now_ms();
    conn.execute(
        "INSERT INTO workspaces (id, name, created_ms) VALUES (?1, ?2, ?3)",
        params![id, name, created_ms],
    )
    .map_err(|e| e.to_string())?;
    Ok(Workspace {
        id,
        name,
        created_ms,
        unassigned: false,
    })
}

pub fn rename(conn: &Connection, id: &str, name: &str) -> Result<(), String> {
    if id == UNASSIGNED {
        return Err(
            "Unassigned is where projects with no customer are kept; it cannot be renamed.".into(),
        );
    }
    let name = workspace_name(name)?;
    if !exists(conn, id).map_err(|e| e.to_string())? {
        return Err("That workspace no longer exists.".into());
    }
    check_name_free(conn, &name, Some(id))?;
    conn.execute(
        "UPDATE workspaces SET name = ?2 WHERE id = ?1",
        params![id, name],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// Puts a project in another workspace.
pub fn move_project(conn: &Connection, project: &str, workspace: &str) -> Result<(), String> {
    if !exists(conn, workspace).map_err(|e| e.to_string())? {
        return Err("That workspace no longer exists.".into());
    }
    let changed = conn
        .execute(
            "UPDATE projects SET workspace_id = ?2 WHERE id = ?1",
            params![project, workspace],
        )
        .map_err(|e| e.to_string())?;
    if changed == 0 {
        return Err("That project no longer exists.".into());
    }
    Ok(())
}

/// Deletes a workspace and every project in it, each as
/// [`remove_project_everywhere`] removes one. Returns the projects that
/// went, whose chains of the ledger the caller then signs.
///
/// The rows go in one transaction, so a failure leaves the workspace and
/// all its projects as they were; the folders are removed once that has
/// committed.
pub fn delete(conn: &Connection, data: &Path, id: &str) -> Result<Vec<String>, String> {
    if id == UNASSIGNED {
        return Err(
            "Unassigned is where projects with no customer are kept; it cannot be deleted.".into(),
        );
    }
    let err = |e: rusqlite::Error| e.to_string();
    // What is deleted here is overwritten as it goes, the workspace's
    // wrapped key first among it; the database is opened this way, and a
    // connection that was not is set so here.
    conn.pragma_update(None, "secure_delete", "ON")
        .map_err(err)?;
    let tx = conn.unchecked_transaction().map_err(err)?;
    if !exists(&tx, id).map_err(err)? {
        return Err("That workspace no longer exists.".into());
    }
    let projects: Vec<String> = {
        let mut stmt = tx
            .prepare("SELECT id FROM projects WHERE workspace_id = ?1")
            .map_err(err)?;
        let rows = stmt.query_map(params![id], |r| r.get(0)).map_err(err)?;
        rows.collect::<rusqlite::Result<_>>().map_err(err)?
    };
    for project in &projects {
        crate::mcp::changes::store::refuse_delete(&tx, project)?;
    }
    let mut folders = Vec::new();
    for project in &projects {
        folders.extend(forget_project(&tx, data, project).map_err(err)?);
    }
    // The workspace's own settings and the logins kept for every project
    // of it go with it, in the same transaction as the projects' rows and
    // the erasure of their ledger chains.
    crate::workspace_settings::forget(&tx, id).map_err(err)?;
    crate::folder_access::forget(&tx, id, None).map_err(err)?;
    crate::db::delete_workspace_credentials(&tx, id).map_err(err)?;
    // The use log's lines of its logins, from whichever project they were
    // used in, one since moved to another workspace included.
    crate::db::forget_workspace_credential_use(&tx, id).map_err(err)?;
    // And the application chain's records of its logins' uses made where
    // none of its projects was open: their bodies erased, the hashes kept.
    crate::mcp::ledger::forget_workspace(&tx, id, crate::db::now_ms()).map_err(err)?;
    // Its key, which leaves its logins' ciphertext, wherever a copy of it
    // went, with nothing that opens it: crypto-erase. One passphrase opens
    // every workspace while the vault is open; this is what a workspace's
    // own key adds.
    crate::db::delete_workspace_key(&tx, id).map_err(err)?;
    tx.execute("DELETE FROM workspaces WHERE id = ?1", params![id])
        .map_err(err)?;
    tx.commit().map_err(err)?;
    // The write-ahead log still holds the pages as they were before the
    // deletion, the wrapped key in them; they are copied back and the log
    // emptied.
    if !crate::db::erase_deleted(conn).map_err(err)? {
        crate::applog::warn("workspaces", "a deleted workspace's rows are overwritten; the write-ahead log could not be emptied yet and is at the next checkpoint");
    }
    remove_folders(data, &folders);
    Ok(projects)
}

/// Removes a project from the database and its folders from the data
/// folder: what deleting a project means, whether one project is deleted
/// or its whole workspace.
///
/// The ledger is append-only, so the project's chain keeps every record,
/// and the chain still verifies after the project is gone; but the content
/// of each record is erased, which the chain records, and the application's
/// chain gets a tombstone naming the chain, its count and its head. Only
/// numbers, hashes and the reason stay.
pub fn remove_project_everywhere(conn: &Connection, data: &Path, id: &str) -> rusqlite::Result<()> {
    // The rows and the ledger's erasure together, or neither.
    let tx = conn.unchecked_transaction()?;
    let folders = forget_project(&tx, data, id)?;
    tx.commit()?;
    remove_folders(data, &folders);
    Ok(())
}

/// The project's rows go; the folders that held its files are returned
/// for removing once that is certain.
///
/// The folders are each collection run's diagnostic folder, from when those
/// were written into one folder for the machine, and the project's own.
fn forget_project(conn: &Connection, data: &Path, id: &str) -> rusqlite::Result<Vec<PathBuf>> {
    let mut folders: Vec<PathBuf> = crate::collection_db::list_runs(conn, id)?
        .into_iter()
        .filter_map(|r| r.diagnostic_dir)
        .map(PathBuf::from)
        .collect();
    crate::db::delete_project(conn, id)?;
    crate::mcp::ledger::forget_project(conn, id, crate::db::now_ms())?;
    if !id.trim().is_empty() {
        folders.push(crate::db::project_dir_in(data, id));
    }
    Ok(folders)
}

/// Removes each folder that is inside the data folder's diagnostics or
/// projects folder, and nothing else: a path is never taken on trust from
/// a row, and one that climbs out with `..` is left alone.
fn remove_folders(data: &Path, folders: &[PathBuf]) {
    let within = [data.join("diagnostics"), data.join("projects")];
    for dir in folders {
        let climbs = dir.components().any(|c| matches!(c, Component::ParentDir));
        if !climbs
            && within
                .iter()
                .any(|root| dir.starts_with(root) && dir != root)
        {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

/// What an earlier failure could leave: Unassigned missing, a project in
/// a workspace that is gone, or the settings, logins or key of one. The
/// project is moved to Unassigned, never deleted; the settings, the logins
/// and the key go, as they would have with the workspace, since Unassigned
/// holds none and no project could use them again. The ledger is left alone: a deleted
/// project's chain was erased with it. Returns how many rows changed.
pub fn purge_orphans(conn: &Connection) -> rusqlite::Result<usize> {
    tables(conn)?;
    let moved = conn.execute("UPDATE projects SET workspace_id = ?1 WHERE workspace_id NOT IN (SELECT id FROM workspaces)", params![UNASSIGNED])?;
    let logins = conn.execute("DELETE FROM credentials WHERE workspace_id <> '' AND workspace_id NOT IN (SELECT id FROM workspaces)", [])?;
    let keys = crate::db::delete_orphan_workspace_keys(conn)?;
    Ok(moved + crate::workspace_settings::purge_orphans(conn)? + logins + keys)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{self, ProjectMeta, ProjectPackage};

    fn mem() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        c.pragma_update(None, "foreign_keys", "ON").unwrap();
        db::migrate_for_tests(&c);
        c
    }

    fn pkg(id: &str, customer: &str, updated: i64) -> ProjectPackage {
        ProjectPackage {
            meta: ProjectMeta {
                id: id.into(),
                name: format!("Project {id}"),
                customer: customer.into(),
                site: String::new(),
                ticket: String::new(),
                engineer: String::new(),
                description: String::new(),
                created_at: 1,
                updated_at: updated,
                archived: false,
            },
            document_version: 1,
            document: serde_json::json!({}),
        }
    }

    fn data_folder() -> PathBuf {
        let d = std::env::temp_dir().join(format!("cl-workspaces-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// The projects table as schema 18 left it, with its projects.
    fn schema_18(c: &Connection, projects: &[(&str, &str, i64)]) {
        c.execute_batch(
            "DROP INDEX idx_workspaces_name; DROP TABLE workspaces; DROP TABLE projects;
             CREATE TABLE projects (id TEXT PRIMARY KEY, name TEXT NOT NULL, customer TEXT NOT NULL DEFAULT '',
                site TEXT NOT NULL DEFAULT '', ticket TEXT NOT NULL DEFAULT '', engineer TEXT NOT NULL DEFAULT '',
                description TEXT NOT NULL DEFAULT '', created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL,
                archived INTEGER NOT NULL DEFAULT 0, document_version INTEGER NOT NULL DEFAULT 1,
                document TEXT NOT NULL DEFAULT '{}', folder_id TEXT);
             UPDATE schema_info SET version = 18;",
        )
        .unwrap();
        for (id, customer, created) in projects {
            c.execute("INSERT INTO projects (id, name, customer, created_at, updated_at) VALUES (?1, ?1, ?2, ?3, ?3)", params![id, customer, created]).unwrap();
        }
    }

    fn placement(c: &Connection) -> BTreeMap<String, String> {
        let tree = list(c).unwrap();
        let names: BTreeMap<String, String> = tree
            .workspaces
            .into_iter()
            .map(|w| (w.id, w.name))
            .collect();
        tree.placement
            .into_iter()
            .map(|(p, w)| (p, names[&w].clone()))
            .collect()
    }

    /// A schema 18 database: one workspace per customer named, trimmed
    /// and ignoring case, the rest in Unassigned; every project in exactly
    /// one; opening it again changes nothing.
    #[test]
    fn a_schema_18_database_is_divided_into_workspaces_once() {
        let c = mem();
        schema_18(
            &c,
            &[
                ("p1", "Example Corp", 1),
                ("p2", "  example corp ", 2),
                ("p3", "EXAMPLE CORP", 3),
                ("p4", "Other Org", 4),
                ("p5", "", 5),
                ("p6", "   ", 6),
                ("p7", "unassigned", 7),
            ],
        );
        db::migrate_for_tests(&c);
        let version: i64 = c
            .query_row("SELECT version FROM schema_info", [], |r| r.get(0))
            .unwrap();
        assert_eq!(version, db::SCHEMA_VERSION);

        let tree = list(&c).unwrap();
        let names: Vec<&str> = tree.workspaces.iter().map(|w| w.name.as_str()).collect();
        assert_eq!(
            names,
            ["Unassigned", "Example Corp", "Other Org"],
            "spelt as on the earliest project"
        );
        assert!(tree.workspaces[0].unassigned);
        let at = placement(&c);
        assert_eq!(at.len(), 7, "every project in a workspace");
        for p in ["p1", "p2", "p3"] {
            assert_eq!(at[p], "Example Corp");
        }
        assert_eq!(at["p4"], "Other Org");
        for p in ["p5", "p6", "p7"] {
            assert_eq!(at[p], "Unassigned");
        }
        let orphaned: i64 = c.query_row("SELECT count(*) FROM projects WHERE workspace_id NOT IN (SELECT id FROM workspaces)", [], |r| r.get(0)).unwrap();
        assert_eq!(orphaned, 0);

        // A second start: no new workspace, nobody moved.
        move_project(&c, "p4", UNASSIGNED).unwrap();
        db::migrate_for_tests(&c);
        assert_eq!(list(&c).unwrap().workspaces.len(), 3);
        assert_eq!(placement(&c)["p4"], "Unassigned");
    }

    /// Names are unique ignoring case, whatever the alphabet; Unassigned
    /// is neither renamed nor deleted.
    #[test]
    fn names_are_unique_ignoring_case() {
        let c = mem();
        let a = create(&c, "  Example Corp ").unwrap();
        assert_eq!(a.name, "Example Corp");
        assert!(create(&c, "example CORP").unwrap_err().contains("already"));
        assert!(create(&c, "unassigned").unwrap_err().contains("already"));
        create(&c, "Ärger GmbH").unwrap();
        assert!(
            create(&c, "ärger gmbh").unwrap_err().contains("already"),
            "case folded beyond ASCII"
        );
        assert!(create(&c, "   ").is_err());
        assert!(create(&c, &"x".repeat(81)).is_err());
        assert!(create(&c, "a\nb").is_err());

        let b = create(&c, "Other Org").unwrap();
        assert!(rename(&c, &b.id, "EXAMPLE corp")
            .unwrap_err()
            .contains("already"));
        rename(&c, &a.id, "EXAMPLE CORP").unwrap();
        assert_eq!(
            list(&c)
                .unwrap()
                .workspaces
                .iter()
                .find(|w| w.id == a.id)
                .unwrap()
                .name,
            "EXAMPLE CORP",
            "its own name in another case"
        );
        assert!(rename(&c, UNASSIGNED, "Mine").is_err());
        assert!(delete(&c, &data_folder(), UNASSIGNED).is_err());
        assert!(rename(&c, "gone", "Gone")
            .unwrap_err()
            .contains("no longer"));
    }

    /// A project made by a save goes where the page said, or into
    /// Unassigned; a later save never moves it, and only a move does.
    #[test]
    fn a_save_places_a_new_project_and_never_moves_one() {
        let c = mem();
        let ws = create(&c, "Example Corp").unwrap();
        db::save_project_into(&c, &pkg("p1", "", 1), None, Some(&ws.id)).unwrap();
        db::save_project_over(&c, &pkg("p2", "", 1), None).unwrap();
        assert_eq!(
            workspace_of(&c, "p1").unwrap().as_deref(),
            Some(ws.id.as_str())
        );
        assert_eq!(workspace_of(&c, "p2").unwrap().as_deref(), Some(UNASSIGNED));

        db::save_project_over(&c, &pkg("p1", "", 2), Some(1)).unwrap();
        db::save_project_into(&c, &pkg("p2", "", 2), Some(1), Some(&ws.id)).unwrap();
        assert_eq!(
            workspace_of(&c, "p1").unwrap().as_deref(),
            Some(ws.id.as_str()),
            "a save does not clear it"
        );
        assert_eq!(
            workspace_of(&c, "p2").unwrap().as_deref(),
            Some(UNASSIGNED),
            "a save does not move it"
        );

        move_project(&c, "p2", &ws.id).unwrap();
        assert_eq!(
            workspace_of(&c, "p2").unwrap().as_deref(),
            Some(ws.id.as_str())
        );
        assert!(move_project(&c, "p2", "gone")
            .unwrap_err()
            .contains("workspace"));
        assert!(move_project(&c, "nobody", &ws.id)
            .unwrap_err()
            .contains("project"));
    }

    /// One row in `table` for `project`, whatever its columns: a value of
    /// the column's type in each, distinct from every other row's, so no
    /// unique index refuses it.
    fn fill(c: &Connection, table: &str, project: &str, n: &mut i64) {
        let cols: Vec<(String, String, i64)> = {
            let mut stmt = c
                .prepare(&format!(
                    "SELECT name, type, pk FROM pragma_table_info('{table}')"
                ))
                .unwrap();
            let rows = stmt
                .query_map([], |r| {
                    Ok((r.get(0)?, r.get::<_, String>(1)?.to_uppercase(), r.get(2)?))
                })
                .unwrap();
            rows.map(Result::unwrap).collect()
        };
        let pk_count = cols.iter().filter(|c| c.2 > 0).count();
        let mut names = Vec::new();
        let mut values: Vec<rusqlite::types::Value> = Vec::new();
        for (name, ty, pk) in &cols {
            *n += 1;
            let value = if name == "project_id" {
                rusqlite::types::Value::Text(project.into())
            } else if name == "workspace_id" {
                // A row that names its project is that project's alone; a
                // login is a project's or a workspace's, never both.
                rusqlite::types::Value::Text(String::new())
            } else if table == "syslog_forward" && name == "transport" {
                // One of the transports the table allows.
                rusqlite::types::Value::Text("tls".into())
            } else if name == "sealed_by" {
                // Sealed under the vault's key, as a project's login is.
                rusqlite::types::Value::Text(String::new())
            } else if *pk > 0 && pk_count == 1 && ty == "INTEGER" {
                continue;
            } else {
                match ty.as_str() {
                    t if t.contains("INT") => rusqlite::types::Value::Integer(*n),
                    t if t.contains("REAL") => rusqlite::types::Value::Real(*n as f64),
                    t if t.contains("BLOB") => {
                        rusqlite::types::Value::Blob(n.to_le_bytes().to_vec())
                    }
                    _ => rusqlite::types::Value::Text(format!("{project}-{name}-{n}")),
                }
            };
            names.push(format!("\"{name}\""));
            values.push(value);
        }
        let marks = (1..=names.len())
            .map(|i| format!("?{i}"))
            .collect::<Vec<_>>()
            .join(",");
        c.execute(
            &format!(
                "INSERT INTO \"{table}\" ({}) VALUES ({marks})",
                names.join(",")
            ),
            rusqlite::params_from_iter(values),
        )
        .unwrap_or_else(|e| panic!("a row in {table}: {e}"));
    }

    /// Every table with a `project_id` column.
    fn project_tables(c: &Connection) -> Vec<String> {
        let mut stmt = c
            .prepare("SELECT m.name FROM sqlite_master m WHERE m.type = 'table' AND EXISTS (SELECT 1 FROM pragma_table_info(m.name) p WHERE p.name = 'project_id') ORDER BY m.name")
            .unwrap();
        let rows = stmt.query_map([], |r| r.get(0)).unwrap();
        rows.map(Result::unwrap).collect()
    }

    /// Deleting a workspace leaves no row in any table keyed by project in
    /// any of its projects, nor what hangs off those rows, nor their
    /// diagnostic and project folders; another workspace keeps all of its.
    #[test]
    fn a_deleted_workspace_leaves_nothing_of_its_projects() {
        let c = mem();
        let data = data_folder();
        let going = create(&c, "Example Corp").unwrap();
        let staying = create(&c, "Other Org").unwrap();
        let outside = data_folder();
        let mut n = 0;
        let tables = project_tables(&c);
        assert!(tables.len() >= 10, "{tables:?}");
        for (project, ws) in [("pa", &going.id), ("pb", &going.id), ("pc", &staying.id)] {
            db::save_project_into(&c, &pkg(project, "", 1), None, Some(ws)).unwrap();
            c.pragma_update(None, "foreign_keys", "OFF").unwrap();
            for t in &tables {
                if t != "projects" {
                    fill(&c, t, project, &mut n);
                }
            }
            c.pragma_update(None, "foreign_keys", "ON").unwrap();
            // What hangs off a row by its own key, not by project.
            let diag = data.join("diagnostics").join(format!("run-{project}"));
            std::fs::create_dir_all(&diag).unwrap();
            crate::collection_db::open_run(
                &c,
                &format!("run-{project}"),
                project,
                "192.0.2.1",
                false,
                Some(&diag.to_string_lossy()),
                "live",
            )
            .unwrap();
            c.execute("INSERT INTO collection_devices (run_id, device_id, host, collected_at) VALUES (?1, 'd1', '192.0.2.1', 1)", params![format!("run-{project}")]).unwrap();
            db::open_session(&c, &format!("s-{project}"), project, "").unwrap();
            c.execute("INSERT INTO probe_samples (session_id, probe_id, timestamp_ms, status, outcome) VALUES (?1, 'probe', 1, 'healthy', 'success')", params![format!("s-{project}")]).unwrap();
            db::open_crawl_run(&c, &format!("crawl-{project}"), project, 1, "192.0.2.1").unwrap();
            db::append_crawl_device(&c, &format!("crawl-{project}"), "{}").unwrap();
            std::fs::create_dir_all(db::project_dir_in(&data, project)).unwrap();
            std::fs::write(db::project_dir_in(&data, project).join("capture.txt"), "x").unwrap();
            // Its chain of the ledger, as the application writes it.
            for i in 0..3 {
                let record = crate::mcp::ledger::Record {
                    at_ms: 1 + i,
                    kind: "note".into(),
                    project_id: Some(project.into()),
                    actor: "app".into(),
                    body: serde_json::json!({ "device": format!("{project}-SW{i}") }),
                };
                crate::mcp::ledger::append(
                    &c,
                    &crate::mcp::ledger::project_chain(project),
                    &record,
                )
                .unwrap();
            }
        }
        // A row that names a folder outside, or climbs out, is not followed.
        std::fs::create_dir_all(outside.join("keep")).unwrap();
        crate::collection_db::open_run(
            &c,
            "run-outside",
            "pa",
            "192.0.2.1",
            false,
            Some(&outside.join("keep").to_string_lossy()),
            "live",
        )
        .unwrap();
        let climbing = data
            .join("diagnostics")
            .join("..")
            .join("..")
            .join(outside.file_name().unwrap())
            .join("keep");
        crate::collection_db::open_run(
            &c,
            "run-climbing",
            "pb",
            "192.0.2.1",
            false,
            Some(&climbing.to_string_lossy()),
            "live",
        )
        .unwrap();

        let count =
            |sql: &str, p: &str| -> i64 { c.query_row(sql, params![p], |r| r.get(0)).unwrap() };
        // Each workspace keeps a login for all its projects.
        let shared = |id: &str| db::StoredCredential {
            id: id.into(),
            label: id.into(),
            kind: "ssh".into(),
            username: "reader".into(),
            secret: (vec![1], vec![2]),
            extra: None,
            detail: String::new(),
            workspace_key: None,
        };
        db::save_credential_of(
            &c,
            &db::LoginOwner::Workspace(going.id.clone()),
            &shared("going-login"),
            1,
        )
        .unwrap();
        db::save_credential_of(
            &c,
            &db::LoginOwner::Workspace(staying.id.clone()),
            &shared("staying-login"),
            1,
        )
        .unwrap();
        // And settings of its own.
        crate::workspace_settings::set(
            &c,
            &going.id,
            crate::workspace_settings::LOCAL_ONLY,
            Some("1"),
        )
        .unwrap();
        crate::workspace_settings::set(
            &c,
            &staying.id,
            crate::workspace_settings::LOCAL_ONLY,
            Some("1"),
        )
        .unwrap();

        let mut went = delete(&c, &data, &going.id).unwrap();
        went.sort();
        assert_eq!(went, ["pa", "pb"]);
        assert_eq!(
            count(
                "SELECT count(*) FROM credentials WHERE workspace_id = ?1",
                &going.id
            ),
            0,
            "the workspace's logins went with it"
        );
        assert!(
            db::credential_of(
                &c,
                &db::LoginOwner::Workspace(staying.id.clone()),
                "staying-login"
            )
            .unwrap()
            .is_some(),
            "the other's stay"
        );
        assert!(
            crate::workspace_settings::settings_of(&c, &going.id)
                .unwrap()
                .is_empty(),
            "the workspace's settings went with it"
        );
        assert!(
            crate::workspace_settings::is_on(
                &c,
                &staying.id,
                crate::workspace_settings::LOCAL_ONLY
            )
            .unwrap(),
            "the other's stay"
        );

        for t in &tables {
            let col = if t == "projects" { "id" } else { "project_id" };
            for p in ["pa", "pb"] {
                // The ledger is append-only and keeps a deleted project's
                // records, their content erased; every other table lets
                // them go.
                let kept = count(&format!("SELECT count(*) FROM \"{t}\" WHERE {col} = ?1"), p);
                if t == "ledger" {
                    assert!(kept > 0, "the ledger lost {p}'s records");
                } else {
                    assert_eq!(kept, 0, "{t} kept {p}");
                }
            }
            assert!(
                count(
                    &format!("SELECT count(*) FROM \"{t}\" WHERE {col} = ?1"),
                    "pc"
                ) > 0,
                "{t} lost the other workspace's"
            );
        }
        for p in ["pa", "pb"] {
            let chain = crate::mcp::ledger::project_chain(p);
            let v = crate::mcp::ledger::verify(&c, &chain).unwrap();
            assert!(v.ok(), "{p}'s chain still verifies: {v:?}");
            assert_eq!(
                v.erased.len(),
                3,
                "every body of {p}'s chain is erased and shown as erased"
            );
            assert_eq!(
                count(
                    "SELECT count(*) FROM ledger_body WHERE chain = ?1 AND body LIKE '%SW%'",
                    &chain
                ),
                0,
                "nothing of {p}'s content stays"
            );
            assert_eq!(count("SELECT count(*) FROM ledger l JOIN ledger_body b USING (chain, seq) WHERE l.chain = 'app' AND l.kind = 'project_deleted' AND b.body LIKE '%' || ?1 || '%'", &chain), 1, "a tombstone for {p}");
        }
        let other =
            crate::mcp::ledger::verify(&c, &crate::mcp::ledger::project_chain("pc")).unwrap();
        assert!(
            other.ok() && other.erased.is_empty(),
            "the other workspace's chain is untouched"
        );
        assert!(
            crate::mcp::ledger::verify(&c, crate::mcp::ledger::APP_CHAIN)
                .unwrap()
                .ok()
        );
        for (child, key) in [
            ("collection_devices", "run_id"),
            ("probe_samples", "session_id"),
            ("crawl_run_devices", "run_id"),
        ] {
            for p in ["pa", "pb"] {
                let prefix = match child {
                    "collection_devices" => "run-",
                    "probe_samples" => "s-",
                    _ => "crawl-",
                };
                assert_eq!(
                    count(
                        &format!("SELECT count(*) FROM {child} WHERE {key} = ?1"),
                        &format!("{prefix}{p}")
                    ),
                    0,
                    "{child} kept {p}'s"
                );
            }
        }
        assert!(!data.join("diagnostics").join("run-pa").exists());
        assert!(!data.join("diagnostics").join("run-pb").exists());
        assert!(!db::project_dir_in(&data, "pa").exists());
        assert!(!db::project_dir_in(&data, "pb").exists());
        assert!(
            data.join("diagnostics").join("run-pc").exists(),
            "the other workspace's folders stay"
        );
        assert!(db::project_dir_in(&data, "pc").exists());
        assert!(
            outside.join("keep").exists(),
            "a folder outside the data folder is never removed"
        );
        assert!(!exists(&c, &going.id).unwrap());
        assert_eq!(
            workspace_of(&c, "pc").unwrap().as_deref(),
            Some(staying.id.as_str())
        );
        assert!(delete(&c, &data, &going.id)
            .unwrap_err()
            .contains("no longer"));
        let _ = std::fs::remove_dir_all(&data);
        let _ = std::fs::remove_dir_all(&outside);
    }

    /// Deleting one project goes through the same helper and takes its
    /// folders too.
    #[test]
    fn one_project_removed_everywhere() {
        let c = mem();
        let data = data_folder();
        db::save_project_over(&c, &pkg("pa", "", 1), None).unwrap();
        let diag = data.join("diagnostics").join("run-pa");
        std::fs::create_dir_all(&diag).unwrap();
        crate::collection_db::open_run(
            &c,
            "run-pa",
            "pa",
            "192.0.2.1",
            false,
            Some(&diag.to_string_lossy()),
            "live",
        )
        .unwrap();
        std::fs::create_dir_all(db::project_dir_in(&data, "pa")).unwrap();
        let chain = crate::mcp::ledger::project_chain("pa");
        let record = crate::mcp::ledger::Record {
            at_ms: 1,
            kind: "note".into(),
            project_id: Some("pa".into()),
            actor: "app".into(),
            body: serde_json::json!({ "note": "SW-EXAMPLE-1" }),
        };
        crate::mcp::ledger::append(&c, &chain, &record).unwrap();
        let head: String = c
            .query_row(
                "SELECT hash FROM ledger WHERE chain = ?1 AND seq = 1",
                params![chain],
                |r| r.get(0),
            )
            .unwrap();
        remove_project_everywhere(&c, &data, "pa").unwrap();
        assert!(db::load_project(&c, "pa").unwrap().is_none());
        // The ledger keeps the project's chain after it is deleted: the
        // record, whose content is erased, and the erasure that says so.
        let kept: Vec<(i64, String)> = c
            .prepare("SELECT seq, kind FROM ledger WHERE chain = ?1 ORDER BY seq")
            .unwrap()
            .query_map(params![chain], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(
            kept,
            [
                (1, "note".to_string()),
                (2, crate::mcp::ledger::ERASED_KIND.to_string())
            ]
        );
        assert_eq!(
            c.query_row(
                "SELECT hash FROM ledger WHERE chain = ?1 AND seq = 1",
                params![chain],
                |r| r.get::<_, String>(0)
            )
            .unwrap(),
            head,
            "the record's hash is kept"
        );
        let v = crate::mcp::ledger::verify(&c, &chain).unwrap();
        assert!(v.ok(), "the deleted project's chain still verifies: {v:?}");
        assert_eq!(
            v.erased,
            [crate::mcp::ledger::ErasedBody {
                seq: 1,
                reason: crate::mcp::ledger::DELETED_REASON.into()
            }]
        );
        let body: String = c
            .query_row(
                "SELECT body FROM ledger_body WHERE chain = ?1 AND seq = 1",
                params![chain],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(body, "", "none of its content remains");
        // The tombstone on the application's chain: the chain, its count and
        // its head.
        let records = crate::mcp::ledger::records(&c, crate::mcp::ledger::APP_CHAIN).unwrap();
        let (_, kind, actor, tomb) = records.last().unwrap();
        assert_eq!(
            (kind.as_str(), actor.as_str()),
            (
                crate::mcp::ledger::DELETED_KIND,
                crate::mcp::ledger::ENGINEER
            )
        );
        let new_head: String = c
            .query_row(
                "SELECT hash FROM ledger WHERE chain = ?1 AND seq = 2",
                params![chain],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            (
                tomb["chain"].as_str(),
                tomb["records"].as_i64(),
                tomb["erasedBodies"].as_i64()
            ),
            (Some(chain.as_str()), Some(2), Some(1))
        );
        assert_eq!(
            (tomb["head"]["seq"].as_i64(), tomb["head"]["hash"].as_str()),
            (Some(2), Some(new_head.as_str()))
        );
        assert!(
            crate::mcp::ledger::verify(&c, crate::mcp::ledger::APP_CHAIN)
                .unwrap()
                .ok()
        );
        assert!(!diag.exists());
        assert!(!db::project_dir_in(&data, "pa").exists());
        assert!(
            data.join("projects").exists(),
            "never the projects folder itself"
        );
        let _ = std::fs::remove_dir_all(&data);
    }

    /// A project whose workspace is gone, from before deletion took its
    /// projects with it or from a failure, is put in Unassigned at the
    /// next start; Unassigned itself comes back if it went.
    #[test]
    fn orphans_are_put_in_unassigned() {
        let c = mem();
        let ws = create(&c, "Example Corp").unwrap();
        db::save_project_into(&c, &pkg("pa", "", 1), None, Some(&ws.id)).unwrap();
        db::save_project_over(&c, &pkg("pb", "", 1), None).unwrap();
        c.execute("DELETE FROM workspaces", []).unwrap();
        assert_eq!(
            db::purge_orphans(&c).unwrap(),
            1,
            "the one whose workspace went; Unassigned is back for the other"
        );
        assert_eq!(workspace_of(&c, "pa").unwrap().as_deref(), Some(UNASSIGNED));
        assert!(exists(&c, UNASSIGNED).unwrap());
        assert!(
            db::load_project(&c, "pa").unwrap().is_some(),
            "moved, never deleted"
        );
        assert_eq!(db::purge_orphans(&c).unwrap(), 0);
    }

    /// A workspace that went without its logins, through a failure, does
    /// not leave them behind: no project could use them again.
    #[test]
    fn a_gone_workspaces_logins_go_at_the_next_start() {
        let c = mem();
        let ws = create(&c, "Example Corp").unwrap();
        let kept = create(&c, "Other Org").unwrap();
        let login = db::StoredCredential {
            id: "x".into(),
            label: "x".into(),
            kind: "ssh".into(),
            username: "u".into(),
            secret: (vec![1], vec![2]),
            extra: None,
            detail: String::new(),
            workspace_key: None,
        };
        db::save_credential_of(&c, &db::LoginOwner::Workspace(ws.id.clone()), &login, 1).unwrap();
        db::save_credential_of(&c, &db::LoginOwner::Workspace(kept.id.clone()), &login, 1).unwrap();
        db::save_credential(&c, "pa", &login, 1).unwrap();
        c.execute("DELETE FROM workspaces WHERE id = ?1", params![ws.id])
            .unwrap();
        assert_eq!(db::purge_orphans(&c).unwrap(), 1);
        assert!(
            db::credential_of(&c, &db::LoginOwner::Workspace(ws.id), "x")
                .unwrap()
                .is_none()
        );
        assert!(
            db::credential_of(&c, &db::LoginOwner::Workspace(kept.id), "x")
                .unwrap()
                .is_some()
        );
        assert!(
            db::credential_of(&c, &db::LoginOwner::Project("pa".into()), "x")
                .unwrap()
                .is_some()
        );
        assert_eq!(db::purge_orphans(&c).unwrap(), 0);
    }

    /// A workspace that went without its rows, through a failure: at the
    /// next start its settings and its logins go and its project moves to
    /// Unassigned, while the project's chain of the ledger is left as it
    /// was, since the project itself is still there.
    #[test]
    fn a_gone_workspaces_settings_and_logins_go_and_the_ledger_stays() {
        let c = mem();
        let ws = create(&c, "Example Corp").unwrap();
        db::save_project_into(&c, &pkg("pa", "", 1), None, Some(&ws.id)).unwrap();
        crate::workspace_settings::set(
            &c,
            &ws.id,
            crate::workspace_settings::LOCAL_ONLY,
            Some("1"),
        )
        .unwrap();
        let login = db::StoredCredential {
            id: "x".into(),
            label: "x".into(),
            kind: "ssh".into(),
            username: "u".into(),
            secret: (vec![1], vec![2]),
            extra: None,
            detail: String::new(),
            workspace_key: None,
        };
        db::save_credential_of(&c, &db::LoginOwner::Workspace(ws.id.clone()), &login, 1).unwrap();
        let chain = crate::mcp::ledger::project_chain("pa");
        for i in 0..2 {
            let record = crate::mcp::ledger::Record {
                at_ms: 1 + i,
                kind: "note".into(),
                project_id: Some("pa".into()),
                actor: "app".into(),
                body: serde_json::json!({ "n": i }),
            };
            crate::mcp::ledger::append(&c, &chain, &record).unwrap();
        }
        let ledger = |c: &Connection| -> (i64, i64) {
            let rows = c
                .query_row(
                    "SELECT count(*) FROM ledger WHERE chain = ?1",
                    params![chain],
                    |r| r.get(0),
                )
                .unwrap();
            let bodies = c
                .query_row(
                    "SELECT count(*) FROM ledger_body WHERE chain = ?1",
                    params![chain],
                    |r| r.get(0),
                )
                .unwrap();
            (rows, bodies)
        };
        let before = ledger(&c);
        c.execute("DELETE FROM workspaces WHERE id = ?1", params![ws.id])
            .unwrap();
        assert_eq!(
            db::purge_orphans(&c).unwrap(),
            3,
            "the project moved, its workspace's setting and login gone"
        );
        assert!(crate::workspace_settings::settings_of(&c, &ws.id)
            .unwrap()
            .is_empty());
        assert!(
            db::credential_of(&c, &db::LoginOwner::Workspace(ws.id), "x")
                .unwrap()
                .is_none()
        );
        assert_eq!(ledger(&c), before, "the ledger is left alone");
        assert!(crate::mcp::ledger::verify(&c, &chain).unwrap().ok());
        assert_eq!(db::purge_orphans(&c).unwrap(), 0);
    }

    /// A row put in place without naming a workspace, as many tests do,
    /// lands in Unassigned.
    #[test]
    fn a_project_inserted_bare_is_in_unassigned() {
        let c = mem();
        c.execute(
            "INSERT INTO projects (id, name, created_at, updated_at) VALUES ('p1', 'P', 0, 0)",
            [],
        )
        .unwrap();
        assert_eq!(workspace_of(&c, "p1").unwrap().as_deref(), Some(UNASSIGNED));
    }
}
