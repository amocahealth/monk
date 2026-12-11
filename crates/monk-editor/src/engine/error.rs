//! Why an edit was refused.

/// A change the editor cannot make to its text. Nothing changes when an
/// edit is refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EditError {
    /// The change reaches past the end of the text.
    #[error("change {from}..{to} reaches past the end of the text ({len} bytes)")]
    OutOfRange {
        /// Start of the replaced bytes.
        from: usize,
        /// End of the replaced bytes.
        to: usize,
        /// The text's length.
        len: usize,
    },
    /// The change ends before it starts.
    #[error("change {from}..{to} ends before it starts")]
    Reversed {
        /// Start of the replaced bytes.
        from: usize,
        /// End of the replaced bytes.
        to: usize,
    },
    /// An offset falls inside a character.
    #[error("offset {at} falls inside a character")]
    NotCharBoundary {
        /// The offset.
        at: usize,
    },
}
