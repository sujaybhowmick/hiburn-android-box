//! Connections to the device's serial console.

#[cfg(test)]
pub mod fake;
pub mod serial;
pub mod telnet;

use std::time::Duration;

use crate::error::Result;

pub trait Transport {
    /// Returns the number of bytes received, or 0 when the time is up. A closed connection is an error.
    fn read(&mut self, buf: &mut [u8], timeout: Duration) -> Result<usize>;

    fn write_all(&mut self, data: &[u8]) -> Result<()>;

    /// Drops what has been received but not read yet.
    fn discard_input(&mut self) -> Result<()>;
}
