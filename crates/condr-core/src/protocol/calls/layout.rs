//! `LayoutService`'s response (ADR 0009, ADR 0104); its request is the [`LayoutCommand`]
//! itself.
//!
//! [`LayoutCommand`]: crate::protocol::LayoutCommand

use crate::protocol::LayoutResult;

/// A Layout command committed: the sequence of the `LayoutChanged` event that carried it,
/// which reached the asker before this (ADR 0010), and what it made.
#[derive(Clone, Debug, PartialEq)]
pub struct LayoutApplied {
    pub sequence: u64,
    pub result: LayoutResult,
}
