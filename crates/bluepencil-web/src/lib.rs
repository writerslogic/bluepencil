mod manuscript;

use manuscript::{BROWSER_INPUT_BYTES, BrowserManuscript, parse_format};
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
pub struct Manuscript {
    inner: BrowserManuscript,
}

#[wasm_bindgen]
impl Manuscript {
    #[wasm_bindgen(constructor)]
    pub fn new(source: &str, format: &str) -> Result<Manuscript, JsValue> {
        let format = parse_format(format).map_err(js_error)?;
        let inner = BrowserManuscript::new(source, format, BROWSER_INPUT_BYTES).map_err(js_error)?;
        Ok(Self { inner })
    }

    /// Applies a `bluepencil.toml`; `lists` holds the contents of the files `listFiles` gives, by path.
    pub fn configure(&mut self, config: &str, lists: JsValue) -> Result<(), JsValue> {
        let lists = serde_wasm_bindgen::from_value(lists).map_err(js_error)?;
        self.inner.configure(config, &lists).map_err(js_error)
    }

    pub fn stages(&self) -> usize {
        self.inner.stages()
    }

    pub fn next_stage(&self) -> String {
        self.inner.next_stage().to_string()
    }

    pub fn advance(&mut self) -> Result<(), JsValue> {
        self.inner.advance().map_err(js_error)
    }

    pub fn finished(&self) -> bool {
        self.inner.is_finished()
    }

    pub fn replace(&mut self, from: usize, to: usize, replacement: &str) -> Result<(), JsValue> {
        self.inner.replace(from, to, replacement).map_err(js_error)
    }

    pub fn prioritize(&mut self, from: usize, to: usize) -> Result<(), JsValue> {
        self.inner.prioritize(from, to).map_err(js_error)
    }

    pub fn summary(&self) -> Result<String, JsValue> {
        serialize(&self.inner.summary().map_err(js_error)?)
    }

    pub fn progress(&self) -> Result<String, JsValue> {
        serialize(&self.inner.progress())
    }

    pub fn report(&self) -> Result<String, JsValue> {
        if !self.inner.is_finished() {
            return Err(js_error("Analysis is still running."));
        }
        serialize(&self.inner.legacy_analysis())
    }

    pub fn visible(&self, from: usize, to: usize, enabled: &str) -> Result<String, JsValue> {
        serialize(&self.inner.visible(from, to, enabled).map_err(js_error)?)
    }

    pub fn chart(&self, from: usize, to: usize, scope: &str, detail: &str) -> Result<String, JsValue> {
        serialize(&self.inner.chart(from, to, scope, detail).map_err(js_error)?)
    }

    /// Each passage of about 500 words, as `{ points }`, to place among the areas `styleReference` gives.
    #[wasm_bindgen(js_name = styleChart)]
    pub fn style_chart(&self) -> Result<String, JsValue> {
        serialize(&serde_json::json!({ "points": self.inner.style_chart().points }))
    }
}

/// The areas of human and AI-written reference stories on each pair of chart measures. It never
/// changes, so a caller fetches it once.
#[wasm_bindgen(js_name = styleReference)]
pub fn style_reference() -> Result<String, JsValue> {
    serialize(&bluepencil::analysis::stylometry::REFERENCE)
}

#[wasm_bindgen]
pub fn analyze(source: &str, format: &str) -> Result<String, JsValue> {
    analyze_with_limit(source, format, BROWSER_INPUT_BYTES)
}

#[wasm_bindgen]
pub fn analyze_full(source: &str, format: &str) -> Result<String, JsValue> {
    analyze_with_limit(source, format, 1024 * 1024)
}

fn analyze_with_limit(source: &str, format: &str, max_bytes: usize) -> Result<String, JsValue> {
    let format = parse_format(format).map_err(js_error)?;
    let mut manuscript = BrowserManuscript::new(source, format, max_bytes).map_err(js_error)?;
    while !manuscript.is_finished() {
        manuscript.advance().map_err(js_error)?;
    }
    serialize(&manuscript.legacy_analysis())
}

/// The word-list files a `bluepencil.toml` names, relative to it.
#[wasm_bindgen(js_name = listFiles)]
pub fn list_files(config: &str) -> Result<Vec<String>, JsValue> {
    manuscript::list_files(config).map_err(js_error)
}

/// What to append to the text of a `bluepencil.toml` to dismiss `rule` for `passage`.
#[wasm_bindgen(js_name = dismissalAddition)]
pub fn dismissal_addition(config: &str, passage: &str, rule: &str) -> Result<String, JsValue> {
    bluepencil::config::dismissal_addition(config, passage, rule).map_err(js_error)
}

/// Every rule name that `Manuscript::visible` can be asked for.
#[wasm_bindgen(js_name = ruleNames)]
pub fn rule_names() -> Vec<String> {
    manuscript::rule_names().map(str::to_owned).collect()
}

/// The label and explanation for a rule name, or nothing for an unknown one.
#[wasm_bindgen(js_name = ruleNote)]
pub fn rule_note(rule: &str) -> Option<Vec<String>> {
    bluepencil::rules::describe(rule).map(|(label, why)| vec![label.to_owned(), why.to_owned()])
}

fn serialize(value: &impl serde::Serialize) -> Result<String, JsValue> {
    serde_json::to_string(value).map_err(|_| js_error("Could not prepare the analysis results."))
}

fn js_error(message: impl ToString) -> JsValue {
    JsValue::from_str(&message.to_string())
}

/// Retained engine for browser/editor workers. Ranges and edits use UTF-8 bytes;
/// position helpers convert the browser's UTF-16 coordinates without JSON strings.
#[wasm_bindgen]
pub struct AnalysisSession {
    engine: bluepencil::AnalysisEngine,
    cancellation: bluepencil::CancellationToken,
}

#[wasm_bindgen]
impl AnalysisSession {
    #[wasm_bindgen(constructor)]
    pub fn new(source: String, format: &str, config: JsValue) -> Result<AnalysisSession, JsValue> {
        let config = if config.is_null() || config.is_undefined() {
            Default::default()
        } else {
            serde_wasm_bindgen::from_value(config).map_err(js_error)?
        };
        let engine = bluepencil::AnalysisEngine::new(
            "<session>",
            source,
            parse_format(format).map_err(js_error)?,
            config,
            bluepencil::Lexicons::shared(),
        )
        .map_err(js_error)?;
        Ok(Self { engine, cancellation: Default::default() })
    }

    pub fn revision(&self) -> f64 {
        self.engine.revision() as f64
    }

    pub fn replace(&mut self, revision: f64, start: f64, end: f64, replacement: &str) -> Result<JsValue, JsValue> {
        let revision = valid_revision(revision)?;
        // The engine rejects a reversed range; `Span::new` would panic on one in debug builds.
        let span = bluepencil::Span { start: valid_index(start)?, end: valid_index(end)? };
        let delta = self.engine.replace(revision, span, replacement).map_err(js_error)?;
        self.cancellation = Default::default();
        to_js(&delta)
    }

    pub fn configure(&mut self, config: JsValue) -> Result<JsValue, JsValue> {
        let config = serde_wasm_bindgen::from_value(config).map_err(js_error)?;
        let delta = self.engine.configure(config).map_err(js_error)?;
        to_js(&delta)
    }

    pub fn set_evidence(&mut self, revision: f64, evidence: JsValue) -> Result<JsValue, JsValue> {
        let evidence = serde_wasm_bindgen::from_value(evidence).map_err(js_error)?;
        let delta =
            self.engine.set_evidence(valid_revision(revision)?, std::sync::Arc::new(evidence)).map_err(js_error)?;
        to_js(&delta)
    }

    pub fn advance(&mut self, max_jobs: f64) -> Result<JsValue, JsValue> {
        to_js(&self.engine.advance(valid_index(max_jobs)?, &self.cancellation))
    }

    pub fn cancel(&self) {
        self.cancellation.cancel();
    }
    pub fn resume(&mut self) {
        self.cancellation = Default::default();
    }

    pub fn current_findings(&self, start: Option<f64>, end: Option<f64>) -> Result<JsValue, JsValue> {
        let visible = match (start.map(valid_index).transpose()?, end.map(valid_index).transpose()?) {
            (None, None) => None,
            (Some(a), Some(b)) if a <= b && b <= self.engine.document().source.len() => {
                Some(bluepencil::Span::new(a, b))
            }
            _ => return Err(js_error("viewport must be a byte range in the current revision")),
        };
        to_js(&self.engine.snapshot(visible))
    }

    pub fn explain_agreement(&self, revision: f64, byte: f64) -> Result<JsValue, JsValue> {
        to_js(&self.engine.explain_agreement(valid_revision(revision)?, valid_index(byte)?).map_err(js_error)?)
    }

    pub fn apply_agreement(&mut self, revision: f64, id: f64) -> Result<JsValue, JsValue> {
        let delta = self.engine.apply_agreement(valid_revision(revision)?, valid_revision(id)?).map_err(js_error)?;
        self.cancellation = Default::default();
        to_js(&delta)
    }

    pub fn measurements(&self, readability: Option<bool>) -> Result<JsValue, JsValue> {
        to_js(&self.engine.measurements(readability.unwrap_or(false)))
    }

    pub fn utf16_position(&self, byte: f64) -> Result<JsValue, JsValue> {
        let doc = self.engine.document();
        let byte = valid_index(byte)?;
        if byte > doc.source.len() || !doc.source.is_char_boundary(byte) {
            return Err(js_error("invalid UTF-8 position"));
        }
        to_js(&doc.utf16_position(byte))
    }

    pub fn byte_offset(&self, line: f64, utf16_column: f64) -> Result<usize, JsValue> {
        self.engine
            .document()
            .byte_offset(valid_index(line)?, valid_index(utf16_column)?)
            .ok_or_else(|| js_error("invalid UTF-16 position"))
    }

    pub fn clear_caches(&mut self) -> Result<JsValue, JsValue> {
        to_js(&self.engine.clear_caches())
    }
}

fn valid_revision(revision: f64) -> Result<u64, JsValue> {
    if !revision.is_finite() || revision < 0.0 || revision.fract() != 0.0 || revision > 9_007_199_254_740_991.0 {
        Err(js_error("revision must be a nonnegative safe integer"))
    } else {
        Ok(revision as u64)
    }
}

fn valid_index(value: f64) -> Result<usize, JsValue> {
    if value.fract() == 0.0 && (0.0..=f64::from(u32::MAX)).contains(&value) {
        Ok(value as usize)
    } else {
        Err(js_error("expected an unsigned 32-bit integer"))
    }
}

fn to_js(value: &impl serde::Serialize) -> Result<JsValue, JsValue> {
    serde_wasm_bindgen::to_value(value).map_err(js_error)
}
