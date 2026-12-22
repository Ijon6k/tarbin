FROM rust:1-bookworm

RUN apt-get update && apt-get install -y --no-install-recommends \
    pkg-config \
    libssl-dev \
    libxkbcommon-dev \
    libxkbcommon-x11-dev \
    libwayland-dev \
    libvulkan-dev \
    libfontconfig1-dev \
    libfreetype6-dev \
    curl \
    ca-certificates \
    && rm -rf /var/lib/apt/lists/*

ARG NFPM_VERSION=2.49.2
RUN ARCH="$(dpkg --print-architecture)" \
    && case "$ARCH" in amd64) NFPM_ARCH=x86_64 ;; arm64) NFPM_ARCH=arm64 ;; *) NFPM_ARCH="$ARCH" ;; esac \
    && curl -fsSL "https://github.com/goreleaser/nfpm/releases/download/v${NFPM_VERSION}/nfpm_${NFPM_VERSION}_Linux_${NFPM_ARCH}.tar.gz" \
    | tar -xz -C /usr/local/bin nfpm

WORKDIR /app

CMD ["sh", "-c", "cargo test -p tarbin-core && cargo build --release && bash scripts/package.sh"]
