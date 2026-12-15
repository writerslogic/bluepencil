use std::io::{IsTerminal, Read};

use anyhow::{Context as _, Result, bail};
use bluepencil::lexicon::{ClicheList, FilterKind, HedgeKind, Lexicons, TagRegister, WordSet, user};
use bluepencil::{Document, Format};
use clap::ValueEnum as _;

use crate::cli::{Global, Input, InputFormat};
use crate::config::{self, Config, Register};
use crate::dismiss::Dismissals;
use crate::glob;

pub struct Context {
    pub config: Config,
    pub lexicons: Lexicons,
    pub dismissals: Dismissals,
    pub json: bool,
    pub limit: usize,
    pub explain: bool,
    base: std::path::PathBuf,
    config_path: Option<std::path::PathBuf>,
    format: Option<InputFormat>,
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
        let config::Loaded { config, base, path } = config::load(global.config.as_deref())?;
        let lexicons = build_lexicons(&config, &base)?;
        let dismissals = Dismissals::new(&config.dismiss)?;
        Ok(Self {
            config,
            lexicons,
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

    pub fn documents(&self, input: &Input) -> Result<Vec<Document>> {
        self.documents_with(input, Document::parse)
    }

    pub fn mechanical_documents(&self, input: &Input) -> Result<Vec<Document>> {
        self.documents_with(input, Document::mechanical)
    }

    fn documents_with(&self, input: &Input, parse: fn(String, String, Format) -> Document) -> Result<Vec<Document>> {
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
            if let Some(kind) = self.format.filter(|kind| to_format(*kind).is_none()) {
                let name = kind.to_possible_value().expect("every format has a name");
                bail!("`--as {}` is not supported on stdin; pass a file path instead", name.get_name());
            }
            let mut text = String::new();
            std::io::stdin().read_to_string(&mut text).context("reading stdin")?;
            let format = self.format.and_then(to_format).unwrap_or(Format::Markdown);
            inputs.push(Loaded::Text("<stdin>".into(), text, format));
        }
        for path in glob::expand(&paths, &base)? {
            if self.format.is_none()
                && let Some(native_docs) = crate::native::load(&path)?
            {
                inputs.extend(native_docs.into_iter().map(|doc| Loaded::Parsed(Box::new(doc))));
                continue;
            }
            let kind = self.format.or_else(|| crate::native::converted_format(&path));
            if let Some(kind) = kind.filter(|kind| to_format(*kind).is_none()) {
                let (text, format) = crate::native::convert(&path, kind)?;
                inputs.push(Loaded::Text(glob::display(&path), text, format));
                continue;
            }
            let bytes = std::fs::read(&path).with_context(|| format!("reading {}", path.display()))?;
            let text = String::from_utf8(bytes).with_context(|| format!("{} is not UTF-8 text", path.display()))?;
            let format = self.format.and_then(to_format).unwrap_or_else(|| Format::from_path(&path));
            inputs.push(Loaded::Text(glob::display(&path), text, format));
        }
        // Entity extraction dominates the time of most commands.
        Ok(parallel(inputs, |input| match input {
            Loaded::Text(name, text, format) => parse(name, text, format),
            Loaded::Parsed(doc) => *doc,
        }))
    }

    pub fn config_path(&self) -> Option<&std::path::Path> {
        self.config_path.as_deref()
    }

    pub fn echo_ignore(&self) -> WordSet {
        WordSet::from_list(self.config.echoes.ignore.iter().map(String::as_str))
    }

    pub fn cache(&self) -> crate::cache::Cache {
        crate::cache::Cache::open(&self.base, &self.config)
    }
}

fn strs(v: &[String]) -> Vec<&str> {
    v.iter().map(String::as_str).collect()
}

fn build_lexicons(config: &Config, base: &std::path::Path) -> Result<Lexicons> {
    let mut lex = Lexicons::default();
    let l = &config.lexicon;
    lex.stopwords.extend(strs(&l.stopwords));
    lex.not_adverbs.extend(strs(&l.not_adverbs));
    lex.filter.extend(strs(&l.filter)).context("lexicon.filter")?;
    lex.hedges.extend(strs(&l.hedges)).context("lexicon.hedges")?;
    lex.cliches.extend(strs(&l.cliches)).context("lexicon.cliches")?;
    lex.tics.extend(strs(&config.tics.words)).context("tics.words")?;

    let f = &config.filter;
    for (kind, enabled) in
        [(FilterKind::Sensory, f.sensory), (FilterKind::Cognitive, f.cognitive), (FilterKind::Distancing, f.distancing)]
    {
        lex.filter.enable(kind, enabled);
    }
    lex.filter.in_quotes = f.in_quotes;
    let h = &config.hedges;
    for (kind, enabled) in [
        (HedgeKind::Hedge, h.hedges),
        (HedgeKind::Filler, h.filler),
        (HedgeKind::Intensifier, h.intensifiers),
        (HedgeKind::Pacing, h.pacing),
    ] {
        lex.hedges.enable(kind, enabled);
    }
    lex.hedges.in_quotes = h.in_quotes;
    let c = &config.cliches;
    for (list, enabled) in [
        (ClicheList::Idioms, c.idioms),
        (ClicheList::Fiction, c.fiction),
        (ClicheList::EssayCorporate, c.essay_corporate),
        (ClicheList::Redundancies, c.redundancies),
        (ClicheList::AiSlop, c.ai_slop),
    ] {
        lex.cliches.enable(list, enabled);
    }
    lex.cliches.idioms_in_quotes = c.idioms_in_quotes;
    let registers: Vec<TagRegister> = config
        .tags
        .flag
        .iter()
        .map(|register| match register {
            Register::Core => TagRegister::Core,
            Register::Neutral => TagRegister::Neutral,
            Register::Delivery => TagRegister::Delivery,
            Register::Emotion => TagRegister::Emotion,
            Register::Phrasal => TagRegister::Phrasal,
        })
        .collect();
    lex.tags.flag(&registers);
    lex.tags.mild_bookisms = config.tags.mild_bookisms;

    for (name, paths) in &l.files {
        for path in paths {
            let words = user::read_list(&base.join(path)).with_context(|| format!("reading {}", path.display()))?;
            let words = strs(&words);
            match name.as_str() {
                "stopwords" => lex.stopwords.extend(words),
                "not_adverbs" => lex.not_adverbs.extend(words),
                "filter" => lex.filter.extend(words).with_context(|| format!("reading {}", path.display()))?,
                "hedges" => lex.hedges.extend(words).with_context(|| format!("reading {}", path.display()))?,
                "cliches" => lex.cliches.extend(words).with_context(|| format!("reading {}", path.display()))?,
                "tics" => lex.tics.extend(words).with_context(|| format!("reading {}", path.display()))?,
                other => bail!("unknown list `{other}` in lexicon.files"),
            }
        }
    }

    let ignore = strs(&l.ignore);
    lex.filter.remove_all(ignore.iter().copied());
    lex.hedges.remove_all(ignore.iter().copied());
    lex.cliches.remove_all(ignore.iter().copied());
    lex.tics.remove_all(ignore.iter().copied());
    lex.not_adverbs.extend(ignore.iter().copied());
    Ok(lex)
}

enum Loaded {
    Text(String, String, Format),
    Parsed(Box<Document>),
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
