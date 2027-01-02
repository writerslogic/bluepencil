//! Text analysis engine behind the `bluepencil` CLI.

pub mod analysis;
pub mod cast;
#[cfg(feature = "config")]
pub mod config;
pub mod dismiss;
pub mod document;
pub mod engine;
#[cfg(feature = "graph")]
mod evidence;
#[cfg(feature = "graph")]
mod graph_input;
#[cfg(feature = "graph-serde")]
pub use graph_input::GraphTransfer;
#[cfg(feature = "graph")]
pub use graph_input::{Coverage, EvidenceGap, EvidenceStatus, GraphInput, GraphKey, GraphScope, GraphStamp};
pub mod fixes;
pub mod lexicon;
pub mod location;
pub mod parse;
pub mod review;
pub mod rules;
pub mod span;
pub mod stats;
pub mod text;

pub use analysis::Finding;
pub use cast::{Cast, Character};
pub use document::{Document, Format, Heading, Paragraph, Sentence, SentenceRef, Word, WordRef, Words};
pub use engine::{
    AgreementExplanation, AgreementStrategy, AnalysisConfig, AnalysisDelta, AnalysisEngine, CancellationToken, Depth,
    Diagnostic, MeasurementRequest, SelectedMeasurements,
};
pub use lexicon::Lexicons;
pub use location::Position;
pub use span::Span;

#[cfg(feature = "graph")]
pub use narrative_graph;
