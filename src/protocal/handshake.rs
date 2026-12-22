use std::time::Duration;

use bitflags::bitflags;
use console::Term;
use peeroxide::SwarmConnection;
use tokio::time::timeout;

use crate::BoxError;

// Magic byte (low 4 bits magic, high 4 bits version)
const MAGIC_BITS: u8 = 0b00001101;

const VERSION: u8 = 0b00010000;
const MAGIC_BYTE: u8 = MAGIC_BITS | VERSION;
const SUPPORTED_VERSIONS: [u8; 1] = [VERSION];

bitflags! {
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(crate) struct Handshake: u8 {
        const HOST = 0b001; // bit 1: is host (1 = host, 0 = client)
        const TCP  = 0b010; // bit 2: is TCP
        const UDP  = 0b100; // bit 3: is UDP
    }
}

impl Handshake {
    pub(crate) fn parse_protocol(value: Option<&str>) -> Result<Self, &'static str> {
        match value.unwrap_or("tcp").trim().to_ascii_lowercase().as_str() {
            "tcp" => Ok(Self::TCP),
            "udp" => Ok(Self::UDP),
            "both" => Ok(Self::TCP | Self::UDP),
            _ => Err("Invalid protocol. Use tcp, udp, or both."),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Handshake;

    #[test]
    fn protocol_argument_defaults_to_tcp_and_accepts_supported_values() {
        assert_eq!(Handshake::parse_protocol(None), Ok(Handshake::TCP));
        assert_eq!(Handshake::parse_protocol(Some("TCP")), Ok(Handshake::TCP));
        assert_eq!(Handshake::parse_protocol(Some("udp")), Ok(Handshake::UDP));
        assert_eq!(
            Handshake::parse_protocol(Some("Both")),
            Ok(Handshake::TCP | Handshake::UDP)
        );
        assert!(Handshake::parse_protocol(Some("sctp")).is_err());
    }
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HandshakeStatus {
    Ok = 0x00,
    DuplicateHost = 0x01,
    ProtocolMismatch = 0x02,
}

pub(crate) async fn client_handshake(
    console: &Term,
    connection: &mut SwarmConnection,
    protocol: Handshake,
    debug: bool,
) -> Result<Handshake, BoxError> {
    if debug {
        console.write_line("Performing client handshake...")?;
    }

    let local_flags = protocol;
    perform_handshake(console, connection, local_flags, debug).await
}

pub(crate) async fn host_handshake(
    console: &Term,
    connection: &mut SwarmConnection,
    protocol: Handshake,
    debug: bool,
) -> Result<Handshake, BoxError> {
    if debug {
        console.write_line("Performing host handshake...")?;
    }

    let mut local_flags = Handshake::empty();
    local_flags.insert(Handshake::HOST);
    local_flags |= protocol;
    perform_handshake(console, connection, local_flags, debug).await
}

async fn perform_handshake(
    console: &Term,
    connection: &mut SwarmConnection,
    local_flags: Handshake,
    debug: bool,
) -> Result<Handshake, BoxError> {
    let stream = &mut connection.peer.stream;

    // Send the handshake header as one encrypted Noise frame: [magic byte, flags].
    stream.write(&[MAGIC_BYTE, local_flags.bits()]).await?;

    let frame = timeout(Duration::from_secs(5), stream.read())
        .await
        .map_err(|_| "Handshake timed out")??
        .ok_or("Peer closed connection before handshake")?;

    if frame.len() < 2 {
        return Err(format!("Malformed handshake frame (len: {})", frame.len()).into());
    }

    let peer_magic = frame[0] & 0b00001111;
    let peer_version = frame[0] & 0b11110000;
    if peer_magic != MAGIC_BITS || !SUPPORTED_VERSIONS.contains(&peer_version) {
        return Err(format!(
            "Invalid magic/version byte {:#04x} (magic: {:#04x}, version: {})",
            frame[0],
            peer_magic,
            peer_version >> 4
        )
        .into());
    }

    let remote_flags = Handshake::from_bits(frame[1])
        .ok_or_else(|| format!("Unknown handshake flags: {:#04x}", frame[1]))?;
    if debug {
        console.write_line(&format!("Received remote flags: {:?}", remote_flags))?;
    }

    let is_local_host = local_flags.contains(Handshake::HOST);
    let is_remote_host = remote_flags.contains(Handshake::HOST);

    if is_local_host {
        if is_remote_host {
            let _ = stream.write(&[HandshakeStatus::DuplicateHost as u8]).await;
            console.write_line(
				"HOST CONFLICT: Another host is already active on this bridge ID. Please use a different bridge ID.",
			)?;
            return Err("Duplicate host detected on bridge ID".into());
        }

        let proto_match = (local_flags.contains(Handshake::TCP)
            && remote_flags.contains(Handshake::TCP))
            || (local_flags.contains(Handshake::UDP) && remote_flags.contains(Handshake::UDP));
        if !proto_match {
            let _ = stream
                .write(&[HandshakeStatus::ProtocolMismatch as u8])
                .await;
            return Err("Client does not support a matching transport (TCP/UDP)".into());
        }

        stream.write(&[HandshakeStatus::Ok as u8]).await?;
    } else {
        if !is_remote_host {
            return Err("Connected peer is a client, not a host".into());
        }

        let status_frame = timeout(Duration::from_secs(5), stream.read())
            .await
            .map_err(|_| "Timed out waiting for host approval")??
            .ok_or("Host closed connection before sending approval")?;
        let status = *status_frame.first().ok_or("Empty status frame from host")?;

        match status {
            0x00 => {}
            0x01 => return Err("Host rejected connection: duplicate host on bridge ID".into()),
            0x02 => return Err("Host rejected connection: TCP/UDP protocol mismatch".into()),
            code => {
                return Err(
                    format!("Host rejected connection with unknown code {:#04x}", code).into(),
                );
            }
        }
    }

    // Both endpoints use only protocols selected by both sides.
    Ok(local_flags & remote_flags & (Handshake::TCP | Handshake::UDP))
}
