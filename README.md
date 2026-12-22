<p align="center">
  <img src="assets/logo-title.svg" alt="Tarbin" width="220" />
</p>

<p align="center">
  A desktop app for installing and managing Linux applications from compressed archives.
</p>

<p align="center">
  <img src="https://img.shields.io/badge/Rust-1.85%2B-orange?style=flat-square&logo=rust&logoColor=white" alt="Rust 1.85+" />
  <img src="https://img.shields.io/badge/Linux-x86__64%20%7C%20aarch64-blue?style=flat-square&logo=linux&logoColor=white" alt="Linux x86_64 and aarch64" />
  <img src="https://img.shields.io/badge/glibc-2.35%2B-4E535C?style=flat-square" alt="glibc 2.35+" />
  <img src="https://img.shields.io/badge/License-MIT-a3e635?style=flat-square" alt="MIT License" />
  <a href="https://github.com/Ijon6k/tarbin/releases"><img src="https://img.shields.io/github/v/release/Ijon6k/tarbin?style=flat-square&color=1a1d21" alt="Release" /></a>
</p>

---

Tarbin installs desktop and command-line applications from `.tar`, `.tar.gz`, `.tar.xz`, `.tar.zst`, `.tar.bz2`, and `.zip` archives. It keeps app files in `~/.local/share/tarbin/`, adds desktop launchers, and supports updates, rollback, and removal without requiring root access.

Written in Rust with a GPUI desktop interface and a companion CLI.

## Preview

| Install | Archive preview and binary detection |
| :---: | :---: |
| ![Install](assets/screenshots/install.png) | ![Install preview](assets/screenshots/install-preview.jpg) |

| Installed apps | Settings |
| :---: | :---: |
| ![Installed apps](assets/screenshots/installed.png) | ![Settings](assets/screenshots/settings.png) |

---

## Features

- **Install in your home directory:** Tarbin keeps managed applications under `~/.local/share/tarbin/` and creates desktop launchers without asking for root access.
- **Work with common archive formats:** Open `.tar.gz`, `.tgz`, `.tar.xz`, `.txz`, `.tar.zst`, `.tzst`, `.tar.bz2`, `.tbz2`, `.tar`, and `.zip` archives.
- **Check before installing:** Preview archive contents, detected programs, and icons. Tarbin also checks executable architecture and warns when an archive looks like source code.
- **Update or roll back:** Replace an installed app from a newer archive and keep one previous version available to restore.
- **Use the desktop app or CLI:** Install from the GUI or use `tarbin` in scripts, including installs from HTTP(S) URLs.
- **Move your app list:** Export and import the local registry when changing machines or Linux distributions.

## Installation

### Quick install

```bash
curl -fsSL https://raw.githubusercontent.com/Ijon6k/tarbin/main/install.sh | bash
```

The installer downloads the latest build for `x86_64` or `aarch64`, verifies its SHA-256 digest against GitHub release metadata, checks the archive contents, and installs Tarbin to `~/.local/bin/`. It also adds the application icon and desktop entry. Run the command again to update Tarbin.

Make sure `~/.local/bin` is in your `PATH`:

```bash
export PATH="$HOME/.local/bin:$PATH"
```

### Distro packages

Packages for `x86_64` and `aarch64` are available on [GitHub Releases](https://github.com/Ijon6k/tarbin/releases):

- **Debian / Ubuntu:** `sudo apt install ./tarbin_<version>_amd64.deb`
- **Fedora / RHEL / openSUSE:** `sudo dnf install ./tarbin-<version>-1.x86_64.rpm`
- **Arch / Manjaro / EndeavourOS:** `sudo pacman -U ./tarbin-<version>-1-x86_64.pkg.tar.zst`

These packages install Tarbin itself. Tarbin manages applications installed from supported archives in your home directory.

### Manual install

Download the `.tar.gz` for your architecture from [Releases](https://github.com/Ijon6k/tarbin/releases), then extract the binaries:

```bash
tar -xzf tarbin-linux-x86_64.tar.gz
mkdir -p ~/.local/bin
mv tarbin tarbin-gui ~/.local/bin/
chmod +x ~/.local/bin/tarbin ~/.local/bin/tarbin-gui
```

## Usage

### GUI

Open Tarbin from your application menu or run:

```bash
tarbin-gui
```

Drop a supported archive onto the install screen or choose it with **Browse**. Review detected binaries and icons, adjust launch settings if needed, then install. From the installed-app list, you can launch apps, update them, roll back, edit settings, open their folders, or remove them.

### CLI

```text
tarbin install <archive-or-url> [--name App] [--cmd app] [--cli-only] [--sha256 <hex>]
tarbin update <app> <new-archive-or-url>
tarbin rollback <app>
tarbin list [--json]
tarbin info <app> [--json]
tarbin remove <app>
tarbin clean-backups [--app <app>]
tarbin check-update [--json]
tarbin doctor
```

Run `tarbin --help` for all commands and options.

## Build from source

Build with the included container setup. Podman and Docker are both supported:

```bash
podman compose up --build
# or
docker compose up --build
```

Release binaries and distro packages are written to `./dist/`.

## License

Tarbin is distributed under the MIT License. See [LICENSE](LICENSE).
