use super::tool::ToolCall;
use crate::storage::Store;
use anyhow::Result;
use serde_json::json;

pub(crate) mod claims;
pub(crate) mod episodic;
pub(crate) mod history;
mod segments;
pub(crate) use segments::note_omission;
pub use segments::{
    ContextSegment, OmissionPolicy, SegmentOrigin, SegmentPurpose, SelectionOmission,
};

/// Message for AI context
mod message;
mod prompts;
mod providers;
mod recall;
mod system_context;
pub(crate) use recall::refresh_recalled_context;

pub use message::ContextMessage;
#[cfg(test)]
pub(crate) use prompts::{SYSTEM_PROMPT_BASE, TOOL_GUIDES};
#[cfg(test)]
pub(crate) use providers::compress_context_for_model;
pub(crate) use providers::prepare_uncompressed_context;
pub use providers::{
    MemoryProvider, SimpleMemory, SlidingWindowMemory, compress_context, estimate_tokens,
};

pub(crate) use system_context::{build_system_context, today_memory_background};

#[path = "memory_tests/mod.rs"]
mod tests;
