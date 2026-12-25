import { describe, expect, it, vi } from 'vitest';

import { t } from '../i18n';
import { ipc } from './ipc';
import { problemText, Refusal } from './problem';

describe('a failure said to a person', () => {
  it('says a refusal the application wrote as it is', () => {
    expect(problemText('The vault is locked.', 'Not read.')).toBe('The vault is locked.');
    expect(problemText(new Refusal('The file holds no pages.'), 'Not read.')).toBe('The file holds no pages.');
    expect(problemText(new Error('Choose the workspace this project joins first.'), 'Not read.')).toBe('Choose the workspace this project joins first.');
  });

  it('says plain words for the engine’s own text, and keeps that text for the log', () => {
    const logged = vi.spyOn(ipc, 'logClientError').mockResolvedValue();
    let thrown: unknown;
    try {
      JSON.parse('this is not a project');
    } catch (e) {
      thrown = e;
    }
    const said = problemText(thrown, 'The file is not a Corelens project.');
    expect(said).toBe('The file is not a Corelens project.');
    expect(said).not.toMatch(/JSON|Unexpected/);
    expect(logged).toHaveBeenCalledWith(expect.objectContaining({ kind: 'SyntaxError', message: expect.stringMatching(/JSON|Unexpected/) }));
    expect(problemText(new TypeError('x is undefined'))).toBe(t('problem.unexpected'));
    expect(problemText(new TypeError('Failed to fetch'), 'Not sent.')).toBe('Not sent.');
    expect(problemText({ code: 7 })).toBe(t('problem.unexpected'));
    logged.mockRestore();
  });
});
