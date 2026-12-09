//! The images that the owner uploaded or an agent's ask showed, by name.

use rusqlite::Transaction;
use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::rows::{self, Columns, required};

/// One stored image: its file and its media type.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Attachment {
    pub name: String,
    pub path: String,
    pub media_type: String,
    pub size: u64,
    pub created_ms: u64,
}

pub(crate) fn attachment(tx: &Transaction<'_>, name: &str) -> Result<Option<Attachment>> {
    let mut statement = tx.prepare_cached("SELECT * FROM web_attachments WHERE name = ?1")?;
    let mut rows = statement.query([name])?;
    rows.next()?
        .map(|row| {
            Ok(Attachment {
                name: required(row, "name")?,
                path: required(row, "path")?,
                media_type: required(row, "media_type")?,
                size: rows::unsigned(row.get("size")?)?,
                created_ms: rows::unsigned(row.get("created_ms")?)?,
            })
        })
        .transpose()
}

pub(crate) fn put_attachment(tx: &Transaction<'_>, attachment: &Attachment) -> Result<()> {
    let mut columns = Columns::default();
    columns.text("name", Some(&attachment.name));
    columns.text("path", Some(&attachment.path));
    columns.text("media_type", Some(&attachment.media_type));
    columns.number("size", Some(attachment.size))?;
    columns.number("created_ms", Some(attachment.created_ms))?;
    columns.upsert(tx, "web_attachments", "name")
}

pub(crate) fn remove_attachment(tx: &Transaction<'_>, name: &str) -> Result<()> {
    tx.execute("DELETE FROM web_attachments WHERE name = ?1", [name])?;
    Ok(())
}
