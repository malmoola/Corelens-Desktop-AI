/**
 * For tests: a text file of the project with LF line ends, however the
 * checkout wrote them, so scans that match on `\n` mean the same everywhere.
 */
import { readFileSync } from 'node:fs';

export const readText = (path: string | URL): string => readFileSync(path, 'utf8').replace(/\r\n/g, '\n');
