//! Bounded editing mailbox and a retained engine off the async executor.
use crate::code_actions::{Fixes, fix};
use crate::diagnostics::tracked_to_diagnostic;
use bluepencil::{AnalysisConfig, AnalysisEngine, CancellationToken, Diagnostic, Format, Lexicons, Span};
use std::collections::HashMap;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicI32, Ordering},
};
use tokio::sync::{RwLock, mpsc};
use tower_lsp::jsonrpc::Result;
use tower_lsp::lsp_types::*;
use tower_lsp::{Client, LanguageServer};

struct Update {
    version: i32,
    changes: Vec<TextDocumentContentChangeEvent>,
}
struct OpenDocument {
    sender: mpsc::Sender<Update>,
    cancellation: Arc<Mutex<CancellationToken>>,
    version: Arc<AtomicI32>,
    closed: Arc<AtomicBool>,
    fixes: Arc<Mutex<Fixes>>,
}

pub struct Backend {
    client: Client,
    lexicons: Arc<Lexicons>,
    config: AnalysisConfig,
    documents: RwLock<HashMap<Url, OpenDocument>>,
    versioned_edits: AtomicBool,
}

impl Backend {
    pub fn new(client: Client) -> Self {
        Self {
            client,
            lexicons: Lexicons::shared(),
            config: AnalysisConfig {
                diagnostics: vec![
                    Diagnostic::Adverbs,
                    Diagnostic::Cliches,
                    Diagnostic::Filter,
                    Diagnostic::Hedges,
                    Diagnostic::Passive,
                    Diagnostic::Echoes,
                    Diagnostic::Agreement,
                ],
                ..Default::default()
            },
            documents: RwLock::new(HashMap::new()),
            versioned_edits: AtomicBool::new(false),
        }
    }
    fn format_for(uri: &Url, language_id: &str) -> Format {
        match language_id {
            "markdown" => Format::Markdown,
            "fountain" => Format::Fountain,
            "html" => Format::Html,
            "latex" | "tex" => Format::Latex,
            "plaintext" | "text" => Format::Plain,
            _ => uri.to_file_path().map(|p| Format::from_path(&p)).unwrap_or(Format::Plain),
        }
    }
    async fn submit(&self, uri: &Url, update: Update) {
        let documents = self.documents.read().await;
        if let Some(doc) = documents.get(uri) {
            if update.version < doc.version.load(Ordering::Acquire) {
                return;
            }
            doc.version.store(update.version, Ordering::Release);
            doc.cancellation.lock().unwrap().cancel();
            let _ = doc.sender.send(update).await;
        }
    }
}

#[tower_lsp::async_trait]
impl LanguageServer for Backend {
    async fn initialize(&self, params: InitializeParams) -> Result<InitializeResult> {
        let edits = params.capabilities.workspace.and_then(|workspace| workspace.workspace_edit);
        let versioned = edits.and_then(|edits| edits.document_changes).unwrap_or(false);
        self.versioned_edits.store(versioned, Ordering::Release);
        Ok(InitializeResult {
            server_info: Some(ServerInfo {
                name: "bluepencil-lsp".to_owned(),
                version: Some(env!("CARGO_PKG_VERSION").to_owned()),
            }),
            capabilities: ServerCapabilities {
                text_document_sync: Some(TextDocumentSyncCapability::Options(TextDocumentSyncOptions {
                    open_close: Some(true),
                    change: Some(TextDocumentSyncKind::INCREMENTAL),
                    save: Some(TextDocumentSyncSaveOptions::SaveOptions(SaveOptions { include_text: Some(false) })),
                    ..Default::default()
                })),
                code_action_provider: Some(CodeActionProviderCapability::Options(CodeActionOptions {
                    code_action_kinds: Some(vec![CodeActionKind::QUICKFIX]),
                    ..Default::default()
                })),
                ..Default::default()
            },
        })
    }
    async fn initialized(&self, _: InitializedParams) {
        self.client.log_message(MessageType::INFO, "bluepencil-lsp initialized").await;
    }
    async fn shutdown(&self) -> Result<()> {
        Ok(())
    }

    async fn did_open(&self, params: DidOpenTextDocumentParams) {
        let text = params.text_document;
        let uri = text.uri;
        let format = Self::format_for(&uri, &text.language_id);
        let (sender, receiver) = mpsc::channel(32);
        let cancellation = Arc::new(Mutex::new(CancellationToken::default()));
        let version = Arc::new(AtomicI32::new(text.version));
        let closed = Arc::new(AtomicBool::new(false));
        let fixes = Arc::new(Mutex::new(Fixes::default()));
        let open = OpenDocument {
            sender,
            cancellation: cancellation.clone(),
            version: version.clone(),
            closed: closed.clone(),
            fixes: fixes.clone(),
        };
        if let Some(old) = self.documents.write().await.insert(uri.clone(), open) {
            old.closed.store(true, Ordering::Release);
            old.cancellation.lock().unwrap().cancel();
        }
        let client = self.client.clone();
        let lex = self.lexicons.clone();
        let config = self.config.clone();
        let runtime = tokio::runtime::Handle::current();
        tokio::task::spawn_blocking(move || {
            run_document(
                client,
                uri,
                text.text,
                format,
                text.version,
                config,
                lex,
                receiver,
                cancellation,
                version,
                closed,
                fixes,
                runtime,
            );
        });
    }
    async fn did_change(&self, params: DidChangeTextDocumentParams) {
        self.submit(
            &params.text_document.uri,
            Update { version: params.text_document.version, changes: params.content_changes },
        )
        .await;
    }
    async fn did_save(&self, params: DidSaveTextDocumentParams) {
        if let Some(text) = params.text {
            let version =
                self.documents.read().await.get(&params.text_document.uri).map(|d| d.version.load(Ordering::Acquire));
            if let Some(version) = version {
                self.submit(
                    &params.text_document.uri,
                    Update {
                        version,
                        changes: vec![TextDocumentContentChangeEvent { range: None, range_length: None, text }],
                    },
                )
                .await;
            }
        }
    }
    async fn code_action(&self, params: CodeActionParams) -> Result<Option<CodeActionResponse>> {
        let uri = params.text_document.uri;
        let documents = self.documents.read().await;
        let Some(doc) = documents.get(&uri) else { return Ok(None) };
        let fixes = doc.fixes.lock().unwrap();
        // Positions from before the last edit would change the wrong words.
        if fixes.version != doc.version.load(Ordering::Acquire) {
            return Ok(None);
        }
        Ok(Some(fixes.actions(&uri, params.range, &params.context, self.versioned_edits.load(Ordering::Acquire))))
    }
    async fn did_close(&self, params: DidCloseTextDocumentParams) {
        let uri = params.text_document.uri;
        if let Some(doc) = self.documents.write().await.remove(&uri) {
            doc.closed.store(true, Ordering::Release);
            doc.cancellation.lock().unwrap().cancel();
        }
        self.client.publish_diagnostics(uri, Vec::new(), None).await;
    }
}

#[allow(clippy::too_many_arguments)]
fn run_document(
    client: Client,
    uri: Url,
    source: String,
    format: Format,
    mut version: i32,
    config: AnalysisConfig,
    lex: Arc<Lexicons>,
    mut receiver: mpsc::Receiver<Update>,
    cancellation: Arc<Mutex<CancellationToken>>,
    latest: Arc<AtomicI32>,
    closed: Arc<AtomicBool>,
    fixes: Arc<Mutex<Fixes>>,
    runtime: tokio::runtime::Handle,
) {
    let mut engine = match AnalysisEngine::new(uri.to_string(), source, format, config, lex) {
        Ok(engine) => engine,
        Err(error) => {
            runtime.block_on(client.log_message(MessageType::ERROR, error));
            return;
        }
    };
    let mut dirty = true;
    let mut published = None;
    let mut desynchronized = false;
    let mut pending_update = None;
    loop {
        if closed.load(Ordering::Acquire) {
            return;
        }
        let mut updates = Vec::new();
        if let Some(update) = pending_update.take() {
            updates.push(update);
        }
        while let Ok(update) = receiver.try_recv() {
            updates.push(update);
        }
        if updates.is_empty() && engine.pending() == 0 && !dirty {
            let Some(update) = receiver.blocking_recv() else { return };
            updates.push(update);
        }
        for update in updates {
            for change in update.changes {
                if desynchronized && change.range.is_some() {
                    continue;
                }
                let doc = engine.document();
                let span = if let Some(range) = change.range {
                    let start = doc.byte_offset(range.start.line as usize + 1, range.start.character as usize + 1);
                    let end = doc.byte_offset(range.end.line as usize + 1, range.end.character as usize + 1);
                    match (start, end) {
                        (Some(a), Some(b)) if a <= b => Span::new(a, b),
                        _ => {
                            runtime.block_on(client.log_message(
                                MessageType::ERROR,
                                "invalid UTF-16 change; send a full update or reopen this document",
                            ));
                            desynchronized = true;
                            continue;
                        }
                    }
                } else {
                    Span::new(0, doc.source.len())
                };
                match engine.replace(engine.revision(), span, &change.text) {
                    Ok(delta) => {
                        desynchronized = false;
                        dirty |= !delta.removed.is_empty() || !delta.relocated.is_empty();
                    }
                    Err(error) => {
                        runtime.block_on(client.log_message(MessageType::ERROR, error));
                        desynchronized = true;
                    }
                }
            }
            version = update.version;
        }
        if desynchronized {
            if version == latest.load(Ordering::Acquire) && !closed.load(Ordering::Acquire) {
                runtime.block_on(client.publish_diagnostics(uri.clone(), Vec::new(), Some(version)));
            }
            pending_update = receiver.blocking_recv();
            if pending_update.is_none() {
                return;
            }
            continue;
        }
        let token = CancellationToken::default();
        *cancellation.lock().unwrap() = token.clone();
        let delta = engine.advance_for(8, 8, &token);
        dirty |= !delta.added.is_empty() || !delta.removed.is_empty();
        let complete = delta.pending == 0 || delta.resource_limited;
        let first = published.is_none_or(|(previous, _)| previous != version);
        if (first && dirty || complete && (dirty || published != Some((version, true))))
            && version == latest.load(Ordering::Acquire)
            && !closed.load(Ordering::Acquire)
        {
            let doc = engine.document();
            let mut diagnostics = Vec::new();
            let mut found = Vec::new();
            for tracked in engine.findings(None) {
                let diagnostic = tracked_to_diagnostic(doc, &uri, &tracked);
                found.extend(fix(doc, &tracked, &diagnostic));
                diagnostics.push(diagnostic);
            }
            *fixes.lock().unwrap() = Fixes { version, fixes: found };
            if version == latest.load(Ordering::Acquire) && !closed.load(Ordering::Acquire) {
                runtime.block_on(client.publish_diagnostics(uri.clone(), diagnostics, Some(version)));
                published = Some((version, complete));
                dirty = false;
            }
        }
        if delta.resource_limited {
            runtime.block_on(
                client.log_message(MessageType::WARNING, "BluePencil analysis paused at the configured memory budget"),
            );
            pending_update = receiver.blocking_recv();
            if pending_update.is_none() {
                return;
            }
        }
    }
}
