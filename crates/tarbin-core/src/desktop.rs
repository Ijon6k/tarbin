use crate::error::Result;
use std::collections::BTreeMap;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct DesktopEntryConfig {
    pub name: String,
    pub exec_path: PathBuf,
    pub icon_path: Option<PathBuf>,
    pub category: String,
    pub launch_args: Vec<String>,
    pub env_vars: BTreeMap<String, String>,
    pub comment: Option<String>,
    pub startup_wm_class: Option<String>,
    pub terminal: bool,
}

fn sanitize_desktop_value(s: &str) -> String {
    s.chars()
        .map(|c| if c == '\n' || c == '\r' || c == '\0' { ' ' } else { c })
        .collect::<String>()
        .trim()
        .to_string()
}

fn quote_desktop_arg(s: &str) -> String {
    if s.contains(' ') || s.contains('\t') {
        format!("\"{}\"", s.replace('"', "\\\""))
    } else {
        s.to_string()
    }
}

fn format_exec_line(config: &DesktopEntryConfig) -> String {
    let mut parts = Vec::new();
    if !config.env_vars.is_empty() {
        parts.push("env".to_string());
        for (k, v) in &config.env_vars {
            parts.push(quote_desktop_arg(&format!("{}={}", k, v)));
        }
    }
    parts.push(format!("\"{}\"", config.exec_path.display()));
    let mut has_field_code = false;
    for arg in &config.launch_args {
        if matches!(arg.as_str(), "%u" | "%U" | "%f" | "%F") {
            has_field_code = true;
        }
        parts.push(quote_desktop_arg(arg));
    }
    if !has_field_code {
        parts.push("%U".to_string());
    }
    parts.join(" ")
}

pub fn generate_desktop_file(
    config: &DesktopEntryConfig,
    applications_dir: &Path,
    app_id: &str,
) -> Result<PathBuf> {
    std::fs::create_dir_all(applications_dir)?;
    let file_path = applications_dir.join(format!("tarbin-{}.desktop", app_id));

    let name = sanitize_desktop_value(&config.name);
    let category = sanitize_desktop_value(&config.category);
    let exec_line = format_exec_line(config);
    let icon_line = config
        .icon_path
        .as_ref()
        .map(|p| sanitize_desktop_value(&p.display().to_string()))
        .unwrap_or_else(|| "application-x-executable".to_string());
    let comment = config
        .comment
        .as_deref()
        .map(sanitize_desktop_value)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Installed via Tarbin".to_string());

    let wm_class_line = config
        .startup_wm_class
        .as_deref()
        .map(sanitize_desktop_value)
        .filter(|s| !s.is_empty())
        .map(|wm| format!("StartupWMClass={}\n", wm))
        .unwrap_or_default();

    let content = format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name={name}\n\
         Comment={comment}\n\
         Exec={exec}\n\
         Icon={icon}\n\
         Categories={category};\n\
         Terminal={terminal}\n\
         {wm_class}",
        name = name,
        comment = comment,
        exec = exec_line,
        icon = icon_line,
        category = category,
        terminal = if config.terminal { "true" } else { "false" },
        wm_class = wm_class_line,
    );

    std::fs::write(&file_path, content)?;
    Ok(file_path)
}

pub fn create_symlink(target: &Path, bin_dir: &Path, link_name: &str) -> Result<PathBuf> {
    std::fs::create_dir_all(bin_dir)?;
    let link_path = bin_dir.join(link_name);
    if link_path.exists() || link_path.is_symlink() {
        std::fs::remove_file(&link_path)?;
    }
    symlink(target, &link_path)?;
    Ok(link_path)
}

pub fn remove_file_if_exists(path: &Path) -> Result<()> {
    if path.exists() || path.is_symlink() {
        std::fs::remove_file(path)?;
    }
    Ok(())
}
