/**
 * Import… → From a project: a `.corelens` file someone exported, either
 * added to the open project as pages or opened as a project of its own.
 *
 * As pages, the ticked pages are merged in with fresh ids throughout (see
 * lib/importPages.ts), as one undo step. A file that carries saved logins
 * asks for the passphrase they were exported with: given, the logins are
 * re-sealed into this project first and the pages' devices pointed at the
 * ids they have here; left empty, the pages come without them. Undo takes
 * the pages back, not the logins, which stay in Saved logins.
 *
 * Pages from a file exported where local only held, or where assistants
 * were kept out, do not land in a workspace that is laxer: the panel says
 * what adding them changes for the open project's workspace, and adding
 * them has the backend make that change first, whatever the page read.
 */
import { useEffect, useRef, useState } from 'react';

import { t } from '../i18n';
import { ipc, isDesktop } from '../lib/ipc';
import { withCredentialIds } from '../lib/credentialScope';
import { migrateDocument } from '../lib/migrate';
import { parseProjectPackage, useStore, type ProjectPackageFile } from '../state/store';
import { importNotes, readStamp, workspaceOf, type ImportNote } from '../lib/workspaces';
import { workspaceLabel } from './Workspaces';

export function ProjectImportPanel({ onDone }: { onDone: () => void }) {
  const [pkg, setPkg] = useState<ProjectPackageFile | null>(null);
  const [chosen, setChosen] = useState<Set<string>>(new Set());
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [passphrase, setPassphrase] = useState('');
  const fileRef = useRef<HTMLInputElement>(null);
  // What adding these pages would change of the open project's workspace;
  // null while it is read.
  const [stricter, setStricter] = useState<ImportNote[] | null>([]);
  const openId = useStore((s) => s.meta?.id ?? '');
  const tree = useStore((s) => s.workspaceTree);
  const openWs = workspaceOf(tree, openId);
  const openWsName = workspaceLabel(tree.workspaces.find((w) => w.id === openWs) ?? tree.workspaces[0]!);
  const stamp = pkg ? readStamp(pkg.workspace) : null;
  useEffect(() => {
    if (!isDesktop || !pkg) {
      // eslint-disable-next-line react-hooks/set-state-in-effect -- starts a read from the backend when its inputs change; clearing or marking busy first is intended
      setStricter([]);
      return;
    }
    let live = true;
    setStricter(null);
    void (async () => {
      const [settings, ai] = await Promise.all([ipc.getWorkspaceSettings(openWs).catch(() => null), ipc.aiSettings().catch(() => null)]);
      if (!live) return;
      // Unread, the stricter of both is assumed.
      const notes = settings ? importNotes(stamp, settings, Boolean(ai?.localOnlyApp)) : (['madeLocalOnly', 'keptAssistantsOut'] as ImportNote[]);
      setStricter(stamp ? notes.filter((n) => n === 'madeLocalOnly' || n === 'keptAssistantsOut') : []);
    })();
    return () => {
      live = false;
    };
    // The stamp is read from the file; the file is what changes.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [pkg, openWs]);

  const take = (text: string) => {
    const read = parseProjectPackage(text);
    // Brought up to date once, here, and kept: a file saved before a
    // project had pages is one flat diagram, which this makes a page of.
    // The pages ticked below and the pages added are then the same ones;
    // made a page each time it was looked at, it would be a new page each
    // time, and what was ticked would match nothing.
    const got = { ...read, document: migrateDocument(read.document).doc };
    const pages = Array.isArray(got.document.pages) ? got.document.pages : [];
    if (pages.length === 0) throw new Error(t('importProject.noPages'));
    setPkg(got);
    setPassphrase('');
    setChosen(new Set(pages.map((p) => p.id)));
  };
  const failed = (err: unknown) =>
    setError(t('importProject.unreadable', { why: err instanceof Error ? err.message : String(err) }));

  const pick = async () => {
    setError(null);
    if (!isDesktop) {
      fileRef.current?.click();
      return;
    }
    try {
      const path = await ipc.pickProjectFile();
      if (!path) return;
      setBusy(true);
      take(await ipc.readImport(path));
    } catch (err) {
      failed(err);
    } finally {
      setBusy(false);
    }
  };

  const fromInput = async (file: File) => {
    setError(null);
    try {
      take(await file.text());
    } catch (err) {
      failed(err);
    }
  };

  const toggle = (id: string) =>
    setChosen((was) => {
      const next = new Set(was);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });

  const addPages = async () => {
    if (!pkg || stricter === null) return;
    setError(null);
    if (stamp) {
      // The open workspace made as strict as the file's first. Asked
      // whenever the file carries a stamp, not only when the page reads
      // it as stricter: the page's tree can be stale (the project moved
      // from another window, the workspace list failed to load), and the
      // backend compares against what the open workspace holds and
      // refuses one that is not open, so a stale guess fails closed.
      try {
        setBusy(true);
        await ipc.placeImportedProject({ workspaceId: openWs }, stamp);
        setStricter([]);
      } catch (err) {
        setError(err instanceof Error ? err.message : String(err));
        return;
      } finally {
        setBusy(false);
      }
    }
    let document = pkg.document;
    let logins: number | null = null;
    if (carriesLogins && passphrase) {
      // The passphrase tried first, writing nothing; then the logins
      // into this project, and the pages pointed at their ids here.
      try {
        setBusy(true);
        await ipc.importVault(pkg.vault, passphrase, true);
        const got = await ipc.importVault(pkg.vault, passphrase);
        document = withCredentialIds(document, got.ids);
        logins = got.count;
        useStore.getState().bumpVault();
      } catch (err) {
        setError(err instanceof Error ? err.message : String(err));
        return;
      } finally {
        setBusy(false);
      }
    }
    const got = useStore.getState().importPagesFrom(document, [...chosen], pkg.meta.name);
    if (got.pages === 0) return;
    const said = {
      pages: t('plural.page', { count: got.pages }),
      devices: t('plural.device', { count: got.devices }),
      links: t('plural.link', { count: got.links }),
      checks: t('plural.check', { count: got.probes }),
      name: pkg.meta.name,
    };
    useStore.getState().setStatusMessage(
      logins === null ? t('importProject.added', said) : t('importProject.addedLogins', { ...said, logins: t('plural.credential', { count: logins }) }),
    );
    onDone();
  };

  const separate = () => {
    if (!pkg) return;
    void useStore.getState().importAsSeparateProject(pkg);
  };

  const pages = pkg?.document.pages ?? [];
  const carriesLogins = pkg?.vault !== undefined && pkg?.vault !== null;
  return (
    <div className="cv-project-import" data-region="project-import">
      <p className="cv-muted">{t('importProject.lead')}</p>
      <div className="cv-project-import-pick">
        <button type="button" className="cv-btn" data-action="pick-project" disabled={busy} onClick={() => void pick()}>
          {busy ? t('importProject.reading') : pkg ? t('importProject.chooseAnother') : t('importProject.choose')}
        </button>
        {!isDesktop && (
          <input
            ref={fileRef}
            type="file"
            hidden
            data-input="project-file"
            accept=".corelens,.coreview,.livetopo,application/json"
            onChange={(e) => {
              const f = e.target.files?.[0];
              if (f) void fromInput(f);
              e.target.value = '';
            }}
          />
        )}
      </div>
      {error && <p className="cv-error" role="alert">{error}</p>}

      {pkg && (
        <>
          <h3 className="cv-project-import-name">{pkg.meta.name}</h3>
          <ul className="cv-project-import-pages">
            {pages.map((p) => {
              const devices = p.nodes.filter((n) => n.type === 'device').length;
              return (
                <li key={p.id}>
                  <label>
                    <input type="checkbox" data-page={p.name} checked={chosen.has(p.id)} onChange={() => toggle(p.id)} />
                    <span className="cv-project-import-page">{p.name}</span>
                    <span className="cv-muted">
                      {t('plural.device', { count: devices })} · {t('plural.link', { count: p.edges.length })}
                    </span>
                  </label>
                </li>
              );
            })}
          </ul>
          {carriesLogins && (
            <div className="cv-project-import-logins" data-note="credentials">
              <p className="cv-muted">{t('importProject.credentialsNote')}</p>
              <label className="cv-field">
                <span>{t('importProject.passphrase')}</span>
                <input
                  className="cv-input"
                  type="password"
                  autoComplete="off"
                  data-field="import-passphrase"
                  value={passphrase}
                  onChange={(e) => setPassphrase(e.target.value)}
                />
              </label>
            </div>
          )}
          {stricter !== null && stricter.length > 0 && (
            <div className="cv-project-import-stricter" data-note="stricter">
              <p className="cv-muted">{t('importProject.stricter', { to: openWsName })}</p>
              <ul className="cv-ws-notes">
                {stricter.map((n) => (
                  <li key={n} data-note={n} className="is-warn">{t(`workspaces.import.note.${n}`, { to: openWsName, problem: '' })}</li>
                ))}
              </ul>
            </div>
          )}
          <div className="cv-project-import-actions">
            <button type="button" className="cv-btn cv-btn-primary" data-action="import-as-pages" disabled={chosen.size === 0 || busy || stricter === null} onClick={() => void addPages()}>
              {t('importProject.addPages', { pages: t('plural.page', { count: chosen.size }) })}
            </button>
            <button type="button" className="cv-btn" data-action="import-as-project" onClick={separate}>
              {t('importProject.separate')}
            </button>
          </div>
          <p className="cv-muted cv-project-import-foot">{t('importProject.separateNote')}</p>
        </>
      )}
    </div>
  );
}
