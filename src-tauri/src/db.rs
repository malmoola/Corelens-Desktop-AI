//! Local SQLite persistence. One database per installation, under
//! %LOCALAPPDATA%\Corelens Desktop AI\corelens.db. No server, no network.
//!
//! Storage strategy: project *metadata*, *sessions*, *events* and *samples* are
//! normalized because they are queried, filtered and exported. The diagram
//! itself (nodes, links, notes, probes, canvas settings) is stored as one
//! versioned JSON document per project, because it is always read and written
//! whole, and because a single document keeps undo/redo, export and schema
//! migration straightforward.

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const SCHEMA_VERSION: i64 = 39;
/// Bumped whenever the diagram document shape changes; the frontend migrates.
pub const DOCUMENT_VERSION: i64 = 1;

#[derive(Debug, Clone, Serialize, Deserialize)]
// Sent by the webview; a field this does not declare is refused.
#[serde(deny_unknown_fields)]
pub struct ProjectMeta {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub customer: String,
    #[serde(default)]
    pub site: String,
    #[serde(default)]
    pub ticket: String,
    #[serde(default)]
    pub engineer: String,
    #[serde(default)]
    pub description: String,
    pub created_at: i64,
    pub updated_at: i64,
    #[serde(default)]
    pub archived: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectPackage {
    pub meta: ProjectMeta,
    pub document_version: i64,
    /// Opaque to Rust: the frontend owns the diagram shape.
    pub document: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EventRow {
    pub id: String,
    pub project_id: String,
    pub session_id: Option<String>,
    pub timestamp_ms: i64,
    pub object_type: String,
    pub object_id: String,
    pub object_name: String,
    pub event_type: String,
    pub previous_status: Option<String>,
    pub current_status: Option<String>,
    pub probe_type: Option<String>,
    pub target: Option<String>,
    pub rtt_ms: Option<f64>,
    pub message: String,
}

/// Where this platform keeps an application's data.
///
/// A parameter rather than a `cfg!`, so every platform's answer can be
/// asserted from any machine. Was a platform branch no test here could
/// see, wrong on macOS for months; this is the same shape of decision and gets
/// the same treatment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DataHome {
    /// `%LOCALAPPDATA%`.
    Windows,
    /// `~/Library/Application Support`, which is where a Mac keeps this and,
    /// unlike a dotfolder, a place Finder will show.
    MacOs,
    /// `$XDG_DATA_HOME`, else `~/.local/share`.
    Xdg,
}

impl DataHome {
    fn here() -> Self {
        if cfg!(windows) {
            DataHome::Windows
        } else if cfg!(target_os = "macos") {
            DataHome::MacOs
        } else {
            DataHome::Xdg
        }
    }
}

fn base_dir_for(
    home: DataHome,
    local_app_data: Option<PathBuf>,
    xdg_data_home: Option<PathBuf>,
    user_home: Option<PathBuf>,
) -> Option<PathBuf> {
    match home {
        DataHome::Windows => local_app_data,
        DataHome::MacOs => user_home.map(|h| h.join("Library/Application Support")),
        DataHome::Xdg => xdg_data_home.or_else(|| user_home.map(|h| h.join(".local/share"))),
    }
}

/// The folder under the platform's data home that holds everything the
/// operator types: the database, logs, transcripts, diagnostics.
pub const DATA_FOLDER: &str = "Corelens Desktop AI";
/// The database inside it.
pub const DB_FILE: &str = "corelens.db";

/// The names the app had before, newest first, each with the stem its
/// database file carried. Their folders are read once, on the first start
/// under the current name, and never written to again.
const PREVIOUS_NAMES: &[(&str, &str)] = &[("Coreview", "coreview"), ("LiveTopo", "livetopo")];

/// The data folder, without carrying anything across from an earlier
/// name: what the MCP process uses, which must never copy or create a
/// data folder of its own accord.
pub fn data_dir_as_it_is() -> PathBuf {
    base_dir_for(
        DataHome::here(),
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from),
        std::env::var_os("XDG_DATA_HOME").map(PathBuf::from),
        std::env::var_os("HOME").map(PathBuf::from),
    )
    .unwrap_or_else(|| PathBuf::from("."))
    .join(DATA_FOLDER)
}

pub fn data_dir() -> PathBuf {
    let base = base_dir_for(
        DataHome::here(),
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from),
        std::env::var_os("XDG_DATA_HOME").map(PathBuf::from),
        std::env::var_os("HOME").map(PathBuf::from),
    )
    .unwrap_or_else(|| PathBuf::from("."));
    let dir = base.join(DATA_FOLDER);
    // Everything a Mac wrote before Application Support was used went to the
    // XDG folder, and that includes the database.
    let earlier_mac_home = if DataHome::here() == DataHome::MacOs {
        dirs_next_local()
    } else {
        None
    };
    adopt_previous(&base, earlier_mac_home.as_deref(), &dir);
    dir
}

/// Carries the newest data folder an earlier name left behind into the
/// current one.
///
/// Renaming the product without this would leave every project on disk but
/// invisible, which looks exactly like data loss. Deliberately conservative:
/// it acts only when the current folder does not exist at all, so it can
/// never overwrite newer data, and it copies rather than moves — the old
/// folder is still there, untouched, for the earlier version to open if it
/// is reinstalled. A failure is silent on purpose; a first run that starts
/// empty is recoverable, one that refuses to start is not.
fn adopt_previous(base: &Path, earlier_mac_home: Option<&Path>, new_dir: &Path) {
    for (folder, stem) in PREVIOUS_NAMES {
        for home in std::iter::once(base).chain(earlier_mac_home) {
            let old_dir = home.join(folder);
            if new_dir.exists() {
                return;
            }
            if old_dir.is_dir() {
                adopt_renamed(&old_dir, new_dir, stem);
            }
        }
    }
}

/// Copies a whole data folder across, once, and never over anything already
/// there — so a later run cannot overwrite newer data with older.
fn adopt_from(old_dir: &Path, new_dir: &Path) {
    if new_dir.exists() || !old_dir.is_dir() {
        return;
    }
    if std::fs::create_dir_all(new_dir).is_err() {
        return;
    }
    let Ok(entries) = std::fs::read_dir(old_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let to = new_dir.join(entry.file_name());
        if kind.is_dir() {
            // Logs and transcripts live in subfolders, and a half-copied
            // folder is worse than an uncopied one.
            adopt_from(&entry.path(), &to);
        } else if kind.is_file() {
            let _ = std::fs::copy(entry.path(), to);
        }
    }
}

/// `adopt_from`, with the database renamed on the way.
///
/// The database file was renamed along with everything else, so the copy has
/// to be renamed too. Copying `coreview.db` verbatim leaves it sitting next to
/// a freshly created empty `corelens.db`, which is the data loss this exists
/// to prevent. The `-wal` and `-shm` siblings are carried under the same
/// mapping so SQLite sees a coherent set rather than a database with a
/// stranded journal.
fn adopt_renamed(old_dir: &Path, new_dir: &Path, old_stem: &str) {
    if new_dir.exists() || !old_dir.is_dir() {
        return;
    }
    if std::fs::create_dir_all(new_dir).is_err() {
        return;
    }
    let Ok(entries) = std::fs::read_dir(old_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let name = entry.file_name().to_string_lossy().into_owned();
        let to = new_dir.join(renamed_db_file(&name, old_stem));
        if kind.is_dir() {
            adopt_from(&entry.path(), &to);
        } else if kind.is_file() {
            let _ = std::fs::copy(entry.path(), to);
        }
    }
}

/// The database and its journal under the current name; anything else as it
/// was.
fn renamed_db_file(name: &str, old_stem: &str) -> String {
    match name.strip_prefix(old_stem) {
        Some(rest) if rest.starts_with(".db") => {
            format!("{}{rest}", DB_FILE.trim_end_matches(".db"))
        }
        _ => name.to_string(),
    }
}

/// The bundle identifier, which names the folder the window's own storage
/// lives in: view settings, undo history, recovery copies.
pub const IDENTIFIER: &str = "com.ritajit.corelens-desktop-ai";
/// The identifiers the app had before.
const PREVIOUS_IDENTIFIERS: &[&str] = &["net.coreview.app"];

/// Where the webview keeps its storage, per platform: WebView2's profile
/// under `%LOCALAPPDATA%`, WebKitGTK's under the XDG data home, WKWebView's
/// under `~/Library/WebKit`. Each is a folder named by the identifier.
fn webview_homes(
    home: DataHome,
    local_app_data: Option<PathBuf>,
    xdg_data_home: Option<PathBuf>,
    user_home: Option<PathBuf>,
) -> Option<PathBuf> {
    match home {
        DataHome::MacOs => user_home.map(|h| h.join("Library/WebKit")),
        _ => base_dir_for(home, local_app_data, xdg_data_home, user_home),
    }
}

/// Carries the window's storage from an earlier identifier, before the
/// window opens.
///
/// A new identifier is a new, empty webview profile: without this the
/// remembered view settings, every project's undo history and any
/// recovery copy would be gone the first time the renamed app starts. Same
/// rules as the data folder — once, copied, never over anything there.
pub fn adopt_webview_data() {
    let Some(home) = webview_homes(
        DataHome::here(),
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from),
        std::env::var_os("XDG_DATA_HOME").map(PathBuf::from),
        std::env::var_os("HOME").map(PathBuf::from),
    ) else {
        return;
    };
    adopt_webview_from(&home);
}

fn adopt_webview_from(home: &Path) {
    let new_dir = home.join(IDENTIFIER);
    for old in PREVIOUS_IDENTIFIERS {
        if new_dir.exists() {
            return;
        }
        adopt_from(&home.join(old), &new_dir);
    }
}

fn dirs_next_local() -> Option<PathBuf> {
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
}

/// Restricts the database to its owner.
///
/// It holds encrypted credentials, and while the encryption is what actually
/// protects them, a world-readable file hands an attacker the ciphertext and
/// the salt to work on offline at their leisure. Best effort: on Windows the
/// file inherits the folder's ACL, which is that platform's answer to the same
/// question.
/// Where one project's own files are kept — diagnostics, debug logs, login
/// transcripts: everything a run writes that names that customer's devices.
/// One folder per project so that deleting the project deletes them, and so
/// that no run's files sit beside another customer's.
pub fn project_dir(project: &str) -> PathBuf {
    project_dir_in(&data_dir(), project)
}

/// [`project_dir`] under a data folder given, not looked up.
pub fn project_dir_in(data: &Path, project: &str) -> PathBuf {
    let safe: String = project
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    data.join("projects").join(if safe.is_empty() {
        "_".to_string()
    } else {
        safe
    })
}

/// Makes a file readable by its owner alone, where the system has such a
/// thing. For anything that holds what a device said.
pub fn owner_only(path: &Path) {
    restrict(path)
}

fn restrict(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    let _ = path;
}

pub fn open(path: &Path) -> rusqlite::Result<Connection> {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let conn = Connection::open(path)?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    // What is deleted is overwritten, not only unlinked: a workspace's
    // wrapped key, a login, a project's rows. Without it a deleted row's
    // bytes stay in free space until the page is reused.
    conn.pragma_update(None, "secure_delete", "ON")?;
    migrate(&conn)?;
    // After WAL is enabled, so the sidecar files exist and get the same
    // treatment — a readable -wal is as good as a readable database.
    restrict(path);
    for suffix in ["-wal", "-shm"] {
        let mut sidecar = path.as_os_str().to_owned();
        sidecar.push(suffix);
        let sidecar = std::path::PathBuf::from(sidecar);
        if sidecar.exists() {
            restrict(&sidecar);
        }
    }
    Ok(conn)
}

fn migrate(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        r#"
        CREATE TABLE IF NOT EXISTS schema_info (version INTEGER NOT NULL);

        -- Preferences that must outlive a restart: the folders the user chose
        -- for backups, exports and the icon library. Deliberately a plain
        -- key/value table — these are a handful of paths and flags, and a
        -- typed column per setting would mean a migration for each new one.
        --
        -- Nothing secret goes in here. It is unencrypted, and it lives in the
        -- same database as the projects.
        CREATE TABLE IF NOT EXISTS app_settings (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL
        );

        -- The same, but belonging to one project.
        --
        -- `app_settings` above is a property of this *computer* — where its
        -- icon library is, whether the keychain opens the vault. What was
        -- wrongly kept there too is a property of the *work*: which folder a
        -- customer's backups go in, what the captures are named, which
        -- commands to run. Those followed whoever opened the app into the next
        -- project, which on a tool pointed at several customers' networks is
        -- the leak already ruled out.
        --
        -- Local, not in the document: a customer's folder path must not travel
        -- when the project is exported or sent to a colleague.
        CREATE TABLE IF NOT EXISTS project_settings (
            project_id TEXT NOT NULL,
            key TEXT NOT NULL,
            value TEXT NOT NULL,
            PRIMARY KEY (project_id, key)
        );

        -- The credential vault. Nothing here is readable without the
        -- passphrase, which is not stored: `salt` and `verifier` let a key be
        -- re-derived and checked, and neither reveals anything on its own.
        CREATE TABLE IF NOT EXISTS vault_header (
            id INTEGER PRIMARY KEY CHECK (id = 1),
            salt BLOB NOT NULL,
            verifier BLOB NOT NULL,
            created_ms INTEGER NOT NULL
        );

        -- One saved credential. The username and label are deliberately in
        -- clear: they are not secrets, they are how a person picks the right
        -- credential from a list, and encrypting them would only make the
        -- interface unusable while locked.
        CREATE TABLE IF NOT EXISTS credentials (
            id TEXT NOT NULL,
            label TEXT NOT NULL,
            kind TEXT NOT NULL,
            username TEXT NOT NULL,
            secret_nonce BLOB NOT NULL,
            secret_cipher BLOB NOT NULL,
            -- The second secret: an enable password for SSH, a privacy
            -- password for SNMPv3. Absent when there is none.
            extra_nonce BLOB,
            extra_cipher BLOB,
            -- Algorithm words for SNMPv3, which are not secret.
            detail TEXT NOT NULL DEFAULT '',
            created_ms INTEGER NOT NULL,
            -- Its owner, part of its key: one project's, or every project's
            -- of one workspace, never both. A login is looked up through the
            -- project open, as its own or as its workspace's, so no query
            -- can come back with another project's or another customer's.
            -- Both '' is one left over from before logins had owners, which
            -- nothing lists or opens. Unassigned is no customer and holds
            -- no workspace's logins.
            project_id TEXT NOT NULL DEFAULT '',
            workspace_id TEXT NOT NULL DEFAULT '',
            -- The key its secrets are sealed with: '' for the vault's own,
            -- or the workspace whose key, wrapped in `workspace_keys`,
            -- sealed them, which is only ever the login's own workspace.
            sealed_by TEXT NOT NULL DEFAULT '' CHECK (sealed_by = '' OR sealed_by = workspace_id),
            PRIMARY KEY (project_id, workspace_id, id),
            CHECK ((project_id = '' OR workspace_id = '') AND workspace_id <> 'unassigned')
        );

        -- SSH host keys and pinned certificates, remembered on first contact
        -- so a later change can be refused. Fingerprints only, and each
        -- project's own: the addresses a project has logged in to are that
        -- customer's, and two customers may both have a 10.1.1.1. In this
        -- database rather than the document, so they stay out of anything
        -- exported or shared.
        CREATE TABLE IF NOT EXISTS host_keys (
            project_id TEXT NOT NULL,
            host_id TEXT NOT NULL,
            fingerprint TEXT NOT NULL,
            first_seen_ms INTEGER NOT NULL,
            PRIMARY KEY (project_id, host_id)
        );

        CREATE TABLE IF NOT EXISTS projects (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            customer TEXT NOT NULL DEFAULT '',
            site TEXT NOT NULL DEFAULT '',
            ticket TEXT NOT NULL DEFAULT '',
            engineer TEXT NOT NULL DEFAULT '',
            description TEXT NOT NULL DEFAULT '',
            created_at INTEGER NOT NULL,
            updated_at INTEGER NOT NULL,
            archived INTEGER NOT NULL DEFAULT 0,
            document_version INTEGER NOT NULL DEFAULT 1,
            document TEXT NOT NULL DEFAULT '{}',
            -- Which folder of the project screen it sits in. This
            -- machine's arrangement, never part of the document or a package.
            folder_id TEXT,
            -- The customer workspace it belongs to (see workspaces.rs).
            -- Never cleared by a save; changed only by a move.
            workspace_id TEXT NOT NULL DEFAULT 'unassigned'
        );

        -- Folders on the project screen, nested by parent.
        CREATE TABLE IF NOT EXISTS project_folders (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            parent_id TEXT,
            created_at INTEGER NOT NULL
        );

        CREATE TABLE IF NOT EXISTS validation_sessions (
            id TEXT PRIMARY KEY,
            project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
            started_at INTEGER NOT NULL,
            stopped_at INTEGER,
            operator TEXT NOT NULL DEFAULT '',
            status TEXT NOT NULL DEFAULT 'running'
        );

        CREATE TABLE IF NOT EXISTS events (
            id TEXT PRIMARY KEY,
            project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
            session_id TEXT,
            timestamp_ms INTEGER NOT NULL,
            object_type TEXT NOT NULL,
            object_id TEXT NOT NULL,
            object_name TEXT NOT NULL DEFAULT '',
            event_type TEXT NOT NULL,
            previous_status TEXT,
            current_status TEXT,
            probe_type TEXT,
            target TEXT,
            rtt_ms REAL,
            message TEXT NOT NULL DEFAULT ''
        );
        CREATE INDEX IF NOT EXISTS idx_events_project_time
            ON events(project_id, timestamp_ms DESC);

        CREATE TABLE IF NOT EXISTS probe_samples (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            session_id TEXT NOT NULL,
            probe_id TEXT NOT NULL,
            timestamp_ms INTEGER NOT NULL,
            status TEXT NOT NULL,
            outcome TEXT NOT NULL,
            rtt_ms REAL,
            summary TEXT
        );
        CREATE INDEX IF NOT EXISTS idx_samples_session
            ON probe_samples(session_id, timestamp_ms DESC);
        -- Each crawl's result, so two can be compared.
        -- A run is opened when the crawl starts and closed when it
        -- ends; `status` is running, complete, cancelled or aborted. Devices
        -- go into crawl_run_devices as they are reached, so an unclean exit
        -- keeps what was found. `result` holds the rest of the summary —
        -- failures, neighbours not visited, cancelled — and, for runs written
        -- before schema 3, the devices as well.
        CREATE TABLE IF NOT EXISTS crawl_runs (
            id TEXT PRIMARY KEY,
            project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
            taken_at INTEGER NOT NULL,
            seed TEXT NOT NULL DEFAULT '',
            devices INTEGER NOT NULL DEFAULT 0,
            result TEXT NOT NULL,
            status TEXT NOT NULL DEFAULT 'complete'
        );
        CREATE INDEX IF NOT EXISTS idx_crawl_runs_project ON crawl_runs(project_id, taken_at DESC);
        CREATE TABLE IF NOT EXISTS crawl_run_devices (
            run_id TEXT NOT NULL REFERENCES crawl_runs(id) ON DELETE CASCADE,
            seq INTEGER NOT NULL,
            device TEXT NOT NULL,
            PRIMARY KEY (run_id, seq)
        );

        -- Where a saved credential was offered, and when. Rolled up by
        -- the hour, so a check that reads a device every minute is one row an
        -- hour, not sixty. Kept after the credential is deleted: it is a log.
        CREATE TABLE IF NOT EXISTS credential_use (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            credential_id TEXT NOT NULL,
            label TEXT NOT NULL DEFAULT '',
            purpose TEXT NOT NULL,
            target TEXT NOT NULL,
            first_ms INTEGER NOT NULL,
            last_ms INTEGER NOT NULL,
            uses INTEGER NOT NULL DEFAULT 1,
            -- The project the login was used in; the log is read per project.
            project_id TEXT NOT NULL DEFAULT ''
        );
        CREATE INDEX IF NOT EXISTS idx_credential_use ON credential_use(credential_id, last_ms DESC);

        -- One probe's history, read by time.
        CREATE INDEX IF NOT EXISTS idx_samples_probe
            ON probe_samples(probe_id, timestamp_ms);
        "#,
    )?;

    // Tables that arrived after the base schema was last written are
    // made here too. `apply_migrations` stamps a brand-new database with the
    // current version *without* running its steps, so a table only a
    // migration creates never existed on a fresh install. Both steps are
    // idempotent (IF NOT EXISTS; a column check), so an old database that
    // migrates is unaffected.
    crate::collection_db::discovery_tables(conn)?;
    crate::collection_db::shadow_columns(conn)?;
    crate::collection_db::typed_columns(conn)?;
    crate::collection_db::run_columns(conn)?;
    crate::collection_db::provenance_columns(conn)?;
    crate::collection_db::raw_table(conn)?;
    crate::collection_db::topology_tables(conn)?;
    crate::mcp::audit::tables(conn)?;
    schema_10(conn)?;
    schema_11(conn)?;
    crate::library::tables(conn)?;
    crate::folder_access::table(conn)?;
    crate::ai::transcript::cost_columns(conn)?;
    crate::diagnose::store::pattern_tables(conn)?;
    crate::mcp::investigations::tables(conn)?;
    crate::mcp::investigation_cost::tables(conn)?;
    crate::workspaces::tables(conn)?;
    crate::collection_db::run_marks_table(conn)?;
    crate::mcp::ledger::tables(conn)?;
    crate::mcp::ledger_sign::tables(conn)?;
    crate::licence::marker::table(conn)?;
    crate::workspace_settings::table(conn)?;
    crate::mcp::audit::investigation_column(conn)?;
    workspace_keys_table(conn)?;
    crate::ai::transcript::grounding_column(conn)?;
    crate::mcp::changes::record::tables(conn)?;
    credential_use_per_workspace(conn)?;
    crate::mcp::forward::table(conn)?;
    crate::session_shadow::tables(conn)?;
    crate::sweep_store::tables(conn)?;
    crate::baselines::tables(conn)?;
    accepted_logins_table(conn)?;
    crate::mcp::changes::api::store::tables(conn)?;

    apply_migrations(conn, MIGRATIONS)
}

/// The whole schema on a bare connection, for tests elsewhere in the crate.
#[cfg(test)]
pub fn migrate_for_tests(conn: &Connection) {
    migrate(conn).expect("the schema applies to an empty database");
}

/// One step of the schema's history: the version it brings the database *to*,
/// and what it does. Applied in order, each once, inside one transaction.
type Migration = (i64, fn(&Connection) -> rusqlite::Result<()>);

/// Every migration ever written, oldest first. Adding a column is a new entry
/// here and a bump of `SCHEMA_VERSION`, never an edit to an old one — a
/// database in the field may be at any version in this list.
const MIGRATIONS: &[Migration] = &[
    (2, split_settings_per_project),
    (3, crawl_runs_written_as_they_go),
    (4, projects_in_folders),
    (5, credentials_have_owners),
    (6, crate::collection_db::discovery_tables),
    (7, crate::collection_db::shadow_columns),
    (8, crate::collection_db::topology_tables),
    (9, crate::mcp::audit::tables),
    (10, schema_10),
    (11, schema_11),
    (12, logins_and_host_keys_per_project),
    (13, crate::library::tables),
    (14, crate::folder_access::table),
    (15, crate::ai::transcript::cost_columns),
    (16, crate::diagnose::store::pattern_tables),
    (17, crate::mcp::investigations::tables),
    (18, crate::mcp::investigation_cost::tables),
    (19, install_markers),
    (20, crate::workspaces::schema_20),
    (21, crate::collection_db::run_marks_table),
    (22, crate::mcp::ledger::tables),
    (23, crate::mcp::ledger_sign::tables),
    (24, crate::licence::marker::table),
    (25, crate::workspace_settings::schema_25),
    (26, logins_of_a_workspace),
    (27, crate::mcp::audit::investigation_column),
    (28, crate::workspace_settings::schema_28),
    (29, keys_per_workspace),
    (30, crate::folder_access::schema_30),
    (31, crate::ai::transcript::grounding_column),
    (32, crate::mcp::changes::record::tables),
    (33, credential_use_per_workspace),
    (34, crate::mcp::forward::table),
    (35, crate::session_shadow::tables),
    (36, crate::sweep_store::tables),
    (37, crate::baselines::tables),
    (38, accepted_logins_table),
    (39, crate::mcp::changes::api::store::tables),
];

/// The setting that says the welcome has been seen on this computer.
pub const WELCOME_SEEN_KEY: &str = "welcomeSeen";
/// The setting that holds the last version whose release notes were offered.
pub const LAST_SEEN_VERSION_KEY: &str = "lastSeenVersion";

/// Schema 19: tells an upgrade apart from a first install.
///
/// The welcome and "What's new" both key on settings this version is the
/// first to write, so a copy installed before it has neither and would
/// look new. A database that already holds a project is an upgrade: it is
/// marked as having seen the welcome, and as having seen no release's
/// notes, so this version's are shown once. A database created by this
/// version never runs this step, and one without projects is treated as
/// new. A value already there is kept.
fn install_markers(conn: &Connection) -> rusqlite::Result<()> {
    let used: bool = conn.query_row("SELECT EXISTS (SELECT 1 FROM projects)", [], |r| r.get(0))?;
    if !used {
        return Ok(());
    }
    for (key, value) in [(WELCOME_SEEN_KEY, "1"), (LAST_SEEN_VERSION_KEY, "0")] {
        conn.execute(
            "INSERT OR IGNORE INTO app_settings (key, value) VALUES (?1, ?2)",
            params![key, value],
        )?;
    }
    Ok(())
}

/// Schema 26: a saved login can be a workspace's, for every project of
/// one customer, as well as one project's.
///
/// The owner is part of the key, so the table is made again with the
/// workspace in its key and every login copied across as it was: each
/// stays the project's it was, or left over, with the same sealed bytes.
/// Runs once: a table that already has the column is left alone.
fn logins_of_a_workspace(conn: &Connection) -> rusqlite::Result<()> {
    if columns_of(conn, "credentials")?
        .iter()
        .any(|(name, _)| name == "workspace_id")
    {
        return Ok(());
    }
    conn.execute_batch(
        "CREATE TABLE credentials_with_owners (
            id TEXT NOT NULL, label TEXT NOT NULL, kind TEXT NOT NULL, username TEXT NOT NULL,
            secret_nonce BLOB NOT NULL, secret_cipher BLOB NOT NULL, extra_nonce BLOB, extra_cipher BLOB,
            detail TEXT NOT NULL DEFAULT '', created_ms INTEGER NOT NULL,
            project_id TEXT NOT NULL DEFAULT '', workspace_id TEXT NOT NULL DEFAULT '',
            PRIMARY KEY (project_id, workspace_id, id),
            CHECK ((project_id = '' OR workspace_id = '') AND workspace_id <> 'unassigned'));
         INSERT INTO credentials_with_owners
            (id, label, kind, username, secret_nonce, secret_cipher, extra_nonce, extra_cipher, detail, created_ms, project_id, workspace_id)
         SELECT id, label, kind, username, secret_nonce, secret_cipher, extra_nonce, extra_cipher, detail, created_ms, project_id, ''
           FROM credentials;
         DROP TABLE credentials;
         ALTER TABLE credentials_with_owners RENAME TO credentials;",
    )
}

/// Schema 33: each line of the credential use log says which workspace's
/// login was used, when it was a workspace's, so the workspace's own view
/// can list every use of its logins, from whichever project.
///
/// A line already kept is given the workspace when its login is a
/// workspace's and no other workspace has a login of that id, and the
/// line's project has no login of its own by that id. Runs once: a table
/// that already has the column is left alone.
fn credential_use_per_workspace(conn: &Connection) -> rusqlite::Result<()> {
    if !columns_of(conn, "credential_use")?
        .iter()
        .any(|(name, _)| name == "workspace_id")
    {
        conn.execute(
            "ALTER TABLE credential_use ADD COLUMN workspace_id TEXT NOT NULL DEFAULT ''",
            [],
        )?;
        // Before schema 26 no login was a workspace's, so there is nothing
        // to give a workspace to.
        let workspace_logins = columns_of(conn, "credentials")?
            .iter()
            .any(|(name, _)| name == "workspace_id");
        if workspace_logins {
            conn.execute(
                "UPDATE credential_use SET workspace_id = (SELECT c.workspace_id FROM credentials c WHERE c.id = credential_use.credential_id AND c.workspace_id <> '')
                  WHERE (SELECT count(*) FROM credentials c WHERE c.id = credential_use.credential_id AND c.workspace_id <> '') = 1
                    AND NOT EXISTS (SELECT 1 FROM credentials c WHERE c.id = credential_use.credential_id AND c.workspace_id = '' AND c.project_id = credential_use.project_id)",
                [],
            )?;
        }
    }
    conn.execute("CREATE INDEX IF NOT EXISTS idx_credential_use_workspace ON credential_use(workspace_id, last_ms DESC)", [])?;
    Ok(())
}

/// The keys each workspace's logins are sealed under, each wrapped by the
/// vault's key and bound to its workspace. One per workspace, made the
/// first time one of its logins is sealed; deleting the workspace deletes
/// it, and with it every way to open what it sealed.
fn workspace_keys_table(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS workspace_keys (
            workspace_id TEXT PRIMARY KEY CHECK (workspace_id <> '' AND workspace_id <> 'unassigned'),
            nonce BLOB NOT NULL,
            wrapped BLOB NOT NULL,
            created_ms INTEGER NOT NULL
        );",
    )
}

/// Schema 29: a key per workspace under the vault's.
///
/// Adds the table of wrapped keys, and says of each login which key its
/// secrets are sealed with. Every login there is is still sealed with the
/// vault's key, and says so; the workspaces' logins are sealed again under
/// their workspace's key at the next unlock, which is the first moment the
/// key to open them is in hand. Nothing sealed changes here. Runs once: a
/// table that already has the column is left alone.
fn keys_per_workspace(conn: &Connection) -> rusqlite::Result<()> {
    workspace_keys_table(conn)?;
    if !columns_of(conn, "credentials")?
        .iter()
        .any(|(name, _)| name == "sealed_by")
    {
        conn.execute(
            "ALTER TABLE credentials ADD COLUMN sealed_by TEXT NOT NULL DEFAULT '' CHECK (sealed_by = '' OR sealed_by = workspace_id)",
            [],
        )?;
    }
    Ok(())
}

/// Schema 10: the change record (tier 2) and the chat transcript.
fn schema_10(conn: &Connection) -> rusqlite::Result<()> {
    crate::mcp::changes::store::tables(conn)?;
    crate::ai::transcript::tables(conn)
}

/// Schema 11: Diagnose network's runs.
fn schema_11(conn: &Connection) -> rusqlite::Result<()> {
    crate::diagnose::store::tables(conn)
}

/// The steps that take a database from its version to
/// `SCHEMA_VERSION`, in one transaction with the version bump last.
///
/// Before this the steps and the bump ran bare, so a crash between them left
/// a half-migrated database that the next start would try to migrate again.
/// The one migration that existed was idempotent by luck; the first
/// `ALTER TABLE ADD COLUMN` would not have been. Now either every step lands
/// and the version moves, or nothing does and the next start tries again.
fn apply_migrations(conn: &Connection, steps: &[Migration]) -> rusqlite::Result<()> {
    let tx = conn.unchecked_transaction()?;
    let current: Option<i64> = tx
        .query_row("SELECT version FROM schema_info LIMIT 1", [], |r| r.get(0))
        .optional()?;
    match current {
        None => {
            tx.execute(
                "INSERT INTO schema_info (version) VALUES (?1)",
                params![SCHEMA_VERSION],
            )?;
        }
        Some(v) if v < SCHEMA_VERSION => {
            for (to, step) in steps {
                if v < *to {
                    step(&tx)?;
                }
            }
            tx.execute(
                "UPDATE schema_info SET version = ?1",
                params![SCHEMA_VERSION],
            )?;
        }
        _ => {}
    }
    tx.commit()
}

/// Schema 2: project-shaped settings move out of the machine-wide
/// table and into the project that was using them.
///
/// **Copied to every project that exists, then removed from the shared table.**
/// Before this, every project read one `backupFolder` — so they all had the
/// same one, and copying it to each keeps every existing project exactly as it
/// was. What changes is the future: a project made after this starts with
/// none, instead of inheriting the last one's.
///
/// A fallback would have been less code and would have kept the bug.
fn split_settings_per_project(conn: &Connection) -> rusqlite::Result<()> {
    let shared = all_settings(conn)?;
    let moving: Vec<(&str, &String)> = PROJECT_KEYS
        .iter()
        .filter_map(|k| shared.get(*k).map(|v| (*k, v)))
        .collect();
    if moving.is_empty() {
        return Ok(());
    }

    let ids: Vec<String> = {
        let mut stmt = conn.prepare("SELECT id FROM projects")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        rows.collect::<rusqlite::Result<Vec<String>>>()?
    };

    for id in &ids {
        for (key, value) in &moving {
            // A project that somehow already has its own keeps it.
            conn.execute(
                "INSERT OR IGNORE INTO project_settings (project_id, key, value) VALUES (?1, ?2, ?3)",
                params![id, key, value],
            )?;
        }
    }
    for (key, _) in &moving {
        conn.execute("DELETE FROM app_settings WHERE key = ?1", params![key])?;
    }
    Ok(())
}

/// Schema 3: a run gets a status, and its devices get a table of
/// their own. The table is in the base schema; this adds the column to a
/// database that already had the old `crawl_runs`. Every run written before
/// this is complete by definition, which is the column's default.
///
/// A column that is already there is left alone, so a database whose base
/// schema was built at 3 and then had its version wound back — the upgrade
/// tests do exactly that — migrates cleanly.
fn crawl_runs_written_as_they_go(conn: &Connection) -> rusqlite::Result<()> {
    let has_status = conn
        .prepare("PRAGMA table_info(crawl_runs)")?
        .query_map([], |r| r.get::<_, String>(1))?
        .filter_map(|r| r.ok())
        .any(|name| name == "status");
    if !has_status {
        conn.execute(
            "ALTER TABLE crawl_runs ADD COLUMN status TEXT NOT NULL DEFAULT 'complete'",
            [],
        )?;
    }
    Ok(())
}

/// Schema 4: a project can sit in a folder. The folders table is in
/// the base schema already; what an older database lacks is the column. A
/// column that is already there is left alone, as in schema 3.
fn projects_in_folders(conn: &Connection) -> rusqlite::Result<()> {
    let has = conn
        .prepare("PRAGMA table_info(projects)")?
        .query_map([], |r| r.get::<_, String>(1))?
        .filter_map(|r| r.ok())
        .any(|name| name == "folder_id");
    if !has {
        conn.execute("ALTER TABLE projects ADD COLUMN folder_id TEXT", [])?;
    }
    Ok(())
}

/// Schema 5: a credential knows the project it belongs to. Every one
/// that exists is left unowned; the projects that refer to it keep it.
fn credentials_have_owners(conn: &Connection) -> rusqlite::Result<()> {
    let has = conn
        .prepare("PRAGMA table_info(credentials)")?
        .query_map([], |r| r.get::<_, String>(1))?
        .filter_map(|r| r.ok())
        .any(|name| name == "project_id");
    if !has {
        conn.execute("ALTER TABLE credentials ADD COLUMN project_id TEXT", [])?;
    }
    Ok(())
}

fn columns_of(conn: &Connection, table: &str) -> rusqlite::Result<Vec<(String, i64)>> {
    conn.prepare(&format!("PRAGMA table_info({table})"))?
        .query_map([], |r| Ok((r.get::<_, String>(1)?, r.get::<_, i64>(5)?)))?
        .collect()
}

/// Schema 12: a saved login, a remembered host key and a line of the use log
/// each belong to exactly one project.
///
/// Before this a login had an owner but could also be used by any project
/// whose diagram named it, the start screen listed every one, and host keys
/// were one list for the machine. Now the project is part of the key.
///
/// What an upgrade keeps, so that nothing a project could do yesterday stops
/// working today:
/// - a login stays with the project that owns it;
/// - every other project whose document or settings name it gets a copy of
///   its own (the same sealed bytes — the vault key is the machine's);
/// - a login with no living owner that no project names is kept under no
///   project, where nothing lists or opens it; the start screen says how
///   many there are and can delete them;
/// - a host key goes to each project whose document, settings or crawl
///   results name that address, and to no other. One that no project names
///   is dropped: the next connection to it is first contact.
fn logins_and_host_keys_per_project(conn: &Connection) -> rusqlite::Result<()> {
    let projects: Vec<String> = conn
        .prepare("SELECT id FROM projects")?
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<_>>()?;
    let names = |project: &str, needle: &str| -> rusqlite::Result<bool> {
        if needle.is_empty() {
            return Ok(false);
        }
        let in_document = conn
            .query_row(
                "SELECT 1 FROM projects WHERE id = ?1 AND instr(document, ?2) > 0",
                params![project, needle],
                |_| Ok(()),
            )
            .optional()?
            .is_some();
        if in_document {
            return Ok(true);
        }
        let in_settings = conn
            .query_row("SELECT 1 FROM project_settings WHERE project_id = ?1 AND instr(value, ?2) > 0 LIMIT 1", params![project, needle], |_| Ok(()))
            .optional()?
            .is_some();
        if in_settings {
            return Ok(true);
        }
        Ok(conn
            .query_row(
                "SELECT 1 FROM crawl_runs r LEFT JOIN crawl_run_devices d ON d.run_id = r.id
                  WHERE r.project_id = ?1 AND (instr(r.result, ?2) > 0 OR instr(d.device, ?2) > 0) LIMIT 1",
                params![project, needle],
                |_| Ok(()),
            )
            .optional()?
            .is_some())
    };

    // ---- logins
    let keyed_by_project = columns_of(conn, "credentials")?
        .iter()
        .any(|(name, pk)| name == "project_id" && *pk > 0);
    if !keyed_by_project {
        conn.execute_batch(
            "CREATE TABLE credentials_per_project (
                id TEXT NOT NULL, label TEXT NOT NULL, kind TEXT NOT NULL, username TEXT NOT NULL,
                secret_nonce BLOB NOT NULL, secret_cipher BLOB NOT NULL, extra_nonce BLOB, extra_cipher BLOB,
                detail TEXT NOT NULL DEFAULT '', created_ms INTEGER NOT NULL,
                project_id TEXT NOT NULL DEFAULT '', PRIMARY KEY (project_id, id));",
        )?;
        let copy = "INSERT OR IGNORE INTO credentials_per_project
                      (id, label, kind, username, secret_nonce, secret_cipher, extra_nonce, extra_cipher, detail, created_ms, project_id)
                    SELECT id, label, kind, username, secret_nonce, secret_cipher, extra_nonce, extra_cipher, detail, created_ms, ?2
                      FROM credentials WHERE id = ?1";
        let logins: Vec<(String, Option<String>)> = conn
            .prepare("SELECT id, project_id FROM credentials")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        for (id, owner) in logins {
            let owner = owner.filter(|o| projects.iter().any(|p| p == o));
            let mut placed = false;
            for project in &projects {
                if owner.as_deref() == Some(project) || names(project, &id)? {
                    conn.execute(copy, params![id, project])?;
                    placed = true;
                }
            }
            if !placed {
                conn.execute(copy, params![id, ""])?;
            }
        }
        conn.execute_batch(
            "DROP TABLE credentials; ALTER TABLE credentials_per_project RENAME TO credentials;",
        )?;
    }

    // ---- the use log
    if !columns_of(conn, "credential_use")?
        .iter()
        .any(|(name, _)| name == "project_id")
    {
        conn.execute(
            "ALTER TABLE credential_use ADD COLUMN project_id TEXT NOT NULL DEFAULT ''",
            [],
        )?;
    }
    // A line goes to the project the login is in when that is one project;
    // a line whose project cannot be told names a customer's devices to
    // nobody in particular, and is removed.
    conn.execute(
        "UPDATE credential_use SET project_id = (SELECT c.project_id FROM credentials c WHERE c.id = credential_use.credential_id)
          WHERE project_id = '' AND (SELECT count(*) FROM credentials c WHERE c.id = credential_use.credential_id AND c.project_id <> '') = 1",
        [],
    )?;
    conn.execute("DELETE FROM credential_use WHERE project_id = ''", [])?;

    // ---- host keys
    if !columns_of(conn, "host_keys")?
        .iter()
        .any(|(name, _)| name == "project_id")
    {
        conn.execute_batch(
            "CREATE TABLE host_keys_per_project (
                project_id TEXT NOT NULL, host_id TEXT NOT NULL, fingerprint TEXT NOT NULL,
                first_seen_ms INTEGER NOT NULL, PRIMARY KEY (project_id, host_id));",
        )?;
        let keys: Vec<(String, String, i64)> = conn
            .prepare("SELECT host_id, fingerprint, first_seen_ms FROM host_keys")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?;
        for (host_id, fingerprint, first_seen) in keys {
            // "address:port", or "tls:address" for a pinned certificate. The
            // address is looked for between quotes, as JSON writes it, so
            // 10.1.1.1 is not found inside 10.1.1.10.
            let address = host_id.strip_prefix("tls:").unwrap_or(&host_id);
            let address = match address.rsplit_once(':') {
                Some((host, port)) if port.parse::<u16>().is_ok() => host,
                _ => address,
            };
            let quoted = format!("\"{address}\"");
            for project in &projects {
                if names(project, &quoted)? {
                    conn.execute(
                        "INSERT OR IGNORE INTO host_keys_per_project (project_id, host_id, fingerprint, first_seen_ms) VALUES (?1,?2,?3,?4)",
                        params![project, host_id, fingerprint, first_seen],
                    )?;
                }
            }
        }
        conn.execute_batch(
            "DROP TABLE host_keys; ALTER TABLE host_keys_per_project RENAME TO host_keys;",
        )?;
    }
    Ok(())
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or_default()
}

fn row_to_meta(row: &rusqlite::Row<'_>) -> rusqlite::Result<ProjectMeta> {
    Ok(ProjectMeta {
        id: row.get("id")?,
        name: row.get("name")?,
        customer: row.get("customer")?,
        site: row.get("site")?,
        ticket: row.get("ticket")?,
        engineer: row.get("engineer")?,
        description: row.get("description")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
        archived: row.get::<_, i64>("archived")? != 0,
    })
}

pub fn list_projects(conn: &Connection) -> rusqlite::Result<Vec<ProjectMeta>> {
    let mut stmt = conn.prepare(
        "SELECT id, name, customer, site, ticket, engineer, description,
                created_at, updated_at, archived
         FROM projects ORDER BY updated_at DESC",
    )?;
    let rows = stmt.query_map([], row_to_meta)?;
    rows.collect()
}

/// A project stored whatever is there: what the tests put a project in
/// place with. The application saves through [`save_project_into`].
#[cfg(test)]
pub fn upsert_project(conn: &Connection, pkg: &ProjectPackage) -> rusqlite::Result<()> {
    save_project_over(conn, pkg, None).map(|_| ())
}

/// [`save_project_into`] naming no workspace, as the tests save.
#[cfg(test)]
pub fn save_project_over(
    conn: &Connection,
    pkg: &ProjectPackage,
    known: Option<i64>,
) -> rusqlite::Result<Option<i64>> {
    save_project_into(conn, pkg, known, None)
}

/// Saves a project over the copy its window last read or wrote, and no
/// other.
///
/// `known` is the stamp of that copy. A stored project with a different
/// stamp was saved by something else since, another window of this
/// application on the same data: it is left as it is and its stamp is
/// returned, for the page to say so. One statement, so that two processes
/// cannot both find the row as they left it. With no `known` the save is
/// unconditional: a project made, imported or brought over is not a
/// window's working copy.
///
/// `workspace` is where a project goes when this save is what makes it. A
/// project already stored keeps the workspace it is in, whatever is
/// passed: only a move changes that, so a save can never take a project
/// out of its customer's workspace. With none, a new project goes into
/// Unassigned.
pub fn save_project_into(
    conn: &Connection,
    pkg: &ProjectPackage,
    known: Option<i64>,
    workspace: Option<&str>,
) -> rusqlite::Result<Option<i64>> {
    let doc = pkg.document.to_string();
    let written = conn.execute(
        "INSERT INTO projects
           (id, name, customer, site, ticket, engineer, description,
            created_at, updated_at, archived, document_version, document, workspace_id)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,COALESCE(?14,'unassigned'))
         ON CONFLICT(id) DO UPDATE SET
           name=excluded.name, customer=excluded.customer, site=excluded.site,
           ticket=excluded.ticket, engineer=excluded.engineer,
           description=excluded.description, updated_at=excluded.updated_at,
           archived=excluded.archived,
           document_version=excluded.document_version, document=excluded.document
         WHERE ?13 IS NULL OR projects.updated_at = ?13",
        params![
            pkg.meta.id,
            pkg.meta.name,
            pkg.meta.customer,
            pkg.meta.site,
            pkg.meta.ticket,
            pkg.meta.engineer,
            pkg.meta.description,
            pkg.meta.created_at,
            pkg.meta.updated_at,
            pkg.meta.archived as i64,
            pkg.document_version,
            doc,
            known,
            workspace,
        ],
    )?;
    if written > 0 {
        return Ok(None);
    }
    conn.query_row(
        "SELECT updated_at FROM projects WHERE id = ?1",
        params![pkg.meta.id],
        |r| r.get::<_, i64>(0),
    )
    .optional()
}

pub fn load_project(conn: &Connection, id: &str) -> rusqlite::Result<Option<ProjectPackage>> {
    let mut stmt = conn.prepare(
        "SELECT id, name, customer, site, ticket, engineer, description,
                created_at, updated_at, archived, document_version, document
         FROM projects WHERE id = ?1",
    )?;
    let pkg = stmt
        .query_row(params![id], |row| {
            let meta = row_to_meta(row)?;
            let doc_str: String = row.get("document")?;
            Ok(ProjectPackage {
                meta,
                document_version: row.get("document_version")?,
                document: serde_json::from_str(&doc_str).unwrap_or(serde_json::json!({})),
            })
        })
        .optional()?;
    Ok(pkg)
}

/// Deletes a project.
///
/// Its validation sessions and event timeline go too, and the probe samples
/// under those — `ON DELETE CASCADE` on the schema does it, and `open` turns
/// `foreign_keys` on for every connection, which is what makes the constraint
/// more than decoration. That matters more than it looks: an event carries the
/// device's *name* and the address it was checked at, so a project that left
/// its history behind would leave exactly the details someone deletes a
/// project to be rid of. `deleting_a_project_takes_its_history_with_it` pins
/// it, because a dropped pragma would break it silently.
///
/// Its saved logins, its remembered host keys, which login each of its
/// devices accepted and its lines of the use log go as well. Those tables have no foreign key — a login's project is part of
/// its key — so they are removed here by name, and
/// `deleting_a_project_takes_its_logins_and_host_keys` pins it.
pub fn delete_project(conn: &Connection, id: &str) -> rusqlite::Result<()> {
    // Samples hang off a session with no key of their own to cascade on.
    conn.execute("DELETE FROM probe_samples WHERE session_id IN (SELECT id FROM validation_sessions WHERE project_id = ?1)", params![id])?;
    conn.execute("DELETE FROM projects WHERE id = ?1", params![id])?;
    // What an assistant was given about it goes with it. Not a foreign key:
    // a call made with no project open has no project to belong to.
    crate::mcp::audit::clear(conn, Some(id))?;
    conn.execute(
        "DELETE FROM config_changes WHERE project_id = ?1",
        params![id],
    )?;
    conn.execute("DELETE FROM api_changes WHERE project_id = ?1", params![id])?;
    conn.execute(
        "DELETE FROM change_fingerprints WHERE project_id = ?1",
        params![id],
    )?;
    crate::ai::transcript::clear(conn, Some(id))?;
    crate::mcp::investigation_cost::clear(conn, id)?;
    crate::mcp::investigations::clear(conn, id)?;
    crate::diagnose::store::clear(conn, Some(id))?;
    crate::diagnose::store::forget_patterns_of(conn, id)?;
    crate::library::clear(conn, id)?;
    crate::sweep_store::clear(conn, id)?;
    if !id.is_empty() {
        // A collection run names its project without referring to it, so
        // nothing cascaded: every device, command log and table a collection
        // read — addresses, routes, firewall policy — outlived its project.
        // The run's own cascade takes those once the run goes.
        conn.execute(
            "DELETE FROM collection_runs WHERE project_id = ?1",
            params![id],
        )?;
        conn.execute(
            "DELETE FROM project_settings WHERE project_id = ?1",
            params![id],
        )?;
        conn.execute("DELETE FROM credentials WHERE project_id = ?1", params![id])?;
        conn.execute("DELETE FROM host_keys WHERE project_id = ?1", params![id])?;
        conn.execute(
            "DELETE FROM accepted_logins WHERE project_id = ?1",
            params![id],
        )?;
        conn.execute(
            "DELETE FROM credential_use WHERE project_id = ?1",
            params![id],
        )?;
        crate::mcp::forward::forget(conn, id)?;
        crate::baselines::forget(conn, id)?;
        crate::managers::forget_project(conn, id)?;
    }
    Ok(())
}

/// Removes anything left behind by a project that is already gone.
///
/// Deleting a project used to leave its sessions, events and samples in place,
/// so any database written before that was fixed still holds them. Run once at
/// startup: it is cheap, it is idempotent, and it is the only way those rows
/// ever go away.
///
/// The ledger is left alone: what a deleted project leaves there is erased
/// when it is deleted, with a record that says so, and a sweep could only
/// remove records without one.
pub fn purge_orphans(conn: &Connection) -> rusqlite::Result<usize> {
    let tx = conn.unchecked_transaction()?;
    let mut removed = tx.execute(
        "DELETE FROM probe_samples WHERE session_id NOT IN (SELECT id FROM validation_sessions)",
        [],
    )?;
    removed += tx.execute(
        "DELETE FROM events WHERE project_id NOT IN (SELECT id FROM projects)",
        [],
    )?;
    removed += tx.execute(
        "DELETE FROM validation_sessions WHERE project_id NOT IN (SELECT id FROM projects)",
        [],
    )?;
    removed += tx.execute(
        "DELETE FROM crawl_runs WHERE project_id NOT IN (SELECT id FROM projects)",
        [],
    )?;
    removed += crate::mcp::audit::purge_orphans(&tx)?;
    removed += crate::mcp::changes::store::purge_orphans(&tx)?;
    removed += crate::mcp::changes::api::store::purge_orphans(&tx)?;
    removed += crate::ai::transcript::purge_orphans(&tx)?;
    removed += crate::diagnose::store::purge_orphans(&tx)?;
    removed += crate::mcp::investigations::purge_orphans(&tx)?;
    removed += crate::mcp::investigation_cost::purge_orphans(&tx)?;
    // What deleting a project used to leave: its collection runs with every
    // table under them, and its settings.
    removed += tx.execute(
        "DELETE FROM collection_runs WHERE project_id NOT IN (SELECT id FROM projects)",
        [],
    )?;
    removed += tx.execute(
        "DELETE FROM project_settings WHERE project_id NOT IN (SELECT id FROM projects)",
        [],
    )?;
    removed += tx.execute(
        "DELETE FROM accepted_logins WHERE project_id NOT IN (SELECT id FROM projects)",
        [],
    )?;
    removed += crate::mcp::forward::purge_orphans(&tx)?;
    removed += crate::sweep_store::purge_orphans(&tx)?;
    removed += crate::baselines::purge_orphans(&tx)?;
    removed += crate::workspaces::purge_orphans(&tx)?;
    removed += crate::managers::purge_orphans(&tx)?;
    tx.commit()?;
    Ok(removed)
}

// ------------------------------------------------------------------ folders

/// One folder on the project screen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectFolder {
    pub id: String,
    pub name: String,
    pub parent_id: Option<String>,
}

/// Every folder, and which folder each project is in. A project in no folder
/// is at the top and is not listed in `placement`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct FolderTree {
    pub folders: Vec<ProjectFolder>,
    pub placement: std::collections::BTreeMap<String, String>,
}

/// A folder name as it is kept: trimmed, not empty, not absurd.
fn folder_name(raw: &str) -> Result<String, String> {
    let name = raw.trim();
    if name.is_empty() {
        return Err("A folder needs a name.".into());
    }
    if name.chars().count() > 80 {
        return Err("A folder name can be at most 80 characters.".into());
    }
    Ok(name.to_string())
}

fn folder_exists(conn: &Connection, id: &str) -> rusqlite::Result<bool> {
    conn.query_row(
        "SELECT 1 FROM project_folders WHERE id = ?1",
        params![id],
        |_| Ok(()),
    )
    .optional()
    .map(|r| r.is_some())
}

/// Refuses a second folder of the same name beside another, case-insensitively,
/// because two "Customer A" folders side by side are one mistake waiting.
fn check_sibling_name(
    conn: &Connection,
    parent: Option<&str>,
    name: &str,
    except: Option<&str>,
) -> Result<(), String> {
    let taken: bool = conn
        .query_row(
            "SELECT 1 FROM project_folders
             WHERE parent_id IS ?1 AND lower(name) = lower(?2) AND id IS NOT ?3",
            params![parent, name, except],
            |_| Ok(()),
        )
        .optional()
        .map_err(|e| e.to_string())?
        .is_some();
    if taken {
        return Err(format!("There is already a folder called “{name}” here."));
    }
    Ok(())
}

pub fn list_folders(conn: &Connection) -> rusqlite::Result<FolderTree> {
    let mut stmt =
        conn.prepare("SELECT id, name, parent_id FROM project_folders ORDER BY lower(name)")?;
    let folders = stmt
        .query_map([], |r| {
            Ok(ProjectFolder {
                id: r.get(0)?,
                name: r.get(1)?,
                parent_id: r.get(2)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut stmt =
        conn.prepare("SELECT id, folder_id FROM projects WHERE folder_id IS NOT NULL")?;
    let placement = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(FolderTree { folders, placement })
}

pub fn create_folder(
    conn: &Connection,
    name: &str,
    parent: Option<&str>,
) -> Result<ProjectFolder, String> {
    let name = folder_name(name)?;
    if let Some(p) = parent {
        if !folder_exists(conn, p).map_err(|e| e.to_string())? {
            return Err("That folder no longer exists.".into());
        }
    }
    check_sibling_name(conn, parent, &name, None)?;
    let id = uuid::Uuid::new_v4().to_string();
    conn.execute(
        "INSERT INTO project_folders (id, name, parent_id, created_at) VALUES (?1, ?2, ?3, ?4)",
        params![id, name, parent, now_ms()],
    )
    .map_err(|e| e.to_string())?;
    Ok(ProjectFolder {
        id,
        name,
        parent_id: parent.map(str::to_string),
    })
}

pub fn rename_folder(conn: &Connection, id: &str, name: &str) -> Result<(), String> {
    let name = folder_name(name)?;
    let parent: Option<String> = conn
        .query_row(
            "SELECT parent_id FROM project_folders WHERE id = ?1",
            params![id],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?
        .ok_or("That folder no longer exists.")?;
    check_sibling_name(conn, parent.as_deref(), &name, Some(id))?;
    conn.execute(
        "UPDATE project_folders SET name = ?2 WHERE id = ?1",
        params![id, name],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// The folder and every folder under it, at any depth.
fn subtree(conn: &Connection, id: &str) -> rusqlite::Result<Vec<String>> {
    let mut stmt = conn.prepare(
        "WITH RECURSIVE under(id) AS (
             SELECT ?1
             UNION ALL
             SELECT f.id FROM project_folders f JOIN under u ON f.parent_id = u.id
         )
         SELECT id FROM under",
    )?;
    let ids = stmt.query_map(params![id], |r| r.get(0))?.collect();
    ids
}

/// Moves a folder under another, or to the top with `None`. A folder cannot
/// go inside itself or anything under it — that would cut it off from the top.
pub fn move_folder(conn: &Connection, id: &str, parent: Option<&str>) -> Result<(), String> {
    let name: String = conn
        .query_row(
            "SELECT name FROM project_folders WHERE id = ?1",
            params![id],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?
        .ok_or("That folder no longer exists.")?;
    if let Some(p) = parent {
        if !folder_exists(conn, p).map_err(|e| e.to_string())? {
            return Err("That folder no longer exists.".into());
        }
        if subtree(conn, id)
            .map_err(|e| e.to_string())?
            .iter()
            .any(|f| f == p)
        {
            return Err("A folder cannot be moved into itself or into a folder inside it.".into());
        }
    }
    check_sibling_name(conn, parent, &name, Some(id))?;
    conn.execute(
        "UPDATE project_folders SET parent_id = ?2 WHERE id = ?1",
        params![id, parent],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// Deletes a folder. **Never a project:** its projects and sub-folders move
/// up to its parent, in one transaction. A sub-folder whose name is already
/// taken there keeps its place under a suffixed name rather than failing.
pub fn delete_folder(conn: &Connection, id: &str) -> Result<(), String> {
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    let parent: Option<String> = tx
        .query_row(
            "SELECT parent_id FROM project_folders WHERE id = ?1",
            params![id],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?
        .ok_or("That folder no longer exists.")?;
    tx.execute(
        "UPDATE projects SET folder_id = ?2 WHERE folder_id = ?1",
        params![id, parent],
    )
    .map_err(|e| e.to_string())?;
    let children: Vec<(String, String)> = {
        let mut stmt = tx
            .prepare("SELECT id, name FROM project_folders WHERE parent_id = ?1")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![id], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(|e| e.to_string())?;
        rows.collect::<rusqlite::Result<_>>()
            .map_err(|e| e.to_string())?
    };
    for (child, name) in children {
        let mut candidate = name.clone();
        let mut n = 2;
        while check_sibling_name(&tx, parent.as_deref(), &candidate, Some(&child)).is_err() {
            candidate = format!("{name} ({n})");
            n += 1;
        }
        tx.execute(
            "UPDATE project_folders SET parent_id = ?2, name = ?3 WHERE id = ?1",
            params![child, parent, candidate],
        )
        .map_err(|e| e.to_string())?;
    }
    tx.execute("DELETE FROM project_folders WHERE id = ?1", params![id])
        .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())
}

/// Puts a project in a folder, or at the top with `None`. Does not touch
/// `updated_at`: filing a project is not editing it.
pub fn move_project(conn: &Connection, project: &str, folder: Option<&str>) -> Result<(), String> {
    if let Some(f) = folder {
        if !folder_exists(conn, f).map_err(|e| e.to_string())? {
            return Err("That folder no longer exists.".into());
        }
    }
    let changed = conn
        .execute(
            "UPDATE projects SET folder_id = ?2 WHERE id = ?1",
            params![project, folder],
        )
        .map_err(|e| e.to_string())?;
    if changed == 0 {
        return Err("That project no longer exists.".into());
    }
    Ok(())
}

/// The flag, and not the stamp: `updated_at` is when a project's contents
/// were last saved, and is what its copy in a shared folder is judged
/// against. Stamped here, a copy nobody had touched read as the newest.
pub fn set_archived(conn: &Connection, id: &str, archived: bool) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE projects SET archived = ?2 WHERE id = ?1",
        params![id, archived as i64],
    )?;
    Ok(())
}

pub fn open_session(
    conn: &Connection,
    id: &str,
    project_id: &str,
    operator: &str,
) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO validation_sessions (id, project_id, started_at, operator, status)
         VALUES (?1,?2,?3,?4,'running')",
        params![id, project_id, now_ms(), operator],
    )?;
    Ok(())
}

pub fn close_session(conn: &Connection, id: &str) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE validation_sessions SET stopped_at = ?2, status = 'stopped' WHERE id = ?1",
        params![id, now_ms()],
    )?;
    Ok(())
}

/// A validation session, for choosing two to compare.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionRow {
    pub id: String,
    pub started_at: i64,
    pub stopped_at: Option<i64>,
    /// When its last result was recorded. For a session that was never
    /// stopped (the window closed, the machine went down) this is as far
    /// as anyone can say it ran.
    pub last_sample_at: Option<i64>,
    pub samples: i64,
    pub transitions: i64,
}

pub fn list_sessions(conn: &Connection, project_id: &str) -> rusqlite::Result<Vec<SessionRow>> {
    let mut stmt = conn.prepare(
        "SELECT s.id, s.started_at, s.stopped_at,
                (SELECT MAX(p.timestamp_ms) FROM probe_samples p WHERE p.session_id = s.id),
                (SELECT COUNT(*) FROM probe_samples p WHERE p.session_id = s.id),
                (SELECT COUNT(*) FROM events e WHERE e.session_id = s.id AND e.event_type = 'transition')
         FROM validation_sessions s WHERE s.project_id = ?1 ORDER BY s.started_at DESC LIMIT 200",
    )?;
    let rows = stmt.query_map(params![project_id], |r| {
        Ok(SessionRow {
            id: r.get(0)?,
            started_at: r.get(1)?,
            stopped_at: r.get(2)?,
            last_sample_at: r.get(3)?,
            samples: r.get(4)?,
            transitions: r.get(5)?,
        })
    })?;
    rows.collect()
}

/// What one probe did in a session.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProbeSummary {
    pub probe_id: String,
    pub samples: i64,
    pub healthy: i64,
    pub warning: i64,
    pub down: i64,
    pub avg_rtt_ms: Option<f64>,
    /// The 95th percentile response time.
    pub p95_rtt_ms: Option<f64>,
}

pub fn session_summary(conn: &Connection, session_id: &str) -> rusqlite::Result<Vec<ProbeSummary>> {
    let mut stmt = conn.prepare(
        "SELECT probe_id, status, rtt_ms FROM probe_samples WHERE session_id = ?1 ORDER BY probe_id",
    )?;
    let mut by_probe: std::collections::BTreeMap<String, (ProbeSummary, Vec<f64>)> =
        std::collections::BTreeMap::new();
    let rows = stmt.query_map(params![session_id], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, Option<f64>>(2)?,
        ))
    })?;
    for row in rows {
        let (probe_id, status, rtt) = row?;
        let entry = by_probe.entry(probe_id.clone()).or_insert_with(|| {
            (
                ProbeSummary {
                    probe_id,
                    samples: 0,
                    healthy: 0,
                    warning: 0,
                    down: 0,
                    avg_rtt_ms: None,
                    p95_rtt_ms: None,
                },
                Vec::new(),
            )
        });
        entry.0.samples += 1;
        match status.as_str() {
            "healthy" => entry.0.healthy += 1,
            "warning" => entry.0.warning += 1,
            "down" => entry.0.down += 1,
            _ => {}
        }
        if let Some(v) = rtt {
            entry.1.push(v);
        }
    }
    Ok(by_probe
        .into_values()
        .map(|(mut s, mut rtts)| {
            if !rtts.is_empty() {
                rtts.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
                s.avg_rtt_ms = Some(rtts.iter().sum::<f64>() / rtts.len() as f64);
                let at = ((rtts.len() as f64) * 0.95).ceil() as usize;
                s.p95_rtt_ms = rtts.get(at.saturating_sub(1)).copied();
            }
            s
        })
        .collect())
}

/// A stored crawl, without its result.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CrawlRunRow {
    pub id: String,
    pub taken_at: i64,
    pub seed: String,
    pub devices: i64,
    /// `running`, `complete`, `cancelled` or `aborted`.
    pub status: String,
}

/// How many crawls a project keeps.
pub const CRAWL_RUNS_KEPT: i64 = 50;

/// A run as it was written before schema 3 — whole, with its devices inside
/// `result`. The app no longer writes one; the tests keep it to
/// prove such a run still reads.
#[cfg(test)]
pub fn insert_crawl_run(
    conn: &Connection,
    id: &str,
    project_id: &str,
    taken_at: i64,
    seed: &str,
    devices: i64,
    result: &str,
) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO crawl_runs (id, project_id, taken_at, seed, devices, result) VALUES (?1,?2,?3,?4,?5,?6)",
        params![id, project_id, taken_at, seed, devices, result],
    )?;
    conn.execute(
        "DELETE FROM crawl_runs WHERE project_id = ?1 AND id NOT IN (
            SELECT id FROM crawl_runs WHERE project_id = ?1 ORDER BY taken_at DESC LIMIT ?2)",
        params![project_id, CRAWL_RUNS_KEPT],
    )?;
    Ok(())
}

/// Opens a run the moment a crawl starts, so that whatever it reaches
/// is on disk before it ends. Keeps the project to its last `CRAWL_RUNS_KEPT`;
/// the cascade takes a pruned run's devices with it.
pub fn open_crawl_run(
    conn: &Connection,
    id: &str,
    project_id: &str,
    taken_at: i64,
    seed: &str,
) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO crawl_runs (id, project_id, taken_at, seed, devices, result, status) VALUES (?1,?2,?3,?4,0,'{}','running')",
        params![id, project_id, taken_at, seed],
    )?;
    conn.execute(
        "DELETE FROM crawl_runs WHERE project_id = ?1 AND id NOT IN (
            SELECT id FROM crawl_runs WHERE project_id = ?1 ORDER BY taken_at DESC LIMIT ?2)",
        params![project_id, CRAWL_RUNS_KEPT],
    )?;
    Ok(())
}

/// One device, as it was reached. `device` is its JSON, exactly as the
/// interface receives it in the event stream.
pub fn append_crawl_device(conn: &Connection, run_id: &str, device: &str) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO crawl_run_devices (run_id, seq, device) VALUES (?1,
            (SELECT COALESCE(MAX(seq), 0) + 1 FROM crawl_run_devices WHERE run_id = ?1), ?2)",
        params![run_id, device],
    )?;
    conn.execute(
        "UPDATE crawl_runs SET devices = devices + 1 WHERE id = ?1",
        params![run_id],
    )?;
    Ok(())
}

/// The run's devices as the crawl finished them — with the links
/// joined at the end (point-to-point subnets) and the names reverse DNS gave
/// — in place of the copies written as each was reached. One transaction, so
/// a run is never left with half its devices.
pub fn rewrite_crawl_devices(
    conn: &Connection,
    run_id: &str,
    devices: &[String],
) -> rusqlite::Result<()> {
    let tx = conn.unchecked_transaction()?;
    tx.execute(
        "DELETE FROM crawl_run_devices WHERE run_id = ?1",
        params![run_id],
    )?;
    for (i, d) in devices.iter().enumerate() {
        tx.execute(
            "INSERT INTO crawl_run_devices (run_id, seq, device) VALUES (?1, ?2, ?3)",
            params![run_id, (i + 1) as i64, d],
        )?;
    }
    tx.execute(
        "UPDATE crawl_runs SET devices = ?2 WHERE id = ?1",
        params![run_id, devices.len() as i64],
    )?;
    tx.commit()
}

/// Closes a run with everything but its devices — failures, neighbours not
/// visited, whether it was cancelled — and the status it ended in.
pub fn close_crawl_run(
    conn: &Connection,
    id: &str,
    status: &str,
    summary: &str,
) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE crawl_runs SET status = ?2, result = ?3 WHERE id = ?1",
        params![id, status, summary],
    )?;
    Ok(())
}

/// Closes a crawl's run as failed if it is still marked running: one that
/// was written down for a crawl that then did not start. How many rows
/// that was.
pub fn fail_crawl_run_if_running(conn: &Connection, id: &str) -> rusqlite::Result<usize> {
    conn.execute(
        "UPDATE crawl_runs SET status = 'failed', result = '{}' WHERE id = ?1 AND status = 'running'",
        params![id],
    )
}

/// Run once at startup: nothing can still be running, so a run left `running`
/// is one the process died under. Marked rather than removed — its devices
/// are the whole point of writing them as they arrive.
pub fn mark_abandoned_runs(conn: &Connection) -> rusqlite::Result<usize> {
    conn.execute(
        "UPDATE crawl_runs SET status = 'aborted' WHERE status = 'running'",
        [],
    )
}

pub fn list_crawl_runs(conn: &Connection, project_id: &str) -> rusqlite::Result<Vec<CrawlRunRow>> {
    let mut stmt = conn.prepare("SELECT id, taken_at, seed, devices, status FROM crawl_runs WHERE project_id = ?1 ORDER BY taken_at DESC")?;
    let rows = stmt.query_map(params![project_id], |r| {
        Ok(CrawlRunRow {
            id: r.get(0)?,
            taken_at: r.get(1)?,
            seed: r.get(2)?,
            devices: r.get(3)?,
            status: r.get(4)?,
        })
    })?;
    rows.collect()
}

/// A run as the interface reads it: the summary with its devices in place and
/// its status. A run written before schema 3 carries its devices inside
/// `result` and is returned as it was; one written since takes them from
/// `crawl_run_devices`, in the order they were reached.
///
/// `project_id` must be the run's own. One operator on one machine
/// makes this a label rather than a boundary, but experience showed how a
/// rule applied in one place reappears in another; a run id from a different
/// project reads as *not kept* rather than as somebody else's estate.
pub fn crawl_run_result(
    conn: &Connection,
    id: &str,
    project_id: &str,
) -> rusqlite::Result<Option<serde_json::Value>> {
    let row: Option<(String, String)> = conn
        .query_row(
            "SELECT result, status FROM crawl_runs WHERE id = ?1 AND project_id = ?2",
            params![id, project_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((result, status)) = row else {
        return Ok(None);
    };
    let mut value: serde_json::Value =
        serde_json::from_str(&result).unwrap_or_else(|_| serde_json::json!({}));
    if !value.is_object() {
        value = serde_json::json!({});
    }
    if value.get("devices").and_then(|d| d.as_array()).is_none() {
        let mut stmt =
            conn.prepare("SELECT device FROM crawl_run_devices WHERE run_id = ?1 ORDER BY seq")?;
        let devices: Vec<serde_json::Value> = stmt
            .query_map(params![id], |r| r.get::<_, String>(0))?
            .filter_map(|r| r.ok())
            .filter_map(|text| serde_json::from_str(&text).ok())
            .collect();
        value["devices"] = serde_json::Value::Array(devices);
    }
    let cancelled = serde_json::json!(status == "cancelled");
    for (key, empty) in [
        ("failures", serde_json::json!([])),
        ("notVisited", serde_json::json!([])),
        ("cancelled", cancelled),
    ] {
        if value.get(key).is_none() {
            value[key] = empty;
        }
    }
    value["status"] = serde_json::Value::String(status);
    Ok(Some(value))
}

/// One line of the credential use log.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CredentialUseRow {
    pub credential_id: String,
    pub label: String,
    pub purpose: String,
    pub target: String,
    pub first_ms: i64,
    pub last_ms: i64,
    pub uses: i64,
}

/// How long uses of one credential for one purpose on one target roll up into
/// one line.
pub const CREDENTIAL_USE_ROLLUP_MS: i64 = 60 * 60 * 1000;
/// How many lines the log keeps.
pub const CREDENTIAL_USE_KEPT: i64 = 20_000;

/// The project a saved login's use belongs in: the open one when it holds
/// the login, else the one project that does, else none.
///
/// A connection begun in one project can finish after another is opened.
/// Its use was then written into the open project's log, where the login is
/// not: another customer's device, with no label.
///
/// A workspace's login is used in the open project when that project is in
/// the workspace now; otherwise no one project can be told, and
/// [`credential_use_place`] logs the use with its workspace alone.
pub fn credential_owner(
    conn: &Connection,
    open: Option<&str>,
    credential_id: &str,
) -> rusqlite::Result<Option<String>> {
    if let Some(open) = open.filter(|o| !o.is_empty()) {
        if reachable(conn, open, credential_id)?.is_some() {
            return Ok(Some(open.to_string()));
        }
    }
    let mut stmt =
        conn.prepare("SELECT project_id FROM credentials WHERE id = ?1 AND workspace_id = ''")?;
    let holders: Vec<String> = stmt
        .query_map(params![credential_id], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(if holders.len() == 1 {
        holders.into_iter().next()
    } else {
        None
    })
}

/// Where one use of a saved login is logged: the project it was used in,
/// empty when no project can be told, and the workspace whose login it is,
/// empty for a project's own login. A workspace's login is always logged
/// with its workspace, so the workspace's view lists every use of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsePlace {
    pub project: String,
    pub workspace: String,
}

/// Where a use of `credential_id` is logged, `open` being the project the
/// job that used it belongs to, or the one open now.
///
/// The project when it reaches the login; else the one project that holds
/// it as its own; else, for a workspace's login used where no project of
/// that workspace is open, the workspace alone. Never a project that does
/// not reach the login: that would put one customer's device in another's
/// list. None when no one holds the login.
pub fn credential_use_place(
    conn: &Connection,
    open: Option<&str>,
    credential_id: &str,
) -> rusqlite::Result<Option<UsePlace>> {
    if let Some(open) = open.filter(|o| !o.is_empty()) {
        match reachable(conn, open, credential_id)? {
            Some(LoginOwner::Project(project)) => {
                return Ok(Some(UsePlace {
                    project,
                    workspace: String::new(),
                }))
            }
            Some(LoginOwner::Workspace(workspace)) => {
                return Ok(Some(UsePlace {
                    project: open.to_string(),
                    workspace,
                }))
            }
            None => {}
        }
    }
    if let Some(project) = credential_owner(conn, None, credential_id)? {
        return Ok(Some(UsePlace {
            project,
            workspace: String::new(),
        }));
    }
    let mut stmt = conn.prepare("SELECT workspace_id FROM credentials WHERE id = ?1 AND project_id = '' AND workspace_id <> ''")?;
    let holders: Vec<String> = stmt
        .query_map(params![credential_id], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(if holders.len() == 1 {
        holders.into_iter().next().map(|workspace| UsePlace {
            project: String::new(),
            workspace,
        })
    } else {
        None
    })
}

/// The label of the login a use names, as its owner keeps it now; empty
/// when it is gone.
pub fn credential_use_label(
    conn: &Connection,
    place: &UsePlace,
    credential_id: &str,
) -> rusqlite::Result<String> {
    let login = if place.workspace.is_empty() {
        credential(conn, &place.project, credential_id)?
    } else {
        credential_of(
            conn,
            &LoginOwner::Workspace(place.workspace.clone()),
            credential_id,
        )?
    };
    Ok(login.map(|c| c.label).unwrap_or_default())
}

/// Notes one use of a login in the project's log, rolled up by the hour,
/// with the workspace whose login it is when it is a workspace's.
/// True when the use opened a new roll-up row. The application notes uses
/// through [`credential_use_place`] and [`record_credential_use_at`].
#[cfg(test)]
pub fn record_credential_use(
    conn: &Connection,
    project: &str,
    credential_id: &str,
    purpose: &str,
    target: &str,
    now: i64,
) -> rusqlite::Result<bool> {
    let workspace = match reachable(conn, project, credential_id)? {
        Some(LoginOwner::Workspace(w)) => w,
        _ => String::new(),
    };
    record_credential_use_at(
        conn,
        &UsePlace {
            project: project.to_string(),
            workspace,
        },
        credential_id,
        purpose,
        target,
        now,
    )
}

/// Notes one use of a login where `place` says, rolled up by the hour.
/// True when the use opened a new roll-up row.
pub fn record_credential_use_at(
    conn: &Connection,
    place: &UsePlace,
    credential_id: &str,
    purpose: &str,
    target: &str,
    now: i64,
) -> rusqlite::Result<bool> {
    let label = credential_use_label(conn, place, credential_id)?;
    let recent: Option<i64> = conn
        .query_row(
            "SELECT id FROM credential_use WHERE project_id = ?5 AND workspace_id = ?6 AND credential_id = ?1 AND purpose = ?2 AND target = ?3 AND last_ms > ?4 ORDER BY last_ms DESC LIMIT 1",
            params![credential_id, purpose, target, now - CREDENTIAL_USE_ROLLUP_MS, place.project, place.workspace],
            |r| r.get(0),
        )
        .optional()?;
    match recent {
        Some(id) => {
            conn.execute(
                "UPDATE credential_use SET last_ms = ?1, uses = uses + 1 WHERE id = ?2",
                params![now, id],
            )?;
            Ok(false)
        }
        None => {
            conn.execute(
                "INSERT INTO credential_use (credential_id, label, purpose, target, first_ms, last_ms, project_id, workspace_id) VALUES (?1,?2,?3,?4,?5,?5,?6,?7)",
                params![credential_id, label, purpose, target, now, place.project, place.workspace],
            )?;
            // Each project keeps its own most recent lines, so a busy
            // project cannot push a quiet one's history out; the lines of
            // a workspace's logins used in no project are kept the same
            // way, per workspace.
            if place.project.is_empty() {
                conn.execute(
                    "DELETE FROM credential_use WHERE project_id = '' AND workspace_id = ?2
                       AND id NOT IN (SELECT id FROM credential_use WHERE project_id = '' AND workspace_id = ?2 ORDER BY last_ms DESC LIMIT ?1)",
                    params![CREDENTIAL_USE_KEPT, place.workspace],
                )?;
            } else {
                conn.execute(
                    "DELETE FROM credential_use WHERE project_id = ?2 AND id NOT IN (SELECT id FROM credential_use WHERE project_id = ?2 ORDER BY last_ms DESC LIMIT ?1)",
                    params![CREDENTIAL_USE_KEPT, place.project],
                )?;
            }
            Ok(true)
        }
    }
}

/// One project's log, newest first; one credential's, or every one of its.
pub fn list_credential_use(
    conn: &Connection,
    project: &str,
    credential_id: Option<&str>,
    limit: i64,
) -> rusqlite::Result<Vec<CredentialUseRow>> {
    let mut stmt = conn.prepare(
        "SELECT credential_id, label, purpose, target, first_ms, last_ms, uses FROM credential_use
          WHERE project_id = ?3 AND (?1 IS NULL OR credential_id = ?1) ORDER BY last_ms DESC LIMIT ?2",
    )?;
    let rows = stmt.query_map(params![credential_id, limit, project], |r| {
        Ok(CredentialUseRow {
            credential_id: r.get(0)?,
            label: r.get(1)?,
            purpose: r.get(2)?,
            target: r.get(3)?,
            first_ms: r.get(4)?,
            last_ms: r.get(5)?,
            uses: r.get(6)?,
        })
    })?;
    rows.collect()
}

/// The lines of a workspace's log: uses of its logins, except those of a
/// project that has since moved to another workspace, which are that
/// project's own history and go with it. A line of no project, or of a
/// project no longer stored, stays the workspace's.
const IN_WORKSPACE_LOG: &str = "workspace_id = ?3 AND (project_id = '' OR project_id NOT IN (SELECT id FROM projects WHERE workspace_id <> ?3))";

/// One workspace's log, newest first: every use of its logins, from any of
/// its projects or from none. A project's own logins are never in it, nor
/// the lines of a project that has moved to another workspace.
pub fn list_workspace_credential_use(
    conn: &Connection,
    workspace: &str,
    credential_id: Option<&str>,
    limit: i64,
) -> rusqlite::Result<Vec<CredentialUseRow>> {
    if workspace.is_empty() {
        return Ok(Vec::new());
    }
    let mut stmt = conn.prepare(&format!(
        "SELECT credential_id, label, purpose, target, first_ms, last_ms, uses FROM credential_use
          WHERE {IN_WORKSPACE_LOG} AND (?1 IS NULL OR credential_id = ?1) ORDER BY last_ms DESC LIMIT ?2"
    ))?;
    let rows = stmt.query_map(params![credential_id, limit, workspace], |r| {
        Ok(CredentialUseRow {
            credential_id: r.get(0)?,
            label: r.get(1)?,
            purpose: r.get(2)?,
            target: r.get(3)?,
            first_ms: r.get(4)?,
            last_ms: r.get(5)?,
            uses: r.get(6)?,
        })
    })?;
    rows.collect()
}

/// Clears one workspace's log: every line it lists, from whichever of its
/// projects, so they leave that project's log too. A project that has
/// moved to another workspace keeps its lines: clearing is done from a
/// project of this workspace, never into another customer's.
pub fn clear_workspace_credential_use(
    conn: &Connection,
    workspace: &str,
) -> rusqlite::Result<usize> {
    if workspace.is_empty() {
        return Ok(0);
    }
    conn.execute(
        &format!(
            "DELETE FROM credential_use WHERE {}",
            IN_WORKSPACE_LOG.replace("?3", "?1")
        ),
        params![workspace],
    )
}

/// Every line of a use of a workspace's logins, wherever its project is
/// now, as the workspace is deleted.
pub fn forget_workspace_credential_use(
    conn: &Connection,
    workspace: &str,
) -> rusqlite::Result<usize> {
    if workspace.is_empty() {
        return Ok(0);
    }
    conn.execute(
        "DELETE FROM credential_use WHERE workspace_id = ?1",
        params![workspace],
    )
}

pub fn clear_credential_use(conn: &Connection, project: &str) -> rusqlite::Result<usize> {
    conn.execute(
        "DELETE FROM credential_use WHERE project_id = ?1",
        params![project],
    )
}

/// One probe result, for the history sparklines.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SampleRow {
    pub timestamp_ms: i64,
    pub status: String,
    pub outcome: String,
    pub rtt_ms: Option<f64>,
}

/// How many samples a probe keeps. At one every five seconds that is about
/// three days — enough to see last night's flap — without the file growing
/// without end.
pub const SAMPLES_PER_PROBE: i64 = 50_000;

/// One probe result as stored.
pub struct NewSample<'a> {
    pub session_id: &'a str,
    pub probe_id: &'a str,
    pub timestamp_ms: i64,
    pub status: &'a str,
    pub outcome: &'a str,
    pub rtt_ms: Option<f64>,
    pub summary: &'a str,
}

/// Stores one probe result. The statement is kept prepared, so a batch of
/// results written inside one transaction compiles it once.
pub fn insert_sample(conn: &Connection, s: &NewSample<'_>) -> rusqlite::Result<()> {
    conn.prepare_cached(
        "INSERT INTO probe_samples (session_id, probe_id, timestamp_ms, status, outcome, rtt_ms, summary)
         VALUES (?1,?2,?3,?4,?5,?6,?7)",
    )?
    .execute(params![
        s.session_id,
        s.probe_id,
        s.timestamp_ms,
        s.status,
        s.outcome,
        s.rtt_ms,
        s.summary
    ])?;
    Ok(())
}

/// How many rows one pass of [`prune_samples`] removes at most. Removing
/// is done under the database lock, so a probe far past its cap is worked
/// down over several passes instead of in one long one.
pub const SAMPLES_PRUNED_AT_ONCE: i64 = 5_000;

/// The statement [`prune_samples`] runs. The cut-off is a time, not a row
/// id: `idx_samples_probe` holds each probe's samples by time, so both the
/// cut-off and the rows before it are found by walking that index, without
/// sorting the probe's whole history first.
const PRUNE_SAMPLES: &str = "DELETE FROM probe_samples WHERE id IN (
        SELECT id FROM probe_samples
        WHERE probe_id = ?1 AND timestamp_ms < (
            SELECT timestamp_ms FROM probe_samples WHERE probe_id = ?1
            ORDER BY timestamp_ms DESC LIMIT 1 OFFSET ?2)
        ORDER BY timestamp_ms LIMIT ?3)";

/// Drops a probe's samples older than its newest `keep`, oldest first and
/// at most `at_most` of them, and says how many went. A probe is never
/// left with fewer than `keep`.
pub fn prune_samples(
    conn: &Connection,
    probe_id: &str,
    keep: i64,
    at_most: i64,
) -> rusqlite::Result<usize> {
    if keep < 1 || at_most < 1 {
        return Ok(0);
    }
    conn.prepare_cached(PRUNE_SAMPLES)?
        .execute(params![probe_id, keep - 1, at_most])
}

/// A probe's samples since `since_ms`, oldest first, at most `limit`.
///
/// Only from sessions of `project_id` — a sample belongs to the
/// session that took it, and the session to a project.
pub fn samples_for(
    conn: &Connection,
    probe_id: &str,
    project_id: &str,
    since_ms: i64,
    limit: i64,
) -> rusqlite::Result<Vec<SampleRow>> {
    let mut stmt = conn.prepare(
        "SELECT timestamp_ms, status, outcome, rtt_ms FROM (
            SELECT s.timestamp_ms, s.status, s.outcome, s.rtt_ms FROM probe_samples s
            JOIN validation_sessions v ON v.id = s.session_id
            WHERE s.probe_id = ?1 AND v.project_id = ?4 AND s.timestamp_ms >= ?2
            ORDER BY s.timestamp_ms DESC LIMIT ?3)
         ORDER BY timestamp_ms ASC",
    )?;
    let rows = stmt.query_map(params![probe_id, since_ms, limit, project_id], |r| {
        Ok(SampleRow {
            timestamp_ms: r.get(0)?,
            status: r.get(1)?,
            outcome: r.get(2)?,
            rtt_ms: r.get(3)?,
        })
    })?;
    rows.collect()
}

/// How many events a project keeps. Every probe transition is one
/// row and nothing ever removed one, so the table grew for the life of the
/// database. The page shows the newest 5,000; twenty times that is a long
/// history without being a disk.
pub const EVENTS_PER_PROJECT: i64 = 100_000;

/// Drops a project's oldest events past the cap. The same shape as
/// `prune_samples`, and cheap: `idx_events_project_time` serves it.
pub fn prune_events(conn: &Connection, project_id: &str) -> rusqlite::Result<usize> {
    conn.execute(
        "DELETE FROM events WHERE project_id = ?1 AND timestamp_ms < (
            SELECT timestamp_ms FROM events WHERE project_id = ?1
            ORDER BY timestamp_ms DESC LIMIT 1 OFFSET ?2)",
        params![project_id, EVENTS_PER_PROJECT - 1],
    )
}

pub fn insert_event(conn: &Connection, e: &EventRow) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO events (id, project_id, session_id, timestamp_ms, object_type, object_id,
                             object_name, event_type, previous_status, current_status,
                             probe_type, target, rtt_ms, message)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)",
        params![
            e.id,
            e.project_id,
            e.session_id,
            e.timestamp_ms,
            e.object_type,
            e.object_id,
            e.object_name,
            e.event_type,
            e.previous_status,
            e.current_status,
            e.probe_type,
            e.target,
            e.rtt_ms,
            e.message
        ],
    )?;
    Ok(())
}

pub fn list_events(
    conn: &Connection,
    project_id: &str,
    limit: i64,
) -> rusqlite::Result<Vec<EventRow>> {
    let mut stmt = conn.prepare(
        "SELECT id, project_id, session_id, timestamp_ms, object_type, object_id, object_name,
                event_type, previous_status, current_status, probe_type, target, rtt_ms, message
         FROM events WHERE project_id = ?1 ORDER BY timestamp_ms DESC LIMIT ?2",
    )?;
    let rows = stmt.query_map(params![project_id, limit], |row| {
        Ok(EventRow {
            id: row.get(0)?,
            project_id: row.get(1)?,
            session_id: row.get(2)?,
            timestamp_ms: row.get(3)?,
            object_type: row.get(4)?,
            object_id: row.get(5)?,
            object_name: row.get(6)?,
            event_type: row.get(7)?,
            previous_status: row.get(8)?,
            current_status: row.get(9)?,
            probe_type: row.get(10)?,
            target: row.get(11)?,
            rtt_ms: row.get(12)?,
            message: row.get(13)?,
        })
    })?;
    rows.collect()
}

// ------------------------------------------------------------------ settings

/// Every stored preference. Small enough to read in one go on startup.
pub fn all_settings(
    conn: &Connection,
) -> rusqlite::Result<std::collections::HashMap<String, String>> {
    let mut stmt = conn.prepare("SELECT key, value FROM app_settings")?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    rows.collect()
}

/// Settings that belong to a project rather than to this computer.
///
/// Everything a backup run is shaped by: where it writes, what it names the
/// files, which commands it sends, which checks it applies.
pub const PROJECT_KEYS: [&str; 35] = [
    // The engineer's word about each connected device, by MAC.
    "connectedDeviceNotes",
    // Shadow mode — both parsers on every collection in this project.
    "collectorShadow",
    // Where this customer's work is written.
    "backupFolder",
    "exportFolder",
    // Where the project is kept for other engineers, when it is.
    "projectFolder",
    // How a backup run is shaped: what it names files, which commands it
    // sends, in what order, and what it checks afterwards.
    "backupChecks",
    "backupCommandSets",
    "backupFilePattern",
    "backupGroups",
    "backupPaging",
    "backupTables",
    "backupShowCommands",
    // What a discovery was pointed at. These are **addresses on a
    // customer's network** — a seed and a list of subnets — and they used to
    // follow into a new project started from an address. A second
    // customer's project must not open with the first customer's addresses
    // in the form.
    "scanSeed",
    "scanSubnets",
    // Which of them have their scan box ticked; per project too.
    "scanSweep",
    // And whether Discover everything is ticked; the shape of one
    // estate's run.
    "scanFollowAnywhere",
    "scanPort",
    "scanMaxHops",
    "scanCredentialId",
    "scanSnmpRows",
    // What one estate's run may log in to and how. Kinds of device left
    // unticked for one customer's network are not another's.
    "scanLoginKinds",
    "scanEngine",
    "scanTransport",
    "scanHopThrough",
    "scanSecondFactor",
    "scanForbidOlderSsh",
    // How hard one estate's runs may push its devices.
    "scanPace",
    "addressPreference",
    // The SFTP server devices send their configuration to under a backup
    // over SNMP. A customer's server, so it stays with the customer's
    // project.
    "sftpHost",
    "sftpPort",
    "sftpFolder",
    "sftpCredentialId",
    // Links one estate's discovery cannot see: the description pattern its
    // engineers write and the links they enter by hand. Another customer's
    // project starts without them.
    "linkDescriptionPattern",
    "manualLinks",
    // The devices that belong on this estate's network, by MAC or maker
    // prefix: another customer's network has its own.
    "knownEndpoints",
];

/// Whether a key belongs to a project rather than to this computer.
pub fn is_project_key(key: &str) -> bool {
    PROJECT_KEYS.contains(&key)
}

/// Every preference stored for one project.
///
/// **There is no fallback to `app_settings`, and that is the point.** Falling
/// back would leave a new project inheriting whatever the last one used, which
/// is the bug this was written for. What existed before the split was copied
/// to the projects that existed, once, by [`migrate`].
pub fn project_settings(
    conn: &Connection,
    project_id: &str,
) -> rusqlite::Result<std::collections::HashMap<String, String>> {
    let mut stmt = conn.prepare("SELECT key, value FROM project_settings WHERE project_id = ?1")?;
    let rows = stmt.query_map(params![project_id], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })?;
    rows.collect()
}

/// Writes one of a project's preferences, or clears it when `value` is `None`.
pub fn set_project_setting(
    conn: &Connection,
    project_id: &str,
    key: &str,
    value: Option<&str>,
) -> rusqlite::Result<()> {
    match value {
        Some(v) if !v.is_empty() => conn.execute(
            "INSERT INTO project_settings (project_id, key, value) VALUES (?1, ?2, ?3)
             ON CONFLICT(project_id, key) DO UPDATE SET value = excluded.value",
            params![project_id, key, v],
        )?,
        _ => conn.execute(
            "DELETE FROM project_settings WHERE project_id = ?1 AND key = ?2",
            params![project_id, key],
        )?,
    };
    Ok(())
}

/// Writes a preference, or clears it when `value` is `None`.
///
/// Clearing rather than storing an empty string keeps "never set" and "set to
/// nothing" the same thing, which is what a folder that has been un-chosen
/// should be.
pub fn set_setting(conn: &Connection, key: &str, value: Option<&str>) -> rusqlite::Result<()> {
    match value {
        Some(v) if !v.is_empty() => conn.execute(
            "INSERT INTO app_settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, v],
        )?,
        _ => conn.execute("DELETE FROM app_settings WHERE key = ?1", params![key])?,
    };
    Ok(())
}

// ---------------------------------------------------------------- host keys

/// Whether a project of this id is on the machine.
pub fn project_exists(conn: &Connection, id: &str) -> rusqlite::Result<bool> {
    conn.query_row("SELECT 1 FROM projects WHERE id = ?1", params![id], |_| {
        Ok(())
    })
    .optional()
    .map(|r| r.is_some())
}

/// One project's remembered host keys, for building the store a job checks
/// against. Another project's are not in it, so they can neither vouch for a
/// device here nor refuse one.
pub fn all_host_keys(conn: &Connection, project: &str) -> rusqlite::Result<Vec<(String, String)>> {
    let mut stmt =
        conn.prepare("SELECT host_id, fingerprint FROM host_keys WHERE project_id = ?1")?;
    let rows = stmt.query_map(params![project], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })?;
    rows.collect()
}

/// Records a key seen for the first time. Does not overwrite: a fingerprint
/// that differs from the stored one is the case the store exists to catch, and
/// quietly replacing it here would defeat the whole mechanism.
pub fn remember_host_key(
    conn: &Connection,
    project: &str,
    host_id: &str,
    fingerprint: &str,
    now_ms: i64,
) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO host_keys (project_id, host_id, fingerprint, first_seen_ms) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(project_id, host_id) DO NOTHING",
        params![project, host_id, fingerprint, now_ms],
    )?;
    Ok(())
}

/// Forgets every key of one project, so each of its devices is first contact
/// again. The way back after a switch is genuinely replaced.
pub fn clear_host_keys(conn: &Connection, project: &str) -> rusqlite::Result<usize> {
    conn.execute(
        "DELETE FROM host_keys WHERE project_id = ?1",
        params![project],
    )
}

/// Forgets one device, in one project.
pub fn forget_host_key(conn: &Connection, project: &str, host_id: &str) -> rusqlite::Result<usize> {
    conn.execute(
        "DELETE FROM host_keys WHERE project_id = ?1 AND host_id = ?2",
        params![project, host_id],
    )
}

/// Schema 38: which saved login each host last accepted, per project.
///
/// A reference and nothing of the login itself: the saved login's id, never
/// a username or a secret. The next job that would offer a host several
/// logins offers it that one first, so the ones it refused are not sent to
/// it again on every run, which is slow and, on a device that locks an
/// account after a few failures, harmful. Each project's own, like its host
/// keys and for the same reason: two customers may both have a 10.1.1.1.
/// A host is the address a device was reached on or the name it gave
/// itself, in lower case. The use log could not hold this: it says where a
/// login was offered, not whether it was accepted, it is rolled up and
/// pruned, and a person may clear it.
///
/// With the login, whether the host agreed on none of the newer SSH
/// algorithms and was reached with the older ones offered after them
/// (`older_ssh`): the next job then offers them on its first connection
/// instead of being refused once more. A table made before that column
/// was thought of gains it here, which is why this step checks for it.
fn accepted_logins_table(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS accepted_logins (
            project_id TEXT NOT NULL,
            host TEXT NOT NULL,
            credential_id TEXT NOT NULL,
            accepted_ms INTEGER NOT NULL,
            older_ssh INTEGER NOT NULL DEFAULT 0,
            PRIMARY KEY (project_id, host)
        );",
    )?;
    if !columns_of(conn, "accepted_logins")?
        .iter()
        .any(|(name, _)| name == "older_ssh")
    {
        conn.execute_batch(
            "ALTER TABLE accepted_logins ADD COLUMN older_ssh INTEGER NOT NULL DEFAULT 0;",
        )?;
    }
    Ok(())
}

/// The saved login each host of one project accepted last time, by host.
pub fn accepted_logins(
    conn: &Connection,
    project: &str,
) -> rusqlite::Result<std::collections::HashMap<String, String>> {
    let mut stmt =
        conn.prepare("SELECT host, credential_id FROM accepted_logins WHERE project_id = ?1")?;
    let rows = stmt.query_map(params![project], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })?;
    rows.collect()
}

/// Notes the saved login a host accepted, in place of the one noted before.
pub fn remember_accepted_login(
    conn: &Connection,
    project: &str,
    host: &str,
    credential_id: &str,
    now_ms: i64,
) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO accepted_logins (project_id, host, credential_id, accepted_ms) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(project_id, host) DO UPDATE SET credential_id = excluded.credential_id, accepted_ms = excluded.accepted_ms",
        params![project, host, credential_id, now_ms],
    )?;
    Ok(())
}

/// Forgets which login a host accepted: it refused it, or accepted one
/// that is not a saved login.
pub fn forget_accepted_login(
    conn: &Connection,
    project: &str,
    host: &str,
) -> rusqlite::Result<usize> {
    conn.execute(
        "DELETE FROM accepted_logins WHERE project_id = ?1 AND host = ?2",
        params![project, host],
    )
}

/// The hosts of one project noted as agreeing on none of the newer SSH
/// algorithms: each is offered the older ones on its first connection.
pub fn hosts_needing_older_ssh(conn: &Connection, project: &str) -> rusqlite::Result<Vec<String>> {
    let mut stmt = conn.prepare(
        "SELECT host FROM accepted_logins WHERE project_id = ?1 AND older_ssh = 1 ORDER BY host",
    )?;
    let rows = stmt.query_map(params![project], |r| r.get::<_, String>(0))?;
    rows.collect()
}

/// Notes, beside the login a host accepted, whether it needed the older
/// SSH algorithms. Kept with that login and nowhere else: a host with no
/// login noted has nothing noted of its SSH either, and forgetting the
/// login forgets this with it. How many hosts it was noted for.
pub fn note_older_ssh(
    conn: &Connection,
    project: &str,
    host: &str,
    needed: bool,
) -> rusqlite::Result<usize> {
    conn.execute(
        "UPDATE accepted_logins SET older_ssh = ?3 WHERE project_id = ?1 AND host = ?2",
        params![project, host, needed as i64],
    )
}

/// Forgets every host's note of a saved login that is being deleted: its
/// owner's projects have nothing left to offer those hosts first. A
/// project's own login of the same id as its workspace's is another login,
/// and what is noted of it stays.
pub fn forget_accepted_logins_of(
    conn: &Connection,
    owner: &LoginOwner,
    id: &str,
) -> rusqlite::Result<usize> {
    match owner {
        LoginOwner::Project(project) => conn.execute(
            "DELETE FROM accepted_logins WHERE project_id = ?1 AND credential_id = ?2",
            params![project, id],
        ),
        LoginOwner::Workspace(workspace) => conn.execute(
            "DELETE FROM accepted_logins
              WHERE credential_id = ?2
                AND project_id IN (SELECT id FROM projects WHERE workspace_id = ?1)
                AND NOT EXISTS (SELECT 1 FROM credentials c
                                 WHERE c.project_id = accepted_logins.project_id
                                   AND c.workspace_id = '' AND c.id = ?2)",
            params![workspace, id],
        ),
    }
}

// ------------------------------------------------------------------- vault

pub struct StoredCredential {
    pub id: String,
    pub label: String,
    pub kind: String,
    pub username: String,
    pub secret: (Vec<u8>, Vec<u8>),
    pub extra: Option<(Vec<u8>, Vec<u8>)>,
    pub detail: String,
    /// The workspace whose key sealed `secret` and `extra`, or `None` for
    /// the vault's own key. Only a workspace's login is ever sealed under
    /// a workspace's key, and only under its own.
    pub workspace_key: Option<String>,
}

pub fn vault_header(conn: &Connection) -> rusqlite::Result<Option<(Vec<u8>, Vec<u8>)>> {
    conn.query_row(
        "SELECT salt, verifier FROM vault_header WHERE id = 1",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .optional()
}

/// Creates the vault. Refuses to replace an existing one: overwriting the
/// header would orphan every stored credential, silently and irreversibly.
pub fn create_vault(
    conn: &Connection,
    salt: &[u8],
    verifier: &[u8],
    now_ms: i64,
) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO vault_header (id, salt, verifier, created_ms) VALUES (1, ?1, ?2, ?3)",
        params![salt, verifier, now_ms],
    )?;
    Ok(())
}

/// Removes the vault and everything in it.
///
/// The only way out of a forgotten passphrase, and it is destructive by
/// necessity — without the key the rows are unreadable, so keeping them would
/// only be keeping rubbish.
pub fn destroy_vault(conn: &Connection) -> rusqlite::Result<usize> {
    let removed = conn.execute("DELETE FROM credentials", [])?;
    // Every login is gone: no host is remembered as accepting one.
    conn.execute("DELETE FROM accepted_logins", [])?;
    // Wrapped by the key that is going: a new vault could not unwrap them.
    conn.execute("DELETE FROM workspace_keys", [])?;
    conn.execute("DELETE FROM vault_header", [])?;
    Ok(removed)
}

/// Saves a login into one project, replacing that project's login of the same
/// id. Another project's login with that id is a different row and is not
/// touched.
pub fn save_credential(
    conn: &Connection,
    project: &str,
    c: &StoredCredential,
    now_ms: i64,
) -> rusqlite::Result<()> {
    save_credential_of(conn, &LoginOwner::Project(project.to_string()), c, now_ms)
}

/// Saves a login under its owner, replacing that owner's login of the same
/// id and nobody else's.
///
/// A workspace's login is refused for Unassigned, which is no customer, and
/// for a workspace with no id; the table refuses the first as well.
pub fn save_credential_of(
    conn: &Connection,
    owner: &LoginOwner,
    c: &StoredCredential,
    now_ms: i64,
) -> rusqlite::Result<()> {
    if let LoginOwner::Workspace(w) = owner {
        if !may_hold_logins(w) {
            return Err(refused(
                "Unassigned is no customer's and holds no logins shared across a workspace.",
            ));
        }
    }
    let (project, workspace) = owner.columns();
    if let Some(sealer) = &c.workspace_key {
        if sealer != workspace {
            return Err(refused(
                "A login is sealed under its own workspace's key or the vault's, never another's.",
            ));
        }
    }
    conn.execute(
        "INSERT INTO credentials
           (id, label, kind, username, secret_nonce, secret_cipher, extra_nonce, extra_cipher, detail, created_ms, project_id, workspace_id, sealed_by)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
         ON CONFLICT(project_id, workspace_id, id) DO UPDATE SET
           label = excluded.label, kind = excluded.kind, username = excluded.username,
           secret_nonce = excluded.secret_nonce, secret_cipher = excluded.secret_cipher,
           extra_nonce = excluded.extra_nonce, extra_cipher = excluded.extra_cipher,
           detail = excluded.detail, sealed_by = excluded.sealed_by",
        params![
            c.id, c.label, c.kind, c.username,
            c.secret.0, c.secret.1,
            c.extra.as_ref().map(|e| &e.0), c.extra.as_ref().map(|e| &e.1),
            c.detail, now_ms, project, workspace, c.workspace_key.as_deref().unwrap_or("")
        ],
    )?;
    Ok(())
}

/// A constraint failure with a sentence, for a row this module will not
/// write.
fn refused(why: &str) -> rusqlite::Error {
    rusqlite::Error::SqliteFailure(
        rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CONSTRAINT),
        Some(why.to_string()),
    )
}

/// Everything about the saved credentials *except* the secrets.
///
/// A deliberately separate query from `credential`, so the listing path cannot
/// accidentally carry ciphertext towards the interface.
/// id, label, kind, username, detail, and whether it is the workspace's
/// rather than the project's own — everything about a saved credential
/// except its secrets.
pub type CredentialListing = (String, String, String, String, String, bool);

/// The logins a project may use: its own, and those of the workspace it is
/// in now. Where both have a login of one id, the project's own is the one
/// listed. With no project named there are none.
pub fn list_credentials(
    conn: &Connection,
    project: &str,
) -> rusqlite::Result<Vec<CredentialListing>> {
    if project.is_empty() {
        return Ok(Vec::new());
    }
    let workspace = login_workspace(conn, project)?;
    let mut stmt = conn.prepare(
        "SELECT id, label, kind, username, detail, workspace_id <> '' FROM credentials
          WHERE (project_id = ?1 AND workspace_id = '')
             OR (project_id = '' AND workspace_id = ?2
                 AND id NOT IN (SELECT id FROM credentials WHERE project_id = ?1 AND workspace_id = ''))
          ORDER BY label, id",
    )?;
    let rows = stmt.query_map(params![project, workspace], |r| {
        Ok((
            r.get(0)?,
            r.get(1)?,
            r.get(2)?,
            r.get(3)?,
            r.get(4)?,
            r.get(5)?,
        ))
    })?;
    rows.collect()
}

/// A login a project may use: its own, else its workspace's. There is no
/// way to ask for a login without saying whose: that is what keeps a
/// project out of another's, and a customer out of another's.
pub fn credential(
    conn: &Connection,
    project: &str,
    id: &str,
) -> rusqlite::Result<Option<StoredCredential>> {
    match reachable(conn, project, id)? {
        Some(owner) => credential_of(conn, &owner, id),
        None => Ok(None),
    }
}

/// One owner's login, exactly: that project's own, or that workspace's.
pub fn credential_of(
    conn: &Connection,
    owner: &LoginOwner,
    id: &str,
) -> rusqlite::Result<Option<StoredCredential>> {
    let (project, workspace) = owner.columns();
    conn.query_row(
        "SELECT id, label, kind, username, secret_nonce, secret_cipher, extra_nonce, extra_cipher, detail, sealed_by
           FROM credentials WHERE project_id = ?2 AND workspace_id = ?3 AND id = ?1",
        params![id, project, workspace],
        stored_credential,
    )
    .optional()
}

fn stored_credential(r: &rusqlite::Row<'_>) -> rusqlite::Result<StoredCredential> {
    let extra_nonce: Option<Vec<u8>> = r.get(6)?;
    let extra_cipher: Option<Vec<u8>> = r.get(7)?;
    Ok(StoredCredential {
        id: r.get(0)?,
        label: r.get(1)?,
        kind: r.get(2)?,
        username: r.get(3)?,
        secret: (r.get(4)?, r.get(5)?),
        extra: extra_nonce.zip(extra_cipher),
        detail: r.get(8)?,
        workspace_key: Some(r.get::<_, String>(9)?).filter(|w| !w.is_empty()),
    })
}

/// Every saved login on the machine, whoever's, left-over ones included.
///
/// Only for knowing every secret by value, so it can be cleaned out of what
/// an assistant, a log or an export is given. Never for using a login, and
/// never towards the interface.
pub fn every_credential_for_redaction(
    conn: &Connection,
) -> rusqlite::Result<Vec<StoredCredential>> {
    let mut stmt = conn.prepare(
        "SELECT id, label, kind, username, secret_nonce, secret_cipher, extra_nonce, extra_cipher, detail, sealed_by FROM credentials",
    )?;
    let rows = stmt.query_map([], stored_credential)?;
    rows.collect()
}

/// Deletes one project's own login of this id. The commands delete
/// through [`delete_credential_of`], after asking whose the login is.
#[cfg(test)]
pub fn delete_credential(conn: &Connection, project: &str, id: &str) -> rusqlite::Result<usize> {
    delete_credential_of(conn, &LoginOwner::Project(project.to_string()), id)
}

/// Deletes one owner's login of this id, and nobody else's.
pub fn delete_credential_of(
    conn: &Connection,
    owner: &LoginOwner,
    id: &str,
) -> rusqlite::Result<usize> {
    let (project, workspace) = owner.columns();
    conn.execute(
        "DELETE FROM credentials WHERE project_id = ?1 AND workspace_id = ?2 AND id = ?3",
        params![project, workspace, id],
    )
}

/// Every login a workspace keeps for all its projects, and nothing of any
/// project's own or of another workspace. None for Unassigned or a blank
/// id, which hold no workspace's logins.
pub fn workspace_credentials(
    conn: &Connection,
    workspace: &str,
) -> rusqlite::Result<Vec<StoredCredential>> {
    if !may_hold_logins(workspace) {
        return Ok(Vec::new());
    }
    let mut stmt = conn.prepare(
        "SELECT id, label, kind, username, secret_nonce, secret_cipher, extra_nonce, extra_cipher, detail, sealed_by
           FROM credentials WHERE project_id = '' AND workspace_id = ?1 ORDER BY label, id",
    )?;
    let rows = stmt.query_map(params![workspace], stored_credential)?;
    rows.collect()
}

/// Whether any login on the machine, whoever's, has this id.
pub fn credential_id_in_use(conn: &Connection, id: &str) -> rusqlite::Result<bool> {
    Ok(conn.query_row(
        "SELECT count(*) FROM credentials WHERE id = ?1",
        params![id],
        |r| r.get::<_, i64>(0),
    )? > 0)
}

/// Deletes every login of a workspace: what its deletion does to them.
pub fn delete_workspace_credentials(conn: &Connection, workspace: &str) -> rusqlite::Result<usize> {
    if workspace.is_empty() {
        return Ok(0);
    }
    conn.execute(
        "DELETE FROM credentials WHERE project_id = '' AND workspace_id = ?1",
        params![workspace],
    )
}

// ------------------------------------------------------- workspace keys

/// A workspace's key as stored: (nonce, wrapped), sealed under the vault's
/// key. None where the workspace has none yet.
pub fn workspace_key_row(
    conn: &Connection,
    workspace: &str,
) -> rusqlite::Result<Option<(Vec<u8>, Vec<u8>)>> {
    conn.query_row(
        "SELECT nonce, wrapped FROM workspace_keys WHERE workspace_id = ?1",
        params![workspace],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .optional()
}

/// Stores a workspace's wrapped key. Never replaces one: what the key
/// there sealed would no longer open.
pub fn store_workspace_key(
    conn: &Connection,
    workspace: &str,
    nonce: &[u8],
    wrapped: &[u8],
    now_ms: i64,
) -> rusqlite::Result<()> {
    if !may_hold_logins(workspace) {
        return Err(refused(
            "Unassigned is no customer's and has no key of its own.",
        ));
    }
    conn.execute(
        "INSERT INTO workspace_keys (workspace_id, nonce, wrapped, created_ms) VALUES (?1, ?2, ?3, ?4)",
        params![workspace, nonce, wrapped, now_ms],
    )?;
    Ok(())
}

/// Deletes a workspace's key, which leaves nothing that can open what it
/// sealed. What deleting the workspace does, in its transaction.
pub fn delete_workspace_key(conn: &Connection, workspace: &str) -> rusqlite::Result<usize> {
    conn.execute(
        "DELETE FROM workspace_keys WHERE workspace_id = ?1",
        params![workspace],
    )
}

/// The keys of workspaces that are gone: left by a deletion that failed
/// half-way, or by an older copy. Returns how many went.
pub fn delete_orphan_workspace_keys(conn: &Connection) -> rusqlite::Result<usize> {
    conn.execute(
        "DELETE FROM workspace_keys WHERE workspace_id NOT IN (SELECT id FROM workspaces)",
        [],
    )
}

/// Every workspace's login still sealed under the vault's key, by
/// workspace: what the next unlock seals again under each workspace's key.
pub fn workspace_logins_under_the_vault_key(
    conn: &Connection,
) -> rusqlite::Result<Vec<(String, StoredCredential)>> {
    let mut stmt = conn.prepare(
        "SELECT id, label, kind, username, secret_nonce, secret_cipher, extra_nonce, extra_cipher, detail, sealed_by, workspace_id
           FROM credentials WHERE project_id = '' AND workspace_id <> '' AND sealed_by = '' ORDER BY workspace_id, id",
    )?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(10)?, stored_credential(r)?)))?;
    rows.collect()
}

/// Replaces a workspace's login's sealed secrets with the same secrets
/// sealed under the workspace's key, and says so. Only a row still under
/// the vault's key is touched; returns whether one was.
pub fn reseal_under_workspace_key(
    conn: &Connection,
    workspace: &str,
    id: &str,
    secret: &(Vec<u8>, Vec<u8>),
    extra: Option<&(Vec<u8>, Vec<u8>)>,
) -> rusqlite::Result<bool> {
    let n = conn.execute(
        "UPDATE credentials SET secret_nonce = ?3, secret_cipher = ?4, extra_nonce = ?5, extra_cipher = ?6, sealed_by = ?1
          WHERE project_id = '' AND workspace_id = ?1 AND id = ?2 AND sealed_by = ''",
        params![workspace, id, secret.0, secret.1, extra.map(|e| &e.0), extra.map(|e| &e.1)],
    )?;
    Ok(n == 1)
}

/// Makes what was just deleted unrecoverable from the files: the deleted
/// cells are overwritten as they go (`secure_delete`), and the write-ahead
/// log, which still holds the pages as they were, is copied back and
/// truncated to nothing. Returns whether the log could be emptied; another
/// connection reading at that moment holds it, and the next checkpoint
/// finishes the job.
pub fn erase_deleted(conn: &Connection) -> rusqlite::Result<bool> {
    let (busy, _log, _done): (i64, i64, i64) =
        conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })?;
    Ok(busy == 0)
}

// --------------------------------------------------------- owners

/// The project that owns no project's logins: the ones left from before a
/// login had an owner, or whose project was deleted before deleting took
/// them along. Nothing lists or opens these.
pub const NO_PROJECT: &str = "";

/// Whose a saved login is: one project's, or every project's of one
/// workspace, typed once for a customer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoginOwner {
    Project(String),
    Workspace(String),
}

impl LoginOwner {
    /// The (project_id, workspace_id) the row is kept under.
    fn columns(&self) -> (&str, &str) {
        match self {
            LoginOwner::Project(p) => (p.as_str(), ""),
            LoginOwner::Workspace(w) => ("", w.as_str()),
        }
    }
}

/// Whether a workspace can keep logins for all its projects: Unassigned
/// is no customer, so it cannot.
pub fn may_hold_logins(workspace: &str) -> bool {
    !workspace.trim().is_empty() && workspace != crate::workspaces::UNASSIGNED
}

/// How many logins a workspace keeps for all its projects, and nothing of
/// them: no label, no username, no secret. Unassigned keeps none.
pub fn workspace_login_count(conn: &Connection, workspace: &str) -> rusqlite::Result<usize> {
    if !may_hold_logins(workspace) {
        return Ok(0);
    }
    let n: i64 = conn.query_row(
        "SELECT COUNT(*) FROM credentials WHERE project_id = '' AND workspace_id = ?1",
        params![workspace],
        |r| r.get(0),
    )?;
    Ok(n as usize)
}

/// The workspace whose logins a project may use: the one it is in at the
/// moment of asking, read from the projects table, so a project moved to
/// another customer stops reaching the first one's logins at once. None in
/// Unassigned, and none for a project that does not exist.
pub fn login_workspace(conn: &Connection, project: &str) -> rusqlite::Result<Option<String>> {
    if project.is_empty() {
        return Ok(None);
    }
    Ok(crate::workspaces::workspace_of(conn, project)?.filter(|w| may_hold_logins(w)))
}

/// Whose login `id` is, as `project` reaches it: the project's own first,
/// else its workspace's. None when it reaches neither.
fn reachable(conn: &Connection, project: &str, id: &str) -> rusqlite::Result<Option<LoginOwner>> {
    if project.is_empty() {
        return Ok(None);
    }
    let own = conn
        .query_row(
            "SELECT 1 FROM credentials WHERE project_id = ?1 AND workspace_id = '' AND id = ?2",
            params![project, id],
            |_| Ok(()),
        )
        .optional()?
        .is_some();
    if own {
        return Ok(Some(LoginOwner::Project(project.to_string())));
    }
    if let Some(workspace) = login_workspace(conn, project)? {
        let shared = conn
            .query_row(
                "SELECT 1 FROM credentials WHERE project_id = '' AND workspace_id = ?1 AND id = ?2",
                params![workspace, id],
                |_| Ok(()),
            )
            .optional()?
            .is_some();
        if shared {
            return Ok(Some(LoginOwner::Workspace(workspace)));
        }
    }
    Ok(None)
}

/// Whether the open project may use this login, and whose it is: the
/// project's own, or the workspace's the project is in now. With no
/// project open nothing may be used: a login is a project's or its
/// customer's, and the start screen is neither.
pub fn may_use_credential(
    conn: &Connection,
    open: Option<&str>,
    id: &str,
) -> Result<LoginOwner, String> {
    let project = open
        .filter(|p| !p.is_empty())
        .ok_or("Open a project first: a saved login belongs to one project.")?;
    match reachable(conn, project, id).map_err(|e| e.to_string())? {
        Some(owner) => Ok(owner),
        None => Err("This project has no such saved login.".into()),
    }
}

/// How many logins belong to no project and no workspace.
pub fn unowned_credentials(conn: &Connection) -> rusqlite::Result<usize> {
    conn.query_row(
        "SELECT count(*) FROM credentials WHERE project_id = ?1 AND workspace_id = ''",
        params![NO_PROJECT],
        |r| r.get::<_, i64>(0),
    )
    .map(|n| n as usize)
}

/// Removes the logins that belong to no project and no workspace.
pub fn delete_unowned_credentials(conn: &Connection) -> rusqlite::Result<usize> {
    conn.execute(
        "DELETE FROM credentials WHERE project_id = ?1 AND workspace_id = ''",
        params![NO_PROJECT],
    )
}

/// Every saved login on the machine, whoever's — only for the count beside
/// "discard the vault", which discards them all.
pub fn count_credentials(conn: &Connection) -> rusqlite::Result<usize> {
    conn.query_row("SELECT count(*) FROM credentials", [], |r| {
        r.get::<_, i64>(0)
    })
    .map(|n| n as usize)
}

#[cfg(test)]
mod tests {
    /// On macOS everything went to `~/.local/share/Corelens` — a
    /// dotfolder Finder hides — so a debug log written there could not be
    /// found, which looks exactly like one that was never written.
    ///
    /// The platform is a parameter so this can be asserted from Linux. 0
    /// was a platform branch that no test here could see and that was wrong on
    /// macOS for months; once in a day is enough.
    #[test]
    fn each_platform_keeps_its_data_where_that_platform_keeps_data() {
        use std::path::PathBuf;
        let home = || Some(PathBuf::from("/Users/someone"));
        // Windows: %LOCALAPPDATA%, whatever else is set.
        assert_eq!(
            super::base_dir_for(
                super::DataHome::Windows,
                Some(PathBuf::from("C:\\Users\\a\\AppData\\Local")),
                None,
                home()
            ),
            Some(PathBuf::from("C:\\Users\\a\\AppData\\Local")),
        );
        // macOS: Application Support, which Finder shows and a Mac expects.
        assert_eq!(
            super::base_dir_for(
                super::DataHome::MacOs,
                None,
                Some(PathBuf::from("/xdg")),
                home()
            ),
            Some(PathBuf::from("/Users/someone/Library/Application Support")),
        );
        // Linux: XDG first, then the default underneath HOME.
        assert_eq!(
            super::base_dir_for(
                super::DataHome::Xdg,
                None,
                Some(PathBuf::from("/xdg")),
                home()
            ),
            Some(PathBuf::from("/xdg")),
        );
        assert_eq!(
            super::base_dir_for(super::DataHome::Xdg, None, None, home()),
            Some(PathBuf::from("/Users/someone/.local/share")),
        );
        // Nothing to go on is nothing, not a guess.
        assert_eq!(
            super::base_dir_for(super::DataHome::MacOs, None, None, None),
            None
        );
    }

    /// The old folder is carried across, or a Mac user's projects would all
    /// appear to have been deleted the day this shipped.
    #[test]
    fn the_folder_that_was_there_before_is_adopted_whole() {
        let root = tempfile::tempdir().expect("tempdir");
        let old = root.path().join("old/Corelens Desktop");
        std::fs::create_dir_all(old.join("logs")).expect("old");
        std::fs::write(old.join("corelens.db"), b"a database").expect("db");
        std::fs::write(old.join("logs/crawl-1.log"), b"a log").expect("log");
        let new = root.path().join("new/Corelens Desktop");

        super::adopt_from(&old, &new);
        assert_eq!(
            std::fs::read(new.join("corelens.db")).expect("db came across"),
            b"a database"
        );
        assert_eq!(
            std::fs::read(new.join("logs/crawl-1.log")).expect("subfolders come across too"),
            b"a log",
        );

        // Already there: nothing is touched, so a later run cannot overwrite
        // newer data with older.
        std::fs::write(new.join("corelens.db"), b"newer").expect("newer");
        super::adopt_from(&old, &new);
        assert_eq!(
            std::fs::read(new.join("corelens.db")).expect("db"),
            b"newer"
        );
    }

    /// Everything the operator types lives in one file, and that file
    /// is not inside the program.
    ///
    /// "if I put my creds I want it saved on my machine ... even after
    /// upgrade it shouldn't get wiped". An upgrade replaces the install
    /// directory; it does not touch %LOCALAPPDATA%. This pins that, so a
    /// refactor that moved the database next to the executable — which would
    /// look fine on a dev machine and wipe every project on the next upgrade
    /// — fails here instead of in the field.
    #[test]
    fn the_data_directory_is_not_inside_the_program() {
        let dir = super::data_dir();
        let text = dir.to_string_lossy().to_string();

        assert!(
            text.ends_with(super::DATA_FOLDER),
            "the data directory must be the app's own folder, got {text}"
        );

        // Wherever the test binary is, the data must not be under it: that is
        // the install directory's stand-in here.
        let exe = std::env::current_exe().expect("current exe");
        let exe_dir = exe.parent().expect("exe dir");
        assert!(
            !dir.starts_with(exe_dir),
            "the database would be replaced by an upgrade: {text} is under {}",
            exe_dir.display()
        );

        // And it is an absolute path, so it does not follow the working
        // directory the app happens to be launched from.
        assert!(
            dir.is_absolute() || text == "./Corelens",
            "not a fixed location: {text}"
        );
    }

    /// The vault is in that same database rather than a file of its own, so
    /// "my data survives" is one question and not two.
    #[test]
    fn the_vault_lives_in_the_same_database_as_everything_else() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("corelens.db");
        let conn = super::open(&path).expect("open");
        let tables: Vec<String> = conn
            .prepare("SELECT name FROM sqlite_master WHERE type='table'")
            .expect("prepare")
            .query_map([], |r| r.get(0))
            .expect("query")
            .filter_map(Result::ok)
            .collect();
        assert!(
            tables
                .iter()
                .any(|t| t.contains("credential") || t.contains("vault")),
            "the vault is not in this database: {tables:?}"
        );
        assert!(tables.iter().any(|t| t == "projects"), "{tables:?}");
        assert!(tables.iter().any(|t| t == "app_settings"), "{tables:?}");
        assert!(tables.iter().any(|t| t == "host_keys"), "{tables:?}");
    }

    fn cred(id: &str, label: &str) -> StoredCredential {
        StoredCredential {
            id: id.into(),
            label: label.into(),
            kind: "ssh".into(),
            username: "netops".into(),
            secret: (vec![1, 2, 3], vec![9, 9, 9]),
            extra: Some((vec![4, 5, 6], vec![8, 8, 8])),
            detail: String::new(),
            workspace_key: None,
        }
    }

    #[test]
    fn a_vault_can_only_be_created_once() {
        // Replacing the header would orphan every stored credential, silently
        // and with no way back.
        let conn = mem();
        assert!(vault_header(&conn).unwrap().is_none());
        create_vault(&conn, b"salt", b"verifier", 1).unwrap();
        assert!(create_vault(&conn, b"other", b"other", 2).is_err());

        let (salt, verifier) = vault_header(&conn).unwrap().unwrap();
        assert_eq!(salt, b"salt");
        assert_eq!(verifier, b"verifier");
    }

    #[test]
    fn listing_credentials_returns_no_ciphertext_at_all() {
        // The listing feeds the interface. Its query is deliberately separate
        // from the one that reads a secret, so this path cannot carry
        // ciphertext towards the front end even by mistake.
        let conn = mem();
        save_credential(&conn, "p", &cred("a", "Core switches"), 1).unwrap();

        let listed = list_credentials(&conn, "p").unwrap();
        assert_eq!(listed.len(), 1);
        let (id, label, kind, username, _detail, _shared) = &listed[0];
        assert_eq!(
            (
                id.as_str(),
                label.as_str(),
                kind.as_str(),
                username.as_str()
            ),
            ("a", "Core switches", "ssh", "netops")
        );
    }

    #[test]
    fn asking_for_a_credential_that_was_wiped_is_an_answer_not_a_failure() {
        // A project stores ids, the vault is machine-wide and outlives
        // any one project, so an id goes stale whenever a credential is wiped
        // or the project travels to another machine. `credential_exists` is
        // built on this returning `None` rather than erroring, and a whole
        // crawl used to die on the `?` that followed.
        let conn = mem();
        save_credential(&conn, "p", &cred("a", "Core"), 1).unwrap();
        assert!(credential(&conn, "p", "a").unwrap().is_some());
        assert!(credential(&conn, "p", "never-existed").unwrap().is_none());
        delete_credential(&conn, "p", "a").unwrap();
        assert!(credential(&conn, "p", "a").unwrap().is_none());
    }

    #[test]
    fn a_credential_round_trips_with_both_secrets() {
        let conn = mem();
        save_credential(&conn, "p", &cred("a", "Core"), 1).unwrap();
        let got = credential(&conn, "p", "a").unwrap().unwrap();
        assert_eq!(got.secret, (vec![1, 2, 3], vec![9, 9, 9]));
        assert_eq!(got.extra, Some((vec![4, 5, 6], vec![8, 8, 8])));
    }

    #[test]
    fn a_credential_without_a_second_secret_stays_without_one() {
        // An SSH credential with no enable password, or v3 with no privacy.
        let conn = mem();
        let mut c = cred("a", "Core");
        c.extra = None;
        save_credential(&conn, "p", &c, 1).unwrap();
        assert_eq!(credential(&conn, "p", "a").unwrap().unwrap().extra, None);
    }

    #[test]
    fn saving_the_same_id_updates_rather_than_duplicating() {
        let conn = mem();
        save_credential(&conn, "p", &cred("a", "Old name"), 1).unwrap();
        save_credential(&conn, "p", &cred("a", "New name"), 2).unwrap();
        let listed = list_credentials(&conn, "p").unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].1, "New name");
    }

    #[test]
    fn destroying_the_vault_takes_the_credentials_with_it() {
        // Without the key the rows are unreadable, so keeping them would only
        // be keeping rubbish — and leaving them would make a fresh vault look
        // like it had contents.
        let conn = mem();
        create_vault(&conn, b"salt", b"verifier", 1).unwrap();
        save_credential(&conn, "p", &cred("a", "One"), 1).unwrap();
        save_credential(&conn, "p", &cred("b", "Two"), 1).unwrap();

        assert_eq!(destroy_vault(&conn).unwrap(), 2);
        assert!(vault_header(&conn).unwrap().is_none());
        assert!(list_credentials(&conn, "p").unwrap().is_empty());
        // And a new vault can be created afterwards.
        assert!(create_vault(&conn, b"new", b"new", 2).is_ok());
    }

    #[test]
    fn one_credential_can_be_deleted_without_touching_the_rest() {
        let conn = mem();
        save_credential(&conn, "p", &cred("a", "One"), 1).unwrap();
        save_credential(&conn, "p", &cred("b", "Two"), 1).unwrap();
        assert_eq!(delete_credential(&conn, "p", "a").unwrap(), 1);
        let listed = list_credentials(&conn, "p").unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].0, "b");
    }

    #[test]
    fn host_keys_round_trip() {
        let conn = mem();
        remember_host_key(&conn, "p", "10.1.1.1:22", "SHA256:aaa", 1).unwrap();
        remember_host_key(&conn, "p", "10.1.1.2:22", "SHA256:bbb", 2).unwrap();
        let all = all_host_keys(&conn, "p").unwrap();
        assert_eq!(all.len(), 2);
        assert!(all.contains(&("10.1.1.1:22".into(), "SHA256:aaa".into())));
    }

    #[test]
    fn remembering_never_overwrites_a_key_that_already_exists() {
        // The case the whole mechanism exists for. If a second sighting could
        // silently replace the first, a changed key would never be detected.
        let conn = mem();
        remember_host_key(&conn, "p", "10.1.1.1:22", "SHA256:original", 1).unwrap();
        remember_host_key(&conn, "p", "10.1.1.1:22", "SHA256:different", 2).unwrap();
        let all = all_host_keys(&conn, "p").unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].1, "SHA256:original", "the stored key must not move");
    }

    #[test]
    fn clearing_reports_how_many_were_forgotten() {
        // The count is what the confirmation message needs.
        let conn = mem();
        remember_host_key(&conn, "p", "a:22", "SHA256:a", 1).unwrap();
        remember_host_key(&conn, "p", "b:22", "SHA256:b", 1).unwrap();
        assert_eq!(clear_host_keys(&conn, "p").unwrap(), 2);
        assert!(all_host_keys(&conn, "p").unwrap().is_empty());
        assert_eq!(
            clear_host_keys(&conn, "p").unwrap(),
            0,
            "clearing an empty store is not an error"
        );
    }

    #[test]
    fn one_device_can_be_forgotten_without_touching_the_rest() {
        let conn = mem();
        remember_host_key(&conn, "p", "a:22", "SHA256:a", 1).unwrap();
        remember_host_key(&conn, "p", "b:22", "SHA256:b", 1).unwrap();
        assert_eq!(forget_host_key(&conn, "p", "a:22").unwrap(), 1);
        let all = all_host_keys(&conn, "p").unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].0, "b:22");
    }

    #[test]
    fn settings_round_trip_and_survive_being_overwritten() {
        let conn = mem();
        assert_eq!(all_settings(&conn).unwrap().get("backupFolder"), None);

        set_setting(&conn, "backupFolder", Some("/home/me/backups")).unwrap();
        assert_eq!(
            all_settings(&conn)
                .unwrap()
                .get("backupFolder")
                .map(String::as_str),
            Some("/home/me/backups")
        );

        set_setting(&conn, "backupFolder", Some("/home/me/other")).unwrap();
        assert_eq!(
            all_settings(&conn)
                .unwrap()
                .get("backupFolder")
                .map(String::as_str),
            Some("/home/me/other")
        );
        assert_eq!(
            all_settings(&conn).unwrap().len(),
            1,
            "an update, not a second row"
        );
    }

    #[test]
    fn clearing_a_setting_makes_it_unset_rather_than_empty() {
        // A folder that has been un-chosen must read the same as one never
        // chosen, or the UI has two states meaning the same thing.
        let conn = mem();
        set_setting(&conn, "exportFolder", Some("/tmp/x")).unwrap();
        set_setting(&conn, "exportFolder", None).unwrap();
        assert_eq!(all_settings(&conn).unwrap().get("exportFolder"), None);

        set_setting(&conn, "exportFolder", Some("")).unwrap();
        assert_eq!(all_settings(&conn).unwrap().get("exportFolder"), None);
        assert!(all_settings(&conn).unwrap().is_empty());
    }

    /// What one project is shaped by must not shape the next one.
    ///
    /// Settings saved on one project used to appear when a new project was
    /// started; this test holds that they no longer do.
    #[test]
    fn a_projects_settings_are_its_own() {
        let conn = mem();
        upsert_project(&conn, &pkg("one", "Customer A")).unwrap();
        upsert_project(&conn, &pkg("two", "Customer B")).unwrap();

        set_project_setting(&conn, "one", "backupFolder", Some("/a/backups")).unwrap();
        set_project_setting(&conn, "one", "backupFilePattern", Some("{device}-{date}")).unwrap();

        // The second project sees none of it, because it never chose any.
        let two = project_settings(&conn, "two").unwrap();
        assert!(
            two.is_empty(),
            "a new project inherited another's settings: {two:?}"
        );

        // And the first still has exactly what it chose.
        let one = project_settings(&conn, "one").unwrap();
        assert_eq!(
            one.get("backupFolder").map(String::as_str),
            Some("/a/backups")
        );
        assert_eq!(
            one.get("backupFilePattern").map(String::as_str),
            Some("{device}-{date}")
        );

        // They do not collide when both set the same key to different values.
        set_project_setting(&conn, "two", "backupFolder", Some("/b/backups")).unwrap();
        assert_eq!(
            project_settings(&conn, "one")
                .unwrap()
                .get("backupFolder")
                .map(String::as_str),
            Some("/a/backups"),
        );
        assert_eq!(
            project_settings(&conn, "two")
                .unwrap()
                .get("backupFolder")
                .map(String::as_str),
            Some("/b/backups"),
        );

        // Clearing one clears only that one.
        set_project_setting(&conn, "two", "backupFolder", None).unwrap();
        assert!(project_settings(&conn, "two").unwrap().is_empty());
        assert_eq!(project_settings(&conn, "one").unwrap().len(), 2);
    }

    /// The migration keeps every existing project exactly as it was, and stops
    /// there — the next project made starts clean.
    #[test]
    fn the_split_carries_what_existed_and_then_stops() {
        // A database as it was before schema 2: one shared backup folder.
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE schema_info (version INTEGER NOT NULL);
             INSERT INTO schema_info (version) VALUES (1);",
        )
        .unwrap();
        migrate(&conn).unwrap();
        // migrate() creates the tables; put the old-world state in by hand and
        // run the split directly, which is what an upgrade does.
        upsert_project(&conn, &pkg("one", "Customer A")).unwrap();
        upsert_project(&conn, &pkg("two", "Customer B")).unwrap();
        set_setting(&conn, "backupFolder", Some("/shared")).unwrap();
        set_setting(&conn, "backupFilePattern", Some("{device}")).unwrap();
        set_setting(&conn, "iconLibraryDir", Some("/icons")).unwrap();
        split_settings_per_project(&conn).unwrap();

        // Both projects kept what they had been sharing.
        for id in ["one", "two"] {
            let mine = project_settings(&conn, id).unwrap();
            assert_eq!(
                mine.get("backupFolder").map(String::as_str),
                Some("/shared"),
                "{id}"
            );
            assert_eq!(
                mine.get("backupFilePattern").map(String::as_str),
                Some("{device}"),
                "{id}"
            );
        }

        // The shared table no longer carries them, so nothing can inherit.
        let shared = all_settings(&conn).unwrap();
        assert_eq!(shared.get("backupFolder"), None);
        assert_eq!(shared.get("backupFilePattern"), None);
        // But what is genuinely about this computer stays where it was.
        assert_eq!(
            shared.get("iconLibraryDir").map(String::as_str),
            Some("/icons")
        );

        // A project made after the split starts with nothing.
        upsert_project(&conn, &pkg("three", "Customer C")).unwrap();
        assert!(project_settings(&conn, "three").unwrap().is_empty());
    }

    /// The upgrade that runs on a machine that already has projects and a
    /// backup folder — end to end through `migrate`, not by calling the split
    /// by hand.
    ///
    /// This is the path that runs once on an existing database, and it
    /// must not lose the folder its backups are already in.
    #[test]
    fn upgrading_a_real_database_keeps_every_project_working() {
        let conn = Connection::open_in_memory().unwrap();
        // Build the schema, then wind the version back to 1 and put the
        // world as it was: two projects sharing one machine-wide folder.
        migrate(&conn).unwrap();
        conn.execute("DELETE FROM project_settings", []).unwrap();
        conn.execute("UPDATE schema_info SET version = 1", [])
            .unwrap();
        upsert_project(&conn, &pkg("one", "Customer A")).unwrap();
        upsert_project(&conn, &pkg("two", "Customer B")).unwrap();
        set_setting(&conn, "backupFolder", Some("/customers/backups")).unwrap();
        set_setting(&conn, "scanSubnets", Some("192.0.2.0/24")).unwrap();
        set_setting(&conn, "sshFontSize", Some("14")).unwrap();

        // The upgrade.
        migrate(&conn).unwrap();
        let version: i64 = conn
            .query_row("SELECT version FROM schema_info LIMIT 1", [], |r| r.get(0))
            .unwrap();
        assert_eq!(version, SCHEMA_VERSION);

        // Nobody lost anything they were using.
        for id in ["one", "two"] {
            let mine = project_settings(&conn, id).unwrap();
            assert_eq!(
                mine.get("backupFolder").map(String::as_str),
                Some("/customers/backups"),
                "{id}"
            );
            assert_eq!(
                mine.get("scanSubnets").map(String::as_str),
                Some("192.0.2.0/24"),
                "{id}"
            );
        }
        // The terminal preference is about this computer and did not move.
        assert_eq!(
            all_settings(&conn)
                .unwrap()
                .get("sshFontSize")
                .map(String::as_str),
            Some("14")
        );
        // And nothing project-shaped is left to be inherited.
        let shared = all_settings(&conn).unwrap();
        for key in PROJECT_KEYS {
            assert_eq!(shared.get(key), None, "{key} is still shared");
        }

        // Running it twice changes nothing — an upgrade is not re-run, but a
        // migration that is only safe once is a migration waiting to go wrong.
        migrate(&conn).unwrap();
        assert_eq!(
            project_settings(&conn, "one")
                .unwrap()
                .get("backupFolder")
                .map(String::as_str),
            Some("/customers/backups"),
        );
    }

    #[test]
    fn settings_are_independent_of_each_other() {
        let conn = mem();
        set_setting(&conn, "backupFolder", Some("/b")).unwrap();
        set_setting(&conn, "exportFolder", Some("/e")).unwrap();
        set_setting(&conn, "iconLibraryDir", Some("/i")).unwrap();
        let all = all_settings(&conn).unwrap();
        assert_eq!(all.get("backupFolder").map(String::as_str), Some("/b"));
        assert_eq!(all.get("exportFolder").map(String::as_str), Some("/e"));
        assert_eq!(all.get("iconLibraryDir").map(String::as_str), Some("/i"));
    }

    fn tmp_base() -> PathBuf {
        std::env::temp_dir().join(format!("cv-adopt-{}", uuid::Uuid::new_v4()))
    }

    /// An installed Coreview's folder, database and all, opens under the
    /// current name on the first start.
    #[test]
    fn adopts_the_folder_the_app_had_before_its_last_rename() {
        let base = tmp_base();
        let old = base.join("Coreview");
        std::fs::create_dir_all(old.join("logs")).unwrap();
        std::fs::create_dir_all(old.join("diagnostics/collection-1")).unwrap();
        std::fs::write(old.join("coreview.db"), b"old-bytes").unwrap();
        std::fs::write(old.join("coreview.db-wal"), b"old-wal").unwrap();
        std::fs::write(old.join("coreview.db-shm"), b"old-shm").unwrap();
        std::fs::write(old.join("logs/crawl-1.log"), b"a log").unwrap();
        std::fs::write(old.join("diagnostics/collection-1/run.json"), b"{}").unwrap();

        let new_dir = base.join(DATA_FOLDER);
        adopt_previous(&base, None, &new_dir);

        // Renamed, not just copied: the app opens corelens.db, so a verbatim
        // copy would leave the projects stranded beside an empty database.
        assert_eq!(std::fs::read(new_dir.join(DB_FILE)).unwrap(), b"old-bytes");
        assert_eq!(
            std::fs::read(new_dir.join("corelens.db-wal")).unwrap(),
            b"old-wal"
        );
        assert_eq!(
            std::fs::read(new_dir.join("corelens.db-shm")).unwrap(),
            b"old-shm"
        );
        assert!(!new_dir.join("coreview.db").exists());
        assert_eq!(
            std::fs::read(new_dir.join("logs/crawl-1.log")).unwrap(),
            b"a log"
        );
        assert_eq!(
            std::fs::read(new_dir.join("diagnostics/collection-1/run.json")).unwrap(),
            b"{}"
        );
        // Copied, not moved: the earlier version still finds its data.
        assert_eq!(
            std::fs::read(old.join("coreview.db")).unwrap(),
            b"old-bytes"
        );
        std::fs::remove_dir_all(&base).ok();
    }

    #[test]
    fn adopts_a_livetopo_database_when_there_is_nothing_newer() {
        let base = tmp_base();
        let old = base.join("LiveTopo");
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join("livetopo.db"), b"old-bytes").unwrap();
        std::fs::write(old.join("livetopo.db-wal"), b"old-wal").unwrap();

        let new_dir = base.join(DATA_FOLDER);
        adopt_previous(&base, None, &new_dir);

        assert_eq!(std::fs::read(new_dir.join(DB_FILE)).unwrap(), b"old-bytes");
        assert_eq!(
            std::fs::read(new_dir.join("corelens.db-wal")).unwrap(),
            b"old-wal"
        );
        assert!(!new_dir.join("livetopo.db").exists());
        assert!(old.join("livetopo.db").exists());
        std::fs::remove_dir_all(&base).ok();
    }

    /// Both earlier names on disk: the newer one is what the operator was
    /// last using, so it is the one carried across, and only it.
    #[test]
    fn the_newest_earlier_name_wins() {
        let base = tmp_base();
        std::fs::create_dir_all(base.join("Coreview")).unwrap();
        std::fs::create_dir_all(base.join("LiveTopo")).unwrap();
        std::fs::write(base.join("Coreview/coreview.db"), b"newer").unwrap();
        std::fs::write(base.join("LiveTopo/livetopo.db"), b"older").unwrap();

        let new_dir = base.join(DATA_FOLDER);
        adopt_previous(&base, None, &new_dir);

        assert_eq!(std::fs::read(new_dir.join(DB_FILE)).unwrap(), b"newer");
        std::fs::remove_dir_all(&base).ok();
    }

    /// A Mac that last ran a build which wrote to the XDG folder.
    #[test]
    fn a_mac_folder_under_the_earlier_home_is_adopted_too() {
        let base = tmp_base();
        let xdg = base.join("xdg");
        std::fs::create_dir_all(xdg.join("Coreview")).unwrap();
        std::fs::write(xdg.join("Coreview/coreview.db"), b"from-xdg").unwrap();

        let support = base.join("Application Support");
        let new_dir = support.join(DATA_FOLDER);
        adopt_previous(&support, Some(&xdg), &new_dir);

        assert_eq!(std::fs::read(new_dir.join(DB_FILE)).unwrap(), b"from-xdg");
        std::fs::remove_dir_all(&base).ok();
    }

    #[test]
    fn never_overwrites_data_that_is_already_there() {
        let base = tmp_base();
        let new_dir = base.join(DATA_FOLDER);
        std::fs::create_dir_all(base.join("Coreview")).unwrap();
        std::fs::create_dir_all(base.join("LiveTopo")).unwrap();
        std::fs::create_dir_all(&new_dir).unwrap();
        std::fs::write(base.join("Coreview/coreview.db"), b"old-bytes").unwrap();
        std::fs::write(base.join("LiveTopo/livetopo.db"), b"older-bytes").unwrap();
        std::fs::write(new_dir.join(DB_FILE), b"current-bytes").unwrap();

        adopt_previous(&base, None, &new_dir);

        assert_eq!(
            std::fs::read(new_dir.join(DB_FILE)).unwrap(),
            b"current-bytes"
        );
        std::fs::remove_dir_all(&base).ok();
    }

    #[test]
    fn does_nothing_when_there_is_no_old_install() {
        let base = tmp_base();
        let new_dir = base.join(DATA_FOLDER);
        adopt_previous(&base, None, &new_dir);
        assert!(!new_dir.exists());
        std::fs::remove_dir_all(&base).ok();
    }

    /// The window's storage under the old identifier opens under the new
    /// one.
    #[test]
    fn the_webview_profile_comes_across_with_the_identifier() {
        let base = tmp_base();
        let old = base.join("net.coreview.app/EBWebView/Default/Local Storage");
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join("leveldb.log"), b"kept views").unwrap();

        adopt_webview_from(&base);

        let came = base
            .join(IDENTIFIER)
            .join("EBWebView/Default/Local Storage/leveldb.log");
        assert_eq!(std::fs::read(came).unwrap(), b"kept views");
        assert!(old.join("leveldb.log").exists(), "copied, not moved");

        // Once only: a later start never brings the old profile back over
        // what the renamed app has written since.
        std::fs::write(base.join(IDENTIFIER).join("newer"), b"x").unwrap();
        std::fs::write(old.join("leveldb.log"), b"stale").unwrap();
        adopt_webview_from(&base);
        assert_eq!(
            std::fs::read(
                base.join(IDENTIFIER)
                    .join("EBWebView/Default/Local Storage/leveldb.log")
            )
            .unwrap(),
            b"kept views"
        );
        std::fs::remove_dir_all(&base).ok();
    }

    #[test]
    fn the_webview_lives_where_each_platform_keeps_it() {
        let p = |s: &str| Some(PathBuf::from(s));
        assert_eq!(
            webview_homes(DataHome::Windows, p("C:/L"), None, p("C:/U")),
            p("C:/L")
        );
        assert_eq!(
            webview_homes(DataHome::Xdg, None, None, p("/home/u")),
            p("/home/u/.local/share")
        );
        assert_eq!(
            webview_homes(DataHome::MacOs, None, None, p("/Users/u")),
            p("/Users/u/Library/WebKit")
        );
    }

    /// The identifier the code carries storage to is the one the bundle
    /// is built with.
    #[test]
    fn the_identifier_is_the_bundle_s() {
        let conf: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        assert_eq!(conf["identifier"], IDENTIFIER);
        assert!(!PREVIOUS_IDENTIFIERS.contains(&IDENTIFIER));
    }

    /// This product installs beside Corelens Desktop and must never open,
    /// copy or write its data: a shared folder would be two programs on one
    /// database.
    #[test]
    fn corelens_desktop_s_data_is_neither_used_nor_adopted() {
        assert_ne!(DATA_FOLDER, "Corelens Desktop");
        assert_ne!(IDENTIFIER, "com.corelens.desktop");
        assert!(PREVIOUS_NAMES
            .iter()
            .all(|(folder, _)| *folder != "Corelens Desktop"));
        assert!(!PREVIOUS_IDENTIFIERS.contains(&"com.corelens.desktop"));
    }

    #[test]
    fn only_the_database_is_renamed() {
        assert_eq!(renamed_db_file("coreview.db", "coreview"), "corelens.db");
        assert_eq!(
            renamed_db_file("coreview.db-journal", "coreview"),
            "corelens.db-journal"
        );
        assert_eq!(
            renamed_db_file("coreview-notes.txt", "coreview"),
            "coreview-notes.txt"
        );
        assert_eq!(renamed_db_file("logs", "coreview"), "logs");
    }
    use super::*;

    fn mem() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        migrate(&c).unwrap();
        c
    }

    /// A login is one project's: saved, listed, opened and deleted
    /// there and nowhere else, with no project open least of all.
    #[test]
    fn a_login_belongs_to_one_project_and_nothing_else_sees_it() {
        let c = mem();
        upsert_project(&c, &pkg("pa", "Customer A")).unwrap();
        upsert_project(&c, &pkg("pb", "Customer B")).unwrap();
        let cred = |id: &str, kind: &str, secret: u8| StoredCredential {
            id: id.into(),
            label: format!("{id} label"),
            kind: kind.into(),
            username: "reader".into(),
            secret: (vec![1], vec![secret]),
            extra: None,
            detail: String::new(),
            workspace_key: None,
        };
        save_credential(&c, "pa", &cred("a-ssh", "ssh", 2), 1).unwrap();
        save_credential(&c, "pb", &cred("b-key", "meraki", 3), 1).unwrap();

        let ids = |project: &str| {
            list_credentials(&c, project)
                .unwrap()
                .into_iter()
                .map(|l| l.0)
                .collect::<Vec<_>>()
        };
        assert_eq!(ids("pa"), ["a-ssh"], "A lists only its own");
        assert_eq!(ids("pb"), ["b-key"], "B lists only its own");

        assert_eq!(
            may_use_credential(&c, Some("pa"), "a-ssh").unwrap(),
            LoginOwner::Project("pa".into())
        );
        assert!(
            may_use_credential(&c, Some("pa"), "b-key").is_err(),
            "B's key is not A's to use"
        );
        assert!(
            credential(&c, "pa", "b-key").unwrap().is_none(),
            "nor can it be looked up from A"
        );
        assert!(
            may_use_credential(&c, None, "a-ssh").is_err(),
            "with no project open nothing may be used"
        );
        assert!(may_use_credential(&c, Some(""), "a-ssh").is_err());
        assert!(may_use_credential(&c, Some("pa"), "gone").is_err());

        // A's diagram naming B's login does not make it A's. This was the
        // way round the owner, and it is closed.
        let mut refers = pkg("pa", "Customer A");
        refers.document = serde_json::json!({ "credentialDefaults": { "meraki": "b-key" } });
        upsert_project(&c, &refers).unwrap();
        assert!(may_use_credential(&c, Some("pa"), "b-key").is_err());
        assert_eq!(ids("pa"), ["a-ssh"]);

        // The same id in two projects is two logins: saving or deleting one
        // leaves the other exactly as it was.
        save_credential(&c, "pb", &cred("a-ssh", "ssh", 7), 2).unwrap();
        assert_eq!(
            credential(&c, "pa", "a-ssh").unwrap().unwrap().secret.1,
            vec![2]
        );
        assert_eq!(
            credential(&c, "pb", "a-ssh").unwrap().unwrap().secret.1,
            vec![7]
        );
        assert_eq!(delete_credential(&c, "pb", "a-ssh").unwrap(), 1);
        assert!(credential(&c, "pa", "a-ssh").unwrap().is_some());
        assert_eq!(
            delete_credential(&c, "pb", "a-ssh").unwrap(),
            0,
            "A's cannot be deleted from B"
        );
    }

    /// Host keys are one project's: remembered, listed and forgotten
    /// there, and a second project with the same address starts from first
    /// contact.
    #[test]
    fn a_host_key_belongs_to_one_project() {
        let c = mem();
        remember_host_key(&c, "pa", "10.1.1.1:22", "SHA256:of-a", 1).unwrap();
        remember_host_key(&c, "pb", "10.1.1.1:22", "SHA256:of-b", 2).unwrap();
        remember_host_key(&c, "pa", "10.1.1.2:22", "SHA256:a2", 3).unwrap();
        assert_eq!(all_host_keys(&c, "pa").unwrap().len(), 2);
        assert_eq!(
            all_host_keys(&c, "pb").unwrap(),
            [("10.1.1.1:22".to_string(), "SHA256:of-b".to_string())],
            "the same address at another customer is another device"
        );
        assert!(
            all_host_keys(&c, "").unwrap().is_empty()
                && all_host_keys(&c, "pc").unwrap().is_empty()
        );
        assert_eq!(
            forget_host_key(&c, "pb", "10.1.1.2:22").unwrap(),
            0,
            "B cannot forget A's"
        );
        assert_eq!(clear_host_keys(&c, "pb").unwrap(), 1);
        assert_eq!(
            all_host_keys(&c, "pa").unwrap().len(),
            2,
            "clearing B's leaves A's"
        );
    }

    /// Deleting a project deletes its logins, its host keys and its
    /// lines of the use log, and nobody else's.
    #[test]
    fn deleting_a_project_takes_its_logins_and_host_keys() {
        let c = mem();
        upsert_project(&c, &pkg("pa", "Going")).unwrap();
        upsert_project(&c, &pkg("pb", "Staying")).unwrap();
        for p in ["pa", "pb"] {
            save_credential(
                &c,
                p,
                &StoredCredential {
                    id: "x".into(),
                    label: "x".into(),
                    kind: "ssh".into(),
                    username: "u".into(),
                    secret: (vec![1], vec![2]),
                    extra: None,
                    detail: String::new(),
                    workspace_key: None,
                },
                1,
            )
            .unwrap();
            remember_host_key(&c, p, "192.0.2.1:22", "SHA256:k", 1).unwrap();
            remember_accepted_login(&c, p, "192.0.2.1", "x", 1).unwrap();
            record_credential_use(&c, p, "x", "Backup", "192.0.2.1", 1_000).unwrap();
        }
        delete_project(&c, "pa").unwrap();
        assert!(list_credentials(&c, "pa").unwrap().is_empty());
        assert!(all_host_keys(&c, "pa").unwrap().is_empty());
        assert!(accepted_logins(&c, "pa").unwrap().is_empty());
        assert_eq!(accepted_logins(&c, "pb").unwrap().len(), 1);
        assert!(list_credential_use(&c, "pa", None, 10).unwrap().is_empty());
        assert_eq!(list_credentials(&c, "pb").unwrap().len(), 1);
        assert_eq!(all_host_keys(&c, "pb").unwrap().len(), 1);
        assert_eq!(list_credential_use(&c, "pb", None, 10).unwrap().len(), 1);
        assert_eq!(count_credentials(&c).unwrap(), 1);
    }

    /// A login kept for a workspace is every one of its projects' to use,
    /// and nobody else's: not a project of another workspace, not one in
    /// Unassigned, and not a project that has moved out since.
    #[test]
    fn a_workspace_login_is_its_projects_and_no_one_elses() {
        let c = mem();
        let a = crate::workspaces::create(&c, "Customer A").unwrap().id;
        let b = crate::workspaces::create(&c, "Customer B").unwrap().id;
        for (p, w) in [
            ("pa1", Some(&a)),
            ("pa2", Some(&a)),
            ("pb1", Some(&b)),
            ("pu", None),
        ] {
            save_project_into(&c, &pkg(p, p), None, w.map(String::as_str)).unwrap();
        }
        let login = |id: &str, secret: u8| StoredCredential {
            id: id.into(),
            label: format!("{id} label"),
            kind: "ssh".into(),
            username: "reader".into(),
            secret: (vec![1], vec![secret]),
            extra: None,
            detail: String::new(),
            workspace_key: None,
        };
        save_credential_of(
            &c,
            &LoginOwner::Workspace(a.clone()),
            &login("a-shared", 5),
            1,
        )
        .unwrap();
        save_credential(&c, "pa1", &login("pa1-own", 6), 1).unwrap();

        let shared = LoginOwner::Workspace(a.clone());
        for p in ["pa1", "pa2"] {
            assert_eq!(
                may_use_credential(&c, Some(p), "a-shared").unwrap(),
                shared,
                "{p} is in A"
            );
            assert_eq!(
                credential(&c, p, "a-shared").unwrap().unwrap().secret.1,
                vec![5]
            );
        }
        let listed = list_credentials(&c, "pa1").unwrap();
        assert_eq!(
            listed
                .iter()
                .map(|l| (l.0.as_str(), l.5))
                .collect::<Vec<_>>(),
            [("a-shared", true), ("pa1-own", false)]
        );
        assert_eq!(
            list_credentials(&c, "pa2")
                .unwrap()
                .iter()
                .map(|l| l.0.as_str())
                .collect::<Vec<_>>(),
            ["a-shared"],
            "pa1's own is not pa2's"
        );

        for p in ["pb1", "pu"] {
            assert!(
                may_use_credential(&c, Some(p), "a-shared").is_err(),
                "{p} is not in A"
            );
            assert!(credential(&c, p, "a-shared").unwrap().is_none());
            assert!(list_credentials(&c, p).unwrap().is_empty());
        }
        assert!(
            may_use_credential(&c, None, "a-shared").is_err(),
            "the start screen is no workspace"
        );

        // A project moved from A to B loses A's logins at once and keeps
        // its own.
        crate::workspaces::move_project(&c, "pa1", &b).unwrap();
        assert!(may_use_credential(&c, Some("pa1"), "a-shared").is_err());
        assert!(credential(&c, "pa1", "a-shared").unwrap().is_none());
        assert_eq!(
            list_credentials(&c, "pa1")
                .unwrap()
                .iter()
                .map(|l| l.0.as_str())
                .collect::<Vec<_>>(),
            ["pa1-own"]
        );
        assert_eq!(
            may_use_credential(&c, Some("pa1"), "pa1-own").unwrap(),
            LoginOwner::Project("pa1".into())
        );

        // A project's own login of the same id is the one it uses; the
        // workspace's is left exactly as it was.
        save_credential(&c, "pa2", &login("a-shared", 9), 2).unwrap();
        assert_eq!(
            credential(&c, "pa2", "a-shared").unwrap().unwrap().secret.1,
            vec![9]
        );
        assert_eq!(
            credential_of(&c, &shared, "a-shared")
                .unwrap()
                .unwrap()
                .secret
                .1,
            vec![5]
        );
        assert_eq!(
            list_credentials(&c, "pa2").unwrap().len(),
            1,
            "listed once, as the project's"
        );
        assert_eq!(delete_credential(&c, "pa2", "a-shared").unwrap(), 1);
        assert_eq!(
            may_use_credential(&c, Some("pa2"), "a-shared").unwrap(),
            shared,
            "the workspace's is there again"
        );

        // Deleting a project leaves its workspace's logins.
        delete_project(&c, "pa2").unwrap();
        assert!(credential_of(&c, &shared, "a-shared").unwrap().is_some());
        // Neither is it left over.
        assert_eq!(unowned_credentials(&c).unwrap(), 0);
        assert_eq!(delete_unowned_credentials(&c).unwrap(), 0);
    }

    /// How many logins a workspace keeps for all its projects: its own
    /// only, none for a project's own, and none for Unassigned.
    #[test]
    fn the_logins_kept_for_a_workspace_are_counted_without_reading_any() {
        let c = mem();
        let a = crate::workspaces::create(&c, "Customer A").unwrap().id;
        let b = crate::workspaces::create(&c, "Customer B").unwrap().id;
        save_project_into(&c, &pkg("pa", "pa"), None, Some(&a)).unwrap();
        let login = |id: &str| StoredCredential {
            id: id.into(),
            label: format!("{id} label"),
            kind: "ssh".into(),
            username: "reader".into(),
            secret: (vec![1], vec![2]),
            extra: None,
            detail: String::new(),
            workspace_key: None,
        };
        assert_eq!(workspace_login_count(&c, &a).unwrap(), 0);
        save_credential_of(&c, &LoginOwner::Workspace(a.clone()), &login("one"), 1).unwrap();
        save_credential_of(&c, &LoginOwner::Workspace(a.clone()), &login("two"), 1).unwrap();
        save_credential(&c, "pa", &login("own"), 1).unwrap();
        assert_eq!(
            workspace_login_count(&c, &a).unwrap(),
            2,
            "a project's own login is not the workspace's"
        );
        assert_eq!(
            workspace_login_count(&c, &b).unwrap(),
            0,
            "another workspace's are not counted"
        );
        for w in [crate::workspaces::UNASSIGNED, "", "  "] {
            assert_eq!(workspace_login_count(&c, w).unwrap(), 0, "{w:?} keeps none");
        }
    }

    /// Unassigned is no customer: a login cannot be kept for it, by this
    /// module or by the table, and a workspace without an id is refused.
    #[test]
    fn unassigned_holds_no_workspace_logins() {
        let c = mem();
        let login = StoredCredential {
            id: "x".into(),
            label: "x".into(),
            kind: "ssh".into(),
            username: "u".into(),
            secret: (vec![1], vec![2]),
            extra: None,
            detail: String::new(),
            workspace_key: None,
        };
        for w in [crate::workspaces::UNASSIGNED, "", "  "] {
            assert!(
                save_credential_of(&c, &LoginOwner::Workspace(w.into()), &login, 1).is_err(),
                "{w:?}"
            );
        }
        let direct = c.execute(
            "INSERT INTO credentials (id, label, kind, username, secret_nonce, secret_cipher, created_ms, project_id, workspace_id) VALUES ('x', 'x', 'ssh', 'u', x'01', x'02', 1, '', 'unassigned')",
            [],
        );
        assert!(direct.is_err(), "the table refuses it too");
        let both = c.execute(
            "INSERT INTO credentials (id, label, kind, username, secret_nonce, secret_cipher, created_ms, project_id, workspace_id) VALUES ('x', 'x', 'ssh', 'u', x'01', x'02', 1, 'p1', 'w1')",
            [],
        );
        assert!(
            both.is_err(),
            "a login is a project's or a workspace's, never both"
        );
        assert_eq!(count_credentials(&c).unwrap(), 0);
    }

    /// Redaction knows every saved secret by value: a project's, a
    /// workspace's and a left-over one's.
    #[test]
    fn every_saved_login_is_known_for_redaction() {
        let c = mem();
        let w = crate::workspaces::create(&c, "Customer A").unwrap().id;
        let login = |id: &str, secret: u8| StoredCredential {
            id: id.into(),
            label: id.into(),
            kind: "ssh".into(),
            username: "u".into(),
            secret: (vec![1], vec![secret]),
            extra: Some((vec![2], vec![secret + 100])),
            detail: String::new(),
            workspace_key: None,
        };
        save_credential(&c, "p1", &login("own", 1), 1).unwrap();
        save_credential_of(&c, &LoginOwner::Workspace(w), &login("shared", 2), 1).unwrap();
        save_credential(&c, NO_PROJECT, &login("left", 3), 1).unwrap();
        let mut seen: Vec<(String, u8, u8)> = every_credential_for_redaction(&c)
            .unwrap()
            .into_iter()
            .map(|s| (s.id, s.secret.1[0], s.extra.unwrap().1[0]))
            .collect();
        seen.sort();
        assert_eq!(
            seen,
            [
                ("left".to_string(), 3, 103),
                ("own".to_string(), 1, 101),
                ("shared".to_string(), 2, 102)
            ]
        );
    }

    /// A database from before: every login could be seen from the
    /// start screen, a project could use one its diagram named, and host
    /// keys were the machine's. After the step each project has exactly what
    /// it could use before, and nothing is anybody else's.
    #[test]
    fn an_older_database_is_divided_between_its_projects() {
        let c = mem();
        // Put the two tables back the way schema 11 had them.
        c.execute_batch(
            "DROP TABLE credentials; DROP TABLE host_keys; DROP TABLE credential_use;
             CREATE TABLE credentials (id TEXT PRIMARY KEY, label TEXT NOT NULL, kind TEXT NOT NULL, username TEXT NOT NULL,
                secret_nonce BLOB NOT NULL, secret_cipher BLOB NOT NULL, extra_nonce BLOB, extra_cipher BLOB,
                detail TEXT NOT NULL DEFAULT '', created_ms INTEGER NOT NULL, project_id TEXT);
             CREATE TABLE host_keys (host_id TEXT PRIMARY KEY, fingerprint TEXT NOT NULL, first_seen_ms INTEGER NOT NULL);
             CREATE TABLE credential_use (id INTEGER PRIMARY KEY AUTOINCREMENT, credential_id TEXT NOT NULL, label TEXT NOT NULL DEFAULT '',
                purpose TEXT NOT NULL, target TEXT NOT NULL, first_ms INTEGER NOT NULL, last_ms INTEGER NOT NULL, uses INTEGER NOT NULL DEFAULT 1);",
        )
        .unwrap();
        let mut a = pkg("pa", "Customer A");
        a.document = serde_json::json!({ "nodes": [{ "address": "192.0.2.1", "credentialId": "shared-old" }] });
        upsert_project(&c, &a).unwrap();
        let mut b = pkg("pb", "Customer B");
        b.document = serde_json::json!({ "nodes": [{ "address": "192.0.2.10", "credentialId": "shared-old" }, { "credentialId": "owned-by-a" }] });
        upsert_project(&c, &b).unwrap();
        let login = |id: &str, owner: Option<&str>| {
            c.execute(
                "INSERT INTO credentials (id, label, kind, username, secret_nonce, secret_cipher, created_ms, project_id) VALUES (?1, ?1, 'ssh', 'u', x'01', x'02', 1, ?2)",
                params![id, owner],
            )
            .unwrap();
        };
        login("owned-by-a", Some("pa"));
        login("shared-old", None);
        login("of-a-deleted-project", Some("gone"));
        login("nobody-names-it", None);
        for (host, key) in [
            ("192.0.2.1:22", "SHA256:one"),
            ("192.0.2.10:22", "SHA256:ten"),
            ("tls:192.0.2.10", "SHA256:pin"),
            ("198.51.100.7:22", "SHA256:nobody"),
        ] {
            c.execute(
                "INSERT INTO host_keys VALUES (?1, ?2, 5)",
                params![host, key],
            )
            .unwrap();
        }
        for id in ["owned-by-a", "shared-old", "nobody-names-it"] {
            c.execute("INSERT INTO credential_use (credential_id, purpose, target, first_ms, last_ms) VALUES (?1, 'Backup', '192.0.2.1', 1, 1)", params![id]).unwrap();
        }

        logins_and_host_keys_per_project(&c).unwrap();
        logins_and_host_keys_per_project(&c).unwrap(); // and again changes nothing
                                                       // The later step that puts the workspace in the key, as every
                                                       // database that took this one goes on to take; the reads below
                                                       // are written for the table it leaves; and the one after it that
                                                       // says which key sealed each login.
        logins_of_a_workspace(&c).unwrap();
        keys_per_workspace(&c).unwrap();

        let ids = |project: &str| {
            list_credentials(&c, project)
                .unwrap()
                .into_iter()
                .map(|l| l.0)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            ids("pa"),
            ["owned-by-a", "shared-old"],
            "A keeps its own and the one its diagram named"
        );
        assert_eq!(
            ids("pb"),
            ["owned-by-a", "shared-old"],
            "B keeps, as copies of its own, the two its diagram named"
        );
        assert_eq!(
            unowned_credentials(&c).unwrap(),
            2,
            "the deleted project's and the one nobody names belong to no project"
        );
        assert!(list_credentials(&c, "gone").unwrap().is_empty());
        assert_eq!(
            credential(&c, "pb", "shared-old").unwrap().unwrap().secret,
            (vec![1], vec![2]),
            "a copy carries the sealed bytes"
        );

        let keys = |project: &str| {
            let mut k: Vec<String> = all_host_keys(&c, project)
                .unwrap()
                .into_iter()
                .map(|k| k.0)
                .collect();
            k.sort();
            k
        };
        assert_eq!(keys("pa"), ["192.0.2.1:22"], "A gets the key of the address in its diagram — and not 192.0.2.10's, which only begins the same");
        assert_eq!(keys("pb"), ["192.0.2.10:22", "tls:192.0.2.10"]);
        let all: i64 = c
            .query_row("SELECT count(*) FROM host_keys", [], |r| r.get(0))
            .unwrap();
        assert_eq!(all, 3, "a key no project names is dropped");

        // The log: a line whose login is now in exactly one project goes
        // there; one that could be either's, or nobody's, is removed.
        let uses: Vec<(String, String)> = c
            .prepare("SELECT credential_id, project_id FROM credential_use")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        assert!(uses.iter().all(|(_, p)| !p.is_empty()), "{uses:?}");
        assert!(!uses.iter().any(|(id, _)| id == "nobody-names-it"));

        assert_eq!(delete_unowned_credentials(&c).unwrap(), 2);
        assert_eq!(ids("pa").len(), 2);
    }

    #[test]
    fn a_vault_from_before_owners_gains_the_column_once() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch("CREATE TABLE credentials (id TEXT PRIMARY KEY, label TEXT NOT NULL);")
            .unwrap();
        credentials_have_owners(&c).unwrap();
        credentials_have_owners(&c).unwrap();
        let n = c
            .prepare("PRAGMA table_info(credentials)")
            .unwrap()
            .query_map([], |r| r.get::<_, String>(1))
            .unwrap()
            .filter_map(|r| r.ok())
            .filter(|n| n == "project_id")
            .count();
        assert_eq!(n, 1);
    }

    /// Folders nest; a project moves in and out; a save never
    /// moves it; a package never carries its folder.
    #[test]
    fn projects_file_into_nested_folders_and_a_save_keeps_them_there() {
        let c = mem();
        upsert_project(&c, &pkg("p1", "Branch")).unwrap();
        upsert_project(&c, &pkg("p2", "Core")).unwrap();
        let customer = create_folder(&c, "  Customer A ", None).unwrap();
        assert_eq!(customer.name, "Customer A");
        let site = create_folder(&c, "Site 1", Some(&customer.id)).unwrap();
        move_project(&c, "p1", Some(&site.id)).unwrap();
        let tree = list_folders(&c).unwrap();
        assert_eq!(tree.folders.len(), 2);
        assert_eq!(tree.placement.get("p1"), Some(&site.id));
        assert_eq!(
            tree.placement.get("p2"),
            None,
            "a project in no folder is at the top"
        );

        // Every autosave is an upsert; it must not take the project out.
        upsert_project(&c, &pkg("p1", "Branch renamed")).unwrap();
        assert_eq!(
            list_folders(&c).unwrap().placement.get("p1"),
            Some(&site.id)
        );
        // And what is exported knows nothing about it.
        let loaded = load_project(&c, "p1").unwrap().unwrap();
        assert!(!serde_json::to_string(&loaded).unwrap().contains(&site.id));

        move_project(&c, "p1", None).unwrap();
        assert!(list_folders(&c).unwrap().placement.is_empty());
        assert!(move_project(&c, "missing", None).is_err());
        assert!(move_project(&c, "p1", Some("no-such-folder")).is_err());
    }

    #[test]
    fn a_folder_cannot_go_inside_itself_and_names_do_not_repeat_side_by_side() {
        let c = mem();
        let a = create_folder(&c, "A", None).unwrap();
        let b = create_folder(&c, "B", Some(&a.id)).unwrap();
        let deep = create_folder(&c, "C", Some(&b.id)).unwrap();
        assert!(move_folder(&c, &a.id, Some(&a.id))
            .unwrap_err()
            .contains("into itself"));
        assert!(move_folder(&c, &a.id, Some(&deep.id))
            .unwrap_err()
            .contains("into itself"));
        move_folder(&c, &deep.id, None).unwrap();
        assert_eq!(
            list_folders(&c)
                .unwrap()
                .folders
                .iter()
                .find(|f| f.id == deep.id)
                .unwrap()
                .parent_id,
            None
        );

        assert!(create_folder(&c, "a", None)
            .unwrap_err()
            .contains("already a folder"));
        assert!(create_folder(&c, "   ", None).is_err());
        assert!(create_folder(&c, &"x".repeat(81), None).is_err());
        create_folder(&c, "B", None).unwrap(); // the same name elsewhere is fine
        assert!(rename_folder(&c, &deep.id, "b")
            .unwrap_err()
            .contains("already a folder"));
        rename_folder(&c, &deep.id, "Renamed").unwrap();
    }

    #[test]
    fn deleting_a_folder_moves_what_was_in_it_up_and_deletes_no_project() {
        let c = mem();
        upsert_project(&c, &pkg("p1", "One")).unwrap();
        upsert_project(&c, &pkg("p2", "Two")).unwrap();
        let top = create_folder(&c, "Customer", None).unwrap();
        let mid = create_folder(&c, "Region", Some(&top.id)).unwrap();
        let leaf = create_folder(&c, "Site", Some(&mid.id)).unwrap();
        // A sibling already called "Site" where the leaf is about to land.
        let clash = create_folder(&c, "Site", Some(&top.id)).unwrap();
        move_project(&c, "p1", Some(&mid.id)).unwrap();
        move_project(&c, "p2", Some(&leaf.id)).unwrap();

        delete_folder(&c, &mid.id).unwrap();
        let tree = list_folders(&c).unwrap();
        assert_eq!(
            list_projects(&c).unwrap().len(),
            2,
            "no project is ever deleted with a folder"
        );
        assert_eq!(
            tree.placement.get("p1"),
            Some(&top.id),
            "its projects move up"
        );
        assert_eq!(
            tree.placement.get("p2"),
            Some(&leaf.id),
            "a sub-folder's projects stay in it"
        );
        let moved = tree.folders.iter().find(|f| f.id == leaf.id).unwrap();
        assert_eq!(
            (moved.parent_id.as_deref(), moved.name.as_str()),
            (Some(top.id.as_str()), "Site (2)")
        );
        assert!(tree
            .folders
            .iter()
            .any(|f| f.id == clash.id && f.name == "Site"));
        assert!(!tree.folders.iter().any(|f| f.id == mid.id));

        delete_folder(&c, &top.id).unwrap();
        let tree = list_folders(&c).unwrap();
        assert_eq!(
            tree.placement.get("p1"),
            None,
            "and from the top folder, to the top"
        );
        assert!(delete_folder(&c, "gone").is_err());
    }

    /// Schema 4 on a database made before it: the column is added once, and
    /// running the step again leaves it alone.
    #[test]
    fn a_database_from_before_folders_gains_the_column() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch("CREATE TABLE projects (id TEXT PRIMARY KEY, name TEXT NOT NULL);")
            .unwrap();
        projects_in_folders(&c).unwrap();
        projects_in_folders(&c).unwrap();
        let columns: Vec<String> = c
            .prepare("PRAGMA table_info(projects)")
            .unwrap()
            .query_map([], |r| r.get::<_, String>(1))
            .unwrap()
            .filter_map(|r| r.ok())
            .collect();
        assert_eq!(columns.iter().filter(|n| *n == "folder_id").count(), 1);
    }

    /// Archiving is a flag on the project. Its stamp says when its contents
    /// were last saved, and is what decides between this copy and a
    /// colleague's: stamped by an archive, a copy nobody had touched read
    /// as the newest, opened in place of the newer shared one, and its next
    /// save replaced that.
    #[test]
    fn archiving_changes_the_flag_and_nothing_else() {
        let conn = Connection::open_in_memory().unwrap();
        migrate(&conn).unwrap();
        upsert_project(&conn, &pkg("one", "Customer A")).unwrap();
        let stamp = |c: &Connection| {
            c.query_row(
                "SELECT updated_at, archived FROM projects WHERE id = 'one'",
                [],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)),
            )
            .unwrap()
        };
        assert_eq!(stamp(&conn), (1, 0));
        set_archived(&conn, "one", true).unwrap();
        assert_eq!(
            stamp(&conn),
            (1, 1),
            "archiving stamped the project as just saved"
        );
        set_archived(&conn, "one", false).unwrap();
        assert_eq!(stamp(&conn), (1, 0));
    }

    /// A window saves over the copy it last read or wrote, and no other.
    /// Two windows on one project each wrote the whole document over the
    /// row whatever it held: the one left behind took the other's hour of
    /// work with its next autosave.
    #[test]
    fn a_save_over_a_copy_the_window_never_read_is_refused() {
        let conn = Connection::open_in_memory().unwrap();
        migrate(&conn).unwrap();
        let at = |stamp: i64, name: &str| {
            let mut p = pkg("one", name);
            p.meta.updated_at = stamp;
            p
        };
        let stored = |c: &Connection| {
            c.query_row(
                "SELECT name, updated_at FROM projects WHERE id = 'one'",
                [],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)),
            )
            .unwrap()
        };
        // A project not stored yet is stored, whatever the window thinks.
        assert_eq!(
            save_project_over(&conn, &at(10, "first"), Some(1)).unwrap(),
            None
        );
        assert_eq!(stored(&conn), ("first".to_string(), 10));
        // The window that read 10 saves 20 over it.
        assert_eq!(
            save_project_over(&conn, &at(20, "second"), Some(10)).unwrap(),
            None
        );
        assert_eq!(stored(&conn), ("second".to_string(), 20));
        // Another window still holds 10: refused, told what is there, and
        // what is there is untouched.
        assert_eq!(
            save_project_over(&conn, &at(30, "stale"), Some(10)).unwrap(),
            Some(20),
            "a window's stale copy was written over a newer save"
        );
        assert_eq!(stored(&conn), ("second".to_string(), 20));
        // Told, it may save over what it was shown.
        assert_eq!(
            save_project_over(&conn, &at(31, "mine after all"), Some(20)).unwrap(),
            None
        );
        assert_eq!(stored(&conn), ("mine after all".to_string(), 31));
        // With nothing to compare against, a save is a save: a project
        // made, imported or brought over is nobody's open window.
        assert_eq!(
            save_project_over(&conn, &at(5, "imported"), None).unwrap(),
            None
        );
        assert_eq!(stored(&conn), ("imported".to_string(), 5));
    }

    fn pkg(id: &str, name: &str) -> ProjectPackage {
        ProjectPackage {
            meta: ProjectMeta {
                id: id.into(),
                name: name.into(),
                customer: "Contoso".into(),
                site: "HQ".into(),
                ticket: "CHG-1001".into(),
                engineer: "Operator".into(),
                description: String::new(),
                created_at: 1,
                updated_at: 1,
                archived: false,
            },
            document_version: DOCUMENT_VERSION,
            document: serde_json::json!({ "nodes": [{"id": "n1"}], "links": [] }),
        }
    }

    /// The event a deleted project must not leave behind.
    fn event(project: &str, session: &str, name: &str, target: &str) -> EventRow {
        EventRow {
            id: format!("{project}-{name}"),
            project_id: project.into(),
            session_id: Some(session.into()),
            timestamp_ms: 1,
            object_type: "node".into(),
            object_id: "n1".into(),
            object_name: name.into(),
            event_type: "status".into(),
            previous_status: None,
            current_status: Some("down".into()),
            probe_type: Some("icmp".into()),
            target: Some(target.into()),
            rtt_ms: None,
            message: String::new(),
        }
    }

    #[test]
    fn deleting_a_project_takes_its_history_with_it() {
        // An event carries the device's name and the address it was checked
        // at. Deleting the project row alone left exactly the details someone
        // deletes a project to be rid of, in a table nothing would ever show
        // them again.
        let c = mem();
        upsert_project(&c, &pkg("p1", "Going")).unwrap();
        upsert_project(&c, &pkg("p2", "Staying")).unwrap();
        open_session(&c, "s1", "p1", "Operator").unwrap();
        open_session(&c, "s2", "p2", "Operator").unwrap();
        insert_event(&c, &event("p1", "s1", "EDGE-FW-01", "192.0.2.10")).unwrap();
        insert_event(&c, &event("p2", "s2", "CORE-SW-01", "192.0.2.20")).unwrap();

        delete_project(&c, "p1").unwrap();

        let count = |sql: &str| -> i64 { c.query_row(sql, [], |r| r.get(0)).unwrap() };
        assert_eq!(
            count("SELECT COUNT(*) FROM events WHERE project_id = 'p1'"),
            0
        );
        assert_eq!(
            count("SELECT COUNT(*) FROM validation_sessions WHERE project_id = 'p1'"),
            0
        );
        // And the project that was not deleted is untouched.
        assert_eq!(
            count("SELECT COUNT(*) FROM events WHERE project_id = 'p2'"),
            1
        );
        assert_eq!(
            count("SELECT COUNT(*) FROM validation_sessions WHERE project_id = 'p2'"),
            1
        );
    }

    #[test]
    fn a_database_written_before_the_cascade_is_swept_clean() {
        // Every database written before that fix still holds the rows, and
        // nothing else will ever remove them.
        let c = mem();
        upsert_project(&c, &pkg("p1", "Going")).unwrap();
        open_session(&c, "s1", "p1", "Operator").unwrap();
        insert_event(&c, &event("p1", "s1", "EDGE-FW-01", "192.0.2.10")).unwrap();
        // A database written before the constraints existed: with the pragma
        // off, the project row goes and its history stays, which is exactly
        // the state the real one was found in.
        c.pragma_update(None, "foreign_keys", "OFF").unwrap();
        c.execute("DELETE FROM projects WHERE id = 'p1'", [])
            .unwrap();
        c.pragma_update(None, "foreign_keys", "ON").unwrap();

        let count = |sql: &str| -> i64 { c.query_row(sql, [], |r| r.get(0)).unwrap() };
        assert_eq!(count("SELECT COUNT(*) FROM events"), 1, "precondition");

        assert!(purge_orphans(&c).unwrap() >= 2);
        assert_eq!(count("SELECT COUNT(*) FROM events"), 0);
        assert_eq!(count("SELECT COUNT(*) FROM validation_sessions"), 0);
        // Idempotent, since it runs at every start.
        assert_eq!(purge_orphans(&c).unwrap(), 0);
    }

    /// Test case 17: a saved project reloads with its diagram intact.
    #[test]
    fn round_trips_a_project_document() {
        let c = mem();
        upsert_project(&c, &pkg("p1", "Branch")).unwrap();
        let loaded = load_project(&c, "p1").unwrap().unwrap();
        assert_eq!(loaded.meta.ticket, "CHG-1001");
        assert_eq!(loaded.document["nodes"][0]["id"], "n1");
    }

    /// Test case 16: duplication yields independent rows.
    #[test]
    fn duplicate_is_independent() {
        let c = mem();
        upsert_project(&c, &pkg("p1", "Branch")).unwrap();
        let mut copy = load_project(&c, "p1").unwrap().unwrap();
        copy.meta.id = "p2".into();
        copy.meta.name = "Branch (copy)".into();
        upsert_project(&c, &copy).unwrap();

        let mut edited = load_project(&c, "p2").unwrap().unwrap();
        edited.document = serde_json::json!({ "nodes": [], "links": [] });
        upsert_project(&c, &edited).unwrap();

        assert_eq!(
            load_project(&c, "p1").unwrap().unwrap().document["nodes"][0]["id"],
            "n1"
        );
        assert_eq!(
            load_project(&c, "p2").unwrap().unwrap().document["nodes"]
                .as_array()
                .unwrap()
                .len(),
            0
        );
    }

    #[test]
    fn events_are_scoped_and_ordered() {
        let c = mem();
        upsert_project(&c, &pkg("p1", "A")).unwrap();
        upsert_project(&c, &pkg("p2", "B")).unwrap();
        for (i, pid) in [("e1", "p1"), ("e2", "p1"), ("e3", "p2")] {
            insert_event(
                &c,
                &EventRow {
                    id: i.into(),
                    project_id: pid.into(),
                    session_id: Some("s1".into()),
                    timestamp_ms: i.len() as i64,
                    object_type: "node".into(),
                    object_id: "n1".into(),
                    object_name: "CORE-SW-01".into(),
                    event_type: "transition".into(),
                    previous_status: Some("healthy".into()),
                    current_status: Some("down".into()),
                    probe_type: Some("icmp".into()),
                    target: Some("10.10.20.2".into()),
                    rtt_ms: None,
                    message: "Request timed out".into(),
                },
            )
            .unwrap();
        }
        assert_eq!(list_events(&c, "p1", 100).unwrap().len(), 2);
        assert_eq!(list_events(&c, "p2", 100).unwrap().len(), 1);
    }

    #[test]
    fn deleting_a_project_removes_its_events() {
        let c = mem();
        upsert_project(&c, &pkg("p1", "A")).unwrap();
        insert_event(
            &c,
            &EventRow {
                id: "e1".into(),
                project_id: "p1".into(),
                session_id: None,
                timestamp_ms: 1,
                object_type: "node".into(),
                object_id: "n1".into(),
                object_name: "n".into(),
                event_type: "transition".into(),
                previous_status: None,
                current_status: Some("down".into()),
                probe_type: None,
                target: None,
                rtt_ms: None,
                message: String::new(),
            },
        )
        .unwrap();
        delete_project(&c, "p1").unwrap();
        assert!(list_events(&c, "p1", 100).unwrap().is_empty());
    }
}

#[cfg(test)]
mod document_round_trip {
    use super::*;

    fn mem() -> Connection {
        let c = Connection::open_in_memory().expect("in-memory database");
        migrate(&c).expect("schema");
        c
    }

    /// A document carrying every field the interface has added since this
    /// storage was written, plus one it has not.
    fn document() -> serde_json::Value {
        serde_json::json!({
            "nodes": [{
                "id": "n1",
                "type": "device",
                "position": { "x": 10.5, "y": -20.25 },
                "width": 176,
                "height": 96,
                "data": {
                    "label": "CORE-SW",
                    "deviceType": "core-switch",
                    "tags": ["site-hq"],
                    "addresses": [{ "id": "a", "label": "Mgmt", "address": "10.0.0.1", "isPrimary": true }],
                    "layers": ["logical"],
                    "locked": false,
                    "maintenance": false,
                    "showDetails": true,
                    "somethingAddedNextYear": { "deeply": ["nested", 1, true, null] }
                }
            }],
            "edges": [{
                "id": "e1",
                "source": "n1",
                "target": "n1",
                "data": {
                    "kind": "leader",
                    "lineStyle": "dash-dot",
                    "startCap": "circle",
                    "endCap": "open-arrow",
                    "colorMode": "fixed",
                    "color": "#b76eff",
                    "pinnedSides": true,
                    "layers": ["physical"]
                }
            }],
            "probes": [],
            "canvas": {
                "gridEnabled": true,
                "colourBy": "subnet",
                "lineJumps": false,
                "layers": [{ "id": "logical", "name": "Logical", "visible": false, "locked": true }]
            }
        })
    }

    fn package() -> ProjectPackage {
        ProjectPackage {
            meta: ProjectMeta {
                id: "p1".into(),
                name: "Round trip".into(),
                customer: String::new(),
                site: String::new(),
                ticket: String::new(),
                engineer: String::new(),
                description: String::new(),
                created_at: 1,
                updated_at: 2,
                archived: false,
            },
            document_version: 1,
            document: document(),
        }
    }

    #[test]
    fn a_document_comes_back_byte_for_byte() {
        // The diagram's shape belongs to the interface, and this layer stores
        // it as opaque JSON on purpose. If it were ever parsed into a typed
        // struct here, every field added to the interface after that struct
        // was written would be silently dropped on the next save — and the
        // person would find out when their diagram reopened without its
        // views, its leaders or its colours.
        let c = mem();
        upsert_project(&c, &package()).expect("save");
        let back = load_project(&c, "p1").expect("load").expect("a project");
        assert_eq!(back.document, document());
    }

    #[test]
    fn a_field_this_version_has_never_heard_of_survives() {
        let c = mem();
        upsert_project(&c, &package()).expect("save");
        let back = load_project(&c, "p1").expect("load").expect("a project");
        let node = &back.document["nodes"][0]["data"];
        assert_eq!(node["somethingAddedNextYear"]["deeply"][0], "nested");
    }

    #[test]
    fn saving_twice_does_not_erode_it() {
        // Round-tripping through the database and back has to be stable, or a
        // diagram loses a little each time it is opened and saved.
        let c = mem();
        upsert_project(&c, &package()).expect("save");
        let once = load_project(&c, "p1").expect("load").expect("a project");
        upsert_project(&c, &once).expect("save again");
        let twice = load_project(&c, "p1").expect("load").expect("a project");
        assert_eq!(twice.document, document());
    }

    #[test]
    fn numbers_keep_their_precision() {
        // A position rounded to an integer on every save walks a diagram out
        // of alignment over a few sessions.
        let c = mem();
        upsert_project(&c, &package()).expect("save");
        let back = load_project(&c, "p1").expect("load").expect("a project");
        assert_eq!(back.document["nodes"][0]["position"]["y"], -20.25);
    }

    /// Samples go in, come back oldest first within a window, and a
    /// probe keeps no more than its cap.
    #[test]
    fn probe_samples_round_trip_and_prune() {
        let c = Connection::open_in_memory().unwrap();
        super::migrate(&c).unwrap();
        c.execute(
            "INSERT INTO projects (id, name, created_at, updated_at) VALUES ('p1','P',0,0)",
            [],
        )
        .unwrap();
        super::open_session(&c, "s1", "p1", "").unwrap();
        for i in 0..5 {
            super::insert_sample(
                &c,
                &super::NewSample {
                    session_id: "s1",
                    probe_id: "p1",
                    timestamp_ms: 1_000 + i,
                    status: if i == 3 { "down" } else { "healthy" },
                    outcome: "success",
                    rtt_ms: Some(i as f64),
                    summary: "",
                },
            )
            .unwrap();
        }
        super::insert_sample(
            &c,
            &super::NewSample {
                session_id: "s1",
                probe_id: "other",
                timestamp_ms: 1_002,
                status: "healthy",
                outcome: "success",
                rtt_ms: None,
                summary: "",
            },
        )
        .unwrap();
        let got = super::samples_for(&c, "p1", "p1", 1_001, 3).unwrap();
        assert_eq!(
            got.iter().map(|s| s.timestamp_ms).collect::<Vec<_>>(),
            vec![1_002, 1_003, 1_004]
        );
        assert_eq!(got[1].status, "down");
        assert_eq!(
            super::prune_samples(&c, "p1", 2, 2).unwrap(),
            2,
            "a pass removes no more than it is allowed"
        );
        assert_eq!(
            super::samples_for(&c, "p1", "p1", 0, 100)
                .unwrap()
                .iter()
                .map(|s| s.timestamp_ms)
                .collect::<Vec<_>>(),
            vec![1_002, 1_003, 1_004],
            "the oldest go first"
        );
        assert_eq!(
            super::prune_samples(&c, "p1", 2, 100).unwrap(),
            1,
            "the next pass removes what is left past a cap of two"
        );
        assert_eq!(
            super::samples_for(&c, "p1", "p1", 0, 100)
                .unwrap()
                .iter()
                .map(|s| s.timestamp_ms)
                .collect::<Vec<_>>(),
            vec![1_003, 1_004]
        );
        assert_eq!(super::prune_samples(&c, "p1", 2, 100).unwrap(), 0);
        assert_eq!(
            super::prune_samples(
                &c,
                "p1",
                super::SAMPLES_PER_PROBE,
                super::SAMPLES_PRUNED_AT_ONCE
            )
            .unwrap(),
            0,
            "under the real cap nothing more goes"
        );
        let other: i64 = c
            .query_row(
                "SELECT COUNT(*) FROM probe_samples WHERE probe_id = 'other'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(other, 1, "another probe's samples are not touched");
        // A sample from another project's session is never read as this project's.
        c.execute(
            "INSERT INTO projects (id, name, created_at, updated_at) VALUES ('p2','Q',0,0)",
            [],
        )
        .unwrap();
        super::open_session(&c, "s2", "p2", "").unwrap();
        super::insert_sample(
            &c,
            &super::NewSample {
                session_id: "s2",
                probe_id: "p1",
                timestamp_ms: 5_000,
                status: "down",
                outcome: "success",
                rtt_ms: None,
                summary: "",
            },
        )
        .unwrap();
        assert_eq!(
            super::samples_for(&c, "p1", "p1", 0, 100).unwrap().len(),
            2,
            "still only this project's"
        );
        assert_eq!(super::samples_for(&c, "p1", "p2", 0, 100).unwrap().len(), 1);
    }

    /// Pruning is done under the database lock while checks run. Its
    /// statement finds the cut-off and the rows before it through the
    /// index on a probe's samples by time, and never sorts the probe's
    /// history to do it.
    #[test]
    fn pruning_a_probes_samples_walks_the_index_and_sorts_nothing() {
        let c = Connection::open_in_memory().unwrap();
        super::migrate(&c).unwrap();
        let mut plan = c
            .prepare(&format!("EXPLAIN QUERY PLAN {}", super::PRUNE_SAMPLES))
            .unwrap();
        let steps: Vec<String> = plan
            .query_map(params!["p1", 9, 100], |r| r.get::<_, String>(3))
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        assert!(
            steps.iter().all(|s| !s.contains("TEMP B-TREE")),
            "{steps:#?}"
        );
        assert!(
            steps.iter().all(|s| !s.starts_with("SCAN")),
            "no table is read from end to end: {steps:#?}"
        );
        assert_eq!(
            steps
                .iter()
                .filter(|s| s.contains("idx_samples_probe"))
                .count(),
            2,
            "the cut-off and the rows before it: {steps:#?}"
        );
    }

    /// A project keeps its newest events and no more; another
    /// project's are not touched by the prune.
    #[test]
    fn events_are_capped_per_project() {
        let c = Connection::open_in_memory().unwrap();
        super::migrate(&c).unwrap();
        for (id, name) in [("p1", "A"), ("p2", "B")] {
            c.execute(
                "INSERT INTO projects (id, name, created_at, updated_at) VALUES (?1, ?2, 0, 0)",
                [id, name],
            )
            .unwrap();
        }
        let row = |project: &str, i: i64| EventRow {
            id: format!("{project}-{i}"),
            project_id: project.into(),
            session_id: None,
            timestamp_ms: 1_000 + i,
            object_type: "node".into(),
            object_id: "n1".into(),
            object_name: "core".into(),
            event_type: "transition".into(),
            previous_status: None,
            current_status: Some("down".into()),
            probe_type: None,
            target: None,
            rtt_ms: None,
            message: String::new(),
        };
        for i in 0..(super::EVENTS_PER_PROJECT + 25) {
            super::insert_event(&c, &row("p1", i)).unwrap();
        }
        for i in 0..3 {
            super::insert_event(&c, &row("p2", i)).unwrap();
        }
        let removed = super::prune_events(&c, "p1").unwrap();
        assert_eq!(removed, 25, "everything past the cap goes");
        let count = |p: &str| -> i64 {
            c.query_row(
                "SELECT COUNT(*) FROM events WHERE project_id = ?1",
                [p],
                |r| r.get(0),
            )
            .unwrap()
        };
        assert_eq!(count("p1"), super::EVENTS_PER_PROJECT);
        assert_eq!(count("p2"), 3, "the other project is untouched");
        // What is kept is the newest.
        let oldest: i64 = c
            .query_row(
                "SELECT MIN(timestamp_ms) FROM events WHERE project_id = 'p1'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(oldest, 1_000 + 25);
        assert_eq!(
            super::prune_events(&c, "p1").unwrap(),
            0,
            "under the cap nothing more goes"
        );
    }

    /// A migration that fails leaves the version and the tables as
    /// they were, so the next start tries again rather than running on top
    /// of half a change.
    #[test]
    fn a_failing_migration_leaves_the_database_at_its_old_version() {
        let conn = Connection::open_in_memory().unwrap();
        migrate(&conn).unwrap();
        conn.execute("UPDATE schema_info SET version = 1", [])
            .unwrap();
        set_setting(&conn, "backupFolder", Some("/shared")).unwrap();

        fn adds_a_marker(c: &Connection) -> rusqlite::Result<()> {
            c.execute(
                "INSERT INTO app_settings (key, value) VALUES ('migrated', 'yes')",
                [],
            )?;
            Ok(())
        }
        fn fails(_: &Connection) -> rusqlite::Result<()> {
            Err(rusqlite::Error::InvalidQuery)
        }
        let steps: &[super::Migration] = &[(2, adds_a_marker), (2, fails)];
        assert!(super::apply_migrations(&conn, steps).is_err());

        let version: i64 = conn
            .query_row("SELECT version FROM schema_info LIMIT 1", [], |r| r.get(0))
            .unwrap();
        assert_eq!(version, 1, "the bump did not land");
        let shared = all_settings(&conn).unwrap();
        assert_eq!(
            shared.get("migrated"),
            None,
            "the step before the failure was rolled back"
        );
        assert_eq!(
            shared.get("backupFolder").map(String::as_str),
            Some("/shared"),
            "nothing else moved"
        );

        // And the real list still takes it the rest of the way.
        migrate(&conn).unwrap();
        let version: i64 = conn
            .query_row("SELECT version FROM schema_info LIMIT 1", [], |r| r.get(0))
            .unwrap();
        assert_eq!(version, SCHEMA_VERSION);
    }

    /// Sessions summarise per probe, crawls are kept and capped.
    #[test]
    fn sessions_summarise_and_crawls_are_kept() {
        let c = Connection::open_in_memory().unwrap();
        super::migrate(&c).unwrap();
        c.execute(
            "INSERT INTO projects (id, name, created_at, updated_at) VALUES ('p1','P',0,0)",
            [],
        )
        .unwrap();
        super::open_session(&c, "s1", "p1", "").unwrap();
        for (i, (status, rtt)) in [
            ("healthy", Some(10.0)),
            ("healthy", Some(20.0)),
            ("down", None),
            ("warning", Some(300.0)),
        ]
        .iter()
        .enumerate()
        {
            super::insert_sample(
                &c,
                &super::NewSample {
                    session_id: "s1",
                    probe_id: "probe-a",
                    timestamp_ms: i as i64,
                    status,
                    outcome: "success",
                    rtt_ms: *rtt,
                    summary: "",
                },
            )
            .unwrap();
        }
        let sum = super::session_summary(&c, "s1").unwrap();
        assert_eq!(sum.len(), 1);
        assert_eq!(
            (sum[0].samples, sum[0].healthy, sum[0].warning, sum[0].down),
            (4, 2, 1, 1)
        );
        assert_eq!(sum[0].avg_rtt_ms, Some(110.0));
        assert_eq!(sum[0].p95_rtt_ms, Some(300.0));
        let sessions = super::list_sessions(&c, "p1").unwrap();
        assert_eq!((sessions.len(), sessions[0].samples), (1, 4));
        // Never stopped: how far it ran is its last recorded result.
        assert_eq!(
            (sessions[0].stopped_at, sessions[0].last_sample_at),
            (None, Some(3))
        );
        super::open_session(&c, "s-empty", "p1", "").unwrap();
        let empty = super::list_sessions(&c, "p1")
            .unwrap()
            .into_iter()
            .find(|x| x.id == "s-empty")
            .unwrap();
        assert_eq!(
            empty.last_sample_at, None,
            "a session with no results has no last one"
        );

        for i in 0..(super::CRAWL_RUNS_KEPT + 3) {
            super::insert_crawl_run(
                &c,
                &format!("r{i}"),
                "p1",
                i,
                "192.0.2.1",
                2,
                "{\"devices\":[]}",
            )
            .unwrap();
        }
        let runs = super::list_crawl_runs(&c, "p1").unwrap();
        assert_eq!(runs.len() as i64, super::CRAWL_RUNS_KEPT);
        assert_eq!(runs[0].id, format!("r{}", super::CRAWL_RUNS_KEPT + 2));
        let old = super::crawl_run_result(&c, &runs[0].id, "p1")
            .unwrap()
            .expect("kept");
        assert_eq!(
            old["devices"],
            serde_json::json!([]),
            "a run written before schema 3 reads as it was"
        );
        assert_eq!(old["status"], "complete");
        assert!(
            super::crawl_run_result(&c, "r0", "p1").unwrap().is_none(),
            "the oldest went"
        );
    }

    /// A run is on disk from the moment it starts, device by device,
    /// so a process that dies under it leaves what it had found.
    #[test]
    fn a_run_written_as_it_goes_survives_the_process_dying() {
        let c = Connection::open_in_memory().unwrap();
        super::migrate(&c).unwrap();
        c.execute(
            "INSERT INTO projects (id, name, created_at, updated_at) VALUES ('p1','P',0,0)",
            [],
        )
        .unwrap();
        super::open_crawl_run(&c, "run-1", "p1", 10, "192.0.2.1").unwrap();
        for host in ["CORE", "DIST-A", "DIST-B"] {
            super::append_crawl_device(
                &c,
                "run-1",
                &format!("{{\"hostname\":\"{host}\",\"address\":\"192.0.2.1\"}}"),
            )
            .unwrap();
        }
        // No close: this is the process going down mid-crawl.
        let runs = super::list_crawl_runs(&c, "p1").unwrap();
        assert_eq!(
            (runs.len(), runs[0].devices, runs[0].status.as_str()),
            (1, 3, "running")
        );
        let partial = super::crawl_run_result(&c, "run-1", "p1")
            .unwrap()
            .expect("readable before it is closed");
        assert!(
            super::crawl_run_result(&c, "run-1", "another")
                .unwrap()
                .is_none(),
            "a run is read only from its own project"
        );
        assert_eq!(partial["devices"].as_array().map(Vec::len), Some(3));
        assert_eq!(
            partial["devices"][1]["hostname"], "DIST-A",
            "in the order they were reached"
        );
        assert_eq!(partial["failures"], serde_json::json!([]));
        assert_eq!(partial["cancelled"], false);

        // The next start finds it and says what happened to it.
        assert_eq!(super::mark_abandoned_runs(&c).unwrap(), 1);
        let after = super::crawl_run_result(&c, "run-1", "p1").unwrap().unwrap();
        assert_eq!(after["status"], "aborted");
        assert_eq!(
            after["devices"].as_array().map(Vec::len),
            Some(3),
            "nothing was thrown away"
        );
        assert_eq!(super::mark_abandoned_runs(&c).unwrap(), 0);

        // A run that ends properly carries its summary and its status.
        super::open_crawl_run(&c, "run-2", "p1", 20, "192.0.2.1").unwrap();
        super::append_crawl_device(&c, "run-2", "{\"hostname\":\"CORE\"}").unwrap();
        super::close_crawl_run(
            &c,
            "run-2",
            "cancelled",
            "{\"failures\":[{\"address\":\"192.0.2.9\"}],\"notVisited\":[],\"cancelled\":true}",
        )
        .unwrap();
        let done = super::crawl_run_result(&c, "run-2", "p1").unwrap().unwrap();
        assert_eq!(
            (done["status"].as_str(), done["cancelled"].as_bool()),
            (Some("cancelled"), Some(true))
        );
        assert_eq!(done["failures"][0]["address"], "192.0.2.9");
        assert_eq!(done["devices"][0]["hostname"], "CORE");

        // Pruning a run takes its devices with it.
        for i in 0..super::CRAWL_RUNS_KEPT {
            super::open_crawl_run(&c, &format!("later-{i}"), "p1", 100 + i, "x").unwrap();
        }
        assert!(super::crawl_run_result(&c, "run-1", "p1")
            .unwrap()
            .is_none());
        let orphans: i64 = c
            .query_row(
                "SELECT COUNT(*) FROM crawl_run_devices WHERE run_id = 'run-1'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(orphans, 0, "the cascade took the devices");
    }

    /// What the crawl added once every device was in — a
    /// point-to-point link — is what the kept run holds, not the copy
    /// written when the device was first reached.
    #[test]
    fn a_finished_run_keeps_the_devices_as_finished() {
        let c = Connection::open_in_memory().unwrap();
        super::migrate(&c).unwrap();
        c.execute(
            "INSERT INTO projects (id, name, created_at, updated_at) VALUES ('p1','P',0,0)",
            [],
        )
        .unwrap();
        super::open_crawl_run(&c, "run-1", "p1", 10, "192.0.2.1").unwrap();
        super::append_crawl_device(&c, "run-1", "{\"hostname\":\"R1\",\"neighbors\":[]}").unwrap();
        super::append_crawl_device(&c, "run-1", "{\"hostname\":\"R2\",\"neighbors\":[]}").unwrap();
        super::rewrite_crawl_devices(
            &c,
            "run-1",
            &[
                "{\"hostname\":\"R1\",\"neighbors\":[{\"shortName\":\"R2\"}]}".into(),
                "{\"hostname\":\"R2\",\"neighbors\":[{\"shortName\":\"R1\"}]}".into(),
            ],
        )
        .unwrap();
        super::close_crawl_run(
            &c,
            "run-1",
            "complete",
            "{\"failures\":[],\"notVisited\":[],\"cancelled\":false}",
        )
        .unwrap();
        let done = super::crawl_run_result(&c, "run-1", "p1").unwrap().unwrap();
        assert_eq!(done["devices"].as_array().map(Vec::len), Some(2));
        assert_eq!(done["devices"][0]["neighbors"][0]["shortName"], "R2");
        assert_eq!(super::list_crawl_runs(&c, "p1").unwrap()[0].devices, 2);
    }
}
#[cfg(test)]
mod credential_use_log {
    use super::*;

    fn mem() -> Connection {
        let c = Connection::open_in_memory().expect("in-memory database");
        migrate(&c).expect("schema");
        c
    }

    /// Uses roll up by the hour per credential, purpose and target;
    /// a new hour or a new device is a new line; the label is kept even after
    /// the credential goes.
    #[test]
    fn uses_are_logged_rolled_up_by_the_hour() {
        let c = mem();
        let hour = CREDENTIAL_USE_ROLLUP_MS;
        record_credential_use(&c, "p", "cred-1", "SNMP uptime check", "192.0.2.10", 1_000).unwrap();
        record_credential_use(
            &c,
            "p",
            "cred-1",
            "SNMP uptime check",
            "192.0.2.10",
            1_000 + hour / 2,
        )
        .unwrap();
        record_credential_use(&c, "p", "cred-1", "SNMP uptime check", "192.0.2.11", 2_000).unwrap();
        record_credential_use(
            &c,
            "p",
            "cred-1",
            "SNMP uptime check",
            "192.0.2.10",
            1_000 + hour * 2,
        )
        .unwrap();
        record_credential_use(&c, "p", "cred-2", "Backup", "CORE-SW1 (192.0.2.10)", 3_000).unwrap();

        let one = list_credential_use(&c, "p", Some("cred-1"), 100).unwrap();
        assert_eq!(one.len(), 3);
        assert_eq!(
            (one[0].target.as_str(), one[0].uses),
            ("192.0.2.10", 1),
            "a later hour is a new line"
        );
        let rolled = one.iter().find(|r| r.uses == 2).expect("rolled up");
        assert_eq!((rolled.first_ms, rolled.last_ms), (1_000, 1_000 + hour / 2));
        assert_eq!(list_credential_use(&c, "p", None, 100).unwrap().len(), 4);
        assert_eq!(clear_credential_use(&c, "p").unwrap(), 4);
        assert!(list_credential_use(&c, "p", None, 100).unwrap().is_empty());
    }
}

#[cfg(test)]
mod a_deleted_project_leaves_nothing {
    use super::*;

    /// A collection run named its project without referring to it, so
    /// deleting the project left every device, command log and table the
    /// collector had read — and its settings, with seeds and folders in them.
    #[test]
    fn its_collection_runs_and_settings_go_with_it() {
        let c = Connection::open_in_memory().unwrap();
        c.pragma_update(None, "foreign_keys", "ON").unwrap();
        migrate(&c).unwrap();
        for p in ["going", "staying"] {
            c.execute("INSERT INTO projects (id, name, document, created_at, updated_at) VALUES (?1, ?1, '{}', 1, 1)", params![p]).unwrap();
            crate::collection_db::open_run(
                &c,
                &format!("run-{p}"),
                p,
                "192.0.2.1",
                false,
                None,
                "live",
            )
            .unwrap();
            c.execute("INSERT INTO collection_devices (run_id, device_id, host, collected_at) VALUES (?1, 'd1', '192.0.2.1', 1)", params![format!("run-{p}")]).unwrap();
            c.execute("INSERT INTO project_settings (project_id, key, value) VALUES (?1, 'scanSeed', '192.0.2.1')", params![p]).unwrap();
        }
        delete_project(&c, "going").unwrap();
        let n = |sql: &str| -> i64 { c.query_row(sql, [], |r| r.get(0)).unwrap() };
        assert_eq!(
            n("SELECT count(*) FROM collection_runs WHERE project_id = 'going'"),
            0
        );
        assert_eq!(
            n("SELECT count(*) FROM collection_devices WHERE run_id = 'run-going'"),
            0,
            "and what hangs off the run"
        );
        assert_eq!(
            n("SELECT count(*) FROM project_settings WHERE project_id = 'going'"),
            0
        );
        assert_eq!(n("SELECT count(*) FROM collection_runs"), 1);
        assert_eq!(n("SELECT count(*) FROM collection_devices"), 1);
        assert_eq!(n("SELECT count(*) FROM project_settings"), 1);

        // And a database that already holds what an earlier version left.
        c.pragma_update(None, "foreign_keys", "OFF").unwrap();
        crate::collection_db::open_run(
            &c,
            "run-orphan",
            "long-gone",
            "192.0.2.9",
            false,
            None,
            "live",
        )
        .unwrap();
        c.execute("INSERT INTO project_settings (project_id, key, value) VALUES ('long-gone', 'scanSeed', '192.0.2.9')", []).unwrap();
        c.pragma_update(None, "foreign_keys", "ON").unwrap();
        purge_orphans(&c).unwrap();
        assert_eq!(n("SELECT count(*) FROM collection_runs"), 1);
        assert_eq!(n("SELECT count(*) FROM project_settings"), 1);
    }

    /// The sweep at start leaves the ledger alone: a chain whose project is
    /// gone keeps its records and bodies, which only deleting the project
    /// erases, and still verifies.
    #[test]
    fn the_sweep_after_deleted_projects_leaves_the_ledger_alone() {
        let c = Connection::open_in_memory().unwrap();
        migrate(&c).unwrap();
        let chain = crate::mcp::ledger::project_chain("long-gone");
        for i in 0..3 {
            let record = crate::mcp::ledger::Record {
                at_ms: 1 + i,
                kind: "note".into(),
                project_id: Some("long-gone".into()),
                actor: "app".into(),
                body: serde_json::json!({ "n": i }),
            };
            crate::mcp::ledger::append(&c, &chain, &record).unwrap();
        }
        let before = crate::mcp::ledger::records(&c, &chain).unwrap();
        purge_orphans(&c).unwrap();
        assert_eq!(crate::mcp::ledger::records(&c, &chain).unwrap(), before);
        let v = crate::mcp::ledger::verify(&c, &chain).unwrap();
        assert!(v.ok() && v.erased.is_empty(), "{v:?}");
    }

    /// A project's files are in a folder of its own, named safely
    /// whatever the id.
    #[test]
    fn a_projects_files_have_a_folder_of_their_own() {
        let a = project_dir("3f2a-11");
        let b = project_dir("../../etc");
        assert!(a.ends_with("projects/3f2a-11") || a.ends_with("projects\\3f2a-11"));
        assert!(!b.to_string_lossy().contains(".."), "{}", b.display());
        assert_ne!(project_dir("a"), project_dir("b"));
    }
}

#[cfg(test)]
mod upgrading_from_the_version_before {
    use super::*;

    /// A database from before workspace logins: every login comes through
    /// the rebuild of the table exactly as it was, every column and every
    /// sealed byte, each still its project's or left over; and the table
    /// takes a workspace's login from then on.
    #[test]
    fn a_schema_25_database_keeps_every_login_unchanged() {
        let c = Connection::open_in_memory().unwrap();
        migrate(&c).unwrap();
        c.execute_batch(
            "DROP TABLE credentials;
             CREATE TABLE credentials (id TEXT NOT NULL, label TEXT NOT NULL, kind TEXT NOT NULL, username TEXT NOT NULL,
                secret_nonce BLOB NOT NULL, secret_cipher BLOB NOT NULL, extra_nonce BLOB, extra_cipher BLOB,
                detail TEXT NOT NULL DEFAULT '', created_ms INTEGER NOT NULL,
                project_id TEXT NOT NULL DEFAULT '', PRIMARY KEY (project_id, id));
             INSERT INTO credentials VALUES ('cred-1', 'Core', 'ssh', 'reader', x'0102', x'a1a2a3', x'0304', x'b1b2', '', 11, 'p1');
             INSERT INTO credentials VALUES ('cred-1', 'Core', 'ssh', 'reader', x'0506', x'c1c2', NULL, NULL, '', 12, 'p2');
             INSERT INTO credentials VALUES ('cred-2', 'Poller', 'snmp', 'monitor', x'07', x'd1', x'08', x'e1', 'sha|aes 256', 13, 'p1');
             INSERT INTO credentials VALUES ('stray', 'Old', 'ssh', 'u', x'09', x'f1', NULL, NULL, '', 14, '');
             UPDATE schema_info SET version = 25;",
        )
        .unwrap();
        let rows = |c: &Connection| -> Vec<Vec<String>> {
            c.prepare("SELECT id, label, kind, username, hex(secret_nonce), hex(secret_cipher), hex(extra_nonce), hex(extra_cipher), detail, created_ms, project_id FROM credentials ORDER BY project_id, id")
                .unwrap()
                .query_map([], |r| (0..11).map(|i| r.get::<_, rusqlite::types::Value>(i).map(|v| format!("{v:?}"))).collect::<rusqlite::Result<Vec<String>>>())
                .unwrap()
                .map(Result::unwrap)
                .collect()
        };
        let before = rows(&c);
        assert_eq!(before.len(), 4);

        apply_migrations(&c, MIGRATIONS).unwrap();
        migrate(&c).unwrap();

        let version: i64 = c
            .query_row("SELECT version FROM schema_info", [], |r| r.get(0))
            .unwrap();
        assert_eq!(version, SCHEMA_VERSION);
        assert_eq!(rows(&c), before, "every login as it was");
        let shared: i64 = c
            .query_row(
                "SELECT count(*) FROM credentials WHERE workspace_id <> ''",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(shared, 0, "none becomes a workspace's");
        assert_eq!(
            credential(&c, "p1", "cred-2").unwrap().unwrap().extra,
            Some((vec![8], vec![0xe1]))
        );
        assert_eq!(
            unowned_credentials(&c).unwrap(),
            1,
            "the left-over one is still left over"
        );

        let w = crate::workspaces::create(&c, "Customer A").unwrap().id;
        let login = StoredCredential {
            id: "cred-1".into(),
            label: "Shared".into(),
            kind: "ssh".into(),
            username: "u".into(),
            secret: (vec![1], vec![2]),
            extra: None,
            detail: String::new(),
            workspace_key: None,
        };
        save_credential_of(&c, &LoginOwner::Workspace(w.clone()), &login, 20).unwrap();
        assert!(credential_of(&c, &LoginOwner::Workspace(w), "cred-1")
            .unwrap()
            .is_some());
        assert_eq!(
            credential(&c, "p1", "cred-1").unwrap().unwrap().secret.1,
            vec![0xa1, 0xa2, 0xa3],
            "p1's own is untouched"
        );
    }

    /// A database from the version before gains the table of run marks,
    /// once, with its runs and their replies untouched; a run marked
    /// there keeps its mark and its pin when it is opened again.
    #[test]
    fn a_schema_18_database_gains_run_marks() {
        let c = Connection::open_in_memory().unwrap();
        c.pragma_update(None, "foreign_keys", "ON").unwrap();
        migrate(&c).unwrap();
        c.execute_batch("DROP TABLE run_marks; UPDATE schema_info SET version = 18;")
            .unwrap();
        crate::collection_db::open_run(&c, "col-1", "p1", "seed", false, None, "live").unwrap();
        crate::collection_db::write_raw(
            &c,
            "col-1",
            "h/001-show-version.txt",
            "Cisco IOS XE Software",
        )
        .unwrap();
        let has = |c: &Connection| -> bool {
            c.query_row(
                "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = 'run_marks'",
                [],
                |r| r.get::<_, i64>(0),
            )
            .unwrap()
                == 1
        };
        assert!(!has(&c));
        // As a start would: the base schema's own steps are left out, so
        // only the migration can make it.
        apply_migrations(&c, MIGRATIONS).unwrap();
        assert!(has(&c));
        let version: i64 = c
            .query_row("SELECT version FROM schema_info", [], |r| r.get(0))
            .unwrap();
        assert_eq!(version, SCHEMA_VERSION);
        crate::collection_db::set_run_mark(&c, "col-1", true, true, "working", 5).unwrap();
        migrate(&c).unwrap();
        let marks = crate::collection_db::run_marks(&c, "p1").unwrap();
        assert!(
            marks["col-1"].known_good && marks["col-1"].pinned,
            "opened again: the mark is kept"
        );
        crate::collection_db::prune_raw(&c, "p1", 0).unwrap();
        assert!(
            crate::collection_db::read_raw(&c, "col-1", "h/001-show-version.txt")
                .unwrap()
                .is_some(),
            "the pinned run's reply is kept"
        );
    }

    /// A database at schema 31 gains the table of change fingerprints,
    /// once, with its changes untouched.
    #[test]
    fn a_schema_31_database_gains_the_change_fingerprints() {
        let c = Connection::open_in_memory().unwrap();
        migrate(&c).unwrap();
        c.execute_batch("DROP TABLE change_fingerprints; UPDATE schema_info SET version = 31;")
            .unwrap();
        let n = |c: &Connection, sql: &str| -> i64 { c.query_row(sql, [], |r| r.get(0)).unwrap() };
        let has = "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = 'change_fingerprints'";
        assert_eq!(n(&c, has), 0);
        apply_migrations(&c, MIGRATIONS).unwrap();
        assert_eq!(n(&c, has), 1);
        assert_eq!(n(&c, "SELECT version FROM schema_info"), SCHEMA_VERSION);
        assert_eq!(SCHEMA_VERSION, 39);
        migrate(&c).unwrap();
        assert_eq!(n(&c, has), 1, "opened again: nothing changes");
    }

    /// A database at schema 32 gains, through 33, the workspace of each use
    /// log line and then the table of ledger forwarding, once, with
    /// forwarding off for every project.
    #[test]
    fn a_schema_32_database_gains_the_forwarding_table() {
        let c = Connection::open_in_memory().unwrap();
        migrate(&c).unwrap();
        c.execute_batch(
            "DROP TABLE syslog_forward; DROP INDEX idx_credential_use_workspace; ALTER TABLE credential_use DROP COLUMN workspace_id;
             UPDATE schema_info SET version = 32;",
        )
        .unwrap();
        let n = |c: &Connection, sql: &str| -> i64 { c.query_row(sql, [], |r| r.get(0)).unwrap() };
        let has =
            "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = 'syslog_forward'";
        let use_column =
            "SELECT count(*) FROM pragma_table_info('credential_use') WHERE name = 'workspace_id'";
        assert_eq!(n(&c, has), 0);
        assert_eq!(n(&c, use_column), 0);
        apply_migrations(&c, MIGRATIONS).unwrap();
        assert_eq!(n(&c, has), 1);
        assert_eq!(n(&c, use_column), 1, "33 ran on the way to 34");
        assert_eq!(
            n(&c, "SELECT count(*) FROM syslog_forward"),
            0,
            "nothing is forwarded until a person turns it on"
        );
        assert_eq!(n(&c, "SELECT version FROM schema_info"), SCHEMA_VERSION);
        migrate(&c).unwrap();
        assert_eq!(n(&c, has), 1, "opened again: nothing changes");
    }

    /// A database at schema 32 gains the workspace of each use log line: a
    /// line of a workspace's login is given its workspace, a project's own
    /// login's line none, once, with every line kept.
    #[test]
    fn a_schema_32_database_gains_the_workspace_of_each_use() {
        let c = Connection::open_in_memory().unwrap();
        migrate(&c).unwrap();
        let w = crate::workspaces::create(&c, "Customer A").unwrap().id;
        let login = |id: &str| StoredCredential {
            id: id.into(),
            label: id.into(),
            kind: "ssh".into(),
            username: "reader".into(),
            secret: (vec![1], vec![2]),
            extra: None,
            detail: String::new(),
            workspace_key: None,
        };
        save_credential_of(&c, &LoginOwner::Workspace(w.clone()), &login("shared"), 1).unwrap();
        save_credential_of(&c, &LoginOwner::Project("p1".into()), &login("own"), 1).unwrap();
        c.execute_batch(
            "DROP TABLE syslog_forward; DROP INDEX idx_credential_use_workspace; ALTER TABLE credential_use DROP COLUMN workspace_id; UPDATE schema_info SET version = 32;
             INSERT INTO credential_use (credential_id, purpose, target, first_ms, last_ms, project_id) VALUES ('shared', 'Crawl', '192.0.2.1', 1, 1, 'p1');
             INSERT INTO credential_use (credential_id, purpose, target, first_ms, last_ms, project_id) VALUES ('own', 'Crawl', '192.0.2.2', 1, 1, 'p1');",
        )
        .unwrap();
        apply_migrations(&c, MIGRATIONS).unwrap();
        let n = |c: &Connection, sql: &str| -> i64 { c.query_row(sql, [], |r| r.get(0)).unwrap() };
        assert_eq!(n(&c, "SELECT version FROM schema_info"), SCHEMA_VERSION);
        assert_eq!(n(&c, "SELECT count(*) FROM credential_use"), 2);
        assert_eq!(
            list_workspace_credential_use(&c, &w, None, 10)
                .unwrap()
                .iter()
                .map(|r| r.target.as_str())
                .collect::<Vec<_>>(),
            ["192.0.2.1"]
        );
        assert_eq!(
            list_credential_use(&c, "p1", None, 10).unwrap().len(),
            2,
            "both stay in the project's log"
        );
        migrate(&c).unwrap();
        assert_eq!(
            n(
                &c,
                "SELECT count(*) FROM credential_use WHERE workspace_id <> ''"
            ),
            1,
            "opened again: nothing changes"
        );
        assert_eq!(n(&c, "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = 'syslog_forward'"), 1, "and 34 ran after 33");
    }

    /// A database at schema 33 gains only the table of ledger forwarding;
    /// the workspace of each use it already had is kept.
    #[test]
    fn a_schema_33_database_gains_only_the_forwarding_table() {
        let c = Connection::open_in_memory().unwrap();
        migrate(&c).unwrap();
        c.execute_batch(
            "DROP TABLE syslog_forward; UPDATE schema_info SET version = 33;
             INSERT INTO credential_use (credential_id, purpose, target, first_ms, last_ms, project_id, workspace_id) VALUES ('shared', 'Crawl', '192.0.2.1', 1, 1, 'p1', 'w1');",
        )
        .unwrap();
        let n = |c: &Connection, sql: &str| -> i64 { c.query_row(sql, [], |r| r.get(0)).unwrap() };
        apply_migrations(&c, MIGRATIONS).unwrap();
        assert_eq!(n(&c, "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = 'syslog_forward'"), 1);
        assert_eq!(
            n(
                &c,
                "SELECT count(*) FROM credential_use WHERE workspace_id = 'w1'"
            ),
            1,
            "the use line keeps its workspace"
        );
        assert_eq!(n(&c, "SELECT version FROM schema_info"), SCHEMA_VERSION);
    }

    /// A fresh database is made at 39 with 33's to 39's shapes, and the
    /// migrations are listed in order, 33 to 39.
    #[test]
    fn a_fresh_database_is_at_39_with_the_use_workspace_forwarding_shadows_sweeps_baselines_accepted_logins_and_api_changes(
    ) {
        let c = Connection::open_in_memory().unwrap();
        migrate(&c).unwrap();
        let n = |c: &Connection, sql: &str| -> i64 { c.query_row(sql, [], |r| r.get(0)).unwrap() };
        assert_eq!(n(&c, "SELECT version FROM schema_info"), 39);
        assert_eq!(
            n(
                &c,
                "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = 'api_changes'"
            ),
            1
        );
        assert_eq!(n(&c, "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = 'accepted_logins'"), 1);
        assert_eq!(n(&c, "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name IN ('sweep_runs', 'sweep_hosts')"), 2);
        assert_eq!(n(&c, "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = 'config_baselines'"), 1);
        assert_eq!(n(&c, "SELECT count(*) FROM pragma_table_info('credential_use') WHERE name = 'workspace_id'"), 1);
        assert_eq!(n(&c, "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = 'syslog_forward'"), 1);
        assert_eq!(n(&c, "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name IN ('session_shadow_devices', 'session_shadow_mismatches')"), 2);
        let versions: Vec<i64> = MIGRATIONS.iter().map(|(v, _)| *v).collect();
        assert!(
            versions.windows(2).all(|w| w[0] < w[1]),
            "in order: {versions:?}"
        );
        assert_eq!(
            &versions[versions.len() - 7..],
            &[33, 34, 35, 36, 37, 38, 39]
        );
        assert_eq!(*versions.last().unwrap(), SCHEMA_VERSION);
    }

    /// A database at schema 36 gains the golden configurations, once, and
    /// deleting a project, or finding it gone, takes its own.
    #[test]
    fn a_schema_36_database_gains_the_golden_configurations() {
        let c = Connection::open_in_memory().unwrap();
        migrate(&c).unwrap();
        c.execute_batch("DROP TABLE config_baselines; UPDATE schema_info SET version = 36;")
            .unwrap();
        let n = |c: &Connection, sql: &str| -> i64 { c.query_row(sql, [], |r| r.get(0)).unwrap() };
        let has =
            "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = 'config_baselines'";
        assert_eq!(n(&c, has), 0);
        apply_migrations(&c, MIGRATIONS).unwrap();
        assert_eq!(n(&c, has), 1);
        assert_eq!(n(&c, "SELECT version FROM schema_info"), SCHEMA_VERSION);
        migrate(&c).unwrap();
        assert_eq!(n(&c, has), 1, "opened again: nothing changes");
        for (id, project) in [("b1", "p1"), ("b2", "p2"), ("b3", "gone")] {
            c.execute(
                "INSERT INTO config_baselines (id, project_id, name, group_kind, body, updated_ms) VALUES (?1, ?2, 'Access', 'all', 'ntp server 192.0.2.123', 0)",
                params![id, project],
            )
            .unwrap();
        }
        c.execute_batch(
            "INSERT INTO projects (id, name, created_at, updated_at) VALUES ('p1', 'P1', 0, 0), ('p2', 'P2', 0, 0);",
        )
        .unwrap();
        delete_project(&c, "p1").unwrap();
        assert_eq!(
            n(
                &c,
                "SELECT count(*) FROM config_baselines WHERE project_id = 'p1'"
            ),
            0
        );
        purge_orphans(&c).unwrap();
        let left: String = c
            .query_row("SELECT group_concat(id) FROM config_baselines", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(left, "b2", "only the open project's is left");
    }

    /// A database at schema 37 gains the table of accepted logins, once.
    /// What it keeps is each project's own and a reference: the login a
    /// host accepted replaces the one noted before, a project reads only
    /// its own, and a project that goes, or is found gone, takes its own.
    #[test]
    fn a_schema_37_database_gains_the_accepted_logins() {
        let c = Connection::open_in_memory().unwrap();
        migrate(&c).unwrap();
        c.execute_batch("DROP TABLE accepted_logins; UPDATE schema_info SET version = 37;")
            .unwrap();
        let n = |c: &Connection, sql: &str| -> i64 { c.query_row(sql, [], |r| r.get(0)).unwrap() };
        let has =
            "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = 'accepted_logins'";
        assert_eq!(n(&c, has), 0);
        apply_migrations(&c, MIGRATIONS).unwrap();
        assert_eq!(n(&c, has), 1);
        assert_eq!(n(&c, "SELECT version FROM schema_info"), SCHEMA_VERSION);
        migrate(&c).unwrap();
        assert_eq!(n(&c, has), 1, "opened again: nothing changes");
        let columns: Vec<String> = columns_of(&c, "accepted_logins")
            .unwrap()
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        assert_eq!(
            columns,
            [
                "project_id",
                "host",
                "credential_id",
                "accepted_ms",
                "older_ssh"
            ],
            "a reference to the login, and nothing of the login"
        );

        c.execute_batch(
            "INSERT INTO projects (id, name, created_at, updated_at) VALUES ('p1', 'P1', 0, 0), ('p2', 'P2', 0, 0);",
        )
        .unwrap();
        remember_accepted_login(&c, "p1", "192.0.2.10", "cred-a", 1).unwrap();
        remember_accepted_login(&c, "p1", "192.0.2.10", "cred-b", 2).unwrap();
        remember_accepted_login(&c, "p1", "edge-fw-01", "cred-b", 2).unwrap();
        remember_accepted_login(&c, "p2", "192.0.2.10", "cred-z", 3).unwrap();
        remember_accepted_login(&c, "gone", "192.0.2.10", "cred-q", 4).unwrap();
        let p1 = accepted_logins(&c, "p1").unwrap();
        assert_eq!(p1.len(), 2);
        assert_eq!(p1["192.0.2.10"], "cred-b", "the later one replaces");
        assert_eq!(p1["edge-fw-01"], "cred-b");
        assert_eq!(forget_accepted_login(&c, "p1", "edge-fw-01").unwrap(), 1);
        assert_eq!(accepted_logins(&c, "p1").unwrap().len(), 1);
        assert_eq!(
            accepted_logins(&c, "p2").unwrap()["192.0.2.10"],
            "cred-z",
            "another project's host of the same address is its own"
        );
        purge_orphans(&c).unwrap();
        assert!(accepted_logins(&c, "gone").unwrap().is_empty());
        delete_project(&c, "p1").unwrap();
        assert!(accepted_logins(&c, "p1").unwrap().is_empty());
        assert_eq!(accepted_logins(&c, "p2").unwrap().len(), 1);
    }

    /// Whether a host needed the older SSH algorithms is noted beside the
    /// login it accepted, each project's own, and goes when that login is
    /// forgotten. A table made without the column gains it when the
    /// database is next opened, at the same schema version.
    #[test]
    fn the_older_ssh_a_host_needed_is_kept_with_the_login_it_accepted() {
        let c = Connection::open_in_memory().unwrap();
        migrate(&c).unwrap();
        c.execute_batch(
            "DROP TABLE accepted_logins;
             CREATE TABLE accepted_logins (
                project_id TEXT NOT NULL, host TEXT NOT NULL, credential_id TEXT NOT NULL,
                accepted_ms INTEGER NOT NULL, PRIMARY KEY (project_id, host));
             INSERT INTO accepted_logins VALUES ('p1', '192.0.2.10', 'cred-a', 1);",
        )
        .unwrap();
        migrate(&c).unwrap();
        let version: i64 = c
            .query_row("SELECT version FROM schema_info", [], |r| r.get(0))
            .unwrap();
        assert_eq!(version, SCHEMA_VERSION);
        assert!(hosts_needing_older_ssh(&c, "p1").unwrap().is_empty());
        assert_eq!(accepted_logins(&c, "p1").unwrap()["192.0.2.10"], "cred-a");

        remember_accepted_login(&c, "p2", "192.0.2.10", "cred-z", 2).unwrap();
        assert_eq!(note_older_ssh(&c, "p1", "192.0.2.10", true).unwrap(), 1);
        assert_eq!(
            note_older_ssh(&c, "p1", "192.0.2.99", true).unwrap(),
            0,
            "a host with no login noted has nothing noted of its SSH"
        );
        assert_eq!(hosts_needing_older_ssh(&c, "p1").unwrap(), ["192.0.2.10"]);
        assert!(
            hosts_needing_older_ssh(&c, "p2").unwrap().is_empty(),
            "another project's host of the same address is its own"
        );
        // Another login accepted later: still the same device.
        remember_accepted_login(&c, "p1", "192.0.2.10", "cred-b", 3).unwrap();
        assert_eq!(hosts_needing_older_ssh(&c, "p1").unwrap(), ["192.0.2.10"]);
        assert_eq!(note_older_ssh(&c, "p1", "192.0.2.10", false).unwrap(), 1);
        assert!(hosts_needing_older_ssh(&c, "p1").unwrap().is_empty());
        note_older_ssh(&c, "p1", "192.0.2.10", true).unwrap();
        forget_accepted_login(&c, "p1", "192.0.2.10").unwrap();
        assert!(hosts_needing_older_ssh(&c, "p1").unwrap().is_empty());
    }

    /// Deleting a saved login takes what was noted of it: a project's own
    /// from that project, a workspace's from each of its projects, and
    /// never another login that happens to carry the same id.
    #[test]
    fn a_deleted_login_is_no_longer_noted_for_any_host() {
        let c = Connection::open_in_memory().unwrap();
        migrate(&c).unwrap();
        c.execute_batch(
            "INSERT INTO workspaces (id, name, created_ms) VALUES ('w1', 'W1', 0);
             INSERT INTO projects (id, name, created_at, updated_at, workspace_id) VALUES
                ('p1', 'P1', 0, 0, 'w1'), ('p2', 'P2', 0, 0, 'w1'), ('p3', 'P3', 0, 0, 'unassigned');",
        )
        .unwrap();
        let login = |id: &str| StoredCredential {
            id: id.into(),
            label: "fixture".into(),
            kind: "ssh".into(),
            username: "reader".into(),
            secret: (vec![0], vec![0]),
            extra: None,
            detail: String::new(),
            workspace_key: None,
        };
        // p2 keeps a login of its own under the id its workspace also uses.
        save_credential(&c, "p2", &login("cred-w"), 0).unwrap();
        for (project, host, id) in [
            ("p1", "192.0.2.10", "cred-own"),
            ("p1", "192.0.2.11", "cred-w"),
            ("p1", "192.0.2.12", "cred-other"),
            ("p2", "192.0.2.10", "cred-w"),
            ("p3", "192.0.2.10", "cred-own"),
            ("p3", "192.0.2.11", "cred-w"),
        ] {
            remember_accepted_login(&c, project, host, id, 1).unwrap();
        }
        let noted = |c: &Connection| -> Vec<String> {
            let mut st = c
                .prepare("SELECT project_id || ' ' || host FROM accepted_logins ORDER BY 1")
                .unwrap();
            let rows = st.query_map([], |r| r.get::<_, String>(0)).unwrap();
            rows.map(Result::unwrap).collect()
        };
        assert_eq!(
            forget_accepted_logins_of(&c, &LoginOwner::Project("p1".into()), "cred-own").unwrap(),
            1
        );
        assert_eq!(
            noted(&c),
            [
                "p1 192.0.2.11",
                "p1 192.0.2.12",
                "p2 192.0.2.10",
                "p3 192.0.2.10",
                "p3 192.0.2.11"
            ]
        );
        assert_eq!(
            forget_accepted_logins_of(&c, &LoginOwner::Workspace("w1".into()), "cred-w").unwrap(),
            1,
            "the workspace's projects, less the one whose own login has that id"
        );
        assert_eq!(
            noted(&c),
            [
                "p1 192.0.2.12",
                "p2 192.0.2.10",
                "p3 192.0.2.10",
                "p3 192.0.2.11"
            ]
        );
    }

    /// A database at schema 34 gains the session shadow tables, once, and
    /// deleting a project takes its shadows with its runs.
    #[test]
    fn a_schema_34_database_gains_the_session_shadows() {
        let c = Connection::open_in_memory().unwrap();
        migrate(&c).unwrap();
        c.execute_batch("DROP TABLE session_shadow_devices; DROP TABLE session_shadow_mismatches; UPDATE schema_info SET version = 34;").unwrap();
        let n = |c: &Connection, sql: &str| -> i64 { c.query_row(sql, [], |r| r.get(0)).unwrap() };
        let has = "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name IN ('session_shadow_devices', 'session_shadow_mismatches')";
        assert_eq!(n(&c, has), 0);
        apply_migrations(&c, MIGRATIONS).unwrap();
        assert_eq!(n(&c, has), 2);
        assert_eq!(n(&c, "SELECT version FROM schema_info"), SCHEMA_VERSION);
        migrate(&c).unwrap();
        assert_eq!(n(&c, has), 2, "opened again: nothing changes");
        c.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
        c.execute(
            "INSERT INTO projects (id, name, created_at, updated_at) VALUES ('p1', 'P', 0, 0)",
            [],
        )
        .unwrap();
        crate::collection_db::open_run(&c, "run-1", "p1", "192.0.2.1", false, None, "live")
            .unwrap();
        let found = corelens_collect::shadow::DeviceShadow {
            host: "192.0.2.1".into(),
            os: "cisco_ios".into(),
            primary: "sidecar".into(),
            shadow: "rust".into(),
            compared: 3,
            mismatches: vec![],
            failure: None,
        };
        crate::session_shadow::write(&c, "run-1", "dev-1", &found, "run", 1).unwrap();
        assert_eq!(n(&c, "SELECT count(*) FROM session_shadow_devices"), 1);
        delete_project(&c, "p1").unwrap();
        assert_eq!(
            n(&c, "SELECT count(*) FROM session_shadow_devices"),
            0,
            "the project's shadows went with it"
        );
    }

    /// A database at schema 38 gains the record of API changes, once, and
    /// deleting a project, or finding it gone, takes its own.
    #[test]
    fn a_schema_38_database_gains_the_api_changes() {
        let c = Connection::open_in_memory().unwrap();
        migrate(&c).unwrap();
        c.execute_batch("DROP TABLE api_changes; UPDATE schema_info SET version = 38;")
            .unwrap();
        let n = |c: &Connection, sql: &str| -> i64 { c.query_row(sql, [], |r| r.get(0)).unwrap() };
        let has =
            "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = 'api_changes'";
        assert_eq!(n(&c, has), 0);
        apply_migrations(&c, MIGRATIONS).unwrap();
        assert_eq!(n(&c, has), 1);
        assert_eq!(n(&c, "SELECT version FROM schema_info"), SCHEMA_VERSION);
        migrate(&c).unwrap();
        assert_eq!(n(&c, has), 1, "opened again: nothing changes");
        for (id, project) in [("a1", "p1"), ("a2", "p2"), ("a3", "gone")] {
            c.execute(
                "INSERT INTO api_changes (id, project_id, created_ms, status, body) VALUES (?1, ?2, 0, 'proposed', '{}')",
                params![id, project],
            )
            .unwrap();
        }
        c.execute_batch(
            "INSERT INTO projects (id, name, created_at, updated_at) VALUES ('p1', 'P1', 0, 0), ('p2', 'P2', 0, 0);",
        )
        .unwrap();
        delete_project(&c, "p1").unwrap();
        purge_orphans(&c).unwrap();
        let left: String = c
            .query_row("SELECT group_concat(id) FROM api_changes", [], |r| r.get(0))
            .unwrap();
        assert_eq!(left, "a2", "only the open project's is left");
    }

    /// A database at schema 35 gains the kept sweeps, once, at migration
    /// 36.
    #[test]
    fn a_schema_35_database_gains_the_kept_sweeps() {
        let c = Connection::open_in_memory().unwrap();
        migrate(&c).unwrap();
        let n = |c: &Connection, sql: &str| -> i64 { c.query_row(sql, [], |r| r.get(0)).unwrap() };
        let has = "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name IN ('sweep_runs', 'sweep_hosts')";
        assert_eq!(n(&c, has), 2, "a fresh database has them");
        assert_eq!(n(&c, "SELECT version FROM schema_info"), SCHEMA_VERSION);
        let versions: Vec<i64> = MIGRATIONS.iter().map(|(v, _)| *v).collect();
        assert_eq!(&versions[versions.len() - 5..], &[35, 36, 37, 38, 39]);
        c.execute_batch(
            "DROP TABLE sweep_hosts; DROP TABLE sweep_runs; UPDATE schema_info SET version = 35;",
        )
        .unwrap();
        assert_eq!(n(&c, has), 0);
        apply_migrations(&c, MIGRATIONS).unwrap();
        assert_eq!(n(&c, has), 2);
        assert_eq!(n(&c, "SELECT version FROM schema_info"), SCHEMA_VERSION);
        migrate(&c).unwrap();
        assert_eq!(n(&c, has), 2, "opened again: nothing changes");
    }

    /// A database at schema 22 gains the table of signed checkpoints and
    /// the triggers that keep it append-only, once, with its ledger kept.
    #[test]
    fn a_schema_22_database_gains_the_signed_checkpoints() {
        let c = Connection::open_in_memory().unwrap();
        migrate(&c).unwrap();
        c.execute_batch("DROP TABLE ledger_checkpoint; UPDATE schema_info SET version = 22;")
            .unwrap();
        let record = crate::mcp::ledger::Record {
            at_ms: 1,
            kind: "note".into(),
            project_id: None,
            actor: "app".into(),
            body: serde_json::json!({}),
        };
        crate::mcp::ledger::append(&c, crate::mcp::ledger::APP_CHAIN, &record).unwrap();
        let n = |c: &Connection, sql: &str| -> i64 { c.query_row(sql, [], |r| r.get(0)).unwrap() };
        assert_eq!(
            n(
                &c,
                "SELECT count(*) FROM sqlite_master WHERE tbl_name = 'ledger_checkpoint'"
            ),
            0,
            "the triggers went with the table"
        );
        apply_migrations(&c, MIGRATIONS).unwrap();
        assert_eq!(n(&c, "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = 'ledger_checkpoint'"), 1);
        assert_eq!(n(&c, "SELECT count(*) FROM sqlite_master WHERE type = 'trigger' AND tbl_name = 'ledger_checkpoint'"), 2);
        assert_eq!(n(&c, "SELECT version FROM schema_info"), SCHEMA_VERSION);
        migrate(&c).unwrap();
        assert!(
            crate::mcp::ledger::verify(&c, crate::mcp::ledger::APP_CHAIN)
                .unwrap()
                .ok(),
            "the ledger is kept as it was"
        );
        assert_eq!(n(&c, "SELECT count(*) FROM ledger_checkpoint"), 0);
    }

    /// A database at schema 21 gains the ledger's tables and the triggers
    /// that guard them, once, with nothing else touched.
    #[test]
    fn a_schema_21_database_gains_the_ledger() {
        let c = Connection::open_in_memory().unwrap();
        migrate(&c).unwrap();
        c.execute_batch(
            "DROP TABLE ledger; DROP TABLE ledger_body; DROP TABLE ledger_permit; DROP TABLE ledger_checkpoint;
             UPDATE schema_info SET version = 21;
             INSERT INTO investigations (id, project_id, created_ms, body) VALUES ('i1', 'p1', 1, '{}');",
        )
        .unwrap();
        let n = |c: &Connection, sql: &str| -> i64 { c.query_row(sql, [], |r| r.get(0)).unwrap() };
        assert_eq!(
            n(
                &c,
                "SELECT count(*) FROM sqlite_master WHERE name LIKE 'ledger%'"
            ),
            0,
            "the triggers went with their tables"
        );
        apply_migrations(&c, MIGRATIONS).unwrap();
        assert_eq!(n(&c, "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name IN ('ledger', 'ledger_body', 'ledger_permit')"), 3);
        assert_eq!(n(&c, "SELECT count(*) FROM sqlite_master WHERE type = 'trigger' AND tbl_name IN ('ledger', 'ledger_body', 'ledger_permit')"), 7);
        assert_eq!(n(&c, "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = 'ledger_checkpoint'"), 1, "and the signed checkpoints after them");
        assert_eq!(n(&c, "SELECT version FROM schema_info"), SCHEMA_VERSION);
        let record = crate::mcp::ledger::Record {
            at_ms: 1,
            kind: "note".into(),
            project_id: None,
            actor: "app".into(),
            body: serde_json::json!({}),
        };
        crate::mcp::ledger::append(&c, crate::mcp::ledger::APP_CHAIN, &record).unwrap();
        migrate(&c).unwrap();
        assert!(
            crate::mcp::ledger::verify(&c, crate::mcp::ledger::APP_CHAIN)
                .unwrap()
                .ok(),
            "opened again: nothing changes"
        );
        assert_eq!(n(&c, "SELECT count(*) FROM investigations"), 1);
    }

    /// A database at schema 24 gains the workspace settings tier once.
    /// Every workspace it already had keeps the bridge allowed, as it was,
    /// and nothing else is set; the app's own local-only switch stays the
    /// app's. A workspace made afterwards starts with the bridge off, and
    /// opening the database again changes nothing.
    #[test]
    fn a_schema_24_database_gains_the_workspace_settings() {
        use crate::workspace_settings::{is_on, settings_of, LOCAL_ONLY, MCP_ALLOWED};
        let c = Connection::open_in_memory().unwrap();
        migrate(&c).unwrap();
        let customer = crate::workspaces::create(&c, "Example Corp").unwrap();
        set_setting(&c, LOCAL_ONLY, Some("1")).unwrap();
        c.execute_batch("DROP TABLE workspace_settings; UPDATE schema_info SET version = 24;")
            .unwrap();
        let has = |c: &Connection| -> bool {
            c.query_row("SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = 'workspace_settings'", [], |r| r.get::<_, i64>(0)).unwrap() == 1
        };
        assert!(!has(&c));
        apply_migrations(&c, MIGRATIONS).unwrap();
        assert!(has(&c));
        let version: i64 = c
            .query_row("SELECT version FROM schema_info", [], |r| r.get(0))
            .unwrap();
        assert_eq!(version, SCHEMA_VERSION);
        for ws in [crate::workspaces::UNASSIGNED, customer.id.as_str()] {
            let all = settings_of(&c, ws).unwrap();
            assert_eq!(all.len(), 1, "{ws}: {all:?}");
            assert!(is_on(&c, ws, MCP_ALLOWED).unwrap(), "{ws} keeps the bridge");
            assert!(
                !is_on(&c, ws, LOCAL_ONLY).unwrap(),
                "{ws}: the app's local-only stays the app's"
            );
        }
        assert_eq!(
            all_settings(&c)
                .unwrap()
                .get(LOCAL_ONLY)
                .map(String::as_str),
            Some("1")
        );

        let later = crate::workspaces::create(&c, "Other Org").unwrap();
        crate::workspace_settings::set(&c, &customer.id, MCP_ALLOWED, None).unwrap();
        migrate(&c).unwrap();
        assert!(
            settings_of(&c, &later.id).unwrap().is_empty(),
            "a new workspace starts with the bridge off"
        );
        assert!(
            !is_on(&c, &customer.id, MCP_ALLOWED).unwrap(),
            "opened again: a choice made since is kept"
        );
    }

    /// An upgrade that keeps workspaces letting assistants in leaves the
    /// notice that names them; a database whose workspaces never did, and
    /// one this version creates, has none. A notice dismissed stays so.
    #[test]
    fn the_upgrade_that_kept_the_bridge_allowed_leaves_a_notice() {
        use crate::workspace_settings::ALLOWED_NOTICE;
        let notice = |c: &Connection| all_settings(c).unwrap().get(ALLOWED_NOTICE).cloned();

        let fresh = Connection::open_in_memory().unwrap();
        migrate(&fresh).unwrap();
        crate::workspaces::create(&fresh, "Example Corp").unwrap();
        migrate(&fresh).unwrap();
        assert_eq!(notice(&fresh), None, "a database this version made");

        let c = Connection::open_in_memory().unwrap();
        migrate(&c).unwrap();
        crate::workspaces::create(&c, "Example Corp").unwrap();
        c.execute_batch("DROP TABLE workspace_settings; UPDATE schema_info SET version = 24;")
            .unwrap();
        apply_migrations(&c, MIGRATIONS).unwrap();
        assert_eq!(
            notice(&c).as_deref(),
            Some("1"),
            "from before the workspace settings"
        );
        set_setting(&c, ALLOWED_NOTICE, None).unwrap();
        c.execute_batch("UPDATE schema_info SET version = 27;")
            .unwrap();
        apply_migrations(&c, MIGRATIONS).unwrap();
        assert_eq!(
            notice(&c).as_deref(),
            Some("1"),
            "the step runs once per upgrade past it"
        );
        set_setting(&c, ALLOWED_NOTICE, None).unwrap();
        migrate(&c).unwrap();
        assert_eq!(notice(&c), None, "dismissed, it stays dismissed");

        let none = Connection::open_in_memory().unwrap();
        migrate(&none).unwrap();
        none.execute_batch("UPDATE schema_info SET version = 27;")
            .unwrap();
        apply_migrations(&none, MIGRATIONS).unwrap();
        assert_eq!(
            notice(&none),
            None,
            "no workspace lets assistants in, so there is nothing to name"
        );
    }

    /// A database at schema 23 gains the table the trial's marker is kept
    /// in, with everything already in it kept.
    #[test]
    fn a_schema_23_database_gains_the_trial_marker_table() {
        let c = Connection::open_in_memory().unwrap();
        migrate(&c).unwrap();
        c.execute_batch(
            "DROP TABLE licence_marker;
             UPDATE schema_info SET version = 23;
             INSERT INTO projects (id, name, document, created_at, updated_at) VALUES ('pa', 'A', '{}', 1, 1);",
        )
        .unwrap();
        let has = |c: &Connection| -> bool {
            c.query_row("SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = 'licence_marker'", [], |r| r.get::<_, i64>(0)).unwrap() == 1
        };
        assert!(!has(&c));
        apply_migrations(&c, MIGRATIONS).unwrap();
        assert!(has(&c));
        let version: i64 = c
            .query_row("SELECT version FROM schema_info", [], |r| r.get(0))
            .unwrap();
        assert_eq!(version, SCHEMA_VERSION);
        migrate(&c).unwrap();
        assert_eq!(
            c.query_row("SELECT count(*) FROM projects", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            1
        );
    }

    /// A database at schema 17 gains the table that keeps what each chat
    /// answer of an investigation cost, once, with nothing else touched.
    #[test]
    fn a_schema_17_database_gains_the_investigations_chat_answers() {
        let c = Connection::open_in_memory().unwrap();
        migrate(&c).unwrap();
        c.execute_batch(
            "DROP TABLE investigation_answers;
             UPDATE schema_info SET version = 17;
             INSERT INTO investigations (id, project_id, created_ms, body) VALUES ('i1', 'p1', 1, '{}');",
        )
        .unwrap();
        let has = |c: &Connection| -> bool {
            c.query_row("SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = 'investigation_answers'", [], |r| r.get::<_, i64>(0)).unwrap() == 1
        };
        assert!(!has(&c));
        // As a start would: the base schema's own steps are left out, so
        // only the migration can make it.
        apply_migrations(&c, MIGRATIONS).unwrap();
        assert!(has(&c));
        let version: i64 = c
            .query_row("SELECT version FROM schema_info", [], |r| r.get(0))
            .unwrap();
        assert_eq!(version, SCHEMA_VERSION);
        c.execute("INSERT INTO investigation_answers (investigation_id, message_id, project_id, at_ms, input_tokens, cost_micros) VALUES ('i1', 7, 'p1', 1, 10, NULL)", []).unwrap();
        migrate(&c).unwrap();
        let kept: (i64, Option<i64>) = c
            .query_row(
                "SELECT input_tokens, cost_micros FROM investigation_answers",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(kept, (10, None), "opened again: nothing changes");
        assert_eq!(
            c.query_row("SELECT count(*) FROM investigations", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            1
        );
    }

    /// A database from before the markers that holds a project is an
    /// upgrade: the welcome counts as seen and no release's notes have been.
    #[test]
    fn an_upgraded_database_with_projects_is_marked_as_upgraded() {
        let c = Connection::open_in_memory().unwrap();
        migrate(&c).unwrap();
        c.execute_batch(
            "UPDATE schema_info SET version = 18;
             INSERT INTO projects (id, name, document, created_at, updated_at) VALUES ('pa', 'A', '{}', 1, 1);
             INSERT INTO app_settings (key, value) VALUES ('updateCheckOnStart', '1');",
        )
        .unwrap();
        assert!(!all_settings(&c).unwrap().contains_key(WELCOME_SEEN_KEY));
        apply_migrations(&c, MIGRATIONS).unwrap();
        let s = all_settings(&c).unwrap();
        assert_eq!(s.get(WELCOME_SEEN_KEY).map(String::as_str), Some("1"));
        assert_eq!(s.get(LAST_SEEN_VERSION_KEY).map(String::as_str), Some("0"));
        assert_eq!(
            s.get("updateCheckOnStart").map(String::as_str),
            Some("1"),
            "other settings untouched"
        );
        // Recorded by the page afterwards, and never put back by a later start.
        set_setting(&c, LAST_SEEN_VERSION_KEY, Some("2.22.16")).unwrap();
        migrate(&c).unwrap();
        assert_eq!(
            all_settings(&c)
                .unwrap()
                .get(LAST_SEEN_VERSION_KEY)
                .map(String::as_str),
            Some("2.22.16")
        );
    }

    /// A database from before the markers with no project in it was never
    /// used for work, so it is treated as a first install: no marker is
    /// written. The only setting the upgrade leaves is the notice naming
    /// the workspaces it kept letting assistants in.
    #[test]
    fn an_upgraded_database_without_projects_is_left_as_new() {
        let c = Connection::open_in_memory().unwrap();
        migrate(&c).unwrap();
        c.execute("UPDATE schema_info SET version = 18", [])
            .unwrap();
        apply_migrations(&c, MIGRATIONS).unwrap();
        let left: Vec<String> = all_settings(&c).unwrap().into_keys().collect();
        assert!(
            left.iter()
                .all(|k| k == crate::workspace_settings::ALLOWED_NOTICE),
            "{left:?}"
        );
    }

    /// A database this version creates has no markers: a first install
    /// shows no release notes, and the welcome is still to come.
    #[test]
    fn a_new_database_has_no_install_markers() {
        let c = Connection::open_in_memory().unwrap();
        migrate(&c).unwrap();
        c.execute("INSERT INTO projects (id, name, document, created_at, updated_at) VALUES ('pa', 'A', '{}', 1, 1)", []).unwrap();
        migrate(&c).unwrap();
        let s = all_settings(&c).unwrap();
        assert!(
            !s.contains_key(WELCOME_SEEN_KEY) && !s.contains_key(LAST_SEEN_VERSION_KEY),
            "{s:?}"
        );
    }

    /// A value already stored is kept, whatever the migration would write.
    #[test]
    fn the_markers_never_overwrite_a_stored_value() {
        let c = Connection::open_in_memory().unwrap();
        migrate(&c).unwrap();
        c.execute_batch(
            "UPDATE schema_info SET version = 18;
             INSERT INTO projects (id, name, document, created_at, updated_at) VALUES ('pa', 'A', '{}', 1, 1);
             INSERT INTO app_settings (key, value) VALUES ('lastSeenVersion', '2.22.16');",
        )
        .unwrap();
        apply_migrations(&c, MIGRATIONS).unwrap();
        assert_eq!(
            all_settings(&c)
                .unwrap()
                .get(LAST_SEEN_VERSION_KEY)
                .map(String::as_str),
            Some("2.22.16")
        );
    }

    /// A database from before audit rows carried their investigation gains
    /// the column once: its rows stay and read "not recorded", a row written
    /// afterwards is found by its investigation, and opening it again
    /// changes nothing.
    #[test]
    fn a_database_before_the_audit_investigation_gains_the_column() {
        use crate::mcp::audit;
        let c = Connection::open_in_memory().unwrap();
        migrate(&c).unwrap();
        c.execute_batch(
            "DROP INDEX mcp_audit_investigation;
             ALTER TABLE mcp_audit DROP COLUMN investigation_id;
             UPDATE schema_info SET version = 26;
             INSERT INTO projects (id, name, created_at, updated_at, document) VALUES ('p1', 'Example', 1, 1, '{}');
             INSERT INTO mcp_audit (at_ms, project_id, tool, arguments, outcome, result) VALUES (1000, 'p1', 'run_show_command', '{}', 'ok', 'kept');",
        )
        .unwrap();
        let has = |c: &Connection| -> bool {
            c.prepare("PRAGMA table_info(mcp_audit)")
                .unwrap()
                .query_map([], |r| r.get::<_, String>(1))
                .unwrap()
                .filter_map(|r| r.ok())
                .any(|n| n == "investigation_id")
        };
        assert!(!has(&c));
        // As a start would: the base schema's own steps are left out, so
        // only the migration can add it.
        apply_migrations(&c, MIGRATIONS).unwrap();
        assert!(has(&c));
        let version: i64 = c
            .query_row("SELECT version FROM schema_info", [], |r| r.get(0))
            .unwrap();
        assert_eq!(version, SCHEMA_VERSION);
        let old = audit::list(&c, Some("p1"), 10).unwrap();
        assert_eq!(old.len(), 1);
        assert_eq!(
            (old[0].result.as_str(), old[0].investigation()),
            ("kept", audit::NOT_RECORDED)
        );
        audit::record(
            &c,
            &audit::Entry {
                at_ms: 2000,
                project_id: Some("p1".into()),
                tool: "run_show_command".into(),
                outcome: "ok".into(),
                investigation_id: Some("inv-1".into()),
                ..Default::default()
            },
        )
        .unwrap();
        migrate(&c).unwrap();
        let found = audit::of_investigation(&c, "p1", "inv-1").unwrap();
        assert_eq!(
            found.iter().map(|e| e.at_ms).collect::<Vec<_>>(),
            [2000],
            "opened again: nothing changes"
        );
        assert_eq!(audit::list(&c, Some("p1"), 10).unwrap().len(), 2);
    }

    /// The whole upgrade, as an installed copy meets it: a database at
    /// schema 11 (2.14.0) is opened by this version. Its logins and host keys are
    /// divided between its projects, the version moves, and opening it a
    /// second time changes nothing.
    #[test]
    fn a_schema_11_database_opens_and_is_divided_once() {
        let c = Connection::open_in_memory().unwrap();
        c.pragma_update(None, "foreign_keys", "ON").unwrap();
        migrate(&c).unwrap();
        c.execute_batch(
            "DROP TABLE credentials; DROP TABLE host_keys; DROP TABLE credential_use;
             CREATE TABLE credentials (id TEXT PRIMARY KEY, label TEXT NOT NULL, kind TEXT NOT NULL, username TEXT NOT NULL,
                secret_nonce BLOB NOT NULL, secret_cipher BLOB NOT NULL, extra_nonce BLOB, extra_cipher BLOB,
                detail TEXT NOT NULL DEFAULT '', created_ms INTEGER NOT NULL, project_id TEXT);
             CREATE TABLE host_keys (host_id TEXT PRIMARY KEY, fingerprint TEXT NOT NULL, first_seen_ms INTEGER NOT NULL);
             CREATE TABLE credential_use (id INTEGER PRIMARY KEY AUTOINCREMENT, credential_id TEXT NOT NULL, label TEXT NOT NULL DEFAULT '',
                purpose TEXT NOT NULL, target TEXT NOT NULL, first_ms INTEGER NOT NULL, last_ms INTEGER NOT NULL, uses INTEGER NOT NULL DEFAULT 1);
             CREATE INDEX idx_credential_use ON credential_use(credential_id, last_ms DESC);
             UPDATE schema_info SET version = 11;
             INSERT INTO projects (id, name, document, created_at, updated_at) VALUES ('pa', 'A', '{\"nodes\":[{\"address\":\"192.0.2.1\"}]}', 1, 1);
             INSERT INTO credentials (id, label, kind, username, secret_nonce, secret_cipher, created_ms, project_id) VALUES ('mine', 'Mine', 'ssh', 'u', x'01', x'02', 1, 'pa');
             INSERT INTO credentials (id, label, kind, username, secret_nonce, secret_cipher, created_ms, project_id) VALUES ('stray', 'Stray', 'ssh', 'u', x'01', x'02', 1, NULL);
             INSERT INTO host_keys VALUES ('192.0.2.1:22', 'SHA256:k', 1);
             INSERT INTO credential_use (credential_id, purpose, target, first_ms, last_ms) VALUES ('mine', 'Backup', '192.0.2.1', 1, 1);",
        )
        .unwrap();

        migrate(&c).unwrap();
        migrate(&c).unwrap();

        let version: i64 = c
            .query_row("SELECT version FROM schema_info", [], |r| r.get(0))
            .unwrap();
        assert_eq!(version, SCHEMA_VERSION);
        assert_eq!(list_credentials(&c, "pa").unwrap().len(), 1);
        assert_eq!(unowned_credentials(&c).unwrap(), 1);
        assert_eq!(all_host_keys(&c, "pa").unwrap().len(), 1);
        assert_eq!(list_credential_use(&c, "pa", None, 10).unwrap().len(), 1);
        // And the tables take the new kind of row from here on.
        remember_host_key(&c, "pb", "192.0.2.1:22", "SHA256:other", 2).unwrap();
        record_credential_use(&c, "pa", "mine", "Backup", "192.0.2.2", 5_000_000).unwrap();
        assert_eq!(list_credential_use(&c, "pa", None, 10).unwrap().len(), 2);
    }
}
