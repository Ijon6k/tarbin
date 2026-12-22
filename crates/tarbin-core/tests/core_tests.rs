use flate2::write::GzEncoder;
use flate2::Compression;
use std::collections::BTreeMap;
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use tar::Builder;
use tarbin_core::{
    collect_binary_candidates_from_preview, collect_icon_candidates_from_preview, compare_semver,
    detect_arch_mismatch, detect_filename_arch_mismatch, detect_format_from_magic, extract_archive,
    has_source_build_files, preview_archive, rank_detection, scan_directory,
    select_best_icon_from_preview, AppSettingsUpdate, ArchiveFormat, HistoryAction,
    InstallOptions, Registry, TarbinManager, TarbinPaths,
};
use zip::write::SimpleFileOptions;
use zip::ZipWriter;

fn fake_elf_x86_64() -> Vec<u8> {
    let mut bytes = vec![0u8; 64];
    bytes[0..4].copy_from_slice(&[0x7F, b'E', b'L', b'F']);
    bytes[4] = 2; // 64-bit
    bytes[5] = 1; // little-endian
    bytes[18..20].copy_from_slice(&0x3Eu16.to_le_bytes()); // x86_64
    bytes
}

fn temp_test_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("tarbin-test-{}-{}", name, std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn make_tar_gz_app(dest: &Path, version_tag: &str) {
    let file = File::create(dest).unwrap();
    let enc = GzEncoder::new(file, Compression::default());
    let mut builder = Builder::new(enc);

    let mut append_file = |path: &str, data: &[u8], mode: u32| {
        let mut header = tar::Header::new_gnu();
        header.set_size(data.len() as u64);
        header.set_mode(mode);
        header.set_cksum();
        builder.append_data(&mut header, path, data).unwrap();
    };

    let elf = fake_elf_x86_64();
    // Helper binary that sorts earlier alphabetically ("bun")
    append_file("myapp-1.0/bun", &elf, 0o755);
    // Main binary matching app name
    append_file("myapp-1.0/myapp", &elf, 0o755);
    // Distractor icon inside extensions/sponsors
    append_file("myapp-1.0/extensions/sponsors/aaa.png", b"PNG", 0o644);
    // Real icon at root
    append_file("myapp-1.0/myapp.png", b"PNG", 0o644);
    // Bundled .desktop file with StartupWMClass
    let desktop = format!(
        "[Desktop Entry]\nName=MyApp\nComment=My Test App {}\nStartupWMClass=com.example.myapp\nCategories=Development;\n",
        version_tag
    );
    append_file("myapp-1.0/com.example.myapp.desktop", desktop.as_bytes(), 0o644);

    builder.finish().unwrap();
}

fn make_zip_app(dest: &Path) {
    let file = File::create(dest).unwrap();
    let mut zip = ZipWriter::new(file);
    let exec_opts = SimpleFileOptions::default().unix_permissions(0o755);
    let file_opts = SimpleFileOptions::default().unix_permissions(0o644);

    zip.start_file("ziptool-1.0/ziptool", exec_opts).unwrap();
    zip.write_all(&fake_elf_x86_64()).unwrap();

    zip.start_file("ziptool-1.0/ziptool.png", file_opts).unwrap();
    zip.write_all(b"PNG").unwrap();

    zip.finish().unwrap();
}

#[test]
fn test_install_update_settings_rollback_uninstall_lifecycle() {
    let root = temp_test_dir("lifecycle");
    let paths = TarbinPaths {
        data_dir: root.join("data"),
        apps_dir: root.join("data/apps"),
        backups_dir: root.join("data/backups"),
        registry_file: root.join("data/registry.json"),
        bin_dir: root.join("bin"),
        applications_dir: root.join("applications"),
    };

    let v1_archive = root.join("myapp-1.0.0.tar.gz");
    let v2_archive = root.join("myapp-2.0.0.tar.gz");
    make_tar_gz_app(&v1_archive, "v1");
    make_tar_gz_app(&v2_archive, "v2");

    // Preview check
    let preview = preview_archive(&v1_archive).unwrap();
    assert_eq!(preview.format, ArchiveFormat::TarGz);
    assert_eq!(preview.root_prefix.as_deref(), Some("myapp-1.0"));
    assert_eq!(preview.file_count, 5);

    let mut mgr = TarbinManager::with_paths(paths.clone()).unwrap();

    // Install v1
    let mut opts = InstallOptions::new(&v1_archive);
    opts.name = Some("MyApp".to_string());
    opts.command_name = Some("myapp".to_string());
    opts.version = Some("1.0.0".to_string());
    let rec = mgr.install(opts).unwrap();

    // Smart ranking picked "myapp" instead of "bun", and "myapp.png" instead of "extensions/sponsors/aaa.png"
    assert_eq!(rec.binary_rel_path, PathBuf::from("myapp"));
    assert!(rec.icon_path.as_ref().unwrap().ends_with("myapp.png"));
    assert!(rec.symlink_path.as_ref().unwrap().exists());

    // Bundled .desktop StartupWMClass and Comment were preserved
    let desktop_content =
        std::fs::read_to_string(rec.desktop_file_path.as_ref().unwrap()).unwrap();
    assert!(desktop_content.contains("StartupWMClass=com.example.myapp"));
    assert!(desktop_content.contains("Comment=My Test App v1"));

    // Update to v2
    let mut up_opts = InstallOptions::new(&v2_archive);
    up_opts.version = Some("2.0.0".to_string());
    let updated = mgr.update("MyApp", up_opts).unwrap();
    assert_eq!(updated.version, "2.0.0");
    assert!(updated.has_backup);
    assert_eq!(updated.backup_version.as_deref(), Some("1.0.0"));

    // Edit settings
    let mut env = BTreeMap::new();
    env.insert("FOO".to_string(), "BAR".to_string());
    let edited = mgr
        .update_app_settings(
            "MyApp",
            AppSettingsUpdate {
                category: Some("Graphics".to_string()),
                custom_icon: None,
                launch_args: vec!["--flag".to_string()],
                env_vars: env,
            },
        )
        .unwrap();
    assert_eq!(edited.category, "Graphics");
    let edited_desktop =
        std::fs::read_to_string(edited.desktop_file_path.as_ref().unwrap()).unwrap();
    assert!(edited_desktop.contains("Categories=Graphics;"));
    assert!(edited_desktop.contains("FOO=BAR"));
    assert!(edited_desktop.contains("--flag"));

    // Rollback to v1
    let rolled = mgr.rollback("MyApp").unwrap();
    assert_eq!(rolled.version, "1.0.0");
    assert!(!rolled.has_backup);

    // Uninstall cleanly
    mgr.uninstall("MyApp").unwrap();
    assert!(mgr.get_app("MyApp").is_none());
    assert!(!paths.apps_dir.join("MyApp").exists());
    assert!(!paths.bin_dir.join("myapp").exists());

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn test_zip_preview_and_install() {
    let root = temp_test_dir("zip");
    let paths = TarbinPaths {
        data_dir: root.join("data"),
        apps_dir: root.join("data/apps"),
        backups_dir: root.join("data/backups"),
        registry_file: root.join("data/registry.json"),
        bin_dir: root.join("bin"),
        applications_dir: root.join("applications"),
    };

    let zip_path = root.join("ziptool-1.0.zip");
    make_zip_app(&zip_path);

    let preview = preview_archive(&zip_path).unwrap();
    assert_eq!(preview.format, ArchiveFormat::Zip);
    assert_eq!(preview.file_count, 2);

    let mut mgr = TarbinManager::with_paths(paths).unwrap();
    let mut opts = InstallOptions::new(&zip_path);
    opts.name = Some("ZipTool".to_string());
    opts.command_name = Some("ziptool".to_string());
    opts.cli_only = true;
    let rec = mgr.install(opts).unwrap();
    assert_eq!(rec.binary_rel_path, PathBuf::from("ziptool"));
    assert!(rec.desktop_file_path.is_none());
    assert!(rec.symlink_path.as_ref().unwrap().exists());

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn test_arch_mismatch_and_ranking() {
    if std::env::consts::ARCH == "x86_64" {
        assert!(detect_filename_arch_mismatch("RSCode-linux-arm64.tar.gz").is_some());
        assert!(detect_filename_arch_mismatch("RSCode-linux-x86_64.tar.gz").is_none());
    }

    let root = temp_test_dir("rank");
    std::fs::write(root.join("bun"), fake_elf_x86_64()).unwrap();
    std::fs::write(root.join("rscode"), fake_elf_x86_64()).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(root.join("bun"), std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::set_permissions(root.join("rscode"), std::fs::Permissions::from_mode(0o755))
            .unwrap();
    }

    let mut det = scan_directory(&root).unwrap();
    rank_detection(&mut det, "rscode");
    assert_eq!(det.executables.first().unwrap(), &PathBuf::from("rscode"));

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn test_shebang_scripts_nested_source_files_and_dot_slash_prefix() {
    let root = temp_test_dir("universal");
    let paths = TarbinPaths {
        data_dir: root.join("data"),
        apps_dir: root.join("data/apps"),
        backups_dir: root.join("data/backups"),
        registry_file: root.join("data/registry.json"),
        bin_dir: root.join("bin"),
        applications_dir: root.join("applications"),
    };

    let archive_path = root.join("coolapp-1.2.3-linux-x64.tar.gz");
    {
        let file = File::create(&archive_path).unwrap();
        let enc = GzEncoder::new(file, Compression::default());
        let mut builder = Builder::new(enc);

        let mut append_file = |path: &str, data: &[u8], mode: u32| {
            let mut header = tar::Header::new_gnu();
            header.set_size(data.len() as u64);
            header.set_mode(mode);
            header.set_cksum();
            builder.append_data(&mut header, path, data).unwrap();
        };

        let elf = fake_elf_x86_64();
        append_file("./coolapp-x64/coolapp", &elf, 0o755);
        append_file("./coolapp-x64/bun", &elf, 0o755);
        append_file(
            "./coolapp-x64/bin/coolapp",
            b"#!/usr/bin/env sh\necho hi\n",
            0o755,
        );
        // Executable .wasm and nested package.json should not pollute candidates or trigger source warning
        append_file(
            "./coolapp-x64/resources/app/node_modules/pkg/tree.wasm",
            b"\x00asm\x01\x00\x00\x00",
            0o755,
        );
        append_file(
            "./coolapp-x64/resources/app/node_modules/pkg/package.json",
            b"{}",
            0o644,
        );
        builder.finish().unwrap();
    }

    let preview = preview_archive(&archive_path).unwrap();
    assert_eq!(preview.root_prefix.as_deref(), Some("coolapp-x64"));
    assert!(!has_source_build_files(&preview));

    let cands = collect_binary_candidates_from_preview(&preview, "coolapp");
    // Native ELF binary ranks first, script in bin/ is also a valid candidate
    assert_eq!(cands.first().unwrap(), &PathBuf::from("coolapp"));
    assert!(cands.contains(&PathBuf::from("bin/coolapp")));
    // .wasm is not a runnable binary
    assert!(!cands.iter().any(|p| p.to_string_lossy().contains("wasm")));

    // Installing with explicit script selection (bin/coolapp) must succeed!
    let mut mgr = TarbinManager::with_paths(paths).unwrap();
    let mut opts = InstallOptions::new(&archive_path);
    opts.name = Some("CoolApp".to_string());
    opts.command_name = Some("coolapp".to_string());
    opts.binary_rel_path = Some(PathBuf::from("bin/coolapp"));
    let rec = mgr.install(opts).unwrap();
    assert_eq!(rec.binary_rel_path, PathBuf::from("bin/coolapp"));
    let desktop = std::fs::read_to_string(rec.desktop_file_path.as_ref().unwrap()).unwrap();
    assert!(desktop.contains("%U"));

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn test_flat_archive_without_root_dir_and_failed_install_cleanup() {
    let root = temp_test_dir("flat");
    let paths = TarbinPaths {
        data_dir: root.join("data"),
        apps_dir: root.join("data/apps"),
        backups_dir: root.join("data/backups"),
        registry_file: root.join("data/registry.json"),
        bin_dir: root.join("bin"),
        applications_dir: root.join("applications"),
    };

    // Archive with multiple top-level entries (no single root folder) + script-only app
    let flat_path = root.join("scripttool-0.1.0.tar.gz");
    {
        let file = File::create(&flat_path).unwrap();
        let enc = GzEncoder::new(file, Compression::default());
        let mut builder = Builder::new(enc);
        let mut append_file = |path: &str, data: &[u8], mode: u32| {
            let mut header = tar::Header::new_gnu();
            header.set_size(data.len() as u64);
            header.set_mode(mode);
            header.set_cksum();
            builder.append_data(&mut header, path, data).unwrap();
        };
        append_file("scripttool", b"#!/bin/sh\necho ok\n", 0o755);
        append_file("README.md", b"docs", 0o644);
        builder.finish().unwrap();
    }

    let preview = preview_archive(&flat_path).unwrap();
    assert!(preview.root_prefix.is_none());

    let mut mgr = TarbinManager::with_paths(paths.clone()).unwrap();
    // Invalid binary selection should fail AND clean up extracted directory
    let mut bad_opts = InstallOptions::new(&flat_path);
    bad_opts.name = Some("BadApp".to_string());
    bad_opts.binary_rel_path = Some(PathBuf::from("nonexistent"));
    assert!(mgr.install(bad_opts).is_err());
    assert!(!paths.apps_dir.join("BadApp").exists());

    // Valid script-only install should succeed
    let mut ok_opts = InstallOptions::new(&flat_path);
    ok_opts.name = Some("ScriptTool".to_string());
    let rec = mgr.install(ok_opts).unwrap();
    assert_eq!(rec.binary_rel_path, PathBuf::from("scripttool"));

    let _ = std::fs::remove_dir_all(&root);
}

fn fake_elf_aarch64() -> Vec<u8> {
    let mut bytes = vec![0u8; 64];
    bytes[0..4].copy_from_slice(&[0x7F, b'E', b'L', b'F']);
    bytes[4] = 2;
    bytes[5] = 1;
    bytes[18..20].copy_from_slice(&0xB7u16.to_le_bytes()); // aarch64
    bytes
}

#[test]
fn test_single_file_flat_tar_not_dropped() {
    let root = temp_test_dir("single_file");
    let archive_path = root.join("rg.tar.gz");
    {
        let file = File::create(&archive_path).unwrap();
        let enc = GzEncoder::new(file, Compression::default());
        let mut builder = Builder::new(enc);
        let elf = fake_elf_x86_64();
        let mut header = tar::Header::new_gnu();
        header.set_size(elf.len() as u64);
        header.set_mode(0o755);
        header.set_cksum();
        builder.append_data(&mut header, "rg", elf.as_slice()).unwrap();
        builder.finish().unwrap();
    }

    let preview = preview_archive(&archive_path).unwrap();
    assert!(preview.root_prefix.is_none());
    let dest = root.join("extracted");
    extract_archive(&archive_path, &dest, true).unwrap();
    assert!(dest.join("rg").exists());

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn test_symlink_escape_rejected_and_safe_zip_symlink_preserved() {
    let root = temp_test_dir("symlinks");

    // Tar with escaping symlink
    let bad_tar = root.join("evil.tar.gz");
    {
        let file = File::create(&bad_tar).unwrap();
        let enc = GzEncoder::new(file, Compression::default());
        let mut builder = Builder::new(enc);
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(tar::EntryType::Symlink);
        header.set_size(0);
        header.set_mode(0o777);
        header.set_cksum();
        builder.append_link(&mut header, "app/escape", "../../etc/passwd").unwrap();
        builder.finish().unwrap();
    }
    let err = extract_archive(&bad_tar, &root.join("out_bad"), true);
    assert!(err.is_err());

    // ZIP with safe relative symlink
    let good_zip = root.join("safelink.zip");
    {
        let file = File::create(&good_zip).unwrap();
        let mut zip = ZipWriter::new(file);
        let elf = fake_elf_x86_64();
        zip.start_file("pkg/bin/app-1.0", SimpleFileOptions::default().unix_permissions(0o755))
            .unwrap();
        zip.write_all(&elf).unwrap();
        zip.add_symlink("pkg/bin/app", "app-1.0", SimpleFileOptions::default())
            .unwrap();
        zip.finish().unwrap();
    }
    let dest = root.join("out_zip");
    extract_archive(&good_zip, &dest, true).unwrap();
    let link_meta = std::fs::symlink_metadata(dest.join("bin/app")).unwrap();
    assert!(link_meta.file_type().is_symlink());
    assert_eq!(std::fs::read_link(dest.join("bin/app")).unwrap(), PathBuf::from("app-1.0"));

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn test_shared_lib_filtered_and_symlinked_bin_detected() {
    let root = temp_test_dir("so_and_link");
    std::fs::create_dir_all(root.join("bin")).unwrap();
    let elf = fake_elf_x86_64();
    std::fs::write(root.join("libfoo.so"), &elf).unwrap();
    std::fs::write(root.join("libbar.so.1"), &elf).unwrap();
    std::fs::write(root.join("bin/mytool-2.0"), &elf).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::{symlink, PermissionsExt};
        for f in ["libfoo.so", "libbar.so.1", "bin/mytool-2.0"] {
            std::fs::set_permissions(root.join(f), std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        symlink("mytool-2.0", root.join("bin/mytool")).unwrap();
    }

    let mut det = scan_directory(&root).unwrap();
    rank_detection(&mut det, "mytool");
    assert!(!det.executables.iter().any(|p| p.to_string_lossy().contains(".so")));
    assert_eq!(det.executables.first().unwrap(), &PathBuf::from("bin/mytool"));

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn test_arch_mismatch_prefers_elf_header_and_icon_helper() {
    let root = temp_test_dir("arch_elf");
    let archive_path = root.join("neutral-app.tar.gz");
    {
        let file = File::create(&archive_path).unwrap();
        let enc = GzEncoder::new(file, Compression::default());
        let mut builder = Builder::new(enc);
        let elf = fake_elf_aarch64();
        let mut h = tar::Header::new_gnu();
        h.set_size(elf.len() as u64);
        h.set_mode(0o755);
        h.set_cksum();
        builder.append_data(&mut h, "neutral/neutral", elf.as_slice()).unwrap();

        let icon = b"<svg></svg>";
        let mut hi = tar::Header::new_gnu();
        hi.set_size(icon.len() as u64);
        hi.set_mode(0o644);
        hi.set_cksum();
        builder.append_data(&mut hi, "neutral/neutral.svg", icon.as_slice()).unwrap();
        builder.finish().unwrap();
    }
    let preview = preview_archive(&archive_path).unwrap();
    if std::env::consts::ARCH == "x86_64" {
        let mismatch = detect_arch_mismatch(&preview, "neutral", "neutral-app.tar.gz");
        assert_eq!(mismatch, Some(("aarch64".to_string(), "x86_64".to_string())));
    }
    let best_icon = select_best_icon_from_preview(&preview, "neutral");
    assert_eq!(best_icon, Some(PathBuf::from("neutral/neutral.svg")));

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn test_missing_exec_bit_fallback_and_desktop_ranking() {
    let root = temp_test_dir("no_exec_bit");
    let app_dir = root.join("coolapp");
    std::fs::create_dir_all(&app_dir).unwrap();
    std::fs::write(app_dir.join("coolapp"), fake_elf_x86_64()).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(app_dir.join("coolapp"), std::fs::Permissions::from_mode(0o644)).unwrap();
    }
    std::fs::write(
        app_dir.join("url-handler.desktop"),
        "[Desktop Entry]\nComment=Wrong handler\nStartupWMClass=wrong\n",
    )
    .unwrap();
    std::fs::write(
        app_dir.join("coolapp.desktop"),
        "[Desktop Entry]\nComment=Real app\nStartupWMClass=coolapp\nCategories=Development;\n",
    )
    .unwrap();

    let det = scan_directory(&app_dir).unwrap();
    assert!(det.executables.contains(&PathBuf::from("coolapp")));
    assert_eq!(det.desktop_meta.unwrap().comment.as_deref(), Some("Real app"));

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn test_magic_byte_detection_registry_cap_and_semver() {
    let root = temp_test_dir("magic_and_reg");
    let no_ext = root.join("mystery-download");
    {
        let file = File::create(&no_ext).unwrap();
        let enc = GzEncoder::new(file, Compression::default());
        let mut builder = Builder::new(enc);
        let elf = fake_elf_x86_64();
        let mut h = tar::Header::new_gnu();
        h.set_size(elf.len() as u64);
        h.set_mode(0o755);
        h.set_cksum();
        builder.append_data(&mut h, "tool", elf.as_slice()).unwrap();
        builder.finish().unwrap();
    }
    assert_eq!(detect_format_from_magic(&no_ext), Some(ArchiveFormat::TarGz));

    // App name validation rejects path traversal
    let paths = TarbinPaths {
        data_dir: root.join("data"),
        apps_dir: root.join("data/apps"),
        backups_dir: root.join("data/backups"),
        registry_file: root.join("data/registry.json"),
        bin_dir: root.join("bin"),
        applications_dir: root.join("applications"),
    };
    let mut mgr = TarbinManager::with_paths(paths.clone()).unwrap();
    let mut bad = InstallOptions::new(&no_ext);
    bad.name = Some("../evil".to_string());
    assert!(mgr.install(bad).is_err());

    // Registry history cap & atomic save
    let mut reg = Registry::default();
    for i in 0..550 {
        reg.record_history(HistoryAction::Install, format!("app{}", i), "1.0.0", None);
    }
    assert_eq!(reg.history.len(), Registry::MAX_HISTORY_ENTRIES);
    reg.save(&paths.registry_file).unwrap();
    let loaded = Registry::load(&paths.registry_file).unwrap();
    assert_eq!(loaded.history.len(), Registry::MAX_HISTORY_ENTRIES);

    // SemVer compare
    assert_eq!(compare_semver("0.1.1", "v0.2.0"), Some(std::cmp::Ordering::Greater));
    assert_eq!(compare_semver("0.2.0", "0.2.0"), Some(std::cmp::Ordering::Equal));
    assert_eq!(compare_semver("0.3.0", "0.2.0"), Some(std::cmp::Ordering::Less));

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn test_firefox_style_icon_ranking_and_candidates() {
    let root = temp_test_dir("firefox_icons");
    let archive_path = root.join("firefox-latest-linux-x86_64.tar.gz");
    {
        let file = File::create(&archive_path).unwrap();
        let enc = GzEncoder::new(file, Compression::default());
        let mut builder = Builder::new(enc);
        let mut add = |p: &str, data: &[u8], mode: u32| {
            let mut h = tar::Header::new_gnu();
            h.set_size(data.len() as u64);
            h.set_mode(mode);
            h.set_cksum();
            builder.append_data(&mut h, p, data).unwrap();
        };
        add("firefox/firefox", &fake_elf_x86_64(), 0o755);
        add("firefox/icons/updater.png", b"UPD", 0o644);
        add("firefox/browser/chrome/icons/default/default16.png", b"16", 0o644);
        add("firefox/browser/chrome/icons/default/default128.png", b"128", 0o644);
        builder.finish().unwrap();
    }

    let preview = preview_archive(&archive_path).unwrap();
    let icons = collect_icon_candidates_from_preview(&preview, "firefox");
    assert_eq!(
        icons.first().unwrap(),
        &PathBuf::from("firefox/browser/chrome/icons/default/default128.png")
    );
    // updater.png is still selectable (ranked lower, not hidden)
    assert!(icons.contains(&PathBuf::from("firefox/icons/updater.png")));

    let _ = std::fs::remove_dir_all(&root);
}
