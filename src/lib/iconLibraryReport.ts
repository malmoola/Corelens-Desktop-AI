/**
 * What the palette says about a folder of icons once it is read.
 *
 * The scan hands back what it has to say as kinds and counts (`notes`) and
 * the files it could not use, each named with why (`problems`); this words
 * them as a short list, one thing per line, through the catalogue. Pure, so
 * the wording is tested without a backend.
 */
import { t } from '../i18n';
import type { MessageKey } from '../i18n';
import type { IconLibrary, IconScanAdvice, IconScanNote, IconScanProblem } from './ipc';

const count = (n: number) => new Intl.NumberFormat().format(n);

/** What a file type is called, where people know it by its program. An
 *  extension not listed here is shown as it is. */
const FAMILY: Record<string, string> = {
  '.ai': 'Illustrator',
  '.eps': 'EPS',
  '.cdr': 'CorelDRAW',
  '.pdf': 'PDF',
  '.ppt': 'PowerPoint',
  '.pptx': 'PowerPoint',
  '.pot': 'PowerPoint',
  '.potx': 'PowerPoint',
  '.xls': 'Excel',
  '.xlsx': 'Excel',
  '.doc': 'Word',
  '.docx': 'Word',
  '.ico': 'Windows icon',
  '.bmp': 'bitmap',
  '.tif': 'TIFF',
  '.tiff': 'TIFF',
  '.dwg': 'AutoCAD',
  '.dxf': 'AutoCAD',
  '.psd': 'Photoshop',
};

/** The kinds of file among `extensions`, each once, in the order given. */
export function familiesOf(extensions: readonly string[]): string[] {
  const out: string[] = [];
  for (const ext of extensions) {
    const name = FAMILY[ext.toLowerCase()] ?? ext;
    if (!out.includes(name)) out.push(name);
  }
  return out;
}

/** Five kinds at most, then an ellipsis: the line stays a line. */
function listed(kinds: string[]): string {
  return kinds.length > 5 ? `${kinds.slice(0, 5).join(', ')} …` : kinds.join(', ');
}

const ADVICE: Record<IconScanAdvice, MessageKey> = {
  installLibreofficeDraw: 'iconLibrary.advice.installLibreofficeDraw',
  installLibreoffice: 'iconLibrary.advice.installLibreoffice',
  installLibvisioTools: 'iconLibrary.advice.installLibvisioTools',
  brewLibvisio: 'iconLibrary.advice.brewLibvisio',
  reinstallCorelens: 'iconLibrary.advice.reinstallCorelens',
  storeEdition: 'iconLibrary.advice.storeEdition',
};

/** One note as a line. */
export function noteLine(note: IconScanNote): string {
  switch (note.kind) {
    case 'visioConverted':
      return t('iconLibrary.note.visioConverted', {
        count: note.files,
        files: count(note.files),
        icons: t('iconLibrary.icons', { count: note.icons, n: count(note.icons) }),
      });
    case 'zipsOpened':
      return t('iconLibrary.note.zipsOpened', {
        count: note.zips,
        zips: count(note.zips),
        files: t('iconLibrary.shapeFiles', { count: note.files, n: count(note.files) }),
      });
    case 'notShapes':
      return t('iconLibrary.note.notShapes', { count: note.files, files: count(note.files), kinds: listed(familiesOf(note.extensions)) });
    case 'lucidStencils':
      return t('iconLibrary.note.lucidStencils', { count: note.files, files: count(note.files) });
    case 'converterMissing':
      return t(note.converter === 'libvisio' ? 'iconLibrary.note.visioMissing' : 'iconLibrary.note.libreofficeMissing', {
        count: note.files,
        files: count(note.files),
        advice: t(ADVICE[note.advice]),
      });
    case 'metafilePictures':
      return t('iconLibrary.note.metafilePictures', { count: note.icons, icons: count(note.icons), advice: t(ADVICE[note.advice]) });
    case 'nestedZips':
      return t('iconLibrary.note.nestedZips', { count: note.zips, zips: count(note.zips) });
    case 'limit':
      return t('iconLibrary.note.limit', { count: note.icons, icons: count(note.icons) });
  }
}

/** One file that did not become an icon, as a line that names it. */
export function problemLine(problem: IconScanProblem): string {
  const detail = problem.detail ?? '';
  return t(`iconLibrary.why.${problem.why}` as MessageKey, { file: problem.file, detail, count: Number(detail) || 0 });
}

/** The panel's account of a folder: the lines to list, and the files it
 *  could not use, each named. */
export function libraryReport(lib: Pick<IconLibrary, 'notes' | 'problems'>): { lines: string[]; problems: string[] } {
  return {
    lines: (lib.notes ?? []).map(noteLine),
    problems: (lib.problems ?? []).map(problemLine),
  };
}
