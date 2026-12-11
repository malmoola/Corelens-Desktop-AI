/**
 * A digest of a register's model, for pinning `buildIpam`'s output exactly.
 *
 * Keys are sorted and undefined values left out, so the digest is about
 * what the model says and not the order a field happened to be set in;
 * arrays keep their order, because the table and the CSV are in that order.
 */
import { createHash } from 'node:crypto';

export function canonical(value: unknown): string {
  if (Array.isArray(value)) return `[${value.map(canonical).join(',')}]`;
  if (value && typeof value === 'object') {
    const record = value as Record<string, unknown>;
    const keys = Object.keys(record).filter((k) => record[k] !== undefined).sort();
    return `{${keys.map((k) => `${JSON.stringify(k)}:${canonical(record[k])}`).join(',')}}`;
  }
  return JSON.stringify(value) ?? 'null';
}

export function digest(value: unknown): string {
  return createHash('sha256').update(canonical(value)).digest('hex');
}
