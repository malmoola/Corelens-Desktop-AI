/**
 * When a device or a link on the canvas has to draw again.
 *
 * React Flow hands every device its position on the page and whether it is
 * being dragged, and every link the two points its handles were measured
 * at. It moves the device's element itself, and a link that has been laid
 * out draws from the page's layout, not from those points: neither draws
 * anything from what changes on each move of a drag. Compared like any
 * other prop, they drew every dragged device and every link at it a second
 * time for each move of the pointer, to the same result.
 */

/** What React Flow tells a device that the device draws nothing from. */
const NODE_POSITION = new Set(['positionAbsoluteX', 'positionAbsoluteY', 'dragging']);
/** What it tells a link that a laid-out link draws nothing from. */
const EDGE_POSITION = new Set(['sourceX', 'sourceY', 'targetX', 'targetY', 'sourcePosition', 'targetPosition']);

function sameBut(a: Record<string, unknown>, b: Record<string, unknown>, skip: ReadonlySet<string>): boolean {
  let n = 0;
  for (const k in a) {
    if (skip.has(k)) continue;
    n += 1;
    if (!Object.is(a[k], b[k])) return false;
  }
  for (const k in b) if (!skip.has(k)) n -= 1;
  return n === 0;
}

/** A device draws again for anything but where it stands and whether it is
 *  held: its element is moved for it. */
export function sameDeviceProps(a: object, b: object): boolean {
  return sameBut(a as Record<string, unknown>, b as Record<string, unknown>, NODE_POSITION);
}

const NOTHING: ReadonlySet<string> = new Set();

/**
 * A link draws again for anything but the points React Flow measured, when
 * the page has laid it out (`laidOut`): its ends are then the layout's, and
 * a change there reaches it through the layout. A link not laid out draws
 * from the measured points and is compared on them too.
 */
export function sameLinkProps(a: object, b: object, laidOut: (id: string) => boolean): boolean {
  const id = (b as { id?: unknown }).id;
  return sameBut(a as Record<string, unknown>, b as Record<string, unknown>, typeof id === 'string' && laidOut(id) ? EDGE_POSITION : NOTHING);
}
