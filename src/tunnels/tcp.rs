use console::Term;
use tokio::io::copy_bidirectional;
use tokio_util::compat::{Compat, FuturesAsyncReadCompatExt};

use crate::BoxError;
use crate::multiplexer::MuxOpener;

use super::TCP_TAG;

pub(super) async fn run_client(
    console: &Term,
    port: u16,
    opener: MuxOpener,
    verbose: bool,
    debug: bool,
) -> Result<(), BoxError> {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await?;
    console.write_line(&format!("TCP forwarding 127.0.0.1:{port} -> remote host"))?;

    loop {
        let (mut local_tcp, peer_addr) = listener.accept().await?;
        let opener = opener.clone();
        let console = console.clone();
        tokio::spawn(async move {
            let Ok(mux_stream) = opener.open_stream().await else {
                if debug {
                    let _ = console.write_line(&format!(
                        "TCP stream to {peer_addr} could not open a yamux stream"
                    ));
                }
                return;
            };
            let mut stream = mux_stream.compat();
            if tokio::io::AsyncWriteExt::write_u8(&mut stream, TCP_TAG)
                .await
                .is_ok()
            {
                if debug {
                    let _ = console.write_line(&format!("TCP stream opened for {peer_addr}"));
                }
                match copy_bidirectional(&mut local_tcp, &mut stream).await {
                    Ok((to_remote, to_local)) if verbose => {
                        let _ = console.write_line(&format!(
                            "TCP stream {peer_addr} closed: {to_remote} bytes local→remote, {to_local} bytes remote→local"
                        ));
                    }
                    Err(error) if debug => {
                        let _ = console.write_line(&format!(
                            "TCP stream {peer_addr} ended with error: {error}"
                        ));
                    }
                    _ => {}
                }
            }
        });
    }
}

pub(super) async fn serve_host(
    mut stream: Compat<yamux::Stream>,
    port: u16,
    console: Term,
    verbose: bool,
    debug: bool,
) -> Result<(), BoxError> {
    let mut local_service = tokio::net::TcpStream::connect(("127.0.0.1", port)).await?;
    if debug {
        console.write_line(&format!("Accepted TCP tunnel to local service port {port}"))?;
    }
    match copy_bidirectional(&mut stream, &mut local_service).await {
        Ok((from_remote, from_service)) => {
            if verbose {
                console.write_line(&format!(
                    "TCP stream closed: {from_remote} bytes peer→service, {from_service} bytes service→peer"
                ))?;
            }
        }
        Err(error) => {
            if debug {
                console.write_line(&format!("TCP tunnel ended with error: {error}"))?;
            }
            return Err(error.into());
        }
    }
    Ok(())
}
