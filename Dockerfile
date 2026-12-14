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
    && rm -rf /var/lib/apt/lists/*

WORKDIR /app

CMD ["sh", "-c", "cargo build --release && mkdir -p /app/dist && cp target/release/tarbin target/release/tarbin-gui /app/dist/ 2>/dev/null || true"]
