//! The link layer of wired M-Bus, EN 13757-2: the three frames on the
//! line, and what tells them apart.
//!
//! A single character, `E5`, is the acknowledgement. A short frame opens
//! with `10`, carries a control and an address and closes with a checksum
//! and `16`. A long frame opens with `68`, its length twice, `68` again,
//! then control, address, control information and the user data, and
//! closes the same way. The length counts control, address, control
//! information and data, and is one byte — so a long frame carries at most
//! 252 bytes of data, which is why a Stream crosses in records over as
//! many telegrams as it takes. The checksum is the arithmetic sum of what
//! the length counts, modulo 256.

use transport::error::{Result, protocol_error};

/// The single-character acknowledgement.
pub const ACK: u8 = 0xe5;
/// What a short frame opens with.
const SHORT: u8 = 0x10;
/// What a long frame opens with, twice.
const LONG: u8 = 0x68;
/// What every frame but the acknowledgement closes with.
const STOP: u8 = 0x16;
/// The most user data a long frame carries: 255 less control, address and
/// control information.
pub const MAX_USER_DATA: usize = 252;

/// Initialization of the slave; answered with an acknowledgement.
pub const SND_NKE: u8 = 0x40;
/// User data to the slave; answered with an acknowledgement.
pub const SND_UD: u8 = 0x53;
/// A request for class 2 data; answered with `RSP_UD`.
pub const REQ_UD2: u8 = 0x5b;
/// The slave's data, in a long frame.
pub const RSP_UD: u8 = 0x08;
/// The frame count bit a master toggles between calls.
pub const FCB: u8 = 0x20;

/// Every slave answers; for one slave on the line.
pub const BROADCAST_REPLY: u8 = 0xfe;
/// Every slave takes it; none answers.
pub const BROADCAST: u8 = 0xff;

/// One frame on the line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Frame {
    Ack,
    Short {
        control: u8,
        address: u8,
    },
    Long {
        control: u8,
        address: u8,
        /// The control information: what the user data is.
        ci: u8,
        data: Vec<u8>,
    },
}

impl Frame {
    /// The bytes on the line.
    ///
    /// # Errors
    /// A long frame with more than [`MAX_USER_DATA`] bytes of data.
    pub fn encode(&self) -> Result<Vec<u8>> {
        Ok(match self {
            Self::Ack => vec![ACK],
            Self::Short { control, address } => {
                vec![
                    SHORT,
                    *control,
                    *address,
                    control.wrapping_add(*address),
                    STOP,
                ]
            }
            Self::Long {
                control,
                address,
                ci,
                data,
            } => {
                // The length byte counts control, address, control
                // information and the data.
                let Some(length) = data
                    .len()
                    .checked_add(3)
                    .and_then(|counted| u8::try_from(counted).ok())
                else {
                    return Err(protocol_error(format!(
                        "{} bytes of user data is over a long frame's {MAX_USER_DATA}",
                        data.len()
                    )));
                };
                let sum = checksum(&[*control, *address, *ci]).wrapping_add(checksum(data));
                let mut out = vec![LONG, length, length, LONG, *control, *address, *ci];
                out.extend_from_slice(data);
                out.extend_from_slice(&[sum, STOP]);
                out
            }
        })
    }

    /// The frame `bytes` carry, whole.
    ///
    /// # Errors
    /// A start byte that is none of the three, a length that does not match,
    /// a checksum that does not add up, or a missing stop.
    pub fn decode(bytes: &[u8]) -> Result<Self> {
        match bytes {
            [ACK] => Ok(Self::Ack),
            [SHORT, control, address, sum, STOP] => {
                if control.wrapping_add(*address) != *sum {
                    return Err(protocol_error(
                        "a short frame whose checksum does not add up",
                    ));
                }
                Ok(Self::Short {
                    control: *control,
                    address: *address,
                })
            }
            [LONG, length, again, LONG, body @ .., sum, STOP] => {
                let [control, address, ci, data @ ..] = body else {
                    return Err(protocol_error("a long frame whose length does not match"));
                };
                if length != again || usize::from(*length) != body.len() {
                    return Err(protocol_error("a long frame whose length does not match"));
                }
                if checksum(body) != *sum {
                    return Err(protocol_error(
                        "a long frame whose checksum does not add up",
                    ));
                }
                Ok(Self::Long {
                    control: *control,
                    address: *address,
                    ci: *ci,
                    data: data.to_vec(),
                })
            }
            _ => Err(protocol_error("bytes that are no M-Bus frame")),
        }
    }

    /// How long a long frame is whose length byte says `length`: its
    /// four-byte header, what the length counts, then the checksum and the
    /// stop.
    #[must_use]
    fn long(length: u8) -> usize {
        // A byte's worth and six: far from the top of a `usize`.
        usize::from(length).saturating_add(4 + 2)
    }

    /// How long the frame opening `read` is, once its first bytes say: one
    /// byte for an acknowledgement, five for a short frame, and a long
    /// frame's length once its second byte is read. The rule a serial line
    /// reads M-Bus by, since M-Bus delimits nothing (the serial technology's
    /// `Framing::Measured`).
    ///
    /// # Errors
    /// A first byte that opens no M-Bus frame.
    pub fn measure(read: &[u8]) -> Result<Option<usize>> {
        match read {
            [] | [LONG] => Ok(None),
            [ACK, ..] => Ok(Some(1)),
            [SHORT, ..] => Ok(Some(5)),
            [LONG, length, ..] => Ok(Some(Self::long(*length))),
            [other, ..] => Err(protocol_error(format!("{other:#04x} opens no M-Bus frame"))),
        }
    }
}

/// The arithmetic checksum: the sum modulo 256.
#[must_use]
pub fn checksum(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0u8, |sum, byte| sum.wrapping_add(*byte))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::assert_matches;

    #[test]
    fn every_frame_encodes_and_decodes_back() {
        let frames = [
            Frame::Ack,
            Frame::Short {
                control: REQ_UD2,
                address: 1,
            },
            Frame::Long {
                control: RSP_UD,
                address: 1,
                ci: 0x72,
                data: vec![1, 2, 3],
            },
            Frame::Long {
                control: SND_UD,
                address: BROADCAST,
                ci: 0x51,
                data: vec![],
            },
        ];
        for frame in frames {
            let bytes = frame.encode().expect("encode");
            assert_eq!(Frame::decode(&bytes).expect("decode"), frame, "{frame:?}");
        }
        let short = Frame::Short {
            control: SND_NKE,
            address: 5,
        };
        assert_eq!(
            short.encode().expect("encode"),
            [0x10, 0x40, 0x05, 0x45, 0x16]
        );
        let long = Frame::Long {
            control: 0x08,
            address: 0x01,
            ci: 0x72,
            data: vec![0x0d, 0x7f, 0x01, 0x41],
        };
        assert_eq!(
            long.encode().expect("encode"),
            [
                0x68, 0x07, 0x07, 0x68, 0x08, 0x01, 0x72, 0x0d, 0x7f, 0x01, 0x41, 0x49, 0x16
            ]
        );
    }

    #[test]
    fn a_frame_that_does_not_add_up_is_refused() {
        assert_matches!(
            Frame::decode(&[0x10, 0x40, 0x05, 0x46, 0x16]),
            Err(_),
            "checksum"
        );
        assert_matches!(
            Frame::decode(&[0x10, 0x40, 0x05, 0x45, 0x17]),
            Err(_),
            "stop"
        );
        assert_matches!(
            Frame::decode(&[0x68, 0x04, 0x03, 0x68, 8, 1, 0x72, 0x7b, 0x16]),
            Err(_)
        );
        assert_matches!(
            Frame::decode(&[0x68, 0x03, 0x03, 0x68, 8, 1, 0x72, 0x7c, 0x16]),
            Err(_)
        );
        assert_matches!(
            Frame::decode(&[0x68, 0x02, 0x02, 0x68, 8, 1, 0x09, 0x16]),
            Err(_),
            "short"
        );
        assert_matches!(Frame::decode(&[0x99]), Err(_), "no such start");
        assert_matches!(Frame::decode(&[]), Err(_), "nothing");
        let over = Frame::Long {
            control: SND_UD,
            address: 1,
            ci: 0x51,
            data: vec![0; 253],
        };
        assert_matches!(over.encode(), Err(_), "over a long frame");
    }

    #[test]
    fn the_start_byte_says_how_much_follows() {
        assert_eq!(Frame::measure(&[ACK]).expect("ack"), Some(1));
        assert_eq!(Frame::measure(&[SHORT]).expect("short"), Some(5));
        assert_eq!(Frame::measure(&[LONG]).expect("long"), None);
        assert_eq!(Frame::measure(&[LONG, 7]).expect("long"), Some(13));
        assert_eq!(Frame::measure(&[]).expect("nothing"), None);
        assert_matches!(Frame::measure(&[0x00]), Err(_));
        assert_eq!(checksum(&[0xff, 0x02]), 0x01, "modulo 256");
    }
}
