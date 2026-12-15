import { parentPort } from "node:worker_threads";
import { Manuscript, ruleNames, ruleNote } from "../engine/bluepencil_web";
import { Project } from "./project";

const rules = JSON.stringify(ruleNames());

function explain(finding: { rule: string; message: string }): { rule: string; label: string; message: string } {
    const note = ruleNote(finding.rule);
    if (!note) return { ...finding, label: finding.rule };
    return { ...finding, label: note[0], message: `${note[0]}: ${finding.message}\n${note[1]}` };
}

let manuscript: Manuscript | undefined;
let project = new Project(undefined);
let version = 0;
let generation = 0;
let viewport = { from: 0, to: 0 };
let scheduled: NodeJS.Immediate | undefined;
let reports: number[] = [];
/** Once analysis ends: whether the editor was sent every finding, or there are too many to list. */
let listed: "all" | "visible" | undefined;
let sent = "";

function publish(): void {
    if (!manuscript || listed === "all") return;
    let findings;
    if (!listed && manuscript.finished()) {
        const whole = JSON.parse(manuscript.visible(0, JSON.parse(manuscript.progress()).length, rules));
        listed = whole.truncated ? "visible" : "all";
        if (listed === "all") findings = whole.findings;
    }
    findings ??= JSON.parse(manuscript.visible(viewport.from, viewport.to, rules)).findings;
    const message = JSON.stringify([generation, findings]);
    if (message === sent) return;
    sent = message;
    parentPort!.postMessage({ type: "findings", version, generation, findings: findings.map(explain) });
}
/** The editor clears the findings on an error, so the next ones are sent even if they are the same. */
function fail(error: unknown, id?: number): void {
    listed = undefined;
    sent = "";
    parentPort!.postMessage({ type: "error", id, version, generation, message: String(error) });
}
function report(id: number): void {
    parentPort!.postMessage({ type: "report", version, generation, id, analysis: JSON.parse(manuscript!.report()) });
}
function schedule(): void {
    if (scheduled || !manuscript) return;
    scheduled = setImmediate(() => {
        scheduled = undefined;
        try {
            const pause = performance.now() + 8;
            do manuscript!.advance();
            while (!manuscript!.finished() && performance.now() < pause);
            publish();
            if (manuscript!.finished()) {
                for (const id of reports) report(id);
                reports = [];
            } else schedule();
        } catch (error) {
            fail(error);
        }
    });
}
function configure(): void {
    let error: string | undefined;
    try {
        if (project.configure(manuscript!)) listed = undefined;
    } catch (cause) {
        error = (cause as Error).message;
    }
    parentPort!.postMessage({ type: "project", files: project.files, error });
}
function dismiss(passage: string, rule: string, root: string): void {
    let error: string | undefined;
    try {
        project.dismiss(passage, rule, root);
    } catch (cause) {
        error = cause instanceof Error ? cause.message : String(cause);
    }
    parentPort!.postMessage({ type: "dismissed", error });
}

parentPort!.on("message", request => {
    try {
        if (request.type === "initialize") {
            version = request.version;
            generation = request.generation;
            manuscript?.free();
            manuscript = new Manuscript(request.text, request.format);
            viewport = request.viewport;
            project = new Project(request.file);
            listed = undefined;
            sent = "";
            configure();
        } else if (request.type === "edit") {
            for (const id of reports) parentPort!.postMessage({ type: "error", id, version, generation, message: "Manuscript changed during the report." });
            reports = [];
            version = request.version;
            generation = request.generation;
            listed = undefined;
            for (const change of request.changes) manuscript!.replace(change.from, change.to, change.text);
            viewport = request.viewport;
        } else if (request.type === "visible") {
            viewport = request.viewport;
        } else if (request.type === "configure") {
            configure();
        } else if (request.type === "dismiss") {
            dismiss(request.passage, request.rule, request.root);
            return;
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
        fail(error, request.id);
    }
});
