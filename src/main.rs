use std::time::Duration;

use argh::FromArgs;
use bitflags::bitflags;
use console::Term;
use peeroxide::{discovery_key, spawn, JoinOpts, SwarmConfig, SwarmConnection};
use tokio::time::timeout;
use tokio::sync::watch;
use tokio::task::JoinSet;


// Magic byte (low 4 bits magic, high 4 bits version)
const MAGIC_BITS: u8 = 0b00001101;
const VERSION: u8 = 0b00010000;
const MAGIC_BYTE: u8 = MAGIC_BITS | VERSION;

const SUPPORTED_VERSIONS: [u8; 1] = [VERSION];

bitflags! {
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct Handshake: u8 {
        const HOST = 0b001; // bit 1: is host (1 = host, 0 = client)
        const TCP  = 0b010; // bit 2: is TCP
        const UDP  = 0b100; // bit 3: is UDP
    }
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HandshakeStatus {
    Ok = 0x00,
    DuplicateHost = 0x01,
    ProtocolMismatch = 0x02,
}

#[derive(FromArgs)]
/// nat-bridge <host|client> <bridge-id> [options]
struct Options {
    /// host or client
    #[argh(positional)]
    role: String,

    /// bridge id
    #[argh(positional)]
    bridge_id: String,

    /// port to listen on (default: 8080)
    #[argh(option, short = 'p', default = "8080")]
    port: u16,
}

const DEBUG: bool = true;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let console = Term::stdout();
    console.write_line("NAT bridge")?;

    let opts: Options = argh::from_env();
    let topic = discovery_key(opts.bridge_id.as_bytes());

    if opts.role == "host" || opts.role == "client" {
        let config = SwarmConfig::with_public_bootstrap();
        let (swarm_task, handle, mut conn_rx) = spawn(config).await?;

        handle.join(topic, JoinOpts::default()).await?;
        console.write_line(&format!("Joined as {} with bridge ID `{}` {} port {}", opts.role, opts.bridge_id, if opts.role == "host" { "exposing" } else { "listening on" }, opts.port))?;

        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        let mut active_conns = JoinSet::new();

        loop {
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {
                    console.write_line("\nShutting down NAT bridge...")?;
                    let _ = shutdown_tx.send(true);
                    break;
                }

                maybe_conn = conn_rx.recv() => {
                    let Some(mut conn) = maybe_conn else {
                        break;
                    };

                    let task_console = console.clone();
                    let role = opts.role.clone();
                    let mut task_shutdown = shutdown_rx.clone();

                    active_conns.spawn(async move {
                        let _ = task_console.write_line(&format!(
                            "Connected to peer: {:?} (initiator: {})",
                            conn.remote_public_key(),
                            conn.peer.stream.is_initiator()
                        ));

                        tokio::select! {
                            _ = task_shutdown.changed() => {
                                let _ = conn.peer.stream.shutdown().await;
                            }
                            _ = async {
                                let res = if role == "client" {
                                    client_handshake(&task_console, &mut conn).await
                                } else {
                                    host_handshake(&task_console, &mut conn).await
                                };

                                match res {
                                    Ok(remote_flags) => {
                                        let _ = task_console.write_line(&format!(
                                            "Handshake successful ({:?}). Ready to communicate.",
                                            remote_flags
                                        ));
                                        // TODO: use `let (rx, tx) = conn.peer.stream.into_split();` for forwarding
                                        // Keep connection open until Ctrl+C triggers the outer select! branch
                                        std::future::pending::<()>().await;
                                    }
                                    Err(e) => {
                                        let _ = task_console.write_line(&format!("Handshake failed: {}", e));
                                    }
                                }

                                let _ = conn.peer.stream.shutdown().await;
                            } => {}
                        }
                    });
                }

                // Reap finished connection tasks so memory doesn't grow over time
                Some(_) = active_conns.join_next(), if !active_conns.is_empty() => {}
            }
        }

        // Wait up to 2 seconds for all active connections to send Noise shutdown frames
        let _ = timeout(Duration::from_secs(2), async {
            while active_conns.join_next().await.is_some() {}
        })
        .await;

        drop(handle);
        swarm_task.abort();
        let _ = swarm_task.await;
        console.write_line("Closed cleanly.")?;
    } else {
        console.write_line("Invalid role. Use 'host' or 'client'.")?;
    }

    Ok(())
}

type BoxError = Box<dyn std::error::Error + Send + Sync>;

async fn client_handshake(
    console: &Term,
    connection: &mut SwarmConnection,
) -> Result<Handshake, BoxError> {
    if DEBUG {
        console.write_line("Performing client handshake...")?;
    }

    let mut local_flags = Handshake::empty();
    local_flags.insert(Handshake::TCP);

    perform_handshake(console, connection, local_flags).await
}

async fn host_handshake(
    console: &Term,
    connection: &mut SwarmConnection,
) -> Result<Handshake, BoxError> {
    if DEBUG {
        console.write_line("Performing host handshake...")?;
    }

    let mut local_flags = Handshake::empty();
    local_flags.insert(Handshake::HOST);
    local_flags.insert(Handshake::TCP);

    perform_handshake(console, connection, local_flags).await
}

async fn perform_handshake(
    console: &Term,
    connection: &mut SwarmConnection,
    local_flags: Handshake,
) -> Result<Handshake, BoxError> {
    let stream = &mut connection.peer.stream;

    // 1. Send 2-byte header as a single encrypted Noise frame: [MAGIC_BYTE, flags]
    stream.write(&[MAGIC_BYTE, local_flags.bits()]).await?;

    // 2. Read peer's 2-byte header frame with a timeout
    let frame = timeout(Duration::from_secs(5), stream.read())
        .await
        .map_err(|_| "Handshake timed out")??
        .ok_or("Peer closed connection before handshake")?;

    if frame.len() < 2 {
        return Err(format!("Malformed handshake frame (len: {})", frame.len()).into());
    }

    // 3. Validate magic & version bits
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

    // 4. Parse bitflags
    let remote_flags = Handshake::from_bits(frame[1])
        .ok_or_else(|| format!("Unknown handshake flags: {:#04x}", frame[1]))?;

    if DEBUG {
        console.write_line(&format!("Received remote flags: {:?}", remote_flags))?;
    }

    let is_local_host = local_flags.contains(Handshake::HOST);
    let is_remote_host = remote_flags.contains(Handshake::HOST);

    // 5. Role and protocol negotiation
    if is_local_host {
        if is_remote_host {
            let _ = stream.write(&[HandshakeStatus::DuplicateHost as u8]).await;
            console.write_line(
                "HOST CONFLICT: Another host is already active on this bridge ID. Please use a different bridge ID.",
            )?;
            return Err("Duplicate host detected on bridge ID".into());
        }

        let proto_match = (local_flags.contains(Handshake::TCP) && remote_flags.contains(Handshake::TCP))
            || (local_flags.contains(Handshake::UDP) && remote_flags.contains(Handshake::UDP));

        if !proto_match {
            let _ = stream.write(&[HandshakeStatus::ProtocolMismatch as u8]).await;
            return Err("Client does not support a matching transport (TCP/UDP)".into());
        }

        // Approve client
        stream.write(&[HandshakeStatus::Ok as u8]).await?;
    } else {
        if !is_remote_host {
            return Err("Connected peer is a client, not a host".into());
        }

        // Wait for host's 1-byte status confirmation frame
        let status_frame = timeout(Duration::from_secs(5), stream.read())
            .await
            .map_err(|_| "Timed out waiting for host approval")??
            .ok_or("Host closed connection before sending approval")?;

        let status = *status_frame.first().ok_or("Empty status frame from host")?;

        match status {
            0x00 => {}
            0x01 => return Err("Host rejected connection: duplicate host on bridge ID".into()),
            0x02 => return Err("Host rejected connection: TCP/UDP protocol mismatch".into()),
            code => return Err(format!("Host rejected connection with unknown code {:#04x}", code).into()),
        }
    }

    Ok(remote_flags)
}