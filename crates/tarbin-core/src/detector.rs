use crate::archive::{inspect_executable_header, ArchivePreview, ExecutableKind};
use crate::error::Result;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::path::{Component, Path, PathBuf};

const MAX_SCAN_DEPTH: usize = 16;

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

fn is_shared_library(path: &Path) -> bool {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default()
        .to_lowercase();
    name.ends_with(".so") || name.contains(".so.")
}

fn filename_arch_token(filename: &str) -> Option<&'static str> {
    let lower = filename.to_lowercase();
    let tokens: Vec<&str> = lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| !t.is_empty())
        .collect();

    for (idx, token) in tokens.iter().enumerate() {
        match *token {
            "arm64" | "aarch64" => return Some("aarch64"),
            "amd64" | "x64" => return Some("x86_64"),
            "x86" if tokens.get(idx + 1) == Some(&"64") => return Some("x86_64"),
            "riscv64" => return Some("riscv64"),
            _ => {}
        }
    }
    if lower.contains("x86_64") {
        return Some("x86_64");
    }
    None
}

pub fn detect_filename_arch_mismatch(filename: &str) -> Option<(String, String)> {
    let host = host_arch();
    if let Some(arch) = filename_arch_token(filename) {
        if arch != host {
            return Some((arch.to_string(), host.to_string()));
        }
    }
    None
}

/// Prefer the actual ELF `e_machine` header from the top-ranked binary candidate;
/// fall back to token-based filename detection if no ELF header is available.
pub fn detect_arch_mismatch(preview: &ArchivePreview, app_hint: &str, filename: &str) -> Option<(String, String)> {
    let host = host_arch();
    let candidates = collect_binary_candidates_from_preview(preview, app_hint);
    if let Some(top) = candidates.first() {
        if let Some(entry) = preview.entries.iter().find(|e| {
            strip_entry_rel(&e.path, preview.root_prefix.as_deref()).as_ref() == Some(top)
        }) {
            if entry.exec_kind == Some(ExecutableKind::Elf) {
                if let Some(ref bin_arch) = entry.arch {
                    if bin_arch != "unknown" && bin_arch != host {
                        return Some((bin_arch.clone(), host.to_string()));
                    }
                    if bin_arch == host {
                        return None;
                    }
                }
            }
        }
    }
    detect_filename_arch_mismatch(filename)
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

fn score_desktop_file(rel: &Path, app_hint_lower: &str) -> i32 {
    let mut score = 0i32;
    let depth = rel.components().count();
    let stem = rel
        .file_stem()
        .and_then(|n| n.to_str())
        .unwrap_or_default()
        .to_lowercase();
    let full = rel.to_string_lossy().to_lowercase();

    if !app_hint_lower.is_empty() {
        if stem == app_hint_lower {
            score += 120;
        } else if stem.contains(app_hint_lower) {
            score += 60;
        }
    }
    if depth == 1 {
        score += 70;
    } else if full.contains("share/applications") {
        score += 55;
    } else {
        score -= (depth as i32) * 10;
    }
    if stem.contains("handler") || stem.contains("url") || stem.contains("mime") {
        score -= 80;
    }
    score
}

fn walk_dir_recursive(
    root: &Path,
    canon_root: &Path,
    current: &Path,
    depth: usize,
    result: &mut DetectionResult,
    desktop_files: &mut Vec<PathBuf>,
    elf_without_exec_bit: &mut Vec<(PathBuf, Option<String>)>,
) -> Result<()> {
    if depth > MAX_SCAN_DEPTH {
        return Ok(());
    }

    for entry_res in std::fs::read_dir(current)? {
        let entry = entry_res?;
        let path = entry.path();
        let file_type = entry.file_type()?;

        if file_type.is_symlink() {
            // Allow symlinked executables inside root or bin/ if target stays inside root
            let rel = path.strip_prefix(root).unwrap_or(&path).to_path_buf();
            let in_bin_or_root =
                rel.components().count() == 1 || (rel.components().count() == 2 && rel.starts_with("bin"));
            if in_bin_or_root && !is_shared_library(&rel) {
                if let Ok(resolved) = std::fs::canonicalize(&path) {
                    if resolved.starts_with(canon_root) && resolved.is_file() && is_executable_permission(&resolved) {
                        if let Some((kind, arch)) = inspect_file_executable(&resolved) {
                            result.executables.push(rel.clone());
                            result.executable_kinds.insert(rel.clone(), kind);
                            if let Some(a) = arch {
                                result.executable_arches.insert(rel.clone(), a);
                            }
                        }
                    }
                }
            }
            continue;
        }

        if file_type.is_dir() {
            walk_dir_recursive(root, canon_root, &path, depth + 1, result, desktop_files, elf_without_exec_bit)?;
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

        if !is_shared_library(&rel) {
            if is_executable_permission(&path) {
                if let Some((kind, arch)) = inspect_file_executable(&path) {
                    result.executables.push(rel.clone());
                    result.executable_kinds.insert(rel.clone(), kind);
                    if let Some(a) = arch {
                        result.executable_arches.insert(rel.clone(), a);
                    }
                }
            } else if rel.components().count() <= 3 {
                if let Some((ExecutableKind::Elf, arch)) = inspect_file_executable(&path) {
                    elf_without_exec_bit.push((rel.clone(), arch));
                }
            }
        }

        if is_icon_file(&path) {
            result.icons.push(rel.clone());
        }

        if path.extension().and_then(|e| e.to_str()) == Some("desktop") {
            desktop_files.push(rel);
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

    if is_shared_library(rel) {
        score -= 200;
    }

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
    } else if full_lower.contains("chrome/icons/default")
        || full_lower.contains("share/icons/hicolor")
        || full_lower.contains("share/icons")
        || full_lower.contains("resources/linux")
    {
        score += 75;
    } else {
        score -= (depth as i32) * 10;
    }

    if ext == "svg" {
        score += 15;
    }
    if stem.contains("icon") || stem.contains("logo") {
        score += 20;
    }

    // Prefer higher resolution icons when encoded in filename/path
    if full_lower.contains("512") || full_lower.contains("256") || stem.ends_with("128") || full_lower.contains("128x128") {
        score += 35;
    } else if stem.ends_with("64") || full_lower.contains("64x64") {
        score += 20;
    } else if stem.ends_with("48") || full_lower.contains("48x48") {
        score += 10;
    } else if stem.ends_with("16") || full_lower.contains("16x16") {
        score -= 20;
    } else if stem.ends_with("32") || full_lower.contains("32x32") {
        score -= 10;
    }

    // Lower rank for helper/status icons (still selectable by the user)
    if stem.contains("updater")
        || stem.contains("update")
        || stem.contains("uninstall")
        || stem.contains("crash")
        || stem.contains("warning")
        || stem.contains("error")
    {
        score -= 90;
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

/// Return ranked icon candidates inside an `ArchivePreview` (original archive paths).
pub fn collect_icon_candidates_from_preview(
    preview: &ArchivePreview,
    app_hint: &str,
) -> Vec<PathBuf> {
    let hint = normalize_hint(app_hint);
    let mut cands: Vec<(i32, PathBuf)> = preview
        .entries
        .iter()
        .filter(|e| !e.is_dir && !e.is_symlink)
        .filter(|e| is_icon_file(&e.path))
        .filter_map(|e| {
            let rel = strip_entry_rel(&e.path, preview.root_prefix.as_deref())?;
            let score = score_icon(&rel, &hint);
            Some((score, e.path.clone()))
        })
        .collect();

    cands.sort_by(|(sa, pa), (sb, pb)| sb.cmp(sa).then_with(|| pa.cmp(pb)));
    cands.into_iter().map(|(_, path)| path).collect()
}

/// Single source of truth for picking the best icon inside an `ArchivePreview`.
/// Returns the **original archive entry path** (suitable for `extract_single_entry`).
pub fn select_best_icon_from_preview(preview: &ArchivePreview, app_hint: &str) -> Option<PathBuf> {
    collect_icon_candidates_from_preview(preview, app_hint)
        .into_iter()
        .next()
}

pub fn collect_binary_candidates_from_preview(
    preview: &ArchivePreview,
    app_hint: &str,
) -> Vec<PathBuf> {
    let app_lower = normalize_hint(app_hint);
    let mut cands: Vec<(PathBuf, Option<ExecutableKind>, Option<String>)> = preview
        .entries
        .iter()
        .filter(|e| (e.is_executable || e.exec_kind == Some(ExecutableKind::Elf)) && !e.is_dir && !e.is_symlink)
        .filter_map(|e| {
            let rel = strip_entry_rel(&e.path, preview.root_prefix.as_deref())?;
            if is_shared_library(&rel) {
                return None;
            }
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
    let has_root_source = preview.entries.iter().any(|e| {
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
    });
    if !has_root_source {
        return false;
    }
    let has_exec = !collect_binary_candidates_from_preview(preview, "").is_empty();
    !has_exec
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
    let mut desktop_files = Vec::new();
    let mut elf_without_exec_bit = Vec::new();

    if dir.exists() {
        let canon_root = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
        walk_dir_recursive(
            dir,
            &canon_root,
            dir,
            0,
            &mut result,
            &mut desktop_files,
            &mut elf_without_exec_bit,
        )?;
    }

    // Fallback: if archive lacked +x bits (e.g. Windows-created ZIP), use discovered ELF binaries
    if result.executables.is_empty() && !elf_without_exec_bit.is_empty() {
        for (rel, arch) in elf_without_exec_bit {
            result.executables.push(rel.clone());
            result.executable_kinds.insert(rel.clone(), ExecutableKind::Elf);
            if let Some(a) = arch {
                result.executable_arches.insert(rel, a);
            }
        }
    }

    // Rank bundled .desktop files deterministically
    let hint = dir
        .file_name()
        .and_then(|n| n.to_str())
        .map(normalize_hint)
        .unwrap_or_default();
    desktop_files.sort_by(|a, b| {
        let sa = score_desktop_file(a, &hint);
        let sb = score_desktop_file(b, &hint);
        sb.cmp(&sa).then_with(|| a.cmp(b))
    });
    for rel in desktop_files {
        if let Some(meta) = parse_desktop_file(&dir.join(&rel)) {
            result.desktop_meta = Some(meta);
            break;
        }
    }

    result.executables.sort();
    result.icons.sort();
    result.source_indicators.sort();
    result.is_source_archive = !result.source_indicators.is_empty() && result.executables.is_empty();

    Ok(result)
}
