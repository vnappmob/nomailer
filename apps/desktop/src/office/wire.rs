//! The frames between the shell and an office reader process.
//!
//! Both sides are this same binary, so the format needs no version. A frame is
//! its length (u32, little endian), one byte for its kind, the id of the
//! question (u64) and the payload.

use std::io::{self, Read, Write};

/// What a question, a reason for no answer and an event may be long.
pub const SMALL: u32 = 256 << 10;
/// Pictures as they are in the file, and with them what is drawn.
const DRAWING: u32 = 64 << 20;
/// Where every page or slide has its place: a document of 5,000 pages is half of it.
const LAYOUT: u32 = 48 << 20;
/// Any other answer, and the cells of a sheet.
const ANSWER: u32 = 8 << 20;

/// The longest answer to a question. The reader refuses to send a longer one, and the shell to
/// take it: an answer passes through the shell and the page whole.
pub fn longest(method: &str) -> u32 {
    match method {
        "wordPage" | "deckSlide" | "charts" => DRAWING,
        "wordLayout" | "wordUpdate" | "deckLayout" => LAYOUT,
        _ => ANSWER,
    }
}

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
        .ok_or_else(|| broken("the answer is too long"))?;
    let mut head = [0u8; 13];
    head[..4].copy_from_slice(&len.to_le_bytes());
    head[4] = kind as u8;
    head[5..].copy_from_slice(&id.to_le_bytes());
    to.write_all(&head)?;
    to.write_all(payload)?;
    to.flush()
}

/// The next frame, or `None` when the other side is gone. `longest` says how long it may be,
/// before anything of it is held.
pub fn read(
    from: &mut impl Read,
    longest: impl FnOnce(Kind, u64) -> u32,
) -> io::Result<Option<Frame>> {
    let mut len = [0u8; 4];
    match from.read_exact(&mut len) {
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        other => other?,
    }
    let len = u32::from_le_bytes(len);
    let len = len
        .checked_sub(HEAD)
        .ok_or_else(|| broken("a frame of an impossible length"))?;
    let mut head = [0u8; HEAD as usize];
    from.read_exact(&mut head)?;
    let kind = Kind::ALL
        .get(usize::from(head[0]))
        .copied()
        .ok_or_else(|| broken("a frame of an unknown kind"))?;
    let mut id = [0u8; 8];
    id.copy_from_slice(&head[1..]);
    let id = u64::from_le_bytes(id);
    if len > longest(kind, id) {
        return Err(broken("the answer is too long"));
    }
    let mut payload = vec![0u8; len as usize];
    from.read_exact(&mut payload)?;
    Ok(Some(Frame { kind, id, payload }))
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
            let frame = read(&mut from, |_, _| 90).unwrap().unwrap();
            assert_eq!((frame.kind, frame.id), (kind, i as u64));
            assert_eq!(frame.payload.len(), i * 10);
        }
        assert_eq!(read(&mut from, |_, _| 90).unwrap(), None);
    }

    #[test]
    fn a_frame_that_is_too_long_is_not_taken() {
        let mut stream = Vec::new();
        write(&mut stream, Kind::Json, 5, &[7; 91]).unwrap();
        let mut asked = None;
        let most = |kind, id| {
            asked = Some((kind, id));
            90
        };
        assert!(read(&mut stream.as_slice(), most).is_err());
        assert_eq!(asked, Some((Kind::Json, 5)));
    }

    #[test]
    fn a_broken_stream_is_an_error() {
        assert!(read(&mut [0xff; 32].as_slice(), |_, _| 90).is_err());
        assert!(
            read(
                &mut [9, 0, 0, 0, 99, 0, 0, 0, 0, 0, 0, 0, 0].as_slice(),
                |_, _| 90
            )
            .is_err()
        );
        assert!(read(&mut [20, 0, 0, 0, 0].as_slice(), |_, _| 90).is_err());
    }
}
