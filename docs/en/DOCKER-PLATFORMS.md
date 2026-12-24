# Docker installation — compatibility and qualification matrix

Documentation status as of 24 December 2026. The published Docker Engine release is [29.10.2](https://docs.docker.com/engine/release-notes/29/); Docker Desktop [4.103.0](https://docs.docker.com/desktop/release-notes/#41030), released December 15, includes this engine. These are verification targets, not qualified Swarm versions.

| Platform | Prerequisites to review | Swarm qualification |
|---|---|---|
| Linux Ubuntu | [Supported OS and package sources](https://docs.docker.com/engine/install/ubuntu/) for the actual OS and architecture; coherent engine, Compose and Buildx versions. | Not established for Engine 29.10.2. |
| Windows x86-64 | [Docker Desktop in Linux container mode](https://docs.docker.com/desktop/setup/install/windows-install/); supported Windows release, WSL 2.1.5 or later, compatible virtualization and resources. | No tracked native PowerShell installer identified at this revision; qualification not run. |
| Windows ARM | The 4.103.0 announcement identifies Early Access. | Not qualified; do not treat as equivalent to x86-64. |
| macOS Apple Silicon / Intel | [Docker Desktop for the relevant processor](https://docs.docker.com/desktop/setup/install/mac-install/); supported macOS version, resources and image architecture. | Separate qualifications, neither executed. Linux shell compatibility is not assumed. |

## Acceptance and limits

- Identify Desktop where applicable, the client, server, Compose and Buildx separately. Client presence does not establish a reachable local server or an appropriate context.
- Confirm requirements, intended context and image compatibility. Evidence from one Windows or Mac architecture does not qualify another.
- A failure to inspect the existing installation blocks an update; preserve configuration until validation. Do not overwrite data or broaden permissions to satisfy a check.
- A major engine upgrade requires a controlled maintenance window and a verified recovery path. Preserve existing storage and data; do not silently combine engine and image-store migrations. [Docker live restore](https://docs.docker.com/engine/daemon/live-restore/) · [Containerd image store](https://docs.docker.com/engine/storage/containerd/).
- The Swarm Dockerfile remains based on Rust 1.96; a separately verified Rust 1.101.0 toolchain does not qualify a new image. Distinguish engine installation, image build and application qualification.

See [INSTALL](INSTALL.md) and [FRESH-INSTALL](FRESH-INSTALL.md). This matrix does not claim Windows/macOS native installers or qualification results.
