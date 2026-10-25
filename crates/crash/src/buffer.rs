//! Fixed-capacity text with an explicit, sticky truncation marker.

use core::fmt::{self, Write};

/// The suffix reserved even before a write runs out of space.
const TRUNCATED: &str = "\n[TRUNCATED]\n";

/// `N` bytes of storage, including the reserved truncation suffix.
///
/// If even the suffix cannot fit, [`Self::text`] returns its static spelling
/// after an overflow rather than hiding the failure.
#[derive(Debug)]
pub(crate) struct Buffer<const N: usize> {
    bytes: [u8; N],
    length: usize,
    truncated: bool,
}

impl<const N: usize> Buffer<N> {
    /// Nothing written.
    pub(crate) const fn new() -> Self {
        Self {
            bytes: [0; N],
            length: 0,
            truncated: false,
        }
    }

    /// Forgets everything written.
    pub(crate) fn clear(&mut self) {
        self.length = 0;
        self.truncated = false;
    }

    /// What has been written.
    pub(crate) fn text(&self) -> &str {
        if self.truncated && N < TRUNCATED.len() {
            return TRUNCATED;
        }
        // Only whole characters are ever copied in, so the prefix is UTF-8.
        core::str::from_utf8(&self.bytes[..self.length]).unwrap_or_default()
    }

    /// Whether any text was lost, including a formatter that failed early.
    pub(crate) const fn truncated(&self) -> bool {
        self.truncated
    }

    /// Marks an incomplete write, even when the formatter itself failed.
    pub(crate) fn truncate(&mut self) {
        if self.truncated {
            return;
        }
        self.truncated = true;
        if self.bytes[..self.length].ends_with(TRUNCATED.as_bytes()) {
            return;
        }
        if let Some(end) = self.length.checked_add(TRUNCATED.len())
            && end <= N
        {
            self.bytes[self.length..end].copy_from_slice(TRUNCATED.as_bytes());
            self.length = end;
        }
    }
}

impl<const N: usize> Write for Buffer<N> {
    /// Copies whole characters, reserving the marker. Once incomplete, every
    /// later write fails too, so ignored errors cannot splice text over a gap.
    fn write_str(&mut self, text: &str) -> fmt::Result {
        if self.truncated {
            return Err(fmt::Error);
        }
        let room = N
            .saturating_sub(TRUNCATED.len())
            .saturating_sub(self.length);
        let mut take = text.len().min(room);
        while !text.is_char_boundary(take) {
            take -= 1;
        }
        self.bytes[self.length..self.length + take].copy_from_slice(&text.as_bytes()[..take]);
        self.length += take;
        if take == text.len() {
            Ok(())
        } else {
            self.truncate();
            Err(fmt::Error)
        }
    }
}

#[cfg(test)]
mod tests {
    //! Truncation at the end of the buffer.

    use core::fmt::Write;

    use super::{Buffer, TRUNCATED};

    #[test]
    fn text_past_the_end_is_dropped_whole_characters_at_a_time() {
        let mut buffer = Buffer::<{ 5 + TRUNCATED.len() }>::new();
        assert!(write!(buffer, "ab\u{e9}\u{e9}").is_err());
        assert_eq!(buffer.text(), "ab\u{e9}\n[TRUNCATED]\n");
        assert!(buffer.truncated());
        assert!(buffer.write_str("later").is_err());
        assert_eq!(buffer.text(), "ab\u{e9}\n[TRUNCATED]\n");
        buffer.clear();
        assert_eq!(buffer.text(), "");
        assert!(!buffer.truncated());
        buffer.write_str("fresh").expect("fits after clearing");
    }

    #[test]
    fn exact_payload_capacity_leaves_the_marker_reserved() {
        let mut buffer = Buffer::<{ 4 + TRUNCATED.len() }>::new();
        buffer.write_str("abcd").expect("exact payload capacity");
        assert!(!buffer.truncated());
        assert!(buffer.write_str("e").is_err());
        assert_eq!(buffer.text(), "abcd\n[TRUNCATED]\n");
    }

    #[test]
    fn even_a_buffer_smaller_than_the_marker_reports_loss() {
        let mut buffer = Buffer::<0>::new();
        assert!(buffer.write_str("x").is_err());
        assert!(buffer.truncated());
        assert_eq!(buffer.text(), TRUNCATED);
    }

    #[test]
    fn an_external_formatting_failure_can_be_marked_once() {
        let mut buffer = Buffer::<64>::new();
        buffer.write_str("prefix").expect("fits");
        buffer.truncate();
        buffer.truncate();
        assert_eq!(buffer.text(), "prefix\n[TRUNCATED]\n");
    }

    #[test]
    fn a_marked_inner_formatter_does_not_duplicate_the_suffix() {
        let mut buffer = Buffer::<64>::new();
        buffer.write_str("inner\n[TRUNCATED]\n").expect("fits");
        buffer.truncate();
        assert!(buffer.truncated());
        assert_eq!(buffer.text(), "inner\n[TRUNCATED]\n");
    }
}
