//! Low-level bridge used inside the package's dedicated analysis worker.
use bluepencil::{AnalysisConfig, AnalysisEngine, CancellationToken, Lexicons, Span};
use napi_derive::napi;
use serde_json::Value;

fn error(message: impl ToString) -> napi::Error {
    napi::Error::from_reason(message.to_string())
}

#[napi]
pub struct NativeAnalysisSession {
    engine: AnalysisEngine,
}

#[napi]
impl NativeAnalysisSession {
    #[napi(constructor)]
    pub fn new(source: String, format: String, config: Option<Value>) -> napi::Result<Self> {
        let config: AnalysisConfig = config.map(serde_json::from_value).transpose().map_err(error)?.unwrap_or_default();
        let format = super::format_of(Some(format))?;
        Ok(Self {
            engine: AnalysisEngine::new("<session>", source, format, config, Lexicons::shared()).map_err(error)?,
        })
    }

    #[napi]
    pub fn replace(&mut self, start: u32, end: u32, replacement: String) -> napi::Result<Value> {
        let delta = self
            .engine
            .replace(self.engine.revision(), Span::new(start as usize, end as usize), &replacement)
            .map_err(error)?;
        serde_json::to_value(delta).map_err(error)
    }

    #[napi]
    pub fn configure(&mut self, config: Value) -> napi::Result<Value> {
        let config = serde_json::from_value(config).map_err(error)?;
        serde_json::to_value(self.engine.configure(config).map_err(error)?).map_err(error)
    }

    #[napi]
    pub fn advance(&mut self, jobs: u32, milliseconds: u32) -> napi::Result<Value> {
        serde_json::to_value(self.engine.advance_for(jobs as usize, milliseconds as u64, &CancellationToken::default()))
            .map_err(error)
    }

    #[napi]
    pub fn current_findings(&self, start: Option<u32>, end: Option<u32>) -> napi::Result<Value> {
        let visible = match (start, end) {
            (None, None) => None,
            (Some(a), Some(b)) if a <= b && b as usize <= self.engine.document().source.len() => {
                Some(Span::new(a as usize, b as usize))
            }
            _ => return Err(error("viewport must be a byte range in the current revision")),
        };
        serde_json::to_value(self.engine.snapshot(visible)).map_err(error)
    }

    #[napi]
    pub fn measurements(&self, readability: Option<bool>) -> napi::Result<Value> {
        serde_json::to_value(self.engine.measurements(readability.unwrap_or(false))).map_err(error)
    }

    #[napi]
    pub fn utf16_position(&self, byte: u32) -> napi::Result<Value> {
        let doc = self.engine.document();
        if byte as usize > doc.source.len() || !doc.source.is_char_boundary(byte as usize) {
            return Err(error("invalid UTF-8 position"));
        }
        serde_json::to_value(doc.utf16_position(byte as usize)).map_err(error)
    }

    #[napi]
    pub fn byte_offset(&self, line: u32, utf16_column: u32) -> napi::Result<u32> {
        self.engine
            .document()
            .byte_offset(line as usize, utf16_column as usize)
            .and_then(|n| u32::try_from(n).ok())
            .ok_or_else(|| error("invalid UTF-16 position"))
    }

    #[napi]
    pub fn set_evidence(&mut self, revision: f64, evidence: Value) -> napi::Result<Value> {
        if !revision.is_finite() || revision < 0.0 || revision.fract() != 0.0 || revision > 9_007_199_254_740_991.0 {
            return Err(error("invalid evidence revision"));
        }
        let evidence = serde_json::from_value(evidence).map_err(error)?;
        let delta = self.engine.set_evidence(revision as u64, std::sync::Arc::new(evidence)).map_err(error)?;
        serde_json::to_value(delta).map_err(error)
    }

    #[napi]
    pub fn clear_caches(&mut self) -> napi::Result<Value> {
        serde_json::to_value(self.engine.clear_caches()).map_err(error)
    }
}
