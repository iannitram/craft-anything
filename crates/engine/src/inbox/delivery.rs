//! Durable proof for a saved inbox submission. The request's OS lock guards transitions.

use super::{Answer, no_longer_waiting};
use craft_anything_evidence::{ErrorCode, ToolError};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

const FORMAT: &str = "craft-anything-inbox-delivery";
const VERSION: u32 = 1;
const MAX_RECEIPT_BYTES: u64 = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum State {
    Staged,
    Delivered,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Receipt {
    format: String,
    version: u32,
    id: String,
    pub submission: String,
    pub answer_sha256: String,
    pub state: State,
}

pub(super) fn answer_hash(answer: &Answer) -> Result<String, ToolError> {
    hash_json(answer)
}

/// Hash the canonical JSON stream without allocating a second copy of a large reply.
fn hash_json(value: &impl Serialize) -> Result<String, ToolError> {
    struct HashWriter(Sha256);
    impl std::io::Write for HashWriter {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.update(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut writer = HashWriter(Sha256::new());
    serde_json::to_writer(&mut writer, value).map_err(|error| ToolError::internal(error.to_string()))?;
    Ok(hex::encode(writer.0.finalize()))
}

impl Receipt {
    pub fn new(id: &str, answer: &Answer, shown: &str) -> Result<Self, ToolError> {
        // A JSON tuple unambiguously separates the request, complete answer and displayed words.
        Ok(Self {
            format: FORMAT.into(),
            version: VERSION,
            id: id.into(),
            submission: hash_json(&(id, answer, shown))?,
            answer_sha256: answer_hash(answer)?,
            state: State::Staged,
        })
    }
}

fn path(dir: &Path, id: &str) -> Result<PathBuf, ToolError> {
    if !super::valid_id(id) {
        return Err(ToolError::invalid("This question has an invalid inbox id."));
    }
    Ok(dir.join(format!("{id}.delivery.json")))
}

fn unreadable(error: ToolError) -> ToolError {
    error.with_remediation("Keep your reply and the delivery record unchanged. Restore access to this project's inbox, then retry.")
}

pub(super) fn read(dir: &Path, id: &str) -> Result<Option<Receipt>, ToolError> {
    let path = path(dir, id)?;
    let metadata = match std::fs::symlink_metadata(&path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(unreadable(ToolError::io(path.display(), error))),
    };
    if !metadata.is_file() || metadata.file_type().is_symlink() {
        return Err(unreadable(ToolError::invalid("This question's delivery record isn't a regular file.")));
    }
    let bytes = craft_anything_platform::fs::read_file_capped(&path, MAX_RECEIPT_BYTES).map_err(unreadable)?;
    let value: serde_json::Value = serde_json::from_slice(&bytes)
        .map_err(|_| unreadable(ToolError::new(ErrorCode::GarbledOutput, "This question's delivery record could not be read.")))?;
    if value.get("format").and_then(serde_json::Value::as_str) != Some(FORMAT)
        || value.get("version").and_then(serde_json::Value::as_u64) != Some(u64::from(VERSION))
    {
        return Err(ToolError::new(ErrorCode::NotSupported, "This question's delivery record has an unsupported format or version.")
            .with_remediation("Keep the record and your reply unchanged. Update Craft Anything before retrying."));
    }
    let receipt: Receipt = serde_json::from_value(value)
        .map_err(|_| unreadable(ToolError::new(ErrorCode::GarbledOutput, "This question's delivery record could not be read.")))?;
    let valid_hash = |value: &str| value.len() == 64 && value.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    if receipt.id != id || !valid_hash(&receipt.submission) || !valid_hash(&receipt.answer_sha256) {
        return Err(unreadable(ToolError::new(ErrorCode::GarbledOutput, "This delivery record doesn't identify this question and its reply.")));
    }
    Ok(Some(receipt))
}

fn write(dir: &Path, receipt: &Receipt) -> Result<(), ToolError> {
    let bytes = serde_json::to_vec(receipt).map_err(|error| ToolError::internal(error.to_string()))?;
    craft_anything_platform::fs::write_atomic_private(&path(dir, &receipt.id)?, &bytes).map_err(unreadable)
}

pub(super) fn sync_directory(dir: &Path) -> Result<(), ToolError> {
    #[cfg(unix)]
    std::fs::File::open(dir).and_then(|file| file.sync_all()).map_err(|error| ToolError::io(dir.display(), error))?;
    #[cfg(not(unix))]
    let _ = dir;
    Ok(())
}

pub(super) fn stage(dir: &Path, receipt: &Receipt) -> Result<(), ToolError> {
    match read(dir, &receipt.id)? {
        Some(previous) if previous.state == State::Delivered => return Err(no_longer_waiting()),
        Some(previous) if previous.submission == receipt.submission => {
            if previous.answer_sha256 != receipt.answer_sha256 {
                return Err(unreadable(ToolError::new(ErrorCode::GarbledOutput, "This submission's delivery record identifies a different answer.")));
            }
        }
        _ => write(dir, receipt)?,
    }
    // Retry this sync even when a preceding attempt wrote the same record and failed to sync.
    sync_directory(dir).map_err(unreadable)
}

/// The caller has verified publication while holding the request lock. This is retained
/// publication evidence, not acknowledgement that an agent received the answer. Failed
/// confirmation leaves the answer and request in place so a later wait can complete.
pub(super) fn confirm(dir: &Path, mut receipt: Receipt) -> Result<(), ToolError> {
    if receipt.state != State::Delivered {
        receipt.state = State::Delivered;
        write(dir, &receipt)?;
    }
    Ok(())
}
