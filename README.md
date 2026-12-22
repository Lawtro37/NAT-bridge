<a id="readme-top"></a>

[![Contributors][contributors-shield]][contributors-url]
[![Forks][forks-shield]][forks-url]
[![Stargazers][stars-shield]][stars-url]
[![Issues][issues-shield]][issues-url]
[![GPL-3.0 License][license-shield]][license-url]

<!-- LOGO -->
<br />
<div align="center">
  <a href="https://raw.githubusercontent.com/Lawtro37/NAT-bridge/refs/heads/dev/icons/NAT-bridge-icon-8.png">
    <img src="https://raw.githubusercontent.com/Lawtro37/NAT-bridge/refs/heads/dev/icons/NAT-bridge-icon-8.png" alt="Logo" width="250" height="250">
  </a>

  <h3 align="center">NAT-Bridge (Rust)</h3>

  <p align="center">
    Network through P2P with no port forwarding
    <br />
    <a href="https://github.com/Lawtro37/NAT-bridge/releases/tag/v0.1.0-rust"><strong>Download Executable »</strong></a>
    <br />
    <br />
    <a href="https://github.com/Lawtro37/NAT-bridge/issues/new?labels=bug&template=bug-report---.md">Report Bug</a>
    &middot;
    <a href="https://github.com/Lawtro37/NAT-bridge/issues/new?labels=enhancement&template=feature-request---.md">Request Feature</a>
  </p>
</div>

# Rust development branch
> [!WARNING]
> **Experimental Version.** This Rust implementation is under active development and may contain bugs, incomplete features, or breaking changes. Use it for testing, not for critical services; only expose services to peers you trust.

This branch contains the Rust implementation of NAT-Bridge. Its CLI and feature set differ from the legacy Node.js version documented in older branches.

<!-- TABLE OF CONTENTS -->
<details>
  <summary>Table of Contents</summary>
  <ol>
    <li>
      <a href="#about">About</a>
      <ul>
        <li><a href="#built-with">Built With</a></li>
      </ul>
    </li>
    <li>
      <a href="#getting-started">Getting Started</a>
      <ul>
        <li><a href="#prerequisites">Prerequisites</a></li>
        <li><a href="#build-and-run">Build and run</a></li>
        <li><a href="#build-a-release-executable">Build a release executable</a></li>
      </ul>
    </li>
    <li><a href="#usage">Usage</a></li>
    <li><a href="#roadmap">Roadmap</a></li>
    <li><a href="#contributing">Contributing</a></li>
    <li><a href="#support-the-project">Support The Project</a></li>
    <li><a href="#license">License</a></li>
  </ol>
</details>



<!-- ABOUT -->
## About

A command-line tool for forwarding local TCP and UDP services over a peer-to-peer network. A host shares a local service under a bridge ID; a client using that ID listens locally and forwards connections or datagrams to the host. This can allow access across NAT without manually configuring port forwarding, depending on network conditions.

Use Cases:
* Share a game server with a friend.
* Let a tester reach a local development service.
* Access a service on another trusted device without configuring router port forwarding.

Both sides must use the same bridge ID and select at least one common transport. The host and client use the same port number: the host connects to its local service on that port, while the client listens on loopback at that port.

<p align="right">(<a href="#readme-top">back to top</a>)</p>



### Built With


* [Rust](https://www.rust-lang.org/)
* [Tokio](https://tokio.rs/)
* [peeroxide](https://crates.io/crates/peeroxide)
* [yamux](https://crates.io/crates/yamux)

<p align="right">(<a href="#readme-top">back to top</a>)</p>


<!-- GETTING STARTED -->
## Getting Started

### Prerequisites
* Rust 1.85 or newer (the project uses the Rust 2024 edition)
* Cargo, installed with Rust via [rustup](https://rustup.rs/)

### Build and run
From the repository directory, run a host or client with Cargo:

```bash
cargo run -- host <bridge-id> [tcp|udp|both] --port <port>
cargo run -- client <bridge-id> [tcp|udp|both] --port <port>
```

For example, to share a TCP service listening on port `3000`, run this on the service machine:

```bash
cargo run -- host my-web-service tcp -p 3000
```

Then run this on the client machine:

```bash
cargo run -- client my-web-service tcp -p 3000
```

Connect to `127.0.0.1:3000` on the client machine. Use `udp` for UDP or `both` for both transports. If omitted, the protocol defaults to TCP. The host and client must use the same bridge ID, a common protocol, and the same port.

<p align="right">(<a href="#readme-top">back to top</a>)</p>

### Build a release executable
Create an optimized executable with:

```bash
cargo build --release
```

The executable is written under `target/release/` (`NAT-bridge.exe` on Windows). Build separately for each target platform unless you configure a Rust cross-compilation target.

<!-- USAGE EXAMPLES -->
## Usage
The host forwards traffic to a service at `127.0.0.1:<port>`. The client listens at `127.0.0.1:<port>`. A bridge ID identifies a rendezvous group; do not treat it as an access-control secret. Only share it with peers you trust.

```bash
cargo run -- <host|client> <bridge-id> [tcp|udp|both] [options]
```
### Options

| Argument/option | Description | Default |
|---|---|---|
| `<role>` | `host` exposes a service; `client` listens locally | Required |
| `<bridge-id>` | Rendezvous ID shared by host and client | Required |
| `[protocol]` | `tcp`, `udp`, or `both` | `tcp` |
| `-p`, `--port <port>` | Host service and client listener port | `8080` |
| `-v`, `--verbose` | Log transfer totals when streams close | Off |
| `-d`, `--debug` | Log handshake, stream lifecycle, and per-datagram details | Off |
| `--help` | Display CLI help | — |

#### Examples

##### Web Server Access
```bash
# Host: Share your local web server (localhost:3000) 
cargo run -- host webserver tcp -p 3000 -v

# Client: Access the remote web server on your local port 3000
cargo run -- client webserver tcp -p 3000
# Now visit http://localhost:3000 to access the remote server
```

##### Game Server (TCP and UDP)
```bash
# Host: Expose a Minecraft service using TCP and UDP
cargo run -- host minecraft both -p 25565

# Client: Connect to the game server
cargo run -- client minecraft both -p 25565
# Connect your Minecraft client to localhost:25565
```

##### Database Tunneling
```bash
# Host: Share PostgreSQL on port 5432
cargo run -- host database tcp -p 5432

# Client: Connect to database through tunnel
cargo run -- client database tcp -p 5432
# Connect your database client to localhost:5432
```

##### Home Media Server
```bash
# Host: Share Plex/Jellyfin server on port 32400
cargo run -- host mediaserver tcp -p 32400

# Client: Access media server remotely
cargo run -- client mediaserver tcp -p 32400
```

<p align="right">(<a href="#readme-top">back to top</a>)</p>

<!-- ROADMAP -->
## Roadmap

- [x] Port the core TCP/UDP tunnel to Rust
- [x] Split CLI, handshake, multiplexer, and tunnel handling into modules
- [ ] Improve graceful shutdown and disconnect handling
- [ ] Add end-to-end integration tests for TCP and UDP forwarding

See the [open issues](https://github.com/Lawtro37/NAT-bridge/issues) for a full list of proposed features (and known issues).

<p align="right">(<a href="#readme-top">back to top</a>)</p>

<!-- CONTRIBUTING -->
## Contributing

Feel free to fork, file issues, and submit pull requests! Any contributions that help make NAT-bridge more robust, secure, or user-friendly are welcome.

### Top contributors:

<a href="https://github.com/Lawtro37/NAT-bridge/graphs/contributors">
  <img src="https://contrib.rocks/image?repo=Lawtro37/NAT-bridge" alt="contrib.rocks image" />
</a>

<p align="right">(<a href="#readme-top">back to top</a>)</p>

<!--STARS -->
## Support The Project!
by leaving a star

<a href="https://www.star-history.com/?repos=Lawtro37%2FNAT-bridge&type=date&legend=top-left">
 <picture>
   <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/chart?repos=Lawtro37/NAT-bridge&type=date&theme=dark&legend=top-left&sealed_token=qsBKh3kiyA0ijTai7eeGSuzwJmT0CZdZCzwILsaikwuhoi4oG-dA4Y06wXACvRnmMG9wVepuKpESfmJlMYxQgJZ5BfSijl_77BXxQdoMrRYNL7yFrqco9Q" />
   <source media="(prefers-color-scheme: light)" srcset="https://api.star-history.com/chart?repos=Lawtro37/NAT-bridge&type=date&legend=top-left&sealed_token=qsBKh3kiyA0ijTai7eeGSuzwJmT0CZdZCzwILsaikwuhoi4oG-dA4Y06wXACvRnmMG9wVepuKpESfmJlMYxQgJZ5BfSijl_77BXxQdoMrRYNL7yFrqco9Q" />
   <img alt="Star History Chart" src="https://api.star-history.com/chart?repos=Lawtro37/NAT-bridge&type=date&legend=top-left&sealed_token=qsBKh3kiyA0ijTai7eeGSuzwJmT0CZdZCzwILsaikwuhoi4oG-dA4Y06wXACvRnmMG9wVepuKpESfmJlMYxQgJZ5BfSijl_77BXxQdoMrRYNL7yFrqco9Q" />
 </picture>
</a>

<p align="right">(<a href="#readme-top">back to top</a>)</p>

<!-- LICENSE -->
## License

Distributed under the **GPL-3.0** License. See the [`LICENSE`](https://github.com/Lawtro37/NAT-bridge/blob/main/LICENSE) file for more information.

<p align="right">(<a href="#readme-top">back to top</a>)</p>

##### Made by Lawtro

<!-- MARKDOWN LINKS & IMAGES -->
<!-- https://www.markdownguide.org/basic-syntax/#reference-style-links -->
[contributors-shield]: https://img.shields.io/github/contributors/Lawtro37/NAT-bridge.svg?style=for-the-badge
[contributors-url]: https://github.com/Lawtro37/NAT-bridge/graphs/contributors
[forks-shield]: https://img.shields.io/github/forks/Lawtro37/NAT-bridge.svg?style=for-the-badge
[forks-url]: https://github.com/Lawtro37/NAT-bridge/network/members
[stars-shield]: https://img.shields.io/github/stars/Lawtro37/NAT-bridge.svg?style=for-the-badge
[stars-url]: https://github.com/Lawtro37/NAT-bridge/stargazers
[issues-shield]: https://img.shields.io/github/issues/Lawtro37/NAT-bridge.svg?style=for-the-badge
[issues-url]: https://github.com/Lawtro37/NAT-bridge/issues
[license-shield]: https://img.shields.io/github/license/Lawtro37/NAT-bridge.svg?style=for-the-badge
[license-url]: https://github.com/Lawtro37/NAT-bridge/blob/main/LICENSE
[linkedin-shield]: https://img.shields.io/badge/-LinkedIn-black.svg?style=for-the-badge&logo=linkedin&colorB=555
