/**
 * A limit on how long something may take, for the machine it is run on.
 *
 * The limits in the tests are what a workstation keeps with every other test
 * running beside them. A hosted runner has a few slow cores and shares them:
 * a layout that takes a second and a half here took six there, and failed by
 * fourteen thousandths of a second. What a limit is for is work that grows
 * out of hand, by ten times and not by two, and it still finds that.
 */
const SLACK = process.env.CI ? 4 : 2;

export const within = (ms: number): number => ms * SLACK;
