#!/usr/bin/env bash
set -euo pipefail

REPO="Ijon6k/tarbin"
INSTALL_DIR="$HOME/.local/bin"
DESKTOP_DIR="$HOME/.local/share/applications"
ICON_DIR="$HOME/.local/share/icons/hicolor/scalable/apps"

ARCH=$(uname -m)
case "$ARCH" in
    x86_64|amd64)
        TARGET="x86_64"
        ;;
    aarch64|arm64)
        TARGET="aarch64"
        ;;
    *)
        echo "Unsupported architecture: $ARCH"
        exit 1
        ;;
esac

if [ "$(uname -s)" != "Linux" ]; then
    echo "Tarbin only supports Linux."
    exit 1
fi

ARCHIVE="tarbin-linux-${TARGET}.tar.gz"
URL="https://github.com/${REPO}/releases/latest/download/${ARCHIVE}"

TMP_DIR=$(mktemp -d)
trap 'rm -rf "$TMP_DIR"' EXIT

echo "Downloading ${ARCHIVE}..."
curl -fsSL "$URL" -o "${TMP_DIR}/${ARCHIVE}"

echo "Extracting..."
tar -xzf "${TMP_DIR}/${ARCHIVE}" -C "$TMP_DIR"

mkdir -p "$INSTALL_DIR" "$DESKTOP_DIR" "$ICON_DIR"

install -m 755 "${TMP_DIR}/tarbin" "${INSTALL_DIR}/tarbin"
install -m 755 "${TMP_DIR}/tarbin-gui" "${INSTALL_DIR}/tarbin-gui"
if [ -f "${TMP_DIR}/tarbin.svg" ]; then
    install -m 644 "${TMP_DIR}/tarbin.svg" "${ICON_DIR}/tarbin.svg"
fi

cat > "${DESKTOP_DIR}/tarbin.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=Tarbin
Comment=Universal .tar.gz, .tar.xz, .tar.zst, and .zip App Installer
Exec=${INSTALL_DIR}/tarbin-gui
Icon=${ICON_DIR}/tarbin.svg
Terminal=false
Categories=System;Utility;
StartupWMClass=tarbin
EOF
update-desktop-database "$DESKTOP_DIR" 2>/dev/null || true

echo "Tarbin installed to ${INSTALL_DIR}"
if [[ ":$PATH:" != *":${INSTALL_DIR}:"* ]]; then
    echo ""
    echo "Note: ${INSTALL_DIR} is not in your PATH."
    echo "Add this to your shell config (~/.bashrc, ~/.zshrc, etc.):"
    echo "  export PATH=\"\$HOME/.local/bin:\$PATH\""
fi
