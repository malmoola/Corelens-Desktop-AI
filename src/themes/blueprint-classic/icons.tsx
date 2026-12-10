/**
 * Blueprint Classic's device art: flat front panels and discs, drawn here.
 *
 * Original shapes per device class, as every glyph in the app is: no vendor's
 * artwork is traced or shipped. Each drawing fills the extent its device
 * type's ordinary glyph has on the 24-grid (`glyphExtents.json`), so a link
 * ends on the drawing in this theme exactly where it ends in the other, and
 * the link layout does not need to know which theme is showing.
 *
 * Strokes are one pixel at any zoom (`non-scaling-stroke`) and the panels are
 * drawn with crisp edges. Colours come from the theme's tokens through
 * `ink`: CSS variables on the canvas, their values in an exported file.
 */
import type { JSX } from 'react';

import { glyphExtent, type Extent } from '../../lib/glyphExtents';
import { CLOUD_PATH } from '../../lib/linkLayout';
import { ICONS } from '../../components/icons';
import type { DeviceType } from '../../types/domain';
import { CANVAS_INK, type BlueprintInk, type BlueprintKind } from '../blueprint-classic';

type Art = (b: Extent, ink: BlueprintInk) => JSX.Element;

const line = { vectorEffect: 'non-scaling-stroke', strokeWidth: 1 } as const;

/** A row of `n` port squares across `w` from `x`, at `y`, each `s` square. */
function ports(x: number, y: number, w: number, n: number, s: number, fill: string, stroke?: string): JSX.Element[] {
  const gap = (w - n * s) / (n + 1);
  return Array.from({ length: n }, (_, i) => (
    <rect key={`${x}-${y}-${i}`} x={x + gap + i * (s + gap)} y={y} width={s} height={s} style={{ fill, stroke: stroke ?? 'none', ...line }} />
  ));
}

/** A faceplate: the panel, with its ears. */
function panel(b: Extent, ink: BlueprintInk, fill = ink('canvas')): JSX.Element {
  return <rect x={b.x} y={b.y} width={b.w} height={b.h} style={{ fill, stroke: ink('text'), ...line }} />;
}

const firewall: Art = (b, ink) => {
  // A brick band over a row of ports: a firewall as every drawing has it,
  // on a rack faceplate.
  const band = { x: b.x + 1.2, y: b.y + 1.2, w: b.w - 2.4, h: b.h * 0.5 };
  const rows = 3;
  const rh = band.h / rows;
  const mortar: JSX.Element[] = [];
  for (let r = 1; r < rows; r++) {
    mortar.push(<line key={`h${r}`} x1={band.x} x2={band.x + band.w} y1={band.y + r * rh} y2={band.y + r * rh} style={{ stroke: ink('canvas'), ...line }} />);
  }
  for (let r = 0; r < rows; r++) {
    const off = r % 2 === 0 ? 0 : band.w / 8;
    for (let c = 1; c < 4; c++) {
      const x = band.x + off + (c * band.w) / 4;
      if (x >= band.x + band.w) continue;
      mortar.push(<line key={`v${r}-${c}`} x1={x} x2={x} y1={band.y + r * rh} y2={band.y + (r + 1) * rh} style={{ stroke: ink('canvas'), ...line }} />);
    }
  }
  const s = Math.min(2, b.h * 0.14);
  return (
    <g shapeRendering="crispEdges">
      {panel(b, ink)}
      <rect x={band.x} y={band.y} width={band.w} height={band.h} style={{ fill: ink('linkUntrust'), stroke: 'none' }} />
      {mortar}
      {ports(b.x + 1.2, b.y + b.h * 0.72, b.w - 2.4, 6, s, ink('canvas'), ink('text'))}
    </g>
  );
};

const server: Art = (b, ink) => {
  // Two units of drive bays and a power light.
  const unitH = b.h / 2;
  const bays = (y: number) =>
    Array.from({ length: 4 }, (_, i) => {
      const bw = (b.w - 6) / 4;
      return <rect key={`${y}-${i}`} x={b.x + 4.5 + i * bw} y={y + unitH * 0.25} width={bw - 0.8} height={unitH * 0.5} style={{ fill: ink('grid'), stroke: ink('text'), ...line }} />;
    });
  return (
    <g shapeRendering="crispEdges">
      {panel(b, ink)}
      <line x1={b.x} x2={b.x + b.w} y1={b.y + unitH} y2={b.y + unitH} style={{ stroke: ink('text'), ...line }} />
      {bays(b.y)}
      {bays(b.y + unitH)}
      <rect x={b.x + 1.4} y={b.y + unitH * 0.4} width={1.4} height={1.4} style={{ fill: ink('linkTrust') }} />
      <rect x={b.x + 1.4} y={b.y + unitH * 1.4} width={1.4} height={1.4} style={{ fill: ink('linkTrust') }} />
    </g>
  );
};

/** A 1U switch bar across the extent: `dark` for a spine, light for a leaf. */
function bar(dark: boolean): Art {
  return (b, ink) => {
    const s = Math.min(1.8, b.h * 0.3);
    const n = Math.max(6, Math.floor(b.w / 2.6));
    return (
      <g shapeRendering="crispEdges">
        {panel(b, ink, dark ? ink('core') : ink('canvas'))}
        {ports(b.x + 2.5, b.y + (b.h - s) / 2, b.w - 3.5, n, s, dark ? ink('canvas') : ink('text'))}
        <rect x={b.x + 0.9} y={b.y + (b.h - s) / 2} width={1} height={s} style={{ fill: dark ? ink('canvas') : ink('router') }} />
      </g>
    );
  };
}

const switchArt: Art = (b, ink) => {
  // A plain access switch: two rows of ports and a blue uplink block.
  const s = Math.min(1.7, b.h * 0.2);
  const n = Math.max(6, Math.floor(b.w / 2.4));
  return (
    <g shapeRendering="crispEdges">
      {panel(b, ink)}
      {ports(b.x + 1.5, b.y + b.h * 0.25, b.w - 6, n, s, ink('textMuted'))}
      {ports(b.x + 1.5, b.y + b.h * 0.6, b.w - 6, n, s, ink('textMuted'))}
      <rect x={b.x + b.w - 4} y={b.y + b.h * 0.25} width={3} height={b.h * 0.5} style={{ fill: ink('router'), stroke: ink('text'), ...line }} />
    </g>
  );
};

/** Four arrows out from the centre of a box, in the canvas colour. */
function arrows(cx: number, cy: number, r: number, ink: BlueprintInk): JSX.Element {
  const a = r * 0.85;
  const h = r * 0.3;
  const d = [
    `M${cx} ${cy - a}L${cx} ${cy + a}`, `M${cx - a} ${cy}L${cx + a} ${cy}`,
    `M${cx - h} ${cy - a + h}L${cx} ${cy - a}L${cx + h} ${cy - a + h}`,
    `M${cx - h} ${cy + a - h}L${cx} ${cy + a}L${cx + h} ${cy + a - h}`,
    `M${cx - a + h} ${cy - h}L${cx - a} ${cy}L${cx - a + h} ${cy + h}`,
    `M${cx + a - h} ${cy - h}L${cx + a} ${cy}L${cx + a - h} ${cy + h}`,
  ].join('');
  return <path d={d} style={{ fill: 'none', stroke: ink('canvas'), strokeLinecap: 'square', vectorEffect: 'non-scaling-stroke', strokeWidth: 1.5 }} />;
}

const router: Art = (b, ink) => {
  const cx = b.x + b.w / 2;
  const cy = b.y + b.h / 2;
  const r = Math.min(b.w, b.h) / 2;
  return (
    <g shapeRendering="geometricPrecision">
      <circle cx={cx} cy={cy} r={r} style={{ fill: ink('router'), stroke: ink('text'), ...line }} />
      {arrows(cx, cy, r * 0.62, ink)}
    </g>
  );
};

const l3core: Art = (b, ink) => {
  // A blue block on a red one behind it: a core pair's glyph.
  const o = Math.min(2, b.w * 0.1);
  const front = { x: b.x, y: b.y + o, w: b.w - o, h: b.h - o };
  return (
    <g shapeRendering="crispEdges">
      <rect x={b.x + o} y={b.y} width={b.w - o} height={b.h - o} style={{ fill: ink('linkUntrust'), stroke: ink('text'), ...line }} />
      <rect x={front.x} y={front.y} width={front.w} height={front.h} style={{ fill: ink('core'), stroke: ink('text'), ...line }} />
      {arrows(front.x + front.w / 2, front.y + front.h / 2, Math.min(front.w, front.h) * 0.36, ink)}
    </g>
  );
};

const bladeChassis: Art = (b, ink) => {
  const top = b.h * 0.16;
  const n = 6;
  const bw = (b.w - 2) / n;
  return (
    <g shapeRendering="crispEdges">
      {panel(b, ink)}
      <rect x={b.x} y={b.y} width={b.w} height={top} style={{ fill: ink('core'), stroke: ink('text'), ...line }} />
      {Array.from({ length: n }, (_, i) => (
        <rect key={i} x={b.x + 1 + i * bw + 0.3} y={b.y + top + 1} width={bw - 0.6} height={b.h - top - 2} style={{ fill: ink('grid'), stroke: ink('text'), ...line }} />
      ))}
    </g>
  );
};

const storage: Art = (b, ink) => {
  const rows = 3;
  const rh = (b.h - 2) / rows;
  return (
    <g shapeRendering="crispEdges">
      {panel(b, ink)}
      {Array.from({ length: rows }, (_, r) => (
        <g key={r}>
          <rect x={b.x + 1} y={b.y + 1 + r * rh + 0.3} width={b.w - 2} height={rh - 0.6} style={{ fill: ink('grid'), stroke: ink('text'), ...line }} />
          {ports(b.x + 1, b.y + 1 + r * rh + rh * 0.35, b.w - 6, 5, Math.min(1.4, rh * 0.3), ink('textMuted'))}
          <rect x={b.x + b.w - 3} y={b.y + 1 + r * rh + rh * 0.38} width={1.2} height={1.2} style={{ fill: ink('linkTrust') }} />
        </g>
      ))}
    </g>
  );
};

const cloud: Art = (b, ink) => (
  // The cloud path is drawn in a 200 by 100 box; stretched to the extent.
  <g transform={`translate(${b.x} ${b.y}) scale(${b.w / 200} ${b.h / 100})`} shapeRendering="geometricPrecision">
    <path d={CLOUD_PATH} style={{ fill: ink('cloudFill'), stroke: ink('cloudStroke'), vectorEffect: 'non-scaling-stroke', strokeWidth: 1.5 }} />
  </g>
);

export const BLUEPRINT_ART: Readonly<Record<BlueprintKind, Art>> = {
  firewall,
  router,
  l3core,
  spine: bar(true),
  leaf: bar(false),
  server,
  bladeChassis,
  storage,
  switch: switchArt,
  cloud,
};

/**
 * A device in the theme. A kind with art of its own draws it in its type's
 * extent; a type without one keeps its ordinary glyph, in the theme's ink.
 * A stack, a chassis pair or an HA pair is drawn twice, one behind the other.
 */
export function BlueprintGlyph({
  kind,
  type,
  stacked = false,
  ink = CANVAS_INK,
  className,
}: {
  kind: BlueprintKind | null;
  type: DeviceType;
  stacked?: boolean;
  ink?: BlueprintInk;
  className?: string;
}) {
  if (!kind) {
    const Icon = ICONS[type] ?? ICONS.generic;
    return <Icon className={className} style={{ color: ink('text') }} />;
  }
  const b = glyphExtent(type);
  const art = BLUEPRINT_ART[kind];
  if (!stacked) {
    return (
      <svg viewBox="0 0 24 24" className={className} aria-hidden data-bp-kind={kind}>
        {art(b, ink)}
      </svg>
    );
  }
  // The pair: the same art at 85 %, once behind and up to the right.
  const s = 0.85;
  const back = { x: b.x + b.w * (1 - s), y: b.y, w: b.w * s, h: b.h * s };
  const front = { x: b.x, y: b.y + b.h * (1 - s), w: b.w * s, h: b.h * s };
  return (
    <svg viewBox="0 0 24 24" className={className} aria-hidden data-bp-kind={kind} data-stacked="">
      {art(back, ink)}
      {art(front, ink)}
    </svg>
  );
}
