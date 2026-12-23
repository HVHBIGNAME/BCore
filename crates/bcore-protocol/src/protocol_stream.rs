//! Stream wrapper translating the shared 26.2 gameplay frame pipeline to protocol 777.

use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::time::Duration;

use bcore_core::varint::{decode_varint, VarIntError};

use crate::packet::write_packet;
use crate::protocol_26_3::{
    translate_inbound_play_packet_26_3_to_26_2, translate_outbound_play_packet_26_2_to_26_3,
};

/// Minimal socket operations used by the shared join/play loop.
pub trait GameStream: Read + Write {
    fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()>;
    fn set_write_timeout(&self, timeout: Option<Duration>) -> io::Result<()>;
}

impl GameStream for TcpStream {
    fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        TcpStream::set_read_timeout(self, timeout)
    }

    fn set_write_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        TcpStream::set_write_timeout(self, timeout)
    }
}

/// A TcpStream that presents protocol 26.2 frames to shared gameplay code while
/// reading/writing protocol 777 frames on the wire.
pub struct Stream26_3<'a> {
    inner: &'a mut TcpStream,
    pending: Vec<u8>,
    output: Vec<u8>,
    output_at: usize,
}

impl<'a> Stream26_3<'a> {
    pub fn new(inner: &'a mut TcpStream) -> Self {
        Self {
            inner,
            pending: Vec::new(),
            output: Vec::new(),
            output_at: 0,
        }
    }

    fn invalid(message: &'static str) -> io::Error {
        io::Error::new(io::ErrorKind::InvalidData, message)
    }

    fn drain_pending_frames(&mut self) -> io::Result<()> {
        let mut consumed = 0usize;
        let mut frames = Vec::new();
        loop {
            let pending = &self.pending[consumed..];
            let (length, prefix) = match decode_varint(pending) {
                Ok(value) => value,
                Err(VarIntError::Eof) => break,
                Err(_) => return Err(Self::invalid("invalid inbound frame length")),
            };
            if !(1..=8 * 1024 * 1024).contains(&length) {
                return Err(Self::invalid("inbound frame length out of range"));
            }
            let end = prefix + length as usize;
            if pending.len() < end {
                break;
            }
            let body = &pending[prefix..end];
            let (id, used) =
                decode_varint(body).map_err(|_| Self::invalid("invalid inbound packet id"))?;
            let payload = &body[used..];
            if let Some((old_id, old_payload)) =
                translate_inbound_play_packet_26_3_to_26_2(id, payload)
            {
                let mut frame = Vec::new();
                write_packet(&mut frame, old_id, &old_payload);
                frames.extend_from_slice(&frame);
            } else {
                let mut frame = Vec::new();
                write_packet(&mut frame, 0x7f, &[]);
                frames.extend_from_slice(&frame);
            }
            consumed += end;
        }
        if consumed != 0 {
            self.pending.drain(..consumed);
            if self.output_at == self.output.len() {
                self.output.clear();
                self.output_at = 0;
            }
            self.output.extend_from_slice(&frames);
        }
        Ok(())
    }
}

impl Read for Stream26_3<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            if self.output_at < self.output.len() {
                let count = (self.output.len() - self.output_at).min(buf.len());
                buf[..count].copy_from_slice(&self.output[self.output_at..self.output_at + count]);
                self.output_at += count;
                if self.output_at == self.output.len() {
                    self.output.clear();
                    self.output_at = 0;
                }
                return Ok(count);
            }
            self.drain_pending_frames()?;
            if self.output_at < self.output.len() {
                continue;
            }
            let mut temp = [0u8; 16 * 1024];
            match self.inner.read(&mut temp) {
                Ok(0) => return Ok(0),
                Ok(read) => self.pending.extend_from_slice(&temp[..read]),
                Err(error) => return Err(error),
            }
        }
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
    fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        self.inner.set_read_timeout(timeout)
    }

    fn set_write_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        self.inner.set_write_timeout(timeout)
    }
}
