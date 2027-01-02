use std::process::ExitCode;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Ok,
    /// `check` found threshold violations.
    Failed,
    Error,
}

impl From<Status> for ExitCode {
    fn from(s: Status) -> Self {
        match s {
            Status::Ok => ExitCode::SUCCESS,
            Status::Failed => ExitCode::from(1),
            Status::Error => ExitCode::from(2),
        }
    }
}

/// Skip document teardown only after the one-shot command joined its workers and flushed output.
pub(crate) fn finish(output: anyhow::Result<()>) -> anyhow::Result<()> {
    #[cfg(not(test))]
    if output.is_ok() && option_env!("CARGO_BIN_NAME") == Some("bluepencil") {
        std::process::exit(0);
    }
    output
}
