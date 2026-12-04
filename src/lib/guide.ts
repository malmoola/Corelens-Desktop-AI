/**
 * The guided tours a project can carry: a few steps through what Corelens
 * is for, each ticked off by doing it rather than by pressing Next.
 *
 * Two kinds. The guided sample's tour walks an invented network that is
 * already drawn. The first-crawl tour comes with a project made by Map a
 * network and walks the person through mapping their own: the seed, a
 * login, the run, the review of what it found, the diagram. That tour
 * only watches; the person starts the crawl, and nothing in it contacts a
 * device.
 *
 * A step is done when its condition has been true once — selecting a device
 * counts even after something else is selected — so what has been seen is
 * recorded on the document and survives closing the project.
 */
import { t } from '../i18n';
import type { HealthStatus, ProbeRuntime } from '../types/domain';

/** Which tour a project carries. A guide saved without a kind is the
 *  sample's, which was the only one before. */
export type GuideKind = 'sample' | 'crawl';

export interface GuideState {
  selectedDevice: boolean;
  selectedLink: boolean;
  sessionRunning: boolean;
  runtime: ReadonlyMap<string, ProbeRuntime>;
  /** Discover holds at least one seed. */
  seedGiven: boolean;
  /** Discover holds a login it could start with: a saved one chosen, or
   *  a username and password typed. */
  loginGiven: boolean;
  /** A crawl is under way, on either engine. */
  crawlRunning: boolean;
  /** A crawl's result is in Discover's table. */
  crawlFound: boolean;
  /** What a crawl would change is listed for review, not yet applied. */
  reviewPending: boolean;
  /** Some page of the project has a device on it. */
  devicesDrawn: boolean;
  /** Steps already recorded on the document. */
  done: readonly string[];
}

export interface GuideStep {
  id: string;
  title: string;
  detail: string;
  /** True when the step can be seen to be done now. Steps that are noted by
   *  an action elsewhere — a search, a report — have none. */
  now?: (s: GuideState) => boolean;
}

const answered = (runtime: ReadonlyMap<string, ProbeRuntime>, status: HealthStatus) => [...runtime.values()].some((r) => r.status === status);

export const GUIDE_STEPS: GuideStep[] = [
  {
    id: 'select',
    title: 'Pick a device',
    detail: 'Click Core switch. The inspector on the right shows what is known about it: its addresses, the checks that watch it, what it is plugged into.',
    now: (s) => s.selectedDevice,
  },
  {
    id: 'link',
    title: 'Look at a link',
    detail: 'Click the line from Core switch to Access switch 1. You will see the port at each end, its speed and VLAN, and the error counters a crawl read.',
    now: (s) => s.selectedLink,
  },
  {
    id: 'validate',
    title: 'Start checks',
    detail: 'Press Start checks at the top. Every device with an address is checked from this computer, over and over, until you stop.',
    now: (s) => s.sessionRunning,
  },
  {
    id: 'answer',
    title: 'Watch the answers come in',
    detail: 'The edge firewall is on 127.0.0.1, this computer, so it goes green. The rest use documentation addresses nobody owns, so they go red — which is what a real outage looks like.',
    now: (s) => answered(s.runtime, 'healthy') && answered(s.runtime, 'down'),
  },
  {
    id: 'search',
    title: 'Find anything',
    detail: 'Press Ctrl+K (⌘K on a Mac) and type "acc sw". Search covers every device, address, port and VLAN on every page.',
  },
  {
    id: 'report',
    title: 'Make a report',
    detail: 'Export → Report as PDF…, choose Post-change verification, and see what is down set out with the drawing.',
  },
];

/** The first-crawl tour. Its text is read when shown, so it follows the
 *  language. */
export const CRAWL_GUIDE_STEPS: GuideStep[] = [
  {
    id: 'seed',
    get title() { return t('tour.crawl.seedTitle'); },
    get detail() { return t('tour.crawl.seedDetail'); },
    now: (s) => s.seedGiven,
  },
  {
    id: 'login',
    get title() { return t('tour.crawl.loginTitle'); },
    get detail() { return t('tour.crawl.loginDetail'); },
    now: (s) => s.loginGiven,
  },
  {
    id: 'run',
    get title() { return t('tour.crawl.runTitle'); },
    get detail() { return t('tour.crawl.runDetail'); },
    // A short run can start and finish between two looks; its result
    // being there is proof it ran.
    now: (s) => s.crawlRunning || s.crawlFound,
  },
  {
    id: 'review',
    get title() { return t('tour.crawl.reviewTitle'); },
    get detail() { return t('tour.crawl.reviewDetail'); },
    now: (s) => s.reviewPending,
  },
  {
    id: 'diagram',
    get title() { return t('tour.crawl.diagramTitle'); },
    get detail() { return t('tour.crawl.diagramDetail'); },
    // Drawn from the crawl: its result is there, the review is no longer
    // waiting, and the devices are on a page.
    now: (s) => s.crawlFound && !s.reviewPending && s.devicesDrawn,
  },
];

/** The steps of one kind of tour. */
export function guideSteps(kind: GuideKind = 'sample'): GuideStep[] {
  return kind === 'crawl' ? CRAWL_GUIDE_STEPS : GUIDE_STEPS;
}

export interface GuideProgress {
  step: GuideStep;
  done: boolean;
}

export function guideProgress(s: GuideState, kind: GuideKind = 'sample'): GuideProgress[] {
  return guideSteps(kind).map((step) => ({ step, done: s.done.includes(step.id) || Boolean(step.now?.(s)) }));
}

/** Steps whose condition holds now but which are not recorded yet. */
export function newlyDone(s: GuideState, kind: GuideKind = 'sample'): string[] {
  return guideSteps(kind).filter((step) => !s.done.includes(step.id) && step.now?.(s)).map((step) => step.id);
}
