use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WireError {
    InvalidMagic {
        offset: usize,
    },
    Truncated {
        offset: usize,
    },
    ChecksumMismatch {
        offset: usize,
        /// Computed IEEE CRC-32 over header + payload.
        expected: u32,
        /// Trailer CRC-32 read from the wire.
        actual: u32,
    },
    InvalidVarint {
        offset: usize,
    },
    InvalidTlv {
        offset: usize,
    },
    InvalidUtf8 {
        offset: usize,
    },
    Io(String),
}

impl fmt::Display for WireError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidMagic { offset } => {
                write!(f, "invalid frame magic or version at offset {offset}")
            }
            Self::Truncated { offset } => write!(f, "truncated input at offset {offset}"),
            Self::ChecksumMismatch {
                offset,
                expected,
                actual,
            } => write!(
                f,
                "checksum mismatch at offset {offset}: expected 0x{expected:08x}, got 0x{actual:08x}"
            ),
            Self::InvalidVarint { offset } => write!(f, "invalid varint at offset {offset}"),
            Self::InvalidTlv { offset } => write!(f, "invalid TLV record at offset {offset}"),
            Self::InvalidUtf8 { offset } => write!(f, "invalid UTF-8 key at offset {offset}"),
            Self::Io(msg) => write!(f, "I/O error: {msg}"),
        }
    }
}

impl std::error::Error for WireError {}
