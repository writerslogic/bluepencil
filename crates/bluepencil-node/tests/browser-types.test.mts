import { AnalysisSession } from 'bluepencil-node/browser';
import type {
  AnalysisConfig, ByteSpan, GrammarRequest, GraphKey, GraphTransfer, MeasurementRequest, SelectedGrammar,
} from 'bluepencil-node';

function readScene(text: string, config: AnalysisConfig, key: GraphKey, input: GraphTransfer, request: MeasurementRequest) {
  const session = AnalysisSession.with_blocks(text, [] as const, config);
  try {
    const pending = session.expect_graph(session.graph_stamp(), key);
    const current = session.supply_graph(pending.graph_stamp, key, text, input);
    const result = session.selected_measurements(request);
    const checks: GrammarRequest = { limit: 4, selection: { repetition: false, spelling: false } };
    const grammar: SelectedGrammar = session.selected_grammar(checks);
    const speakers: (string | undefined)[] = result.attributions?.map(turn => turn.speaker) ?? [];
    const related: (ByteSpan | undefined)[] = current.added.map(finding => finding.related);
    const grade: number | undefined = result.readability?.smog.grade;
    // @ts-expect-error Only a complete revision and generation can revoke a read.
    session.clear_graph(current.revision);
    // @ts-expect-error A partial read must declare its omitted ranges.
    session.supply_graph(current.graph_stamp, key, text, { kind: 'partial', document: {} });
    // @ts-expect-error This method is not a readability convention.
    session.selected_measurements({ readability: 'words' });
    // @ts-expect-error Grammar selection flags must be boolean.
    session.selected_grammar({ limit: 1, selection: { spelling: 'false' } });
    return { speakers, related, grade, grammar };
  } finally {
    session.free();
  }
}
void readScene;
