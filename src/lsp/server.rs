//! Bounded editing mailbox and a retained engine off the async executor.
use crate::code_actions::{Choices, DISMISS, DismissRequest, Published};
use crate::diagnostics::diagnostic;
use bluepencil::config::{self, FILE_NAME, Project};
use bluepencil::{AnalysisEngine, CancellationToken, Format, Span, review};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{
    Arc, Mutex, OnceLock,
    atomic::{AtomicBool, AtomicI32, Ordering},
};
use std::time::SystemTime;
use tokio::sync::{RwLock, mpsc};
use tower_lsp::jsonrpc::{Error, Result};
use tower_lsp::lsp_types::*;
use tower_lsp::{Client, LanguageServer};

enum Message {
    Edit { version: i32, changes: Vec<TextDocumentContentChangeEvent> },
    Project(Arc<Project>),
}

struct OpenDocument {
    sender: mpsc::Sender<Message>,
    cancellation: Arc<Mutex<CancellationToken>>,
    version: Arc<AtomicI32>,
    closed: Arc<AtomicBool>,
    published: Arc<Mutex<Published>>,
    project: Mutex<Arc<Project>>,
}

/// Projects by configuration file, with the modification time each was read at, or `None` to read
/// it again.
type Projects = HashMap<PathBuf, (Option<SystemTime>, Arc<Project>)>;

pub struct Backend {
    client: Client,
    defaults: Arc<Project>,
    projects: Mutex<Projects>,
    documents: RwLock<HashMap<Url, OpenDocument>>,
    roots: OnceLock<Vec<PathBuf>>,
    versioned_edits: AtomicBool,
    watches_files: AtomicBool,
}

impl Backend {
    pub fn new(client: Client) -> Self {
        Self {
            client,
            defaults: Arc::new(Project::load(None, Path::new("")).expect("the built-in configuration is valid")),
            projects: Mutex::default(),
            documents: RwLock::new(HashMap::new()),
            roots: OnceLock::new(),
            versioned_edits: AtomicBool::new(false),
            watches_files: AtomicBool::new(false),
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

    async fn submit(&self, uri: &Url, version: i32, changes: Vec<TextDocumentContentChangeEvent>) {
        let documents = self.documents.read().await;
        if let Some(doc) = documents.get(uri) {
            if version < doc.version.load(Ordering::Acquire) {
                return;
            }
            doc.version.store(version, Ordering::Release);
            doc.cancellation.lock().unwrap().cancel();
            let _ = doc.sender.send(Message::Edit { version, changes }).await;
        }
    }

    /// The project for a document, read again when its configuration has changed on disk. A broken
    /// configuration is an error; the caller keeps what it had.
    fn project(&self, uri: &Url) -> std::result::Result<Arc<Project>, String> {
        let path = uri.to_file_path().ok();
        let Some(found) = path.as_deref().and_then(Path::parent).and_then(Project::locate) else {
            return Ok(self.defaults.clone());
        };
        let modified = std::fs::metadata(&found).and_then(|file| file.modified()).ok();
        let mut projects = self.projects.lock().unwrap();
        let previous = projects.get(&found);
        if let Some((read_at @ Some(_), project)) = previous
            && *read_at == modified
        {
            return Ok(project.clone());
        }
        let mut project = Project::load(Some(&found), Path::new("")).map_err(|err| err.to_string())?;
        project.share_lexicons(previous.map_or(&self.defaults, |(_, previous)| previous));
        let project = Arc::new(project);
        projects.insert(found, (modified, project.clone()));
        Ok(project)
    }

    /// Gives every open document the project it has now. `reread` also catches changed word lists.
    async fn refresh_projects(&self, reread: bool) {
        if reread {
            self.projects.lock().unwrap().values_mut().for_each(|(read_at, _)| *read_at = None);
        }
        let mut failure = None;
        for (uri, doc) in &*self.documents.read().await {
            match self.project(uri) {
                Ok(project) => {
                    let current = std::mem::replace(&mut *doc.project.lock().unwrap(), project.clone());
                    if !Arc::ptr_eq(&current, &project) {
                        let _ = doc.sender.send(Message::Project(project)).await;
                    }
                }
                Err(err) => failure = Some(err),
            }
        }
        if let Some(err) = failure {
            self.client.show_message(MessageType::ERROR, err).await;
        }
    }

    /// Where a dismissal for `uri` belongs: its configuration, or a new one at the workspace root.
    fn dismissal_file(&self, uri: &Url) -> Option<PathBuf> {
        let path = uri.to_file_path().ok()?;
        let dir = path.parent()?;
        Project::locate(dir).or_else(|| {
            let root = self.roots.get().into_iter().flatten().find(|root| dir.starts_with(root));
            Some(root.map_or(dir, PathBuf::as_path).join(FILE_NAME))
        })
    }
}

#[tower_lsp::async_trait]
impl LanguageServer for Backend {
    async fn initialize(&self, params: InitializeParams) -> Result<InitializeResult> {
        let folders = params.workspace_folders.unwrap_or_default().into_iter().map(|folder| folder.uri);
        #[allow(deprecated)]
        let roots = folders.chain(params.root_uri).filter_map(|uri| uri.to_file_path().ok()).collect();
        let workspace = params.capabilities.workspace.unwrap_or_default();
        let watches = workspace.did_change_watched_files.and_then(|w| w.dynamic_registration).unwrap_or(false);
        let edits = workspace.workspace_edit;
        let versioned = edits.and_then(|edits| edits.document_changes).unwrap_or(false);
        self.versioned_edits.store(versioned, Ordering::Release);
        self.watches_files.store(watches, Ordering::Release);
        let _ = self.roots.set(roots);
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
                execute_command_provider: Some(ExecuteCommandOptions {
                    commands: vec![DISMISS.to_owned()],
                    ..Default::default()
                }),
                ..Default::default()
            },
        })
    }
    async fn initialized(&self, _: InitializedParams) {
        if self.watches_files.load(Ordering::Acquire) {
            let pattern = GlobPattern::String(format!("**/{FILE_NAME}"));
            let options = DidChangeWatchedFilesRegistrationOptions {
                watchers: vec![FileSystemWatcher { glob_pattern: pattern, kind: None }],
            };
            let registration = Registration {
                id: "bluepencil-config".to_owned(),
                method: "workspace/didChangeWatchedFiles".to_owned(),
                register_options: Some(serde_json::to_value(options).expect("options are plain data")),
            };
            if let Err(err) = self.client.register_capability(vec![registration]).await {
                self.client.log_message(MessageType::WARNING, format!("cannot watch {FILE_NAME}: {err}")).await;
            }
        }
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
        let published = Arc::new(Mutex::new(Published::default()));
        let project = match self.project(&uri) {
            Ok(project) => project,
            Err(err) => {
                self.client.show_message(MessageType::ERROR, err).await;
                self.defaults.clone()
            }
        };
        let open = OpenDocument {
            sender,
            cancellation: cancellation.clone(),
            version: version.clone(),
            closed: closed.clone(),
            published: published.clone(),
            project: Mutex::new(project.clone()),
        };
        if let Some(old) = self.documents.write().await.insert(uri.clone(), open) {
            old.closed.store(true, Ordering::Release);
            old.cancellation.lock().unwrap().cancel();
        }
        let worker = Worker {
            client: self.client.clone(),
            uri,
            version: text.version,
            receiver,
            cancellation,
            latest: version,
            closed,
            published,
            runtime: tokio::runtime::Handle::current(),
        };
        tokio::task::spawn_blocking(move || worker.run(text.text, format, project));
    }
    async fn did_change(&self, params: DidChangeTextDocumentParams) {
        self.submit(&params.text_document.uri, params.text_document.version, params.content_changes).await;
    }
    async fn did_save(&self, params: DidSaveTextDocumentParams) {
        if let Some(text) = params.text {
            let version =
                self.documents.read().await.get(&params.text_document.uri).map(|d| d.version.load(Ordering::Acquire));
            if let Some(version) = version {
                let change = TextDocumentContentChangeEvent { range: None, range_length: None, text };
                self.submit(&params.text_document.uri, version, vec![change]).await;
            }
        }
        // Clients without file watching still pick up an edited configuration here.
        self.refresh_projects(false).await;
    }
    async fn did_change_watched_files(&self, _: DidChangeWatchedFilesParams) {
        self.refresh_projects(true).await;
    }
    async fn execute_command(&self, params: ExecuteCommandParams) -> Result<Option<serde_json::Value>> {
        if params.command != DISMISS {
            return Err(Error::method_not_found());
        }
        let request = params.arguments.into_iter().next().unwrap_or_default();
        let request: DismissRequest =
            serde_json::from_value(request).map_err(|err| Error::invalid_params(err.to_string()))?;
        let path = self
            .dismissal_file(&request.uri)
            .ok_or_else(|| Error::invalid_params("only a file on disk can record a dismissal"))?;
        match config::add_dismissal(&path, &request.passage, &request.rule) {
            Ok(()) => self.refresh_projects(true).await,
            Err(err) => self.client.show_message(MessageType::ERROR, err).await,
        }
        Ok(None)
    }
    async fn code_action(&self, params: CodeActionParams) -> Result<Option<CodeActionResponse>> {
        let uri = params.text_document.uri;
        let documents = self.documents.read().await;
        let Some(doc) = documents.get(&uri) else { return Ok(None) };
        let published = doc.published.lock().unwrap();
        // Positions from before the last edit would change the wrong words.
        if published.version != doc.version.load(Ordering::Acquire) {
            return Ok(None);
        }
        Ok(Some(published.actions(&uri, params.range, &params.context, self.versioned_edits.load(Ordering::Acquire))))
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

/// Owns one open document's engine off the async executor.
struct Worker {
    client: Client,
    uri: Url,
    /// The version the engine has reached; `latest` is the newest one submitted.
    version: i32,
    receiver: mpsc::Receiver<Message>,
    cancellation: Arc<Mutex<CancellationToken>>,
    latest: Arc<AtomicI32>,
    closed: Arc<AtomicBool>,
    published: Arc<Mutex<Published>>,
    runtime: tokio::runtime::Handle,
}

impl Worker {
    fn log(&self, kind: MessageType, message: &str) {
        self.runtime.block_on(self.client.log_message(kind, message));
    }

    fn current(&self) -> bool {
        self.version == self.latest.load(Ordering::Acquire) && !self.closed.load(Ordering::Acquire)
    }

    fn publish(&self, diagnostics: Vec<Diagnostic>) {
        self.runtime.block_on(self.client.publish_diagnostics(self.uri.clone(), diagnostics, Some(self.version)));
    }

    fn run(mut self, source: String, format: Format, mut project: Arc<Project>) {
        let config = project.config.analysis();
        let engine = AnalysisEngine::new(self.uri.to_string(), source, format, config, project.lexicons.clone());
        let mut engine = match engine {
            Ok(engine) => engine,
            Err(error) => return self.log(MessageType::ERROR, error),
        };
        let mut dirty = true;
        let mut published = None;
        let mut desynchronized = false;
        let mut waiting = None;
        loop {
            if self.closed.load(Ordering::Acquire) {
                return;
            }
            let mut messages: Vec<_> = waiting.take().into_iter().collect();
            while let Ok(message) = self.receiver.try_recv() {
                messages.push(message);
            }
            if messages.is_empty() && engine.pending() == 0 && !dirty {
                let Some(message) = self.receiver.blocking_recv() else { return };
                messages.push(message);
            }
            for message in messages {
                match message {
                    Message::Edit { version, changes } => {
                        for change in changes {
                            if desynchronized && change.range.is_some() {
                                continue;
                            }
                            match apply(&mut engine, &change) {
                                Ok(moved) => {
                                    desynchronized = false;
                                    dirty |= moved;
                                }
                                Err(error) => {
                                    self.log(MessageType::ERROR, error);
                                    desynchronized = true;
                                }
                            }
                        }
                        self.version = version;
                    }
                    Message::Project(next) => {
                        if let Err(error) = engine.configure(next.config.analysis()) {
                            self.log(MessageType::ERROR, error);
                            continue;
                        }
                        engine.set_lexicons(next.lexicons.clone());
                        project = next;
                        dirty = true;
                    }
                }
            }
            if desynchronized {
                if self.current() {
                    self.publish(Vec::new());
                }
                waiting = self.receiver.blocking_recv();
                if waiting.is_none() {
                    return;
                }
                continue;
            }
            let token = CancellationToken::default();
            *self.cancellation.lock().unwrap() = token.clone();
            let delta = engine.advance_for(8, 8, &token);
            dirty |= !delta.added.is_empty() || !delta.removed.is_empty();
            let complete = delta.pending == 0 || delta.resource_limited;
            let first = published.is_none_or(|(previous, _)| previous != self.version);
            if (first && dirty || complete && (dirty || published != Some((self.version, true)))) && self.current() {
                let doc = engine.document();
                let dismissed = project.dismissals.within(doc);
                let mut diagnostics = Vec::new();
                let mut choices = Vec::new();
                for finding in review::findings(&engine, &dismissed, project.config.review.confidence, None) {
                    let diagnostic = diagnostic(doc, &self.uri, &finding);
                    choices.push(Choices::new(doc, &finding, &diagnostic));
                    diagnostics.push(diagnostic);
                }
                *self.published.lock().unwrap() = Published { version: self.version, choices };
                if self.current() {
                    self.publish(diagnostics);
                    published = Some((self.version, complete));
                    dirty = false;
                }
            }
            if delta.resource_limited {
                self.log(MessageType::WARNING, "BluePencil analysis paused at the configured memory budget");
                waiting = self.receiver.blocking_recv();
                if waiting.is_none() {
                    return;
                }
            }
        }
    }
}

/// Applies one change and returns whether it disturbed existing findings.
fn apply(
    engine: &mut AnalysisEngine,
    change: &TextDocumentContentChangeEvent,
) -> std::result::Result<bool, &'static str> {
    let doc = engine.document();
    let span = match change.range {
        Some(range) => {
            let at = |p: Position| doc.byte_offset(p.line as usize + 1, p.character as usize + 1);
            match (at(range.start), at(range.end)) {
                (Some(start), Some(end)) if start <= end => Span::new(start, end),
                _ => return Err("invalid UTF-16 change; send a full update or reopen this document"),
            }
        }
        None => Span::new(0, doc.source.len()),
    };
    let delta = engine.replace(engine.revision(), span, &change.text)?;
    Ok(!delta.removed.is_empty() || !delta.relocated.is_empty())
}
