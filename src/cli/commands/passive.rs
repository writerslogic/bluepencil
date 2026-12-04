use anyhow::Result;
use bluepencil::analysis::passive;

use crate::cli::ListArgs;
use crate::context::Context;

pub fn run(ctx: &Context, args: &ListArgs) -> Result<()> {
    super::list_command(ctx, args, passive::find, "passive")
}
