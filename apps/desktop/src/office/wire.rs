//! The frames between the shell and an office reader process.
//!
//! Both sides are this same binary, so the format needs no version. A frame is
//! its length (u32, little endian), one byte for its kind, the id of the
//! question (u64) and the payload.

use std::io::{self, Read, Write};

/// No answer comes near this; a longer frame means the stream is broken.
const MAX_FRAME: u32 = 256 << 20;
const HEAD: u32 = 9;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A question, as JSON.
    Ask,
    /// An answer, as JSON.
    Json,
    /// An answer, as bytes.
    Bytes,
    /// Why there is no answer, as JSON.
    Error,
    /// Something nobody asked for, as JSON; the id is 0.
    Event,
}

impl Kind {
    const ALL: [Kind; 5] = [Kind::Ask, Kind::Json, Kind::Bytes, Kind::Error, Kind::Event];
}

#[derive(Debug, PartialEq, Eq)]
pub struct Frame {
    pub kind: Kind,
    pub id: u64,
    pub payload: Vec<u8>,
}

fn broken(why: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why)
}

pub fn write(to: &mut impl Write, kind: Kind, id: u64, payload: &[u8]) -> io::Result<()> {
    let len = u32::try_from(payload.len())
        .ok()
        .and_then(|n| n.checked_add(HEAD))
        .filter(|n| *n <= MAX_FRAME)
        .ok_or_else(|| broken("the answer is too long"))?;
    let mut head = [0u8; 13];
    head[..4].copy_from_slice(&len.to_le_bytes());
    head[4] = kind as u8;
    head[5..].copy_from_slice(&id.to_le_bytes());
    to.write_all(&head)?;
    to.write_all(payload)?;
    to.flush()
}

/// The next frame, or `None` when the other side is gone.
pub fn read(from: &mut impl Read) -> io::Result<Option<Frame>> {
    let mut len = [0u8; 4];
    match from.read_exact(&mut len) {
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        other => other?,
    }
    let len = u32::from_le_bytes(len);
    if !(HEAD..=MAX_FRAME).contains(&len) {
        return Err(broken("a frame of an impossible length"));
    }
    let mut head = [0u8; HEAD as usize];
    from.read_exact(&mut head)?;
    let kind = Kind::ALL
        .get(usize::from(head[0]))
        .copied()
        .ok_or_else(|| broken("a frame of an unknown kind"))?;
    let mut id = [0u8; 8];
    id.copy_from_slice(&head[1..]);
    let mut payload = vec![0u8; (len - HEAD) as usize];
    from.read_exact(&mut payload)?;
    Ok(Some(Frame {
        kind,
        id: u64::from_le_bytes(id),
        payload,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_come_back_as_they_were_written() {
        let mut stream = Vec::new();
        for (i, kind) in Kind::ALL.into_iter().enumerate() {
            write(&mut stream, kind, i as u64, &vec![7; i * 10]).unwrap();
        }
        let mut from = stream.as_slice();
        for (i, kind) in Kind::ALL.into_iter().enumerate() {
            let frame = read(&mut from).unwrap().unwrap();
            assert_eq!((frame.kind, frame.id), (kind, i as u64));
            assert_eq!(frame.payload.len(), i * 10);
        }
        assert_eq!(read(&mut from).unwrap(), None);
    }

    #[test]
    fn a_broken_stream_is_an_error() {
        assert!(read(&mut [0xff; 32].as_slice()).is_err());
        assert!(read(&mut [9, 0, 0, 0, 99, 0, 0, 0, 0, 0, 0, 0, 0].as_slice()).is_err());
        assert!(read(&mut [20, 0, 0, 0, 0].as_slice()).is_err());
    }
}
