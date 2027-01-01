//! Stream wrapper translating the shared 26.2 gameplay frame pipeline to protocol 777.

use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::time::Duration;

use bcore_core::varint::decode_varint;

use crate::blocks::{packets, GameAction};
use crate::packet::{read_varint, write_packet, PacketError};
use crate::protocol::{Packet, ProtocolVersion};
use crate::protocol_26_3::{
    decode_accept_teleportation, translate_inbound_play_packet_26_3_to_26_2,
    translate_outbound_play_packet_26_2_to_26_3,
};
use crate::world::Movement;

/// Minimal socket operations used by the shared join/play loop.
pub trait GameStream: Read + Write {
    const VERSION: ProtocolVersion;
    fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()>;
    fn set_write_timeout(&self, timeout: Option<Duration>) -> io::Result<()>;
}

impl GameStream for TcpStream {
    const VERSION: ProtocolVersion = ProtocolVersion::V26_2;
    fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        TcpStream::set_read_timeout(self, timeout)
    }

    fn set_write_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        TcpStream::set_write_timeout(self, timeout)
    }
}

pub(crate) enum PlayInput {
    Action(GameAction),
    Common(i32, Vec<u8>),
    Unsupported,
}

/// Decode after the incremental frame reader. An action with version-specific
/// semantics must reach the tick without passing through a lossy legacy frame.
pub(crate) fn decode_input(
    version: ProtocolVersion,
    id: i32,
    payload: Vec<u8>,
) -> Result<PlayInput, PacketError> {
    for packet in [
        Packet::PlayPlayerAction,
        Packet::PlaySetCreativeModeSlot,
        Packet::PlayContainerClick,
    ] {
        if id == packet.id(version) {
            let common = packet.id(ProtocolVersion::V26_2);
            let action = packets::parse_for(version, common, &payload)?
                .ok_or(PacketError::Malformed("missing player action"))?;
            return Ok(PlayInput::Action(action.into()));
        }
    }
    if id == Packet::PlayAcceptTeleportation.id(version) {
        let confirm = match version {
            ProtocolVersion::V26_2 => {
                let mut bytes = payload.as_slice();
                let id = read_varint(&mut bytes)?;
                if !bytes.is_empty() {
                    return Err(PacketError::Malformed("trailing teleport confirmation"));
                }
                GameAction::Confirm(id, None)
            }
            ProtocolVersion::V26_3 => {
                let accepted = decode_accept_teleportation(&payload)?;
                GameAction::Confirm(
                    accepted.teleport_id,
                    Some(Movement {
                        position: Some([accepted.x, accepted.y, accepted.z]),
                        rotation: Some([accepted.yaw, accepted.pitch]),
                        flags: 0,
                    }),
                )
            }
        };
        return Ok(PlayInput::Action(confirm));
    }
    let (id, data) = match version {
        ProtocolVersion::V26_2 => (id, payload),
        ProtocolVersion::V26_3 => match translate_inbound_play_packet_26_3_to_26_2(id, &payload) {
            Some(pair) => pair,
            None => return Ok(PlayInput::Unsupported),
        },
    };
    if id == crate::world::SB_PLAYER_LOADED {
        if !data.is_empty() {
            return Err(PacketError::Malformed(
                "player-loaded payload must be empty",
            ));
        }
        return Ok(PlayInput::Action(GameAction::Loaded));
    }
    if let Some(movement) = Movement::decode(id, &data)? {
        return Ok(PlayInput::Action(GameAction::Move(movement)));
    }
    if let Some(packet) = packets::parse(id, &data)? {
        return Ok(PlayInput::Action(packet.into()));
    }
    Ok(PlayInput::Common(id, data))
}

/// Read wire bytes directly into the shared incremental frame reader. Only
/// outbound writes contain batches of complete frames with common gameplay IDs.
pub struct Stream26_3<'a> {
    inner: &'a mut TcpStream,
}

impl<'a> Stream26_3<'a> {
    pub fn new(inner: &'a mut TcpStream) -> Self {
        Self { inner }
    }

    fn invalid(message: &'static str) -> io::Error {
        io::Error::new(io::ErrorKind::InvalidData, message)
    }
}

impl Read for Stream26_3<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.inner.read(buf)
    }
}

impl Write for Stream26_3<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let mut at = 0usize;
        let mut translated = Vec::new();
        while at < buf.len() {
            let (length, prefix) = decode_varint(&buf[at..])
                .map_err(|_| Self::invalid("invalid outbound frame length"))?;
            if !(1..=8 * 1024 * 1024).contains(&length) {
                return Err(Self::invalid("outbound frame length out of range"));
            }
            let end = at + prefix + length as usize;
            if end > buf.len() {
                return Err(Self::invalid("partial outbound frame write"));
            }
            let body = &buf[at + prefix..end];
            let (id, used) =
                decode_varint(body).map_err(|_| Self::invalid("invalid outbound packet id"))?;
            let payload = &body[used..];
            if let Some((new_id, new_payload)) =
                translate_outbound_play_packet_26_2_to_26_3(id, payload)
            {
                write_packet(&mut translated, new_id, &new_payload);
            } else {
                eprintln!("[BCore] dropping unmapped 26.2 play frame id {id}");
            }
            at = end;
        }
        self.inner.write_all(&translated)?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

impl GameStream for Stream26_3<'_> {
    const VERSION: ProtocolVersion = ProtocolVersion::V26_3;
    fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        self.inner.set_read_timeout(timeout)
    }

    fn set_write_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        self.inner.set_write_timeout(timeout)
    }
}
