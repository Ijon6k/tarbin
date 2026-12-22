use clap::{Parser, Subcommand};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::ExitCode;
use tarbin_core::{check_for_updates, AppType, InstallOptions, TarbinManager};

#[derive(Parser)]
#[command(
    name = "tarbin",
    version,
    about = "Universal .tar.gz / .tar.xz / .tar.zst / .zip user-space app installer for Linux",
    long_about = "Extracts pre-compiled .tar.gz, .tar.xz, .tar.zst, and .zip archives to \
                  ~/.local/share/tarbin/, generates Freedesktop .desktop entries and \
                  ~/.local/bin symlinks without sudo."
)]
struct Cli {
    /// Output machine-readable JSON (useful for scripts and AI agents)
    #[arg(long, global = true)]
    json: bool,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Install an application from a local archive or HTTP(S) URL (.tar.gz, .tar.xz, .tar.zst, .zip)
    Install {
        /// Path or URL to the archive file
        archive: String,
        /// Override application display name
        #[arg(long)]
        name: Option<String>,
        /// Override CLI command / symlink name (defaults to sanitized app name)
        #[arg(long)]
        cmd: Option<String>,
        /// Version label for the installed app
        #[arg(long)]
        version: Option<String>,
        /// Relative path to the target binary inside the archive
        #[arg(long = "bin")]
        binary: Option<PathBuf>,
        /// Install as CLI tool only (skip .desktop file generation)
        #[arg(long)]
        cli_only: bool,
        /// Expected SHA256 hex digest to verify before extraction
        #[arg(long)]
        sha256: Option<String>,
        /// Custom icon path (.png or .svg)
        #[arg(long)]
        icon: Option<PathBuf>,
        /// Freedesktop category (e.g. Utility, Development, Graphics)
        #[arg(long)]
        category: Option<String>,
        /// Launch argument (repeatable)
        #[arg(long = "arg")]
        args: Vec<String>,
        /// Environment variable in KEY=VALUE format (repeatable)
        #[arg(long = "env")]
        env_vars: Vec<String>,
    },

    /// Update an existing installed application from a local archive or URL (keeps 1 rollback backup)
    Update {
        /// Installed app name
        app: String,
        /// Path or URL to the new archive file
        archive: String,
        /// New version label
        #[arg(long)]
        version: Option<String>,
        /// Relative path to the target binary inside the archive
        #[arg(long = "bin")]
        binary: Option<PathBuf>,
        /// Expected SHA256 hex digest
        #[arg(long)]
        sha256: Option<String>,
        /// Custom icon path
        #[arg(long)]
        icon: Option<PathBuf>,
        /// Freedesktop category
        #[arg(long)]
        category: Option<String>,
        /// Launch argument (repeatable)
        #[arg(long = "arg")]
        args: Vec<String>,
        /// Environment variable in KEY=VALUE format (repeatable)
        #[arg(long = "env")]
        env_vars: Vec<String>,
    },

    /// Rollback an application to its previous backed-up version
    Rollback {
        /// Installed app name
        app: String,
    },

    /// List all installed applications
    List,

    /// Show detailed information about an installed application
    Info {
        /// Installed app name
        app: String,
    },

    /// Uninstall an application and remove its symlinks, .desktop entry, and backups
    Remove {
        /// Installed app name
        app: String,
    },

    /// Delete rollback backups to free disk space
    CleanBackups {
        /// Clean backup for a specific app only
        #[arg(long)]
        app: Option<String>,
    },

    /// Check $PATH health and storage directories
    Doctor,

    /// Check GitHub Releases for a newer version of Tarbin
    CheckUpdate,
}

struct TempDirGuard(PathBuf);

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn parse_env_vars(raw: &[String]) -> Result<BTreeMap<String, String>, String> {
    let mut map = BTreeMap::new();
    for item in raw {
        let (k, v) = item
            .split_once('=')
            .ok_or_else(|| format!("Invalid --env format '{}', expected KEY=VALUE", item))?;
        map.insert(k.trim().to_string(), v.to_string());
    }
    Ok(map)
}

fn resolve_archive_source(source: &str) -> Result<(PathBuf, Option<TempDirGuard>), String> {
    if source.starts_with("http://") || source.starts_with("https://") {
        let raw_name = source
            .split('?')
            .next()
            .unwrap_or(source)
            .split('#')
            .next()
            .unwrap_or(source)
            .rsplit('/')
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or("archive.tar.gz");
        let filename: String = raw_name
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
            .collect();
        let filename = if filename.is_empty() || filename == "." || filename == ".." {
            "archive.tar.gz".to_string()
        } else {
            filename
        };
        let tmp_dir = std::env::temp_dir().join(format!("tarbin-dl-{}", std::process::id()));
        std::fs::create_dir_all(&tmp_dir).map_err(|e| e.to_string())?;
        let guard = TempDirGuard(tmp_dir.clone());
        let dest = tmp_dir.join(filename);

        let status = std::process::Command::new("curl")
            .args(["-fsSL", source, "-o"])
            .arg(&dest)
            .status()
            .map_err(|e| format!("Failed to run curl to download archive: {}", e))?;

        if !status.success() {
            return Err(format!("Download failed for URL: {}", source));
        }

        Ok((dest, Some(guard)))
    } else {
        Ok((PathBuf::from(source), None))
    }
}

fn format_bytes(bytes: u64) -> String {
    const MB: f64 = 1024.0 * 1024.0;
    const KB: f64 = 1024.0;
    if bytes as f64 >= MB {
        format!("{:.1} MB", bytes as f64 / MB)
    } else if bytes as f64 >= KB {
        format!("{:.1} KB", bytes as f64 / KB)
    } else {
        format!("{} B", bytes)
    }
}

fn run() -> Result<(), String> {
    let cli = Cli::parse();
    let mut manager = TarbinManager::new().map_err(|e| e.to_string())?;

    match cli.command {
        Commands::Install {
            archive,
            name,
            cmd,
            version,
            binary,
            cli_only,
            sha256,
            icon,
            category,
            args,
            env_vars,
        } => {
            let env_map = parse_env_vars(&env_vars)?;
            let (archive_path, _cleanup_guard) = resolve_archive_source(&archive)?;
            let mut opts = InstallOptions::new(archive_path);
            opts.name = name;
            opts.command_name = cmd;
            opts.version = version;
            opts.binary_rel_path = binary;
            opts.cli_only = cli_only;
            opts.sha256 = sha256;
            opts.custom_icon = icon;
            opts.category = category;
            opts.launch_args = args;
            opts.env_vars = env_map;

            let record = manager.install(opts).map_err(|e| e.to_string())?;
            if cli.json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&record).map_err(|e| e.to_string())?
                );
            } else {
                println!(
                    "Installed {} ({}) -> {}",
                    record.name,
                    record.version,
                    record
                        .symlink_path
                        .as_ref()
                        .map(|p| p.display().to_string())
                        .unwrap_or_else(|| record.install_dir.display().to_string())
                );
                if let Some(ref desktop) = record.desktop_file_path {
                    println!("Desktop entry: {}", desktop.display());
                }
            }
        }
        Commands::Update {
            app,
            archive,
            version,
            binary,
            sha256,
            icon,
            category,
            args,
            env_vars,
        } => {
            let env_map = parse_env_vars(&env_vars)?;
            let (archive_path, _cleanup_guard) = resolve_archive_source(&archive)?;
            let mut opts = InstallOptions::new(archive_path);
            opts.version = version;
            opts.binary_rel_path = binary;
            opts.sha256 = sha256;
            opts.custom_icon = icon;
            opts.category = category;
            opts.launch_args = args;
            opts.env_vars = env_map;

            let record = manager.update(&app, opts).map_err(|e| e.to_string())?;
            if cli.json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&record).map_err(|e| e.to_string())?
                );
            } else {
                println!(
                    "Updated {} to {} (backup kept: {})",
                    record.name,
                    record.version,
                    record.backup_version.as_deref().unwrap_or("none")
                );
            }
        }
        Commands::Rollback { app } => {
            let record = manager.rollback(&app).map_err(|e| e.to_string())?;
            if cli.json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&record).map_err(|e| e.to_string())?
                );
            } else {
                println!("Rolled back {} to {}", record.name, record.version);
            }
        }
        Commands::List => {
            let apps = manager.list_apps();
            if cli.json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&apps).map_err(|e| e.to_string())?
                );
            } else if apps.is_empty() {
                println!("No applications installed.");
            } else {
                for app in apps {
                    let kind = match app.app_type {
                        AppType::Gui => "GUI",
                        AppType::Cli => "CLI",
                    };
                    let cmd = if app.command_name.is_empty() {
                        &app.name
                    } else {
                        &app.command_name
                    };
                    println!(
                        "{:<20} {:<12} {:<4} {:>10}  ~/.local/bin/{}",
                        app.name,
                        app.version,
                        kind,
                        format_bytes(app.size_bytes),
                        cmd
                    );
                }
            }
        }
        Commands::Info { app } => {
            let record = manager
                .get_app(&app)
                .ok_or_else(|| format!("App '{}' is not installed", app))?;
            if cli.json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(record).map_err(|e| e.to_string())?
                );
            } else {
                println!("Name:      {}", record.name);
                println!("Command:   {}", record.command_name);
                println!("Version:   {}", record.version);
                println!(
                    "Type:      {}",
                    match record.app_type {
                        AppType::Gui => "GUI",
                        AppType::Cli => "CLI",
                    }
                );
                println!("Size:      {}", format_bytes(record.size_bytes));
                println!("Directory: {}", record.install_dir.display());
                println!("Binary:    {}", record.binary_rel_path.display());
                if let Some(ref sym) = record.symlink_path {
                    println!("Symlink:   {}", sym.display());
                }
                if let Some(ref desk) = record.desktop_file_path {
                    println!("Desktop:   {}", desk.display());
                }
                if record.has_backup {
                    println!(
                        "Backup:    {} ({})",
                        record.backup_version.as_deref().unwrap_or("previous"),
                        format_bytes(record.backup_size_bytes)
                    );
                }
            }
        }
        Commands::Remove { app } => {
            manager.uninstall(&app).map_err(|e| e.to_string())?;
            if cli.json {
                println!(
                    "{}",
                    serde_json::json!({ "status": "removed", "app": app })
                );
            } else {
                println!("Removed {}", app);
            }
        }
        Commands::CleanBackups { app } => {
            let freed = match app {
                Some(ref name) => manager.delete_backup(name).map_err(|e| e.to_string())?,
                None => manager.clean_all_backups().map_err(|e| e.to_string())?,
            };
            if cli.json {
                println!("{}", serde_json::json!({ "freed_bytes": freed }));
            } else {
                println!("Freed {} of backup storage", format_bytes(freed));
            }
        }
        Commands::Doctor => {
            let health = manager.check_path_health();
            let paths = manager.paths();
            if cli.json {
                println!(
                    "{}",
                    serde_json::json!({
                        "path_health": health,
                        "paths": paths,
                    })
                );
            } else {
                println!(
                    "$PATH check ({}): {}",
                    health.bin_dir.display(),
                    if health.in_path { "OK" } else { "MISSING" }
                );
                if !health.in_path {
                    println!("  Add to shell config: export PATH=\"$HOME/.local/bin:$PATH\"");
                }
                println!("Apps dir:     {}", paths.apps_dir.display());
                println!("Backups dir:  {}", paths.backups_dir.display());
                println!("Desktop dir:  {}", paths.applications_dir.display());
                println!("Registry:     {}", paths.registry_file.display());
            }
        }
        Commands::CheckUpdate => {
            let info = check_for_updates(env!("CARGO_PKG_VERSION"))?;
            if cli.json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&info).map_err(|e| e.to_string())?
                );
            } else if info.has_update {
                println!(
                    "Update available: v{} -> v{}",
                    info.current_version, info.latest_version
                );
                println!("Release page: {}", info.release_url);
            } else {
                println!("Tarbin v{} is up to date.", info.current_version);
            }
        }
    }

    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {}", err);
            ExitCode::FAILURE
        }
    }
}
