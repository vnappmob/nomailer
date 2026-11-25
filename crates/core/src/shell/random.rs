//! Randomness supplied by the shell.

/// A cryptographically secure source of random bytes.
pub trait Random {
    /// Fills `buf` with random bytes.
    fn fill_bytes(&self, buf: &mut [u8]);
}
