mod tcp;
mod udp;

use console::Term;
use tokio::sync::mpsc;
use tokio_util::compat::FuturesAsyncReadCompatExt;

use crate::BoxError;
use crate::multiplexer::MuxOpener;
use crate::protocal::Handshake;

const TCP_TAG: u8 = 1;
const UDP_TAG: u8 = 2;

pub(crate) async fn run_client(
    console: &Term,
    port: u16,
    remote_flags: Handshake,
    opener: MuxOpener,
    verbose: bool,
    debug: bool,
) -> Result<(), BoxError> {
    match (
        remote_flags.contains(Handshake::TCP),
        remote_flags.contains(Handshake::UDP),
    ) {
        (true, true) => {
            tokio::try_join!(
                tcp::run_client(console, port, opener.clone(), verbose, debug),
                udp::run_client(console, port, opener, verbose, debug),
            )?;
        }
        (true, false) => tcp::run_client(console, port, opener, verbose, debug).await?,
        (false, true) => udp::run_client(console, port, opener, verbose, debug).await?,
        (false, false) => return Err("Peer has no supported transport".into()),
    }
    Ok(())
}

pub(crate) async fn run_host(
    console: &Term,
    port: u16,
    remote_flags: Handshake,
    mut incoming: mpsc::UnboundedReceiver<yamux::Stream>,
    verbose: bool,
    debug: bool,
) -> Result<(), BoxError> {
    while let Some(stream) = incoming.recv().await {
        let console = console.clone();
        tokio::spawn(async move {
            if let Err(error) =
                dispatch_host_stream(stream, port, remote_flags, console.clone(), verbose, debug)
                    .await
            {
                let _ = console.write_line(&format!("Tunnel stream stopped: {error}"));
            }
        });
    }
    Ok(())
}

async fn dispatch_host_stream(
    stream: yamux::Stream,
    port: u16,
    remote_flags: Handshake,
    console: Term,
    verbose: bool,
    debug: bool,
) -> Result<(), BoxError> {
    use tokio::io::AsyncReadExt;

    let mut stream = stream.compat();
    let tag = stream.read_u8().await?;
    if debug {
        console.write_line(&format!("Tunnel stream selected transport tag {tag}"))?;
    }
    match tag {
        TCP_TAG if remote_flags.contains(Handshake::TCP) => {
            tcp::serve_host(stream, port, console, verbose, debug).await
        }
        UDP_TAG if remote_flags.contains(Handshake::UDP) => {
            udp::serve_host(stream, port, console, verbose, debug).await
        }
        tag => Err(format!("Unsupported tunnel type {tag}").into()),
    }
}
