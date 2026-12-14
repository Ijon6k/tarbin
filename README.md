<p align="center">
  <img src="assets/logo-title.svg" alt="Tarbin" width="220" />
</p>

<p align="center">
  Universal <code>.tar.gz</code>, <code>.tar.xz</code>, <code>.tar.zst</code>, and <code>.zip</code> app installer &amp; manager for Linux user-space.
</p>

<p align="center">
  <img src="https://img.shields.io/badge/Rust-1.85%2B-orange?style=flat-square&logo=rust&logoColor=white" alt="Rust 1.85+" />
  <img src="https://img.shields.io/badge/Linux-x86__64%20%7C%20aarch64-blue?style=flat-square&logo=linux&logoColor=white" alt="Linux x86_64 and aarch64" />
  <img src="https://img.shields.io/badge/glibc-2.35%2B-4E535C?style=flat-square" alt="glibc 2.35+" />
  <img src="https://img.shields.io/badge/License-MIT-a3e635?style=flat-square" alt="MIT License" />
  <a href="https://github.com/Ijon6k/tarbin/releases"><img src="https://img.shields.io/github/v/release/Ijon6k/tarbin?style=flat-square&color=1a1d21" alt="Release" /></a>
</p>

---

**Tarbin** extracts pre-compiled `.tar.gz`, `.tgz`, `.tar.xz`, `.tar.zst`, and `.zip` archives into `~/.local/share/tarbin/`, generates Freedesktop `.desktop` entries and `~/.local/bin/` symlinks without `sudo`, and tracks installed packages for clean updates, rollbacks, and removal.

Built in Rust with a GPU-accelerated desktop UI (**GPUI** + **Archivo** + **Phosphor Icons**) and a companion CLI (`tarbin`).

## Preview

| Install | Archive Preview & Binary Detection |
| :---: | :---: |
| ![Install](assets/screenshots/install.png) | ![Install Preview](assets/screenshots/install-preview.png) |

| Installed | Settings |
| :---: | :---: |
| ![Installed](assets/screenshots/installed.png) | ![Settings](assets/screenshots/settings.png) |

---

## Features

- **User-space installation:** Installs everything under `~/.local/share/tarbin/` without root privileges. Works across Ubuntu, Debian, Fedora, Arch, openSUSE, and immutable distributions.
- **Broad archive support:** Supports `.tar.gz`, `.tgz`, `.tar.xz`, `.txz`, `.tar.zst`, `.tzst`, and `.zip` with path traversal protection and root-folder stripping.
- **Smart detection & live preview:** Previews archive size and app icon before extracting, ranks ELF executables (filtering internal helpers like `bun`, `chrome-sandbox`, `rg`), warns on CPU architecture mismatches (`aarch64` vs `x86_64`) and source code archives (`Cargo.toml`, `Makefile`, `CMakeLists.txt`).
- **Desktop integration (`StartupWMClass`):** Automatically parses bundled `.desktop` metadata (`StartupWMClass`, `Comment`, `Categories`) so icons match properly in GNOME/KDE docks, or creates `~/.local/bin/` symlinks only when **CLI Only** is enabled.
- **Update, 1-version rollback & settings editor:** Drag-and-drop a newer archive directly onto an installed app card to update in place while keeping shortcuts intact. Edit launch arguments, environment variables, category, or custom icon anytime, open the install folder, or restore/delete the previous backup.
- **Companion CLI (`tarbin`):** Shares `tarbin-core` with the GUI, supports installing/updating directly from `http(s)://` URLs, and includes `--json` output for scripts and AI agents.
- **Portable registry:** Export and import `registry.json` when migrating between machines or distros.

---

## Installation

### Quick Install

```bash
curl -fsSL https://raw.githubusercontent.com/Ijon6k/tarbin/main/install.sh | bash
```

Downloads the latest release for your architecture (`x86_64` or `aarch64`), installs `tarbin` and `tarbin-gui` to `~/.local/bin/`, and sets up the icon and desktop entry. Re-run the same command anytime to update Tarbin.

Make sure `~/.local/bin` is in your `PATH`:

```bash
export PATH="$HOME/.local/bin:$PATH"
```

### Manual Install

1. Download the latest archive for your architecture from [Releases](https://github.com/Ijon6k/tarbin/releases).
2. Extract and move the binaries:

```bash
tar -xzf tarbin-linux-x86_64.tar.gz
mkdir -p ~/.local/bin
mv tarbin tarbin-gui ~/.local/bin/
chmod +x ~/.local/bin/tarbin ~/.local/bin/tarbin-gui
```

---

## Usage

### GUI

Launch **Tarbin** from your application menu or terminal:

```bash
tarbin-gui
```

- **Install:** Drop a `.tar.gz`, `.tar.xz`, `.tar.zst`, or `.zip` file (or click **Browse**), review the icon preview and detected binary, adjust app/command name or *Advanced* options (SHA256, custom icon, category, launch args, env vars), and click **Install**.
- **Installed:** Filter installed apps, launch GUI/CLI apps, drop a new archive onto any card to update, or open `...` to **Open Folder**, **Edit Settings**, **Rollback**, **Delete Backup**, or **Uninstall**.
- **History:** Inspect install/update/rollback logs and clear rollback backups to reclaim disk space.
- **Settings:** Check `$PATH` status, copy storage locations, and export/import `registry.json`.

### CLI

```bash
tarbin install <archive-or-url> [--name App] [--cmd app] [--cli-only] [--sha256 <hex>]
tarbin update <app> <new-archive-or-url>
tarbin rollback <app>
tarbin list [--json]
tarbin info <app> [--json]
tarbin remove <app>
tarbin clean-backups [--app <app>]
tarbin doctor
```

Run `tarbin --help` or `tarbin <command> --help` for full options.

---

## Building from Source

Host Rust installation is not required. The included `compose.yml` works with both **Podman** and **Docker**:

```bash
# Podman
podman compose up --build

# Docker
docker compose up --build
```

Release binaries are written to `./dist/`.

---

## Project Structure

```text
tarbin/
├── assets/
│   ├── logo.svg
│   ├── logo-title.svg
│   └── screenshots/
├── crates/
│   ├── tarbin-core/   # Archive extraction, ELF/icon/desktop detection, registry, symlinks
│   ├── tarbin-cli/    # Companion CLI binary (tarbin)
│   └── tarbin-gui/    # GPUI desktop application (tarbin-gui)
├── .github/workflows/release.yml
├── Dockerfile
├── compose.yml
├── install.sh
└── LICENSE
```

## License

[MIT](LICENSE)
