use console::Term;
use peeroxide::SwarmConnection;

use crate::BoxError;
use crate::protocal::Handshake;

pub(crate) async fn run_multiplexer(
	console: &Term,
	conn: SwarmConnection,
	role: &str,
	port: u16,
	remote_flags: Handshake,
) -> Result<(), BoxError> {
	use tokio::io::{AsyncReadExt, AsyncWriteExt};
	use tokio_util::compat::{FuturesAsyncReadCompatExt, TokioAsyncReadCompatExt};

	console.write_line(&format!(
		"Handshake successful ({:?}). Starting yamux multiplexer...",
		remote_flags
	))?;

	// Bridge peeroxide's message-based stream into a continuous async stream.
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
				Ok(n) => {
					if peer_tx.write(&buf[..n]).await.is_err() {
						break;
					}
				}
			}
		}
	});

	let mode = if role == "client" {
		yamux::Mode::Client
	} else {
		yamux::Mode::Server
	};
	let mut mux_conn = yamux::Connection::new(mux_io.compat(), yamux::Config::default(), mode);

	let result: Result<(), BoxError> = if role == "client" {
		let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await?;
		console.write_line(&format!("Forwarding 127.0.0.1:{} -> remote host", port))?;

		let (open_tx, mut open_rx) =
			tokio::sync::mpsc::channel::<tokio::sync::oneshot::Sender<yamux::Stream>>(32);

		let mut mux_driver = tokio::spawn(async move {
			let mut pending_reply: Option<tokio::sync::oneshot::Sender<yamux::Stream>> = None;
			std::future::poll_fn(|cx| {
				while let std::task::Poll::Ready(Some(Ok(_))) = mux_conn.poll_next_inbound(cx) {}

				if pending_reply.is_none() {
					if let std::task::Poll::Ready(Some(reply)) = open_rx.poll_recv(cx) {
						pending_reply = Some(reply);
					}
				}

				if let Some(reply) = pending_reply.take() {
					match mux_conn.poll_new_outbound(cx) {
						std::task::Poll::Ready(Ok(stream)) => {
							let _ = reply.send(stream);
						}
						std::task::Poll::Ready(Err(_)) => return std::task::Poll::Ready(()),
						std::task::Poll::Pending => {
							pending_reply = Some(reply);
						}
					}
				}
				std::task::Poll::Pending
			})
			.await;
		});

		loop {
			tokio::select! {
				_ = &mut mux_driver => break,
				accept_res = listener.accept() => {
					let (mut local_tcp, _) = accept_res?;
					let open_tx = open_tx.clone();
					tokio::spawn(async move {
						let (reply_tx, reply_rx) = tokio::sync::oneshot::channel();
						if open_tx.send(reply_tx).await.is_err() {
							return;
						}
						if let Ok(mux_stream) = reply_rx.await {
							let mut compat_stream = mux_stream.compat();
							let _ = tokio::io::copy_bidirectional(&mut local_tcp, &mut compat_stream).await;
						}
					});
				}
			}
		}

		mux_driver.abort();
		Ok(())
	} else {
		console.write_line(&format!("Exposing local service 127.0.0.1:{}", port))?;
		while let Some(Ok(mux_stream)) =
			futures::future::poll_fn(|cx| mux_conn.poll_next_inbound(cx)).await
		{
			tokio::spawn(async move {
				if let Ok(mut local_service) =
					tokio::net::TcpStream::connect(("127.0.0.1", port)).await
				{
					let mut compat_stream = mux_stream.compat();
					let _ =
						tokio::io::copy_bidirectional(&mut local_service, &mut compat_stream).await;
				}
			});
		}
		Ok(())
	};

	rx_pump.abort();
	tx_pump.abort();
	result
}
