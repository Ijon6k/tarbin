use crate::error::{Result, TarbinError};
use bzip2::read::BzDecoder;
use flate2::read::GzDecoder;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fs::File;
use std::io::{BufReader, Read};
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::{Component, Path, PathBuf};
use tar::Archive;
use xz2::read::XzDecoder;
use zip::ZipArchive;

pub const MAX_ARCHIVE_ENTRIES: usize = 250_000;
pub const MAX_EXTRACTED_BYTES: u64 = 16 * 1024 * 1024 * 1024; // 16 GiB
pub const MAX_SINGLE_ENTRY_BYTES: u64 = 10 * 1024 * 1024; // 10 MiB

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ArchiveFormat {
    TarGz,
    TarXz,
    TarZst,
    TarBz2,
    Tar,
    Zip,
}

impl ArchiveFormat {
    pub fn from_extension(path: &Path) -> Option<Self> {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .map(|s| s.to_lowercase())
            .unwrap_or_default();

        if name.ends_with(".tar.gz") || name.ends_with(".tgz") {
            Some(Self::TarGz)
        } else if name.ends_with(".tar.xz") || name.ends_with(".txz") {
            Some(Self::TarXz)
        } else if name.ends_with(".tar.zst") || name.ends_with(".tzst") {
            Some(Self::TarZst)
        } else if name.ends_with(".tar.bz2") || name.ends_with(".tbz2") || name.ends_with(".tbz") {
            Some(Self::TarBz2)
        } else if name.ends_with(".tar") {
            Some(Self::Tar)
        } else if name.ends_with(".zip") {
            Some(Self::Zip)
        } else {
            None
        }
    }

    pub fn from_path(path: &Path) -> Result<Self> {
        if let Some(fmt) = Self::from_extension(path) {
            return Ok(fmt);
        }
        if let Some(fmt) = detect_format_from_magic(path) {
            return Ok(fmt);
        }
        Err(TarbinError::UnsupportedArchive(path.to_path_buf()))
    }
}

pub fn detect_format_from_magic(path: &Path) -> Option<ArchiveFormat> {
    let mut file = File::open(path).ok()?;
    let mut header = [0u8; 262];
    let n = file.read(&mut header).ok()?;
    if n >= 2 && header[0..2] == [0x1F, 0x8B] {
        return Some(ArchiveFormat::TarGz);
    }
    if n >= 6 && header[0..6] == [0xFD, 0x37, 0x7A, 0x58, 0x5A, 0x00] {
        return Some(ArchiveFormat::TarXz);
    }
    if n >= 4 && header[0..4] == [0x28, 0xB5, 0x2F, 0xFD] {
        return Some(ArchiveFormat::TarZst);
    }
    if n >= 3 && header[0..3] == [0x42, 0x5A, 0x68] {
        return Some(ArchiveFormat::TarBz2);
    }
    if n >= 4
        && (header[0..4] == [0x50, 0x4B, 0x03, 0x04]
            || header[0..4] == [0x50, 0x4B, 0x05, 0x06]
            || header[0..4] == [0x50, 0x4B, 0x07, 0x08])
    {
        return Some(ArchiveFormat::Zip);
    }
    if n >= 262 && &header[257..262] == b"ustar" {
        return Some(ArchiveFormat::Tar);
    }
    None
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ExecutableKind {
    #[default]
    Elf,
    Script,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ArchiveEntry {
    pub path: PathBuf,
    pub size: u64,
    pub is_dir: bool,
    pub is_symlink: bool,
    #[serde(default)]
    pub is_executable: bool,
    #[serde(default)]
    pub exec_kind: Option<ExecutableKind>,
    #[serde(default)]
    pub arch: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArchivePreview {
    pub format: ArchiveFormat,
    pub total_size: u64,
    pub file_count: usize,
    pub root_prefix: Option<String>,
    pub entries: Vec<ArchiveEntry>,
}

fn open_tar_reader<'a>(path: &Path, format: ArchiveFormat) -> Result<Box<dyn Read + 'a>> {
    let file = File::open(path)?;
    let buf = BufReader::new(file);
    match format {
        ArchiveFormat::TarGz => Ok(Box::new(GzDecoder::new(buf))),
        ArchiveFormat::TarXz => Ok(Box::new(XzDecoder::new(buf))),
        ArchiveFormat::TarZst => Ok(Box::new(zstd::stream::read::Decoder::new(buf)?)),
        ArchiveFormat::TarBz2 => Ok(Box::new(BzDecoder::new(buf))),
        ArchiveFormat::Tar => Ok(Box::new(buf)),
        ArchiveFormat::Zip => Err(TarbinError::UnsupportedArchive(path.to_path_buf())),
    }
}

pub fn compute_sha256(path: &Path) -> Result<String> {
    let file = File::open(path)?;
    let mut reader = BufReader::new(file);
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let n = reader.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

pub fn verify_sha256(path: &Path, expected_hex: &str) -> Result<()> {
    let actual = compute_sha256(path)?;
    let expected = expected_hex.trim().to_lowercase();
    if actual != expected {
        return Err(TarbinError::ChecksumMismatch { expected, actual });
    }
    Ok(())
}

fn normal_components(path: &Path) -> Vec<String> {
    path.components()
        .filter_map(|c| match c {
            Component::Normal(p) => Some(p.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect()
}

fn compute_root_prefix(
    top_components: &BTreeSet<String>,
    saw_nested_under_top: bool,
    saw_root_file: bool,
) -> Option<String> {
    if top_components.len() == 1 && saw_nested_under_top && !saw_root_file {
        top_components.iter().next().cloned()
    } else {
        None
    }
}

pub fn inspect_executable_header(header: &[u8]) -> Option<(ExecutableKind, Option<String>)> {
    if header.len() >= 4 && header[0..4] == [0x7F, b'E', b'L', b'F'] {
        let arch = if header.len() >= 20 {
            let is_little_endian = header[5] == 1;
            let e_machine = if is_little_endian {
                u16::from_le_bytes([header[18], header[19]])
            } else {
                u16::from_be_bytes([header[18], header[19]])
            };
            let arch_str = match e_machine {
                0x3E => "x86_64",
                0xB7 => "aarch64",
                0x03 => "x86",
                0x28 => "arm",
                0xF3 => "riscv64",
                _ => "unknown",
            };
            Some(arch_str.to_string())
        } else {
            None
        };
        return Some((ExecutableKind::Elf, arch));
    }
    if header.len() >= 2 && header[0..2] == *b"#!" {
        return Some((ExecutableKind::Script, None));
    }
    None
}

fn read_header_from_reader<R: Read>(reader: &mut R) -> Vec<u8> {
    let mut buf = [0u8; 20];
    let mut read_total = 0;
    while read_total < buf.len() {
        match reader.read(&mut buf[read_total..]) {
            Ok(0) => break,
            Ok(n) => read_total += n,
            Err(_) => break,
        }
    }
    buf[..read_total].to_vec()
}

pub fn preview_archive(path: &Path) -> Result<ArchivePreview> {
    let format = ArchiveFormat::from_path(path)?;
    if format == ArchiveFormat::Zip {
        return preview_zip(path);
    }

    let reader = open_tar_reader(path, format)?;
    let mut archive = Archive::new(reader);

    let mut entries = Vec::new();
    let mut total_size = 0u64;
    let mut file_count = 0usize;
    let mut top_components = BTreeSet::new();
    let mut saw_nested = false;
    let mut saw_root_file = false;

    for (idx, entry_res) in archive.entries()?.enumerate() {
        if idx >= MAX_ARCHIVE_ENTRIES {
            return Err(TarbinError::ArchiveLimitExceeded(format!(
                "Archive contains more than {} entries",
                MAX_ARCHIVE_ENTRIES
            )));
        }
        let mut entry = entry_res.map_err(|e| TarbinError::CorruptArchive(e.to_string()))?;
        let rel_path = entry
            .path()
            .map_err(|e| TarbinError::CorruptArchive(e.to_string()))?
            .into_owned();
        let size = entry
            .header()
            .size()
            .map_err(|e| TarbinError::CorruptArchive(e.to_string()))?;
        let entry_type = entry.header().entry_type();
        let is_dir = entry_type.is_dir();
        let is_symlink = entry_type.is_symlink();
        let has_exec_mode = !is_dir
            && !is_symlink
            && !entry_type.is_hard_link()
            && entry
                .header()
                .mode()
                .map(|m| m & 0o111 != 0)
                .unwrap_or(false);

        let parts = normal_components(&rel_path);
        if let Some(first) = parts.first() {
            top_components.insert(first.clone());
            if parts.len() > 1 {
                saw_nested = true;
            } else if !is_dir {
                saw_root_file = true;
            }
        }

        // Check header if executable bit is set, OR if file is near top-level (for missing +x fallback)
        let should_inspect_header = !is_dir
            && !is_symlink
            && !entry_type.is_hard_link()
            && size >= 2
            && (has_exec_mode || (parts.len() <= 3 && size >= 64));

        let (is_executable, exec_kind, arch) = if should_inspect_header {
            let hdr = read_header_from_reader(&mut entry);
            if let Some((kind, arch)) = inspect_executable_header(&hdr) {
                if has_exec_mode || kind == ExecutableKind::Elf {
                    (has_exec_mode, Some(kind), arch)
                } else {
                    (false, None, None)
                }
            } else {
                (false, None, None)
            }
        } else {
            (false, None, None)
        };

        if !is_dir {
            total_size = total_size.saturating_add(size);
            file_count += 1;
        }

        entries.push(ArchiveEntry {
            path: rel_path,
            size,
            is_dir,
            is_symlink,
            is_executable,
            exec_kind,
            arch,
        });
    }

    let root_prefix = compute_root_prefix(&top_components, saw_nested, saw_root_file);

    Ok(ArchivePreview {
        format,
        total_size,
        file_count,
        root_prefix,
        entries,
    })
}

fn preview_zip(path: &Path) -> Result<ArchivePreview> {
    let file = File::open(path)?;
    let mut zip = ZipArchive::new(BufReader::new(file))?;

    if zip.len() > MAX_ARCHIVE_ENTRIES {
        return Err(TarbinError::ArchiveLimitExceeded(format!(
            "Archive contains more than {} entries",
            MAX_ARCHIVE_ENTRIES
        )));
    }

    let mut entries = Vec::new();
    let mut total_size = 0u64;
    let mut file_count = 0usize;
    let mut top_components = BTreeSet::new();
    let mut saw_nested = false;
    let mut saw_root_file = false;

    for i in 0..zip.len() {
        let mut entry = match zip.by_index(i) {
            Ok(e) => e,
            Err(zip::result::ZipError::UnsupportedArchive(msg))
                if msg.to_lowercase().contains("password") || msg.to_lowercase().contains("encrypt") =>
            {
                return Err(TarbinError::CorruptArchive(
                    "Encrypted ZIP archives are not supported".to_string(),
                ));
            }
            Err(e) => return Err(e.into()),
        };

        let rel_path = PathBuf::from(entry.name());
        let size = entry.size();
        let is_dir = entry.is_dir();
        let is_symlink = entry.is_symlink();
        let has_exec_mode = !is_dir
            && !is_symlink
            && entry
                .unix_mode()
                .map(|m| m & 0o111 != 0)
                .unwrap_or(false);

        let parts = normal_components(&rel_path);
        if let Some(first) = parts.first() {
            top_components.insert(first.clone());
            if parts.len() > 1 {
                saw_nested = true;
            } else if !is_dir {
                saw_root_file = true;
            }
        }

        let should_inspect_header =
            !is_dir && !is_symlink && size >= 2 && (has_exec_mode || (parts.len() <= 3 && size >= 64));

        let (is_executable, exec_kind, arch) = if should_inspect_header {
            let hdr = read_header_from_reader(&mut entry);
            if let Some((kind, arch)) = inspect_executable_header(&hdr) {
                if has_exec_mode || kind == ExecutableKind::Elf {
                    (has_exec_mode, Some(kind), arch)
                } else {
                    (false, None, None)
                }
            } else {
                (false, None, None)
            }
        } else {
            (false, None, None)
        };

        if !is_dir {
            total_size = total_size.saturating_add(size);
            file_count += 1;
        }

        entries.push(ArchiveEntry {
            path: rel_path,
            size,
            is_dir,
            is_symlink,
            is_executable,
            exec_kind,
            arch,
        });
    }

    let root_prefix = compute_root_prefix(&top_components, saw_nested, saw_root_file);

    Ok(ArchivePreview {
        format: ArchiveFormat::Zip,
        total_size,
        file_count,
        root_prefix,
        entries,
    })
}

fn sanitize_rel_path(path: &Path) -> Result<PathBuf> {
    let mut clean = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::Normal(p) => clean.push(p),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(TarbinError::PathTraversal(path.to_path_buf()));
            }
        }
    }
    Ok(clean)
}

fn validate_symlink_target(link_rel: &Path, target: &Path) -> Result<()> {
    if target.is_absolute() {
        return Err(TarbinError::UnsafeSymlink {
            link: link_rel.to_path_buf(),
            target: target.to_path_buf(),
        });
    }
    let mut depth: isize = link_rel
        .parent()
        .map(|p| p.components().filter(|c| matches!(c, Component::Normal(_))).count() as isize)
        .unwrap_or(0);

    for comp in target.components() {
        match comp {
            Component::Normal(_) => depth += 1,
            Component::CurDir => {}
            Component::ParentDir => {
                depth -= 1;
                if depth < 0 {
                    return Err(TarbinError::UnsafeSymlink {
                        link: link_rel.to_path_buf(),
                        target: target.to_path_buf(),
                    });
                }
            }
            Component::RootDir | Component::Prefix(_) => {
                return Err(TarbinError::UnsafeSymlink {
                    link: link_rel.to_path_buf(),
                    target: target.to_path_buf(),
                });
            }
        }
    }
    Ok(())
}

fn promote_single_root_dir(staging: &Path) -> Result<()> {
    let entries: Vec<_> = std::fs::read_dir(staging)?.collect::<std::result::Result<_, _>>()?;
    if entries.len() != 1 {
        return Ok(());
    }
    let sole = &entries[0];
    let file_type = sole.file_type()?;
    if !file_type.is_dir() || file_type.is_symlink() {
        return Ok(());
    }
    let sole_path = sole.path();
    let temp_root = staging.join(format!(".tarbin-promote-{}", std::process::id()));
    std::fs::rename(&sole_path, &temp_root)?;
    for child in std::fs::read_dir(&temp_root)? {
        let child = child?;
        let dest = staging.join(child.file_name());
        std::fs::rename(child.path(), dest)?;
    }
    let _ = std::fs::remove_dir(&temp_root);
    Ok(())
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if file_type.is_symlink() {
            let target = std::fs::read_link(&from)?;
            symlink(target, &to)?;
        } else if file_type.is_dir() {
            copy_dir_recursive(&from, &to)?;
        } else {
            std::fs::copy(&from, &to)?;
            if let Ok(meta) = std::fs::metadata(&from) {
                let _ = std::fs::set_permissions(&to, meta.permissions());
            }
        }
    }
    Ok(())
}

fn move_dir(src: &Path, dst: &Path) -> Result<()> {
    match std::fs::rename(src, dst) {
        Ok(()) => Ok(()),
        Err(e) if e.raw_os_error() == Some(18) /* EXDEV */ => {
            copy_dir_recursive(src, dst)?;
            std::fs::remove_dir_all(src)?;
            Ok(())
        }
        Err(e) => Err(e.into()),
    }
}

pub fn extract_archive(path: &Path, dest: &Path, strip_root: bool) -> Result<u64> {
    let format = ArchiveFormat::from_path(path)?;

    let parent = dest.parent().unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent)?;
    let staging_name = format!(
        ".tarbin-staging-{}-{}",
        dest.file_name().and_then(|n| n.to_str()).unwrap_or("app"),
        std::process::id()
    );
    let staging = parent.join(staging_name);
    if staging.exists() {
        let _ = std::fs::remove_dir_all(&staging);
    }
    std::fs::create_dir_all(&staging)?;

    // Single-pass extraction directly into staging!
    let extract_res = if format == ArchiveFormat::Zip {
        extract_zip(path, &staging)
    } else {
        extract_tar(path, format, &staging)
    };

    match extract_res {
        Ok((total_bytes, file_count)) => {
            if file_count == 0 {
                let _ = std::fs::remove_dir_all(&staging);
                return Err(TarbinError::EmptyArchive);
            }
            if strip_root {
                if let Err(e) = promote_single_root_dir(&staging) {
                    let _ = std::fs::remove_dir_all(&staging);
                    return Err(e);
                }
            }
            if dest.exists() {
                std::fs::remove_dir_all(dest)?;
            }
            move_dir(&staging, dest)?;
            Ok(total_bytes)
        }
        Err(e) => {
            let _ = std::fs::remove_dir_all(&staging);
            Err(e)
        }
    }
}

fn extract_tar(path: &Path, format: ArchiveFormat, dest: &Path) -> Result<(u64, usize)> {
    let reader = open_tar_reader(path, format)?;
    let mut archive = Archive::new(reader);
    let mut total_bytes = 0u64;
    let mut file_count = 0usize;
    let mut entry_count = 0usize;

    for entry_res in archive.entries()? {
        entry_count += 1;
        if entry_count > MAX_ARCHIVE_ENTRIES {
            return Err(TarbinError::ArchiveLimitExceeded(format!(
                "Archive contains more than {} entries",
                MAX_ARCHIVE_ENTRIES
            )));
        }

        let mut entry = entry_res.map_err(|e| TarbinError::CorruptArchive(e.to_string()))?;
        let raw_path = entry
            .path()
            .map_err(|e| TarbinError::CorruptArchive(e.to_string()))?
            .into_owned();
        let clean_rel = sanitize_rel_path(&raw_path)?;
        if clean_rel.as_os_str().is_empty() {
            continue;
        }

        let target_path = dest.join(&clean_rel);
        if let Some(parent) = target_path.parent() {
            std::fs::create_dir_all(parent)?;
        }

        let entry_type = entry.header().entry_type();
        let size = entry
            .header()
            .size()
            .map_err(|e| TarbinError::CorruptArchive(e.to_string()))?;

        if !entry_type.is_dir() {
            total_bytes = total_bytes.saturating_add(size);
            if total_bytes > MAX_EXTRACTED_BYTES {
                return Err(TarbinError::ArchiveLimitExceeded(
                    "Extracted size exceeds 16 GiB safety limit".to_string(),
                ));
            }
            file_count += 1;
        }

        if entry_type.is_symlink() {
            if let Ok(Some(link_target)) = entry.link_name() {
                validate_symlink_target(&clean_rel, &link_target)?;
                if target_path.exists() || target_path.is_symlink() {
                    let _ = std::fs::remove_file(&target_path);
                }
                symlink(&*link_target, &target_path)?;
                continue;
            }
            continue;
        }

        if entry_type.is_hard_link() {
            if let Ok(Some(link_target)) = entry.link_name() {
                let clean_link = sanitize_rel_path(&link_target)?;
                let abs_link = dest.join(&clean_link);
                if abs_link.exists() {
                    if target_path.exists() || target_path.is_symlink() {
                        let _ = std::fs::remove_file(&target_path);
                    }
                    std::fs::hard_link(&abs_link, &target_path)?;
                }
            }
            continue;
        }

        entry.unpack(&target_path)?;

        // Ensure extracted directories remain writable/traversable for the user
        if entry_type.is_dir() {
            if let Ok(meta) = std::fs::metadata(&target_path) {
                let mode = meta.permissions().mode();
                if mode & 0o700 != 0o700 {
                    let _ = std::fs::set_permissions(
                        &target_path,
                        std::fs::Permissions::from_mode(mode | 0o700),
                    );
                }
            }
        }
    }

    Ok((total_bytes, file_count))
}

fn extract_zip(path: &Path, dest: &Path) -> Result<(u64, usize)> {
    let file = File::open(path)?;
    let mut zip = ZipArchive::new(BufReader::new(file))?;
    if zip.len() > MAX_ARCHIVE_ENTRIES {
        return Err(TarbinError::ArchiveLimitExceeded(format!(
            "Archive contains more than {} entries",
            MAX_ARCHIVE_ENTRIES
        )));
    }

    let mut total_bytes = 0u64;
    let mut file_count = 0usize;

    for i in 0..zip.len() {
        let mut entry = match zip.by_index(i) {
            Ok(e) => e,
            Err(zip::result::ZipError::UnsupportedArchive(msg))
                if msg.to_lowercase().contains("password") || msg.to_lowercase().contains("encrypt") =>
            {
                return Err(TarbinError::CorruptArchive(
                    "Encrypted ZIP archives are not supported".to_string(),
                ));
            }
            Err(e) => return Err(e.into()),
        };

        let raw_path = PathBuf::from(entry.name());
        let clean_rel = sanitize_rel_path(&raw_path)?;
        if clean_rel.as_os_str().is_empty() {
            continue;
        }

        let target_path = dest.join(&clean_rel);
        if entry.is_dir() {
            std::fs::create_dir_all(&target_path)?;
            continue;
        }

        if let Some(parent) = target_path.parent() {
            std::fs::create_dir_all(parent)?;
        }

        if entry.is_symlink() {
            let mut target_str = String::new();
            entry
                .by_ref()
                .take(4096)
                .read_to_string(&mut target_str)
                .map_err(|e| TarbinError::CorruptArchive(e.to_string()))?;
            let link_target = PathBuf::from(target_str.trim());
            validate_symlink_target(&clean_rel, &link_target)?;
            if target_path.exists() || target_path.is_symlink() {
                let _ = std::fs::remove_file(&target_path);
            }
            symlink(&link_target, &target_path)?;
            file_count += 1;
            continue;
        }

        let mut out_file = File::create(&target_path)?;
        let written = std::io::copy(&mut entry, &mut out_file)?;
        total_bytes = total_bytes.saturating_add(written);
        if total_bytes > MAX_EXTRACTED_BYTES {
            return Err(TarbinError::ArchiveLimitExceeded(
                "Extracted size exceeds 16 GiB safety limit".to_string(),
            ));
        }
        file_count += 1;

        if let Some(mode) = entry.unix_mode() {
            let _ = std::fs::set_permissions(&target_path, std::fs::Permissions::from_mode(mode));
        }
    }

    Ok((total_bytes, file_count))
}

pub fn extract_single_entry(archive_path: &Path, entry_path: &Path) -> Result<Option<Vec<u8>>> {
    let format = ArchiveFormat::from_path(archive_path)?;
    if format == ArchiveFormat::Zip {
        let file = File::open(archive_path)?;
        let mut zip = ZipArchive::new(BufReader::new(file))?;
        let target_str = entry_path.to_string_lossy();
        if let Ok(entry) = zip.by_name(&target_str) {
            let mut buf = Vec::new();
            entry.take(MAX_SINGLE_ENTRY_BYTES).read_to_end(&mut buf)?;
            return Ok(Some(buf));
        }
        return Ok(None);
    }

    let reader = open_tar_reader(archive_path, format)?;
    let mut archive = Archive::new(reader);

    for entry_res in archive.entries()? {
        let entry = entry_res.map_err(|e| TarbinError::CorruptArchive(e.to_string()))?;
        let raw_path = entry
            .path()
            .map_err(|e| TarbinError::CorruptArchive(e.to_string()))?
            .into_owned();
        if raw_path == entry_path {
            let mut buf = Vec::new();
            entry.take(MAX_SINGLE_ENTRY_BYTES).read_to_end(&mut buf)?;
            return Ok(Some(buf));
        }
    }
    Ok(None)
}
