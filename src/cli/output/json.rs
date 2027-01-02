use anyhow::Result;
use serde::Serialize;

pub fn print<T: Serialize + ?Sized>(value: &T) -> Result<()> {
    let json = serde_json::to_string_pretty(value)?;
    super::write_stdout(|out| writeln!(out, "{json}"))
}
