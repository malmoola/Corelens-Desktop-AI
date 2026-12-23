import { useEffect, useMemo, useState } from 'react';

import { monitoredNodes } from '../state/chromeSelectors';
import { useStore } from '../state/store';
import { parsePortList, sweepCsv } from '../lib/sweepCsv';
import { saveExport, slug } from '../lib/exports';
import { t } from '../i18n';
import { ipc, isDesktop, type CredentialSummary, type LocalNetworks, type SweepHit } from '../lib/ipc';
import {
  newSweepTable, sweepHits, sweepProgress, sweepRunning, sweepSeen, sweepSnmpNote, sweepSummary, sweepTable, updateSweepTable,
  startSweepRun, watchSweepRuns,
} from '../lib/sweepRun';
import { useKept } from '../lib/keptState';
import { makeDeviceNode } from './Canvas';
import { SubnetList } from './SubnetList';
import type { DeviceNodeData } from '../types/domain';
import { uid } from '../lib/id';
import { newProbe } from '../lib/probes';
import { activePage } from '../lib/pages';
import { findDrawnNode, glyphFor } from '../lib/topology';
import {
  gatewayGuess, KnownIndex, LOGIN_PORTS, machineSubnets, seedsFromHits, snmpSummary, snmpTargets, sweepPatch, sweptFacts, sweptMaker, withSnmp,
} from '../lib/sweepKnown';

import { EmptyState } from './EmptyState';
/** `macFromGateway`: the MAC was read from the gateway's ARP table,
 *  not from this machine's. */

/** Where a name came from, in words, for the column's tooltip. A `.local`
 *  name from mDNS and a PTR record from the network's own DNS are not the
 *  same claim, and an operator chasing a wrong name needs to know which. */
function nameSourceLabel(source: SweepHit['nameSource']): string {
  if (source === 'dns') return 'From a reverse DNS (PTR) record';
  if (source === 'llmnr') return 'The host answered over LLMNR';
  if (source === 'netBios') return 'The host answered over NetBIOS';
  if (source === 'mdns') return 'The host answered over mDNS';
  if (source === 'certificate') return 'Read from the certificate on its web interface';
  return 'Named, but the source was not recorded';
}

/**
 * Find what is actually on a subnet, then choose what to draw.
 *
 * Results stream in as hosts answer rather than arriving as one list at the
 * end: a /24 takes the better part of a minute, and a blank panel for that long
 * reads as a hang. Nothing reaches the canvas until the user picks it — a sweep
 * of a busy subnet finds printers and laptops nobody wants on a diagram.
 */
export function DiscoverPanel() {
  // What every page's devices are and say: the same list while a click, a
  // drop or a move on the canvas changes none of that.
  const drawn = useStore(monitoredNodes);
  const meta = useStore((s) => s.meta);
  const [subnets, setSubnets] = useState<string[]>(['192.168.1.0/24']);
  const [timeoutMs, setTimeoutMs] = useState(1000);
  const [concurrency, setConcurrency] = useState(64);
  // On by default: a sweep that reports an address and nothing else is the
  // thing this is about. Off is for a network where a port scan
  // would be noticed, which is a real situation and the operator's call.
  const [identify, setIdentify] = useState(true);
  const [scanPorts, setScanPorts] = useState(true);
  // The operator's own port list; empty means the common eighteen.
  const [portList, setPortList] = useState('');
  const exportFolder = useStore((s) => s.settings.exportFolder);
  const [problem, setProblem] = useState<string | null>(null);
  // What a sweep is doing and what answered are kept outside the panel
  // (lib/sweepRun): they are still here after another tab was shown.
  const [hits, setHits] = useKept(sweepHits);
  const [progress] = useKept(sweepProgress);
  const [running] = useKept(sweepRunning);
  const [summary, setSummary] = useKept(sweepSummary);
  // The optional gateway ARP read. Off until a saved SNMP credential
  // is picked and the button pressed; the sweep itself takes no credentials.
  const [snmpCreds, setSnmpCreds] = useState<CredentialSummary[]>([]);
  const [vaultOpen, setVaultOpen] = useState(false);
  const [gatewayCred, setGatewayCred] = useState('');
  const [gatewayTyped, setGatewayTyped] = useState<string | null>(null);
  const [gatewayBusy, setGatewayBusy] = useState(false);
  const [gatewayNote, setGatewayNote] = useState<string | null>(null);
  // The other optional step with the same credential: the ticked hosts
  // asked over SNMP what they are. It runs as a job, so whether one is
  // running, how far it is and its Stop come from the job list, which
  // outlives the panel; the note is kept with the rows.
  const [snmpAsking, setSnmpAsking] = useState(false);
  const [snmpNote, setSnmpNote] = useKept(sweepSnmpNote);
  const snmpJob = useStore((s) => s.jobs.find((j) => j.kind === 'sweep-identify'));
  const snmpBusy = snmpAsking || !!snmpJob;
  // One listener that outlives the panel: a sweep goes on while another
  // tab is shown, and what answered meanwhile is here on return.
  useEffect(() => {
    void watchSweepRuns();
  }, []);

  const start = async () => {
    setGatewayNote(null);
    try {
      // A new table, the sweep noted as running, and its listener first.
      await startSweepRun(subnets, { timeoutMs, concurrency, identify, scanPorts, ports: parsePortList(portList) });
    } catch (err) {
      setProblem(err instanceof Error ? err.message : String(err));
    }
  };

  const stop = () => void ipc.cancelSweep();

  /** A scan somebody already ran, read into the same rows. */
  const openNmap = async (file: File) => {
    setProblem(null);
    try {
      const r = await ipc.readNmapXml(await file.text());
      sweepSeen.set(new Set(r.hosts.map((h) => h.ip)));
      newSweepTable();
      setGatewayNote(null);
      setHits(r.hosts.map((h) => ({ ...h, picked: true })));
      setSummary(`${t('plural.host', { count: r.hosts.length })} up in ${file.name}${r.scanned ? ` (of ${r.scanned} scanned)` : ''}`);
    } catch (err) {
      setProblem(err instanceof Error ? err.message : String(err));
    }
  };

  const picked = useMemo(() => hits.filter((h) => h.picked), [hits]);

  // The subnets this machine is on, offered as a one-press fill for the
  // list. Read from this machine; nothing is sent until Sweep is pressed.
  const [localNets, setLocalNets] = useState<LocalNetworks | null>(null);
  useEffect(() => {
    let gone = false;
    void ipc.localNetworks().then((n) => { if (!gone) setLocalNets(n); }).catch(() => undefined);
    return () => { gone = true; };
  }, []);
  const ownSubnets = machineSubnets(localNets);

  useEffect(() => {
    void ipc.vaultStatus().then((v) => setVaultOpen(v.unlocked)).catch(() => setVaultOpen(false));
    void ipc
      .listCredentials()
      .then((all) => setSnmpCreds(all.filter((c) => c.kind === 'snmp')))
      .catch(() => setSnmpCreds([]));
  }, []);

  const gateway = gatewayTyped ?? gatewayGuess(subnets[0] ?? '');

  /** Reads the gateway's ARP table and gives MACs to hosts this machine's
   *  own table could not — anything behind a router. A MAC the sweep already
   *  had is never replaced. */
  const readGatewayArp = () => {
    setGatewayBusy(true);
    setGatewayNote(null);
    setProblem(null);
    // The answer belongs to the rows as they are now, not to a table a later
    // sweep or another project has put in their place.
    const table = sweepTable.get();
    void ipc
      .readGatewayArp(gateway, gatewayCred)
      .then((entries) => {
        const byIp = new Map(entries.map((e) => [e.ip, e]));
        const filled = sweepHits.get().filter((h) => !h.mac && byIp.has(h.ip)).length;
        const ours = updateSweepTable(table, (prev) =>
          prev.map((h) => {
            const e = byIp.get(h.ip);
            if (!e || h.mac) return h;
            return { ...h, mac: e.mac, vendor: h.vendor ?? e.vendor, macFromGateway: gateway };
          }),
        );
        if (!ours) return;
        setGatewayNote(
          `Read ${t('plural.entry', { count: entries.length })} from ${gateway}'s ARP table; ` +
            `filled ${t('plural.macAddress', { count: filled })} this machine could not see.`,
        );
      })
      .catch((err: unknown) => setProblem(err instanceof Error ? err.message : String(err)))
      .finally(() => setGatewayBusy(false));
  };

  /** Asks the ticked hosts over SNMP what they are, with the chosen saved
   *  credential, and attaches what each said to its row. */
  const snmpHosts = useMemo(() => snmpTargets(hits), [hits]);
  const identifySnmp = () => {
    if (!gatewayCred || !snmpHosts.length) return;
    setSnmpAsking(true);
    setSnmpNote(null);
    setProblem(null);
    const asked = snmpHosts.length;
    const table = sweepTable.get();
    void ipc
      .identifySweepHosts(snmpHosts, gatewayCred)
      .then((r) => {
        if (!updateSweepTable(table, (prev) => withSnmp(prev, r.identified))) return;
        setSnmpNote(snmpSummary(asked, r));
      })
      .catch((err: unknown) => setProblem(err instanceof Error ? err.message : String(err)))
      .finally(() => setSnmpAsking(false));
  };

  // What the diagram — and so any crawl that drew it — already knows
  // about each host. Every page, because a crawl may have drawn a site on a
  // page other than the one being looked at.
  // Each row is looked up once while the diagram stays the same: rows
  // arrive throughout a sweep, and the whole table was searched again for
  // every one of them.
  const [knownIndex] = useState(() => new KnownIndex());
  const known = useMemo(() => knownIndex.lookup(drawn, () => drawn, hits), [knownIndex, hits, drawn]);

  // The ticked hosts a crawl could log in to, handed to Discover devices
  // as its seeds. Nothing is dialled here; the person still picks the login
  // and presses Collect there.
  const loginSeeds = useMemo(() => seedsFromHits(hits), [hits]);
  // Whether a seed is there only because it answered SNMP, which changes
  // what the hand-over says it is handing over.
  const snmpSeeds = useMemo(
    () => hits.some((h) => h.picked && h.snmp && !h.ports.some((p) => LOGIN_PORTS.includes(p.port))),
    [hits],
  );
  const handToDiscover = () => {
    if (!loginSeeds.length) return;
    const store = useStore.getState();
    store.requestSeed(loginSeeds.join(', '));
    store.requestPanelTab('crawl');
    store.setStatusMessage(t('sweep.handedOver', { count: loginSeeds.length }));
  };

  /** Drops the ticked addresses onto the canvas as generic devices, laid out
   *  in a grid clear of whatever is already there. */
  const addPicked = () => {
    if (!picked.length) return;
    const existing = activePage(useStore.getState().doc).nodes;
    const bottom = existing.reduce((m, n) => Math.max(m, n.position.y + 120), 0);
    // Placed below whatever is already drawn, so a sweep never lands on top
    // of an existing diagram.
    const origin = { x: 80, y: bottom + 80 };

    // The sweep used to add every ticked row without looking at the
    // page, so sweeping twice — or sweeping after a crawl — drew the whole
    // network again in a fresh block beside itself. It now asks the same
    // question the crawl asks: is this already here?
    let updated = 0;
    let placed = 0;
    picked.forEach((h, i) => {
      const already = findDrawnNode(existing, { mac: h.mac, address: h.ip, name: h.hostname });
      if (already) {
        // Keep the node, and with it wherever it was dragged to. The label is
        // left alone because a name someone corrected by hand should survive
        // a re-scan. And what a crawl recorded survives too — the
        // sweep adds the ports it proved and fills gaps, but no longer writes
        // "Ping sweep" over "SSH login" or its own weaker name over the one
        // the device gave.
        const current = existing.find((n) => n.id === already)?.data as Partial<DeviceNodeData> | undefined;
        useStore.getState().updateNodeData(already, sweepPatch(current ?? {}, h) as DeviceNodeData);
        updated += 1;
        return;
      }
      // What the sweep learned, and what the host said over SNMP where it
      // was asked; the class SNMP gave decides how it is drawn.
      const facts = sweptFacts(h);
      const node = makeDeviceNode(facts.klass ? glyphFor(facts.klass, undefined) : 'generic',
        origin.x + (placed % 6) * 220, origin.y + Math.floor(placed / 6) * 130);
      placed += 1;
      void i;
      const data = node.data as DeviceNodeData;
      // The name where reverse DNS knew one, the address where it did
      // not. Twenty devices all labelled `10.10.10.24` is exactly the naming
      // work the sweep was supposed to have saved. The address is kept either
      // way, because that is what the probe checks.
      data.label = facts.name ?? h.ip;
      if (facts.name) data.hostname = facts.name;
      // The manufacturer is already a field on a device, and the sweep now
      // knows it — so a discovered box arrives saying who made it
      // instead of waiting to be told.
      if (facts.vendor) data.vendor = facts.vendor;
      if (facts.model) data.model = facts.model;
      // The MAC is what lets a later crawl recognise this host as the
      // thing a switch reports on a port, instead of drawing it a second time
      // and leaving this box floating. Without it the two halves of discovery
      // have nothing in common to match on.
      if (h.mac) data.mac = h.mac;
      // The serial its certificate or ENTITY-MIB carries — the one field an
      // RMA is raised against.
      if (facts.serial) data.serial = facts.serial;
      // Everything the sweep proved, on the device rather than only
      // in the results table — the ports it answers on, and who said so.
      if (h.ports.length) data.openPorts = h.ports.map((p) => `${p.port}/${p.service}`).join(', ');
      data.discoveredVia = 'Ping sweep';
      data.addresses = [{ id: uid(), label: 'Discovered', address: h.ip, isPrimary: true }];
      useStore.getState().addNode(node);
      // The sweep just proved this address answers ICMP. Drawing it as an
      // object nothing ever checks would throw that away and leave the
      // operator adding twenty probes by hand.
      if (meta) useStore.getState().upsertProbe(newProbe('node', node.id, meta.id, h.ip, 'Discovered'));
    });
    // Says what actually happened. "Added 20" when twelve were already drawn
    // is how the duplication went unnoticed for as long as it did.
    const parts = [];
    if (placed) parts.push(`Added ${t('plural.device', { count: placed })}`);
    if (updated) parts.push(`updated ${updated} already on the diagram`);
    useStore.getState().setStatusMessage(parts.length ? parts.join(', ') : 'Everything picked was already drawn');
    setHits((prev) => prev.map((h) => ({ ...h, picked: false })));
  };

  const toggle = (ip: string) =>
    setHits((prev) => prev.map((h) => (h.ip === ip ? { ...h, picked: !h.picked } : h)));
  const setAll = (picked: boolean) => setHits((prev) => prev.map((h) => ({ ...h, picked })));

  if (!isDesktop) {
    return (
      <EmptyState icon="find" title={t('empty.discover.desktopTitle')} line={t('empty.sweep.desktopLine')} desktopOnly />
    );
  }

  const pct = progress && progress.total > 0 ? Math.round((progress.done / progress.total) * 100) : 0;

  return (
    <div className="cv-discover">
      <SubnetList label="Subnets" subnets={subnets} onChange={setSubnets}
        disabled={running} showCounts />

      <div className="cv-discover-form">
        <label className="cv-field cv-field-narrow">
          <span>Timeout</span>
          <select
            className="cv-input"
            value={timeoutMs}
            onChange={(e) => setTimeoutMs(Number(e.target.value))}
            disabled={running}
          >
            <option value={500}>0.5 s</option>
            <option value={1000}>1 s</option>
            <option value={2000}>2 s</option>
            <option value={4000}>4 s</option>
          </select>
        </label>
        <label className="cv-field cv-field-narrow">
          <span>At once</span>
          <select
            className="cv-input"
            value={concurrency}
            onChange={(e) => setConcurrency(Number(e.target.value))}
            disabled={running}
          >
            <option value={16}>16</option>
            <option value={64}>64</option>
            <option value={128}>128</option>
            <option value={256}>256</option>
          </select>
        </label>
        <label className="cv-check" title="Ask each host that answers for its name over NetBIOS and mDNS, and read its MAC from this machine's ARP table">
          <input
            type="checkbox"
            checked={identify}
            onChange={(e) => setIdentify(e.target.checked)}
            disabled={running}
          />
          <span>Identify</span>
        </label>
        <label className="cv-check" title="Try the common TCP ports on each host that answers. The noisiest thing a sweep does.">
          <input
            type="checkbox"
            checked={scanPorts}
            onChange={(e) => setScanPorts(e.target.checked)}
            disabled={running || !identify}
          />
          <span>Ports</span>
        </label>
        {/* Which ports, where the common list is not the question. */}
        <label className="cv-field cv-field-narrow" title={t('sweep.portsHint')}>
          <span>{t('sweep.portList')}</span>
          <input className="cv-input cv-mono" value={portList} disabled={running || !identify || !scanPorts}
            onChange={(e) => setPortList(e.target.value)} />
        </label>
        {ownSubnets.length > 0 && (
          <button type="button" className="cv-btn cv-btn-small cv-sweep-own-subnets" disabled={running}
            title={t('sweep.machineSubnetsHint', {
              list: (localNets?.interfaces ?? []).filter((i) => ownSubnets.includes(i.subnet.trim()))
                .map((i) => t(i.defaultRoute ? 'sweep.defaultRoute' : 'sweep.onInterface', { subnet: i.subnet, name: i.name })).join('; '),
            })}
            onClick={() => setSubnets(ownSubnets)}>
            {t('sweep.machineSubnets')}
          </button>
        )}
        {running ? (
          <button type="button" className="cv-btn cv-btn-stop" onClick={stop}>
            Stop
          </button>
        ) : (
          <button type="button" className="cv-btn cv-btn-start" onClick={() => void start()}
            disabled={!subnets.length}>
            Sweep
          </button>
        )}
        {!running && (
          <label className="cv-btn" title="A scan saved with nmap -oX, from this machine or any other">
            Open Nmap XML…
            <input type="file" accept=".xml,text/xml,application/xml" hidden aria-label="Open an Nmap XML report"
              onChange={(e) => {
                const file = e.target.files?.[0];
                e.target.value = '';
                if (file) void openNmap(file);
              }} />
          </label>
        )}

        {hits.length > 0 && (
          <span className="cv-discover-actions">
            {/* The table as a file, the way the crawl's tables export. */}
            <button type="button" className="cv-btn cv-btn-small"
              onClick={() => void saveExport(`${slug(useStore.getState().meta?.name ?? 'sweep')}-sweep.csv`, sweepCsv(hits), 'text/csv', exportFolder)
                .then((path) => { if (path) useStore.getState().setStatusMessage(t('sweep.exported', { path })); })
                .catch((e: unknown) => setProblem(e instanceof Error ? e.message : String(e)))}>
              {t('sweep.exportCsv')}
            </button>
            <button type="button" className="cv-btn cv-btn-small" onClick={() => setAll(true)}>
              Select all
            </button>
            <button type="button" className="cv-btn cv-btn-small" onClick={() => setAll(false)}>
              Select none
            </button>
            <button
              type="button"
              className="cv-btn cv-btn-small cv-btn-start"
              onClick={addPicked}
              disabled={!picked.length}
            >
              Add {picked.length} to diagram
            </button>
            <button type="button" className="cv-btn cv-btn-small cv-sweep-to-discover" title={t('sweep.toDiscoverHint')}
              onClick={handToDiscover} disabled={!loginSeeds.length}>
              {loginSeeds.length
                ? t(snmpSeeds ? 'sweep.toDiscoverAny' : 'sweep.toDiscover', { count: loginSeeds.length })
                : t('sweep.toDiscoverNone')}
            </button>
          </span>
        )}
      </div>

      <p className="cv-discover-status">
        {problem ? (
          <span className="cv-discover-problem">{problem}</span>
        ) : running && progress ? (
          <>
            Scanning {progress.done} of {progress.total} · {pct}% · {hits.length} found
          </>
        ) : summary ? (
          summary
        ) : subnets.length ? (
          'Only addresses that answer ICMP appear — a device with ping disabled stays invisible.'
        ) : (
          'Enter a subnet in CIDR notation.'
        )}
      </p>

      {running && (
        <div className="cv-progress" role="progressbar" aria-valuenow={pct} aria-valuemin={0} aria-valuemax={100}>
          <div className="cv-progress-fill" style={{ width: `${pct}%` }} />
        </div>
      )}

      {hits.length > 0 && !running && (
        <div className="cv-gateway-arp">
          <h4 className="cv-backup-head">{t('sweep.snmpHeading')}</h4>
          {!vaultOpen || snmpCreds.length === 0 ? (
            <p className="cv-help">
              This machine only knows MAC addresses on its own segment. To fill them in for routed
              hosts, save an SNMP credential in the vault and unlock it; the gateway's ARP table
              can then be read here.
            </p>
          ) : (
            <div className="cv-discover-form">
              <label className="cv-field cv-field-narrow">
                <span>SNMP credential</span>
                <select className="cv-input" value={gatewayCred} disabled={gatewayBusy}
                  onChange={(e) => setGatewayCred(e.target.value)}>
                  <option value="">Choose one</option>
                  {snmpCreds.map((c) => (
                    <option key={c.id} value={c.id}>{c.label}</option>
                  ))}
                </select>
              </label>
              <label className="cv-field cv-field-narrow">
                <span>Gateway</span>
                <input className="cv-input cv-mono" value={gateway} disabled={gatewayBusy}
                  onChange={(e) => setGatewayTyped(e.target.value)} />
              </label>
              <button type="button" className="cv-btn cv-btn-small" onClick={readGatewayArp}
                disabled={gatewayBusy || !gatewayCred || !gateway}>
                {gatewayBusy ? 'Reading…' : "Read gateway's ARP table"}
              </button>
              <button type="button" className="cv-btn cv-btn-small cv-sweep-snmp-identify" onClick={identifySnmp}
                title={t('sweep.snmpIdentifyHint')}
                disabled={snmpBusy || !gatewayCred || !snmpHosts.length}>
                {snmpBusy
                  ? (snmpJob?.total ? t('sweep.snmpBusyCount', { done: snmpJob.done, total: snmpJob.total }) : t('sweep.snmpBusy'))
                  : snmpHosts.length ? t('sweep.snmpIdentify', { count: snmpHosts.length }) : t('sweep.snmpIdentifyNone')}
              </button>
              {snmpJob && (
                <button type="button" className="cv-btn cv-btn-small cv-sweep-snmp-stop" title={t('sweep.snmpStopHint')}
                  disabled={snmpJob.state !== 'running'}
                  onClick={() => void ipc.cancelJob(snmpJob.id).catch(() => false)}>
                  {t('sweep.snmpStop')}
                </button>
              )}
            </div>
          )}
          {gatewayNote && <p className="cv-help">{gatewayNote}</p>}
          {snmpNote && <p className="cv-help cv-sweep-snmp-note">{snmpNote}</p>}
        </div>
      )}

      {hits.length > 0 && (
        <>
          <table className="cv-table cv-discover-table">
            <thead>
              <tr>
                <th />
                <th>Address</th>
                <th>Name</th>
                <th>MAC address</th>
                <th>Manufacturer</th>
                <th>Model</th>
                <th>Switch port</th>
                <th>Open ports</th>
                <th>Round trip</th>
              </tr>
            </thead>
            <tbody>
              {hits.map((h) => {
                const k = known.get(h.ip);
                const via = k?.discoveredVia ? `, found by ${k.discoveredVia}` : '';
                // The network's name first; else the one the host gave
                // over SNMP, said to be from there.
                const ownName = h.hostname ?? h.snmp?.name ?? null;
                const ownSource = h.hostname ? nameSourceLabel(h.nameSource) : t('sweep.snmpName');
                // Who made it, or that its MAC is a virtual router's.
                const maker = sweptMaker(h);
                return (
                <tr key={h.ip}>
                  <td>
                    <input
                      type="checkbox"
                      checked={h.picked}
                      onChange={() => toggle(h.ip)}
                      aria-label={`Include ${h.hostname ?? h.ip}`}
                    />
                  </td>
                  <td className="cv-mono">{h.ip}</td>
                  {/* Reverse DNS, where the address has a PTR record.
                      An em dash rather than the address again: repeating it
                      would read as a name and is what the backend deliberately
                      refuses to send. */}
                  {/* Where the network gave no name, the diagram may
                      have one a crawl learned — shown, and said to be from
                      the diagram, never passed off as the sweep's own. */}
                  <td className="cv-mono" title={
                    ownName
                      ? `${ownSource}${k ? ` — on the diagram as ${k.label}${via}` : ''}`
                      : k
                        ? `Named from the diagram — ${k.label}${via}`
                        : 'Nothing on the network could name this address'
                  }>
                    {ownName ?? (k ? k.label : <span className="cv-muted">—</span>)}
                    {ownName && k && k.label !== ownName && (
                      <span className="cv-known-as"> · on diagram as {k.label}</span>
                    )}
                  </td>
                  {/* Only ever present for a host on this segment: ARP does
                      not cross a router, so a routed sweep shows a dash
                      rather than the gateway's address. */}
                  <td className="cv-mono" title={
                    h.macFromGateway
                      ? `From ${h.macFromGateway}'s ARP table`
                      : h.mac
                        ? undefined
                        : 'Not on this segment, so there is no ARP entry'
                  }>
                    {h.mac ?? <span className="cv-muted">—</span>}
                  </td>
                  <td data-maker={maker?.from} title={
                    maker?.from === 'virtual'
                      ? t('sweep.virtualRouterMac')
                      : maker?.from === 'mac'
                        ? undefined
                        : maker?.from === 'snmp'
                          ? t('sweep.snmpVendor')
                          : h.mac ? 'That prefix is not in the IEEE registry' : undefined
                  }>
                    {maker?.text ?? <span className="cv-muted">—</span>}
                  </td>
                  {/* What a crawl learned, read off the diagram. */}
                  {/* The crawl's model first; else the product the host's own
                      certificate names, said to be from there. */}
                  <td title={
                    k?.model
                      ? (k.serial ? `Serial ${k.serial}${k.osVersion ? ` · ${k.osVersion}` : ''}` : undefined)
                      : h.snmp?.model
                        ? (h.snmp.serial ? t('sweep.snmpModelSerial', { serial: h.snmp.serial }) : t('sweep.snmpModel'))
                        : h.product || h.serial
                          ? `From the certificate on its web interface${h.serial ? ` — serial ${h.serial}` : ''}`
                          : undefined
                  }>
                    {k?.model ?? h.snmp?.model ?? h.product ?? <span className="cv-muted">—</span>}
                  </td>
                  <td className="cv-mono">{k?.switchPort ?? <span className="cv-muted">—</span>}</td>
                  <td className="cv-mono cv-discover-ports">
                    {h.ports.length === 0 ? (
                      <span className="cv-muted">—</span>
                    ) : (
                      h.ports.map((p) => (
                        <span key={p.port} className="cv-port-chip" title={
                          // On a web port, what the page said about
                          // its software — reported, never used as a name.
                          `${p.port} — usually ${p.service}` +
                          ((p.port === 80 || p.port === 8080) && (h.webServer || h.webTitle)
                            ? ` · ${[h.webServer && `Server: ${h.webServer}`, h.webTitle && `Page: ${h.webTitle}`]
                                .filter(Boolean)
                                .join(' · ')}`
                            : '')
                        }>
                          {p.port}
                        </span>
                      ))
                    )}
                  </td>
                  <td className="cv-mono">{h.rttMs === null ? '—' : `${h.rttMs.toFixed(h.rttMs < 1 ? 2 : 1)} ms`}</td>
                </tr>
                );
              })}
            </tbody>
          </table>
        </>
      )}
    </div>
  );
}
