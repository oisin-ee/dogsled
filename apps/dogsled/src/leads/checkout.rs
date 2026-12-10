//! Lead validation and shared main checkout resolution.

use super::LaunchContext;
use crate::checkout::{Repository, slug_origin};
use crate::error::{Error, Result};

pub(super) fn validate(slug: &str, prompt: &str, has_images: bool) -> Result<()> {
    slug_origin(slug)?;
    if prompt.trim().is_empty() && !has_images {
        return Err(Error::Invalid("the first prompt is empty".into()));
    }
    Ok(())
}

pub(super) fn ensure(context: &LaunchContext<'_>, slug: &str) -> Result<Repository> {
    let origin = slug_origin(slug)?;
    crate::checkout::resolve(context.shell, context.ledger, context.home, &origin)
        .map(|(repository, _)| repository)
}
