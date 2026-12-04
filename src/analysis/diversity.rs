use std::collections::HashSet;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::stats::mattr::mattr;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
pub struct Diversity {
    pub words: usize,
    pub unique: usize,
    pub ttr: f64,
    pub mattr: f64,
    pub window: usize,
}

pub fn diversity(words: &[&str], window: usize) -> Diversity {
    let unique = words.iter().collect::<HashSet<_>>().len();
    let ttr = if words.is_empty() { 0.0 } else { unique as f64 / words.len() as f64 };
    Diversity {
        words: words.len(),
        unique,
        ttr,
        mattr: if window == 0 || words.len() <= window { ttr } else { mattr(words, window) },
        window,
    }
}
