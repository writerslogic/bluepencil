import { EventEmitter } from 'node:events';

export type Diagnostic = 'adverbs' | 'filter' | 'hedges' | 'cliches' | 'tics' | 'passive' | 'nominalizations' | 'rhythm' | 'starters' | 'echoes' | 'repetition' | 'tense' | 'pov' | 'dialogue-tags' | 'agreement' | 'usage';
export interface ByteSpan { start: number; end: number }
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
export interface AgreementExplanation {
  revision: number;
  span: ByteSpan;
  quoted: boolean;
  model_used: boolean;
  outcome: 'repair' | 'keep' | 'abstain';
  margin: number | null;
  readings: Array<{
    role: 'finite' | 'noun' | 'imperative' | 'infinitive' | 'bare-complement' | 'participle' | 'modifier' | 'past' | 'irrealis' | 'protected-quotation' | 'unresolved';
    subject: {
      span: ByteSpan;
      person: 'first' | 'second' | 'third';
      number: 'singular' | 'plural' | 'either';
      relation: 'subject' | 'relative' | 'coordinated' | 'interrupted' | 'inverted' | 'existential';
    } | null;
    replacement: string | null;
    score: number;
  }>;
}
export interface TrackedFinding {
  id: number;
  owner: number;
  finding: { rule: string; message: string; span: ByteSpan };
  related: ByteSpan | null;
  /** Replace finding.span in the containing revision. */
  replacement?: string;
}
export interface AnalysisDelta {
  revision: number;
  sequence: number;
  added: TrackedFinding[];
  removed: number[];
  relocated: { owner: number; from: number; to: number }[];
  status: { diagnostic: Diagnostic; assessment: 'unassessed' | 'incomplete' | 'finalized' }[];
  pending: number;
  cancelled: boolean;
  resource_limited: boolean;
  retained_bytes: number;
  work: { retokenized_words: number; rescanned_bytes: number; reused_paragraphs: number; local_paragraphs: number; contextual_passes: number; global_passes: number; echo_paragraphs: number; ngram_paragraphs: number; repetition_selections_reused: number; evidence_extractions: number; agreement_words: number; agreement_candidates: number; agreement_abstained: number; agreement_model_calls: number };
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
export interface AnalysisSnapshot { revision: number; sequence: number; findings: TrackedFinding[]; status: AnalysisDelta['status'] }
/** All editing and analysis occurs on a dedicated worker; edit ranges use UTF-8 bytes.
 * Apply each returned mutation delta in order, then progressive delta events for its revision.
 * A new configure call supplies a complete configuration with defaults for omitted fields.
 */
export declare class AnalysisSession extends EventEmitter {
  constructor(source: string, format?: 'plain' | 'markdown' | 'fountain' | 'html' | 'latex', config?: AnalysisConfig);
  readonly ready: Promise<AnalysisDelta>;
  replace(start: number, end: number, replacement: string): Promise<AnalysisDelta>;
  configure(config: AnalysisConfig): Promise<AnalysisDelta>;
  setEvidence(revision: number, evidence: unknown): Promise<AnalysisDelta>;
  currentFindings(start?: number, end?: number): Promise<AnalysisSnapshot>;
  /** Explain the target at a UTF-8 byte offset, including readings that keep the text. */
  explainAgreement(revision: number, byte: number): Promise<AgreementExplanation | null>;
  /** Apply an active agreement finding. Rejects obsolete revisions and withdrawn findings. */
  applyAgreement(revision: number, id: number): Promise<AnalysisDelta>;
  measurements(readability?: boolean): Promise<Measurements>;
  /** One-based line and UTF-16 column. */
  utf16Position(byte: number): Promise<{ line: number; column: number }>;
  byteOffset(line: number, utf16Column: number): Promise<number>;
  clearCaches(): Promise<AnalysisDelta>;
  cancel(): Promise<void>;
  resume(): Promise<void>;
  close(): Promise<void>;
  on(event: 'delta', listener: (delta: AnalysisDelta) => void): this;
  on(event: 'error', listener: (error: Error) => void): this;
  on(event: 'analysisError', listener: (error: Error) => void): this;
  on(event: string | symbol, listener: (...args: any[]) => void): this;
}
