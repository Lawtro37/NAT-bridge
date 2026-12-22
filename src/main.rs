mod multiplexer;
mod protocal;
mod tunnels;

use std::time::Duration;

use argh::FromArgs;
use console::Term;
use peeroxide::{JoinOpts, SwarmConfig, discovery_key, spawn};
use tokio::sync::watch;
use tokio::task::JoinSet;
use tokio::time::timeout;

use multiplexer::run_multiplexer;
use protocal::{Handshake, client_handshake, host_handshake};

const VERSION_STR: &str = env!("CARGO_PKG_VERSION");

#[derive(FromArgs)]
/// nat-bridge <host|client> <bridge-id> [options]
struct Options {
    /// host or client
    #[argh(positional)]
    role: String,

    /// bridge id
    #[argh(positional)]
    bridge_id: String,

    /// protocol (TCP, UDP, or both) to use (default: TCP)
    #[argh(positional)]
    protocol: Option<String>,

    /// port to listen on (default: 8080)
    #[argh(option, short = 'p', default = "8080")]
    port: u16,

    /// verbose logging (default: false)
    #[argh(switch, short = 'v')]
    verbose: bool,

    /// debug logging (default: false)
    #[argh(switch, short = 'd')]
    debug: bool,
}

pub(crate) type BoxError = Box<dyn std::error::Error + Send + Sync>;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let console = Term::stdout();
    console.write_line(&format!("NAT bridge v{VERSION_STR}"))?;

    let opts: Options = argh::from_env();
    let protocol = match Handshake::parse_protocol(opts.protocol.as_deref()) {
        Ok(protocol) => protocol,
        Err(message) => {
            console.write_line(message)?;
            return Ok(());
        }
    };
    let topic = discovery_key(opts.bridge_id.as_bytes());

    if opts.role != "host" && opts.role != "client" {
        console.write_line("Invalid role. Use 'host' or 'client'.")?;
        return Ok(());
    }

    let config = SwarmConfig::with_public_bootstrap();
    let (swarm_task, handle, mut conn_rx) = spawn(config).await?;

    handle.join(topic, JoinOpts::default()).await?;
    console.write_line(&format!(
        "Joined as {} with bridge ID `{}` {} port {} on {}",
        opts.role,
        opts.bridge_id,
        if opts.role == "host" {
            "exposing"
        } else {
            "listening on"
        },
        opts.port,
        if protocol.contains(Handshake::TCP) && protocol.contains(Handshake::UDP) {
            "both TCP and UDP"
        } else if protocol.contains(Handshake::TCP) {
            "TCP"
        } else {
            "UDP"
        }
    ))?;
    if opts.role == "host" {
        if protocol.contains(Handshake::TCP) {
            console.write_line(&format!(
                "Exposing local TCP service 127.0.0.1:{}",
                opts.port
            ))?;
        }
        if protocol.contains(Handshake::UDP) {
            console.write_line(&format!(
                "Exposing local UDP service 127.0.0.1:{}",
                opts.port
            ))?;
        }
    }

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
                let port = opts.port;
                let protocol = protocol;
                let verbose = opts.verbose;
                let debug = opts.debug;
                let mut task_shutdown = shutdown_rx.clone();

                active_conns.spawn(async move {
                    let peer_key = conn
                        .remote_public_key()
                        .iter()
                        .map(|byte| format!("{byte:02x}"))
                        .collect::<String>();
                    if debug {
                        let _ = task_console.write_line(&format!(
                            "New connection from peer: {} (initiator: {})",
                            peer_key,
                            conn.peer.stream.is_initiator()
                        ));
                    } else if verbose {
                        let _ = task_console.write_line(&format!(
                            "New connection from peer: {}",
                            peer_key
                        ));
                    }

                    tokio::select! {
                        _ = task_shutdown.changed() => {
                            let _ = task_console.write_line("Stopping connection task...");
                        }
                        _ = async {
                            let handshake = if role == "client" {
                                client_handshake(&task_console, &mut conn, protocol, debug).await
                            } else {
                                host_handshake(&task_console, &mut conn, protocol, debug).await
                            };

                            match handshake {
                                Ok(remote_flags) => {
                                    if let Err(error) = run_multiplexer(
                                        &task_console,
                                        conn,
                                        &role,
                                        port,
                                        remote_flags,
                                        verbose,
                                        debug,
                                    ).await {
                                        let _ = task_console.write_line(&format!("Multiplexer stopped: {error}"));
                                    }
                                }
                                Err(error) => {
                                    let _ = task_console.write_line(&format!("Handshake failed: {error}"));
                                    let _ = conn.peer.stream.shutdown().await;
                                }
                            }
                        } => {}
                    }
                });
            }
            Some(_) = active_conns.join_next(), if !active_conns.is_empty() => {}
        }
    }

    // Give active connections up to two seconds to shut down cleanly.
    let _ = timeout(Duration::from_secs(2), async {
        while active_conns.join_next().await.is_some() {}
    })
    .await;

    drop(handle);
    swarm_task.abort();
    let _ = swarm_task.await;
    console.write_line("Closed cleanly.")?;
    Ok(())
}
