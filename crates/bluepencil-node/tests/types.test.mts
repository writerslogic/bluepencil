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
  type Location,
  type Report,
} from 'bluepencil-node';

const style: StyleReport = checkStyle('Example.', { format: 'plain', tics: ['example'] });
const rule: string = style.findings[0]?.rule ?? '';
const echoes: Echo[] = findEchoes('Example.', { window: 20 });
const line: number = echoes[0]?.first.line ?? 0;
const repeats = findRepeats('Example.');
const count: number = repeats[0]?.count ?? 0;
const rhythm = analyzeRhythm('Example.');
const variation: number = rhythm.variation;
const dialogue = analyzeDialogue('Example.');
const ratio: number = dialogue.ratio.ratio;
const turn: Location | undefined = dialogue.attributions[0]?.turn;
const reporting: Location | undefined = dialogue.attributions[0]?.reporting;
const supplied: boolean | undefined = dialogue.attributions[0]?.supplied;
const arcs = sectionArc('Example.');
const sections: string[] = arcs.map(s => s.section);
const speech: Coverage[] = arcs.map(s => s.speechCoverage);
const openings = sentenceStarters('Example.');
const starters: string[] = openings.sentence.map(w => w.word);
const full: Report = report('Example.');
const grade: number = full.readability.fleschKincaidGrade;
const method: NonNullable<SelectedMeasurements['readability']>['method'] = full.readabilityMethod;
const availability: NonNullable<SelectedMeasurements['readability']>['availability'] = full.readabilityAvailability;
const evidence: EvidenceStatus[] = [style.evidence, rhythm.evidence, dialogue.evidence, openings.evidence, full.evidence];
const gap: EvidenceStatus['gaps'][number] = { span: { start: 0, end: 1 }, reason: 'failed' };
// @ts-expect-error Chapter failures are output-only and cannot be supplied as Graph gaps.
const failed: GraphGapReason = 'failed';
void [rule, line, count, variation, ratio, turn, reporting, supplied, sections, speech, starters, grade];
void [evidence, gap, failed, method, availability];

import {
  AnalysisSession,
  NativeAnalysisSession,
  type AnalysisDelta,
  type AnalysisSnapshot,
  type ByteSpan,
  type Coverage,
  type EvidenceStatus,
  type GrammarRequest,
  type GraphGapReason,
  type GraphKey,
  type GraphStamp,
  type GraphTransfer,
  type MeasurementRequest,
  type Measurements,
  type SelectedGrammar,
  type SelectedMeasurements,
} from 'bluepencil-node';

function nativeSessionContract(source: string, key: GraphKey, document: unknown): AnalysisDelta {
  const native = new NativeAnalysisSession(source, 'plain', { extract_evidence: false }, [] as const);
  const progress = native.advance(32, 8);
  const ids: number[] = progress.added.map(hit => hit.id);
  const snapshot: AnalysisSnapshot = native.currentFindings(null, null);
  const position = native.utf16Position(0);
  const byte: number = native.byteOffset(position.line, position.column);
  const explanation = native.explainAgreement(snapshot.revision, byte);
  const readings: string[] = explanation?.readings.map(reading => reading.role) ?? [];
  const pending: AnalysisDelta = native.expectGraph(progress.graph_stamp, key);
  const attached = native.supplyGraph(pending.graph_stamp, key, source, { kind: 'full', document });
  const selected = native.selectedMeasurements({ editor: true, speech: true });
  const grammar: SelectedGrammar = native.selectedGrammar({ limit: 1 });
  const coverage: Coverage = selected.evidence.speech;
  const counts: Measurements = native.measurements(null);
  const cleared: AnalysisDelta = native.clearGraph(attached.graph_stamp);
  const edit: AnalysisDelta = native.replaceBlocks(cleared.revision, 0, 0, '\n', [1] as const);
  const legacy: AnalysisDelta = new NativeAnalysisSession(source, 'plain').setEvidence(0, document);
  void [ids, readings, coverage, counts, edit, legacy, grammar];

  // @ts-expect-error The constructor accepts only known diagnostic names.
  new NativeAnalysisSession(source, 'plain', { diagnostics: ['unknown'] });
  // @ts-expect-error The repeat count must be numeric.
  native.configure({ repeat_count: 'three' });
  // @ts-expect-error A revision alone cannot withdraw Graph evidence.
  native.clearGraph({ revision: 0 });
  // @ts-expect-error The Graph reader only accepts the supported schema.
  native.expectGraph(progress.graph_stamp, { ...key, schema: 2 });
  // @ts-expect-error Partial reads need explicit gaps.
  native.supplyGraph(pending.graph_stamp, key, source, { kind: 'partial', document });
  // @ts-expect-error A selected measurement requires a named readability method.
  native.selectedMeasurements({ readability: true });
  // @ts-expect-error Grammar requests require an explicit limit.
  native.selectedGrammar({ selection: { spelling: false } });
  // @ts-expect-error Agreement explanations can be null.
  native.explainAgreement(0, 0).outcome;
  // @ts-expect-error Editor counts may be omitted.
  selected.editor.words;
  // @ts-expect-error UTF-16 positions contain only line and column.
  position.offset;
  // @ts-expect-error Native edits are synchronous.
  native.replace(0, 0, 'Text.').then;
  return native.clearCaches();
}
void nativeSessionContract;

async function retainedSessionContract(): Promise<AnalysisSnapshot> {
  const session = new AnalysisSession('Example.', 'plain', { diagnostics: ['adverbs'], depth: 'local' });
  session.on('delta', (delta: AnalysisDelta) => { void delta.work.retokenized_words; });
  await session.ready;
  await session.replace(0, 0, 'Quietly. ');
  const dictionary: readonly string[] = ['griffyn'];
  const request: GrammarRequest = {
    limit: 8, selection: { dictionary, common_typos_only: true, whitespace: false },
    parse: [{ span: { start: 0, end: 7 }, upos: 'ADV', head: null, deprel: 'advmod', pron_type: null }],
  };
  const grammar: Promise<SelectedGrammar> = session.selectedGrammar(request);
  const replacements: string[] = (await grammar).findings.flatMap(finding => finding.replacements);
  // @ts-expect-error A parse requires absolute byte spans.
  await session.selectedGrammar({ limit: 1, parse: [{ upos: 'ADV', deprel: 'advmod' }] });
  void replacements;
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

async function editorBlockContract(): Promise<AnalysisDelta> {
  const starts: readonly number[] = [5];
  const session = new AnalysisSession('Zoë\nShe left.', 'plain', undefined, starts);
  const { revision } = await session.ready;
  const cleared = await session.replaceBlocks(revision, 4, 5, '\n', [] as const);
  const paragraphs: number | undefined = (await session.selectedMeasurements({ editor: true })).editor?.paragraphs;
  void paragraphs;
  // @ts-expect-error A replacement must say which of its line feeds are separators.
  await session.replaceBlocks(cleared.revision, 4, 5, '\n');
  // @ts-expect-error Only projected plain text accepts explicit editor blocks.
  new AnalysisSession('Zoë\nShe left.', 'markdown', {}, starts);
  await session.close();
  return cleared;
}
void editorBlockContract;

async function coordinatedSessionContract(source: string, document: unknown): Promise<AnalysisDelta> {
  const session = new AnalysisSession(source, 'plain', {
    extract_evidence: false,
    diagnostics: ['transitions', 'pronoun-openings', 'alliteration', 'vague-words', 'sticky-sentences', 'unclear-speaker'],
    echo_dialogue: false,
    character_echoes: false,
  });
  const stamp: GraphStamp = (await session.ready).graph_stamp;
  const key: GraphKey = {
    producer: 'narrative-graph@0.12.4', schema: 1, format: 'plain', language: 'en',
    projection: 'scene', options: 'default', context: 'incoming', segmentation: 'plain', scope: 'full',
  };
  // @ts-expect-error The previous producer also used schema 1.
  await session.expectGraph(stamp, { ...key, producer: 'narrative-graph@0.12.3' });
  const pending = await session.expectGraph(stamp, key);
  const reason: GraphGapReason = 'boundary_context';
  const input: GraphTransfer = { kind: 'partial', document, gaps: [{ span: [0, 4], reason }] };
  const partial = await session.supplyGraph(pending.graph_stamp, key, source, input);
  const complete = await session.supplyGraph(partial.graph_stamp, key, source, { kind: 'full', document });
  const request: MeasurementRequest = {
    range: { start: 0, end: Buffer.byteLength(source) }, readability: 'lens',
    sentences: true, words: true, paragraphs: true, editor: true, rhythm: true,
    repetition: true, nearby_window: 30, lens_echoes: true, findings: true, speech: true,
  };
  const selected: SelectedMeasurements = await session.selectedMeasurements(request);
  const legacy: Measurements = await session.measurements(true);
  const coverage: EvidenceStatus = selected.evidence;
  const speakers: Coverage = coverage.speakers;
  const ranges: ByteSpan[] = selected.repetition?.flatMap(hit => hit.spans) ?? [];
  const speaker: string | null = selected.attributions?.[0]?.speaker ?? null;
  const grade: number | null = selected.readability?.smog.grade ?? null;
  void [legacy, speakers, ranges, speaker, grade, selected.editor?.dialogue_words, selected.status];
  // @ts-expect-error A partial transfer must carry its gaps.
  const missingGaps: GraphTransfer = { kind: 'partial', document };
  // @ts-expect-error Graph gaps accept only a byte pair and a reason.
  const extraField: GraphTransfer = { ...input, gaps: [{ span: [0, 4], reason, extra: true }] };
  // @ts-expect-error An unversioned revision cannot revoke coordinated evidence.
  const stale: GraphStamp = { revision: complete.revision };
  void [missingGaps, extraField, stale];
  const cleared = await session.clearGraph(complete.graph_stamp);
  await session.close();
  return cleared;
}
void coordinatedSessionContract;
