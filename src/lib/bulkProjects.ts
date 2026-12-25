/**
 * Several projects exported or imported at once, from the start screen.
 *
 * Export has three forms, the same three a project offers inside it: a
 * package without saved credentials, a package with the saved credentials
 * the project refers to (still sealed with this vault's passphrase), and a
 * folder for version control (`project.corelens` and a readable
 * `project.yaml`, never with credentials). Every project goes into one
 * folder chosen once.
 *
 * A saved login belongs to one project, and the backend reaches a project's
 * logins only while it is the open one, so the credentials of each project
 * are read or written with that project open, and none is open after.
 */
import { carriesLogins, credentialsUsedBy, withCredentialIds } from './credentialScope';
import { slug } from './exports';
import { uid } from './id';
import { ipc, setCurrentProject, type ImportTarget } from './ipc';
import { migrateDocument } from './migrate';
import { projectFolderFiles } from './projectFolder';
import { rememberUnchecked } from './projectSummary';
import { readStamp } from './workspaces';
import { problemWhy } from './problem';
import { t } from '../i18n';
import { parseProjectPackage, type ProjectDocument, type ProjectPackageFile } from '../state/store';
import type { ProjectMeta } from '../types/domain';

export type BulkForm = 'package' | 'withCredentials' | 'versionControl';

export const BULK_FORMS: readonly BulkForm[] = ['package', 'withCredentials', 'versionControl'];

/** The file or folder name a project is written under, before any `-2`. */
export function bulkName(projectName: string, form: BulkForm): string {
  const base = slug(projectName) || 'project';
  return form === 'withCredentials' ? `${base}-with-credentials` : base;
}

/** One project as `save_projects` takes it: exactly its three fields. */
export type BulkFile = { name: string; json: string; yaml: string | null };

/** A project read for export: its package and the workspace it is in. */
export type ExportSource = { pkg: { meta: ProjectMeta; documentVersion: number; document: unknown }; workspace: unknown; vault?: unknown };

/** What is written for one project in `form`. */
export async function bulkFile(source: ExportSource, form: BulkForm): Promise<BulkFile> {
  const doc = migrateDocument(source.pkg.document).doc;
  const base = { ...source.pkg, document: doc, ...(source.workspace ? { workspace: source.workspace } : {}) };
  // A project with no saved login is a package without credentials,
  // whichever form was asked for, and is named as one.
  const holds = form === 'withCredentials' && carriesLogins(source.vault);
  const name = bulkName(source.pkg.meta.name, holds || form !== 'withCredentials' ? form : 'package');
  if (form === 'versionControl') {
    const { json, yaml } = await projectFolderFiles(base as unknown as Record<string, unknown>);
    return { name, json, yaml };
  }
  const payload = holds ? { ...base, vault: source.vault } : base;
  return { name, json: JSON.stringify(payload, null, 2), yaml: null };
}

export type ExportResult = { written: string[]; folder: string } | null;

/**
 * Writes the projects `ids` in `form` into a folder chosen once (`folder`,
 * the export folder setting, or the dialog). Null when the dialog was
 * cancelled; nothing is read before a folder is chosen.
 */
export async function exportProjects(ids: string[], form: BulkForm, folder: string | null): Promise<ExportResult> {
  if (ids.length === 0) return { written: [], folder: folder ?? '' };
  const target = await ipc.pickExportFolder(folder);
  if (!target) return null;
  const files: BulkFile[] = [];
  try {
    for (const id of ids) {
      const loaded = await ipc.loadProject(id);
      if (!loaded) continue;
      const workspace = await ipc.projectWorkspaceStamp(id);
      let vault: unknown;
      if (form === 'withCredentials') {
        // Only the logins this project refers to, read with it open.
        await setCurrentProject(id);
        const wanted = [...credentialsUsedBy(migrateDocument(loaded.document).doc)];
        vault = await ipc.exportVault(wanted);
      }
      files.push(await bulkFile({ pkg: loaded, workspace, vault }, form));
    }
  } finally {
    if (form === 'withCredentials') await setCurrentProject(null);
  }
  const written = await ipc.saveProjects(target.token, files);
  return { written, folder: target.path };
}

/** How one file of a bulk import went. */
export type ImportOutcome = {
  file: string;
  /** The project made, or null when the file could not be read. */
  name: string | null;
  /** Logins brought in with it. */
  credentials: number;
  /** Why the file did not come in, or where the project did, why its
   *  logins did not: a reason, for the sentence it is said in. */
  problem: string | null;
};

/** The reason in a sentence of its own, which ends the sentence itself. */
const said = (e: unknown): string => problemWhy(e).replace(/[\s.!?]+$/, '');
const fileName = (path: string) => path.split(/[\\/]/).pop() ?? path;

/** A read file: its package, or why it is not one. */
export type ReadFile = { path: string; pkg: ProjectPackageFile | null; problem: string | null };

export async function readProjectFiles(paths: string[]): Promise<ReadFile[]> {
  const out: ReadFile[] = [];
  for (const path of paths) {
    try {
      out.push({ path, pkg: parseProjectPackage(await ipc.readImport(path)), problem: null });
    } catch (e) {
      out.push({ path, pkg: null, problem: said(e) });
    }
  }
  return out;
}

/** Files whose logins would not come in, and why. */
export type NotOpened = { names: string[]; why: string };

/**
 * Tries `passphrase` on the logins of every file that carries some, writing
 * nothing, so that a wrong one is known while another can still be typed:
 * found out as the projects were made, it left them in without their logins,
 * and a second import made each of them twice. Null when it opens them all.
 */
export async function loginsNotOpened(files: ReadFile[], passphrase: string): Promise<NotOpened | null> {
  const names: string[] = [];
  const whys = new Set<string>();
  for (const f of files) {
    if (!f.pkg?.vault) continue;
    try {
      await ipc.importVault(f.pkg.vault, passphrase, true);
    } catch (e) {
      names.push(f.pkg.meta.name);
      whys.add(said(e));
    }
  }
  return names.length ? { names, why: [...whys].join('; ') } : null;
}

/**
 * Makes a project of every file read, into the workspace `target` (asked
 * once for all of them) and the folder `folderId`, none of them opened.
 * Where a package carries logins and `passphrase` opens them, they come in
 * with it; where it does not, the project comes in without them and says so.
 */
export async function importProjects(
  files: ReadFile[],
  target: ImportTarget,
  passphrase: string,
  folderId: string | null,
): Promise<ImportOutcome[]> {
  const out: ImportOutcome[] = [];
  let into = target;
  try {
    for (const f of files) {
      const file = fileName(f.path);
      if (!f.pkg) {
        out.push({ file, name: null, credentials: 0, problem: f.problem });
        continue;
      }
      const pkg = f.pkg;
      try {
        // A new workspace is made by the first project and joined by the rest.
        const placed = await ipc.placeImportedProject(into, readStamp(pkg.workspace));
        into = { workspaceId: placed.workspaceId };
        const now = Date.now();
        const meta: ProjectMeta = {
          id: uid(),
          name: `${pkg.meta.name} (imported)`,
          customer: pkg.meta.customer ?? '',
          site: pkg.meta.site ?? '',
          ticket: pkg.meta.ticket ?? '',
          engineer: pkg.meta.engineer ?? '',
          description: pkg.meta.description ?? '',
          createdAt: now,
          updatedAt: now,
          archived: false,
        };
        let document: ProjectDocument = migrateDocument(pkg.document).doc;
        document.probes = document.probes.map((p) => ({ ...p, projectId: meta.id }));
        await ipc.saveProject({ meta, documentVersion: 1, document }, null, placed.workspaceId);
        // Its card has its line before it is first opened.
        rememberUnchecked(meta.id, document, now);
        if (folderId) await ipc.moveProjectToFolder(meta.id, folderId).catch(() => undefined);
        let credentials = 0;
        let problem: string | null = null;
        if (pkg.vault) {
          if (!passphrase) {
            problem = t('bulk.noPassphrase');
          } else {
            try {
              await ipc.importVault(pkg.vault, passphrase, true);
              await setCurrentProject(meta.id);
              const got = await ipc.importVault(pkg.vault, passphrase);
              document = withCredentialIds(document, got.ids);
              await ipc.saveProject({ meta, documentVersion: 1, document }, null, placed.workspaceId);
              credentials = got.count;
            } catch (e) {
              problem = said(e);
            } finally {
              await setCurrentProject(null);
            }
          }
        }
        out.push({ file, name: meta.name, credentials, problem });
      } catch (e) {
        out.push({ file, name: null, credentials: 0, problem: said(e) });
      }
    }
  } finally {
    await setCurrentProject(null);
  }
  return out;
}
