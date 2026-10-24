//! Text written into fixed memory, cut short when it is full.

use core::fmt::{self, Write};

/// Up to `N` bytes of text.
#[derive(Debug)]
pub(crate) struct Buffer<const N: usize> {
    bytes: [u8; N],
    length: usize,
}

impl<const N: usize> Buffer<N> {
    /// Nothing written.
    pub(crate) const fn new() -> Self {
        Self {
            bytes: [0; N],
            length: 0,
        }
    }

    /// Forgets everything written.
    pub(crate) fn clear(&mut self) {
        self.length = 0;
    }

    /// What has been written.
    pub(crate) fn text(&self) -> &str {
        // Only whole characters are ever copied in, so the prefix is UTF-8.
        core::str::from_utf8(&self.bytes[..self.length]).unwrap_or_default()
    }
}

impl<const N: usize> Write for Buffer<N> {
    /// Appends as much of `text` as fits, cut at a character boundary. Never
    /// fails: a report cut short is still worth drawing.
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let room = N - self.length;
        let mut take = text.len().min(room);
        while !text.is_char_boundary(take) {
            take -= 1;
        }
        self.bytes[self.length..self.length + take].copy_from_slice(&text.as_bytes()[..take]);
        self.length += take;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    //! Truncation at the end of the buffer.

    use core::fmt::Write;

    use super::Buffer;

    #[test]
    fn text_past_the_end_is_dropped_whole_characters_at_a_time() {
        let mut buffer = Buffer::<4>::new();
        write!(buffer, "ab\u{e9}\u{e9}").expect("a buffer never fails");
        assert_eq!(buffer.text(), "ab\u{e9}");
        buffer.clear();
        assert_eq!(buffer.text(), "");
    }
}
