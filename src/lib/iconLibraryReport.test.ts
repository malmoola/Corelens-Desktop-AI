/**
 * What the palette says about a folder of icons: short lines, one thing
 * each, counted in the person's language, and never an instruction to run
 * a developer's script.
 */
import { describe, expect, it } from 'vitest';
import { familiesOf, libraryReport, noteLine, problemLine } from './iconLibraryReport';
import { t } from '../i18n';
import type { IconScanNote } from './ipc';

describe('the icon library report', () => {
  it('words the folder the way the person sees it', () => {
    const { lines, problems } = libraryReport({
      notes: [
        { kind: 'zipsOpened', zips: 12, files: 140 },
        { kind: 'visioConverted', files: 140, icons: 3120 },
        { kind: 'notShapes', files: 35, extensions: ['.ai', '.cdr', '.ico', '.pdf', '.ppt', '.pptx', '.xls'] },
      ],
      problems: [{ file: 'Cisco.zip › C9300.vss', why: 'conversionFailed', detail: 'vss2xhtml: bad header' }],
    });
    expect(lines).toEqual([
      '12 zip files opened: 140 shape files inside',
      '140 Visio stencils converted into 3,120 icons',
      '35 files skipped (Illustrator, CorelDRAW, Windows icon, PDF, PowerPoint …): not shape formats. Export them as SVG or PNG',
    ]);
    expect(problems).toEqual(['Cisco.zip › C9300.vss: could not be converted (vss2xhtml: bad header)']);
  });

  it('counts one as one', () => {
    expect(noteLine({ kind: 'visioConverted', files: 1, icons: 1 })).toBe('1 Visio stencil converted into 1 icon');
    expect(noteLine({ kind: 'notShapes', files: 1, extensions: ['.pdf'] })).toBe('1 file skipped (PDF): not a shape format. Export it as SVG or PNG');
    expect(noteLine({ kind: 'zipsOpened', zips: 1, files: 1 })).toBe('1 zip file opened: 1 shape file inside');
  });

  it('names each kind of file once, and an unknown one by its extension', () => {
    expect(familiesOf(['.ppt', '.pptx', '.PDF', '.xyz'])).toEqual(['PowerPoint', 'PDF', '.xyz']);
  });

  it('says what to do about a missing converter, per system', () => {
    const missing = (advice: Extract<IconScanNote, { kind: 'converterMissing' }>['advice']) =>
      noteLine({ kind: 'converterMissing', converter: 'libvisio', files: 140, advice });
    expect(missing('installLibvisioTools')).toBe('140 Visio files not converted: install libvisio-tools and reload');
    expect(missing('brewLibvisio')).toContain('brew install libvisio');
    // Windows carries its own converter: one that is missing is a damaged
    // install, and nothing is to be fetched from elsewhere.
    expect(missing('reinstallCorelens')).toBe('140 Visio files not converted: the converter that comes with Corelens is missing. Reinstall Corelens and reload');
    expect(noteLine({ kind: 'converterMissing', converter: 'libreoffice', files: 2, advice: 'installLibreoffice' })).toBe(
      '2 EMF or WMF files not converted: install LibreOffice and reload',
    );
  });

  it('tells the App Store edition the other way in, not to install anything', () => {
    const store = t('iconLibrary.advice.storeEdition');
    expect(store).toContain('App Store edition cannot start a converter');
    expect(store).toContain('as SVG');
    expect(store).not.toMatch(/install/i);
    // A buyer cannot get the other copy, so is not sent to it.
    expect(store).not.toContain('direct download');
  });

  it('never tells a person to run a developer script', () => {
    const notes: IconScanNote[] = [
      { kind: 'visioConverted', files: 3, icons: 9 },
      { kind: 'zipsOpened', zips: 2, files: 4 },
      { kind: 'notShapes', files: 3, extensions: ['.pptx'] },
      { kind: 'lucidStencils', files: 1 },
      { kind: 'converterMissing', converter: 'libvisio', files: 1, advice: 'reinstallCorelens' },
      { kind: 'converterMissing', converter: 'libreoffice', files: 1, advice: 'storeEdition' },
      { kind: 'metafilePictures', icons: 4, advice: 'installLibreoffice' },
      { kind: 'nestedZips', zips: 1 },
      { kind: 'limit', icons: 12000 },
    ];
    for (const line of libraryReport({ notes, problems: [] }).lines) {
      expect(line).not.toMatch(/scripts\/|\.mjs|node |npm /);
      expect(line.length).toBeLessThan(160);
    }
    expect(noteLine({ kind: 'limit', icons: 12000 })).toBe('Stopped at 12,000 icons: choose a smaller folder');
  });

  it('names every file it could not use, with why', () => {
    expect(problemLine({ file: 'Pack.zip', why: 'archiveEntriesRefused', detail: '4' })).toBe(
      'Pack.zip: 4 entries naming a place outside the zip file were refused',
    );
    expect(problemLine({ file: 'Pack.zip', why: 'archiveEntriesRefused', detail: '1' })).toBe(
      'Pack.zip: 1 entry naming a place outside the zip file was refused',
    );
    expect(problemLine({ file: 'big.svg', why: 'tooLarge', detail: '8192 KB' })).toBe('big.svg: larger than 8192 KB');
    expect(problemLine({ file: 'Photos/front.jpg', why: 'notAPicture' })).toBe('Photos/front.jpg: not a PNG, JPEG or GIF picture');
  });

  it('copes with a backend that sends neither', () => {
    expect(libraryReport({})).toEqual({ lines: [], problems: [] });
  });
});
