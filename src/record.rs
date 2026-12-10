//! The variable data records of EN 13757-3: how a Stream rides in a meter's
//! telegrams, and the control information that says it does.
//!
//! A meter's user data is records, each a data information field, a value
//! information field and the data. A Stream is carried as variable-length
//! records — DIF `0D`, a manufacturer-specific VIF, then one byte of length
//! and that many bytes — at most 191 bytes each, the most the length byte
//! names as text. A telegram holds as many records as fit its room; when
//! more follow in the next telegram, the special DIF `1F` closes this one.
//! Wired and wireless M-Bus share all of this; only the frame around it
//! differs.

use transport::error::{Result, protocol_error};

/// DIF: the data is variable length, its length in the byte after the VIF.
const VARIABLE_LENGTH: u8 = 0x0d;
/// VIF: the data is manufacturer specific; a Stream is.
const MANUFACTURER_SPECIFIC: u8 = 0x7f;
/// DIF: more records follow in the next telegram.
pub const MORE_FOLLOW: u8 = 0x1f;
/// The most one record holds: the largest length byte that means bytes.
const MAX_RECORD: usize = 0xbf;
/// A record's DIF, VIF and length byte.
const RECORD_OVERHEAD: usize = 3;

/// Control information: data sent by the master to the meter, no header.
pub const CI_DATA_SEND: u8 = 0x51;
/// Control information: variable data with the twelve-byte long header.
pub const CI_VARIABLE_LONG: u8 = 0x72;
/// Control information: variable data with the four-byte short header.
pub const CI_VARIABLE_SHORT: u8 = 0x7a;

/// The least room a telegram needs: one record of one byte, and the
/// marker that more follow.
const MIN_ROOM: usize = RECORD_OVERHEAD + 2;

/// `payload` as telegram bodies of at most `room` bytes each, every one
/// but the last closing with [`MORE_FOLLOW`]. An empty payload is one
/// record of no bytes.
///
/// # Errors
/// Room under [`MIN_ROOM`].
pub fn pack(payload: &[u8], room: usize) -> Result<Vec<Vec<u8>>> {
    if room < MIN_ROOM {
        return Err(protocol_error(format!(
            "{room} bytes of room holds no record"
        )));
    }
    // Room for a record's header and the closing marker, checked above.
    let record = MAX_RECORD.min(room.saturating_sub(RECORD_OVERHEAD + 1));
    let chunks: Vec<&[u8]> = if payload.is_empty() {
        vec![&[]]
    } else {
        payload.chunks(record).collect()
    };
    // A body holds at most `room` bytes, and never more than every record
    // and the marker.
    let most = room.min(
        chunks
            .len()
            .saturating_mul(RECORD_OVERHEAD)
            .saturating_add(payload.len())
            .saturating_add(1),
    );
    let mut bodies = Vec::with_capacity(chunks.len());
    let mut body = Vec::with_capacity(most);
    for chunk in chunks {
        // The record, then room for the marker that more follow.
        let needs = chunk.len().saturating_add(RECORD_OVERHEAD + 1);
        if body.len().saturating_add(needs) > room {
            body.push(MORE_FOLLOW);
            bodies.push(std::mem::replace(&mut body, Vec::with_capacity(most)));
        }
        let length = u8::try_from(chunk.len()).map_err(|error| {
            protocol_error(format!("a record longer than its length byte: {error}"))
        })?;
        body.extend_from_slice(&[VARIABLE_LENGTH, MANUFACTURER_SPECIFIC, length]);
        body.extend_from_slice(chunk);
    }
    bodies.push(body);
    Ok(bodies)
}

/// The bytes the records of one telegram body carry, appended to `bytes`,
/// and whether more follow in the next. On an error `bytes` is as it was.
///
/// # Errors
/// A record that is not variable length, a length byte that does not mean
/// bytes, a record cut short, or a "more follow" that is not last.
pub fn unpack(body: &[u8], bytes: &mut Vec<u8>) -> Result<bool> {
    let kept = bytes.len();
    let unpacked = unpacked(body, bytes);
    if unpacked.is_err() {
        bytes.truncate(kept);
    }
    unpacked
}

/// [`unpack`], leaving what it appended on an error.
fn unpacked(body: &[u8], bytes: &mut Vec<u8>) -> Result<bool> {
    // The records' bytes are fewer than the body's.
    bytes.reserve(body.len());
    let mut rest = body;
    while let Some((&dif, after)) = rest.split_first() {
        if dif == MORE_FOLLOW {
            if !after.is_empty() {
                return Err(protocol_error(
                    "records after the one that says more follow",
                ));
            }
            return Ok(true);
        }
        if dif != VARIABLE_LENGTH {
            return Err(protocol_error(format!(
                "a record of DIF {dif:#04x} is no Stream"
            )));
        }
        let [_vif, length, data @ ..] = after else {
            return Err(protocol_error("a record cut short before its length"));
        };
        let length = usize::from(*length);
        if length > MAX_RECORD {
            return Err(protocol_error("a length byte that does not mean bytes"));
        }
        let (chunk, remaining) = data
            .split_at_checked(length)
            .ok_or_else(|| protocol_error("a record cut short before its end"))?;
        bytes.extend_from_slice(chunk);
        rest = remaining;
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::assert_matches;

    /// What `body` unpacks to on its own.
    fn alone(body: &[u8]) -> Result<(Vec<u8>, bool)> {
        let mut bytes = Vec::new();
        unpack(body, &mut bytes).map(|more| (bytes, more))
    }

    #[test]
    fn a_stream_packs_into_records_and_unpacks_whole() {
        let payload: Vec<u8> = (0..600u32)
            .map(|n| u8::try_from(n % 256).unwrap_or(0))
            .collect();
        let bodies = pack(&payload, 252).expect("pack");
        assert_eq!(
            bodies.len(),
            3,
            "191 a record; the 27-byte fourth fits the third body"
        );
        assert!(
            bodies[..2]
                .iter()
                .all(|body| body.last() == Some(&MORE_FOLLOW))
        );
        assert_ne!(bodies[2].last(), Some(&MORE_FOLLOW));
        assert!(bodies.iter().all(|body| body.len() <= 252));
        let mut back = Vec::new();
        for (at, body) in bodies.iter().enumerate() {
            let more = unpack(body, &mut back).expect("unpack");
            assert_eq!(more, at < 2, "body {at}");
        }
        assert_eq!(back, payload);
    }

    #[test]
    fn an_empty_stream_is_one_empty_record_and_small_room_shrinks_the_record() {
        assert_eq!(pack(&[], 252).expect("pack"), vec![vec![0x0d, 0x7f, 0x00]]);
        assert_eq!(alone(&[0x0d, 0x7f, 0x00]).expect("unpack"), (vec![], false));
        let bodies = pack(&[1, 2, 3, 4, 5], 6).expect("tight");
        assert_eq!(bodies.len(), 3, "two bytes a record, one record a body");
        assert_eq!(bodies[0], [0x0d, 0x7f, 0x02, 1, 2, 0x1f]);
        assert_eq!(bodies[2], [0x0d, 0x7f, 0x01, 5]);
        assert_matches!(pack(&[], 4), Err(_), "no room for a record");
        let bodies = pack(&[7; 300], 400).expect("two records one body");
        assert_eq!(bodies.len(), 1);
        assert_eq!(alone(&bodies[0]).expect("unpack").0, [7; 300]);
    }

    #[test]
    fn records_that_are_no_stream_are_refused() {
        assert_matches!(alone(&[0x02, 0x13, 0x01, 0x00]), Err(_), "a numeric record");
        assert_matches!(alone(&[0x0d, 0x7f]), Err(_), "no length");
        assert_matches!(alone(&[0x0d, 0x7f, 0x05, 1, 2]), Err(_), "cut short");
        assert_matches!(
            alone(&[0x0d, 0x7f, 0xe4, 1, 2, 3, 4]),
            Err(_),
            "a binary number"
        );
        assert_matches!(
            alone(&[0x1f, 0x0d, 0x7f, 0x00]),
            Err(_),
            "more follow, then more"
        );
        assert_eq!(alone(&[]).expect("nothing"), (vec![], false));
        let mut bytes = vec![9];
        assert_matches!(unpack(&[0x0d, 0x7f, 0x01, 1, 0x02], &mut bytes), Err(_));
        assert_eq!(bytes, [9], "as it was before the record refused");
    }
}
