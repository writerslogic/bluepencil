//! Text analysis engine behind the `bluepencil` CLI.

pub mod analysis;
pub mod document;
pub mod engine;
pub mod lexicon;
pub mod location;
pub mod parse;
pub mod rules;
pub mod span;
pub mod stats;
pub mod text;

pub use analysis::Finding;
pub use document::{Document, Format, Heading, Paragraph, Sentence, Word};
pub use engine::{
    AgreementExplanation, AgreementStrategy, AnalysisConfig, AnalysisDelta, AnalysisEngine, CancellationToken, Depth,
    Diagnostic,
};
pub use lexicon::Lexicons;
pub use location::Position;
pub use span::Span;

#[cfg(feature = "graph")]
pub use narrative_graph;
