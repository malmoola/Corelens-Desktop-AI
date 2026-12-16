import { useCallback, useEffect, useState } from 'react';

import { t } from '../i18n';
import { activePage } from '../lib/pages';
import { reconcile } from '../lib/reconcile';
import { foldedMessage } from '../lib/earlierDraws';
import { buildTopology } from '../lib/topology';
import {
  ipc,
  MERAKI_APP_KEY_ID,
  type MerakiNetwork,
  type MerakiOrganization,
  type MerakiProfile,
  type MerakiReport,
  type MerakiScope,
} from '../lib/ipc';
import { scopedIds, scopeOffer, toggled } from '../lib/merakiScope';
import { useStore } from '../state/store';
import { MerakiReportView } from './MerakiReport';
import { sayMerakiKeyMoved } from './MerakiKeySettings';

/**
 * Meraki, on the Settings screen.
 *
 * "make sure it goes to the settings at the top menu with options to select
 * the customers and networks" — so the customer list and the network list are
 * both **picked from what the key returns**, never typed. A Meraki network id
 * is an `L_` followed by eighteen digits; asking anyone to type one is asking
 * for a support conversation.
 *
 * **The key never reaches this component.** It is the application's,
 * set in the application's Settings and sealed in the vault, and every
 * call below passes only the id that names it. The page cannot read a
 * Meraki key any more than it can read an SSH password.
 */
export function MerakiSettings() {
  const [keyLabel, setKeyLabel] = useState<string | null>(null);
  const [keyChecked, setKeyChecked] = useState(false);
  const credentialId = keyLabel !== null ? MERAKI_APP_KEY_ID : '';
  const [organizations, setOrganizations] = useState<MerakiOrganization[]>([]);
  const [organizationId, setOrganizationId] = useState('');
  const [networks, setNetworks] = useState<MerakiNetwork[]>([]);
  const [networkId, setNetworkId] = useState('');
  const [profiles, setProfiles] = useState<MerakiProfile[]>([]);
  const [profileId, setProfileId] = useState('smb');
  const [busy, setBusy] = useState<'' | 'organizations' | 'networks' | 'backup' | 'health' | 'discover'>('');
  const [error, setError] = useState('');
  const [note, setNote] = useState('');
  const [report, setReport] = useState<MerakiReport | null>(null);
  // The organisation (and networks) this project is limited to: what the
  // assistant and Diagnose may reach, enforced in Rust.
  const [scope, setScope] = useState<MerakiScope | null>(null);
  const [declined, setDeclined] = useState<ReadonlySet<string>>(() => new Set());
  const [ticks, setTicks] = useState<string[]>([]);
  const [scopeBusy, setScopeBusy] = useState(false);

  useEffect(() => {
    ipc
      .merakiScope()
      .then((s) => {
        setScope(s);
        setTicks(scopedIds(s));
      })
      .catch(() => setScope(null));
  }, []);

  // The application's key, if one is set; a key saved in this project
  // before is adopted as it the first time the vault is open.
  useEffect(() => {
    ipc
      .merakiAppKey()
      .then((status) => {
        sayMerakiKeyMoved(status);
        setKeyLabel(status.set ? status.label : null);
      })
      .catch(() => setKeyLabel(null))
      .finally(() => setKeyChecked(true));
  }, []);

  useEffect(() => {
    void ipc.merakiProfiles().then(setProfiles).catch(() => setProfiles([]));
  }, []);

  const connect = useCallback(async () => {
    if (!credentialId) return;
    setBusy('organizations');
    setError('');
    setNote('');
    setReport(null);
    try {
      const found = await ipc.merakiOrganizations(credentialId);
      setOrganizations(found);
      setNetworks([]);
      setOrganizationId('');
      setNetworkId('');
      // The project's own organisation first, when it has one.
      const mine = scope && found.find((o) => o.id === scope.organizationId);
      if (mine) setOrganizationId(mine.id);
      else if (found.length === 1) setOrganizationId(found[0]!.id);
    } catch (e) {
      setOrganizations([]);
      setError(String(e));
    } finally {
      setBusy('');
    }
  }, [credentialId, scope]);

  // Choosing a customer loads its networks; nothing else needs a button.
  useEffect(() => {
    if (!credentialId || !organizationId) return;
    let cancelled = false;
    // eslint-disable-next-line react-hooks/set-state-in-effect -- starts a read from the backend when its inputs change; clearing or marking busy first is intended
    setBusy('networks');
    setError('');
    ipc
      .merakiNetworks(credentialId, organizationId)
      .then((found) => {
        if (cancelled) return;
        setNetworks(found);
        setNetworkId(found.length === 1 ? found[0]!.id : '');
      })
      .catch((e) => {
        if (!cancelled) {
          setNetworks([]);
          // One organisation's refusal, named as that organisation's.
          const name = organizations.find((o) => o.id === organizationId)?.name ?? organizationId;
          setError(t('meraki.organizationError', { name, why: String(e) }));
        }
      })
      .finally(() => {
        if (!cancelled) setBusy('');
      });
    return () => {
      cancelled = true;
    };
  }, [credentialId, organizationId, organizations]);

  const runBackup = useCallback(async () => {
    if (!credentialId || !organizationId) return;
    // A whole customer, or the one network chosen. Backing up everything is
    // the normal thing to want and the slow thing to do by hand.
    const chosen = networkId ? [networkId] : networks.map((n) => n.id);
    if (chosen.length === 0) return;
    setBusy('backup');
    setError('');
    setNote('');
    try {
      const stamp = new Date().toISOString().replace(/[:.]/g, '-');
      const written = await ipc.merakiBackup(credentialId, organizationId, chosen, stamp);
      const done = t('meraki.backupDone', {
        networks: t('meraki.networks', { count: written.networks }),
        path: written.path,
      });
      setNote(
        written.read === written.asked
          ? done
          : `${done} — ${t('meraki.backupPartial', { read: written.read, asked: written.asked })}`,
      );
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy('');
    }
  }, [credentialId, organizationId, networkId, networks]);

  const runHealth = useCallback(async () => {
    if (!credentialId || !organizationId || !networkId) return;
    setBusy('health');
    setError('');
    setNote('');
    setReport(null);
    try {
      setReport(await ipc.merakiHealthCheck(credentialId, organizationId, networkId, profileId));
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy('');
    }
  }, [credentialId, organizationId, networkId, profileId]);

  /**
   * The estate onto the diagram, through the same path a crawl takes.
   *
   * `buildTopology` then `reconcile` then `applyCrawlChanges` — the three
   * functions the crawl review uses, in the same order. A Meraki device is
   * placed, updated and deduplicated by exactly the rules everything else is,
   * because it is the same code rather than a second implementation of it.
   */
  const runDiscover = useCallback(async () => {
    const store = useStore.getState();
    if (!credentialId || !organizationId || !store.meta) return;
    const chosen = networkId ? [networkId] : networks.map((n) => n.id);
    if (chosen.length === 0) return;
    setBusy('discover');
    setError('');
    setNote('');
    try {
      const found = await ipc.merakiDiscover(credentialId, organizationId, chosen);
      if (found.devices.length === 0) {
        setNote(t('meraki.discoverNothing'));
        return;
      }
      const page = activePage(store.doc);
      const bottom = page.nodes.reduce((m, n) => Math.max(m, n.position.y + 120), 0);
      const topo = buildTopology({ devices: found.devices, notVisited: [] }, store.meta.id, {
        origin: { x: 80, y: bottom + 80 },
        // A second read updates the diagram rather than drawing the estate
        // again beside it.
        existingNodes: page.nodes,
        existingEdges: page.edges,
      });
      // Additions and updates only: a device the Dashboard stopped reporting
      // is not evidence it was removed from the network.
      // Additions and changes only. A device the Dashboard stopped reporting
      // is not evidence it was removed from the network, and a `moved` is a
      // decision about the drawing rather than about the estate.
      // Only what the review would offer ticked: nothing that waits on a
      // person's decision is applied here unasked.
      const changes = reconcile({ page, topo, devices: found.devices, inScope: null }).filter(
        (c) => (c.kind === 'added' || c.kind === 'changed') && c.accept,
      );
      const { added, tidied } = store.applyCrawlChanges(changes);
      const folded = foldedMessage(tidied);
      setNote(
        `${t('meraki.discoverDone', {
          devices: t('meraki.devices', { count: added.length }),
          links: t('meraki.links', { count: found.links }),
        })}${found.notes.length > 0 ? ` — ${found.notes.join('; ')}` : ''}${folded ? ` ${folded}` : ''}`,
      );
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy('');
    }
  }, [credentialId, organizationId, networkId, networks]);

  const profile = profiles.find((p) => p.id === profileId);
  const offer = scopeOffer(scope, organizationId, declined);
  const chosenName = organizations.find((o) => o.id === organizationId)?.name ?? organizationId;

  const setProjectScope = async (orgId: string, networkIds: string[]) => {
    setScopeBusy(true);
    setError('');
    try {
      const kept = await ipc.merakiScopeSet(orgId, networkIds);
      setScope(kept);
      setTicks(scopedIds(kept));
      setNote(t('meraki.scope.saved', { name: kept.organizationName }));
    } catch (e) {
      setError(String(e));
    } finally {
      setScopeBusy(false);
    }
  };
  const clearProjectScope = async () => {
    setScopeBusy(true);
    setError('');
    try {
      await ipc.merakiScopeClear();
      setScope(null);
      setTicks([]);
      setDeclined(new Set());
    } catch (e) {
      setError(String(e));
    } finally {
      setScopeBusy(false);
    }
  };

  return (
    <section className="cv-meraki">
      <h2>{t('meraki.title')}</h2>
      <p className="cv-help">{t('meraki.hint')}</p>

      {keyLabel === null ? (
        keyChecked && <p className="cv-notice" data-hint="meraki-no-key">{t('meraki.noKey')}</p>
      ) : (
        <>
          <div className="cv-meraki-row">
            <span>{t('meraki.usingKey', { label: keyLabel })}</span>
            <button type="button" onClick={() => void connect()} disabled={!credentialId || busy !== ''}>
              {busy === 'organizations' ? t('meraki.loading') : t('meraki.load')}
            </button>
          </div>
          <p className="cv-help">{t('meraki.keyHint')}</p>

          {organizations.length > 0 && (
            <div className="cv-meraki-row">
              <label>
                {t('meraki.customer')}
                <select
                  value={organizationId}
                  onChange={(e) => setOrganizationId(e.target.value)}
                  disabled={busy !== ''}
                >
                  <option value="">{t('meraki.chooseCustomer')}</option>
                  {organizations.map((o) => (
                    <option key={o.id} value={o.id}>
                      {o.name}
                    </option>
                  ))}
                </select>
              </label>
              <label>
                {t('meraki.network')}
                <select
                  value={networkId}
                  onChange={(e) => setNetworkId(e.target.value)}
                  disabled={busy !== '' || networks.length === 0}
                >
                  <option value="">{t('meraki.chooseNetwork')}</option>
                  {networks.map((n) => (
                    <option key={n.id} value={n.id}>
                      {n.name}
                    </option>
                  ))}
                </select>
              </label>
              <span className="cv-meraki-count">
                {busy === 'networks'
                  ? t('meraki.loading')
                  : networks.length > 0
                    ? t('meraki.networks', { count: networks.length })
                    : organizationId
                      ? error
                        ? ''
                        : t('meraki.noNetworks')
                      : t('meraki.customers', { count: organizations.length })}
              </span>
            </div>
          )}

          <fieldset className="cv-meraki-scope" data-region="meraki-scope">
            <legend>{t('meraki.scope.title')}</legend>
            {scope ? (
              <p data-hint="meraki-scope-now">
                {scope.networks.length > 0
                  ? t('meraki.scope.limitedNetworks', { name: scope.organizationName, networks: scope.networks.map((n) => n.name).join(', ') })
                  : t('meraki.scope.limitedAll', { name: scope.organizationName })}
              </p>
            ) : (
              <p className="cv-notice" data-hint="meraki-scope-none">{t('meraki.scope.none')}</p>
            )}
            {offer === 'ask' && (
              <div className="cv-meraki-row" data-region="meraki-scope-ask">
                <span>{t('meraki.scope.ask', { name: chosenName })}</span>
                <button type="button" data-action="meraki-scope-yes" disabled={scopeBusy} onClick={() => void setProjectScope(organizationId, [])}>
                  {t('meraki.scope.limit')}
                </button>
                <button type="button" data-action="meraki-scope-not-now" onClick={() => setDeclined(new Set([...declined, organizationId]))}>
                  {t('meraki.scope.notNow')}
                </button>
              </div>
            )}
            {offer === 'change' && (
              <div className="cv-meraki-row">
                <button type="button" data-action="meraki-scope-change" disabled={scopeBusy} onClick={() => void setProjectScope(organizationId, [])}>
                  {t('meraki.scope.change', { name: chosenName })}
                </button>
                <span className="cv-help">{t('meraki.scope.outside', { name: scope?.organizationName ?? '' })}</span>
              </div>
            )}
            {offer === 'networks' && networks.length > 0 && (
              <div data-region="meraki-scope-networks">
                <p className="cv-help">{t('meraki.scope.networksHint')}</p>
                {networks.map((n) => (
                  <label key={n.id} className="cv-check">
                    <input type="checkbox" data-field={`meraki-scope-network-${n.id}`} checked={ticks.includes(n.id)} onChange={() => setTicks(toggled(ticks, n.id))} />
                    {n.name}
                  </label>
                ))}
                <button type="button" data-action="meraki-scope-save-networks" disabled={scopeBusy} onClick={() => void setProjectScope(organizationId, ticks)}>
                  {t('meraki.scope.saveNetworks')}
                </button>
              </div>
            )}
            {scope && (
              <button type="button" data-action="meraki-scope-clear" disabled={scopeBusy} onClick={() => void clearProjectScope()}>
                {t('meraki.scope.clear')}
              </button>
            )}
            <p className="cv-help">{t('meraki.scope.hint')}</p>
          </fieldset>

          {organizationId && (
            <>
              <div className="cv-meraki-row">
                <button
                  type="button"
                  onClick={() => void runDiscover()}
                  disabled={busy !== '' || networks.length === 0}
                >
                  {busy === 'discover' ? t('meraki.discoverRunning') : t('meraki.discover')}
                </button>
                <span className="cv-help">{t('meraki.discoverHint')}</span>
              </div>

              <div className="cv-meraki-row">
                <button
                  type="button"
                  onClick={() => void runBackup()}
                  disabled={busy !== '' || networks.length === 0}
                >
                  {busy === 'backup' ? t('meraki.backupRunning') : t('meraki.backup')}
                </button>
                <span className="cv-help">{t('meraki.backupHint')}</span>
              </div>

              <div className="cv-meraki-row">
                <label>
                  {t('meraki.profile')}
                  <select value={profileId} onChange={(e) => setProfileId(e.target.value)} disabled={busy !== ''}>
                    {profiles.map((p) => (
                      <option key={p.id} value={p.id}>
                        {p.label}
                      </option>
                    ))}
                  </select>
                </label>
                <button type="button" onClick={() => void runHealth()} disabled={busy !== '' || !networkId}>
                  {busy === 'health' ? t('meraki.healthRunning') : t('meraki.health')}
                </button>
              </div>
              {profile && <p className="cv-help">{profile.summary}</p>}
              <p className="cv-help">{t('meraki.healthHint')}</p>
            </>
          )}
        </>
      )}

      {error && <p className="cv-error" role="alert">{error}</p>}
      {note && <p className="cv-saved-note">{note}</p>}
      {report && <MerakiReportView report={report} />}
      <p className="cv-help">{t('meraki.unverified')}</p>
    </section>
  );
}
