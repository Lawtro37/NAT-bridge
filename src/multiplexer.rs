use std::task::Poll;

use console::Term;
use peeroxide::SwarmConnection;
use tokio::sync::{mpsc, oneshot};
use tokio_util::compat::TokioAsyncReadCompatExt;

use crate::BoxError;
use crate::protocal::Handshake;

#[derive(Clone)]
pub(crate) struct MuxOpener {
    requests: mpsc::Sender<oneshot::Sender<yamux::Stream>>,
}

impl MuxOpener {
    pub(crate) async fn open_stream(&self) -> Result<yamux::Stream, BoxError> {
        let (reply_tx, reply_rx) = oneshot::channel();
        self.requests
            .send(reply_tx)
            .await
            .map_err(|_| "yamux driver has stopped")?;
        reply_rx
            .await
            .map_err(|_| "yamux stream open failed".into())
    }
}

pub(crate) async fn run_multiplexer(
    console: &Term,
    conn: SwarmConnection,
    role: &str,
    port: u16,
    remote_flags: Handshake,
    verbose: bool,
    debug: bool,
) -> Result<(), BoxError> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    if verbose {
        console.write_line(&format!(
            "Multiplexer started (role: {}, port: {}, remote_flags: {:?})",
            role, port, remote_flags
        ))?;
    }
    if debug {
        console.write_line(&format!("Handshake successful ({:?}).", remote_flags))?;
    }

    // Bridge the peeroxide stream into an async stream.
    let (mut peer_rx, mut peer_tx) = conn.peer.stream.into_split();
    let (mux_io, bridge_io) = tokio::io::duplex(256 * 1024);
    let (mut bridge_rx, mut bridge_tx) = tokio::io::split(bridge_io);

    let rx_pump = tokio::spawn(async move {
        while let Ok(Some(chunk)) = peer_rx.read().await {
            if bridge_tx.write_all(&chunk).await.is_err() {
                break;
            }
        }
    });
    let tx_pump = tokio::spawn(async move {
        let mut buf = vec![0u8; 32 * 1024];
        loop {
            match bridge_rx.read(&mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(n) if peer_tx.write(&buf[..n]).await.is_err() => break,
                Ok(_) => {}
            }
        }
    });

    let mode = if role == "client" {
        yamux::Mode::Client
    } else {
        yamux::Mode::Server
    };
    let mut mux_conn = yamux::Connection::new(mux_io.compat(), yamux::Config::default(), mode);
    let (open_tx, mut open_rx) = mpsc::channel::<oneshot::Sender<yamux::Stream>>(32);
    let (incoming_tx, incoming_rx) = mpsc::unbounded_channel::<yamux::Stream>();
    let opener = MuxOpener { requests: open_tx };
    let driver_console = console.clone();

    // Only one task drives yamux; tunnel tasks communicate through channels.
    let mut mux_driver = tokio::spawn(async move {
        let mut pending_reply: Option<oneshot::Sender<yamux::Stream>> = None;
        std::future::poll_fn(|cx| {
            loop {
                match mux_conn.poll_next_inbound(cx) {
                    Poll::Ready(Some(Ok(stream))) => {
                        if debug {
                            let _ = driver_console.write_line("yamux: inbound stream opened");
                        }
                        if incoming_tx.send(stream).is_err() {
                            return Poll::Ready(());
                        }
                    }
                    Poll::Ready(Some(Err(_))) | Poll::Ready(None) => return Poll::Ready(()),
                    Poll::Pending => break,
                }
            }

            if pending_reply.is_none() {
                if let Poll::Ready(Some(reply)) = open_rx.poll_recv(cx) {
                    pending_reply = Some(reply);
                }
            }

            if let Some(reply) = pending_reply.take() {
                match mux_conn.poll_new_outbound(cx) {
                    Poll::Ready(Ok(stream)) => {
                        if debug {
                            let _ = driver_console.write_line("yamux: outbound stream opened");
                        }
                        let _ = reply.send(stream);
                    }
                    Poll::Ready(Err(_)) => return Poll::Ready(()),
                    Poll::Pending => pending_reply = Some(reply),
                }
            }

            Poll::Pending
        })
        .await;
    });

    let tunnels = async {
        if role == "client" {
            crate::tunnels::run_client(console, port, remote_flags, opener, verbose, debug).await
        } else {
            crate::tunnels::run_host(console, port, remote_flags, incoming_rx, verbose, debug).await
        }
    };
    tokio::pin!(tunnels);
    let result: Result<(), BoxError> = tokio::select! {
        result = &mut tunnels => result,
        _ = &mut mux_driver => Err("yamux driver stopped".into()),
    };

    mux_driver.abort();
    rx_pump.abort();
    tx_pump.abort();
    result
}
