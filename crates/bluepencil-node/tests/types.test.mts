// Type-only check of the generated index.d.ts, run via `npm run test:types`.

import {
  checkStyle,
  findEchoes,
  findRepeats,
  analyzeRhythm,
  analyzeDialogue,
  sectionArc,
  sentenceStarters,
  report,
  type StyleReport,
  type Echo,
  type Report,
} from 'bluepencil-node';

const style: StyleReport = checkStyle('Example.', { format: 'plain', tics: ['example'] });
const rule: string = style.findings[0]?.rule ?? '';
const echoes: Echo[] = findEchoes('Example.', { window: 20 });
const line: number = echoes[0]?.first.line ?? 0;
const repeats = findRepeats('Example.');
const count: number = repeats[0]?.count ?? 0;
const variation: number = analyzeRhythm('Example.').variation;
const ratio: number = analyzeDialogue('Example.').ratio.ratio;
const sections: string[] = sectionArc('Example.').map((s) => s.section);
const starters: string[] = sentenceStarters('Example.').sentence.map((w) => w.word);
const full: Report = report('Example.');
const grade: number = full.readability.fleschKincaidGrade;
void [rule, line, count, variation, ratio, sections, starters, grade];

import { AnalysisSession, type AnalysisDelta, type AnalysisSnapshot } from 'bluepencil-node';
async function retainedSessionContract(): Promise<AnalysisSnapshot> {
  const session = new AnalysisSession('Example.', 'plain', { diagnostics: ['adverbs'], depth: 'local' });
  session.on('delta', (delta: AnalysisDelta) => { void delta.work.retokenized_words; });
  await session.ready;
  await session.replace(0, 0, 'Quietly. ');
  const result: AnalysisSnapshot = await session.currentFindings();
  const target = result.findings[0];
  if (target?.replacement) {
    const interpretation = await session.explainAgreement(result.revision, target.finding.span.start);
    if (interpretation?.outcome === 'repair') await session.applyAgreement(result.revision, target.id);
  }
  await session.close();
  return result;
}
void retainedSessionContract;
