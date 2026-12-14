use flate2::write::GzEncoder;
use flate2::Compression;
use std::collections::BTreeMap;
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use tar::Builder;
use tarbin_core::{
    collect_binary_candidates_from_preview, detect_filename_arch_mismatch, has_source_build_files,
    preview_archive, rank_detection, scan_directory, AppSettingsUpdate, ArchiveFormat,
    InstallOptions, TarbinManager, TarbinPaths,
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
