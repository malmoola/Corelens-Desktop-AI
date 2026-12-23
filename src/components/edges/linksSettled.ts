/**
 * Waiting until the links on the page have finished drawing themselves.
 *
 * A link draws its line at once, and two things about it later: the hops
 * over the links it crosses, found for the whole page once the paths have
 * been quiet for a moment and told to the links a share at a time, and its
 * port chips, pushed clear of each other the same way. A page that has just
 * been given links to draw (a print mounts everything a large page was
 * keeping out of sight) is not finished until both have come to rest.
 */
import { chipsPending } from './chipRegistry';
import { jumpsPending } from './pathRegistry';

const nextFrame = (): Promise<void> =>
  new Promise((resolve) => {
    if (typeof requestAnimationFrame === 'function') requestAnimationFrame(() => resolve());
    else setTimeout(resolve, 16);
  });

/**
 * Resolves when no hop is being found or told and no chip is waiting to be
 * pushed, or after `limitMs`.
 *
 * Looked at a frame at a time, and held to two quiet looks running: a link
 * registers its line after it has been drawn, so the first look after a
 * page is given new links may come before any of them has said anything,
 * and a link told of its hops draws again and may move a chip.
 */
export async function linksSettled(limitMs = 3000, frame: () => Promise<void> = nextFrame): Promise<void> {
  const until = Date.now() + limitMs;
  let quiet = 0;
  while (quiet < 2 && Date.now() < until) {
    await frame();
    quiet = jumpsPending() || chipsPending() ? 0 : quiet + 1;
  }
}
