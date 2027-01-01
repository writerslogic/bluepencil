import { parentPort } from "node:worker_threads";
import { Manuscript, ruleNames, ruleNote } from "../engine/bluepencil_web";
import { Project } from "./project";

if (!parentPort) throw new Error("Analysis requires a worker message port.");
const port = parentPort;
const rules = JSON.stringify(ruleNames());

interface Finding {
    rule: string;
    message: string;
    passage: string;
}

function visible(book: Manuscript, from: number, to: number): { truncated: boolean; findings: Finding[] } {
    const result: unknown = JSON.parse(book.visible(from, to, rules));
    const isFinding = (value: unknown): value is Finding => typeof value === "object" && value !== null
        && "rule" in value && typeof value.rule === "string" && "message" in value && typeof value.message === "string"
        && "passage" in value && typeof value.passage === "string";
    if (typeof result !== "object" || result === null || !("truncated" in result) || typeof result.truncated !== "boolean"
        || !("findings" in result) || !Array.isArray(result.findings) || !result.findings.every(isFinding)) {
        throw new Error("Invalid manuscript findings.");
    }
    return { truncated: result.truncated, findings: result.findings };
}

function explain(finding: Finding): Finding & { label: string } {
    const note = ruleNote(finding.rule);
    if (!note) return { ...finding, label: finding.rule };
    return { ...finding, label: note[0], message: `${note[0]}: ${finding.message}\n${note[1]}` };
}

let manuscript: Manuscript | undefined;
let project = new Project(undefined);
let version = 0;
let generation = 0;
let configuration = 0;
let configError: string | undefined;
let shown: Pick<Finding, "rule" | "passage">[] = [];
let viewport = { from: 0, to: 0 };
let scheduled: NodeJS.Immediate | undefined;
let reports: number[] = [];
/** Once analysis ends: whether the editor was sent every finding, or there are too many to list. */
let listed: "all" | "visible" | undefined;
let sent = "";

function rejectReport(id: number, message: string): void {
    port.postMessage({ type: "error", id, version, generation, configuration, message });
}

function invalidate(): void {
    for (const id of reports) rejectReport(id, "Manuscript changed during the report.");
    reports = [];
    listed = undefined;
    sent = "";
    shown = [];
}

function publish(): void {
    if (!manuscript || listed === "all") return;
    let findings: Finding[] | undefined;
    if (!listed && manuscript.finished()) {
        const progress: unknown = JSON.parse(manuscript.progress());
        if (typeof progress !== "object" || progress === null || !("length" in progress)
            || typeof progress.length !== "number" || !Number.isSafeInteger(progress.length) || progress.length < 0) {
            throw new Error("Invalid manuscript length.");
        }
        const whole = visible(manuscript, 0, progress.length);
        // A finished assessment can change coverage without changing a single finding.
        const evidence = "evidence" in progress ? progress.evidence : undefined;
        port.postMessage({ type: "coverage", version, generation, configuration, evidence });
        listed = whole.truncated ? "visible" : "all";
        if (listed === "all") findings = whole.findings;
    }
    findings ??= visible(manuscript, viewport.from, viewport.to).findings;
    const message = JSON.stringify(findings);
    if (message === sent) return;
    sent = message;
    shown = findings.map(({ rule, passage }) => ({ rule, passage }));
    port.postMessage({ type: "findings", version, generation, configuration, findings: findings.map(explain) });
}
/** The editor clears the findings on an error, so the next ones are sent even if they are the same. */
function fail(error: unknown): void {
    invalidate();
    port.postMessage({ type: "error", version, generation, configuration, message: String(error) });
}
function report(id: number): void {
    try {
        if (!manuscript) throw new Error("Open a manuscript before requesting a report.");
        const analysis: unknown = JSON.parse(manuscript.report());
        port.postMessage({ type: "report", version, generation, configuration, id, analysis });
    } catch (error) {
        rejectReport(id, String(error));
    }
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
    let changed = false;
    try {
        if (!manuscript) throw new Error("Open a manuscript before configuring it.");
        changed = project.configure(manuscript);
    } catch (cause) {
        error = cause instanceof Error ? cause.message : String(cause);
    }
    if (changed || configError !== error) {
        invalidate();
        configuration++;
    }
    configError = error;
    if (error && scheduled) {
        clearImmediate(scheduled);
        scheduled = undefined;
    }
    port.postMessage({ type: "project", version, generation, configuration, files: project.files, error });
}
function dismiss(request: Record<string, unknown>): void {
    let error: string | undefined;
    try {
        const { passage, rule, root } = request;
        if (!manuscript || configError || request.version !== version || request.generation !== generation
            || request.configuration !== configuration || typeof passage !== "string" || !passage
            || typeof rule !== "string" || typeof root !== "string" || !root
            || !shown.some(f => f.rule === rule && f.passage === passage)) {
            throw new Error("This observation is no longer current.");
        }
        project.dismiss(passage, rule, root);
    } catch (cause) {
        error = cause instanceof Error ? cause.message : String(cause);
    }
    port.postMessage({ type: "dismissed", version, generation, configuration, error });
}

port.on("message", request => {
    try {
        if (request.type === "initialize") {
            invalidate();
            if (manuscript) configuration++;
            version = request.version;
            generation = request.generation;
            manuscript?.free();
            manuscript = new Manuscript(request.text, request.format);
            viewport = request.viewport;
            project = new Project(request.file);
            configure();
        } else if (request.type === "edit") {
            invalidate();
            version = request.version;
            generation = request.generation;
            for (const change of request.changes) manuscript!.replace(change.from, change.to, change.text);
            viewport = request.viewport;
        } else if (request.type === "visible") {
            viewport = request.viewport;
        } else if (request.type === "configure") {
            configure();
        } else if (request.type === "dismiss") {
            dismiss(request);
            return;
        } else if (request.type === "report") {
            if (configError) rejectReport(request.id, configError);
            else if (!manuscript || manuscript.finished()) report(request.id);
            else if (reports.length < 8) {
                reports.push(request.id);
                schedule();
            } else rejectReport(request.id, "Too many pending reports.");
            return;
        }
        if (configError) return;
        manuscript!.prioritize(viewport.from, viewport.to);
        publish();
        if (!manuscript!.finished()) schedule();
    } catch (error) {
        if (scheduled) clearImmediate(scheduled);
        scheduled = undefined;
        fail(error);
    }
});
