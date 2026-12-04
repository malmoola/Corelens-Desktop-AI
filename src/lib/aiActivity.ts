import type { McpActivity } from './ipc';

type OutcomeKey = 'ai.outcome.ok' | 'ai.outcome.error' | 'ai.outcome.withheld' | 'ai.outcome.refused';

/** The catalogue key for how a call ended. An outcome this build does not
 *  know is shown as a failure, never as a bare key. */
export function activityOutcomeKey(outcome: McpActivity['outcome']): OutcomeKey {
  return outcome === 'ok' || outcome === 'withheld' || outcome === 'refused' ? (`ai.outcome.${outcome}` as OutcomeKey) : 'ai.outcome.error';
}

/** The investigation a row was part of, or nothing for a call that was part
 *  of none and for a row written before the record kept it. */
export function activityInvestigation(row: Pick<McpActivity, 'investigationId'>): string | null {
  return row.investigationId ? row.investigationId : null;
}
