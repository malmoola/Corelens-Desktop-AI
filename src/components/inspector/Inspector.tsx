import { useEffect, useMemo, useRef, useState } from 'react';
import { DEFAULTS, chipInk, deviceColor, statusMark } from '../../theme';

import { foldsNow, useRuntimeSlowly, useStore, type InspectorTab, type TopoNode } from '../../state/store';
import { DevicePorts } from './DevicePorts';
import { WindowsTransport } from './WindowsTransport';
import { openSsh, openSshMany, openWindows, sshTheseLabel } from '../sshActions';
import { deviceContext, devicesContext } from '../../lib/aiChat';
import { devicesAmong, diagnoseNames } from '../../lib/selectionActions';
import { isDesktop } from '../../lib/ipc';
import { selectionLacksAddress, selectionTargets } from '../../lib/backupTargets';
import { baselineSummary, baselineVerdicts, judgeBaselinesNow, verdictsFor } from '../../lib/baselines';
import { useKept } from '../../lib/keptState';
import { lastSaidOf } from '../../lib/projectSummary';
import { countsSaid, useLastChecks } from '../useLastChecks';
import { useTimes } from '../useTimes';
import { InventorySection } from './InventorySection';
import { whySays } from '../../lib/evidence';
import { pluggedInto } from '../../lib/pluggedInto';
import { foldedAmong } from '../../lib/folds';
import { incompleteNote } from '../../lib/incomplete';
import { defaultPort, portForKind } from '../../lib/probePort';
// The catalogue's `t`, aliased: this file already has a `t` of its own.
import { t as tr } from '../../i18n';
import { PROJECT_NAME_MAX } from '../../lib/nameLimits';
import { ProbeHistory } from './ProbeHistory';
import { AttachmentsSection, NeighboursSection } from './DeviceRelations';
import { PortView } from './PortView';
import { CommentsSection } from './CommentsSection';
import { probeFromTemplate, templateFromProbe } from '../../lib/probeTemplates';
import { CredentialOverride } from '../CredentialOverride';
import { SavedCredentialSelect } from '../CredentialPicker';
import { portNames } from '../../lib/shapeCatalog';
import { MAX_TEXT_SIZE, MIN_TEXT_SIZE, TEXT_FONTS, isStyled, isTextFont, safeSize, type TextAlign, type TextFont, type TextStyle } from '../../lib/textStyle';
import { CABLES, CABLE_TYPES, isCableType } from '../../lib/cables';
import { DRAWING_ROLES } from '../../themes/blueprint-classic';
import { BOUNDARIES, BOUNDARY_KINDS, boundaryIdProblem, isBoundaryKind } from '../../lib/boundaries';
import { uid } from '../../lib/id';
import { serialCount } from '../../lib/serials';
import { newProbe } from '../../lib/probes';
import { spanOf } from '../../lib/dtg';
import { formatTime, isLocalFormat, zoneLabel } from '../../lib/timeFormat';
import { DEVICE_LABEL } from '../icons';
import { drawnSaidText } from '../drawnSaid';
import { STATUS_COLOR } from '../edges/LiveEdge';
import { decidingProbe, describeRule, linkStatus } from '../../health/evaluate';
import { missedInWords, resultOf } from '../../lib/probeWords';
import { describeSelection, shared, withTag, withoutTag, type ResizeOp, type TextPatch } from '../../lib/bulkEdit';
import type { Shared } from '../../lib/bulkEdit';
import { buildTimeline, shortDuration, totals } from '../../lib/statusHistory';
import { capsFor, kindOf } from '../../lib/linkStyle';
import { layersOf, toggleOn, type Layer } from '../../lib/layers';
import { activePage, allEdges, pageEdgeById, pageNodeById } from '../../lib/pages';
import { isContainer, isShape } from '../../lib/deviceKind';
import { deviceCount, deviceHealthCounts, selectedEdgeIds, selectedNodeIds } from '../../state/chromeSelectors';
import type {
  DeviceNodeData,
  DeviceType,
  HealthStatus,
  LinkData,
  LinkHealthRuleType,
  NoteNodeData,
  Probe,
  ProbeKind,
} from '../../types/domain';
import {
  HEALTH_RULE_LABEL,
  PROBE_DEFAULTS,
  STATUS_GLYPH,
  STATUS_LABEL,
} from '../../types/domain';

import { ChromeIcon } from '../chromeIcons';
import { advisoryDeviceOf, checkAdvisories } from '../AdvisoryCheck';
import { openNeighbours } from '../NeighboursDialog';
const CAP_OPTIONS: [string, string][] = [
  ['none', 'Nothing'],
  ['arrow', 'Arrow'],
  ['open-arrow', 'Open arrow'],
  ['circle', 'Circle'],
  ['square', 'Square'],
  ['diamond', 'Diamond'],
];

function Field({
  label,
  children,
  hint,
}: {
  label: string;
  children: React.ReactNode;
  hint?: string;
}) {
  return (
    <label className="cv-field">
      <span className="cv-field-label">{label}</span>
      {children}
      {hint && <span className="cv-field-hint">{hint}</span>}
    </label>
  );
}

/** A colour override with a way back to automatic. `isSet` decides
 *  whether "Reset" shows — the swatch itself cannot tell a real override
 *  from the automatic colour it happens to match. */
function ColorField({
  label,
  value,
  isSet,
  hint,
  onChange,
  onReset,
}: {
  label: string;
  value: string;
  isSet: boolean;
  hint?: string;
  onChange: (value: string) => void;
  onReset: () => void;
}) {
  return (
    <Field label={label} hint={hint}>
      <div className="cv-row cv-row-tight">
        <input className="cv-color" type="color" value={value} onChange={(e) => onChange(e.target.value)} />
        {isSet && (
          <button type="button" className="cv-link" onClick={onReset}>
            Reset
          </button>
        )}
      </div>
    </Field>
  );
}

/**
 * A label's text style: bold and italic, size, colour, background and —
 * where a label has room to be aligned — alignment. Empty fields mean the
 * label's own defaults; clearing everything removes the style altogether.
 */
function TextStyleFields({
  title,
  value,
  onChange,
  allowAlign = false,
  defaultColor,
  defaultBackground,
}: {
  title: string;
  value: TextStyle | undefined;
  onChange: (next: TextStyle | undefined) => void;
  allowAlign?: boolean;
  defaultColor: string;
  defaultBackground: string;
}) {
  const t = value ?? {};
  // Closed unless the label already has a style: a link's inspector would
  // otherwise open with two rows of text controls above its own colour.
  const [open, setOpen] = useState(() => isStyled(value));
  const set = (patch: Partial<TextStyle>) => {
    const next: TextStyle = { ...t, ...patch };
    for (const k of Object.keys(next) as (keyof TextStyle)[]) {
      if (next[k] === undefined || next[k] === false || next[k] === '') delete next[k];
    }
    onChange(Object.keys(next).length ? next : undefined);
  };
  return (
    <details
      className="cv-text-style"
      open={open}
      onToggle={(e) => setOpen((e.currentTarget as HTMLDetailsElement).open)}
    >
      <summary className="cv-field-label">
        {title}
        {isStyled(value) ? ' · styled' : ''}
      </summary>
      {open && (
      <div role="group" aria-label={title}>
      <div className="cv-row cv-row-tight">
        <button
          type="button"
          className={`cv-btn cv-btn-small${t.bold ? ' is-active' : ''}`}
          aria-pressed={Boolean(t.bold)}
          title={tr('inspector.bold')}
          onClick={() => set({ bold: !t.bold })}
        >
          <b>B</b>
        </button>
        <button
          type="button"
          className={`cv-btn cv-btn-small${t.italic ? ' is-active' : ''}`}
          aria-pressed={Boolean(t.italic)}
          title={tr('inspector.italic')}
          onClick={() => set({ italic: !t.italic })}
        >
          <i>I</i>
        </button>
        <input
          className="cv-input cv-input-narrow"
          type="number"
          min={MIN_TEXT_SIZE}
          max={MAX_TEXT_SIZE}
          placeholder={tr('inspector.size')}
          aria-label={`${title} size`}
          value={t.size ?? ''}
          onChange={(e) => set({ size: e.target.value === '' ? undefined : safeSize(Number(e.target.value)) })}
        />
        {allowAlign && (
          <select
            className="cv-input"
            aria-label={`${title} alignment`}
            value={t.align ?? 'center'}
            onChange={(e) => set({ align: e.target.value === 'center' ? undefined : (e.target.value as TextAlign) })}
          >
            <option value="left">{tr('inspector.left')}</option>
            <option value="center">{tr('inspector.centre')}</option>
            <option value="right">{tr('inspector.right')}</option>
          </select>
        )}
      </div>
      <Field label={tr('bulk.font')}>
        <FontSelect label={`${title} ${tr('bulk.font').toLowerCase()}`} value={t.font} onChange={(font) => set({ font })} />
      </Field>
      <div className="cv-row">
        <ColorField
          label="Colour"
          value={t.color ?? defaultColor}
          isSet={Boolean(t.color)}
          onChange={(v) => set({ color: v })}
          onReset={() => set({ color: undefined })}
        />
        <ColorField
          label="Background"
          value={t.background ?? defaultBackground}
          isSet={Boolean(t.background)}
          onChange={(v) => set({ background: v })}
          onReset={() => set({ background: undefined })}
        />
      </div>
      </div>
      )}
    </details>
  );
}

/** The fixed list of faces, with the application's own first. */
function FontSelect({
  value,
  mixed = false,
  label,
  onChange,
}: {
  value: TextFont | undefined;
  mixed?: boolean;
  label: string;
  onChange: (font: TextFont | undefined) => void;
}) {
  return (
    <select
      className="cv-input"
      aria-label={label}
      value={mixed ? '__mixed' : (value ?? '')}
      onChange={(e) => onChange(isTextFont(e.target.value) ? e.target.value : undefined)}
    >
      {mixed && <option value="__mixed" disabled>{tr('inspector.mixed')}</option>}
      <option value="">{tr('bulk.default')}</option>
      {TEXT_FONTS.map((f) => (
        <option key={f} value={f}>{tr(`font.${f}`)}</option>
      ))}
    </select>
  );
}

/** A number for a whole selection, set when it is changed and left or Enter
 *  is pressed, so typing 120 is one change and not three. */
function BulkNumber({
  label,
  aria,
  shared: value,
  min,
  max,
  placeholder,
  onSet,
}: {
  label: string;
  aria: string;
  shared: Shared<number | undefined>;
  min: number;
  max: number;
  placeholder?: string;
  onSet: (v: number | null) => void;
}) {
  const current = value.kind === 'same' && value.value !== undefined ? String(value.value) : '';
  const [text, setText] = useState(current);
  // eslint-disable-next-line react-hooks/set-state-in-effect -- local state follows a prop or store value and is reset when it changes
  useEffect(() => setText(current), [current]);
  const commit = () => {
    const clean = text.trim();
    if (clean === current) return;
    if (clean === '') {
      if (value.kind === 'same' && value.value !== undefined) onSet(null);
      return;
    }
    const n = Number(clean);
    if (!Number.isFinite(n)) {
      setText(current);
      return;
    }
    onSet(Math.min(max, Math.max(min, n)));
  };
  return (
    <Field label={label} hint={value.kind === 'mixed' ? tr('bulk.mixedTyping') : undefined}>
      <input
        className="cv-input"
        type="number"
        min={min}
        max={max}
        aria-label={aria}
        value={text}
        placeholder={value.kind === 'mixed' ? tr('inspector.mixed') : (placeholder ?? '')}
        onChange={(e) => setText(e.target.value)}
        onBlur={commit}
        onKeyDown={(e) => {
          if (e.key === 'Enter') {
            e.preventDefault();
            commit();
          }
        }}
      />
    </Field>
  );
}

/**
 * Size, text and style for a whole selection of shapes, devices and notes
 * alike. Each control changes every selected shape in one step; a value the
 * selection disagrees on reads as mixed until one is chosen.
 */
function BulkShapeStyle({ chosen, sel }: { chosen: TopoNode[]; sel: ReturnType<typeof describeSelection> }) {
  const resize = useStore((s) => s.resizeNodes);
  const styleText = useStore((s) => s.styleNodesText);
  const pasteStyle = useStore((s) => s.pasteStyle);
  const copied = useStore((s) => s.copiedStyle);
  const status = useStore((s) => s.setStatusMessage);
  const [withSize, setWithSize] = useState(false);
  const ids = chosen.map((n) => n.id);
  const hasDevices = sel.devices.length > 0;

  const sized = (op: ResizeOp) => {
    const got = resize(ids, op);
    status(
      [
        got.changed > 0 ? tr('bulk.resized', { count: got.changed }) : tr('bulk.nothingResized'),
        got.skipped > 0 ? tr('bulk.lockedSkipped', { count: got.skipped }) : '',
      ].filter(Boolean).join(' '),
    );
  };
  const text = (patch: TextPatch) => styleText(ids, patch);
  const nameOf = (n: TopoNode) =>
    n.type === 'note'
      ? (n.data as NoteNodeData).title || ((n.data as NoteNodeData).body ?? '').split('\n')[0]?.slice(0, 40) || tr('inspector.note')
      : (n.data as DeviceNodeData).label || DEVICE_LABEL[(n.data as DeviceNodeData).deviceType];
  const NEUTRAL = '#64748b';

  return (
    <div className="cv-bulk-style" data-region="bulk-style">
      <h3 className="cv-field-label">{tr('bulk.size')}</h3>
      <div className="cv-row">
        <BulkNumber label={tr('bulk.width')} aria={tr('bulk.widthAll')} shared={sel.width} min={36} max={2000} onSet={(v) => v !== null && sized({ kind: 'set', width: v })} />
        <BulkNumber label={tr('bulk.height')} aria={tr('bulk.heightAll')} shared={sel.height} min={36} max={2000} onSet={(v) => v !== null && sized({ kind: 'set', height: v })} />
      </div>
      <div className="cv-row cv-row-tight">
        <button type="button" className="cv-btn cv-btn-small" onClick={() => sized({ kind: 'step', direction: -1 })}>
          {tr('bulk.smaller')}
        </button>
        <button type="button" className="cv-btn cv-btn-small" onClick={() => sized({ kind: 'step', direction: 1 })}>
          {tr('bulk.larger')}
        </button>
        <select
          className="cv-input"
          aria-label={tr('bulk.sameSizeAs')}
          value=""
          onChange={(e) => {
            const from = chosen.find((n) => n.id === e.target.value);
            if (from) sized({ kind: 'match', to: { width: from.width ?? from.measured?.width ?? 76, height: from.height ?? from.measured?.height ?? 76 } });
          }}
        >
          <option value="">{tr('bulk.sameSizeAsMenu')}</option>
          {chosen.map((n) => (
            <option key={n.id} value={n.id}>{nameOf(n)}</option>
          ))}
        </select>
      </div>
      <p className="cv-field-hint" data-region="bulk-size-hint">
        {tr('bulk.sizeHint')}
        {sel.lockedCount > 0 ? ` ${tr('bulk.lockedKept', { count: sel.lockedCount })}` : ''}
      </p>

      <h3 className="cv-field-label">{tr('bulk.text')} <span className="cv-field-hint">· {tr('bulk.textHint')}</span></h3>
      <div className="cv-row">
        <Field label={tr('bulk.font')} hint={sel.font.kind === 'mixed' ? tr('bulk.mixedChoosing') : undefined}>
          <FontSelect label={tr('bulk.fontAll')} value={sel.font.kind === 'same' ? sel.font.value : undefined} mixed={sel.font.kind === 'mixed'} onChange={(font) => text({ font: font ?? null })} />
        </Field>
        <BulkNumber
          label={tr('bulk.textSize')}
          aria={tr('bulk.textSizeAll')}
          shared={sel.textSize}
          min={MIN_TEXT_SIZE}
          max={MAX_TEXT_SIZE}
          placeholder={tr('bulk.default')}
          onSet={(v) => text({ size: v })}
        />
      </div>
      {hasDevices && (
        <div className="cv-row cv-row-tight">
          <button
            type="button"
            className={`cv-btn cv-btn-small${sel.bold.kind === 'same' && sel.bold.value ? ' is-active' : ''}`}
            aria-pressed={sel.bold.kind === 'mixed' ? 'mixed' : sel.bold.kind === 'same' && sel.bold.value}
            aria-label={tr('bulk.boldAll')}
            title={tr('inspector.bold')}
            onClick={() => text({ bold: !(sel.bold.kind === 'same' && sel.bold.value) })}
          >
            <b>B</b>
          </button>
          <button
            type="button"
            className={`cv-btn cv-btn-small${sel.italic.kind === 'same' && sel.italic.value ? ' is-active' : ''}`}
            aria-pressed={sel.italic.kind === 'mixed' ? 'mixed' : sel.italic.kind === 'same' && sel.italic.value}
            aria-label={tr('bulk.italicAll')}
            title={tr('inspector.italic')}
            onClick={() => text({ italic: !(sel.italic.kind === 'same' && sel.italic.value) })}
          >
            <i>I</i>
          </button>
          <select
            className="cv-input"
            aria-label={tr('bulk.alignAll')}
            value={sel.align.kind === 'same' ? sel.align.value : '__mixed'}
            onChange={(e) => text({ align: e.target.value as TextAlign })}
          >
            {sel.align.kind === 'mixed' && <option value="__mixed" disabled>{tr('inspector.mixed')}</option>}
            <option value="left">{tr('inspector.left')}</option>
            <option value="center">{tr('inspector.centre')}</option>
            <option value="right">{tr('inspector.right')}</option>
          </select>
        </div>
      )}
      <div className="cv-row">
        <ColorField
          label={tr('bulk.textColour')}
          value={sel.textColor.kind === 'same' && sel.textColor.value ? sel.textColor.value : NEUTRAL}
          isSet={sel.textColor.kind !== 'same' || !!sel.textColor.value}
          hint={sel.textColor.kind === 'mixed' ? tr('bulk.mixedChoosing') : undefined}
          onChange={(v) => text({ color: v })}
          onReset={() => text({ color: null })}
        />
        {hasDevices && (
          <ColorField
            label={tr('bulk.nameBackground')}
            value={sel.labelBackground.kind === 'same' && sel.labelBackground.value ? sel.labelBackground.value : NEUTRAL}
            isSet={sel.labelBackground.kind !== 'same' || !!sel.labelBackground.value}
            hint={sel.labelBackground.kind === 'mixed' ? tr('bulk.mixedChoosing') : undefined}
            onChange={(v) => text({ background: v })}
            onReset={() => text({ background: null })}
          />
        )}
      </div>

      <h3 className="cv-field-label">{tr('bulk.style')}</h3>
      <div className="cv-row cv-row-tight">
        <button
          type="button"
          className="cv-btn cv-btn-small"
          disabled={!copied}
          title={copied ? undefined : tr('bulk.styleNothing')}
          onClick={() => {
            const got = pasteStyle(ids, withSize);
            status(
              [
                got.changed > 0 ? tr('bulk.stylePasted', { count: got.changed }) : tr('bulk.styleUnchanged'),
                got.skipped > 0 ? tr('bulk.lockedSkipped', { count: got.skipped }) : '',
              ].filter(Boolean).join(' '),
            );
          }}
        >
          {tr('bulk.pasteStyle')}
        </button>
        <label className="cv-check">
          <input type="checkbox" checked={withSize} onChange={(e) => setWithSize(e.target.checked)} />
          {tr('bulk.includeSize')}
        </label>
      </div>
      <p className="cv-help">{tr('bulk.oneStep')}</p>
    </div>
  );
}

export function Inspector() {
  const selectedNodeId = useStore((s) => s.selectedNodeId);
  const selectedEdgeId = useStore((s) => s.selectedEdgeId);
  const meta = useStore((s) => s.meta);
  // Which devices and links are selected, by id: the same lists until the
  // selection changes. Read as the page's devices, the inspector was drawn
  // again from the top for every device moved and every letter typed.
  const many = useStore(selectedNodeIds);
  const manyLinks = useStore(selectedEdgeIds);

  if (!meta) return null;

  return (
    <aside className="cv-inspector" aria-label={tr('inspector.inspector')}>
      {many.length > 1 ? (
        <MultiInspector ids={[...many]} links={manyLinks.length} />
      ) : manyLinks.length > 1 && many.length === 0 ? (
        <MultiLinkInspector ids={[...manyLinks]} />
      ) : selectedNodeId ? (
        <>
          {/* One object's own fields, with links selected beside it: they
              are named, since what is done to the selection is done to them. */}
          {many.length === 1 && manyLinks.length > 0 && (
            <p className="cv-help cv-inspector-with" data-region="with-links">{tr('inspector.withLinks', { count: manyLinks.length })}</p>
          )}
          <NodeInspector nodeId={selectedNodeId} />
        </>
      ) : selectedEdgeId ? (
        <LinkInspector edgeId={selectedEdgeId} />
      ) : (
        <DiagramInspector />
      )}
    </aside>
  );
}

/** A text field for a whole selection. Shows the shared value, or
 *  says the selection is mixed; sets every device only when it is changed and
 *  left, or Enter is pressed. */
function BulkText({ label, shared: value, onSet }: { label: string; shared: Shared<string>; onSet: (v: string) => void }) {
  const current = value.kind === 'same' ? value.value : '';
  const [text, setText] = useState(current);
  // eslint-disable-next-line react-hooks/set-state-in-effect -- local state follows a prop or store value and is reset when it changes
  useEffect(() => setText(current), [current]);
  const commit = () => {
    if (value.kind === 'same' && text.trim() === current) return;
    if (value.kind === 'mixed' && text.trim() === '') return;
    onSet(text.trim());
  };
  return (
    <Field label={label} hint={value.kind === 'mixed' ? 'Mixed — typing sets them all' : undefined}>
      <input
        className="cv-input"
        aria-label={`${label} for every selected device`}
        value={text}
        placeholder={value.kind === 'mixed' ? 'Mixed' : ''}
        onChange={(e) => setText(e.target.value)}
        onBlur={commit}
        onKeyDown={(e) => {
          if (e.key === 'Enter') {
            e.preventDefault();
            commit();
          }
        }}
      />
    </Field>
  );
}

/** Several links at once — cable, path, line style, width, the label's font and size. */
function MultiLinkInspector({ ids }: { ids: string[] }) {
  const edges = useStore((s) => activePage(s.doc).edges);
  const updateMany = useStore((s) => s.updateManyEdgeData);
  const styleText = useStore((s) => s.styleEdgesText);
  const chosen = edges.filter((e) => ids.includes(e.id)).map((e) => (e.data ?? {}) as LinkData);
  const cable = shared(chosen.map((d) => d.cableType ?? ''));
  const path = shared(chosen.map((d) => d.pathType ?? 'smoothstep'));
  const style = shared(chosen.map((d) => d.lineStyle ?? 'auto'));
  const width = shared(chosen.map((d) => d.width ?? 2));
  const font = shared(chosen.map((d) => d.labelStyle?.font));
  const size = shared(chosen.map((d) => d.labelStyle?.size));
  const mixed = (x: Shared<unknown>) => x.kind === 'mixed';
  return (
    <>
      <h2 className="cv-inspector-title">
        {ids.length} links selected
      </h2>
      <Field label="Cable" hint={mixed(cable) ? 'Mixed — choosing one sets them all' : undefined}>
        <select className="cv-input" aria-label={tr('inspector.cableForEverySelected')} value={cable.kind === 'same' ? cable.value : '__mixed'}
          onChange={(e) => updateMany(ids, { cableType: isCableType(e.target.value) ? e.target.value : undefined }, 'Set cable')}>
          {mixed(cable) && <option value="__mixed" disabled>{tr('inspector.mixed')}</option>}
          <option value="">{tr('inspector.notSet')}</option>
          {CABLE_TYPES.map((c) => <option key={c} value={c}>{CABLES[c].label}</option>)}
        </select>
      </Field>
      <Field label="Path" hint={mixed(path) ? 'Mixed — choosing one sets them all' : undefined}>
        <select className="cv-input" aria-label={tr('inspector.pathForEverySelected')} value={path.kind === 'same' ? path.value : '__mixed'}
          onChange={(e) => updateMany(ids, { pathType: e.target.value as LinkData['pathType'] }, 'Set path')}>
          {mixed(path) && <option value="__mixed" disabled>{tr('inspector.mixed')}</option>}
          <option value="smoothstep">{tr('inspector.rightAnglesRounded')}</option>
          <option value="step">{tr('inspector.rightAngles')}</option>
          <option value="straight">{tr('inspector.straight')}</option>
          <option value="bezier">{tr('inspector.curved')}</option>
          <option value="auto">{tr('inspector.autoRoute')}</option>
          <option value="avoid">{tr('inspector.aroundDevices')}</option>
        </select>
      </Field>
      <div className="cv-row">
        <Field label="Line" hint={mixed(style) ? 'Mixed' : undefined}>
          <select className="cv-input" aria-label={tr('inspector.lineStyleForEvery')} value={style.kind === 'same' ? style.value : '__mixed'}
            onChange={(e) => updateMany(ids, { lineStyle: e.target.value as LinkData['lineStyle'] }, 'Set line style')}>
            {mixed(style) && <option value="__mixed" disabled>{tr('inspector.mixed')}</option>}
            <option value="auto">{tr('inspector.byStatus')}</option>
            <option value="solid">{tr('inspector.solid')}</option>
            <option value="dashed">{tr('inspector.dashed')}</option>
            <option value="dotted">{tr('inspector.dotted')}</option>
            <option value="dash-dot">{tr('inspector.dashDot')}</option>
          </select>
        </Field>
        <Field label="Width" hint={mixed(width) ? 'Mixed' : undefined}>
          <input className="cv-input" type="number" min={1} max={12} aria-label={tr('inspector.widthForEverySelected')}
            value={width.kind === 'same' ? width.value : ''} placeholder={mixed(width) ? 'Mixed' : ''}
            onChange={(e) => e.target.value && updateMany(ids, { width: Math.max(1, Math.min(12, Number(e.target.value))) }, 'Set width')} />
        </Field>
      </div>
      <h3 className="cv-field-label">{tr('inspector.labelText')}</h3>
      <div className="cv-row">
        <Field label={tr('bulk.font')} hint={mixed(font) ? tr('bulk.mixedChoosing') : undefined}>
          <FontSelect label={tr('bulk.linkLabelFontAll')} value={font.kind === 'same' ? font.value : undefined} mixed={mixed(font)} onChange={(f) => styleText(ids, { font: f ?? null })} />
        </Field>
        <BulkNumber
          label={tr('bulk.textSize')}
          aria={tr('bulk.linkLabelSizeAll')}
          shared={size}
          min={MIN_TEXT_SIZE}
          max={MAX_TEXT_SIZE}
          placeholder={tr('bulk.default')}
          onSet={(v) => styleText(ids, { size: v })}
        />
      </div>
      <p className="cv-help">Each change is one undo step for all {ids.length} links.</p>
    </>
  );
}

/**
 * Editing a whole selection at once.
 *
 * A crawl puts dozens of devices on the canvas. Retyping a site tag forty
 * times is what makes people give up on a tool, so this exists — but a bulk
 * editor that overwrites what it was not asked about is worse than none.
 * Nothing here changes a field until that field is used, and a value the
 * selection disagrees on says so rather than showing the first one.
 */
function MultiInspector({ ids, links }: { ids: string[]; links: number }) {
  const nodes = useStore((s) => activePage(s.doc).nodes);
  const updateMany = useStore((s) => s.updateManyNodeData);
  const mapMany = useStore((s) => s.mapManyNodeData);
  const templates = useStore((s) => s.doc.probeTemplates) ?? [];
  const applyTemplate = useStore((s) => s.applyProbeTemplate);
  const [newTag, setNewTag] = useState('');

  const chosen = useMemo(() => {
    const wanted = new Set(ids);
    return nodes.filter((n) => wanted.has(n.id));
  }, [nodes, ids]);
  const sel = useMemo(() => describeSelection(chosen), [chosen]);
  // How many of them stand behind a chip: what is set here is set on them too.
  const foldedAway = useStore((s) => foldedAmong(ids, foldsNow(s)));
  const toBackUp = useMemo(() => selectionTargets(chosen), [chosen]);
  // With several devices selected, what one device's action row does is
  // offered for all of them: boxes and text among them are not devices.
  const picked = useMemo(() => devicesAmong(chosen), [chosen]);
  const several = isDesktop && picked.length > 1;
  const toDiagnose = useMemo(() => diagnoseNames(picked), [picked]);
  const projectSsh = useStore((s) => s.doc.credentialDefaults?.ssh);

  const deviceIds = sel.devices.map((n) => n.id);
  const addTag = () => {
    const tag = newTag.trim();
    if (tag === '') return;
    mapMany(deviceIds, (d) => ({ tags: withTag(d.tags, tag) }), `Tag ${tag}`);
    setNewTag('');
  };

  // Every device keeps its own automatic colour by default (different types,
  // different statuses), so there is no single swatch to show for "not set" —
  // a neutral placeholder stands in until an override is actually chosen.
  const NEUTRAL_SWATCH = '#64748b';
  const bulkColorValue = (field: Shared<string | undefined>) =>
    field.kind === 'same' && field.value ? field.value : NEUTRAL_SWATCH;
  const setBulkColor = (key: 'iconColor' | 'background' | 'border', value: string) =>
    mapMany(deviceIds, (d) => ({ style: { ...(d as DeviceNodeData).style, [key]: value } }), `Set ${key}`, `bulk-colour:${key}`);
  const resetBulkColor = (key: 'iconColor' | 'background' | 'border') =>
    mapMany(
      deviceIds,
      (d) => {
        const next = { ...(d as DeviceNodeData).style };
        delete next[key];
        return { style: next };
      },
      `Reset ${key}`,
    );

  return (
    <>
      <h2 className="cv-inspector-title">
        {chosen.length + links} selected
        <span className="cv-inspector-sub">
          {[
            sel.deviceCount > 0 || sel.shapeCount + sel.notes.length === 0 ? tr('plural.device', { count: sel.deviceCount }) : '',
            sel.shapeCount > 0 ? tr('plural.shape', { count: sel.shapeCount }) : '',
            sel.notes.length > 0 ? tr('plural.note', { count: sel.notes.length }) : '',
            links > 0 ? tr('plural.link', { count: links }) : '',
          ].filter(Boolean).join(', ')}
          {foldedAway > 0 && `, ${tr('fold.ofThese', { count: foldedAway })}`}
        </span>
      </h2>
      {isDesktop && (toBackUp.length > 0 || several) && (
        <div className="cv-inspector-actions" role="toolbar" aria-label={tr('inspector.actions')}>
          {several && (
            <button type="button" className="cv-btn cv-btn-small" data-action="ssh-selection" title={tr('ssh.theseHint')}
              onClick={() => void openSshMany(picked)}>
              {sshTheseLabel(picked, projectSsh)}
            </button>
          )}
          {toBackUp.length > 0 && (
            <button type="button" className="cv-btn cv-btn-small" data-action="backup-selection" title={tr('backup.theseHint')}
              onClick={() => useStore.getState().requestBackup(toBackUp)}>
              {tr(selectionLacksAddress(chosen) ? 'backup.ofThese' : 'backup.these', { count: toBackUp.length })}
            </button>
          )}
          {several && (
            <button type="button" className="cv-btn cv-btn-small" data-action="ask-ai-selection" title={tr('aiChat.askTheseHint')}
              onClick={() => useStore.getState().askAi(devicesContext(picked.map((p) => p.data)))}>
              {tr('aiChat.askThese', { count: picked.length })}
            </button>
          )}
          {several && toDiagnose.length > 0 && (
            <button type="button" className="cv-btn cv-btn-small" data-action="diagnose-selection" title={tr('diagnose.theseHint')}
              onClick={() => useStore.getState().requestDiagnose({ scope: 'devices', targets: toDiagnose }, true)}>
              {tr('diagnose.these', { count: toDiagnose.length })}
            </button>
          )}
          {several && (
            <button type="button" className="cv-btn cv-btn-small" data-action="advisories-selection" title={tr('advisories.checkTheseHint')}
              onClick={() => checkAdvisories(picked.map((p) => advisoryDeviceOf(p.id, p.data)))}>
              {tr('advisories.checkThese', { count: picked.length })}
            </button>
          )}
        </div>
      )}

      {sel.devices.length === 0 ? (
        <p className="cv-field-hint">
          {tr('inspector.notesHaveNothingIn')}
        </p>
      ) : (
        <>
          <Field
            label="Device type"
            hint={
              sel.deviceType.kind === 'mixed'
                ? 'The selection is mixed — choosing one sets them all'
                : undefined
            }
          >
            <select
              className="cv-input"
              value={sel.deviceType.kind === 'same' ? sel.deviceType.value : ''}
              onChange={(e) =>
                updateMany(
                  deviceIds,
                  { deviceType: e.target.value as DeviceType },
                  'Set device type',
                )
              }
            >
              {sel.deviceType.kind === 'mixed' && (
                <option value="" disabled>
                  Mixed
                </option>
              )}
              {Object.entries(DEVICE_LABEL).map(([k, v]) => (
                <option key={k} value={k}>
                  {v}
                </option>
              ))}
            </select>
          </Field>

          {/* One saved check, added to every selected device. */}
          {templates.length > 0 && (
            <Field label="Add a check from a template" hint="Each device gets its own, aimed at its primary address">
              <select
                className="cv-input"
                aria-label={tr('inspector.addACheckFrom')}
                value=""
                onChange={(e) => {
                  const t = templates.find((x) => x.id === e.target.value);
                  if (!t) return;
                  const got = applyTemplate(t.id, deviceIds);
                  useStore.getState().setStatusMessage(
                    `Added ${t.name} to ${tr('plural.device', { count: got.added })}` +
                      (got.skipped.length ? `; ${got.skipped.join(', ')} ${tr('plural.hasHave', { count: got.skipped.length })} no address.` : '.'),
                  );
                }}
              >
                <option value="">{tr('inspector.chooseATemplate')}</option>
                {templates.map((t) => <option key={t.id} value={t.id}>{t.name}</option>)}
              </select>
            </Field>
          )}

          {/* Text every selected device can share. */}
          <div className="cv-row">
            {([['Role', 'role'], ['Site', 'site']] as const).map(([label, key]) => (
              <BulkText key={key} label={label} shared={sel[key]} onSet={(v) => updateMany(deviceIds, { [key]: v || undefined }, `Set ${key}`)} />
            ))}
          </div>
          <div className="cv-row">
            {([['Rack / room', 'rack'], ['Vendor', 'vendor']] as const).map(([label, key]) => (
              <BulkText key={key} label={label} shared={sel[key]} onSet={(v) => updateMany(deviceIds, { [key]: v || undefined }, `Set ${key}`)} />
            ))}
          </div>

          <Field label="Add a tag" hint="Applied to every selected device that lacks it">
            <div className="cv-row cv-row-tight">
              <input
                className="cv-input"
                value={newTag}
                placeholder={tr('inspector.siteHq')}
                onChange={(e) => setNewTag(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === 'Enter') {
                    e.preventDefault();
                    addTag();
                  }
                }}
              />
              <button type="button" className="cv-btn cv-btn-small" onClick={addTag}>
                Add
              </button>
            </div>
          </Field>

          {sel.commonTags.length > 0 && (
            <Field label="Tags on all of them" hint="Click to remove from every selected device">
              <div className="cv-tag-row">
                {sel.commonTags.map((tag) => (
                  <button
                    key={tag}
                    type="button"
                    className="cv-tag"
                    title={`Remove ${tag} from all ${deviceIds.length}`}
                    onClick={() =>
                      mapMany(deviceIds, (d) => ({ tags: withoutTag(d.tags, tag) }), `Untag ${tag}`)
                    }
                  >
                    {tag} ×
                  </button>
                ))}
              </div>
            </Field>
          )}

          {sel.someTags.length > 0 && (
            <Field
              label="Tags on some of them"
              hint="Left alone. Removing a tag half the selection does not carry is rarely what anyone means"
            >
              <div className="cv-tag-row">
                {sel.someTags.map((tag) => (
                  <span key={tag} className="cv-tag is-partial">
                    {tag}
                  </span>
                ))}
              </div>
            </Field>
          )}

          <div className="cv-row">
            <ColorField
              label="Icon"
              value={bulkColorValue(sel.iconColor)}
              isSet={sel.iconColor.kind === 'same' && !!sel.iconColor.value}
              hint={sel.iconColor.kind === 'mixed' ? 'Mixed — choosing one sets them all' : undefined}
              onChange={(v) => setBulkColor('iconColor', v)}
              onReset={() => resetBulkColor('iconColor')}
            />
            <ColorField
              label="Background"
              value={bulkColorValue(sel.background)}
              isSet={sel.background.kind === 'same' && !!sel.background.value}
              hint={sel.background.kind === 'mixed' ? 'Mixed — choosing one sets them all' : undefined}
              onChange={(v) => setBulkColor('background', v)}
              onReset={() => resetBulkColor('background')}
            />
            <ColorField
              label="Border"
              value={bulkColorValue(sel.border)}
              isSet={sel.border.kind === 'same' && !!sel.border.value}
              hint={sel.border.kind === 'mixed' ? 'Mixed — choosing one sets them all' : undefined}
              onChange={(v) => setBulkColor('border', v)}
              onReset={() => resetBulkColor('border')}
            />
          </div>

          <BulkLayers ids={chosen.map((n) => n.id)} sel={sel} />

          <div className="cv-checks">
            <TriCheck
              label="Lock position"
              state={sel.locked}
              onSet={(v) => updateMany(deviceIds, { locked: v }, v ? 'Lock' : 'Unlock')}
            />
            <TriCheck
              label="Maintenance — suppress status"
              state={sel.maintenance}
              onSet={(v) => updateMany(deviceIds, { maintenance: v }, 'Set maintenance')}
            />
            <TriCheck
              label="Show address and status on the canvas"
              state={sel.showDetails}
              onSet={(v) => updateMany(deviceIds, { showDetails: v }, 'Set detail')}
            />
          </div>
        </>
      )}

      <BulkShapeStyle chosen={chosen} sel={sel} />
    </>
  );
}

/**
 * Putting a whole selection on a view, or taking it off one.
 *
 * A crawl puts dozens of devices down at once, and the reason to have views at
 * all is to say "these forty are the physical layer". One at a time is the
 * work the bulk editor exists to remove.
 */
function BulkLayers({
  ids,
  sel,
}: {
  ids: string[];
  sel: { commonLayers: string[]; someLayers: string[] };
}) {
  const canvas = useStore((s) => activePage(s.doc).canvas);
  const mapMany = useStore((s) => s.mapManyNodeData);
  const layers = layersOf(canvas.layers);
  if (layers.length < 2) return null;

  return (
    <Field
      label="Appears on"
      hint="Click to put the whole selection on a view, or take it off one"
    >
      <div className="cv-tag-row">
        {layers.map((layer) => {
          const all = sel.commonLayers.includes(layer.id);
          const some = sel.someLayers.includes(layer.id);
          return (
            <button
              key={layer.id}
              type="button"
              className={`cv-tag${all ? '' : ' is-partial'}`}
              title={
                all
                  ? `Take the selection off ${layer.name}`
                  : `Put the selection on ${layer.name}`
              }
              onClick={() =>
                mapMany(
                  ids,
                  (d) => ({
                    // Everything on it comes off; anything else goes on. A
                    // half-assigned selection is made uniform rather than
                    // toggled item by item, which would leave it half-assigned
                    // the other way round.
                    layers: all
                      ? withoutLayer_(d.layers, layer.id)
                      : withLayer_(d.layers, layer.id),
                  }),
                  all ? `Off ${layer.name}` : `On ${layer.name}`,
                )
              }
            >
              {layer.name}
              {some && !all ? ' ·' : ''}
            </button>
          );
        })}
      </div>
    </Field>
  );
}

const withLayer_ = (on: string[] | undefined, id: string): string[] =>
  (on ?? []).includes(id) ? (on ?? []) : [...(on ?? []), id];
const withoutLayer_ = (on: string[] | undefined, id: string): string[] =>
  (on ?? []).filter((l) => l !== id);

/** A checkbox with a third state for "the selection disagrees".
 *
 *  An indeterminate box that clears on the first click would turn every locked
 *  device in a mixed selection loose without saying so. The first click always
 *  turns the setting on; unticking then turns it off. */
function TriCheck({
  label,
  state,
  onSet,
}: {
  label: string;
  state: { kind: 'same'; value: boolean } | { kind: 'mixed' } | { kind: 'none' };
  onSet: (value: boolean) => void;
}) {
  const checked = state.kind === 'same' && state.value;
  return (
    <label className="cv-check">
      <input
        type="checkbox"
        checked={checked}
        ref={(el) => {
          if (el) el.indeterminate = state.kind === 'mixed';
        }}
        onChange={(e) => onSet(state.kind === 'mixed' ? true : e.target.checked)}
      />
      {label}
      {state.kind === 'mixed' && <span className="cv-field-hint"> {tr('inspector.mixed2')}</span>}
    </label>
  );
}

const WINDOWS: { label: string; ms: number }[] = [
  { label: '15m', ms: 15 * 60_000 },
  { label: '1h', ms: 60 * 60_000 },
  { label: '6h', ms: 6 * 60 * 60_000 },
];

/**
 * What this device's status has been, as a strip.
 *
 * A single dot says what a device is doing now. It cannot say whether it has
 * been solid all afternoon or has dropped out four times, and that difference
 * is usually the whole question. The strip is built from recorded transitions,
 * so the periods nobody was watching are drawn as unknown rather than filled
 * in with whatever the device happens to be doing at the moment.
 */
function StatusStrip({ nodeId }: { nodeId: string }) {
  const events = useStore((s) => s.events);
  const session = useStore((s) => s.session);
  const status = useStore((s) => s.nodeStatus(nodeId));
  const [windowMs, setWindowMs] = useState(WINDOWS[1]!.ms);
  const timeFormat = useStore((s) => s.settings.timeFormat);
  // A single clock for the whole render, so the spans and the axis agree.
  const [now, setNow] = useState(() => Date.now());

  useEffect(() => {
    const t = setInterval(() => setNow(Date.now()), 5000);
    return () => clearInterval(t);
  }, []);

  const spans = useMemo(
    () =>
      buildTimeline({
        events,
        objectId: nodeId,
        fromMs: now - windowMs,
        toMs: now,
        current: status,
        sessionStartedAt: session.startedAt,
      }),
    [events, nodeId, now, windowMs, status, session.startedAt],
  );

  const summary = useMemo(() => totals(spans), [spans]);
  const span = Math.max(1, windowMs);

  // A scrub line follows the pointer across the strip rather than
  // only offering the coarse, per-segment native tooltip — and clicking
  // the strip enlarges it, since 12px tall is plenty to glance at but not
  // enough to read closely.
  const [expanded, setExpanded] = useState(false);
  const [scrubAt, setScrubAt] = useState<number | null>(null);
  const stripRef = useRef<HTMLDivElement>(null);

  // With no cursor on it, the strip reads at its right-hand end: now.
  const scrubbed = useMemo(() => {
    const atMs = now - windowMs + (scrubAt ?? 1) * windowMs;
    const hit = spans.find((s) => atMs >= s.fromMs && atMs <= s.toMs) ?? spans[spans.length - 1];
    return hit ? { atMs, status: hit.status } : { atMs, status };
  }, [scrubAt, now, windowMs, spans, status]);
  const readout = `${formatTime(scrubbed.atMs, timeFormat)} — ${STATUS_LABEL[scrubbed.status]}`;

  // The keyboard's cursor: Left and Right a forty-eighth of the window at a
  // time, Shift for an eighth, Home and End to the ends, Enter to enlarge.
  const onStripKey = (e: React.KeyboardEvent) => {
    const at = scrubAt ?? 1;
    const step = e.shiftKey ? 1 / 8 : 1 / 48;
    const to = e.key === 'ArrowLeft' ? at - step : e.key === 'ArrowRight' ? at + step : e.key === 'Home' ? 0 : e.key === 'End' ? 1 : null;
    if (to !== null) {
      e.preventDefault();
      setScrubAt(Math.min(1, Math.max(0, to)));
    } else if (e.key === 'Enter' || e.key === ' ') {
      e.preventDefault();
      setExpanded((x) => !x);
    } else if (e.key === 'Escape' && scrubAt !== null) {
      setScrubAt(null);
    }
  };

  const scrubTo = (clientX: number) => {
    const rect = stripRef.current?.getBoundingClientRect();
    if (!rect || rect.width === 0) return;
    setScrubAt(Math.min(1, Math.max(0, (clientX - rect.left) / rect.width)));
  };

  return (
    <div className="cv-history">
      <div className="cv-history-head">
        <span className="cv-field-label">{tr('inspector.recentStatus')}</span>
        <div className="cv-history-windows">
          {WINDOWS.map((w) => (
            <button
              key={w.label}
              type="button"
              className={w.ms === windowMs ? 'is-at' : ''}
              onClick={() => setWindowMs(w.ms)}
            >
              {w.label}
            </button>
          ))}
        </div>
      </div>

      <div
        ref={stripRef}
        className={`cv-history-strip${expanded ? ' is-expanded' : ''}`}
        role="slider"
        tabIndex={0}
        aria-label={summary
          .map((t) => `${STATUS_LABEL[t.status]} ${shortDuration(t.ms)}`)
          .join(', ')}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={Math.round((scrubAt ?? 1) * 100)}
        aria-valuetext={readout}
        title={tr('inspector.clickToEnlarge')}
        onClick={() => setExpanded((e) => !e)}
        onKeyDown={onStripKey}
        onPointerMove={(e) => scrubTo(e.clientX)}
        onPointerLeave={() => setScrubAt(null)}
        onBlur={() => setScrubAt(null)}
      >
        {spans.map((s) => (
          <span
            key={`${s.fromMs}-${s.status}`}
            style={{
              width: `${((s.toMs - s.fromMs) / span) * 100}%`,
              background: STATUS_COLOR[s.status],
            }}
            title={`${STATUS_LABEL[s.status]} — ${shortDuration(s.toMs - s.fromMs)}`}
          />
        ))}
        {scrubAt !== null && (
          <i className="cv-history-scrub" style={{ left: `${scrubAt * 100}%` }} />
        )}
      </div>
      {/* Always printed: the time and status under the cursor, or now. */}
      <p className="cv-field-hint cv-history-scrub-readout" data-region="history-readout">
        {readout}
      </p>

      <div className="cv-history-legend">
        {summary.length === 0 ? (
          <span className="cv-field-hint">{tr('inspector.nothingRecordedYet')}</span>
        ) : (
          summary.map((t) => (
            <span key={t.status} className="cv-history-key">
              <i style={{ background: STATUS_COLOR[t.status] }} />
              {STATUS_LABEL[t.status]} {shortDuration(t.ms)}
            </span>
          ))
        )}
      </div>

      {/* When it went, and when it came back — a date-time group per
          change, because "Down 7s" does not tell anyone which 7 seconds. The
          bars say how long; this says when. */}
      {spans.length > 1 && (
        <p className="cv-field-hint cv-history-zone">
          Times in {isLocalFormat(timeFormat) ? zoneLabel() : 'Zulu (UTC)'}
        </p>
      )}
      {spans.length > 1 && (
        <ul className={`cv-history-log${expanded ? ' is-expanded' : ''}`}>
          {spans
            .slice()
            .reverse()
            .slice(0, expanded ? 40 : 12)
            .map((s) => (
              <li key={`${s.fromMs}-${s.status}`}>
                <span className="cv-mono cv-history-dtg" title={new Date(s.fromMs).toISOString()}>
                  {formatTime(s.fromMs, timeFormat)}
                </span>
                <span style={{ color: STATUS_COLOR[s.status] }}>{STATUS_LABEL[s.status]}</span>
                <span className="cv-field-hint">{spanOf(s.fromMs, s.toMs)}</span>
              </li>
            ))}
        </ul>
      )}
    </div>
  );
}

/**
 * Which views an object appears on.
 *
 * Nothing ticked means every view, which is what an object that has never
 * been assigned is — and is why a diagram drawn before views existed still
 * shows everything.
 */
function LayerPicker({
  on,
  onChange,
}: {
  on: string[] | undefined;
  onChange: (next: string[]) => void;
}) {
  const canvas = useStore((s) => activePage(s.doc).canvas);
  const layers = layersOf(canvas.layers);
  if (layers.length < 2) return null;
  return (
    <Field
      label="Appears on"
      hint={!on || on.length === 0 ? 'Every view' : `${on.length} of ${layers.length} views`}
    >
      <div className="cv-tag-row">
        {layers.map((layer) => {
          const picked = Boolean(on?.includes(layer.id));
          return (
            <button
              key={layer.id}
              type="button"
              className={`cv-tag${picked ? '' : ' is-partial'}`}
              onClick={() => onChange(toggleOn(on, layer.id))}
              title={picked ? `Take off ${layer.name}` : `Put on ${layer.name}`}
            >
              {layer.name}
            </button>
          );
        })}
      </div>
    </Field>
  );
}

/**
 * What the inspector says when nothing is selected: how the diagram is,
 * not a form. The four counts, the last check, what is on the page, the
 * views it is drawn in, the filter in force, and the three verbs that act
 * on all of it. The project's own details — customer, site, ticket,
 * engineer — are a disclosure, folded when they are empty: they go on the
 * report, and a form nobody is filling in is a worse first screen than a
 * diagram.
 */
const NO_VIEWS: Layer[] = [];

function DiagramInspector() {
  const meta = useStore((s) => s.meta)!;
  const updateMeta = useStore((s) => s.updateMeta);
  // The counts, not the document they are counted from: the summary is
  // what the inspector shows with nothing selected, and it counted every
  // device again for each one moved.
  const counts = useStore(deviceHealthCounts);
  const devices = useStore(deviceCount);
  const links = useStore((s) => allEdges(s.doc).length);
  const pageCount = useStore((s) => s.doc.pages.length);
  const probes = useStore((s) => s.doc.probes);
  const session = useStore((s) => s.session);
  const runtime = useRuntimeSlowly();
  const lastChecks = useLastChecks();
  const times = useTimes();
  const filter = useStore((s) => s.canvasFilter);
  const timeFormat = useStore((s) => s.settings.timeFormat);
  let lastCheck: number | null = null;
  for (const r of runtime.values()) {
    const at = Math.max(r.lastSuccessMs ?? 0, r.lastFailureMs ?? 0);
    if (at > 0 && (lastCheck === null || at > lastCheck)) lastCheck = at;
  }
  // The views, which are chosen in the palette, reported here.
  const views: Layer[] = useStore((s) => activePage(s.doc).canvas.layers) ?? NO_VIEWS;
  const hiddenViews = new Set(views.filter((v) => v.visible === false).map((v) => v.id));
  const detailsFilled = Boolean(meta.customer || meta.site || meta.ticket || meta.engineer || meta.description);
  const every = probes.length ? probes[0]!.intervalSeconds : PROBE_DEFAULTS.intervalSeconds;
  const misses = probes.length ? probes[0]!.failureThreshold : PROBE_DEFAULTS.failureThreshold;
  const running = session.state === 'running' || session.state === 'starting' || session.state === 'stopping';
  const filterWords = filter
    ? ([
        filter.types?.length ? tr('inspector.filterTypes', { count: filter.types.length }) : null,
        filter.vendor, filter.role, filter.vlan ? `VLAN ${filter.vlan}` : null, filter.subnet, filter.status, filter.crawl, filter.tag, filter.text,
      ].filter(Boolean) as string[]).join(' · ')
    : '';
  const cells: { status: HealthStatus; label: string }[] = [
    { status: 'healthy', label: tr('inspector.up') },
    { status: 'warning', label: tr('inspector.warning') },
    { status: 'down', label: tr('inspector.down') },
    { status: 'unknown', label: tr('inspector.notChecked') },
  ];
  return (
    <div data-region="diagram-summary">
      <h2 className="cv-inspector-title">{tr('inspector.diagram')}</h2>
      <div className="cv-diagram-cells">
        {cells.map((c) => (
          <div key={c.status} className={`cv-diagram-cell is-${c.status}${counts[c.status] > 0 && c.status !== 'unknown' ? ' is-hot' : ''}`}>
            <b><span className="cv-count-dot" aria-hidden="true" />{counts[c.status]}</b>
            <span>{c.label}</span>
          </div>
        ))}
      </div>
      <dl className="cv-diagram-facts">
        <div><dt>{tr('inspector.lastCheck')}</dt><dd data-hint="last-check">{lastCheck ? formatTime(lastCheck, timeFormat) : lastChecks ? times.when(lastChecks.checkedAt, false) : tr('inspector.never')}
          {!running && lastChecks && <span className="cv-help cv-last-stood">{tr('inspector.lastStood', { counts: countsSaid(lastChecks) })}</span>}</dd></div>
        <div><dt>{tr('inspector.onThePage')}</dt><dd>{tr('inspector.devicesLinks', { devices: tr('plural.device', { count: devices }), links: tr('plural.link', { count: links }) })} · {tr('plural.page', { count: pageCount })}</dd></div>
        {views.length > 0 && (
          <div><dt>{tr('inspector.views')}</dt><dd>{views.map((v) => (hiddenViews.has(v.id) ? tr('inspector.viewHidden', { name: v.name }) : v.name)).join(' · ')}</dd></div>
        )}
        {filterWords && (
          <div><dt>{tr('inspector.filterOn')}</dt><dd>{filterWords} <button type="button" className="cv-link-btn" onClick={() => useStore.getState().setCanvasFilter(null)}>{tr('inspector.clearFilter')}</button></dd></div>
        )}
      </dl>
      <div className="cv-diagram-verbs">
        {running ? (
          <button type="button" className="cv-btn cv-btn-small cv-btn-stop" onClick={() => void useStore.getState().stopValidation()} disabled={session.state !== 'running'}>{tr('inspector.stopChecks')}</button>
        ) : (
          <button type="button" className="cv-btn cv-btn-small cv-btn-start" onClick={() => void useStore.getState().startValidation()}>{tr('topbar.startChecks')}</button>
        )}
        <button type="button" className="cv-btn cv-btn-small" onClick={() => useStore.getState().requestPanelTab('crawl')}>{tr('inspector.discoverMore')}</button>
        <button type="button" className="cv-btn cv-btn-small" onClick={() => useStore.getState().requestPanelTab('backup')}>{tr('inspector.backUp')}</button>
      </div>
      <details className="cv-inspector-fold cv-check-timing-fold">
        <summary><ChromeIcon name="chevron-right" size={12} className="cv-fold-caret" />{tr('inspector.checksSentence', { every, misses })}</summary>
        <ProjectCheckTiming />
      </details>
      <details className="cv-inspector-fold cv-project-details" open={detailsFilled || undefined} data-region="project-details">
        <summary><ChromeIcon name="chevron-right" size={12} className="cv-fold-caret" /><span className="cv-fold-title">{tr('inspector.projectDetails')}</span><span className="cv-fold-hint">{tr('inspector.projectDetailsHint')}</span></summary>
        <Field label="Project name" hint={tr('names.limit', { count: PROJECT_NAME_MAX })}>
          <input
            className="cv-input"
            value={meta.name}
            maxLength={Math.max(PROJECT_NAME_MAX, meta.name.length)}
            onChange={(e) => updateMeta({ name: e.target.value })}
          />
        </Field>
        <Field label="Customer or organisation">
          <input
            className="cv-input"
            value={meta.customer}
            onChange={(e) => updateMeta({ customer: e.target.value })}
          />
        </Field>
        <Field label="Site or location">
          <input
            className="cv-input"
            value={meta.site}
            onChange={(e) => updateMeta({ site: e.target.value })}
          />
        </Field>
        <Field label="Change ticket">
          <input
            className="cv-input"
            value={meta.ticket}
            onChange={(e) => updateMeta({ ticket: e.target.value })}
          />
        </Field>
        <Field label="Engineer">
          <input
            className="cv-input"
            value={meta.engineer}
            onChange={(e) => updateMeta({ engineer: e.target.value })}
          />
        </Field>
        <Field label="Description">
          <textarea
            className="cv-input"
            rows={4}
            value={meta.description}
            onChange={(e) => updateMeta({ description: e.target.value })}
          />
        </Field>
      </details>
      <p className="cv-help">{tr('inspector.selectANodeOr')}</p>
    </div>
  );
}
/**
 * The timing policy for every check in the project.
 *
 * "Tell me within fifteen seconds" is one decision, and setting it per probe
 * across ninety devices is not a decision, it is data entry. The two numbers
 * that decide it are here, together, with what they add up to spelled out —
 * an interval and a threshold multiply, and people read them separately.
 */
function ProjectCheckTiming() {
  const probes = useStore((s) => s.doc.probes);
  const setProbeTiming = useStore((s) => s.setProbeTiming);
  const setStatusMessage = useStore((s) => s.setStatusMessage);

  // The policy in force, when every probe agrees on one.
  const interval = probes.length ? probes[0]!.intervalSeconds : PROBE_DEFAULTS.intervalSeconds;
  const threshold = probes.length ? probes[0]!.failureThreshold : PROBE_DEFAULTS.failureThreshold;
  const mixed =
    probes.length > 1 &&
    probes.some((p) => p.intervalSeconds !== interval || p.failureThreshold !== threshold);

  const [everySeconds, setEverySeconds] = useState(interval);
  const [misses, setMisses] = useState(threshold);

  const apply = () => {
    const changed = setProbeTiming(everySeconds, misses);
    setStatusMessage(
      changed === 0
        ? 'Nothing to change — this project has no checks yet.'
        : `Every check now runs every ${everySeconds}s and needs ${misses} missed before a device is called down.`,
    );
  };

  return (
    <div className="cv-timing">
      <span className="cv-subnets-label">{tr('inspector.checks')}</span>
      <div className="cv-timing-row">
        <label className="cv-field cv-field-narrow">
          <span>{tr('inspector.every')}</span>
          <input className="cv-input" type="number" min={1} max={3600} value={everySeconds}
            onChange={(e) => setEverySeconds(Number(e.target.value) || 1)} />
        </label>
        <label className="cv-field cv-field-narrow">
          <span>{tr('inspector.missedBeforeDown')}</span>
          <input className="cv-input" type="number" min={1} max={60} value={misses}
            onChange={(e) => setMisses(Number(e.target.value) || 1)} />
        </label>
      </div>
      <p className="cv-help">
        A device that stops answering is called down after about{' '}
        <strong>{everySeconds * misses} seconds</strong>. Missed checks show on the diagram
        straight away, before that.
        {mixed && ' These checks do not all agree today; applying this will make them.'}
      </p>
      <button type="button" className="cv-btn cv-btn-small" onClick={apply}
        disabled={probes.length === 0}>
        Apply to all {tr('plural.check', { count: probes.length })}
      </button>
    </div>
  );
}

/** Whether a drawn shape carries anything only a device has: a rectangle used
 *  as a device before, or one whose kind was changed. */
function hasDeviceFacts(d: DeviceNodeData): boolean {
  const told = [
    d.role, d.vendor, d.model, d.hostname, d.rack, d.serial, d.assetTag, d.mac, d.vlan, d.osVersion, d.stackKind, d.stackMembers, d.openPorts,
    d.dnsName, d.discoveredVia, d.sshCredentialId, d.snmpCredentialId, d.showCommands,
  ].some((v) => Boolean(v?.trim()));
  return told || Boolean(d.inventory) || d.rackUnits !== undefined || Boolean(d.ha);
}

function NodeInspector({ nodeId }: { nodeId: string }) {
  const node = useStore((s) => pageNodeById(activePage(s.doc), nodeId));
  // A person's edit: a step to undo, typing in one field being one.
  const update = useStore((s) => s.editNodeData);
  const status = useStore((s) => s.nodeStatus(nodeId));
  const ground = useStore((s) => s.settings.ground);
  const chosenTab = useStore((s) => s.inspectorTab);
  // Whether a check was put on it: a shape has a status by one, and by nothing else.
  const hasCheck = useStore((s) => s.doc.probes.some((p) => p.objectId === nodeId));
  // The shape whose device fields are open: they stay while it is the one
  // selected, or clearing the last of them took the field away from under
  // the hand that was about to type another value in it.
  const told = Boolean(node && node.type === 'device' && isShape(node) && hasDeviceFacts(node.data as DeviceNodeData));
  const [fieldsOf, setFieldsOf] = useState<string | null>(null);
  if (told ? fieldsOf !== nodeId : fieldsOf !== null && fieldsOf !== nodeId) setFieldsOf(told ? nodeId : null);

  if (!node) return null;

  if (node.type === 'note') {
    const d = node.data as NoteNodeData;
    return (
      <>
        <h2 className="cv-inspector-title">{tr('inspector.note')}</h2>
        <Field label="Title">
          <input
            className="cv-input"
            value={d.title ?? ''}
            onChange={(e) => update(nodeId, { title: e.target.value })}
          />
        </Field>
        <Field label="Link" hint="Opened in the OS browser — http(s) only">
          <input
            className="cv-input cv-mono"
            placeholder="https://…"
            value={d.link ?? ''}
            onChange={(e) => update(nodeId, { link: e.target.value })}
          />
        </Field>
        <Field
          label="Body"
          hint="Supports # headings, - bullets, - [ ] checkboxes, **bold**, `code`, [text](url)"
        >
          <textarea
            className="cv-input cv-mono"
            rows={10}
            value={d.body}
            onChange={(e) => update(nodeId, { body: e.target.value })}
          />
        </Field>
        <div className="cv-row">
          <Field label="Font size">
            <input
              className="cv-input"
              type="number"
              min={9}
              max={40}
              value={d.fontSize}
              onChange={(e) => update(nodeId, { fontSize: Number(e.target.value) })}
            />
          </Field>
          <Field label="Style">
            <select
              className="cv-input"
              value={d.variant}
              onChange={(e) => update(nodeId, { variant: e.target.value as NoteNodeData['variant'] })}
            >
              <option value="plain">{tr('inspector.plainNote')}</option>
              <option value="change">{tr('inspector.changeNote')}</option>
              <option value="sticky">{tr('inspector.stickyNote')}</option>
            </select>
          </Field>
        </div>
        <Field label={tr('bulk.font')}>
          <FontSelect label={tr('bulk.font')} value={d.font} onChange={(font) => update(nodeId, { font })} />
        </Field>
        <div className="cv-row">
          <Field label="Text">
            <input
              className="cv-color"
              type="color"
              value={d.textColor}
              onChange={(e) => update(nodeId, { textColor: e.target.value })}
            />
          </Field>
          <Field label="Background">
            <input
              className="cv-color"
              type="color"
              value={d.background}
              onChange={(e) => update(nodeId, { background: e.target.value })}
            />
          </Field>
          <Field label="Border">
            <input
              className="cv-color"
              type="color"
              value={d.borderColor}
              onChange={(e) => update(nodeId, { borderColor: e.target.value })}
            />
          </Field>
        </div>
        <label className="cv-check">
          <input
            type="checkbox"
            checked={d.locked}
            onChange={(e) => update(nodeId, { locked: e.target.checked })}
          />
          {tr('inspector.lockThisNote')}
        </label>
      </>
    );
  }

  const d = node.data as DeviceNodeData;
  // A section, a boundary and a plain shape are drawn like devices and are
  // none: there is nothing to open a session on, back up, look for or ask
  // who its neighbours are, and with no check on it no status to give. A
  // section or boundary nobody checks has no ports or checks to show either:
  // what is left is what it is called, how it looks and its notes.
  const shape = isShape(node);
  const tabs = isContainer(node) && !hasCheck ? CONTAINER_TABS : INSPECTOR_TABS;
  // The tab chosen stays chosen for the next device; here it is the first
  // of the ones this object has.
  const tab = tabs.includes(chosenTab) ? chosenTab : tabs[0]!;
  // A shape has what a drawn area has: a name, what it is, its colours and
  // notes. A device's fields are there only on one that has already been
  // told something about a device, so that it can be read and cleared.
  const deviceForm = !shape || told || fieldsOf === nodeId;
  // What a saved credential is named after, so the vault list is readable on
  // a machine holding several projects.
  const deviceLabel = d.hostname?.trim() || d.label?.trim() || d.addresses?.[0]?.address || '';
  // What it is called on the diagram, in the lists and in the drawer, and so
  // in the heading over it.
  const shownName = d.label?.trim() || deviceLabel;
  const auto = deviceColor(d.deviceType, ground);
  const setColor = (key: keyof NonNullable<DeviceNodeData['style']>, value: string) =>
    update(nodeId, { style: { ...d.style, [key]: value } });
  const resetColor = (key: keyof NonNullable<DeviceNodeData['style']>) => {
    const next = { ...d.style };
    delete next[key];
    update(nodeId, { style: next });
  };

  return (
    <>
      <h2 className="cv-inspector-title cv-device-title">
        <span className="cv-device-name" title={shownName}>{shownName || tr('inspector.node')}</span>
        {(!shape || hasCheck) && (
          <span className={`cv-status-word is-${status}`} title={STATUS_LABEL[status]}>
            <span className="cv-count-dot" style={{ background: statusMark(status, 'dark') ?? undefined }} aria-hidden="true" />
            {status === 'unknown' ? tr('inspector.notChecked') : STATUS_LABEL[status]}
          </span>
        )}
      </h2>
      <p className="cv-inspector-sub cv-device-sub">
        <span>{DEVICE_LABEL[d.deviceType] ?? d.deviceType}</span>
        {primaryAddress(d) && <><span aria-hidden="true"> · </span><span className="cv-mono">{primaryAddress(d)}</span></>}
      </p>
      {/* What you do with a device, in one row. */}
      <div className="cv-inspector-actions" role="toolbar" aria-label={tr('inspector.actions')}>
        {!shape && (
          <button type="button" className="cv-btn cv-btn-small" title={tr('ssh.panel')}
            onClick={() => void openSsh(nodeId, d)}>
            {tr('ssh.title')}
          </button>
        )}
        {!shape && (
          <button type="button" className="cv-btn cv-btn-small" title={tr('inspector.backupHint')}
            onClick={() => useStore.getState().requestBackup([{ address: primaryAddress(d), name: deviceLabel, ...(d.sshPort ? { sshPort: d.sshPort } : {}), ...(d.telnetPort ? { telnetPort: d.telnetPort } : {}) }])}>
            {tr('inspector.backup')}
          </button>
        )}
        {!shape && (
          <button type="button" className="cv-btn cv-btn-small" title={tr('inspector.whereIsHint')}
            onClick={() => useStore.getState().requestWhereIs(primaryAddress(d) || d.mac || deviceLabel)}>
            {tr('whereis.find')}
          </button>
        )}
        {isDesktop && (
          <button type="button" className="cv-btn cv-btn-small" data-action="ask-ai-device"
            onClick={() => useStore.getState().askAi(deviceContext(d))}>
            {tr('aiChat.button')}
          </button>
        )}
        {isDesktop && !shape && (
          <button type="button" className="cv-btn cv-btn-small" data-action="diagnose-device" title={tr('diagnose.open')}
            onClick={() => useStore.getState().requestDiagnose({ scope: 'devices', targets: [deviceLabel] }, true)}>
            {tr('diagnose.button')}
          </button>
        )}
        {isDesktop && !shape && (
          <button type="button" className="cv-btn cv-btn-small" data-action="advisories-device" title={tr('advisories.checkDeviceHint')}
            onClick={() => checkAdvisories([advisoryDeviceOf(nodeId, d)])}>
            {tr('advisories.checkDevice')}
          </button>
        )}
        {isDesktop && !shape && (
          <button type="button" className="cv-btn cv-btn-small" data-action="neighbours-device" title={tr('neighbours.buttonHint')}
            onClick={() => openNeighbours(nodeId)}>
            {tr('neighbours.button')}
          </button>
        )}
        {/* The same sections, at a width this rail cannot give. */}
        <button type="button" className="cv-btn cv-btn-small cv-open-drawer"
          onClick={() => useStore.getState().openDrawer({ kind: 'device', nodeId })}>
          {tr('drawer.openDevice')}
        </button>
      </div>
      <InspectorTabs tabs={tabs} />

      {tab === 'status' && <DeviceStatus nodeId={nodeId} data={d} status={status} />}

      {tab === 'identity' && (<>

      <Field label={d.deviceType === 'text' || d.deviceType === 'callout' ? 'Text' : 'Display name'}>
        {d.deviceType === 'text' || d.deviceType === 'callout' ? (
          // A text box or callout keeps its line breaks.
          <textarea
            className="cv-input"
            rows={Math.min(8, Math.max(2, d.label.split('\n').length))}
            value={d.label}
            onChange={(e) => update(nodeId, { label: e.target.value })}
          />
        ) : (
          <input
            className="cv-input"
            value={d.label}
            onChange={(e) => update(nodeId, { label: e.target.value })}
          />
        )}
      </Field>
      <TextStyleFields
        title={tr('inspector.nameText')}
        value={d.labelStyle}
        allowAlign
        defaultColor={DEFAULTS.labelInk}
        defaultBackground={DEFAULTS.labelBackground}
        onChange={(labelStyle) => update(nodeId, { labelStyle })}
      />
      {/* A section can be a logical boundary with an identifier. */}
      {d.deviceType === 'zone' && (
        <div className="cv-row">
          <Field label="Boundary">
            <select
              className="cv-input"
              value={d.boundaryKind ?? ''}
              onChange={(e) =>
                update(nodeId, {
                  boundaryKind: isBoundaryKind(e.target.value) ? e.target.value : undefined,
                })
              }
            >
              <option value="">{tr('inspector.plainSection')}</option>
              {BOUNDARY_KINDS.map((k) => (
                <option key={k} value={k}>
                  {BOUNDARIES[k].label}
                </option>
              ))}
            </select>
          </Field>
          {isBoundaryKind(d.boundaryKind) && (
            <Field
              label="Identifier"
              hint={boundaryIdProblem(d.boundaryKind, d.boundaryId) ?? BOUNDARIES[d.boundaryKind].hint}
            >
              <input
                className="cv-input cv-mono"
                value={d.boundaryId ?? ''}
                spellCheck={false}
                aria-invalid={Boolean(boundaryIdProblem(d.boundaryKind, d.boundaryId))}
                onChange={(e) => update(nodeId, { boundaryId: e.target.value })}
              />
            </Field>
          )}
        </div>
      )}
      <div className="cv-row">
        <Field label={shape ? tr('inspector.shapeKind') : 'Device type'} hint={whySays(d.evidence, 'class') ?? undefined}>
          <select
            className="cv-input"
            value={d.deviceType}
            onChange={(e) => update(nodeId, { deviceType: e.target.value as DeviceType })}
          >
            {Object.entries(DEVICE_LABEL).map(([k, v]) => (
              <option key={k} value={k}>
                {v}
              </option>
            ))}
          </select>
        </Field>
        {deviceForm && <Field label="Role" hint={d.roleEvidence ? `A crawl decided this: ${d.roleEvidence}` : undefined}>
          <input
            className="cv-input"
            value={d.role ?? ''}
            // A role typed by hand is the operator's; the crawl's reasons no
            // longer describe it.
            onChange={(e) => update(nodeId, { role: e.target.value, roleEvidence: undefined })}
          />
        </Field>}
      </div>
      {deviceForm && (<>
      <div className="cv-row">
        <Field label="Vendor">
          <input
            className="cv-input"
            value={d.vendor ?? ''}
            onChange={(e) => update(nodeId, { vendor: e.target.value })}
          />
        </Field>
        <Field label="Model" hint={whySays(d.evidence, 'platform') ?? undefined}>
          <input
            className="cv-input"
            value={d.model ?? ''}
            onChange={(e) => update(nodeId, { model: e.target.value })}
          />
        </Field>
      </div>
      <div className="cv-row">
        <Field label="Rack units" hint="0 for zero-U">
          <input
            className="cv-input"
            type="number"
            min={0}
            value={d.rackUnits ?? ''}
            onChange={(e) =>
              update(nodeId, { rackUnits: e.target.value === '' ? undefined : Math.max(0, Math.floor(Number(e.target.value))) })
            }
          />
        </Field>
      </div>
      <div className="cv-row">
        <Field label="Hostname" hint={whySays(d.evidence, 'hostname') ?? undefined}>
          <input
            className="cv-input"
            value={d.hostname ?? ''}
            onChange={(e) => update(nodeId, { hostname: e.target.value })}
          />
        </Field>
        <Field label="Rack / room">
          <input
            className="cv-input"
            value={d.rack ?? ''}
            onChange={(e) => update(nodeId, { rack: e.target.value })}
          />
        </Field>
      </div>
      {/* The serial is the number an RMA, a support contract and a licence
          are all keyed on, and the one piece of inventory that cannot be
          worked out from anything else on the diagram. A crawl fills it in
          where the device will say it. */}
      <div className="cv-row">
        <Field
          label="Serial number"
          // A stack is one device with several boxes in it, so this is a list.
          // The count is shown rather than assumed: an operator who expects
          // four members and sees three has found something.
          hint={
            serialCount(d.serial) > 1
              ? `${serialCount(d.serial)} chassis — a stack or a pair`
              : 'Several, comma-separated, for a stack'
          }
        >
          <input
            className="cv-input cv-mono"
            value={d.serial ?? ''}
            spellCheck={false}
            placeholder={tr('inspector.foc1932x0aaFoc1932x0bb')}
            onChange={(e) => update(nodeId, { serial: e.target.value })}
          />
        </Field>
        <Field label="Asset tag">
          <input
            className="cv-input cv-mono"
            value={d.assetTag ?? ''}
            spellCheck={false}
            onChange={(e) => update(nodeId, { assetTag: e.target.value })}
          />
        </Field>
      </div>
      {/* What discovery proved, in the panel rather than only in the
          results table it came from. Every one of these is filled in by a
          ping sweep or a crawl and every one is still editable — a value
          someone corrects by hand is theirs, and the fields say where the
          machine's version came from. */}
      <div className="cv-row">
        <Field label="MAC address" hint="Read from the ARP table, or from a switch's port">
          <input
            className="cv-input cv-mono"
            value={d.mac ?? ''}
            spellCheck={false}
            placeholder="74:56:3c:00:00:01"
            onChange={(e) => update(nodeId, { mac: e.target.value })}
          />
        </Field>
        <Field label="VLAN" hint="Where a switch reported one">
          <input
            className="cv-input cv-mono"
            value={d.vlan ?? ''}
            spellCheck={false}
            onChange={(e) => update(nodeId, { vlan: e.target.value })}
          />
        </Field>
      </div>
      <div className="cv-row">
        <Field label="Software" hint="What the device said it is running">
          <input
            className="cv-input"
            value={d.osVersion ?? ''}
            onChange={(e) => update(nodeId, { osVersion: e.target.value })}
          />
        </Field>
      </div>
      {/* A stack is one device on a diagram and several boxes an RMA
          is raised against, so the members are shown with their own serials.
          Only for a device that reported one — which is most of them not. */}
      {(d.stackKind || d.stackMembers) && (
        <div className="cv-row">
          <Field
            label="Stack or chassis pair"
            hint={
              d.stackUnverified
                ? 'Read by a parser that has not yet met this hardware — check it against the device'
                : undefined
            }
          >
            <input
              className="cv-input"
              value={d.stackKind ?? ''}
              onChange={(e) => update(nodeId, { stackKind: e.target.value })}
            />
          </Field>
          <Field label="Members" hint="Number, role and serial, one per line">
            <textarea
              className="cv-input cv-mono"
              rows={Math.min(6, Math.max(2, (d.stackMembers ?? '').split('\n').length))}
              value={d.stackMembers ?? ''}
              spellCheck={false}
              onChange={(e) => update(nodeId, { stackMembers: e.target.value })}
            />
          </Field>
        </div>
      )}
      <div className="cv-row">
        <Field label="Open ports" hint="What answered a connection during the sweep">
          <input
            className="cv-input cv-mono"
            value={d.openPorts ?? ''}
            spellCheck={false}
            placeholder={tr('inspector.22Ssh443Https')}
            onChange={(e) => update(nodeId, { openPorts: e.target.value })}
          />
        </Field>
        {d.dnsName && (
          <Field label="DNS name" hint="What reverse DNS calls its address">
            <input className="cv-input cv-mono" value={d.dnsName} readOnly />
          </Field>
        )}
        <Field label="Found by" hint="Who said all this">
          <input
            className="cv-input"
            value={d.discoveredVia ?? ''}
            onChange={(e) => update(nodeId, { discoveredVia: e.target.value })}
          />
        </Field>
      </div>
      {/* Saved credentials a crawl tries on this device first. Ids only. */}
      <div className="cv-row">
        <Field label="Log in with" hint="A saved SSH credential to try on this device before the crawl's own">
          <SavedCredentialSelect kind="ssh" label="Saved SSH credential for this device" value={d.sshCredentialId}
            onChange={(id) => update(nodeId, { sshCredentialId: id })} />
        </Field>
        <Field label="SNMP with" hint="A saved SNMP credential to try on this device first">
          <SavedCredentialSelect kind="snmp" label="Saved SNMP credential for this device" value={d.snmpCredentialId}
            onChange={(id) => update(nodeId, { snmpCredentialId: id })} />
        </Field>
      </div>
      <DevicePorts nodeId={nodeId} data={d} />
      {/* And the other half — typing one here, rather than only being
          able to choose one that somebody has already built in Settings. */}
      <details className="cv-cred-overrides">
        <summary>{tr('inspector.itsOwnUsernameAnd')}</summary>
        <CredentialOverride kind="ssh" device={deviceLabel} credentialId={d.sshCredentialId}
          testAddress={d.addresses?.find((a) => a.isPrimary)?.address ?? d.addresses?.[0]?.address}
          testPort={d.sshPort}
          onChange={(id) => update(nodeId, { sshCredentialId: id })} />
        <CredentialOverride kind="snmp" device={deviceLabel} credentialId={d.snmpCredentialId}
          onChange={(id) => update(nodeId, { snmpCredentialId: id })} />
      </details>
      <WindowsTransport address={primaryAddress(d)} deviceType={d.deviceType} credentialId={d.sshCredentialId}
        onOpen={isDesktop ? () => void openWindows(nodeId, d) : undefined} />
      {d.inventory && <InventorySection inventory={d.inventory} uptimeWhy={whySays(d.evidence, 'uptime')} readInPart={d.readInPart} />}
      {/* Commands this device gets on top of the Backups tab's global
          list. Only commands that read are ever run; anything else is refused
          before a connection opens. Deliberately no placeholder — nothing
          ships pre-filled. */}
      <div className="cv-row">
        <Field label="Show commands" hint="Run for this device only, on top of the global list in Backups — one per line">
          <textarea
            className="cv-input cv-mono"
            rows={3}
            value={d.showCommands ?? ''}
            spellCheck={false}
            onChange={(e) => update(nodeId, { showCommands: e.target.value })}
          />
        </Field>
      </div>
      </>)}
      <div className="cv-row">
        {!shape && <ColorField label="Icon" value={d.style?.iconColor ?? auto} isSet={!!d.style?.iconColor}
          onChange={(v) => setColor('iconColor', v)} onReset={() => resetColor('iconColor')} />}
        <ColorField label="Background" value={d.style?.background ?? auto} isSet={!!d.style?.background}
          onChange={(v) => setColor('background', v)} onReset={() => resetColor('background')} />
        <ColorField label="Border" value={d.style?.border ?? auto} isSet={!!d.style?.border}
          onChange={(v) => setColor('border', v)} onReset={() => resetColor('border')} />
      </div>
      {/* This device's glyph, outline or solid, or the page's choice. */}
      {!shape && <Field label="Glyph">
        <select
          className="cv-input"
          value={d.style?.glyphVariant ?? ''}
          onChange={(e) => {
            const v = e.target.value;
            if (v === 'outline' || v === 'solid') update(nodeId, { style: { ...d.style, glyphVariant: v } });
            else resetColor('glyphVariant');
          }}
        >
          <option value="">{tr('inspector.asThePageDraws')}</option>
          <option value="outline">{tr('inspector.outline')}</option>
          <option value="solid">{tr('inspector.solidTile')}</option>
        </select>
      </Field>}
      <Field label="Tags" hint="Comma separated">
        <input
          className="cv-input"
          value={d.tags.join(', ')}
          onChange={(e) =>
            update(nodeId, {
              tags: e.target.value
                .split(',')
                .map((t) => t.trim())
                .filter(Boolean),
            })
          }
        />
      </Field>

      <div className="cv-checks">
        {tabs !== CONTAINER_TABS && <label className="cv-check">
          <input
            type="checkbox"
            checked={d.showDetails}
            onChange={(e) => update(nodeId, { showDetails: e.target.checked })}
          />
          {tr('inspector.showAddressAndStatus')}
        </label>}
        <label className="cv-check">
          <input
            type="checkbox"
            checked={d.locked}
            onChange={(e) => update(nodeId, { locked: e.target.checked })}
          />
          {tr('inspector.lockPosition')}
        </label>
        {tabs !== CONTAINER_TABS && (<><label className="cv-check">
          <input
            type="checkbox"
            data-field="starred"
            checked={Boolean(d.starred)}
            onChange={(e) => update(nodeId, { starred: e.target.checked || undefined })}
          />
          {tr('inspector.starred')}
        </label>
        <label className="cv-check">
          <input
            type="checkbox"
            checked={d.maintenance}
            onChange={(e) => update(nodeId, { maintenance: e.target.checked })}
          />
          {tr('inspector.maintenanceSuppressStatus')}
        </label></>)}
        {/* An HA pair or cluster discovery cannot see. Discovery never
            writes this, so a re-crawl never unticks it. */}
        {deviceForm && <label
          className="cv-check"
          title={tr('inspector.drawsTheStackedGlyph')}
        >
          <input
            type="checkbox"
            checked={Boolean(d.ha)}
            onChange={(e) => update(nodeId, { ha: e.target.checked })}
          />
          {tr('inspector.haPairOrCluster')}
        </label>}
        {d.haPair && (
          <p className="cv-help" data-hint="ha-pair-found">
            {tr(`inspector.haFound.${d.haPair.kind}`, { name: d.haPair.name ?? '', peers: d.haPair.peers.join(', ') || tr('inspector.haPeerUnknown') })}
          </p>
        )}
      </div>

      <LayerPicker
        on={d.layers}
        onChange={(layers) => update(nodeId, { layers })}
      />
      </>)}

      {tab === 'ports' && (<>
        {/* What the shape brought with it, all editable. The port names
            are offered when a link's port label is typed. */}
        <div className="cv-row">
          <Field label="Ports">
            <input
              className="cv-input"
              type="number"
              min={0}
              value={d.portCount ?? ''}
              onChange={(e) =>
                update(nodeId, { portCount: e.target.value === '' ? undefined : Math.max(0, Math.floor(Number(e.target.value))) })
              }
            />
          </Field>
          <Field label="Port naming" hint="{n} is the port number">
            <input
              className="cv-input cv-mono"
              value={d.portNaming ?? ''}
              spellCheck={false}
              placeholder="Port {n}"
              onChange={(e) => update(nodeId, { portNaming: e.target.value })}
            />
          </Field>
        </div>
        <div className="cv-row">
        <Field label="Connects to" hint="The switch and port it was learned on">
          <input
            className="cv-input cv-mono"
            value={d.switchPort ?? ''}
            spellCheck={false}
            placeholder={tr('inspector.labCoreSw1Gi1')}
            onChange={(e) => update(nodeId, { switchPort: e.target.value })}
          />
        </Field>
        </div>
        <NeighboursSection nodeId={nodeId} />
      </>)}

      {tab === 'checks' && (<>
        <AddressList nodeId={nodeId} />
        <ProbeList objectKind="node" objectId={nodeId} />
      </>)}

      {tab === 'notes' && (<>
      <Field label="Notes">
        <textarea
          className="cv-input"
          rows={3}
          value={d.notes ?? ''}
          onChange={(e) => update(nodeId, { notes: e.target.value })}
        />
      </Field>
      <Field label="Link" hint="A runbook, a vendor portal, a ticket — opened in the OS browser">
        <input
          className="cv-input cv-mono"
          placeholder="https://…"
          value={d.link ?? ''}
          onChange={(e) => update(nodeId, { link: e.target.value })}
        />
      </Field>
        <CommentsSection threads={d.comments} onChange={(next, label) => useStore.getState().setComments(nodeId, next, label)} />
        <AttachmentsSection nodeId={nodeId} data={d} />
      </>)}
    </>
  );
}

const INSPECTOR_TABS: InspectorTab[] = ['status', 'identity', 'ports', 'checks', 'notes'];
/** What a section or a boundary has to show: no status, ports or checks. */
const CONTAINER_TABS: InspectorTab[] = ['identity', 'notes'];

/** The inspector's tabs for a device, or the fewer a container has. Arrows
 *  and Home/End walk them. */
function InspectorTabs({ tabs }: { tabs: InspectorTab[] }) {
  const chosen = useStore((s) => s.inspectorTab);
  const tab = tabs.includes(chosen) ? chosen : tabs[0]!;
  const setTab = useStore((s) => s.setInspectorTab);
  return (
    <div
      className="cv-tabs cv-inspector-tabs"
      role="tablist"
      aria-label={tr('inspector.tabs')}
      onKeyDown={(e) => {
        if (!['ArrowLeft', 'ArrowRight', 'Home', 'End'].includes(e.key)) return;
        const at = tabs.indexOf(tab);
        const next = e.key === 'Home' ? 0 : e.key === 'End' ? tabs.length - 1 : (at + (e.key === 'ArrowRight' ? 1 : -1) + tabs.length) % tabs.length;
        e.preventDefault();
        setTab(tabs[next]!);
        (e.currentTarget.querySelectorAll<HTMLButtonElement>('button[role="tab"]')[next])?.focus();
      }}
    >
      {tabs.map((id) => (
        <button
          key={id}
          type="button"
          role="tab"
          aria-selected={tab === id}
          tabIndex={tab === id ? 0 : -1}
          className={tab === id ? 'is-active' : ''}
          onClick={() => setTab(id)}
        >
          {tr(`inspector.tab.${id}`)}
        </button>
      ))}
    </div>
  );
}

function primaryAddress(d: DeviceNodeData): string {
  const list = d.addresses ?? [];
  return (list.find((a) => a.isPrimary) ?? list[0])?.address ?? '';
}

/**
 * The Status tab: what you want to know first about a device, read
 * rather than edited — its address, the last check and what it said, what it
 * is plugged into, who said so, what it is, and its serial — then the recent
 * status strip. Every value here is also somewhere it can be changed.
 */
function DeviceStatus({ nodeId, data: d, status }: { nodeId: string; data: DeviceNodeData; status: HealthStatus }) {
  const probes = useStore((s) => s.doc.probes);
  const runtime = useRuntimeSlowly();
  const pages = useStore((s) => s.doc.pages);
  const own = probes.filter((p) => p.objectId === nodeId);
  const deciding = decidingProbe(own, runtime);
  const live = deciding ? runtime.get(deciding.id) : undefined;
  const lastMs = Math.max(live?.lastSuccessMs ?? 0, live?.lastFailureMs ?? 0);
  // What the checks said of it when they last ran, where they say nothing now.
  const lastChecks = useLastChecks();
  const times = useTimes();
  const said = lastSaidOf(lastChecks, nodeId);
  const lastCheck = own.length === 0
    ? tr('inspector.status.noCheck')
    : lastMs === 0
      ? said && lastChecks
        ? tr('inspector.status.lastStood', { status: STATUS_LABEL[said], when: times.when(lastChecks.checkedAt, false) })
        : tr('inspector.status.notYet')
      // eslint-disable-next-line react-hooks/purity -- elapsed time as of this render; live results re-render it
      : `${shortDuration(Date.now() - lastMs)} ${tr('inspector.status.ago')}${live?.lastSummary ? ` · ${resultOf(deciding, own, live.lastSummary)}` : ''}`;
  // Its cables only: what it manages or is managed by, and its way out, are
  // not sockets it is plugged into.
  const plugged = pluggedInto(nodeId, pages);
  const platform = [d.vendor, d.model, d.osVersion].map((v) => v?.trim()).filter(Boolean).join(' · ');
  // The device against its group's golden configurations, as last judged;
  // judged once here when nothing has judged them yet this session.
  const [verdicts] = useKept(baselineVerdicts);
  // A moment after the panel is shown, not in the turn that shows it:
  // judging reads every device of the project, and on a large one that
  // was a tenth of the frame in which a press selected the device.
  useEffect(() => {
    if (!isDesktop || baselineVerdicts.get() !== null) return;
    const later = window.setTimeout(() => void judgeBaselinesNow(), 250);
    return () => window.clearTimeout(later);
  }, []);
  const golden = verdicts ? baselineSummary(verdictsFor(verdicts, d)) : '';
  const rows: [string, string, boolean][] = [
    [tr('inspector.status.address'), primaryAddress(d), true],
    [tr('inspector.status.lastCheck'), lastCheck, false],
    [tr('inspector.status.pluggedInto'), plugged.slice(0, 6).join(' · ') + (plugged.length > 6 ? ` · +${plugged.length - 6}` : ''), false],
    // Who administers it over the network, where a crawl was told: said
    // here whether or not a cable between the two is known.
    ...(d.managedBy ? [[tr('inspector.status.managedBy'), d.managedBy, false] as [string, string, boolean]] : []),
    [tr('inspector.status.seenBy'), d.discoveredVia ?? '', false],
    // The last run that read it was cut short: its tables are partial.
    ...(d.readInPart ? [[tr('inspector.status.lastRead'), incompleteNote(d.readInPart), false] as [string, string, boolean]] : []),
    [tr('inspector.status.platform'), platform, false],
    [tr('inspector.status.serial'), d.serial ?? '', true],
    [tr('baselines.inspector'), golden, false],
  ];
  return (
    <>
      <dl className="cv-kv" data-region="device-status" data-status={status}>
        {rows.map(([k, v, mono]) => (
          <div key={k} className="cv-kv-row">
            <dt>{k}</dt>
            <dd className={mono ? 'cv-mono' : undefined}>{v || '—'}</dd>
          </div>
        ))}
      </dl>
      <StatusStrip nodeId={nodeId} />
    </>
  );
}

function AddressList({ nodeId }: { nodeId: string }) {
  const node = useStore((s) => pageNodeById(activePage(s.doc), nodeId));
  // A person's edit: a step to undo, typing in one field being one.
  const update = useStore((s) => s.editNodeData);
  const d = node?.data as DeviceNodeData | undefined;
  if (!d) return null;
  const addresses = d.addresses ?? [];

  const set = (next: DeviceNodeData['addresses']) => update(nodeId, { addresses: next });

  return (
    <section className="cv-section">
      <h3>
        Addresses
        <button
          type="button"
          className="cv-btn cv-btn-small"
          onClick={() =>
            set([
              ...addresses,
              { id: uid(), label: 'Management', address: '', isPrimary: addresses.length === 0 },
            ])
          }
        >
          {tr('inspector.addAddress')}
        </button>
      </h3>
      {addresses.length === 0 && (
        <p className="cv-help">{tr('inspector.noAddressesYetAdd')}</p>
      )}
      {addresses.map((a, i) => (
        <div className="cv-addr" key={a.id}>
          <input
            className="cv-input cv-addr-label"
            aria-label={tr('inspector.addressLabel')}
            title={a.label || undefined}
            // As wide as an interface's name asks for, and then on a line of
            // its own: three labels cut alike read as one.
            style={{ '--label-ch': a.label.length } as React.CSSProperties}
            value={a.label}
            placeholder={tr('inspector.label')}
            onChange={(e) => {
              const next = [...addresses];
              next[i] = { ...a, label: e.target.value };
              set(next);
            }}
          />
          <input
            className="cv-input cv-mono"
            value={a.address}
            placeholder={tr('inspector.1010101')}
            aria-label={tr('inspector.address')}
            onChange={(e) => {
              const next = [...addresses];
              next[i] = { ...a, address: e.target.value };
              set(next);
            }}
          />
          <span className="cv-row-actions">
            <button
              type="button"
              className={`cv-btn cv-btn-small ${a.isPrimary ? 'is-active' : ''}`}
              title={tr('inspector.markAsThePrimary')}
              onClick={() => set(addresses.map((x, j) => ({ ...x, isPrimary: j === i })))}
            >
              Primary
            </button>
            <button
              type="button"
              className="cv-btn cv-btn-small is-danger"
              onClick={() => set(addresses.filter((_, j) => j !== i))}
            >
              Remove
            </button>
          </span>
        </div>
      ))}
    </section>
  );
}

function ProbeList({ objectKind, objectId }: { objectKind: 'node' | 'link'; objectId: string }) {
  const meta = useStore((s) => s.meta)!;
  // See DeviceNode: filtering inside the selector allocates a new array per
  // read and loops forever under useSyncExternalStore.
  const allProbes = useStore((s) => s.doc.probes);
  const probes = useMemo(
    () => allProbes.filter((p) => p.objectId === objectId),
    [allProbes, objectId],
  );
  const upsert = useStore((s) => s.editProbe);
  const remove = useStore((s) => s.dropProbe);
  const templates = useStore((s) => s.doc.probeTemplates) ?? [];

  // Start a new node probe on the address the node already carries. Leaving it
  // blank means "Add probe" produces something that checks nothing, which
  // reads as the app being broken rather than as a field left to fill in.
  const suggestedTarget = useStore((s) => {
    if (objectKind !== 'node') return '';
    const data = pageNodeById(activePage(s.doc), objectId)?.data as DeviceNodeData | undefined;
    const addrs = data?.addresses ?? [];
    return (addrs.find((a) => a.isPrimary) ?? addrs[0])?.address ?? '';
  });

  return (
    <section className="cv-section">
      <h3>
        Probes
        <button
          type="button"
          className="cv-btn cv-btn-small"
          onClick={() => upsert(newProbe(objectKind, objectId, meta.id, suggestedTarget))}
        >
          {tr('inspector.addProbe')}
        </button>
        {objectKind === 'node' && templates.length > 0 && (
          <select
            className="cv-input cv-probe-template-pick"
            aria-label={tr('inspector.addAProbeFrom')}
            value=""
            onChange={(e) => {
              const t = templates.find((x) => x.id === e.target.value);
              if (t) upsert(probeFromTemplate(t, 'node', objectId, meta.id, suggestedTarget, uid()));
            }}
          >
            <option value="">{tr('inspector.fromATemplate')}</option>
            {templates.map((t) => <option key={t.id} value={t.id}>{t.name}</option>)}
          </select>
        )}
      </h3>
      {probes.length === 0 && (
        <p className="cv-help">
          {tr('inspector.noProbesConfiguredNothing')}
        </p>
      )}
      {probes.map((p) => (
        <ProbeEditor key={p.id} probe={p} onChange={upsert} onRemove={() => remove(p.id)} />
      ))}
    </section>
  );
}

function ProbeEditor({
  probe,
  onChange,
  onRemove,
}: {
  probe: Probe;
  onChange: (p: Probe) => void;
  onRemove: () => void;
}) {
  const runtime = useStore((s) => s.runtime.get(probe.id));
  const testNow = useStore((s) => s.testNow);
  const [testing, setTesting] = useState(false);
  const [result, setResult] = useState<string | null>(null);
  const [open, setOpen] = useState(true);
  // The name to save this check under as a template.
  const [templateName, setTemplateName] = useState<string | null>(null);
  const saveTemplate = useStore((s) => s.saveProbeTemplate);

  const patch = (over: Partial<Probe>) => onChange({ ...probe, ...over });

  const runTest = async () => {
    setTesting(true);
    setResult(null);
    try {
      const r = await testNow(probe);
      setResult(`${r.outcome === 'success' || r.outcome === 'restarted' ? 'OK' : 'Failed'} — ${r.summary}`);
    } catch (err) {
      setResult(err instanceof Error ? err.message : String(err));
    } finally {
      setTesting(false);
    }
  };

  return (
    <div className="cv-probe">
      <div className="cv-probe-head">
        <button type="button" className="cv-probe-toggle" onClick={() => setOpen(!open)}>
          <ChromeIcon name={open ? 'chevron-down' : 'chevron-right'} size={12} />
        </button>
        <input
          className="cv-input cv-probe-name"
          value={probe.name}
          onChange={(e) => patch({ name: e.target.value })}
        />
        {runtime && (
          <span className="cv-status-chip" style={{ background: STATUS_COLOR[runtime.status], color: chipInk(STATUS_COLOR[runtime.status]) }}>
            {STATUS_GLYPH[runtime.status]} {STATUS_LABEL[runtime.status]}
          </span>
        )}
        <span className="cv-row-actions">
          <button type="button" className="cv-btn cv-btn-small" title={tr('inspector.saveTheseSettingsTo')}
            onClick={() => setTemplateName(templateName === null ? probe.name : null)}>
            {tr('inspector.saveAsTemplate')}
          </button>
          <button type="button" className="cv-btn cv-btn-small is-danger" onClick={onRemove}>
            Remove
          </button>
        </span>
      </div>
      {templateName !== null && (
        <form
          className="cv-row cv-row-tight cv-probe-template-save"
          onSubmit={(e) => {
            e.preventDefault();
            if (!templateName.trim()) return;
            saveTemplate(templateFromProbe(probe, templateName, uid()));
            useStore.getState().setStatusMessage(`Saved ${templateName.trim()} as a template.`);
            setTemplateName(null);
          }}
        >
          <input className="cv-input" aria-label={tr('inspector.templateName')} value={templateName} autoFocus
            onChange={(e) => setTemplateName(e.target.value)} />
          <button type="submit" className="cv-btn cv-btn-small" disabled={!templateName.trim()}>{tr('inspector.save')}</button>
        </form>
      )}

      {open && (
        <div className="cv-probe-body">
          <ProbeHistory probeId={probe.id} />
          <div className="cv-row">
            <Field label="Type">
              <select
                className="cv-input"
                value={probe.kind}
                onChange={(e) => {
                  // The port goes with the type: the one the field shows
                  // is the one the check is run on.
                  const kind = e.target.value as ProbeKind;
                  patch({ kind, tcpPort: portForKind(probe.kind, probe.tcpPort, kind) });
                }}
              >
                <option value="icmp">{tr('inspector.icmpPing')}</option>
                <option value="tcp">{tr('inspector.tcpPortConnect')}</option>
                <option value="dns">{tr('inspector.dnsResolution')}</option>
                <option value="http">{tr('inspector.httpGet')}</option>
                <option value="https">{tr('inspector.httpsGet')}</option>
                <option value="udp">{tr('inspector.udpServiceReply')}</option>
                <option value="snmp">{tr('inspector.snmpUptime')}</option>
                <option value="manual">{tr('inspector.manualDisabled')}</option>
              </select>
            </Field>
            <Field label="Target">
              <input
                className="cv-input cv-mono"
                value={probe.target}
                placeholder="10.10.10.1"
                onChange={(e) => patch({ target: e.target.value })}
              />
            </Field>
            {(probe.kind === 'tcp' || probe.kind === 'http' || probe.kind === 'https' || probe.kind === 'udp') && (
              <Field label="Port">
                <input
                  className="cv-input"
                  type="number"
                  min={1}
                  max={65535}
                  value={probe.tcpPort ?? defaultPort(probe.kind)}
                  onChange={(e) => patch({ tcpPort: Number(e.target.value) })}
                />
              </Field>
            )}
          </div>

          {(probe.kind === 'http' || probe.kind === 'https') && (
            <div className="cv-row">
              <Field label="Path">
                <input
                  className="cv-input cv-mono"
                  value={probe.httpPath ?? '/'}
                  placeholder={tr('inspector.health')}
                  onChange={(e) => patch({ httpPath: e.target.value })}
                />
              </Field>
              {probe.kind === 'https' && (
                <label className="cv-check cv-check-inline">
                  <input
                    type="checkbox"
                    checked={probe.ignoreCertErrors ?? false}
                    onChange={(e) => patch({ ignoreCertErrors: e.target.checked })}
                  />
                  {tr('inspector.ignoreCertificateErrors')}
                </label>
              )}
            </div>
          )}

          {(probe.kind === 'http' || probe.kind === 'https') && (
            <div className="cv-row">
              <Field label="Expected text in response">
                <input
                  className="cv-input cv-mono"
                  value={probe.expectedBody ?? ''}
                  placeholder={tr('inspector.applicationOkBlankChecks')}
                  onChange={(e) => patch({ expectedBody: e.target.value || null })}
                />
              </Field>
            </div>
          )}

          {/* What a UDP check sends, so the service has something to answer. */}
          {probe.kind === 'udp' && (
            <div className="cv-row">
              <Field label="Send" hint="A reply proves the service is there. No reply means ignored or filtered — UDP cannot tell which.">
                <select
                  className="cv-input"
                  value={['dns', 'ntp', ''].includes(probe.udpPayload ?? '') ? (probe.udpPayload ?? '') : 'hex'}
                  onChange={(e) => patch({ udpPayload: e.target.value === 'hex' ? '00' : e.target.value || null })}
                >
                  <option value="dns">{tr('inspector.aDnsQuery')}</option>
                  <option value="ntp">{tr('inspector.anNtpTimeRequest')}</option>
                  <option value="">{tr('inspector.anEmptyDatagram')}</option>
                  <option value="hex">{tr('inspector.bytesInHex')}</option>
                </select>
              </Field>
              {!['dns', 'ntp', ''].includes(probe.udpPayload ?? '') && (
                <Field label="Hex bytes">
                  <input
                    className="cv-input cv-mono"
                    value={probe.udpPayload ?? ''}
                    onChange={(e) => patch({ udpPayload: e.target.value })}
                  />
                </Field>
              )}
            </div>
          )}

          {/* Uptime over SNMP, with a saved credential by id. */}
          {probe.kind === 'snmp' && (
            <div className="cv-row">
              <Field label="SNMP credential" hint="Reads sysUpTime. A restart since the last check shows as a warning.">
                <SavedCredentialSelect
                  kind="snmp"
                  label="Saved SNMP credential for this check"
                  value={probe.snmpCredentialId ?? undefined}
                  onChange={(id) => patch({ snmpCredentialId: id ?? null })}
                />
              </Field>
            </div>
          )}

          {/* Ask one server directly rather than this machine's resolver. */}
          {probe.kind === 'dns' && (
            <div className="cv-row">
              <Field label="Ask this server" hint="Blank uses this machine's own resolver">
                <input
                  className="cv-input cv-mono"
                  value={probe.dnsServer ?? ''}
                  placeholder="192.0.2.53"
                  onChange={(e) => patch({ dnsServer: e.target.value || null })}
                />
              </Field>
              {probe.dnsServer && (
                <Field label="Record">
                  <select
                    className="cv-input"
                    value={probe.dnsRecord ?? 'A'}
                    onChange={(e) => patch({ dnsRecord: e.target.value })}
                  >
                    {['A', 'AAAA', 'CNAME', 'MX', 'NS', 'PTR', 'SOA', 'SRV', 'TXT'].map((r) => (
                      <option key={r} value={r}>{r}</option>
                    ))}
                  </select>
                </Field>
              )}
            </div>
          )}

          {probe.kind === 'dns' && (
            <div className="cv-row">
              <Field label="Expected address">
                <input
                  className="cv-input cv-mono"
                  value={probe.expectedAddress ?? ''}
                  placeholder={tr('inspector.10203040')}
                  onChange={(e) => patch({ expectedAddress: e.target.value || null })}
                />
              </Field>
            </div>
          )}

          <div className="cv-row">
            <Field label="Interval (s)">
              <input
                className="cv-input"
                type="number"
                min={1}
                value={probe.intervalSeconds}
                onChange={(e) => patch({ intervalSeconds: Number(e.target.value) })}
              />
            </Field>
            <Field label="Timeout (ms)">
              <input
                className="cv-input"
                type="number"
                min={100}
                step={100}
                value={probe.timeoutMs}
                onChange={(e) => patch({ timeoutMs: Number(e.target.value) })}
              />
            </Field>
            <Field label="Warn above (ms)">
              <input
                className="cv-input"
                type="number"
                min={1}
                value={probe.warningLatencyMs ?? ''}
                onChange={(e) =>
                  patch({ warningLatencyMs: e.target.value ? Number(e.target.value) : null })
                }
              />
            </Field>
          </div>

          <div className="cv-row">
            <Field label="Fail after" hint="consecutive failures">
              <input
                className="cv-input"
                type="number"
                min={1}
                value={probe.failureThreshold}
                onChange={(e) => patch({ failureThreshold: Number(e.target.value) })}
              />
            </Field>
            <Field label="Recover after" hint="consecutive successes">
              <input
                className="cv-input"
                type="number"
                min={1}
                value={probe.recoveryThreshold}
                onChange={(e) => patch({ recoveryThreshold: Number(e.target.value) })}
              />
            </Field>
          </div>

          <div className="cv-checks">
            <label className="cv-check">
              <input
                type="checkbox"
                checked={probe.enabled}
                onChange={(e) => patch({ enabled: e.target.checked })}
              />
              Enabled
            </label>
            <label className="cv-check">
              <input
                type="checkbox"
                checked={probe.isPrimary}
                onChange={(e) => patch({ isPrimary: e.target.checked })}
              />
              {tr('inspector.primaryProbeForThis')}
            </label>
            <label className="cv-check">
              <input
                type="checkbox"
                checked={probe.maintenance}
                onChange={(e) => patch({ maintenance: e.target.checked })}
              />
              Maintenance
            </label>
          </div>

          <div className="cv-probe-actions">
            <button
              type="button"
              className="cv-btn"
              onClick={runTest}
              disabled={testing || !probe.target}
              title={tr('inspector.runsThisCheckOnce')}
            >
              {testing ? 'Testing…' : 'Test now'}
            </button>
            {result && <span className="cv-probe-result cv-mono">{result}</span>}
          </div>

          {runtime?.lastSummary && (
            <p className="cv-help cv-mono">
              Live: {runtime.lastSummary}
              {runtime.consecutiveFailures > 0 && ` · ${missedInWords(runtime)}`}
            </p>
          )}
        </div>
      )}
    </div>
  );
}

function LinkInspector({ edgeId }: { edgeId: string }) {
  const edge = useStore((s) => pageEdgeById(activePage(s.doc), edgeId));
  // The probes and the page's nodes, not the whole document.
  const probes = useStore((s) => s.doc.probes);
  const pageNodes = useStore((s) => activePage(s.doc).nodes);
  const runtime = useRuntimeSlowly();
  const sessionRunning = useStore((s) => s.session.state === 'running');
  const nodeStatusOf = useStore((s) => s.nodeStatus);
  const update = useStore((s) => s.editEdgeData);

  if (!edge) return null;
  const d = edge.data as LinkData;
  const rule = d.healthRule ?? { type: 'manual' as LinkHealthRuleType };

  const status = linkStatus({
    link: { enabled: d.enabled, maintenance: d.maintenance, healthRule: rule },
    sourceStatus: nodeStatusOf(edge.source),
    targetStatus: nodeStatusOf(edge.target),
    linkProbes: probes.filter((p) => p.objectId === edgeId),
    allProbes: probes,
    runtime,
    sessionRunning,
  });

  const nodeProbes = probes.filter((p) => p.objectKind === 'node');
  const nameOf = (id: string) =>
    (pageNodes.find((n) => n.id === id)?.data as DeviceNodeData | undefined)?.label ?? id;
  const portsOf = (id: string) =>
    portNames(pageNodes.find((n) => n.id === id)?.data as DeviceNodeData | undefined);
  const sourcePorts = portsOf(edge.source);
  const targetPorts = portsOf(edge.target);

  return (
    <>
      <h2 className="cv-inspector-title">
        Link
        <span className="cv-status-chip" style={{ background: STATUS_COLOR[status], color: chipInk(STATUS_COLOR[status]) }}>
          {STATUS_GLYPH[status]} {STATUS_LABEL[status]}
        </span>
      </h2>
      <p className="cv-help">
        {nameOf(edge.source)} → {nameOf(edge.target)}
        <br />
        Driven by: {describeRule(rule, [...probes])}
      </p>
      {/* What Fill in drawn links rests this link on, so one that looks
          wrong can be traced to the report it came from. */}
      {d.drawnCheck === 'unmet' ? (
        <p className="cv-help" data-hint="drawn-found">{tr('drawn.tip.logical')}</p>
      ) : d.drawnVia === 'mac' ? (
        <p className="cv-help" data-hint="drawn-found">{tr('drawn.tip.mac')}</p>
      ) : null}
      {d.drawnCheck === 'met' && d.drawnSaid && <p className="cv-help" data-hint="drawn-said">{drawnSaidText(d.drawnSaid)}</p>}

      <div className="cv-row">
        <Field label="Source port label" hint="e.g. port3">
          <input
            className="cv-input cv-mono"
            value={d.sourcePortLabel}
            list={sourcePorts.length ? `cv-ports-${edgeId}-s` : undefined}
            onChange={(e) => update(edgeId, { sourcePortLabel: e.target.value })}
          />
        </Field>
        <Field label="Target port label" hint="e.g. Te1/0/48">
          <input
            className="cv-input cv-mono"
            value={d.targetPortLabel}
            list={targetPorts.length ? `cv-ports-${edgeId}-t` : undefined}
            onChange={(e) => update(edgeId, { targetPortLabel: e.target.value })}
          />
        </Field>
      </div>
      {/* Each end's device port names, offered as the label is typed. */}
      {sourcePorts.length > 0 && (
        <datalist id={`cv-ports-${edgeId}-s`}>
          {sourcePorts.map((name) => <option key={name} value={name} />)}
        </datalist>
      )}
      {targetPorts.length > 0 && (
        <datalist id={`cv-ports-${edgeId}-t`}>
          {targetPorts.map((name) => <option key={name} value={name} />)}
        </datalist>
      )}
      {/* A box of lines, not a one-line field: a label may be several
          lines, and a one-line field drops the breaks of one that is the
          moment it shows it. */}
      <Field label="Centre label" hint={tr('inspector.centreLabelHint')}>
        <textarea
          className="cv-input cv-input-lines"
          data-field="centre-label"
          rows={Math.min(6, Math.max(1, (d.label ?? '').split('\n').length))}
          value={d.label}
          onChange={(e) => update(edgeId, { label: e.target.value })}
        />
      </Field>
      <TextStyleFields
        title={tr('inspector.labelText')}
        value={d.labelStyle}
        defaultColor={DEFAULTS.labelInk}
        defaultBackground={DEFAULTS.labelBackground}
        onChange={(labelStyle) => update(edgeId, { labelStyle })}
      />
      <TextStyleFields
        title={tr('inspector.portLabelText')}
        value={d.portLabelStyle}
        defaultColor={DEFAULTS.labelInk}
        defaultBackground={DEFAULTS.labelBackground}
        onChange={(portLabelStyle) => update(edgeId, { portLabelStyle })}
      />

      <div className="cv-row">
        <Field label="Path">
          <select
            className="cv-input"
            value={d.pathType}
            onChange={(e) => update(edgeId, { pathType: e.target.value as LinkData['pathType'] })}
          >
            <option value="smoothstep">{tr('inspector.smoothStep')}</option>
            <option value="step">{tr('inspector.step')}</option>
            <option value="bezier">{tr('inspector.bezier')}</option>
            <option value="straight">{tr('inspector.straight')}</option>
            <option value="auto">{tr('inspector.autoRoute')}</option>
            <option value="avoid">{tr('inspector.aroundDevices')}</option>
          </select>
        </Field>
        <Field label="Flow direction">
          <select
            className="cv-input"
            value={d.direction}
            onChange={(e) => update(edgeId, { direction: e.target.value as LinkData['direction'] })}
          >
            <option value="forward">{tr('inspector.sourceTarget')}</option>
            <option value="reverse">{tr('inspector.targetSource')}</option>
            <option value="both">{tr('inspector.bidirectional')}</option>
            <option value="none">{tr('inspector.noDirection')}</option>
          </select>
        </Field>
      </div>
      <Field label="Cable" hint="Shown as a tag on the link and listed in the cable schedule">
        <select
          className="cv-input"
          value={d.cableType ?? ''}
          onChange={(e) => update(edgeId, { cableType: isCableType(e.target.value) ? e.target.value : undefined })}
        >
          <option value="">{tr('inspector.notSet')}</option>
          {CABLE_TYPES.map((c) => (
            <option key={c} value={c}>
              {CABLES[c].label} ({CABLES[c].tag})
            </option>
          ))}
        </select>
      </Field>
      <Field label="Cable length" hint="As you would write it — 3 m, 10 ft. Listed in the cable schedule">
        <input
          className="cv-input"
          value={d.cableLength ?? ''}
          onChange={(e) => update(edgeId, { cableLength: e.target.value || undefined })}
        />
      </Field>

      <CommentsSection threads={d.comments} onChange={(next, label) => useStore.getState().setComments(edgeId, next, label)} />

      {/* What a crawl read about the port at each end. */}
      <PortView
        source={pageNodes.find((n) => n.id === edge.source)?.data as DeviceNodeData | undefined}
        target={pageNodes.find((n) => n.id === edge.target)?.data as DeviceNodeData | undefined}
        sourcePort={d.sourcePortLabel ?? ''}
        targetPort={d.targetPortLabel ?? ''}
      />

      <section className="cv-section">
        <h3>{tr('inspector.healthRule')}</h3>
        <Field
          label="What determines this link's state"
          hint="This is a rule you choose. Corelens does not trace the physical path."
        >
          <select
            className="cv-input"
            value={rule.type}
            onChange={(e) =>
              update(edgeId, {
                healthRule: { ...rule, type: e.target.value as LinkHealthRuleType },
              })
            }
          >
            {Object.entries(HEALTH_RULE_LABEL).map(([k, v]) => (
              <option key={k} value={k}>
                {v}
              </option>
            ))}
          </select>
        </Field>

        {rule.type === 'manual' && (
          <Field label="Manual status">
            <select
              className="cv-input"
              value={rule.manualStatus ?? 'unknown'}
              onChange={(e) =>
                update(edgeId, {
                  healthRule: {
                    ...rule,
                    manualStatus: e.target.value as LinkData['healthRule']['manualStatus'],
                  },
                })
              }
            >
              {Object.entries(STATUS_LABEL).map(([k, v]) => (
                <option key={k} value={k}>
                  {v}
                </option>
              ))}
            </select>
          </Field>
        )}

        {rule.type === 'named-node-probe' && (
          <Field label="Probe">
            <select
              className="cv-input"
              value={rule.probeId ?? ''}
              onChange={(e) =>
                update(edgeId, { healthRule: { ...rule, probeId: e.target.value } })
              }
            >
              <option value="">{tr('inspector.selectAProbe')}</option>
              {nodeProbes.map((p) => (
                <option key={p.id} value={p.id}>
                  {nameOf(p.objectId)} — {p.name} ({p.target})
                </option>
              ))}
            </select>
          </Field>
        )}
      </section>

      <div className="cv-checks">
        <label className="cv-check">
          <input
            type="checkbox"
            checked={d.enabled}
            onChange={(e) => update(edgeId, { enabled: e.target.checked })}
          />
          {tr('inspector.linkEnabled')}
        </label>
        <label className="cv-check">
          <input
            type="checkbox"
            checked={d.maintenance}
            onChange={(e) => update(edgeId, { maintenance: e.target.checked })}
          />
          {tr('inspector.maintenanceSuppressStatus')}
        </label>
      </div>

      <Field
        label="What this line is"
        hint={
          d.kind === 'leader'
            ? 'A leader carries no health and is not counted'
            : 'A cable, with health and direction'
        }
      >
        <select
          className="cv-input"
          value={d.kind ?? 'link'}
          onChange={(e) => update(edgeId, { kind: e.target.value as LinkData['kind'] })}
        >
          <option value="link">{tr('inspector.aLinkBetweenDevices')}</option>
          <option value="leader">{tr('inspector.aLeaderPointingAt')}</option>
        </select>
      </Field>

      {d.kind !== 'leader' && (
        <Field label={tr('inspector.linkKind')} hint={tr('inspector.linkKindHint')}>
          <select
            className="cv-input"
            aria-label={tr('inspector.linkKind')}
            value={d.linkKind ?? 'auto'}
            onChange={(e) => update(edgeId, { linkKind: e.target.value as LinkData['linkKind'] })}
          >
            <option value="auto">{tr('inspector.linkKindAuto', { kind: tr(`inspector.linkKind.${kindOf({ ...d, linkKind: 'auto' })}`) })}</option>
            {(['cable', 'bundle', 'tunnel', 'logical', 'transit', 'management'] as const).map((k) => (
              <option key={k} value={k}>{tr(`inspector.linkKind.${k}`)}</option>
            ))}
          </select>
        </Field>
      )}

      {d.kind !== 'leader' && (
        <Field label={tr('inspector.drawingRole')} hint={tr('inspector.drawingRoleHint')}>
          <select
            className="cv-input"
            aria-label={tr('inspector.drawingRole')}
            data-field="drawing-role"
            value={d.drawingRole ?? 'auto'}
            onChange={(e) => update(edgeId, { drawingRole: e.target.value as LinkData['drawingRole'] })}
          >
            <option value="auto">{tr('inspector.drawingRoleAuto')}</option>
            {DRAWING_ROLES.map((r) => (
              <option key={r} value={r}>{tr(`blueprint.role.${r}`)}</option>
            ))}
          </select>
        </Field>
      )}

      <div className="cv-row">
        <Field label="Line style" hint="Auto follows health">
          <select
            className="cv-input"
            value={d.lineStyle ?? 'auto'}
            onChange={(e) => update(edgeId, { lineStyle: e.target.value as LinkData['lineStyle'] })}
          >
            <option value="auto">{tr('inspector.autoFollowsHealth')}</option>
            <option value="solid">{tr('inspector.solid')}</option>
            <option value="dashed">{tr('inspector.dashed')}</option>
            <option value="dotted">{tr('inspector.dotted')}</option>
            <option value="dash-dot">{tr('inspector.dashDot')}</option>
          </select>
        </Field>
        <Field label="Thickness">
          <select
            className="cv-input"
            value={String(d.width ?? 2)}
            onChange={(e) => update(edgeId, { width: Number(e.target.value) })}
          >
            {[1, 1.5, 2, 3, 4, 6].map((w) => (
              <option key={w} value={w}>
                {w}px
              </option>
            ))}
          </select>
        </Field>
      </div>

      <div className="cv-row">
        <Field label="Start end">
          <select
            className="cv-input"
            value={d.startCap ?? capsFor(d).start}
            onChange={(e) => update(edgeId, { startCap: e.target.value as LinkData['startCap'] })}
          >
            {CAP_OPTIONS.map(([value, label]) => (
              <option key={value} value={value}>
                {label}
              </option>
            ))}
          </select>
        </Field>
        <Field label="Finish end">
          <select
            className="cv-input"
            value={d.endCap ?? capsFor(d).end}
            onChange={(e) => update(edgeId, { endCap: e.target.value as LinkData['endCap'] })}
          >
            {CAP_OPTIONS.map(([value, label]) => (
              <option key={value} value={value}>
                {label}
              </option>
            ))}
          </select>
        </Field>
      </div>

      <div className="cv-row">
        <Field label="Line colour">
          <select
            className="cv-input"
            value={d.colorMode ?? 'status'}
            onChange={(e) =>
              update(edgeId, { colorMode: e.target.value as LinkData['colorMode'] })
            }
          >
            <option value="status">{tr('inspector.followHealth')}</option>
            <option value="fixed">{tr('inspector.aColourOfIts')}</option>
          </select>
        </Field>
        {d.colorMode === 'fixed' && (
          <Field label="Colour" hint="The dots and arrows still show health">
            <input
              className="cv-color"
              type="color"
              value={d.color || DEFAULTS.accent}
              onChange={(e) => update(edgeId, { color: e.target.value })}
            />
          </Field>
        )}
      </div>

      <div className="cv-checks">
        <label className="cv-check">
          <input
            type="checkbox"
            checked={Boolean(d.pinnedSides)}
            onChange={(e) => useStore.getState().holdLinkSides(edgeId, e.target.checked)}
          />
          {tr('inspector.holdThisLinkTo')}
        </label>
        <span className="cv-field-hint">
          {tr('inspector.linksNormallySwingRound')}
        </span>
      </div>

      <LayerPicker on={d.layers as string[] | undefined} onChange={(layers) => update(edgeId, { layers })} />

      <Field label="Notes">
        <textarea
          className="cv-input"
          rows={3}
          value={d.notes ?? ''}
          onChange={(e) => update(edgeId, { notes: e.target.value })}
        />
      </Field>

      {rule.type === 'dedicated-probe' && <ProbeList objectKind="link" objectId={edgeId} />}
    </>
  );
}
