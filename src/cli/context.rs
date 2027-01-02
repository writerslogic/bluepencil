use std::io::{IsTerminal, Read};
use std::ops::RangeInclusive;
use std::sync::Arc;

use anyhow::{Context as _, Result, bail};
use bluepencil::analysis::echoes;
use bluepencil::config::{Config, Project};
use bluepencil::dismiss::Dismissals;
use bluepencil::lexicon::Lexicons;
use bluepencil::{AnalysisConfig, Coverage, Document, Format};
use clap::ValueEnum as _;

use crate::cli::{Global, Input, InputFormat};
use crate::native::Source;
use crate::{gitdiff, glob};

pub struct Context {
    pub config: Config,
    pub lexicons: Arc<Lexicons>,
    pub analysis: AnalysisConfig,
    pub dismissals: Dismissals,
    pub json: bool,
    pub limit: usize,
    pub explain: bool,
    base: std::path::PathBuf,
    config_path: Option<std::path::PathBuf>,
    format: Option<InputFormat>,
}

pub enum RequiredEvidence {
    Names,
    Speech,
}

impl RequiredEvidence {
    pub fn require(self, docs: &[Document]) -> Result<()> {
        for doc in docs {
            let (kind, coverage) = match self {
                Self::Names => ("name", doc.evidence_status().names),
                Self::Speech if doc.complete_speech() => continue,
                Self::Speech => ("speech", doc.evidence_status().speech),
            };
            let reason = match coverage {
                Coverage::Complete => continue,
                Coverage::Pending => "pending",
                Coverage::Partial => "incomplete",
                Coverage::Unsupported => "unsupported in this language",
                Coverage::Failed => "unavailable",
            };
            bail!("Cannot assess {} because {kind} coverage is {reason}.", doc.name);
        }
        Ok(())
    }
}

fn to_format(f: InputFormat) -> Option<Format> {
    match f {
        InputFormat::Plain => Some(Format::Plain),
        InputFormat::Markdown => Some(Format::Markdown),
        InputFormat::Fountain => Some(Format::Fountain),
        InputFormat::Html => Some(Format::Html),
        InputFormat::Latex => Some(Format::Latex),
        InputFormat::Docx | InputFormat::Epub | InputFormat::Odt | InputFormat::Rtf => None,
    }
}

impl Context {
    pub fn new(global: &Global) -> Result<Self> {
        let cwd = std::env::current_dir()?;
        let found = global.config.clone().or_else(|| Project::locate(&cwd));
        let Project { config, lexicons, dismissals, base, path } = Project::load(found.as_deref(), &cwd)?;
        let analysis = config.analysis();
        let tag = AnalysisConfig { language: analysis.language.clone(), ..Default::default() };
        tag.validate().map_err(|err| anyhow::anyhow!("[project] language: {err}"))?;
        let lexicons = lexicons.for_language(&analysis.language).map_or(lexicons, Arc::new);
        Ok(Self {
            config,
            lexicons,
            analysis,
            dismissals,
            json: global.json,
            limit: global.limit,
            #[cfg(feature = "explain")]
            explain: global.explain,
            #[cfg(not(feature = "explain"))]
            explain: false,
            base,
            config_path: path,
            format: global.input_format,
        })
    }

    pub fn echo_unit(&self) -> &'static str {
        if echoes::character_pairs(&self.analysis.language) { "characters" } else { "words" }
    }

    pub fn documents(&self, input: &Input) -> Result<Vec<Document>> {
        let cast = Arc::new(self.config.cast.clone());
        self.documents_with(input, |name, source, format| {
            Document::parse_in(name, source, format, cast.clone(), &self.analysis.language)
        })
    }

    pub fn continuity_input(&self, input: &Input) -> Result<(Vec<Document>, std::collections::HashSet<String>)> {
        let docs = self.documents(input)?;
        RequiredEvidence::Names.require(&docs)?;
        let ignore = self.config.continuity.ignore.iter().map(|name| name.to_lowercase()).collect();
        Ok((docs, ignore))
    }

    /// Documents with the names and dialogue the editors use, without speakers.
    pub fn chaptered_documents(&self, input: &Input) -> Result<Vec<Document>> {
        self.documents_with(input, self.chapter_parser())
    }

    pub fn chapter_parser(&self) -> impl Fn(String, String, Format) -> Document + Sync + '_ {
        let cast = Arc::new(self.config.cast.clone());
        move |name, source, format| {
            Document::parse_by_chapter_in(name, source, format, cast.clone(), &self.analysis.language)
        }
    }

    pub fn mechanical_documents(&self, input: &Input) -> Result<Vec<Document>> {
        self.documents_with(input, Document::mechanical)
    }

    fn documents_with(
        &self,
        input: &Input,
        parse: impl Fn(String, String, Format) -> Document + Sync,
    ) -> Result<Vec<Document>> {
        self.map_inputs(input, None, |(name, text, format), _| parse(name, text, format))
    }

    pub fn map_inputs<T: Send>(
        &self,
        input: &Input,
        since: Option<&str>,
        analyze: impl Fn(Source, &[RangeInclusive<usize>]) -> T + Sync,
    ) -> Result<Vec<T>> {
        let cwd = std::env::current_dir()?;
        let (patterns, base) = if !input.files.is_empty() {
            (input.files.clone(), cwd)
        } else if !self.config.project.files.is_empty() {
            (self.config.project.files.clone(), self.base.clone())
        } else if !std::io::stdin().is_terminal() {
            (vec!["-".to_string()], cwd)
        } else {
            bail!("no input files (pass paths, pipe text on stdin, or set project.files in bluepencil.toml)");
        };

        let mut inputs = Vec::new();
        let (stdin, paths): (Vec<_>, Vec<_>) = patterns.into_iter().partition(|p| p == "-");
        if !stdin.is_empty() {
            if since.is_some() {
                bail!("comparing against git history needs a real file, not stdin");
            }
            if let Some(kind) = self.format.filter(|kind| to_format(*kind).is_none()) {
                let name = kind.to_possible_value().expect("every format has a name");
                bail!("`--as {}` is not supported on stdin; pass a file path instead", name.get_name());
            }
            let mut text = String::new();
            std::io::stdin().read_to_string(&mut text).context("reading stdin")?;
            let format = self.format.and_then(to_format).unwrap_or(Format::Markdown);
            inputs.push((("<stdin>".into(), text, format), Vec::new()));
        }
        let paths = glob::expand(&paths, &base)?;
        let changes = match since {
            Some(rev) => gitdiff::changed_lines(rev, &paths)?,
            None => vec![Vec::new(); paths.len()],
        };
        for (path, lines) in paths.into_iter().zip(changes) {
            if since.is_some() && lines.is_empty() {
                continue;
            }
            if self.format.is_none()
                && let Some(native_docs) = crate::native::load(&path)?
            {
                inputs.extend(native_docs.into_iter().map(|source| (source, lines.clone())));
                continue;
            }
            let kind = self.format.or_else(|| crate::native::converted_format(&path));
            if let Some(kind) = kind.filter(|kind| to_format(*kind).is_none()) {
                let (text, format) = crate::native::convert(&path, kind)?;
                inputs.push(((glob::display(&path), text, format), lines));
                continue;
            }
            let bytes = std::fs::read(&path).with_context(|| format!("reading {}", path.display()))?;
            let text = String::from_utf8(bytes).with_context(|| format!("{} is not UTF-8 text", path.display()))?;
            let format = self.format.and_then(to_format).unwrap_or_else(|| Format::from_path(&path));
            inputs.push(((glob::display(&path), text, format), lines));
        }
        Ok(parallel(inputs, |(source, lines)| analyze(source, &lines)))
    }

    pub fn config_path(&self) -> Option<&std::path::Path> {
        self.config_path.as_deref()
    }
}

/// Applies `f` to every item on every core and keeps the results in order.
pub(crate) fn parallel<T: Send, R: Send>(items: Vec<T>, f: impl Fn(T) -> R + Sync) -> Vec<R> {
    let workers = std::thread::available_parallelism().map_or(1, usize::from).min(items.len());
    if workers < 2 {
        return items.into_iter().map(f).collect();
    }
    let queue: Vec<_> = items.into_iter().map(|item| std::sync::Mutex::new(Some(item))).collect();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let mut results: Vec<_> = std::thread::scope(|scope| {
        let work = || {
            let mut done = Vec::new();
            loop {
                let at = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(slot) = queue.get(at) else { return done };
                let item = slot.lock().unwrap().take().expect("each item is taken once");
                done.push((at, f(item)));
            }
        };
        let threads: Vec<_> = (0..workers).map(|_| scope.spawn(work)).collect();
        threads.into_iter().flat_map(|t| t.join().unwrap_or_else(|e| std::panic::resume_unwind(e))).collect()
    });
    results.sort_unstable_by_key(|(at, _)| *at);
    results.into_iter().map(|(_, result)| result).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn parallel_keeps_order() {
        for n in [0, 1, 2, 1000] {
            assert_eq!(super::parallel((0..n).collect(), |x: i32| x * 2), (0..n).map(|x| x * 2).collect::<Vec<_>>());
        }
    }
}
