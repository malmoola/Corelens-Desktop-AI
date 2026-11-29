/**
 * Bringing a Visio drawing in as a topology.
 *
 * The drawing is read in Rust; this shows what came out and lets the operator
 * decide before anything lands on the canvas. A preview rather than a straight
 * import, for the same reason the crawl reports its findings instead of
 * folding them in silently: an import that quietly gets a device name or an
 * address wrong is worse than one that says what it is unsure about.
 *
 * And a preview you can only accept or reject is not much of a decision. A
 * drawing is a picture, so some of what is read out of one will be wrong no
 * matter how carefully it is read — a device the drawing never named, a link
 * whose ends were worked out from where the line was drawn. Everything here is
 * therefore editable before it is added: rename a device, correct an address,
 * change a type, fix which devices a link joins, drop what does not belong,
 * add what the drawing left out. What lands on the canvas is what is on
 * screen, not what the file said.
 *
 * What the drawing does not say, this still does not invent. A device with no
 * caption arrives named after its Visio master; a link whose ports were never
 * labelled arrives without ports.
 */
import { useMemo, useState } from 'react';

import { ipc, isDesktop, type ImportedDevice, type ImportedPage, type VisioImport } from '../lib/ipc';
import { useStore } from '../state/store';
import { uid } from '../lib/id';
import { newProbe } from '../lib/probes';
import { makeDeviceNode } from './Canvas';
import type { DeviceNodeData, DeviceType } from '../types/domain';
import type { TopoEdge } from '../state/store';
import { linkStyleDefaults } from '../lib/linkDefaults';
import { activePage } from '../lib/pages';
import { importedAddresses, importedLinkData, shapeProperty } from '../lib/visioImportModel';
import { placeDrawing } from '../lib/visioLayout';
import { t } from '../i18n';

/** A device as it stands in the preview, after any correction. */
interface DraftDevice {
  id: string;
  label: string;
  /** The address checks are aimed at, and the one the preview lets you edit. */
  address: string;
  /** Anything else the caption carried. Kept as addresses rather than flattened
   *  into the notes, which is where an address goes to be forgotten. */
  extraAddresses: string[];
  deviceType: string;
  model: string;
  properties: Record<string, string>;
  x: number;
  y: number;
  width: number;
  height: number;
  labelStyle?: ImportedDevice['labelStyle'];
}

interface DraftLink {
  id: string;
  source: string;
  target: string;
  sourcePort: string;
  targetPort: string;
  /** What the drawing wrote on the connector. */
  label: string;
  color: string;
  glued: boolean;
  waypoints: [number, number][];
}

interface DraftPage {
  name: string;
  devices: DraftDevice[];
  links: DraftLink[];
}

/** The device types offered in the preview, in the order the palette uses. */
const TYPES: DeviceType[] = [
  'router',
  'core-switch',
  'distribution-switch',
  'access-switch',
  'l3-switch',
  'l2-switch',
  'firewall',
  'waf',
  'load-balancer',
  'wireless-controller',
  'access-point',
  'server',
  'vm-host',
  'blade-chassis',
  'storage',
  'patch-panel',
  'internet',
  'mpls-cloud',
  'endpoint',
  'ip-phone',
  'printer',
  'camera',
  'generic',
];

function toDraft(pages: ImportedPage[]): DraftPage[] {
  return pages.map((p) => ({
    name: p.name,
    devices: p.devices.map((d) => ({
      id: d.id,
      label: d.label,
      // One address is what a check needs; the rest come too, as addresses.
      address: d.addresses[0] ?? '',
      extraAddresses: d.addresses.slice(1),
      deviceType: d.deviceType || 'generic',
      model: d.model,
      properties: d.properties,
      x: d.x,
      y: d.y,
      width: d.width,
      height: d.height,
      labelStyle: d.labelStyle,
    })),
    links: p.links.map((l, i) => ({
      id: `${p.name}-${i}`,
      source: l.source,
      target: l.target,
      sourcePort: l.sourcePort,
      targetPort: l.targetPort,
      label: l.label ?? '',
      color: l.color,
      glued: l.glued,
      waypoints: l.waypoints ?? [],
    })),
  }));
}

/** `onImported` is told once the drawing is on the diagram — the Import
 *  dialog closes then, since the status line says what came in. */
export function VisioImportPanel({ onImported }: { onImported?: () => void } = {}) {
  const doc = useStore((s) => s.doc);
  const meta = useStore((s) => s.meta);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const [warnings, setWarnings] = useState<string[]>([]);
  const [draft, setDraft] = useState<DraftPage[] | null>(null);
  const [file, setFile] = useState<string>('');
  const [withProbes, setWithProbes] = useState(true);
  const [showLinks, setShowLinks] = useState(false);

  const pick = async () => {
    setProblem(null);
    try {
      const path = await ipc.pickVisioFile();
      if (!path) return;
      setBusy(true);
      setFile(path.split(/[\\/]/).pop() ?? path);
      // A draw.io drawing reads into the same preview.
      const out: VisioImport = /\.(drawio|xml)$/i.test(path) ? await ipc.importDrawio(path) : await ipc.importVisio(path);
      setDraft(toDraft(out.pages));
      setWarnings(out.warnings);
    } catch (err) {
      setDraft(null);
      setProblem(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  /** Applies a change to one page of the draft. */
  const editPage = (index: number, patch: (p: DraftPage) => DraftPage) =>
    setDraft((d) => (d ? d.map((p, i) => (i === index ? patch(p) : p)) : d));

  const editDevice = (page: number, id: string, patch: Partial<DraftDevice>) =>
    editPage(page, (p) => ({
      ...p,
      devices: p.devices.map((d) => (d.id === id ? { ...d, ...patch } : d)),
    }));

  const dropDevice = (page: number, id: string) =>
    editPage(page, (p) => ({
      ...p,
      devices: p.devices.filter((d) => d.id !== id),
      // A link to a device that is no longer coming has nowhere to land.
      links: p.links.filter((l) => l.source !== id && l.target !== id),
    }));

  const addDevice = (page: number) =>
    editPage(page, (p) => {
      // Placed to the right of everything the drawing had, so a device added
      // by hand is visible rather than hidden under the diagram.
      const right = p.devices.reduce((max, d) => Math.max(max, d.x), 0);
      const y = p.devices.reduce((max, d) => Math.max(max, d.y), 0);
      return {
        ...p,
        devices: [
          ...p.devices,
          {
            id: `added-${uid()}`,
            label: 'New device',
            address: '',
            extraAddresses: [],
            deviceType: 'generic',
            model: '',
            properties: {},
            x: right + 1.5,
            y,
            width: 0,
            height: 0,
          },
        ],
      };
    });

  const editLink = (page: number, id: string, patch: Partial<DraftLink>) =>
    editPage(page, (p) => ({
      ...p,
      links: p.links.map((l) => (l.id === id ? { ...l, ...patch } : l)),
    }));

  const dropLink = (page: number, id: string) =>
    editPage(page, (p) => ({ ...p, links: p.links.filter((l) => l.id !== id) }));

  /** Draws the preview onto the canvas, one Corelens page per Visio page. */
  const add = () => {
    if (!draft) return;
    let devices = 0;
    let links = 0;

    draft.forEach((page, pageIndex) => {
      // The first page goes onto whatever is open; the rest get their own, so
      // an 18-page drawing does not land on top of itself.
      if (pageIndex > 0) useStore.getState().addPage(page.name || `Page ${pageIndex + 1}`);

      const { placed, point } = placeDrawing(
        page.devices.map((d) => ({
          id: d.id,
          label: d.label,
          addresses: [],
          deviceType: d.deviceType,
          model: d.model,
          properties: {},
          x: d.x,
          y: d.y,
          width: d.width,
          height: d.height,
        })),
      );
      const idToNode = new Map<string, string>();

      for (const d of page.devices) {
        const at = placed.get(d.id);
        const node = makeDeviceNode(
          (d.deviceType || 'generic') as DeviceType,
          at?.x ?? 0,
          at?.y ?? 0,
        );
        if (at) {
          node.width = at.width;
          node.height = at.height;
        }
        const data = node.data as DeviceNodeData;
        data.label = d.label;
        if (d.model) data.model = d.model;
        // The name set the way the drawing set it — points to pixels.
        const ls = d.labelStyle;
        if (ls) {
          data.labelStyle = {
            ...(ls.bold ? { bold: true } : {}),
            ...(ls.italic ? { italic: true } : {}),
            ...(ls.size ? { size: Math.round((ls.size * 4) / 3) } : {}),
            ...(ls.color ? { color: ls.color } : {}),
            ...(ls.align === 'left' || ls.align === 'center' || ls.align === 'right' ? { align: ls.align } : {}),
          };
        }
        data.addresses = importedAddresses([d.address, ...d.extraAddresses].filter(Boolean));
        // Shape Data the drawing carried — vendor, part number, room. Kept as
        // notes rather than dropped, since it is the operator's own data.
        const props = Object.entries(d.properties ?? {});
        if (props.length) {
          data.notes = props.map(([k, v]) => `${k}: ${v}`).join('\n');
          // The fields Visio's own network stencils carry, under any of the
          // spellings a drawing uses for them. An inventory somebody already
          // typed into a diagram should not have to be typed again.
          const vendor = shapeProperty(d.properties, 'Manufacturer', 'Vendor', 'Make');
          if (vendor) data.vendor = vendor;
          const room = shapeProperty(d.properties, 'Room', 'Rack', 'Location');
          if (room) data.rack = room;
          const model = shapeProperty(d.properties, 'Product Number', 'Part Number', 'Model');
          if (model) data.model = model;
          const serial = shapeProperty(d.properties, 'Serial Number', 'Serial', 'Serial No');
          if (serial) data.serial = serial;
          const asset = shapeProperty(d.properties, 'Asset Number', 'Asset Tag', 'Asset ID');
          if (asset) data.assetTag = asset;
        }
        useStore.getState().addNode(node);
        idToNode.set(d.id, node.id);
        devices += 1;

        if (withProbes && meta && d.address) {
          useStore.getState().upsertProbe(newProbe('node', node.id, meta.id, d.address, 'Imported'));
        }
      }

      for (const l of page.links) {
        const a = idToNode.get(l.source);
        const b = idToNode.get(l.target);
        if (!a || !b) continue;
        // Imported links take this diagram's own link style, with the two
        // departures `importedLinkData` explains.
        const style = linkStyleDefaults(activePage(doc).canvas.linkStyle);
        const data = importedLinkData(style, { ...l, waypoints: l.waypoints.map(([x, y]) => point(x, y)) });
        useStore.getState().addEdge({ id: uid(), source: a, target: b, data } as TopoEdge);
        links += 1;
      }
    });

    useStore.getState().setStatusMessage(
      `Imported ${t('plural.device', { count: devices })} and ${t('plural.link', { count: links })} from ${file}`,
    );
    setDraft(null);
    setWarnings([]);
    onImported?.();
  };

  const totals = useMemo(() => {
    if (!draft) return null;
    const devices = draft.reduce((n, p) => n + p.devices.length, 0);
    return {
      devices,
      links: draft.reduce((n, p) => n + p.links.length, 0),
      named: draft.reduce(
        (n, p) => n + p.devices.filter((d) => d.label && d.label !== d.model).length,
        0,
      ),
      addressed: draft.reduce((n, p) => n + p.devices.filter((d) => d.address).length, 0),
      ported: draft.reduce(
        (n, p) => n + p.links.filter((l) => l.sourcePort || l.targetPort).length,
        0,
      ),
      inferred: draft.reduce((n, p) => n + p.links.filter((l) => !l.glued).length, 0),
    };
  }, [draft]);

  return (
    <div className="cv-import">
      <div className="cv-row cv-row-tight">
        <button type="button" className="cv-btn" disabled={!isDesktop || busy} onClick={pick}>
          {busy ? 'Reading…' : isDesktop ? 'Choose a drawing' : 'Desktop app only'}
        </button>
        {draft && (
          <>
            <button type="button" className="cv-btn is-primary" onClick={add}>
              {t('visioImportPanel.addToDiagram')}
            </button>
            <button type="button" className="cv-btn" onClick={() => setDraft(null)}>
              Discard
            </button>
          </>
        )}
      </div>

      <p className="cv-field-hint">
        Reads devices, links, addresses, port labels, line colours, routed bends and label formatting out of a Visio (.vsdx) or draw.io (.drawio) drawing, every page. Correct anything that came out wrong below — nothing is added until you say so.
      </p>

      {problem && <p className="cv-warn">{problem}</p>}

      {draft && totals && (
        <>
          <label className="cv-check">
            <input
              type="checkbox"
              checked={withProbes}
              onChange={(e) => setWithProbes(e.target.checked)}
            />
            {t('visioImportPanel.alsoCreateACheck')}
          </label>

          <p className="cv-field-hint">
            {file}: {totals.devices} devices, {totals.links} links across {t('plural.page', { count: draft.length })} — {totals.named} named, {totals.addressed} with an
            address, {totals.ported} with a port.
          </p>

          {totals.inferred > 0 && (
            <p className="cv-warn">
              {totals.inferred} of {totals.links} links were not glued to their shapes in the
              drawing, so which devices they join was worked out from where the line was drawn.
              Those are worth checking — everything else the drawing stated outright.
            </p>
          )}

          {warnings.map((w) => (
            <p className="cv-warn" key={w}>
              {w}
            </p>
          ))}

          {draft.map((p, pageIndex) => (
            <div key={p.name}>
              {draft.length > 1 && <h4 className="cv-palette-sub">{p.name}</h4>}
              <table className="cv-table cv-import-table">
                <thead>
                  <tr>
                    <th>{t('visioImportPanel.device')}</th>
                    <th>{t('visioImportPanel.type')}</th>
                    <th>{t('visioImportPanel.address')}</th>
                    <th>{t('visioImportPanel.fromTheDrawing')}</th>
                    <th />
                  </tr>
                </thead>
                <tbody>
                  {p.devices.map((d) => (
                    <tr key={d.id}>
                      <td>
                        <input
                          className="cv-input"
                          value={d.label}
                          spellCheck={false}
                          aria-label={`Name of ${d.label}`}
                          onChange={(e) => editDevice(pageIndex, d.id, { label: e.target.value })}
                        />
                      </td>
                      <td>
                        <select
                          className="cv-input"
                          value={d.deviceType}
                          aria-label={`Type of ${d.label}`}
                          onChange={(e) =>
                            editDevice(pageIndex, d.id, { deviceType: e.target.value })
                          }
                        >
                          {TYPES.map((t) => (
                            <option key={t} value={t}>
                              {t}
                            </option>
                          ))}
                        </select>
                      </td>
                      <td>
                        <input
                          className="cv-input cv-mono"
                          value={d.address}
                          spellCheck={false}
                          placeholder="—"
                          aria-label={`Address of ${d.label}`}
                          onChange={(e) => editDevice(pageIndex, d.id, { address: e.target.value })}
                        />
                      </td>
                      <td className="cv-muted">{d.model}</td>
                      <td>
                        <button
                          type="button"
                          className="cv-btn is-danger"
                          aria-label={`Leave out ${d.label}`}
                          onClick={() => dropDevice(pageIndex, d.id)}
                        >
                          Remove
                        </button>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>

              <div className="cv-row cv-row-tight">
                <button type="button" className="cv-btn" onClick={() => addDevice(pageIndex)}>
                  {t('visioImportPanel.addADevice')}
                </button>
                <button
                  type="button"
                  className="cv-btn"
                  onClick={() => setShowLinks((s) => !s)}
                  aria-expanded={showLinks}
                >
                  {showLinks ? 'Hide' : 'Show'} the {p.links.length} links
                </button>
              </div>

              {showLinks && (
                <table className="cv-table cv-import-table">
                  <thead>
                    <tr>
                      <th>{t('visioImportPanel.from')}</th>
                      <th>{t('visioImportPanel.port')}</th>
                      <th>To</th>
                      <th>{t('visioImportPanel.port')}</th>
                      <th>{t('visioImportPanel.label')}</th>
                      <th>{t('visioImportPanel.colour')}</th>
                      <th />
                    </tr>
                  </thead>
                  <tbody>
                    {p.links.map((l) => (
                      <tr key={l.id} className={l.glued ? undefined : 'cv-row-inferred'}>
                        <td>
                          <select
                            className="cv-input"
                            value={l.source}
                            aria-label={t('visioImportPanel.fromDevice')}
                            onChange={(e) =>
                              editLink(pageIndex, l.id, { source: e.target.value })
                            }
                          >
                            {p.devices.map((d) => (
                              <option key={d.id} value={d.id}>
                                {d.label}
                              </option>
                            ))}
                          </select>
                        </td>
                        <td>
                          <input
                            className="cv-input cv-mono"
                            value={l.sourcePort}
                            spellCheck={false}
                            placeholder="—"
                            aria-label={t('visioImportPanel.fromPort')}
                            onChange={(e) =>
                              editLink(pageIndex, l.id, { sourcePort: e.target.value })
                            }
                          />
                        </td>
                        <td>
                          <select
                            className="cv-input"
                            value={l.target}
                            aria-label={t('visioImportPanel.toDevice')}
                            onChange={(e) =>
                              editLink(pageIndex, l.id, { target: e.target.value })
                            }
                          >
                            {p.devices.map((d) => (
                              <option key={d.id} value={d.id}>
                                {d.label}
                              </option>
                            ))}
                          </select>
                        </td>
                        <td>
                          <input
                            className="cv-input cv-mono"
                            value={l.targetPort}
                            spellCheck={false}
                            placeholder="—"
                            aria-label={t('visioImportPanel.toPort')}
                            onChange={(e) =>
                              editLink(pageIndex, l.id, { targetPort: e.target.value })
                            }
                          />
                        </td>
                        <td>
                          {/* What the drawing wrote on the connector, which
                              becomes the link's label; with nothing here the
                              two ports are written along the line. */}
                          <input
                            className="cv-input"
                            value={l.label}
                            placeholder="—"
                            aria-label={t('visioImportPanel.linkLabel')}
                            onChange={(e) => editLink(pageIndex, l.id, { label: e.target.value })}
                          />
                        </td>
                        <td>
                          <input
                            type="color"
                            className="cv-import-colour"
                            value={l.color || '#7d8590'}
                            aria-label={t('visioImportPanel.lineColour')}
                            onChange={(e) => editLink(pageIndex, l.id, { color: e.target.value })}
                          />
                        </td>
                        <td>
                          <button
                            type="button"
                            className="cv-btn is-danger"
                            aria-label={t('visioImportPanel.leaveOutThisLink')}
                            onClick={() => dropLink(pageIndex, l.id)}
                          >
                            Remove
                          </button>
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              )}
            </div>
          ))}
        </>
      )}
    </div>
  );
}
