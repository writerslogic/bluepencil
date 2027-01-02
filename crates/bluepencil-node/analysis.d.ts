export type Diagnostic = 'adverbs' | 'filter' | 'hedges' | 'cliches' | 'tics' | 'passive' | 'nominalizations'
  | 'rhythm' | 'starters' | 'echoes' | 'repetition' | 'tense' | 'pov' | 'dialogue-tags' | 'agreement' | 'usage'
  | 'transitions' | 'pronoun-openings' | 'alliteration' | 'vague-words' | 'sticky-sentences' | 'unclear-speaker';
export type SourceFormat = 'plain' | 'markdown' | 'fountain' | 'html' | 'latex';
export type Assessment = 'unassessed' | 'incomplete' | 'finalized';
export interface ByteSpan { start: number; end: number }
/** One-based line and UTF-16 column. */
export interface Utf16Position { line: number; column: number }
/** A revision can have several generations of evidence, including after a correction. */
export interface GraphStamp { revision: number; generation: number }
export interface GraphKey {
  producer: 'narrative-graph@0.12.4';
  schema: 1;
  format: SourceFormat;
  language: string;
  /** Identity of the source and its block layout. */
  projection: string;
  /** Identity of the complete extraction configuration, including models and cast. */
  options: string;
  /** Identity of incoming context and resolved corrections. */
  context: string;
  segmentation: string;
  scope: 'full' | 'names_and_dialogue';
}
export type GraphGapReason = 'section_budget' | 'split_token' | 'boundary_context';
/** Native Graph JSON uses snake_case fields and scene-relative UTF-8 byte pairs. */
export type GraphTransfer =
  | { kind: 'full'; document: unknown }
  | { kind: 'partial'; document: unknown; gaps: ReadonlyArray<{ span: readonly [number, number]; reason: GraphGapReason }> }
  | { kind: 'names_and_dialogue'; document: unknown };
export type Coverage = 'pending' | 'complete' | 'partial' | 'unsupported' | 'failed';
export interface EvidenceStatus {
  names: Coverage;
  speech: Coverage;
  speakers: Coverage;
  gaps: Array<{ span: ByteSpan; reason: GraphGapReason | 'failed' }>;
}
export type AgreementStrategy = 'incumbent' | 'lattice' | 'selective' | 'learned'
  | 'contextual' | 'contextual-always' | 'contextual-structure';
/** A character the author names. */
export interface CastCharacter {
  /** The name to show, such as "Elizabeth Bennet". */
  name: string;
  /** Other names the text uses for the character, such as "Lizzy" or "Miss Bennet". */
  aliases?: string[];
  /** The character who tells the story as "I". */
  narrator?: boolean;
}
export interface Cast {
  characters?: CastCharacter[];
  /** Whether `characters` lists everyone who speaks, so that dialogue is given only to them. */
  complete?: boolean;
}
export interface AnalysisConfig {
  diagnostics?: Diagnostic[];
  depth?: 'immediate' | 'local' | 'contextual' | 'global';
  visible?: ByteSpan | null;
  echo_window?: number;
  echo_min_length?: number;
  include_names?: boolean;
  echo_dialogue?: boolean;
  character_echoes?: boolean;
  /** Words never reported as echoes. */
  echo_ignore?: string[];
  repeat_min?: number;
  repeat_max?: number;
  repeat_count?: number;
  long_sentence?: number;
  rhythm_run?: number;
  rhythm_tolerance?: number;
  starter_run?: number;
  drift_run?: number;
  min_drift_sentences?: number;
  min_dominance_percent?: number;
  agreement_in_quotes?: boolean;
  agreement_strategy?: AgreementStrategy;
  agreement_min_margin?: number;
  extract_evidence?: boolean;
  /** The characters, for the names and dialogue read when evidence is extracted. */
  cast?: Cast;
  max_source_bytes?: number;
  memory_budget_bytes?: number;
  /** The prose's language as a BCP 47 tag, such as `"es"` or `"pt-BR"`; `"en"` by default. Rules the language lacks support for stay unassessed. */
  language?: string;
}
/** Node JSON encodes absent values as null. WASM uses undefined. */
export interface AgreementExplanation<Absent = null> {
  revision: number;
  span: ByteSpan;
  quoted: boolean;
  model_used: boolean;
  outcome: 'repair' | 'keep' | 'abstain';
  margin: number | Absent;
  readings: Array<{
    role: 'finite' | 'noun' | 'imperative' | 'infinitive' | 'bare-complement' | 'participle' | 'modifier' | 'past' | 'irrealis' | 'protected-quotation' | 'unresolved';
    subject: {
      span: ByteSpan;
      person: 'first' | 'second' | 'third';
      number: 'singular' | 'plural' | 'either';
      relation: 'subject' | 'relative' | 'coordinated' | 'interrupted' | 'inverted' | 'existential';
    } | Absent;
    replacement: string | Absent;
    score: number;
  }>;
}
export interface TrackedFinding<Absent = null> {
  id: number;
  owner: number;
  finding: { rule: string; message: string; span: ByteSpan };
  related: ByteSpan | Absent;
  /** Replace finding.span in the containing revision. */
  replacement?: string;
}
export interface AnalysisDelta<Absent = null> {
  revision: number;
  sequence: number;
  graph_stamp: GraphStamp;
  evidence: EvidenceStatus;
  added: TrackedFinding<Absent>[];
  removed: number[];
  /** Shift surviving starts >= from_byte and ends > from_byte in old UTF-8 bytes. */
  suffix_shift?: { from_byte: number; shift: number };
  /** A listed owner moves both spans by `to - from`, overriding `suffix_shift`. */
  relocated: { owner: number; from: number; to: number }[];
  status: { diagnostic: Diagnostic; assessment: Assessment }[];
  pending: number;
  cancelled: boolean;
  resource_limited: boolean;
  retained_bytes: number;
  work: {
    retokenized_words: number; rescanned_bytes: number; reused_paragraphs: number; local_paragraphs: number;
    contextual_passes: number; global_passes: number; echo_paragraphs: number; ngram_paragraphs: number;
    usage_paragraphs: number; repetition_selections_reused: number; evidence_extractions: number;
    agreement_words: number; agreement_candidates: number; agreement_abstained: number; agreement_model_calls: number;
  };
}
export interface Measurements {
  revision: number; sequence: number;
  counts: {
    words: number; sentences: number; paragraphs: number; characters: number;
    characters_no_spaces: number; reading_minutes: number; speaking_minutes: number;
  };
  readability?: { flesch_reading_ease: number; flesch_kincaid_grade: number; gunning_fog: number;
    coleman_liau: number; automated_readability: number; words: number; sentences: number };
}
export interface AnalysisSnapshot<Absent = null> {
  revision: number;
  sequence: number;
  graph_stamp: GraphStamp;
  evidence: EvidenceStatus;
  findings: TrackedFinding<Absent>[];
  status: AnalysisDelta['status'];
}
export interface GrammarRequest {
  /** Return the earliest findings, with a limit from 1 through 65,536. */
  limit: number;
  /** Checks default to enabled. Outside English, disable spelling and supply a parse for repetition. */
  selection?: {
    repetition?: boolean;
    spelling?: boolean;
    /** Defaults to false. */
    common_typos_only?: boolean;
    whitespace?: boolean;
    /** Up to 4,096 project terms of at most 128 UTF-8 bytes each, lowercased before spelling checks. */
    dictionary?: readonly string[];
  };
  /** Universal Dependencies words in source order, with absolute UTF-8 byte spans. */
  parse?: readonly {
    span: ByteSpan;
    upos: string;
    /** Zero-based index in this parse including punctuation. Omit or use null for roots. */
    head?: number | null;
    deprel: string;
    pron_type?: string | null;
  }[];
}
export interface SelectedGrammar {
  revision: number;
  sequence: number;
  language: string;
  /** True when another qualifying finding was omitted. */
  limited: boolean;
  findings: Array<{
    kind: 'spelling' | 'repetition' | 'whitespace';
    span: ByteSpan;
    message: string;
    replacements: string[];
  }>;
}
export type ReadabilityMethod = 'blue_pencil' | 'lens';
export type Availability = 'complete' | 'insufficient_sample' | 'unsupported_language';
export interface MeasurementRequest {
  range?: ByteSpan;
  readability?: ReadabilityMethod;
  sentences?: boolean;
  words?: boolean;
  paragraphs?: boolean;
  editor?: boolean;
  rhythm?: boolean;
  repetition?: boolean;
  /** A positive word distance, used with repetition enabled. */
  nearby_window?: number;
  lens_echoes?: boolean;
  findings?: boolean;
  speech?: boolean;
}
/** Unrequested or unavailable measurements can be absent. All ranges are UTF-8 bytes. */
export interface SelectedMeasurements<Absent = null> {
  schema: 1;
  revision: number;
  sequence: number;
  range: ByteSpan;
  format: SourceFormat;
  language: string;
  counts: Measurements['counts'];
  graph_stamp: GraphStamp;
  evidence: EvidenceStatus;
  readability?: {
    method: ReadabilityMethod;
    availability: Availability;
    totals: { words: number; sentences: number; syllables: number; complex: number; letters: number };
    scores: NonNullable<Measurements['readability']> | Absent;
    dale_chall_difficult: number | Absent;
    dale_chall: number | Absent;
    per_paragraph_fkgl: number[];
    readability_variance: number | Absent;
    smog: {
      method: string;
      availability: Availability;
      grade: number | Absent;
      total_sentence_count: number;
      eligible_sentence_count: number;
      polysyllable_count: number;
      sampled_sentences: ByteSpan[];
    };
  };
  editor?: { words: number; sentences: number; paragraphs: number; dialogue_words: number };
  sentences?: ByteSpan[];
  words?: ByteSpan[];
  paragraphs?: ByteSpan[];
  rhythm?: {
    lengths: number[];
    summary: { count: number; mean: number; median: number; stdev: number; min: number; max: number };
    variation: number;
    findings: TrackedFinding['finding'][];
  };
  repetition?: Array<{ phrase: string; words: number; count: number; spans: ByteSpan[] }>;
  repetition_status?: Assessment;
  lens_echoes?: Array<{ word: string; spans: ByteSpan[]; context: ByteSpan }>;
  speech?: { dialogue_words: number; narration_words: number; ratio: number };
  attributions?: Array<{
    dialogue: ByteSpan;
    turn: ByteSpan;
    reporting: ByteSpan | Absent;
    supplied: boolean;
    tag: ByteSpan | Absent;
    kind: 'plain' | 'showy' | 'thought' | 'beat' | Absent;
    adverb: boolean;
    speaker: string | Absent;
    speaker_confidence: number | Absent;
  }>;
  findings?: TrackedFinding<Absent>[];
  status?: AnalysisDelta['status'];
}
