#!/usr/bin/env bash
set -euo pipefail

VERSION="${VERSION:-$(grep -m1 '^version = ' Cargo.toml | sed -E 's/version = "([^"]+)"/\1/')}"
RAW_ARCH="$(uname -m)"
TARGET="${TARGET:-}"

if [ -n "$TARGET" ]; then
  BIN_DIR="target/${TARGET}/release"
  case "$TARGET" in
    x86_64-*)  TAR_ARCH="x86_64";  NFPM_ARCH="amd64" ;;
    aarch64-*) TAR_ARCH="aarch64"; NFPM_ARCH="arm64" ;;
    *)         TAR_ARCH="$RAW_ARCH"; NFPM_ARCH="$RAW_ARCH" ;;
  esac
else
  BIN_DIR="target/release"
  case "$RAW_ARCH" in
    x86_64)         TAR_ARCH="x86_64";  NFPM_ARCH="amd64" ;;
    aarch64|arm64)  TAR_ARCH="aarch64"; NFPM_ARCH="arm64" ;;
    *)              TAR_ARCH="$RAW_ARCH"; NFPM_ARCH="$RAW_ARCH" ;;
  esac
fi

if [ ! -f "${BIN_DIR}/tarbin" ] || [ ! -f "${BIN_DIR}/tarbin-gui" ]; then
  echo "Building release binaries..."
  if [ -n "$TARGET" ]; then
    cargo build --release --target "$TARGET"
  else
    cargo build --release
  fi
fi

OUT_DIR="${OUT_DIR:-dist}"
rm -rf "${OUT_DIR}"
mkdir -p "${OUT_DIR}/stage"

cp "${BIN_DIR}/tarbin" "${OUT_DIR}/"
cp "${BIN_DIR}/tarbin-gui" "${OUT_DIR}/"
cp "${BIN_DIR}/tarbin" "${OUT_DIR}/stage/tarbin"
cp "${BIN_DIR}/tarbin-gui" "${OUT_DIR}/stage/tarbin-gui"
cp assets/logo.svg "${OUT_DIR}/stage/tarbin.svg"

TAR_NAME="tarbin-linux-${TAR_ARCH}.tar.gz"
tar -czf "${OUT_DIR}/${TAR_NAME}" -C "${OUT_DIR}/stage" tarbin tarbin-gui tarbin.svg
rm -rf "${OUT_DIR}/stage"

if command -v nfpm >/dev/null 2>&1; then
  export VERSION
  export ARCH="${NFPM_ARCH}"
  export BIN_DIR
  nfpm package -f nfpm.yaml -p deb -t "${OUT_DIR}/tarbin_${VERSION}_${NFPM_ARCH}.deb"
  nfpm package -f nfpm.yaml -p rpm -t "${OUT_DIR}/tarbin-${VERSION}-1.${TAR_ARCH}.rpm"
  nfpm package -f nfpm.yaml -p archlinux -t "${OUT_DIR}/tarbin-${VERSION}-1-${TAR_ARCH}.pkg.tar.zst"
else
  echo "warning: nfpm not found, skipping .deb/.rpm/.pkg.tar.zst packaging"
fi

(
  cd "${OUT_DIR}"
  for f in tarbin-*.tar.gz tarbin_*.deb tarbin-*.rpm tarbin-*.pkg.tar.zst; do
    [ -f "$f" ] && sha256sum "$f" > "${f}.sha256"
  done
)

echo "Packaged artifacts in ${OUT_DIR}:"
ls -lh "${OUT_DIR}"
