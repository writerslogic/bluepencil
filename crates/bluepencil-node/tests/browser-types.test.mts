import { AnalysisSession } from 'bluepencil-node/browser';
import type { AnalysisConfig, ByteSpan, GraphKey, GraphTransfer, MeasurementRequest } from 'bluepencil-node';

function readScene(text: string, config: AnalysisConfig, key: GraphKey, input: GraphTransfer, request: MeasurementRequest) {
  const session = AnalysisSession.with_blocks(text, [] as const, config);
  try {
    const pending = session.expect_graph(session.graph_stamp(), key);
    const current = session.supply_graph(pending.graph_stamp, key, text, input);
    const result = session.selected_measurements(request);
    const speakers: (string | undefined)[] = result.attributions?.map(turn => turn.speaker) ?? [];
    const related: (ByteSpan | undefined)[] = current.added.map(finding => finding.related);
    const grade: number | undefined = result.readability?.smog.grade;
    // @ts-expect-error Only a complete revision and generation can revoke a read.
    session.clear_graph(current.revision);
    // @ts-expect-error A partial read must declare its omitted ranges.
    session.supply_graph(current.graph_stamp, key, text, { kind: 'partial', document: {} });
    // @ts-expect-error This method is not a readability convention.
    session.selected_measurements({ readability: 'words' });
    return { speakers, related, grade };
  } finally {
    session.free();
  }
}
void readScene;
