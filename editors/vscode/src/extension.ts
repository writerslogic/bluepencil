import * as cp from "node:child_process";
import * as vscode from "vscode";
import { Worker } from "node:worker_threads";
import { join } from "node:path";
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

let client: LanguageClient | undefined;
let output: vscode.OutputChannel;
let diagnostics: vscode.DiagnosticCollection;
let lspUnavailableWarned = false;
const pending = new Map<string, NodeJS.Timeout>();
interface BundledSession {
    worker: Worker;
    version: number;
    generation: number;
    reports: Map<number, { resolve: (analysis: BundledAnalysis) => void; reject: (error: Error) => void }>;
}
const sessions = new Map<string, BundledSession>();
let nextReport = 0;

function closeSession(key: string): void {
    const session = sessions.get(key);
    if (!session) return;
    sessions.delete(key);
    diagnostics.delete(vscode.Uri.parse(key));
    for (const report of session.reports.values()) report.reject(new Error("Analysis session closed."));
    session.reports.clear();
    void session.worker.terminate();
}

function viewportFor(doc: vscode.TextDocument): { from: number; to: number } {
    const last = doc.lineAt(doc.lineCount-1);
    const length = doc.offsetAt(last.range.end);
    const editor = vscode.window.visibleTextEditors.find(editor => editor.document.uri.toString() === doc.uri.toString());
    if (!editor || !editor.visibleRanges.length) return { from: 0, to: Math.min(5000, length) };
    return {
        from: Math.max(0, doc.offsetAt(editor.visibleRanges[0].start)-500),
        to: Math.min(length, doc.offsetAt(editor.visibleRanges[editor.visibleRanges.length-1].end)+500),
    };
}

interface BundledFinding {
    rule: string;
    message: string;
    start: number;
    end: number;
}

interface BundledAnalysis {
    words: number;
    sentences: number;
    findings: BundledFinding[];
    truncated: boolean;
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
    context.subscriptions.push(output, diagnostics);

    context.subscriptions.push(
        vscode.commands.registerCommand("bluepencil.checkFile", () => runCliCheckOnActiveEditor()),
        vscode.commands.registerCommand("bluepencil.runReport", () => runReportCommand()),
        vscode.commands.registerCommand("bluepencil.restartLsp", () => restartLanguageClient(context)),
    );

    context.subscriptions.push(
        vscode.workspace.onDidSaveTextDocument((doc) => {
            if (isSupportedDocument(doc) && !isLspRunning()) {
                void runCheck(doc);
            }
        }),
    );

    context.subscriptions.push(vscode.workspace.onDidChangeTextDocument(({ document, contentChanges }) => {
        if (!isSupportedDocument(document) || isLspRunning()) return;
        const key = document.uri.toString();
        if (!usesCli(document)) {
            const session = sessions.get(key);
            diagnostics.delete(document.uri);
            if (session) {
                session.version = document.version;
                session.worker.postMessage({ type: "edit", generation: ++session.generation, version: document.version, viewport: viewportFor(document),
                    changes: [...contentChanges].sort((a,b) => b.rangeOffset-a.rangeOffset).map(change => ({
                        from: change.rangeOffset, to: change.rangeOffset+change.rangeLength, text: change.text,
                    })),
                });
            } else runBundledCheck(document);
            return;
        }
        const previous = pending.get(key);
        if (previous) clearTimeout(previous);
        pending.set(key, setTimeout(() => {
            pending.delete(key);
            void runCheck(document);
        }, 500));
    }));

    context.subscriptions.push(vscode.workspace.onDidOpenTextDocument((doc) => {
        if (isSupportedDocument(doc) && !isLspRunning() && vscode.window.visibleTextEditors.some(editor => editor.document === doc)) void runCheck(doc);
    }));

    context.subscriptions.push(
        vscode.workspace.onDidCloseTextDocument((doc) => {
            diagnostics.delete(doc.uri);
            const key = doc.uri.toString();
            closeSession(key);
            const timer = pending.get(key);
            if (timer) clearTimeout(timer);
            pending.delete(key);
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
    for (const timer of pending.values()) clearTimeout(timer);
    pending.clear();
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
        documentSelector: SUPPORTED_LANGUAGES.map((language) => ({ scheme: "file", language })),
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
        worker: new Worker(join(__dirname, "analysis-worker.js")),
        version: doc.version,
        generation: 0,
        reports: new Map(),
    };
    sessions.set(key, session);
    session.worker.on("message", message => {
        if (sessions.get(key) !== session) return;
        if (message.type === "report" || message.id !== undefined) {
            const request = session.reports.get(message.id);
            if (request) {
                session.reports.delete(message.id);
                if (message.type === "error" || message.version !== doc.version || message.generation !== session.generation) request.reject(new Error(message.message || "Manuscript changed during the report."));
                else request.resolve(message.analysis);
            }
        }
        if (message.version !== doc.version || message.generation !== session.generation || isLspRunning()) return;
        if (message.type === "findings") {
            diagnostics.set(doc.uri, (message.findings as BundledFinding[]).map(finding => {
                const diagnostic = new vscode.Diagnostic(
                    new vscode.Range(doc.positionAt(finding.start), doc.positionAt(finding.end)),
                    finding.message, vscode.DiagnosticSeverity.Information,
                );
                diagnostic.source = "bluepencil";
                diagnostic.code = finding.rule;
                return diagnostic;
            }));
        } else if (message.type === "error") {
            diagnostics.delete(doc.uri);
            output.appendLine(`bluepencil could not analyze ${doc.uri.fsPath}: ${message.message}`);
            if (message.id === undefined) closeSession(key);
        }
    });
    session.worker.on("error", error => {
        if (sessions.get(key) !== session) return;
        output.appendLine(`bluepencil worker failed: ${error.message}`);
        diagnostics.delete(doc.uri);
        closeSession(key);
    });
    session.worker.postMessage({ type: "initialize", generation: session.generation, text: doc.getText(), format: inputFormat(doc), version: doc.version, viewport: viewportFor(doc) });
    return session;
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
        await runCliCheck(doc);
    } else {
        runBundledCheck(doc);
    }
}

async function runCliCheck(doc: vscode.TextDocument): Promise<void> {
    const config = vscode.workspace.getConfiguration("bluepencil", doc.uri);
    const cliPath = config.get<string>("cli.path", "bluepencil");
    const commands = config.get<string[]>("cli.commands", [
        "adverbs",
        "passive",
        "cliches",
        "filter",
        "hedges",
        "tics",
    ]);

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
            { maxBuffer: 10 * 1024 * 1024 },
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

    cp.execFile(cliPath, ["report", filePath], { maxBuffer: 10 * 1024 * 1024 }, (err, stdout, stderr) => {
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
