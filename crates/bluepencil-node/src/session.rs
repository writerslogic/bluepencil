//! Low-level bridge used inside the package's dedicated analysis worker.
use bluepencil::{AnalysisConfig, AnalysisEngine, CancellationToken, Lexicons, Span};
use napi_derive::napi;
use serde_json::Value;

fn error(message: impl ToString) -> napi::Error {
    napi::Error::from_reason(message.to_string())
}

fn index(value: f64) -> napi::Result<usize> {
    if value.fract() == 0.0 && (0.0..=f64::from(u32::MAX)).contains(&value) {
        Ok(value as usize)
    } else {
        Err(error("expected an unsigned 32-bit integer"))
    }
}

fn safe_integer(value: f64) -> napi::Result<u64> {
    if value.fract() == 0.0 && (0.0..=9_007_199_254_740_991.0).contains(&value) {
        Ok(value as u64)
    } else {
        Err(error("expected a nonnegative safe integer"))
    }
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
    pub fn replace(&mut self, start: f64, end: f64, replacement: String) -> napi::Result<Value> {
        // The engine rejects a reversed range; `Span::new` would panic on one in debug builds.
        let span = Span { start: index(start)?, end: index(end)? };
        let delta = self.engine.replace(self.engine.revision(), span, &replacement).map_err(error)?;
        serde_json::to_value(delta).map_err(error)
    }

    #[napi]
    pub fn configure(&mut self, config: Value) -> napi::Result<Value> {
        let config = serde_json::from_value(config).map_err(error)?;
        serde_json::to_value(self.engine.configure(config).map_err(error)?).map_err(error)
    }

    #[napi]
    pub fn advance(&mut self, jobs: f64, milliseconds: f64) -> napi::Result<Value> {
        serde_json::to_value(self.engine.advance_for(
            index(jobs)?,
            index(milliseconds)? as u64,
            &CancellationToken::default(),
        ))
        .map_err(error)
    }

    #[napi]
    pub fn current_findings(&self, start: Option<f64>, end: Option<f64>) -> napi::Result<Value> {
        let visible = match (start.map(index).transpose()?, end.map(index).transpose()?) {
            (None, None) => None,
            (Some(a), Some(b)) if a <= b && b <= self.engine.document().source.len() => Some(Span::new(a, b)),
            _ => return Err(error("viewport must be a byte range in the current revision")),
        };
        serde_json::to_value(self.engine.snapshot(visible)).map_err(error)
    }

    #[napi]
    pub fn explain_agreement(&self, revision: f64, byte: f64) -> napi::Result<Value> {
        let explanation = self.engine.explain_agreement(safe_integer(revision)?, index(byte)?).map_err(error)?;
        serde_json::to_value(explanation).map_err(error)
    }

    #[napi]
    pub fn apply_agreement(&mut self, revision: f64, id: f64) -> napi::Result<Value> {
        let delta = self.engine.apply_agreement(safe_integer(revision)?, safe_integer(id)?).map_err(error)?;
        serde_json::to_value(delta).map_err(error)
    }

    #[napi]
    pub fn measurements(&self, readability: Option<bool>) -> napi::Result<Value> {
        serde_json::to_value(self.engine.measurements(readability.unwrap_or(false))).map_err(error)
    }

    #[napi]
    pub fn utf16_position(&self, byte: f64) -> napi::Result<Value> {
        let doc = self.engine.document();
        let byte = index(byte)?;
        if byte > doc.source.len() || !doc.source.is_char_boundary(byte) {
            return Err(error("invalid UTF-8 position"));
        }
        serde_json::to_value(doc.utf16_position(byte)).map_err(error)
    }

    #[napi]
    pub fn byte_offset(&self, line: f64, utf16_column: f64) -> napi::Result<u32> {
        self.engine
            .document()
            .byte_offset(index(line)?, index(utf16_column)?)
            .and_then(|n| u32::try_from(n).ok())
            .ok_or_else(|| error("invalid UTF-16 position"))
    }

    #[napi]
    pub fn set_evidence(&mut self, revision: f64, evidence: Value) -> napi::Result<Value> {
        let revision = safe_integer(revision).map_err(|_| error("invalid evidence revision"))?;
        let evidence = serde_json::from_value(evidence).map_err(error)?;
        let delta = self.engine.set_evidence(revision as u64, std::sync::Arc::new(evidence)).map_err(error)?;
        serde_json::to_value(delta).map_err(error)
    }

    #[napi]
    pub fn clear_caches(&mut self) -> napi::Result<Value> {
        serde_json::to_value(self.engine.clear_caches()).map_err(error)
    }
}
