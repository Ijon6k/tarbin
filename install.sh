#!/usr/bin/env bash
set -euo pipefail

REPO="Ijon6k/tarbin"
API_URL="https://api.github.com/repos/${REPO}/releases/latest"
INSTALL_DIR="${HOME}/.local/bin"
DESKTOP_DIR="${HOME}/.local/share/applications"
ICON_DIR="${HOME}/.local/share/icons/hicolor/scalable/apps"

fail() {
    printf 'Error: %s\n' "$*" >&2
    exit 1
}

command -v curl >/dev/null 2>&1 || fail "curl is required."
command -v tar >/dev/null 2>&1 || fail "tar is required."
command -v sha256sum >/dev/null 2>&1 || fail "sha256sum is required."
command -v python3 >/dev/null 2>&1 || fail "python3 is required to read GitHub release metadata."

[[ "$(uname -s)" == "Linux" ]] || fail "Tarbin only supports Linux."

case "$(uname -m)" in
    x86_64|amd64) TARGET="x86_64" ;;
    aarch64|arm64) TARGET="aarch64" ;;
    *) fail "Unsupported architecture: $(uname -m)" ;;
esac

ARCHIVE="tarbin-linux-${TARGET}.tar.gz"
TMP_DIR="$(mktemp -d)"
trap 'rm -rf -- "$TMP_DIR"' EXIT

# Resolve the release and checksum from GitHub's API metadata, not from a
# checksum sidecar that could be replaced alongside the downloaded archive.
echo "Fetching latest release metadata..."
curl --fail --silent --show-error --location --proto '=https' --tlsv1.2 \
    --connect-timeout 15 --max-time 60 --retry 3 --retry-delay 1 --retry-all-errors \
    -H 'Accept: application/vnd.github+json' \
    -H 'X-GitHub-Api-Version: 2022-11-28' \
    "$API_URL" -o "$TMP_DIR/release.json" \
    || fail "Could not fetch release metadata from GitHub. Check your internet connection and try again."

read -r TAG_NAME ASSET_DIGEST < <(python3 - "$TMP_DIR/release.json" "$ARCHIVE" <<'PY'
import json
import re
import sys

with open(sys.argv[1], encoding="utf-8") as f:
    release = json.load(f)

name = sys.argv[2]
tag = release.get("tag_name", "")
assets = release.get("assets", [])
matches = [asset for asset in assets if asset.get("name") == name]
if not re.fullmatch(r"v[0-9]+\.[0-9]+\.[0-9]+", tag):
    raise SystemExit("Invalid or missing release tag in GitHub metadata.")
if len(matches) != 1:
    raise SystemExit(f"Expected exactly one release asset named {name}.")
digest = matches[0].get("digest", "")
if not re.fullmatch(r"sha256:[0-9a-f]{64}", digest):
    raise SystemExit(f"GitHub did not provide a valid SHA-256 digest for {name}.")
print(tag, digest.removeprefix("sha256:"))
PY
) || fail "Could not validate release metadata."

[[ "$TAG_NAME" =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]] || fail "Invalid release tag from GitHub."
[[ "$ASSET_DIGEST" =~ ^[0-9a-f]{64}$ ]] || fail "Invalid SHA-256 digest from GitHub."

URL="https://github.com/${REPO}/releases/download/${TAG_NAME}/${ARCHIVE}"
echo "Downloading ${ARCHIVE} (${TAG_NAME})..."
curl --fail --silent --show-error --location --proto '=https' --tlsv1.2 \
    --connect-timeout 15 --max-time 300 --retry 3 --retry-delay 1 --retry-all-errors \
    "$URL" -o "$TMP_DIR/$ARCHIVE" \
    || fail "Could not download the release archive. Check your internet connection and try again."

echo "Verifying SHA-256..."
printf '%s  %s\n' "$ASSET_DIGEST" "$TMP_DIR/$ARCHIVE" | sha256sum --check --status \
    || fail "SHA-256 verification failed. The archive will not be installed."
echo "Checking archive contents..."

# Only extract the expected top-level members; reject paths and link types
# that could escape the temporary directory or overwrite unrelated files.
python3 - "$TMP_DIR/$ARCHIVE" "$TMP_DIR" <<'PY'
import pathlib
import sys
import tarfile

archive_path = sys.argv[1]
destination = pathlib.Path(sys.argv[2]).resolve()
allowed = {"tarbin", "tarbin-gui", "tarbin.svg"}

with tarfile.open(archive_path, "r:gz") as archive:
    members = archive.getmembers()
    names = [member.name for member in members]
    if len(names) != len(set(names)):
        raise SystemExit("Archive contains duplicate member names.")
    if set(names) != allowed:
        raise SystemExit("Archive has an unexpected file list.")
    for member in members:
        path = pathlib.PurePosixPath(member.name)
        if path.is_absolute() or ".." in path.parts or not (member.isfile()):
            raise SystemExit(f"Unsafe archive member: {member.name}")
    archive.extractall(destination, members=members, filter="data")
PY

[[ -s "$TMP_DIR/tarbin" && -s "$TMP_DIR/tarbin-gui" && -s "$TMP_DIR/tarbin.svg" ]] \
    || fail "Archive is missing an expected non-empty file."

mkdir -p "$INSTALL_DIR" "$DESKTOP_DIR" "$ICON_DIR"
install -m 755 "$TMP_DIR/tarbin" "$INSTALL_DIR/tarbin"
install -m 755 "$TMP_DIR/tarbin-gui" "$INSTALL_DIR/tarbin-gui"
install -m 644 "$TMP_DIR/tarbin.svg" "$ICON_DIR/tarbin.svg"

cat > "$DESKTOP_DIR/tarbin.desktop" <<EOF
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

if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$DESKTOP_DIR" 2>/dev/null || true
fi

echo "Tarbin ${TAG_NAME} installed to ${INSTALL_DIR}"
if [[ ":${PATH}:" != *":${INSTALL_DIR}:"* ]]; then
    echo ""
    echo "Note: ${INSTALL_DIR} is not in your PATH."
    echo 'Add this to your shell config (~/.bashrc, ~/.zshrc, etc.):'
    echo '  export PATH="$HOME/.local/bin:$PATH"'
fi
