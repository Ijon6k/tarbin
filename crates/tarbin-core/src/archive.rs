use crate::error::{Result, TarbinError};
use flate2::read::GzDecoder;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fs::File;
use std::io::{BufReader, Read};
use std::os::unix::fs::PermissionsExt;
use std::path::{Component, Path, PathBuf};
use tar::Archive;
use xz2::read::XzDecoder;
use zip::ZipArchive;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ArchiveFormat {
    TarGz,
    TarXz,
    TarZst,
    Zip,
}

impl ArchiveFormat {
    pub fn from_path(path: &Path) -> Result<Self> {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .map(|s| s.to_lowercase())
            .unwrap_or_default();

        if name.ends_with(".tar.gz") || name.ends_with(".tgz") {
            Ok(Self::TarGz)
        } else if name.ends_with(".tar.xz") || name.ends_with(".txz") {
            Ok(Self::TarXz)
        } else if name.ends_with(".tar.zst") || name.ends_with(".tzst") {
            Ok(Self::TarZst)
        } else if name.ends_with(".zip") {
            Ok(Self::Zip)
        } else {
            Err(TarbinError::UnsupportedArchive(path.to_path_buf()))
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArchiveEntry {
    pub path: PathBuf,
    pub size: u64,
    pub is_dir: bool,
    pub is_symlink: bool,
    #[serde(default)]
    pub is_executable: bool,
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

    for entry_res in archive.entries()? {
        let entry = entry_res?;
        let rel_path = entry.path()?.into_owned();
        let size = entry.header().size()?;
        let entry_type = entry.header().entry_type();
        let is_dir = entry_type.is_dir();
        let is_symlink = entry_type.is_symlink();
        let is_executable = !is_dir
            && !is_symlink
            && entry
                .header()
                .mode()
                .map(|m| m & 0o111 != 0)
                .unwrap_or(false);

        if let Some(Component::Normal(first)) = rel_path.components().next() {
            top_components.insert(first.to_string_lossy().into_owned());
        }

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
        });
    }

    let root_prefix = if top_components.len() == 1 {
        top_components.into_iter().next()
    } else {
        None
    };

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

    let mut entries = Vec::new();
    let mut total_size = 0u64;
    let mut file_count = 0usize;
    let mut top_components = BTreeSet::new();

    for i in 0..zip.len() {
        let entry = zip.by_index(i)?;
        let rel_path = PathBuf::from(entry.name());
        let size = entry.size();
        let is_dir = entry.is_dir();
        let is_symlink = entry.is_symlink();
        let is_executable = !is_dir
            && !is_symlink
            && entry
                .unix_mode()
                .map(|m| m & 0o111 != 0)
                .unwrap_or(false);

        if let Some(Component::Normal(first)) = rel_path.components().next() {
            top_components.insert(first.to_string_lossy().into_owned());
        }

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
        });
    }

    let root_prefix = if top_components.len() == 1 {
        top_components.into_iter().next()
    } else {
        None
    };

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

pub fn extract_archive(path: &Path, dest: &Path, strip_root: bool) -> Result<u64> {
    let format = ArchiveFormat::from_path(path)?;
    let root_prefix = if strip_root {
        preview_archive(path)?.root_prefix
    } else {
        None
    };

    if dest.exists() {
        std::fs::remove_dir_all(dest)?;
    }
    std::fs::create_dir_all(dest)?;

    if format == ArchiveFormat::Zip {
        return extract_zip(path, dest, root_prefix.as_deref());
    }

    let reader = open_tar_reader(path, format)?;
    let mut archive = Archive::new(reader);
    let mut total_bytes = 0u64;

    for entry_res in archive.entries()? {
        let mut entry = entry_res?;
        let raw_path = entry.path()?.into_owned();
        let clean_rel = sanitize_rel_path(&raw_path)?;

        let target_rel = if let Some(ref prefix) = root_prefix {
            match clean_rel.strip_prefix(prefix) {
                Ok(stripped) if !stripped.as_os_str().is_empty() => stripped.to_path_buf(),
                Ok(_) => continue,
                Err(_) => clean_rel,
            }
        } else {
            clean_rel
        };

        if target_rel.as_os_str().is_empty() {
            continue;
        }

        let target_path = dest.join(&target_rel);
        if let Some(parent) = target_path.parent() {
            std::fs::create_dir_all(parent)?;
        }

        let size = entry.header().size()?;
        if !entry.header().entry_type().is_dir() {
            total_bytes = total_bytes.saturating_add(size);
        }

        entry.unpack(&target_path)?;
    }

    Ok(total_bytes)
}

fn extract_zip(path: &Path, dest: &Path, root_prefix: Option<&str>) -> Result<u64> {
    let file = File::open(path)?;
    let mut zip = ZipArchive::new(BufReader::new(file))?;
    let mut total_bytes = 0u64;

    for i in 0..zip.len() {
        let mut entry = zip.by_index(i)?;
        let raw_path = PathBuf::from(entry.name());
        let clean_rel = sanitize_rel_path(&raw_path)?;

        let target_rel = if let Some(prefix) = root_prefix {
            match clean_rel.strip_prefix(prefix) {
                Ok(stripped) if !stripped.as_os_str().is_empty() => stripped.to_path_buf(),
                Ok(_) => continue,
                Err(_) => clean_rel,
            }
        } else {
            clean_rel
        };

        if target_rel.as_os_str().is_empty() {
            continue;
        }

        let target_path = dest.join(&target_rel);
        if entry.is_dir() {
            std::fs::create_dir_all(&target_path)?;
            continue;
        }

        if let Some(parent) = target_path.parent() {
            std::fs::create_dir_all(parent)?;
        }

        let mut out_file = File::create(&target_path)?;
        let written = std::io::copy(&mut entry, &mut out_file)?;
        total_bytes = total_bytes.saturating_add(written);

        if let Some(mode) = entry.unix_mode() {
            let _ = std::fs::set_permissions(&target_path, std::fs::Permissions::from_mode(mode));
        }
    }

    Ok(total_bytes)
}

pub fn extract_single_entry(archive_path: &Path, entry_path: &Path) -> Result<Option<Vec<u8>>> {
    let format = ArchiveFormat::from_path(archive_path)?;
    if format == ArchiveFormat::Zip {
        let file = File::open(archive_path)?;
        let mut zip = ZipArchive::new(BufReader::new(file))?;
        let target_str = entry_path.to_string_lossy();
        if let Ok(mut entry) = zip.by_name(&target_str) {
            let mut buf = Vec::new();
            entry.read_to_end(&mut buf)?;
            return Ok(Some(buf));
        }
        return Ok(None);
    }

    let reader = open_tar_reader(archive_path, format)?;
    let mut archive = Archive::new(reader);

    for entry_res in archive.entries()? {
        let mut entry = entry_res?;
        let raw_path = entry.path()?.into_owned();
        if raw_path == entry_path {
            let mut buf = Vec::new();
            entry.read_to_end(&mut buf)?;
            return Ok(Some(buf));
        }
    }
    Ok(None)
}
