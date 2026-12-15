import { parentPort } from "node:worker_threads";
import { Manuscript, ruleNote } from "../engine/bluepencil_web";

const rules = JSON.stringify(["adverb", "filter", "hedge", "filler", "intensifier", "pacing", "cliche-idiom", "cliche-fiction", "cliche-essay", "redundancy", "ai-prose", "nominal", "passive", "echo", "repeated-phrase", "repeated-starter", "monotony", "long-sentence", "tense-drift", "pov-drift", "dialogue-tag", "dialogue-beat", "adverbial-tag"]);

function explain(finding: { rule: string; message: string }): { rule: string; message: string } {
    const note = ruleNote(finding.rule);
    return note ? { ...finding, message: `${note[0]}: ${finding.message}\n${note[1]}` } : finding;
}

let manuscript: Manuscript | undefined;
let version = 0;
let generation = 0;
let viewport = { from: 0, to: 0 };
let scheduled: NodeJS.Immediate | undefined;
let reports: number[] = [];

function publish(): void {
    if (!manuscript) return;
    const review = JSON.parse(manuscript.visible(viewport.from, viewport.to, rules));
    parentPort!.postMessage({ type: "findings", version, generation, findings: review.findings.map(explain), complete: review.complete });
}
function report(id: number): void {
    parentPort!.postMessage({ type: "report", version, generation, id, analysis: JSON.parse(manuscript!.report()) });
}
function schedule(): void {
    if (scheduled || !manuscript) return;
    scheduled = setImmediate(() => {
        scheduled = undefined;
        try {
            manuscript!.advance();
            publish();
            if (manuscript!.finished()) {
                for (const id of reports) report(id);
                reports = [];
            } else schedule();
        } catch (error) {
            parentPort!.postMessage({ type: "error", version, generation, message: String(error) });
        }
    });
}

parentPort!.on("message", request => {
    try {
        if (request.type === "initialize") {
            version = request.version;
            generation = request.generation;
            manuscript?.free();
            manuscript = new Manuscript(request.text, request.format);
            viewport = request.viewport;
        } else if (request.type === "edit") {
            for (const id of reports) parentPort!.postMessage({ type: "error", id, version, generation, message: "Manuscript changed during the report." });
            reports = [];
            version = request.version;
            generation = request.generation;
            for (const change of request.changes) manuscript!.replace(change.from, change.to, change.text);
            viewport = request.viewport;
        } else if (request.type === "visible") {
            viewport = request.viewport;
        } else if (request.type === "report") {
            if (manuscript!.finished()) report(request.id);
            else if (reports.length < 8) reports.push(request.id);
            else throw new Error("Too many pending reports.");
        }
        manuscript!.prioritize(viewport.from, viewport.to);
        publish();
        if (!manuscript!.finished()) schedule();
    } catch (error) {
        if (scheduled) clearImmediate(scheduled);
        scheduled = undefined;
        parentPort!.postMessage({ type: "error", id: request.id, version, generation, message: String(error) });
    }
});
