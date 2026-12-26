/**
 * The diagram's legend: what the links on a page are drawn as, and only
 * what is there.
 *
 * In the standard theme a link's colour says what its ports were found to
 * be made of, once the devices have been asked about the drawn links; in
 * Blueprint Classic it says the link's role (what it joins), with a bolt on
 * a carrier circuit and the alarm colour on a link that is down. Either way
 * the legend lists the entries the page uses, with how many, so a drawing
 * with no firewall says nothing about untrust. The canvas and the export
 * both read this, so they cannot say different things.
 */
import { t, type MessageKey } from '../i18n';
import type { TopoEdge, TopoNode } from '../state/store';
import type { DeviceNodeData, HealthStatus, LinkData, LinkMedia } from '../types/domain';
import {
  BLUEPRINT_THEME,
  LINK_ROLES,
  blueprintKind,
  chosenRole,
  isWanLink,
  linkRole,
  type CanvasTheme,
  type LinkEnd,
  type LinkRole,
} from '../themes/blueprint-classic';
import { drawnLegend, drawnMark } from './drawnLinks';
import { isLogicalLink } from './linkStyle';

export type DrawnMark = LinkMedia | 'management' | 'unmet';

export type LegendEntry =
  | { kind: 'role'; key: LinkRole; count: number }
  | { kind: 'wan'; key: 'wan'; count: number }
  | { kind: 'down'; key: 'down'; count: number }
  | { kind: 'mark'; key: DrawnMark; count: number };

export interface LegendOptions {
  theme?: CanvasTheme;
  /** A link's health, for Blueprint Classic's "down". */
  linkStatus?: (id: string) => HealthStatus;
  /** Management links are on the page and not drawn. */
  hideManagement?: boolean;
  /** Logical links are on the page and not drawn. */
  hideLogical?: boolean;
}

const ROLE_LABEL: Record<LinkRole, MessageKey> = {
  fabric: 'blueprint.role.fabric',
  access: 'blueprint.role.access',
  untrust: 'blueprint.role.untrust',
  trust: 'blueprint.role.trust',
  boundary: 'blueprint.role.boundary',
};

/** What an entry is called, as the legend writes it. */
export function legendLabel(e: LegendEntry): string {
  if (e.kind === 'role') return t(ROLE_LABEL[e.key]);
  if (e.kind === 'wan') return t('blueprint.wan');
  if (e.kind === 'down') return t('blueprint.down');
  return t(`drawn.legend.${e.key}` as MessageKey);
}

/** The legend's entries for a page, in a fixed order: roles, the carrier
 *  bolt, down, then what links were found to be made of. */
export function diagramLegend(nodes: readonly TopoNode[], edges: readonly TopoEdge[], opts: LegendOptions = {}): LegendEntry[] {
  if (opts.theme !== BLUEPRINT_THEME) {
    return drawnLegend(edges).map(({ key, count }) => ({ kind: 'mark', key, count }));
  }
  const byId = new Map(nodes.map((n) => [n.id, n]));
  const end = (id: string): LinkEnd => {
    const n = byId.get(id);
    const d = n?.type === 'device' ? (n.data as DeviceNodeData) : null;
    return d ? { kind: blueprintKind(d.deviceType, d.role, d.label), deviceType: d.deviceType } : { kind: null, deviceType: '' };
  };
  const roles: Record<LinkRole, number> = { fabric: 0, access: 0, untrust: 0, trust: 0, boundary: 0 };
  let wan = 0;
  let down = 0;
  let unmet = 0;
  for (const e of edges) {
    const data = (e.data ?? {}) as LinkData;
    if (data.kind === 'leader') continue;
    if (opts.hideManagement && data.linkKind === 'management') continue;
    if (opts.hideLogical && isLogicalLink(data)) continue;
    const a = end(e.source);
    const b = end(e.target);
    if (data.drawingRole === 'wan' || isWanLink(data, a, b)) wan += 1;
    // Drawn as the theme draws it: down in the alarm colour whatever its
    // role; a drawn link no device reports in its own colour; a colour
    // chosen by hand, unless a role was chosen too, as it was chosen.
    if (opts.linkStatus?.(e.id) === 'down') {
      down += 1;
      continue;
    }
    const chosen = chosenRole(data);
    if (!chosen && drawnMark(data) === 'unmet') {
      unmet += 1;
      continue;
    }
    if (!chosen && data.colorMode === 'fixed' && data.color) continue;
    roles[chosen ?? linkRole(a, b)] += 1;
  }
  // A section is outlined as a boundary.
  roles.boundary += nodes.filter((n) => n.type === 'device' && (n.data as DeviceNodeData).deviceType === 'zone').length;

  const out: LegendEntry[] = LINK_ROLES.filter((r) => roles[r] > 0).map((key) => ({ kind: 'role', key, count: roles[key] }));
  if (wan) out.push({ kind: 'wan', key: 'wan', count: wan });
  if (down) out.push({ kind: 'down', key: 'down', count: down });
  if (unmet) out.push({ kind: 'mark', key: 'unmet', count: unmet });
  return out;
}
