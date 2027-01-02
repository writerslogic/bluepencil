import { EventEmitter } from 'node:events';
import type {
  AgreementExplanation, AnalysisConfig, AnalysisDelta, AnalysisSnapshot, GrammarRequest, GraphKey, GraphStamp,
  GraphTransfer, MeasurementRequest, Measurements, SelectedGrammar, SelectedMeasurements, SourceFormat, Utf16Position,
} from './analysis.js';

export * from './analysis.js';

/** All editing and analysis occurs on a dedicated worker; edit ranges use UTF-8 bytes.
 * Apply mutation responses and progressive events in sequence order, including while an edit is pending.
 * A new configure call supplies a complete configuration with defaults for omitted fields.
 */
export declare class AnalysisSession extends EventEmitter {
  constructor(source: string, format?: SourceFormat, config?: AnalysisConfig, blockStarts?: undefined);
  /** In plain text, explicit starts follow separator LFs in UTF-8 bytes. Other LFs are hard breaks. */
  constructor(source: string, format: 'plain', config?: AnalysisConfig, blockStarts?: readonly number[]);
  readonly ready: Promise<AnalysisDelta>;
  replace(start: number, end: number, replacement: string): Promise<AnalysisDelta>;
  /** Starts are UTF-8 offsets in the replacement. Requires a session initialized with explicit blocks. */
  replaceBlocks(revision: number, start: number, end: number, replacement: string, blockStarts: readonly number[]): Promise<AnalysisDelta>;
  configure(config: AnalysisConfig): Promise<AnalysisDelta>;
  setEvidence(revision: number, evidence: unknown): Promise<AnalysisDelta>;
  /** Register an extraction before dispatch. Use the returned graph_stamp for supplyGraph. */
  expectGraph(stamp: GraphStamp, key: GraphKey): Promise<AnalysisDelta>;
  /** Attach the exact masked prose sent to Graph and its matching extraction. */
  supplyGraph(stamp: GraphStamp, key: GraphKey, prose: string, input: GraphTransfer): Promise<AnalysisDelta>;
  /** Withdraw the current product or pending request. An obsolete stamp rejects. */
  clearGraph(stamp: GraphStamp): Promise<AnalysisDelta>;
  currentFindings(start?: number, end?: number): Promise<AnalysisSnapshot>;
  /** Explain the target at a UTF-8 byte offset, including readings that keep the text. */
  explainAgreement(revision: number, byte: number): Promise<AgreementExplanation | null>;
  /** Apply an active agreement finding. Rejects obsolete revisions and withdrawn findings. */
  applyAgreement(revision: number, id: number): Promise<AnalysisDelta>;
  measurements(readability?: boolean): Promise<Measurements>;
  selectedMeasurements(request?: MeasurementRequest): Promise<SelectedMeasurements>;
  /** Check the current prose without reading Graph or advancing diagnostics. */
  selectedGrammar(request: GrammarRequest): Promise<SelectedGrammar>;
  /** One-based line and UTF-16 column. */
  utf16Position(byte: number): Promise<Utf16Position>;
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
