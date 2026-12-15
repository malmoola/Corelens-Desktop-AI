import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import { SubnetList } from './SubnetList';

const NOTE = 'Listed on purpose';
const noteFor = (subnet: string) => (subnet.startsWith('203.0.113.') ? NOTE : null);
const none = () => {};
const rowsOf = (html: string) => html.split('class="cv-subnet-row').slice(1);

describe('a list of subnets', () => {
  it('says under a row what the list has to say about it, and nothing under the others', () => {
    // The rows are as a saved scan restores them: nothing was typed here.
    const html = renderToStaticMarkup(
      <SubnetList label="Stay inside these subnets" subnets={['10.0.0.0/24', '203.0.113.0/24']} onChange={none}
        disabled={false} scanned={[]} onScannedChange={none} noteFor={noteFor} />,
    );
    const rows = rowsOf(html);
    expect(rows).toHaveLength(2);
    expect(rows[0]).not.toContain('data-note="subnet"');
    expect(rows[0]).toContain('value="10.0.0.0/24"');
    expect(rows[1]).toContain('value="203.0.113.0/24"');
    expect(rows[1]).toContain(`data-note="subnet">${NOTE}<`);
    // The row is kept, valid and tickable as before.
    expect(rows[1]).not.toContain('is-bad');
    expect(rows[1]).not.toContain('cv-subnet-problem');
  });

  it('says a repeated row is a repeat rather than repeating the note', () => {
    const html = renderToStaticMarkup(
      <SubnetList label="Subnets" subnets={['203.0.113.0/24', '203.0.113.0/24']} onChange={none} disabled={false} noteFor={noteFor} />,
    );
    const rows = rowsOf(html);
    expect(rows).toHaveLength(2);
    expect(rows[0]).toContain('data-note="subnet"');
    expect(rows[1]).toContain('Already listed above');
    expect(rows[1]).not.toContain('data-note="subnet"');
  });

  it('has no notes where the list is given none to make', () => {
    const html = renderToStaticMarkup(
      <SubnetList label="Subnets" subnets={['203.0.113.0/24']} onChange={none} disabled={false} showCounts />,
    );
    expect(html).not.toContain('data-note="subnet"');
  });
});
