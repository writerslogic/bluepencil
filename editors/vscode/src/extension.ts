import * as cp from "node:child_process";
import * as vscode from "vscode";
import { Worker } from "node:worker_threads";
import { basename, dirname, join } from "node:path";
import {
    CloseAction,
    ErrorAction,
    LanguageClient,
    LanguageClientOptions,
    ServerOptions,
    State,
    TransportKind,
} from "vscode-languageclient/node";

const SUPPORTED_LANGUAGES = ["markdown", "fountain", "latex"];
const SUPPORTED_EXTENSIONS = [".md", ".markdown", ".mdown", ".mkd", ".mdx", ".fountain", ".spmd", ".tex", ".latex", ".ltx", ".txt"];

const DISMISS = "bluepencil.dismissFinding";

let client: LanguageClient | undefined;
let output: vscode.OutputChannel;
let diagnostics: vscode.DiagnosticCollection;
let coverageStatus: vscode.StatusBarItem;
let lspUnavailableWarned = false;
interface BundledSession {
    readonly id: number;
    readonly document: vscode.TextDocument;
    worker: Worker;
    version: number;
    generation: number;
    configuration: number;
    /** What the Problems panel shows for this document now. */
    shown: { finding: BundledFinding; diagnostic: vscode.Diagnostic }[];
    /** The configuration in use and the word lists it names. */
    files: string[];
    configError?: string;
    speechNotice: string | undefined;
    reports: Map<number, { resolve: (analysis: BundledAnalysis) => void; reject: (error: Error) => void }>;
}
const sessions = new Map<string, BundledSession>();
const watchers = new Map<string, vscode.FileSystemWatcher>();
let nextSession = 0;
let nextReport = 0;

function dialogueNotice(review: unknown): string | undefined {
    if (typeof review !== "object" || review === null || !("evidence" in review)) return;
    const evidence = review.evidence;
    if (typeof evidence !== "object" || evidence === null || !("speech" in evidence)) return;
    switch (evidence.speech) {
        case "partial": return "Dialogue checks covered only part of this manuscript.";
        case "failed": return "Dialogue checks failed.";
        case "unsupported": return "Dialogue checks are unavailable for this language.";
        case "pending": return "Dialogue checks are pending.";
        default: return;
    }
}

function showCoverage(): void {
    const doc = vscode.window.activeTextEditor?.document;
    const notice = doc && sessions.get(doc.uri.toString())?.speechNotice;
    if (!notice || isLspRunning()) {
        coverageStatus.hide();
        return;
    }
    coverageStatus.tooltip = notice;
    coverageStatus.show();
}

function clearResults(session: BundledSession): void {
    diagnostics.delete(session.document.uri);
    session.shown = [];
    session.speechNotice = undefined;
    showCoverage();
}

function closeSession(key: string): void {
    const session = sessions.get(key);
    if (!session) return;
    sessions.delete(key);
    showCoverage();
    diagnostics.delete(vscode.Uri.parse(key));
    for (const report of session.reports.values()) report.reject(new Error("Analysis session closed."));
    session.reports.clear();
    void session.worker.terminate();
    watchProjects();
}

/** Has every session read its configuration again; one that is unchanged costs nothing. */
function refreshProjects(): void {
    for (const session of sessions.values()) session.worker.postMessage({ type: "configure" });
}

function watch(pattern: vscode.GlobPattern): vscode.FileSystemWatcher {
    const watcher = vscode.workspace.createFileSystemWatcher(pattern);
    watcher.onDidChange(refreshProjects);
    watcher.onDidCreate(refreshProjects);
    watcher.onDidDelete(refreshProjects);
    return watcher;
}

/** Watches the files the open documents are configured by, which can lie outside the workspace. */
function watchProjects(): void {
    const wanted = new Set([...sessions.values()].flatMap(session => session.files));
    for (const [path, watcher] of watchers) {
        if (wanted.has(path)) continue;
        watcher.dispose();
        watchers.delete(path);
    }
    for (const path of wanted) {
        if (!watchers.has(path)) watchers.set(path, watch(new vscode.RelativePattern(vscode.Uri.file(dirname(path)), basename(path))));
    }
}

function viewportFor(doc: vscode.TextDocument): { from: number; to: number } {
    const last = doc.lineAt(doc.lineCount-1);
    const length = doc.offsetAt(last.range.end);
    const editor = vscode.window.visibleTextEditors.find(editor => editor.document.uri.toString() === doc.uri.toString());
    const start = editor?.visibleRanges[0]?.start;
    const end = editor?.visibleRanges.at(-1)?.end;
    const from = start ? Math.max(0, doc.offsetAt(start) - 500) : 0;
    const to = Math.min(length, end ? doc.offsetAt(end) + 500 : 5000);
    const splitsPair = (offset: number) => {
        const at = doc.positionAt(offset);
        return at.character > 0 && /[\uD800-\uDBFF][\uDC00-\uDFFF]/.test(
            doc.lineAt(at.line).text.slice(at.character - 1, at.character + 1),
        );
    };
    return { from: splitsPair(from) ? from - 1 : from, to: splitsPair(to) ? to + 1 : to };
}

interface OffsetRange {
    start: number;
    end: number;
}

interface BundledFinding extends OffsetRange {
    rule: string;
    label: string;
    message: string;
    /** The sentence a dismissal quotes; empty when there is none. */
    passage: string;
    related?: OffsetRange;
    fix?: OffsetRange & { title: string; text: string; correction: boolean };
}

interface BundledAnalysis {
    words: number;
    sentences: number;
    findings: BundledFinding[];
    truncated: boolean;
    evidence?: unknown;
}

/** bluepencil's `list_command` JSON shape: { total, per_1k_words, summary, findings }. */
interface LocatedFinding {
    file: string;
    line: number;
    column: number;
    end_line: number;
    end_column: number;
    rule: string;
    message: string;
    text: string;
}

interface ListCommandOutput {
    total: number;
    per_1k_words: number;
    summary: unknown;
    findings: LocatedFinding[];
}

export function activate(context: vscode.ExtensionContext): void {
    output = vscode.window.createOutputChannel("bluepencil");
    diagnostics = vscode.languages.createDiagnosticCollection("bluepencil");
    coverageStatus = vscode.window.createStatusBarItem("bluepencil.coverage", vscode.StatusBarAlignment.Left);
    coverageStatus.name = "bluepencil dialogue checks";
    coverageStatus.text = "$(warning) bluepencil · Dialogue checks incomplete";
    context.subscriptions.push(output, diagnostics, coverageStatus, vscode.window.onDidChangeActiveTextEditor(showCoverage));

    context.subscriptions.push(
        vscode.commands.registerCommand("bluepencil.checkFile", () => runCliCheckOnActiveEditor()),
        vscode.commands.registerCommand("bluepencil.runReport", () => runReportCommand()),
        vscode.commands.registerCommand("bluepencil.restartLsp", () => restartLanguageClient(context)),
        // The language client registers the server's own `bluepencil.dismiss`.
        vscode.commands.registerCommand(DISMISS, dismissFinding),
        vscode.languages.registerCodeActionsProvider([{ scheme: "file" }, { scheme: "untitled" }], { provideCodeActions }, {
            providedCodeActionKinds: [vscode.CodeActionKind.QuickFix],
        }),
        watch("**/bluepencil.toml"),
    );

    context.subscriptions.push(
        vscode.workspace.onDidSaveTextDocument((doc) => {
            refreshProjects();
            if (isSupportedDocument(doc) && !isLspRunning()) {
                void runCheck(doc);
            }
        }),
    );

    context.subscriptions.push(vscode.workspace.onDidChangeTextDocument(({ document, contentChanges }) => {
        if (!isSupportedDocument(document) || isLspRunning()) return;
        // The CLI reads the saved file, so it runs on save. A session from before the switch to it
        // would go on offering edits at positions that have moved.
        if (usesCli(document)) {
            closeSession(document.uri.toString());
            return;
        }
        const session = sessions.get(document.uri.toString());
        if (!session) {
            diagnostics.delete(document.uri);
            runBundledCheck(document);
            return;
        }
        clearResults(session);
        session.version = document.version;
        session.worker.postMessage({ type: "edit", generation: ++session.generation, version: document.version, viewport: viewportFor(document),
            changes: [...contentChanges].sort((a,b) => b.rangeOffset-a.rangeOffset).map(change => ({
                from: change.rangeOffset, to: change.rangeOffset+change.rangeLength, text: change.text,
            })),
        });
    }));

    // A document opens before its editor is on screen, so wait for the editor.
    context.subscriptions.push(vscode.window.onDidChangeVisibleTextEditors((editors) => {
        if (isLspRunning()) return;
        for (const { document: doc } of editors) {
            if (isSupportedDocument(doc) && !diagnostics.has(doc.uri)) void runCheck(doc);
        }
    }));

    context.subscriptions.push(
        vscode.workspace.onDidCloseTextDocument((doc) => {
            diagnostics.delete(doc.uri);
            closeSession(doc.uri.toString());
        }),
    );

    context.subscriptions.push(vscode.window.onDidChangeTextEditorVisibleRanges(({ textEditor }) => {
        if (!isSupportedDocument(textEditor.document) || isLspRunning() || usesCli(textEditor.document)) return;
        if (!sessions.has(textEditor.document.uri.toString())) runBundledCheck(textEditor.document);
        const session = sessions.get(textEditor.document.uri.toString());
        session?.worker.postMessage({ type: "visible", viewport: viewportFor(textEditor.document) });
    }));

    void startLanguageClient(context);
    for (const { document: doc } of vscode.window.visibleTextEditors) {
        if (isSupportedDocument(doc)) void runCheck(doc);
    }
}

export async function deactivate(): Promise<void> {
    for (const key of sessions.keys()) closeSession(key);
    if (client) {
        await client.stop();
        client = undefined;
    }
}

function isLspRunning(): boolean {
    return client !== undefined && client.state === State.Running;
}

/** The CLI reads files from disk, so unsaved documents always use the bundled engine. */
function usesCli(doc: vscode.TextDocument): boolean {
    return doc.uri.scheme === "file" && vscode.workspace.getConfiguration("bluepencil", doc.uri).get<boolean>("cli.enable", false);
}

function isSupportedDocument(doc: vscode.TextDocument): boolean {
    if (SUPPORTED_LANGUAGES.includes(doc.languageId)) {
        return true;
    }
    if (doc.uri.scheme === "untitled" && doc.languageId === "plaintext") return true;
    const fsPath = doc.uri.fsPath.toLowerCase();
    return SUPPORTED_EXTENSIONS.some((ext) => fsPath.endsWith(ext));
}

async function startLanguageClient(context: vscode.ExtensionContext): Promise<void> {
    const config = vscode.workspace.getConfiguration("bluepencil");
    if (!config.get<boolean>("lsp.enable", false)) {
        return;
    }

    const serverPath = config.get<string>("lsp.path", "bluepencil-lsp");

    const serverOptions: ServerOptions = {
        run: { command: serverPath, transport: TransportKind.stdio },
        debug: { command: serverPath, transport: TransportKind.stdio },
    };

    const clientOptions: LanguageClientOptions = {
        documentSelector: [
            ...["file", "untitled"].flatMap((scheme) => SUPPORTED_LANGUAGES.map((language) => ({ scheme, language }))),
            { scheme: "untitled", language: "plaintext" },
            { scheme: "file", pattern: `**/*{${SUPPORTED_EXTENSIONS.join(",")}}` },
        ],
        outputChannel: output,
        synchronize: {
            fileEvents: vscode.workspace.createFileSystemWatcher("**/*.{md,markdown,fountain,tex}"),
        },
        // A missing binary would otherwise make the default handler retry and notify repeatedly.
        errorHandler: {
            error: () => ({ action: ErrorAction.Shutdown, message: undefined, handled: true }),
            closed: () => ({ action: CloseAction.DoNotRestart, handled: true }),
        },
    };

    client = new LanguageClient("bluepencil", "bluepencil", serverOptions, clientOptions);

    try {
        await client.start();
        output.appendLine(`bluepencil-lsp started (${serverPath}).`);
        diagnostics.clear();
        for (const key of sessions.keys()) closeSession(key);
        context.subscriptions.push({ dispose: () => void client?.stop() });
    } catch (err) {
        output.appendLine(`bluepencil-lsp failed to start: ${errorMessage(err)}`);
        client = undefined;
        if (!lspUnavailableWarned) {
            lspUnavailableWarned = true;
            output.appendLine(
                `bluepencil-lsp not found or failed to launch (looked for "${serverPath}"); using the bundled analysis engine.`,
            );
            void vscode.window.setStatusBarMessage(
                "bluepencil: using bundled analysis",
                8000,
            );
        }
    }
}

async function restartLanguageClient(context: vscode.ExtensionContext): Promise<void> {
    if (client) {
        await client.stop();
        client = undefined;
    }
    diagnostics.clear();
    lspUnavailableWarned = false;
    await startLanguageClient(context);
}

async function runCliCheckOnActiveEditor(): Promise<void> {
    const editor = vscode.window.activeTextEditor;
    if (!editor) {
        void vscode.window.showWarningMessage("bluepencil: no active editor.");
        return;
    }
    await runCheck(editor.document);
}

function inputFormat(doc: vscode.TextDocument): string {
    const path = doc.uri.fsPath.toLowerCase();
    if (doc.languageId === "fountain" || path.endsWith(".fountain") || path.endsWith(".spmd")) return "fountain";
    if (doc.languageId === "latex" || /\.(tex|latex|ltx)$/.test(path)) return "latex";
    if (doc.languageId === "html" || /\.x?html?$/.test(path)) return "html";
    if (path.endsWith(".txt") || doc.languageId === "plaintext") return "plain";
    return "markdown";
}

function ensureSession(doc: vscode.TextDocument): BundledSession {
    const key = doc.uri.toString();
    const existing = sessions.get(key);
    if (existing) return existing;
    if (sessions.size >= 4) closeSession(sessions.keys().next().value!);
    const session: BundledSession = {
        id: ++nextSession,
        document: doc,
        worker: new Worker(join(__dirname, "analysis-worker.js")),
        version: doc.version,
        generation: 0,
        configuration: 0,
        shown: [],
        files: [],
        speechNotice: undefined,
        reports: new Map(),
    };
    sessions.set(key, session);
    session.worker.on("message", message => {
        if (sessions.get(key) !== session) return;
        if (message.type === "project") {
            const configuration: unknown = message.configuration;
            if (typeof configuration !== "number" || !Number.isSafeInteger(configuration) || configuration < session.configuration) return;
            if (configuration !== session.configuration) {
                session.configuration = configuration;
                clearResults(session);
            }
            session.files = message.files;
            watchProjects();
            // Documents that share a broken configuration report it once.
            const reported = [...sessions.values()].some(({ configError }) => configError === message.error);
            if (message.error && !reported) void vscode.window.showErrorMessage(`bluepencil: ${message.error}`);
            session.configError = message.error;
            return;
        }
        if (message.type === "dismissed") {
            if (message.error) void vscode.window.showErrorMessage(`bluepencil could not dismiss this: ${message.error}`);
            else refreshProjects();
            return;
        }
        const current = message.version === doc.version && message.generation === session.generation
            && message.configuration === session.configuration;
        if (message.type === "report" || message.id !== undefined) {
            const request = session.reports.get(message.id);
            if (request) {
                session.reports.delete(message.id);
                if (message.type === "error" || !current) request.reject(new Error(message.message || "Manuscript changed during the report."));
                else request.resolve(message.analysis);
            }
            return;
        }
        if (!current || isLspRunning()) return;
        if (message.type === "coverage") {
            session.speechNotice = dialogueNotice(message);
            showCoverage();
        } else if (message.type === "findings") {
            session.shown = (message.findings as BundledFinding[]).map(finding => ({ finding, diagnostic: bundledDiagnostic(doc, finding) }));
            diagnostics.set(doc.uri, session.shown.map(({ diagnostic }) => diagnostic));
        } else if (message.type === "error") {
            session.shown = [];
            diagnostics.delete(doc.uri);
            output.appendLine(`bluepencil could not analyze ${doc.uri.fsPath}: ${message.message}`);
            closeSession(key);
        }
    });
    session.worker.on("error", error => {
        if (sessions.get(key) !== session) return;
        output.appendLine(`bluepencil worker failed: ${error.message}`);
        diagnostics.delete(doc.uri);
        closeSession(key);
    });
    session.worker.postMessage({ type: "initialize", generation: session.generation, text: doc.getText(), format: inputFormat(doc), version: doc.version, viewport: viewportFor(doc),
        file: doc.uri.scheme === "file" ? doc.uri.fsPath : undefined });
    return session;
}

function offsetRange(doc: vscode.TextDocument, { start, end }: OffsetRange): vscode.Range {
    return new vscode.Range(doc.positionAt(start), doc.positionAt(end));
}

/** The same severity, wording and related passage as the language server gives. */
function bundledDiagnostic(doc: vscode.TextDocument, finding: BundledFinding): vscode.Diagnostic {
    const corrects = finding.fix?.correction ?? false;
    const diagnostic = new vscode.Diagnostic(
        offsetRange(doc, finding), finding.message,
        corrects ? vscode.DiagnosticSeverity.Warning : vscode.DiagnosticSeverity.Information,
    );
    diagnostic.source = "bluepencil";
    diagnostic.code = finding.rule;
    if (finding.related) {
        const range = offsetRange(doc, finding.related);
        const message = corrects ? "Subject" : `previous use: ${doc.getText(range)}`;
        diagnostic.relatedInformation = [new vscode.DiagnosticRelatedInformation(new vscode.Location(doc.uri, range), message)];
    }
    return diagnostic;
}

function provideCodeActions(doc: vscode.TextDocument, at: vscode.Range): vscode.CodeAction[] {
    if (isLspRunning()) return [];
    const session = sessions.get(doc.uri.toString());
    if (!session || session.document !== doc || session.version !== doc.version || session.configError) return [];
    const touched = session.shown.filter(({ diagnostic }) => diagnostic.range.intersection(at));
    const edits = touched.flatMap(({ finding: { fix }, diagnostic }) => {
        if (!fix) return [];
        const action = new vscode.CodeAction(fix.title, vscode.CodeActionKind.QuickFix);
        action.edit = new vscode.WorkspaceEdit();
        action.edit.replace(doc.uri, offsetRange(doc, fix), fix.text);
        action.isPreferred = fix.correction;
        action.diagnostics = [diagnostic];
        return [action];
    });
    // Only a file on disk has a configuration to record a dismissal in.
    const dismissals = doc.uri.scheme !== "file" ? [] : touched.flatMap(({ finding: { label, passage, rule }, diagnostic }) => {
        if (!passage) return [];
        const title = `Dismiss “${label}” in this sentence`;
        const action = new vscode.CodeAction(title, vscode.CodeActionKind.QuickFix);
        action.command = {
            title, command: DISMISS,
            arguments: [doc.uri.toString(), passage, rule, session.id, session.version, session.generation, session.configuration],
        };
        action.diagnostics = [diagnostic];
        return [action];
    });
    return [...edits, ...dismissals];
}

function dismissFinding(
    key: unknown, passage: unknown, rule: unknown, sessionId: unknown,
    version: unknown, generation: unknown, configuration: unknown,
): void {
    const session = typeof key === "string" ? sessions.get(key) : undefined;
    if (!session || session.id !== sessionId || session.document.isClosed || session.document.uri.scheme !== "file"
        || session.document.version !== version || session.version !== version || session.generation !== generation
        || session.configuration !== configuration || session.configError || isLspRunning() || usesCli(session.document)
        || typeof passage !== "string" || !passage || typeof rule !== "string"
        || !session.shown.some(({ finding }) => finding.rule === rule && finding.passage === passage)) {
        void vscode.window.showWarningMessage("bluepencil: this observation is no longer current.");
        return;
    }
    const unsaved = vscode.workspace.textDocuments.find(doc => doc.isDirty && doc.uri.fsPath === session.files[0]);
    if (unsaved) {
        void vscode.window.showWarningMessage(`bluepencil: save ${unsaved.uri.fsPath} first, then dismiss this again.`);
        return;
    }
    const uri = session.document.uri;
    const root = vscode.workspace.getWorkspaceFolder(uri)?.uri.fsPath ?? dirname(uri.fsPath);
    session.worker.postMessage({ type: "dismiss", version, generation, configuration, passage, rule, root });
}

function bundledAnalysis(doc: vscode.TextDocument): Promise<BundledAnalysis> {
    const session = ensureSession(doc);
    if (session.reports.size >= 8) return Promise.reject(new Error("Too many pending reports."));
    const id = ++nextReport;
    return new Promise((resolve,reject) => {
        session.reports.set(id,{ resolve,reject });
        session.worker.postMessage({ type: "report",id });
    });
}

function runBundledCheck(doc: vscode.TextDocument): void { ensureSession(doc); }

async function runCheck(doc: vscode.TextDocument): Promise<void> {
    if (!isSupportedDocument(doc)) return;
    if (usesCli(doc)) {
        closeSession(doc.uri.toString());
        await runCliCheck(doc);
    } else {
        runBundledCheck(doc);
    }
}

async function runCliCheck(doc: vscode.TextDocument): Promise<void> {
    const config = vscode.workspace.getConfiguration("bluepencil", doc.uri);
    const cliPath = config.get<string>("cli.path", "bluepencil");
    const commands = config.get<string[]>("cli.commands", ["review"]);

    const allDiagnostics: vscode.Diagnostic[] = [];
    let anySucceeded = false;
    let lastError: string | undefined;

    for (const command of commands) {
        try {
            const findings = await runListCommand(cliPath, command, doc.uri.fsPath);
            anySucceeded = true;
            for (const finding of findings) {
                allDiagnostics.push(toDiagnostic(doc, finding, command));
            }
        } catch (err) {
            lastError = errorMessage(err);
            output.appendLine(`bluepencil ${command} --json failed: ${lastError}`);
        }
    }

    if (!anySucceeded && lastError) {
        diagnostics.delete(doc.uri);
        void vscode.window.setStatusBarMessage(
            `bluepencil: CLI check failed (${lastError}). Check the bluepencil output channel.`,
            8000,
        );
        return;
    }

    diagnostics.set(doc.uri, allDiagnostics);
}

function toDiagnostic(doc: vscode.TextDocument, finding: LocatedFinding, command: string): vscode.Diagnostic {
    const position = (line: number, column: number): vscode.Position => {
        const lineIndex = Math.min(Math.max(0, line - 1), doc.lineCount - 1);
        const prefix = [...doc.lineAt(lineIndex).text].slice(0, Math.max(0, column - 1)).join("");
        return new vscode.Position(lineIndex, prefix.length);
    };
    const start = position(finding.line, finding.column);
    const end = position(finding.end_line, finding.end_column);
    const range = start.isBeforeOrEqual(end) ? new vscode.Range(start, end) : new vscode.Range(start, start);
    const diagnostic = new vscode.Diagnostic(range, finding.message, vscode.DiagnosticSeverity.Information);
    diagnostic.source = `bluepencil (${command})`;
    diagnostic.code = finding.rule;
    return diagnostic;
}

function runListCommand(cliPath: string, command: string, filePath: string): Promise<LocatedFinding[]> {
    return new Promise((resolve, reject) => {
        cp.execFile(
            cliPath,
            [command, "--json", filePath],
            { cwd: dirname(filePath), maxBuffer: 10 * 1024 * 1024 },
            (err, stdout, stderr) => {
                if (err) {
                    reject(new Error(stderr?.trim() || err.message));
                    return;
                }
                try {
                    const parsed = JSON.parse(stdout) as ListCommandOutput;
                    resolve(Array.isArray(parsed.findings) ? parsed.findings : []);
                } catch (parseErr) {
                    reject(new Error(`could not parse JSON output: ${errorMessage(parseErr)}`));
                }
            },
        );
    });
}

async function runReportCommand(): Promise<void> {
    const editor = vscode.window.activeTextEditor;
    if (!editor) {
        void vscode.window.showWarningMessage("bluepencil: no active editor.");
        return;
    }
    const config = vscode.workspace.getConfiguration("bluepencil", editor.document.uri);
    if (!usesCli(editor.document)) {
        try {
            const analysis = await bundledAnalysis(editor.document);
            output.clear();
            output.appendLine(`bluepencil · ${editor.document.uri.fsPath}`);
            output.appendLine(`${analysis.words} words · ${analysis.sentences} sentences · ${analysis.findings.length} observations`);
            const notice = dialogueNotice(analysis);
            if (notice) output.appendLine(notice);
            output.appendLine("");
            for (const finding of analysis.findings.slice(0, 25)) {
                const pos = editor.document.positionAt(finding.start);
                output.appendLine(`${pos.line + 1}:${pos.character + 1}  ${finding.rule}  ${finding.message}`);
            }
            if (analysis.truncated) output.appendLine("Showing the first 150 observations; use the CLI for the complete manuscript.");
            output.show(true);
        } catch (error) {
            void vscode.window.showErrorMessage(`bluepencil report failed: ${errorMessage(error)}`);
        }
        return;
    }
    const cliPath = config.get<string>("cli.path", "bluepencil");
    const filePath = editor.document.uri.fsPath;

    output.appendLine(`\n$ ${cliPath} report ${filePath}`);
    output.show(true);

    cp.execFile(cliPath, ["report", filePath], { cwd: dirname(filePath), maxBuffer: 10 * 1024 * 1024 }, (err, stdout, stderr) => {
        if (stdout) {
            output.append(stdout);
        }
        if (err) {
            output.appendLine(`bluepencil report failed: ${stderr?.trim() || err.message}`);
            void vscode.window.showErrorMessage(`bluepencil report failed: ${errorMessage(err)}`);
        }
    });
}

function errorMessage(err: unknown): string {
    if (err instanceof Error) {
        return err.message;
    }
    return String(err);
}
