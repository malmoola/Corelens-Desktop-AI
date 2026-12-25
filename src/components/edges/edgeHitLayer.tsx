/**
 * The one place in React Flow's label layer that every link draws into.
 *
 * It holds two hosts. An SVG takes every link's hit band: each band used to
 * bring its own zero-sized SVG, and on a diagram of two hundred links that
 * was two hundred elements doing nothing but hold a path. A `div` takes
 * everything else a link puts above the devices: its port chips, its centre
 * label, its texts and the handles it is edited by.
 *
 * A link used to reach the label layer through an `EdgeLabelRenderer` of its
 * own, which subscribes to React Flow's store and looks the layer up in the
 * DOM again on every change to that store: two thousand links made two
 * thousand lookups for each frame of a drag or a zoom. The layer is looked
 * up once here, and the links are handed its hosts through context.
 *
 * The labels' host is `display: contents` and makes no box of its own, so
 * the labels are positioned and stacked exactly as they were as the label
 * layer's direct children.
 *
 * The bands are as wide on screen at every zoom, so they are as many units of
 * the page as the zoom makes of that (`hitBandWidth`), set once on the SVG
 * they all take it from. Zoomed out, the bands of links side by side lie
 * over each other, and the link pressed would be whichever was drawn last:
 * the one whose line is nearest the pointer has it (`nearestBand`).
 *
 * Where no layer is mounted (a canvas without one),
 * each link falls back to a renderer of its own.
 */
import { createContext, useContext, useEffect, useLayoutEffect, useRef } from 'react';
import { useStoreApi } from '@xyflow/react';

import { EdgeLabelRenderer } from '../flowLayers';
import { hitBandWidth, nearestBand } from './hitBands';
import { setTraced } from './traced';

export interface EdgeLayerHosts {
  /** The SVG every link's hit band is drawn into. */
  hit: SVGSVGElement;
  /** The element every link's labels and handles are drawn into. */
  labels: HTMLDivElement;
}

export const EdgeHitHost = createContext<EdgeLayerHosts | null>(null);

export const useEdgeHitHost = () => useContext(EdgeHitHost);

/** How long the zoom is still before the bands follow it. */
const REST_MS = 120;

type OnHost = (hosts: EdgeLayerHosts | null) => void;

function Hosts({ onHost }: { onHost: OnHost }) {
  const hit = useRef<SVGSVGElement>(null);
  const labels = useRef<HTMLDivElement>(null);
  // Both hosts are handed up together, so the links render once when the
  // layer appears rather than once for each host.
  useLayoutEffect(() => {
    if (hit.current && labels.current) onHost({ hit: hit.current, labels: labels.current });
    return () => onHost(null);
  }, [onHost]);
  // The width follows the zoom once it has come to rest: every band on the
  // page takes it, which is no work for a frame of a zoom.
  const flow = useStoreApi();
  useLayoutEffect(() => {
    let set = 0;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const write = () => {
      set = flow.getState().transform[2];
      if (hit.current) hit.current.style.strokeWidth = String(hitBandWidth(set));
    };
    write();
    let seen = set;
    const stop = flow.subscribe((s) => {
      if (s.transform[2] === seen) return;
      seen = s.transform[2];
      clearTimeout(timer);
      timer = setTimeout(write, REST_MS);
    });
    return () => {
      clearTimeout(timer);
      stop();
    };
  }, [flow]);
  // Of the bands under the pointer, all but the nearest link's stand aside.
  // Asked only where the pointer is on a band, and at a move with no button
  // down, so a press goes to the link that was marked as pointed at.
  useEffect(() => {
    const dom = flow.getState().domNode;
    if (!dom) return;
    let aside: Element[] = [];
    const move = (e: PointerEvent) => {
      if (e.buttons !== 0) return;
      const on = (el: Element | null | undefined) => el?.parentNode === hit.current;
      const told = e.target instanceof Element && on(e.target);
      if (!told && aside.length === 0) return;
      // What was told is what is under the pointer with those left out: they
      // are put back first, and it is asked again.
      for (const el of aside) el.removeAttribute('data-behind');
      aside = [];
      const under = document.elementsFromPoint(e.clientX, e.clientY);
      const m = hit.current?.getScreenCTM();
      // Something of a link's own, a label or a handle, lies over its band.
      if (!m || !on(under[0])) return;
      // The topmost comes first in the list.
      const bands = under.filter(on).reverse();
      const at = new DOMPoint(e.clientX, e.clientY).matrixTransform(m.inverse());
      const own = nearestBand(bands.map((el) => el.getAttribute('d') ?? ''), at.x, at.y, 1 / Math.max(0.01, flow.getState().transform[2]));
      if (own < 0) return;
      aside = bands.filter((_, i) => i !== own);
      for (const el of aside) el.setAttribute('data-behind', '');
      // Marked now: the engine finds out what is under a pointer that has
      // stopped only when it moves again.
      setTraced(bands[own]!.getAttribute('data-id'));
    };
    dom.addEventListener('pointermove', move, { capture: true, passive: true });
    return () => {
      dom.removeEventListener('pointermove', move, { capture: true });
      for (const el of aside) el.removeAttribute('data-behind');
    };
  }, [flow]);
  return (
    <>
      <svg className="cv-edge-hit" ref={hit} width="0" height="0" overflow="visible" aria-hidden />
      <div className="cv-edge-labels" ref={labels} />
    </>
  );
}

/** Rendered once inside the ReactFlow; hands its two hosts up through `onHost`. */
export function EdgeHitLayer({ onHost }: { onHost: OnHost }) {
  return (
    <EdgeLabelRenderer>
      <Hosts onHost={onHost} />
    </EdgeLabelRenderer>
  );
}
