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
 * layer's direct children. Where no layer is mounted (a canvas without one),
 * each link falls back to a renderer of its own.
 */
import { createContext, useContext, useLayoutEffect, useRef } from 'react';

import { EdgeLabelRenderer } from '../flowLayers';

export interface EdgeLayerHosts {
  /** The SVG every link's hit band is drawn into. */
  hit: SVGSVGElement;
  /** The element every link's labels and handles are drawn into. */
  labels: HTMLDivElement;
}

export const EdgeHitHost = createContext<EdgeLayerHosts | null>(null);

export const useEdgeHitHost = () => useContext(EdgeHitHost);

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
