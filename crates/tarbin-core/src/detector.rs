use crate::archive::{inspect_executable_header, ArchivePreview, ExecutableKind};
use crate::error::Result;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::path::{Component, Path, PathBuf};

const SOURCE_FILES: &[&str] = &[
    "Cargo.toml",
    "Makefile",
    "GNUmakefile",
    "CMakeLists.txt",
    "meson.build",
    "configure.ac",
    "package.json",
    "pyproject.toml",
    "setup.py",
    "go.mod",
];

const HELPER_BINARIES: &[&str] = &[
    "bun",
    "node",
    "npm",
    "npx",
    "rg",
    "chrome-sandbox",
    "chrome_crashpad_handler",
    "crashpad_handler",
    "nacl_helper",
    "nacl_helper_bootstrap",
    "xdg-open",
    "update",
    "updater",
    "uninstall",
    "uninstaller",
    "squirrel",
    "minidump_stackwalk",
];

const PENALIZED_DIRS: &[&str] = &[
    "resources",
    "extensions",
    "node_modules",
    "docs",
    "doc",
    "sponsors",
    "test",
    "tests",
    "examples",
    "themes",
    "lib",
    "libexec",
];

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BundledDesktopMeta {
    pub startup_wm_class: Option<String>,
    pub comment: Option<String>,
    pub categories: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DetectionResult {
    pub executables: Vec<PathBuf>,
    #[serde(default)]
    pub executable_kinds: BTreeMap<PathBuf, ExecutableKind>,
    pub executable_arches: BTreeMap<PathBuf, String>,
    pub icons: Vec<PathBuf>,
    pub desktop_meta: Option<BundledDesktopMeta>,
    pub source_indicators: Vec<String>,
    pub is_source_archive: bool,
}

pub fn host_arch() -> &'static str {
    std::env::consts::ARCH
}

pub fn detect_filename_arch_mismatch(filename: &str) -> Option<(String, String)> {
    let lower = filename.to_lowercase();
    let host = host_arch();

    let archive_arch = if lower.contains("arm64") || lower.contains("aarch64") {
        Some("aarch64")
    } else if lower.contains("x86_64") || lower.contains("amd64") || lower.contains("x64") {
        Some("x86_64")
    } else if lower.contains("riscv64") {
        Some("riscv64")
    } else {
        None
    };

    if let Some(arch) = archive_arch {
        if arch != host {
            return Some((arch.to_string(), host.to_string()));
        }
    }
    None
}

fn inspect_file_executable(path: &Path) -> Option<(ExecutableKind, Option<String>)> {
    let mut file = File::open(path).ok()?;
    let mut header = [0u8; 20];
    let n = file.read(&mut header).ok()?;
    inspect_executable_header(&header[..n])
}

fn is_executable_permission(path: &Path) -> bool {
    std::fs::metadata(path)
        .map(|m| m.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

fn is_icon_file(path: &Path) -> bool {
    match path.extension().and_then(|e| e.to_str()) {
        Some(ext) => matches!(ext.to_lowercase().as_str(), "png" | "svg"),
        None => false,
    }
}

fn walk_dir_recursive(root: &Path, current: &Path, result: &mut DetectionResult) -> Result<()> {
    for entry_res in std::fs::read_dir(current)? {
        let entry = entry_res?;
        let path = entry.path();
        let file_type = entry.file_type()?;

        if file_type.is_symlink() {
            continue;
        }

        if file_type.is_dir() {
            walk_dir_recursive(root, &path, result)?;
            continue;
        }

        if !file_type.is_file() {
            continue;
        }

        let rel = path.strip_prefix(root).unwrap_or(&path).to_path_buf();
        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();

        if rel.components().count() == 1
            && SOURCE_FILES.contains(&file_name)
            && !result.source_indicators.contains(&file_name.to_string())
        {
            result.source_indicators.push(file_name.to_string());
        }

        if is_executable_permission(&path) {
            if let Some((kind, arch)) = inspect_file_executable(&path) {
                result.executables.push(rel.clone());
                result.executable_kinds.insert(rel.clone(), kind);
                if let Some(a) = arch {
                    result.executable_arches.insert(rel.clone(), a);
                }
            }
        }

        if is_icon_file(&path) {
            result.icons.push(rel);
        }

        if result.desktop_meta.is_none()
            && path.extension().and_then(|e| e.to_str()) == Some("desktop")
        {
            result.desktop_meta = parse_desktop_file(&path);
        }
    }
    Ok(())
}

fn parse_desktop_file(path: &Path) -> Option<BundledDesktopMeta> {
    let content = std::fs::read_to_string(path).ok()?;
    let mut meta = BundledDesktopMeta::default();
    let mut in_entry = false;

    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            in_entry = trimmed == "[Desktop Entry]";
            continue;
        }
        if !in_entry {
            continue;
        }
        if let Some(val) = trimmed.strip_prefix("StartupWMClass=") {
            let v = val.trim();
            if !v.is_empty() {
                meta.startup_wm_class = Some(v.to_string());
            }
        } else if let Some(val) = trimmed.strip_prefix("Comment=") {
            let v = val.trim();
            if !v.is_empty() {
                meta.comment = Some(v.to_string());
            }
        } else if let Some(val) = trimmed.strip_prefix("Categories=") {
            let v = val.trim().trim_end_matches(';');
            if !v.is_empty() {
                meta.categories = Some(v.to_string());
            }
        }
    }

    if meta.startup_wm_class.is_some() || meta.comment.is_some() || meta.categories.is_some() {
        Some(meta)
    } else {
        None
    }
}

fn score_executable(
    rel: &Path,
    app_name_lower: &str,
    kind: Option<ExecutableKind>,
    arch: Option<&str>,
) -> i32 {
    let mut score = 0i32;
    let depth = rel.components().count();
    let file_name = rel
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default()
        .to_lowercase();

    // Prefer native ELF binaries over wrapper scripts when both exist
    match kind {
        Some(ExecutableKind::Elf) => score += 50,
        Some(ExecutableKind::Script) => score += 0,
        None => {}
    }

    // Prefer exact or prefix match with app name
    if !app_name_lower.is_empty() {
        if file_name == app_name_lower {
            score += 120;
        } else if file_name.starts_with(app_name_lower) || app_name_lower.starts_with(&file_name) {
            score += 60;
        }
    }

    // Prefer root or bin/
    if depth == 1 {
        score += 60;
    } else if depth == 2 && rel.starts_with("bin") {
        score += 55;
    } else {
        score -= (depth as i32) * 12;
    }

    // Penalize internal helper binaries
    if HELPER_BINARIES.contains(&file_name.as_str()) {
        score -= 80;
    }

    // Penalize deeply nested internal directories
    for comp in rel.components() {
        let s = comp.as_os_str().to_string_lossy().to_lowercase();
        if PENALIZED_DIRS.contains(&s.as_str()) {
            score -= 70;
        }
    }

    // Prefer binaries matching host architecture
    if let Some(a) = arch {
        if a == host_arch() {
            score += 40;
        }
    }

    score
}

fn score_icon(rel: &Path, app_name_lower: &str) -> i32 {
    let mut score = 0i32;
    let depth = rel.components().count();
    let stem = rel
        .file_stem()
        .and_then(|n| n.to_str())
        .unwrap_or_default()
        .to_lowercase();
    let ext = rel
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_lowercase();
    let full_lower = rel.to_string_lossy().to_lowercase();

    if !app_name_lower.is_empty() {
        if stem == app_name_lower {
            score += 120;
        } else if stem.contains(app_name_lower) {
            score += 60;
        }
    }

    if depth == 1 {
        score += 70;
    } else if full_lower.contains("share/icons") || full_lower.contains("resources/linux") {
        score += 55;
    } else {
        score -= (depth as i32) * 15;
    }

    if ext == "svg" {
        score += 15;
    }
    if stem.contains("icon") || stem.contains("logo") {
        score += 20;
    }

    for comp in rel.components() {
        let s = comp.as_os_str().to_string_lossy().to_lowercase();
        if matches!(
            s.as_str(),
            "extensions" | "node_modules" | "docs" | "sponsors" | "test" | "tests" | "themes"
        ) {
            score -= 120;
        }
    }

    score
}

fn normalize_hint(app_name: &str) -> String {
    app_name
        .trim()
        .to_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect::<String>()
}

fn strip_entry_rel(path: &Path, root_prefix: Option<&str>) -> Option<PathBuf> {
    let mut clean = PathBuf::new();
    for comp in path.components() {
        if let Component::Normal(p) = comp {
            clean.push(p);
        }
    }
    if let Some(prefix) = root_prefix {
        match clean.strip_prefix(prefix) {
            Ok(stripped) if !stripped.as_os_str().is_empty() => Some(stripped.to_path_buf()),
            Ok(_) => None,
            Err(_) => Some(clean),
        }
    } else if clean.as_os_str().is_empty() {
        None
    } else {
        Some(clean)
    }
}

pub fn collect_binary_candidates_from_preview(
    preview: &ArchivePreview,
    app_hint: &str,
) -> Vec<PathBuf> {
    let app_lower = normalize_hint(app_hint);
    let mut cands: Vec<(PathBuf, Option<ExecutableKind>, Option<String>)> = preview
        .entries
        .iter()
        .filter(|e| e.is_executable && !e.is_dir && !e.is_symlink)
        .filter_map(|e| {
            let rel = strip_entry_rel(&e.path, preview.root_prefix.as_deref())?;
            let in_penalized_dir = rel.components().any(|c| {
                let s = c.as_os_str().to_string_lossy().to_lowercase();
                PENALIZED_DIRS.contains(&s.as_str())
            });
            if in_penalized_dir {
                return None;
            }
            Some((rel, e.exec_kind, e.arch.clone()))
        })
        .collect();

    cands.sort_by(|(a, ka, aa), (b, kb, ab)| {
        let sa = score_executable(a, &app_lower, *ka, aa.as_deref());
        let sb = score_executable(b, &app_lower, *kb, ab.as_deref());
        sb.cmp(&sa).then_with(|| a.cmp(b))
    });

    cands.into_iter().map(|(p, _, _)| p).collect()
}

pub fn has_source_build_files(preview: &ArchivePreview) -> bool {
    preview.entries.iter().any(|e| {
        if e.is_dir || e.is_symlink {
            return false;
        }
        let Some(rel) = strip_entry_rel(&e.path, preview.root_prefix.as_deref()) else {
            return false;
        };
        if rel.components().count() != 1 {
            return false;
        }
        rel.file_name()
            .and_then(|n| n.to_str())
            .map(|n| SOURCE_FILES.contains(&n))
            .unwrap_or(false)
    })
}

pub fn rank_detection(result: &mut DetectionResult, app_name: &str) {
    let app_lower = normalize_hint(app_name);

    let kinds = result.executable_kinds.clone();
    let arches = result.executable_arches.clone();
    result.executables.sort_by(|a, b| {
        let sa = score_executable(
            a,
            &app_lower,
            kinds.get(a).copied(),
            arches.get(a).map(|s| s.as_str()),
        );
        let sb = score_executable(
            b,
            &app_lower,
            kinds.get(b).copied(),
            arches.get(b).map(|s| s.as_str()),
        );
        sb.cmp(&sa).then_with(|| a.cmp(b))
    });

    result.icons.sort_by(|a, b| {
        let sa = score_icon(a, &app_lower);
        let sb = score_icon(b, &app_lower);
        sb.cmp(&sa).then_with(|| a.cmp(b))
    });
}

pub fn scan_directory(dir: &Path) -> Result<DetectionResult> {
    let mut result = DetectionResult::default();
    if dir.exists() {
        walk_dir_recursive(dir, dir, &mut result)?;
    }

    result.executables.sort();
    result.icons.sort();
    result.source_indicators.sort();
    result.is_source_archive = !result.source_indicators.is_empty() && result.executables.is_empty();

    Ok(result)
}
