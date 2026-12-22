use std::io;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use console::Term;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::UdpSocket;
use tokio::sync::mpsc;
use tokio_util::compat::{Compat, FuturesAsyncReadCompatExt};

use crate::BoxError;
use crate::multiplexer::MuxOpener;

use super::UDP_TAG;

const MAX_DATAGRAM_SIZE: usize = u16::MAX as usize;

pub(super) async fn run_client(
    console: &Term,
    port: u16,
    opener: MuxOpener,
    verbose: bool,
    debug: bool,
) -> Result<(), BoxError> {
    let socket = Arc::new(UdpSocket::bind(("127.0.0.1", port)).await?);
    console.write_line(&format!("UDP forwarding 127.0.0.1:{port} -> remote host"))?;

    let mut associations =
        std::collections::HashMap::<SocketAddr, mpsc::UnboundedSender<Vec<u8>>>::new();
    let mut buffer = vec![0u8; MAX_DATAGRAM_SIZE];

    loop {
        let (size, peer) = socket.recv_from(&mut buffer).await?;
        let packet = buffer[..size].to_vec();
        if debug {
            console.write_line(&format!("UDP datagram received from {peer}: {size} bytes"))?;
        }

        if associations
            .get(&peer)
            .is_some_and(|sender| sender.send(packet.clone()).is_ok())
        {
            continue;
        }
        associations.remove(&peer);

        let mux_stream = opener.open_stream().await?;
        let mut stream = mux_stream.compat();
        stream.write_u8(UDP_TAG).await?;
        let (sender, receiver) = mpsc::unbounded_channel();
        let _ = sender.send(packet);
        associations.insert(peer, sender);
        let console = console.clone();
        tokio::spawn(run_client_association(
            stream,
            socket.clone(),
            peer,
            receiver,
            console,
            verbose,
            debug,
        ));
    }
}

async fn run_client_association(
    stream: Compat<yamux::Stream>,
    socket: Arc<UdpSocket>,
    peer: SocketAddr,
    mut packets: mpsc::UnboundedReceiver<Vec<u8>>,
    console: Term,
    verbose: bool,
    debug: bool,
) {
    let (mut reader, mut writer) = tokio::io::split(stream);
    let stats = Arc::new(TransferStats::default());
    let send_stats = stats.clone();
    let receive_stats = stats.clone();
    let send_console = console.clone();
    let receive_console = console.clone();

    let send_packets = async {
        while let Some(packet) = packets.recv().await {
            let size = packet.len();
            write_datagram(&mut writer, &packet).await?;
            send_stats.add_peer_to_remote(size);
            if debug {
                send_console.write_line(&format!(
                    "UDP stream {peer}: forwarded {size} bytes local→remote"
                ))?;
            }
        }
        writer.shutdown().await
    };

    let receive_packets = async {
        loop {
            let packet = read_datagram(&mut reader).await?;
            let size = packet.len();
            socket.send_to(&packet, peer).await?;
            receive_stats.add_remote_to_peer(size);
            if debug {
                receive_console.write_line(&format!(
                    "UDP stream {peer}: forwarded {size} bytes remote→local"
                ))?;
            }
        }
        #[allow(unreachable_code)]
        Ok::<(), io::Error>(())
    };

    let result = tokio::select! {
        result = send_packets => result,
        result = receive_packets => result,
    };
    log_stats(
        &console,
        "UDP",
        &format!("client association {peer}"),
        &stats,
        verbose,
        "local→remote",
        "remote→local",
    );
    if let Err(error) = result {
        if debug {
            let _ = console.write_line(&format!("UDP stream {peer} ended with error: {error}"));
        }
    }
}

pub(super) async fn serve_host(
    stream: Compat<yamux::Stream>,
    port: u16,
    console: Term,
    verbose: bool,
    debug: bool,
) -> Result<(), BoxError> {
    let socket = UdpSocket::bind(("127.0.0.1", 0)).await?;
    socket.connect(("127.0.0.1", port)).await?;
    let (mut reader, mut writer) = tokio::io::split(stream);
    let stats = Arc::new(TransferStats::default());
    let inbound_stats = stats.clone();
    let outbound_stats = stats.clone();
    let inbound_console = console.clone();
    let outbound_console = console.clone();

    let send_to_service = async {
        loop {
            let packet = read_datagram(&mut reader).await?;
            let size = packet.len();
            socket.send(&packet).await?;
            inbound_stats.add_peer_to_remote(size);
            if debug {
                inbound_console
                    .write_line(&format!("UDP stream: forwarded {size} bytes peer→service"))?;
            }
        }
        #[allow(unreachable_code)]
        Ok::<(), io::Error>(())
    };

    let send_to_peer = async {
        let mut buffer = vec![0u8; MAX_DATAGRAM_SIZE];
        loop {
            let size = socket.recv(&mut buffer).await?;
            write_datagram(&mut writer, &buffer[..size]).await?;
            outbound_stats.add_remote_to_peer(size);
            if debug {
                outbound_console
                    .write_line(&format!("UDP stream: forwarded {size} bytes service→peer"))?;
            }
        }
        #[allow(unreachable_code)]
        Ok::<(), io::Error>(())
    };

    let result = tokio::try_join!(send_to_service, send_to_peer);
    log_stats(
        &console,
        "UDP",
        "host association",
        &stats,
        verbose,
        "peer→service",
        "service→peer",
    );
    result?;
    Ok(())
}

#[derive(Default)]
struct TransferStats {
    peer_to_remote_packets: AtomicU64,
    peer_to_remote_bytes: AtomicU64,
    remote_to_peer_packets: AtomicU64,
    remote_to_peer_bytes: AtomicU64,
}

impl TransferStats {
    fn add_peer_to_remote(&self, bytes: usize) {
        self.peer_to_remote_packets.fetch_add(1, Ordering::Relaxed);
        self.peer_to_remote_bytes
            .fetch_add(bytes as u64, Ordering::Relaxed);
    }

    fn add_remote_to_peer(&self, bytes: usize) {
        self.remote_to_peer_packets.fetch_add(1, Ordering::Relaxed);
        self.remote_to_peer_bytes
            .fetch_add(bytes as u64, Ordering::Relaxed);
    }
}

fn log_stats(
    console: &Term,
    transport: &str,
    name: &str,
    stats: &TransferStats,
    verbose: bool,
    peer_to_remote_label: &str,
    remote_to_peer_label: &str,
) {
    if verbose {
        let _ = console.write_line(&format!(
            "{transport} {name} closed: {} packets/{} bytes {peer_to_remote_label}, {} packets/{} bytes {remote_to_peer_label}",
            stats.peer_to_remote_packets.load(Ordering::Relaxed),
            stats.peer_to_remote_bytes.load(Ordering::Relaxed),
            stats.remote_to_peer_packets.load(Ordering::Relaxed),
            stats.remote_to_peer_bytes.load(Ordering::Relaxed),
        ));
    }
}

async fn write_datagram<W>(writer: &mut W, packet: &[u8]) -> io::Result<()>
where
    W: AsyncWrite + Unpin,
{
    let size = u16::try_from(packet.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "UDP datagram too large"))?;
    writer.write_u16(size).await?;
    writer.write_all(packet).await
}

async fn read_datagram<R>(reader: &mut R) -> io::Result<Vec<u8>>
where
    R: AsyncRead + Unpin,
{
    let size = reader.read_u16().await? as usize;
    let mut packet = vec![0u8; size];
    reader.read_exact(&mut packet).await?;
    Ok(packet)
}

#[cfg(test)]
mod tests {
    use super::{read_datagram, write_datagram};

    #[tokio::test]
    async fn framed_datagrams_round_trip() {
        let (mut writer, mut reader) = tokio::io::duplex(128);
        let write_task = tokio::spawn(async move {
            write_datagram(&mut writer, b"").await.unwrap();
            write_datagram(&mut writer, b"udp payload").await.unwrap();
        });

        assert_eq!(read_datagram(&mut reader).await.unwrap(), b"");
        assert_eq!(read_datagram(&mut reader).await.unwrap(), b"udp payload");
        write_task.await.unwrap();
    }
}
