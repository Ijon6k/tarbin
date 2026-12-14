use crate::text_input::TextInput;
use crate::theme::{self, color};
use gpui::{
    div, img, prelude::FluentBuilder, px, svg, AppContext, Context, Entity, ExternalPaths,
    InteractiveElement, IntoElement, MouseButton, ParentElement, Render, SharedString,
    StatefulInteractiveElement, Styled, Window, WindowControlArea,
};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use tarbin_core::{
    detect_filename_arch_mismatch, extract_single_entry, AppRecord, AppSettingsUpdate, AppType,
    ArchivePreview, HistoryAction, InstallOptions, TarbinManager,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Install,
    Installed,
    History,
    Settings,
}

const CATEGORIES: &[&str] = &[
    "Utility",
    "Development",
    "Graphics",
    "Network",
    "Office",
    "System",
    "AudioVideo",
    "Game",
];

const SOURCE_INDICATORS: &[&str] = &[
    "Cargo.toml",
    "Makefile",
    "GNUmakefile",
    "CMakeLists.txt",
    "meson.build",
    "package.json",
    "pyproject.toml",
    "setup.py",
    "go.mod",
];

struct StagedArchive {
    path: PathBuf,
    filename: String,
    preview: ArchivePreview,
    binary_candidates: Vec<PathBuf>,
    has_source_warning: bool,
    arch_mismatch: Option<(String, String)>,
    preview_icon_path: Option<PathBuf>,
    cli_only: bool,
    advanced_open: bool,
    category_idx: usize,
    category_menu_open: bool,
    updating_app: Option<String>,
}

pub struct TarbinApp {
    manager: TarbinManager,
    page: Page,
    staged: Option<StagedArchive>,
    is_scanning: bool,
    is_installing: bool,
    status_message: Option<(String, bool)>, // (text, is_error)
    open_menu_app: Option<String>,
    editing_app: Option<String>,
    copied_label: Option<String>,

    // Inputs for Install view
    input_app_name: Entity<TextInput>,
    input_cmd_name: Entity<TextInput>,
    input_version: Entity<TextInput>,
    input_sha256: Entity<TextInput>,
    input_custom_icon: Entity<TextInput>,
    input_launch_args: Entity<TextInput>,
    input_env_vars: Entity<TextInput>,
    input_binary_path: Entity<TextInput>,

    // Inputs for Edit Installed App settings
    input_edit_category: Entity<TextInput>,
    input_edit_icon: Entity<TextInput>,
    input_edit_args: Entity<TextInput>,
    input_edit_env: Entity<TextInput>,

    // Input for Installed search
    input_search: Entity<TextInput>,
}

impl TarbinApp {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let manager = TarbinManager::new().expect("Failed to initialize TarbinManager");
        Self {
            manager,
            page: Page::Install,
            staged: None,
            is_scanning: false,
            is_installing: false,
            status_message: None,
            open_menu_app: None,
            editing_app: None,
            copied_label: None,
            input_app_name: cx.new(|cx| TextInput::new(cx, "MyApp", false)),
            input_cmd_name: cx.new(|cx| TextInput::new(cx, "myapp", true)),
            input_version: cx.new(|cx| TextInput::new(cx, "1.0.0", true)),
            input_sha256: cx.new(|cx| TextInput::new(cx, "Optional SHA256 hex digest", true)),
            input_custom_icon: cx.new(|cx| TextInput::new(cx, "Auto-detected or path/to/icon.svg", true)),
            input_launch_args: cx.new(|cx| TextInput::new(cx, "--ozone-platform=wayland", true)),
            input_env_vars: cx.new(|cx| TextInput::new(cx, "KEY=VALUE KEY2=VALUE2", true)),
            input_binary_path: cx.new(|cx| TextInput::new(cx, "Auto-detect ELF binary", true)),
            input_edit_category: cx.new(|cx| TextInput::new(cx, "Utility", false)),
            input_edit_icon: cx.new(|cx| TextInput::new(cx, "/path/to/icon.png", true)),
            input_edit_args: cx.new(|cx| TextInput::new(cx, "--ozone-platform=wayland", true)),
            input_edit_env: cx.new(|cx| TextInput::new(cx, "KEY=VALUE", true)),
            input_search: cx.new(|cx| TextInput::new(cx, "Filter apps...", false)),
        }
    }

    fn stage_archive(&mut self, path: PathBuf, updating_app: Option<String>, cx: &mut Context<Self>) {
        if self.is_scanning || self.is_installing {
            return;
        }
        self.is_scanning = true;
        self.status_message = None;
        self.page = Page::Install;
        cx.notify();

        let bg = cx.background_executor().spawn(async move {
            let preview = tarbin_core::preview_archive(&path).map_err(|e| e.to_string())?;
            let filename = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("archive")
                .to_string();
            let (derived_name, derived_ver) = parse_name_and_version(&filename);
            let app_name = updating_app.clone().unwrap_or(derived_name);
            let cmd_name = sanitize_cmd(&app_name);
            let has_source_warning = preview.entries.iter().any(|e| {
                e.path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .map(|n| SOURCE_INDICATORS.contains(&n))
                    .unwrap_or(false)
            });
            let arch_mismatch = detect_filename_arch_mismatch(&filename);
            let preview_icon_path = extract_preview_icon(&path, &preview, &cmd_name);
            let binary_candidates = collect_binary_candidates(&preview, &cmd_name);
            Ok::<_, String>((
                path,
                filename,
                preview,
                binary_candidates,
                app_name,
                cmd_name,
                derived_ver,
                has_source_warning,
                arch_mismatch,
                preview_icon_path,
                updating_app,
            ))
        });

        cx.spawn(async move |this, cx| {
            let res = bg.await;
            let _ = this.update(cx, |this, cx| {
                this.is_scanning = false;
                match res {
                    Ok((
                        path,
                        filename,
                        preview,
                        binary_candidates,
                        app_name,
                        cmd_name,
                        derived_ver,
                        has_source_warning,
                        arch_mismatch,
                        preview_icon_path,
                        updating_app,
                    )) => {
                        this.input_app_name.update(cx, |i, cx| i.set_value(&app_name, cx));
                        this.input_cmd_name.update(cx, |i, cx| i.set_value(&cmd_name, cx));
                        this.input_version.update(cx, |i, cx| i.set_value(&derived_ver, cx));
                        this.input_sha256.update(cx, |i, cx| i.set_value("", cx));
                        this.input_custom_icon.update(cx, |i, cx| i.set_value("", cx));
                        this.input_launch_args.update(cx, |i, cx| i.set_value("", cx));
                        this.input_env_vars.update(cx, |i, cx| i.set_value("", cx));
                        this.input_binary_path.update(cx, |i, cx| i.set_value("", cx));

                        this.staged = Some(StagedArchive {
                            path,
                            filename,
                            preview,
                            binary_candidates,
                            has_source_warning,
                            arch_mismatch,
                            preview_icon_path,
                            cli_only: false,
                            advanced_open: false,
                            category_idx: 0,
                            category_menu_open: false,
                            updating_app,
                        });
                    }
                    Err(err) => {
                        this.status_message = Some((err, true));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn browse_archive(&mut self, updating_app: Option<String>, cx: &mut Context<Self>) {
        let bg = cx.background_executor().spawn(async move {
            rfd::FileDialog::new()
                .add_filter(
                    "Archives",
                    &["gz", "tgz", "xz", "txz", "zst", "tzst", "zip"],
                )
                .pick_file()
        });

        cx.spawn(async move |this, cx| {
            if let Some(path) = bg.await {
                let _ = this.update(cx, |this, cx| {
                    this.stage_archive(path, updating_app, cx);
                });
            }
        })
        .detach();
    }

    fn perform_install(&mut self, cx: &mut Context<Self>) {
        if self.is_installing {
            return;
        }
        let Some(staged) = self.staged.as_ref() else {
            return;
        };

        let app_name = self.input_app_name.read(cx).text().trim().to_string();
        let cmd_name = self.input_cmd_name.read(cx).text().trim().to_string();
        let version = self.input_version.read(cx).text().trim().to_string();
        let sha256 = self.input_sha256.read(cx).text().trim().to_string();
        let custom_icon = self.input_custom_icon.read(cx).text().trim().to_string();
        let launch_args_raw = self.input_launch_args.read(cx).text().trim().to_string();
        let env_vars_raw = self.input_env_vars.read(cx).text().trim().to_string();
        let binary_raw = self.input_binary_path.read(cx).text().trim().to_string();

        let mut opts = InstallOptions::new(&staged.path);
        if !app_name.is_empty() {
            opts.name = Some(app_name.clone());
        }
        if !cmd_name.is_empty() {
            opts.command_name = Some(cmd_name);
        }
        if !version.is_empty() {
            opts.version = Some(version);
        }
        opts.cli_only = staged.cli_only;
        if !sha256.is_empty() {
            opts.sha256 = Some(sha256);
        }
        if !custom_icon.is_empty() {
            opts.custom_icon = Some(PathBuf::from(custom_icon));
        }
        if !binary_raw.is_empty() {
            opts.binary_rel_path = Some(PathBuf::from(binary_raw));
        }
        if staged.category_idx > 0 {
            opts.category = Some(CATEGORIES[staged.category_idx].to_string());
        }
        if !launch_args_raw.is_empty() {
            opts.launch_args = launch_args_raw
                .split_whitespace()
                .map(|s| s.to_string())
                .collect();
        }
        if !env_vars_raw.is_empty() {
            let mut env_map = BTreeMap::new();
            for token in env_vars_raw.split_whitespace() {
                if let Some((k, v)) = token.split_once('=') {
                    env_map.insert(k.to_string(), v.to_string());
                }
            }
            opts.env_vars = env_map;
        }

        let updating_app = staged.updating_app.clone();
        let paths = self.manager.paths().clone();

        self.is_installing = true;
        self.status_message = None;
        cx.notify();

        let bg_task = cx.background_executor().spawn(async move {
            let mut mgr = TarbinManager::with_paths(paths).map_err(|e| e.to_string())?;
            let record = if let Some(ref target_app) = updating_app {
                mgr.update(target_app, opts).map_err(|e| e.to_string())?
            } else {
                mgr.install(opts).map_err(|e| e.to_string())?
            };
            Ok::<_, String>(record)
        });

        cx.spawn(async move |this, cx| {
            let result = bg_task.await;
            let _ = this.update(cx, |this, cx| {
                this.is_installing = false;
                if let Ok(fresh) = TarbinManager::new() {
                    this.manager = fresh;
                }
                match result {
                    Ok(record) => {
                        this.staged = None;
                        this.status_message = Some((
                            format!("Installed {} ({})", record.name, record.version),
                            false,
                        ));
                        this.page = Page::Installed;
                    }
                    Err(err) => {
                        this.status_message = Some((err, true));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn open_edit_settings(&mut self, app: &AppRecord, cx: &mut Context<Self>) {
        self.input_edit_category
            .update(cx, |i, cx| i.set_value(&app.category, cx));
        let icon_str = app
            .icon_path
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        self.input_edit_icon
            .update(cx, |i, cx| i.set_value(&icon_str, cx));
        let args_str = app.launch_args.join(" ");
        self.input_edit_args
            .update(cx, |i, cx| i.set_value(&args_str, cx));
        let env_str = app
            .env_vars
            .iter()
            .map(|(k, v)| format!("{}={}", k, v))
            .collect::<Vec<_>>()
            .join(" ");
        self.input_edit_env
            .update(cx, |i, cx| i.set_value(&env_str, cx));
        self.editing_app = Some(app.name.clone());
        self.open_menu_app = None;
        cx.notify();
    }

    fn save_edit_settings(&mut self, app_name: &str, cx: &mut Context<Self>) {
        let category = self.input_edit_category.read(cx).text().trim().to_string();
        let icon_raw = self.input_edit_icon.read(cx).text().trim().to_string();
        let args_raw = self.input_edit_args.read(cx).text().trim().to_string();
        let env_raw = self.input_edit_env.read(cx).text().trim().to_string();

        let mut env_vars = BTreeMap::new();
        for token in env_raw.split_whitespace() {
            if let Some((k, v)) = token.split_once('=') {
                env_vars.insert(k.to_string(), v.to_string());
            }
        }

        let update = AppSettingsUpdate {
            category: if category.is_empty() { None } else { Some(category) },
            custom_icon: if icon_raw.is_empty() {
                None
            } else {
                Some(PathBuf::from(icon_raw))
            },
            launch_args: args_raw.split_whitespace().map(|s| s.to_string()).collect(),
            env_vars,
        };

        match self.manager.update_app_settings(app_name, update) {
            Ok(rec) => {
                self.status_message = Some((format!("Updated settings for {}", rec.name), false));
                self.editing_app = None;
            }
            Err(err) => {
                self.status_message = Some((err.to_string(), true));
            }
        }
        cx.notify();
    }

    fn launch_app(&mut self, app: &AppRecord, cx: &mut Context<Self>) {
        let bin = app.install_dir.join(&app.binary_rel_path);
        let mut cmd = std::process::Command::new(&bin);
        if !app.launch_args.is_empty() {
            cmd.args(&app.launch_args);
        }
        for (k, v) in &app.env_vars {
            cmd.env(k, v);
        }
        if let Err(err) = cmd.spawn() {
            self.status_message = Some((format!("Failed to launch {}: {}", app.name, err), true));
            cx.notify();
        }
    }

    fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let installed_count = self.manager.list_apps().len();
        let history_count = self.manager.history().len();
        let path_health = self.manager.check_path_health();

        let nav_items: &[(Page, &str, &str, Option<usize>)] = &[
            (Page::Install, "Install", "icons/package.svg", if self.staged.is_some() { Some(1) } else { None }),
            (Page::Installed, "Installed", "icons/stack.svg", Some(installed_count)),
            (Page::History, "History", "icons/clock-counter-clockwise.svg", Some(history_count)),
            (Page::Settings, "Settings", "icons/gear.svg", None),
        ];

        div()
            .w(px(200.0))
            .h_full()
            .flex()
            .flex_col()
            .justify_between()
            .bg(color(theme::BG_SIDEBAR))
            .border_r_1()
            .border_color(color(theme::BORDER))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(
                        // Brand header (also draggable)
                        div()
                            .id("sidebar-drag")
                            .h(px(48.0))
                            .px(px(14.0))
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .window_control_area(WindowControlArea::Drag)
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|_, ev: &gpui::MouseDownEvent, window, _| {
                                    if ev.click_count == 2 {
                                        window.zoom_window();
                                    } else {
                                        window.start_window_move();
                                    }
                                }),
                            )
                            .child(
                                svg()
                                    .path("logo.svg")
                                    .size(px(22.0))
                                    .text_color(color(theme::ACCENT)),
                            )
                            .child(
                                div()
                                    .text_size(px(15.0))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(color(theme::TEXT_PRIMARY))
                                    .child("Tarbin"),
                            ),
                    )
                    .child(
                        // Navigation links
                        div()
                            .px(px(8.0))
                            .pt(px(4.0))
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .children(nav_items.iter().map(|&(page, label, icon_path, count)| {
                                let active = self.page == page;
                                let bg = if active {
                                    color(theme::BG_ELEVATED)
                                } else {
                                    color(theme::BG_SIDEBAR)
                                };
                                let text_col = if active {
                                    color(theme::TEXT_PRIMARY)
                                } else {
                                    color(theme::TEXT_MUTED)
                                };
                                let icon_col = if active {
                                    color(theme::ACCENT)
                                } else {
                                    color(theme::TEXT_MUTED)
                                };

                                div()
                                    .id(SharedString::from(format!("nav-{}", label)))
                                    .h(px(34.0))
                                    .px(px(10.0))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .bg(bg)
                                    .rounded(theme::radius_sm())
                                    .border_l_2()
                                    .border_color(if active {
                                        color(theme::ACCENT)
                                    } else {
                                        color(theme::BG_SIDEBAR)
                                    })
                                    .cursor_pointer()
                                    .hover(|s| s.bg(color(theme::BG_ELEVATED)))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            this.page = page;
                                            this.open_menu_app = None;
                                            cx.notify();
                                        }),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(9.0))
                                            .child(
                                                svg()
                                                    .path(icon_path)
                                                    .size(px(15.0))
                                                    .text_color(icon_col),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(13.0))
                                                    .text_color(text_col)
                                                    .child(label),
                                            ),
                                    )
                                    .when_some(count, |el, c| {
                                        el.child(
                                            div()
                                                .text_size(px(11.0))
                                                .text_color(color(theme::TEXT_DIM))
                                                .child(c.to_string()),
                                        )
                                    })
                            })),
                    ),
            )
            .child(
                // Footer status
                div()
                    .h(px(38.0))
                    .px(px(14.0))
                    .border_t_1()
                    .border_color(color(theme::BORDER))
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .size(px(7.0))
                            .rounded(px(4.0))
                            .bg(if path_health.in_path {
                                color(theme::ACCENT)
                            } else {
                                color(theme::AMBER)
                            }),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .font_family("monospace")
                            .text_color(color(theme::TEXT_MUTED))
                            .child(if path_health.in_path {
                                "tarbin-cli ready"
                            } else {
                                "$PATH missing ~/.local/bin"
                            }),
                    ),
            )
    }

    fn render_top_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let data_dir = shorten_home(&self.manager.paths().data_dir);
        div()
            .h(px(42.0))
            .pl(px(20.0))
            .pr(px(10.0))
            .border_b_1()
            .border_color(color(theme::BORDER))
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .id("titlebar-drag")
                    .flex_1()
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .pr(px(14.0))
                    .window_control_area(WindowControlArea::Drag)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|_, ev: &gpui::MouseDownEvent, window, _| {
                            if ev.click_count == 2 {
                                window.zoom_window();
                            } else {
                                window.start_window_move();
                            }
                        }),
                    )
                    .child(
                        div()
                            .text_size(px(13.0))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(color(theme::TEXT_PRIMARY))
                            .child(match self.page {
                                Page::Install => "Install",
                                Page::Installed => "Installed",
                                Page::History => "History",
                                Page::Settings => "Settings",
                            }),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .font_family("monospace")
                            .text_color(color(theme::TEXT_DIM))
                            .child(data_dir),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .child(
                        div()
                            .id("win-minimize")
                            .size(px(28.0))
                            .rounded(theme::radius_sm())
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(color(theme::BG_ELEVATED)))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|_, _, window, _| {
                                    window.minimize_window();
                                }),
                            )
                            .child(
                                svg()
                                    .path("icons/minus.svg")
                                    .size(px(13.0))
                                    .text_color(color(theme::TEXT_MUTED)),
                            ),
                    )
                    .child(
                        div()
                            .id("win-maximize")
                            .size(px(28.0))
                            .rounded(theme::radius_sm())
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(color(theme::BG_ELEVATED)))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|_, _, window, _| {
                                    window.zoom_window();
                                }),
                            )
                            .child(
                                svg()
                                    .path("icons/square.svg")
                                    .size(px(12.0))
                                    .text_color(color(theme::TEXT_MUTED)),
                            ),
                    )
                    .child(
                        div()
                            .id("win-close")
                            .size(px(28.0))
                            .rounded(theme::radius_sm())
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(color(theme::RED)))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|_, _, window, cx| {
                                    window.remove_window();
                                    cx.quit();
                                }),
                            )
                            .child(
                                svg()
                                    .path("icons/x.svg")
                                    .size(px(13.0))
                                    .text_color(color(theme::TEXT_PRIMARY)),
                            ),
                    ),
            )
    }

    fn render_install_page(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(ref staged) = self.staged else {
            return div()
                .flex_1()
                .p(px(20.0))
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(
                    div()
                        .id("dropzone")
                        .flex_1()
                        .border_1()
                        .border_dashed()
                        .border_color(color(theme::BORDER))
                        .rounded(theme::radius_md())
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap(px(12.0))
                        .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                            if let Some(first) = paths.paths().first() {
                                this.stage_archive(first.clone(), None, cx);
                            }
                        }))
                        .child(
                            svg()
                                .path("icons/cube.svg")
                                .size(px(30.0))
                                .text_color(color(theme::TEXT_MUTED)),
                        )
                        .child(
                            div()
                                .text_size(px(14.0))
                                .text_color(color(theme::TEXT_PRIMARY))
                                .child(if self.is_scanning {
                                    "Scanning archive..."
                                } else {
                                    "Drop .tar.gz, .tar.xz, .tar.zst, or .zip"
                                }),
                        )
                        .when(!self.is_scanning, |el| {
                            el.child(
                                div()
                                    .id("browse-btn")
                                    .px(px(16.0))
                                    .py(px(7.0))
                                    .bg(color(theme::ACCENT))
                                    .hover(|s| s.bg(color(theme::ACCENT_HOVER)))
                                    .rounded(theme::radius_sm())
                                    .text_size(px(13.0))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(color(theme::ACCENT_TEXT))
                                    .cursor_pointer()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.browse_archive(None, cx);
                                        }),
                                    )
                                    .child("Browse"),
                            )
                        }),
                )
                .child(
                    div()
                        .h(px(24.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .gap(px(16.0))
                        .text_size(px(11.5))
                        .font_family("monospace")
                        .text_color(color(theme::TEXT_DIM))
                        .child(".tar.gz")
                        .child("·")
                        .child(".tar.xz")
                        .child("·")
                        .child(".tar.zst")
                        .child("·")
                        .child(".zip")
                        .child("·")
                        .child("user-space ~/.local/"),
                )
                .into_any_element();
        };

        let cmd_preview = {
            let v = self.input_cmd_name.read(cx).text().trim().to_string();
            if v.is_empty() {
                "app".to_string()
            } else {
                v
            }
        };
        let symlink_preview = format!("~/.local/bin/{}", cmd_preview);
        let desktop_preview = if staged.cli_only {
            "Skipped (CLI Only)".to_string()
        } else {
            format!("~/.local/share/applications/tarbin-{}.desktop", cmd_preview)
        };
        let meta_line = format!(
            "{} · {} extracted · {} files",
            self.input_version.read(cx).text(),
            format_bytes(staged.preview.total_size),
            staged.preview.file_count
        );
        let cli_only = staged.cli_only;
        let adv_open = staged.advanced_open;
        let cat_name = CATEGORIES[staged.category_idx];
        let cat_menu_open = staged.category_menu_open;
        let is_updating = staged.updating_app.is_some();
        let arch_mismatch = staged.arch_mismatch.clone();
        let binary_candidates = staged.binary_candidates.clone();
        let selected_bin_str = self.input_binary_path.read(cx).text().trim().to_string();
        let custom_icon_input = self.input_custom_icon.read(cx).text().trim().to_string();
        let active_icon_preview = if !custom_icon_input.is_empty() && Path::new(&custom_icon_input).exists() {
            Some(PathBuf::from(custom_icon_input))
        } else {
            staged.preview_icon_path.clone()
        };

        div()
            .id("install-scroll")
            .flex_1()
            .p(px(20.0))
            .overflow_y_scroll()
            .child(
                div()
                    .w_full()
                    .p(px(18.0))
                    .bg(color(theme::BG_SURFACE))
                    .border_1()
                    .border_color(color(theme::BORDER))
                    .rounded(theme::radius_md())
                    .flex()
                    .flex_col()
                    .gap(px(16.0))
                    // Archive header
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(12.0))
                                    .child(
                                        div()
                                            .size(px(36.0))
                                            .bg(color(theme::BG_ELEVATED))
                                            .border_1()
                                            .border_color(color(theme::BORDER))
                                            .rounded(theme::radius_sm())
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .child(if let Some(ref icon_p) = active_icon_preview {
                                                img(icon_p.clone()).size(px(24.0)).into_any_element()
                                            } else {
                                                svg()
                                                    .path("icons/cube.svg")
                                                    .size(px(18.0))
                                                    .text_color(color(theme::TEXT_PRIMARY))
                                                    .into_any_element()
                                            }),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(px(2.0))
                                            .child(
                                                div()
                                                    .text_size(px(14.0))
                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                    .text_color(color(theme::TEXT_PRIMARY))
                                                    .child(staged.filename.clone()),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(12.0))
                                                    .font_family("monospace")
                                                    .text_color(color(theme::TEXT_MUTED))
                                                    .child(meta_line),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .id("clear-staged")
                                    .px(px(8.0))
                                    .py(px(4.0))
                                    .flex()
                                    .items_center()
                                    .gap(px(5.0))
                                    .rounded(theme::radius_sm())
                                    .text_size(px(12.0))
                                    .text_color(color(theme::TEXT_MUTED))
                                    .cursor_pointer()
                                    .hover(|s| s.text_color(color(theme::TEXT_PRIMARY)))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.staged = None;
                                            this.status_message = None;
                                            cx.notify();
                                        }),
                                    )
                                    .child(
                                        svg()
                                            .path("icons/x.svg")
                                            .size(px(12.0)),
                                    )
                                    .child("Clear"),
                            ),
                    )
                    // Architecture mismatch warning
                    .when_some(arch_mismatch, |el, (archive_arch, host_arch)| {
                        el.child(
                            div()
                                .p(px(10.0))
                                .bg(color(theme::BG_BASE))
                                .border_1()
                                .border_color(color(theme::RED))
                                .rounded(theme::radius_sm())
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    svg()
                                        .path("icons/warning.svg")
                                        .size(px(16.0))
                                        .text_color(color(theme::RED)),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .text_color(color(theme::TEXT_PRIMARY))
                                        .child(format!(
                                            "Architecture mismatch: archive is {}, but this machine is {}. Binary will not run natively.",
                                            archive_arch, host_arch
                                        )),
                                ),
                        )
                    })
                    // Source code warning
                    .when(staged.has_source_warning, |el| {
                        el.child(
                            div()
                                .p(px(10.0))
                                .bg(color(theme::BG_BASE))
                                .border_1()
                                .border_color(color(theme::AMBER))
                                .rounded(theme::radius_sm())
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    svg()
                                        .path("icons/warning.svg")
                                        .size(px(16.0))
                                        .text_color(color(theme::AMBER)),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .text_color(color(theme::TEXT_PRIMARY))
                                        .child("Source build files detected (e.g. Cargo.toml / Makefile). Verify this archive includes pre-compiled binaries."),
                                ),
                        )
                    })
                    // App Name & Command Name
                    .child(
                        div()
                            .flex()
                            .gap(px(12.0))
                            .child(labeled_field("App Name", self.input_app_name.clone()))
                            .child(labeled_field("Command Name", self.input_cmd_name.clone())),
                    )
                    // Detected binary picker when >1 candidate
                    .when(binary_candidates.len() > 1, |el| {
                        el.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .text_color(color(theme::TEXT_MUTED))
                                        .child("Detected Binaries (click to override auto-selection)"),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_wrap()
                                        .gap(px(6.0))
                                        .children(binary_candidates.iter().enumerate().map(|(idx, cand)| {
                                            let cand_str = cand.display().to_string();
                                            let is_selected = if selected_bin_str.is_empty() {
                                                idx == 0
                                            } else {
                                                selected_bin_str == cand_str
                                            };
                                            let cand_click = cand_str.clone();
                                            div()
                                                .id(SharedString::from(format!("bin-cand-{}", idx)))
                                                .px(px(10.0))
                                                .py(px(5.0))
                                                .bg(color(theme::BG_BASE))
                                                .border_1()
                                                .border_color(if is_selected {
                                                    color(theme::ACCENT)
                                                } else {
                                                    color(theme::BORDER)
                                                })
                                                .rounded(theme::radius_sm())
                                                .text_size(px(12.0))
                                                .font_family("monospace")
                                                .text_color(if is_selected {
                                                    color(theme::ACCENT)
                                                } else {
                                                    color(theme::TEXT_PRIMARY)
                                                })
                                                .cursor_pointer()
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(move |this, _, _, cx| {
                                                        this.input_binary_path.update(cx, |i, cx| {
                                                            i.set_value(&cand_click, cx);
                                                        });
                                                        cx.notify();
                                                    }),
                                                )
                                                .child(cand_str)
                                        })),
                                ),
                        )
                    })
                    // Path summary box
                    .child(
                        div()
                            .p(px(12.0))
                            .bg(color(theme::BG_BASE))
                            .border_1()
                            .border_color(color(theme::BORDER))
                            .rounded(theme::radius_sm())
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .child(summary_row("Symlink", &symlink_preview))
                            .child(summary_row("Desktop Entry", &desktop_preview)),
                    )
                    // CLI Only & Advanced toggles
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .id("cli-only-toggle")
                                    .flex()
                                    .items_center()
                                    .gap(px(10.0))
                                    .cursor_pointer()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            if let Some(ref mut s) = this.staged {
                                                s.cli_only = !s.cli_only;
                                                cx.notify();
                                            }
                                        }),
                                    )
                                    .child(
                                        div()
                                            .w(px(32.0))
                                            .h(px(18.0))
                                            .p(px(2.0))
                                            .rounded(px(9.0))
                                            .bg(if cli_only {
                                                color(theme::ACCENT)
                                            } else {
                                                color(theme::BG_ELEVATED)
                                            })
                                            .border_1()
                                            .border_color(color(theme::BORDER))
                                            .flex()
                                            .items_center()
                                            .when(cli_only, |d| d.justify_end())
                                            .child(
                                                div()
                                                    .size(px(12.0))
                                                    .rounded(px(6.0))
                                                    .bg(if cli_only {
                                                        color(theme::ACCENT_TEXT)
                                                    } else {
                                                        color(theme::TEXT_PRIMARY)
                                                    }),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(13.0))
                                            .text_color(color(theme::TEXT_PRIMARY))
                                            .child("CLI Only"),
                                    ),
                            )
                            .child(
                                div()
                                    .id("advanced-toggle")
                                    .px(px(8.0))
                                    .py(px(4.0))
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .rounded(theme::radius_sm())
                                    .text_size(px(12.5))
                                    .text_color(color(theme::TEXT_MUTED))
                                    .cursor_pointer()
                                    .hover(|s| s.text_color(color(theme::TEXT_PRIMARY)))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            if let Some(ref mut s) = this.staged {
                                                s.advanced_open = !s.advanced_open;
                                                cx.notify();
                                            }
                                        }),
                                    )
                                    .child(
                                        svg()
                                            .path("icons/sliders-horizontal.svg")
                                            .size(px(14.0)),
                                    )
                                    .child("Advanced")
                                    .child(
                                        svg()
                                            .path(if adv_open {
                                                "icons/caret-up.svg"
                                            } else {
                                                "icons/caret-down.svg"
                                            })
                                            .size(px(12.0)),
                                    ),
                            ),
                    )
                    // Collapsible Advanced section
                    .when(adv_open, |el| {
                        el.child(
                            div()
                                .pt(px(8.0))
                                .border_t_1()
                                .border_color(color(theme::BORDER))
                                .flex()
                                .flex_col()
                                .gap(px(12.0))
                                .child(
                                    div()
                                        .flex()
                                        .gap(px(12.0))
                                        .child(labeled_field("Version", self.input_version.clone()))
                                        .child(labeled_field("Target Binary (optional)", self.input_binary_path.clone())),
                                )
                                .child(labeled_field("SHA256 Checksum", self.input_sha256.clone()))
                                .child(
                                    div()
                                        .flex()
                                        .gap(px(12.0))
                                        .child(labeled_field("Custom Icon", self.input_custom_icon.clone()))
                                        .child(
                                            div()
                                                .flex_1()
                                                .flex()
                                                .flex_col()
                                                .gap(px(5.0))
                                                .relative()
                                                .child(
                                                    div()
                                                        .text_size(px(12.0))
                                                        .text_color(color(theme::TEXT_MUTED))
                                                        .child("Desktop Category"),
                                                )
                                                .child(
                                                    div()
                                                        .id("cat-select")
                                                        .h(px(34.0))
                                                        .px(px(10.0))
                                                        .bg(color(theme::BG_INPUT))
                                                        .border_1()
                                                        .border_color(color(theme::BORDER))
                                                        .rounded(theme::radius_sm())
                                                        .flex()
                                                        .items_center()
                                                        .justify_between()
                                                        .cursor_pointer()
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            cx.listener(|this, _, _, cx| {
                                                                if let Some(ref mut s) = this.staged {
                                                                    s.category_menu_open = !s.category_menu_open;
                                                                    cx.notify();
                                                                }
                                                            }),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_size(px(13.0))
                                                                .text_color(color(theme::TEXT_PRIMARY))
                                                                .child(cat_name),
                                                        )
                                                        .child(
                                                            svg()
                                                                .path("icons/caret-down.svg")
                                                                .size(px(13.0))
                                                                .text_color(color(theme::TEXT_MUTED)),
                                                        ),
                                                )
                                                .when(cat_menu_open, |el| {
                                                    el.child(
                                                        div()
                                                            .w_full()
                                                            .mt(px(4.0))
                                                            .bg(color(theme::BG_ELEVATED))
                                                            .border_1()
                                                            .border_color(color(theme::BORDER))
                                                            .rounded(theme::radius_sm())
                                                            .flex()
                                                            .flex_col()
                                                            .children(CATEGORIES.iter().enumerate().map(|(idx, &c)| {
                                                                div()
                                                                    .id(SharedString::from(format!("cat-{}", c)))
                                                                    .px(px(10.0))
                                                                    .py(px(6.0))
                                                                    .text_size(px(12.5))
                                                                    .text_color(color(theme::TEXT_PRIMARY))
                                                                    .cursor_pointer()
                                                                    .hover(|s| s.bg(color(theme::BG_SURFACE)))
                                                                    .on_mouse_down(
                                                                        MouseButton::Left,
                                                                        cx.listener(move |this, _, _, cx| {
                                                                            if let Some(ref mut s) = this.staged {
                                                                                s.category_idx = idx;
                                                                                s.category_menu_open = false;
                                                                                cx.notify();
                                                                            }
                                                                        }),
                                                                    )
                                                                    .child(c)
                                                            })),
                                                    )
                                                }),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .gap(px(12.0))
                                        .child(labeled_field("Launch Arguments", self.input_launch_args.clone()))
                                        .child(labeled_field("Environment Variables", self.input_env_vars.clone())),
                                ),
                        )
                    })
                    // Installing progress bar
                    .when(self.is_installing, |el| {
                        el.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .font_family("monospace")
                                        .text_color(color(theme::TEXT_MUTED))
                                        .child("Extracting & configuring shortcuts..."),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .h(px(4.0))
                                        .bg(color(theme::BG_ELEVATED))
                                        .rounded(px(2.0))
                                        .overflow_hidden()
                                        .child(
                                            div()
                                                .w(px(260.0))
                                                .h_full()
                                                .bg(color(theme::ACCENT)),
                                        ),
                                ),
                        )
                    })
                    // Footer buttons
                    .child(
                        div()
                            .pt(px(6.0))
                            .flex()
                            .items_center()
                            .justify_end()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .id("cancel-install")
                                    .px(px(14.0))
                                    .py(px(7.0))
                                    .rounded(theme::radius_sm())
                                    .text_size(px(13.0))
                                    .text_color(color(theme::TEXT_MUTED))
                                    .cursor_pointer()
                                    .hover(|s| s.text_color(color(theme::TEXT_PRIMARY)))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            if !this.is_installing {
                                                this.staged = None;
                                                this.status_message = None;
                                                cx.notify();
                                            }
                                        }),
                                    )
                                    .child("Cancel"),
                            )
                            .child(
                                div()
                                    .id("confirm-install")
                                    .px(px(16.0))
                                    .py(px(7.0))
                                    .bg(if self.is_installing {
                                        color(theme::BG_ELEVATED)
                                    } else {
                                        color(theme::ACCENT)
                                    })
                                    .when(!self.is_installing, |d| {
                                        d.hover(|s| s.bg(color(theme::ACCENT_HOVER)))
                                            .cursor_pointer()
                                    })
                                    .rounded(theme::radius_sm())
                                    .text_size(px(13.0))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(if self.is_installing {
                                        color(theme::TEXT_MUTED)
                                    } else {
                                        color(theme::ACCENT_TEXT)
                                    })
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.perform_install(cx);
                                        }),
                                    )
                                    .child(if self.is_installing {
                                        "Installing..."
                                    } else if is_updating {
                                        "Update"
                                    } else {
                                        "Install"
                                    }),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn render_installed_page(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let query = self.input_search.read(cx).text().trim().to_lowercase();
        let all_apps: Vec<AppRecord> = self.manager.list_apps().into_iter().cloned().collect();
        let total = all_apps.len();
        let filtered: Vec<AppRecord> = all_apps
            .into_iter()
            .filter(|a| {
                query.is_empty()
                    || a.name.to_lowercase().contains(&query)
                    || a.command_name.to_lowercase().contains(&query)
            })
            .collect();
        let shown = filtered.len();

        div()
            .flex_1()
            .p(px(20.0))
            .flex()
            .flex_col()
            .gap(px(14.0))
            // Search bar + counter
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .px(px(10.0))
                            .h(px(36.0))
                            .bg(color(theme::BG_SURFACE))
                            .border_1()
                            .border_color(color(theme::BORDER))
                            .rounded(theme::radius_sm())
                            .child(
                                svg()
                                    .path("icons/magnifying-glass.svg")
                                    .size(px(14.0))
                                    .text_color(color(theme::TEXT_MUTED)),
                            )
                            .child(div().flex_1().child(self.input_search.clone())),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .font_family("monospace")
                            .text_color(color(theme::TEXT_MUTED))
                            .child(format!("{} / {}", shown, total)),
                    ),
            )
            // App list
            .child(
                div()
                    .id("installed-scroll")
                    .flex_1()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .when(filtered.is_empty(), |el| {
                        el.child(
                            div()
                                .py(px(40.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(px(13.0))
                                .text_color(color(theme::TEXT_MUTED))
                                .child(if total == 0 {
                                    "No applications installed yet."
                                } else {
                                    "No matching applications."
                                }),
                        )
                    })
                    .children(filtered.into_iter().map(|app| {
                        let name = app.name.clone();
                        let name_for_drop = name.clone();
                        let name_for_launch = name.clone();
                        let name_for_update = name.clone();
                        let name_for_menu = name.clone();
                        let name_for_open_dir = name.clone();
                        let name_for_edit = name.clone();
                        let name_for_save_edit = name.clone();
                        let name_for_rollback = name.clone();
                        let name_for_del_backup = name.clone();
                        let name_for_uninstall = name.clone();
                        let install_dir_open = app.install_dir.clone();
                        let app_clone_edit = app.clone();
                        let is_editing = self.editing_app.as_deref() == Some(name.as_str());

                        let cmd_display = if app.command_name.is_empty() {
                            app.name.clone()
                        } else {
                            app.command_name.clone()
                        };
                        let kind = match app.app_type {
                            AppType::Gui => "GUI",
                            AppType::Cli => "CLI",
                        };
                        let meta = format!(
                            "{} · {} · {} · ~/.local/bin/{}",
                            app.version,
                            format_bytes(app.size_bytes),
                            kind,
                            cmd_display
                        );
                        let menu_open = self.open_menu_app.as_deref() == Some(name.as_str());
                        let app_clone_launch = app.clone();
                        let has_backup = app.has_backup;
                        let backup_ver = app
                            .backup_version
                            .clone()
                            .unwrap_or_else(|| "previous".to_string());
                        let backup_size = format_bytes(app.backup_size_bytes);

                        div()
                            .id(SharedString::from(format!("app-card-{}", name)))
                            .p(px(12.0))
                            .bg(color(theme::BG_SURFACE))
                            .border_1()
                            .border_color(color(theme::BORDER))
                            .rounded(theme::radius_md())
                            .flex()
                            .flex_col()
                            .gap(px(8.0))
                            .on_drop(cx.listener(move |this, paths: &ExternalPaths, _, cx| {
                                if let Some(first) = paths.paths().first() {
                                    this.stage_archive(
                                        first.clone(),
                                        Some(name_for_drop.clone()),
                                        cx,
                                    );
                                }
                            }))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(12.0))
                                            .child(render_app_icon(&app))
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_col()
                                                    .gap(px(2.0))
                                                    .child(
                                                        div()
                                                            .text_size(px(14.0))
                                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                                            .text_color(color(theme::TEXT_PRIMARY))
                                                            .child(app.name.clone()),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_size(px(12.0))
                                                            .font_family("monospace")
                                                            .text_color(color(theme::TEXT_MUTED))
                                                            .child(meta),
                                                    ),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(8.0))
                                            .child(
                                                div()
                                                    .id(SharedString::from(format!("launch-{}", name_for_launch)))
                                                    .size(px(30.0))
                                                    .rounded(theme::radius_sm())
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .cursor_pointer()
                                                    .hover(|s| s.bg(color(theme::BG_ELEVATED)))
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(move |this, _, _, cx| {
                                                            this.launch_app(&app_clone_launch, cx);
                                                        }),
                                                    )
                                                    .child(
                                                        svg()
                                                            .path(if app.app_type == AppType::Gui {
                                                                "icons/play.svg"
                                                            } else {
                                                                "icons/terminal.svg"
                                                            })
                                                            .size(px(15.0))
                                                            .text_color(color(theme::TEXT_MUTED)),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .id(SharedString::from(format!("update-{}", name_for_update)))
                                                    .px(px(12.0))
                                                    .py(px(5.0))
                                                    .bg(color(theme::BG_ELEVATED))
                                                    .border_1()
                                                    .border_color(color(theme::BORDER))
                                                    .rounded(theme::radius_sm())
                                                    .text_size(px(12.5))
                                                    .text_color(color(theme::TEXT_PRIMARY))
                                                    .cursor_pointer()
                                                    .hover(|s| s.border_color(color(theme::TEXT_MUTED)))
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(move |this, _, _, cx| {
                                                            this.browse_archive(Some(name_for_update.clone()), cx);
                                                        }),
                                                    )
                                                    .child("Update"),
                                            )
                                            .child(
                                                div()
                                                    .id(SharedString::from(format!("menu-{}", name_for_menu)))
                                                    .size(px(30.0))
                                                    .rounded(theme::radius_sm())
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .cursor_pointer()
                                                    .hover(|s| s.bg(color(theme::BG_ELEVATED)))
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(move |this, _, _, cx| {
                                                            if this.open_menu_app.as_deref() == Some(name_for_menu.as_str()) {
                                                                this.open_menu_app = None;
                                                            } else {
                                                                this.open_menu_app = Some(name_for_menu.clone());
                                                            }
                                                            cx.notify();
                                                        }),
                                                    )
                                                    .child(
                                                        svg()
                                                            .path("icons/dots-three.svg")
                                                            .size(px(16.0))
                                                            .text_color(color(theme::TEXT_MUTED)),
                                                    ),
                                            ),
                                    ),
                            )
                            .when(menu_open, |el| {
                                el.child(
                                    div()
                                        .pt(px(8.0))
                                        .border_t_1()
                                        .border_color(color(theme::BORDER))
                                        .flex()
                                        .items_center()
                                        .justify_end()
                                        .gap(px(8.0))
                                        .child(
                                            div()
                                                .id(SharedString::from(format!("opendir-{}", name_for_open_dir)))
                                                .px(px(10.0))
                                                .py(px(5.0))
                                                .bg(color(theme::BG_ELEVATED))
                                                .border_1()
                                                .border_color(color(theme::BORDER))
                                                .rounded(theme::radius_sm())
                                                .flex()
                                                .items_center()
                                                .gap(px(6.0))
                                                .text_size(px(12.0))
                                                .text_color(color(theme::TEXT_PRIMARY))
                                                .cursor_pointer()
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(move |this, _, _, cx| {
                                                        let _ = std::process::Command::new("xdg-open")
                                                            .arg(&install_dir_open)
                                                            .spawn();
                                                        this.open_menu_app = None;
                                                        cx.notify();
                                                    }),
                                                )
                                                .child(svg().path("icons/folder-open.svg").size(px(13.0)))
                                                .child("Open Folder"),
                                        )
                                        .child(
                                            div()
                                                .id(SharedString::from(format!("editcfg-{}", name_for_edit)))
                                                .px(px(10.0))
                                                .py(px(5.0))
                                                .bg(color(theme::BG_ELEVATED))
                                                .border_1()
                                                .border_color(color(theme::BORDER))
                                                .rounded(theme::radius_sm())
                                                .flex()
                                                .items_center()
                                                .gap(px(6.0))
                                                .text_size(px(12.0))
                                                .text_color(color(theme::TEXT_PRIMARY))
                                                .cursor_pointer()
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(move |this, _, _, cx| {
                                                        this.open_edit_settings(&app_clone_edit, cx);
                                                    }),
                                                )
                                                .child(svg().path("icons/sliders-horizontal.svg").size(px(13.0)))
                                                .child("Edit Settings"),
                                        )
                                        .when(has_backup, |m| {
                                            m.child(
                                                div()
                                                    .id(SharedString::from(format!("rb-{}", name_for_rollback)))
                                                    .px(px(10.0))
                                                    .py(px(5.0))
                                                    .bg(color(theme::BG_ELEVATED))
                                                    .border_1()
                                                    .border_color(color(theme::BORDER))
                                                    .rounded(theme::radius_sm())
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(6.0))
                                                    .text_size(px(12.0))
                                                    .text_color(color(theme::AMBER))
                                                    .cursor_pointer()
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(move |this, _, _, cx| {
                                                            match this.manager.rollback(&name_for_rollback) {
                                                                Ok(rec) => {
                                                                    this.status_message = Some((
                                                                        format!("Rolled back {} to {}", rec.name, rec.version),
                                                                        false,
                                                                    ));
                                                                }
                                                                Err(e) => {
                                                                    this.status_message = Some((e.to_string(), true));
                                                                }
                                                            }
                                                            this.open_menu_app = None;
                                                            cx.notify();
                                                        }),
                                                    )
                                                    .child(svg().path("icons/arrow-counter-clockwise.svg").size(px(13.0)))
                                                    .child(format!("Rollback ({})", backup_ver)),
                                            )
                                            .child(
                                                div()
                                                    .id(SharedString::from(format!("delb-{}", name_for_del_backup)))
                                                    .px(px(10.0))
                                                    .py(px(5.0))
                                                    .bg(color(theme::BG_ELEVATED))
                                                    .border_1()
                                                    .border_color(color(theme::BORDER))
                                                    .rounded(theme::radius_sm())
                                                    .text_size(px(12.0))
                                                    .text_color(color(theme::TEXT_MUTED))
                                                    .cursor_pointer()
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(move |this, _, _, cx| {
                                                            let _ = this.manager.delete_backup(&name_for_del_backup);
                                                            this.open_menu_app = None;
                                                            cx.notify();
                                                        }),
                                                    )
                                                    .child(format!("Delete Backup ({})", backup_size)),
                                            )
                                        })
                                        .child(
                                            div()
                                                .id(SharedString::from(format!("uninst-{}", name_for_uninstall)))
                                                .px(px(10.0))
                                                .py(px(5.0))
                                                .bg(color(theme::BG_ELEVATED))
                                                .border_1()
                                                .border_color(color(theme::BORDER))
                                                .rounded(theme::radius_sm())
                                                .flex()
                                                .items_center()
                                                .gap(px(6.0))
                                                .text_size(px(12.0))
                                                .text_color(color(theme::RED))
                                                .cursor_pointer()
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(move |this, _, _, cx| {
                                                        match this.manager.uninstall(&name_for_uninstall) {
                                                            Ok(()) => {
                                                                this.status_message = Some((
                                                                    format!("Uninstalled {}", name_for_uninstall),
                                                                    false,
                                                                ));
                                                            }
                                                            Err(e) => {
                                                                this.status_message = Some((e.to_string(), true));
                                                            }
                                                        }
                                                        this.open_menu_app = None;
                                                        cx.notify();
                                                    }),
                                                )
                                                .child(svg().path("icons/trash.svg").size(px(13.0)))
                                                .child("Uninstall"),
                                        ),
                                )
                            })
                            .when(is_editing, |el| {
                                el.child(
                                    div()
                                        .pt(px(10.0))
                                        .border_t_1()
                                        .border_color(color(theme::BORDER))
                                        .flex()
                                        .flex_col()
                                        .gap(px(10.0))
                                        .child(
                                            div()
                                                .flex()
                                                .gap(px(10.0))
                                                .child(labeled_field("Category", self.input_edit_category.clone()))
                                                .child(labeled_field("Custom Icon", self.input_edit_icon.clone())),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .gap(px(10.0))
                                                .child(labeled_field("Launch Arguments", self.input_edit_args.clone()))
                                                .child(labeled_field("Environment Variables", self.input_edit_env.clone())),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .justify_end()
                                                .gap(px(8.0))
                                                .child(
                                                    div()
                                                        .id("cancel-edit-cfg")
                                                        .px(px(12.0))
                                                        .py(px(5.0))
                                                        .text_size(px(12.0))
                                                        .text_color(color(theme::TEXT_MUTED))
                                                        .cursor_pointer()
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            cx.listener(|this, _, _, cx| {
                                                                this.editing_app = None;
                                                                cx.notify();
                                                            }),
                                                        )
                                                        .child("Cancel"),
                                                )
                                                .child(
                                                    div()
                                                        .id(SharedString::from(format!("save-edit-{}", name_for_save_edit)))
                                                        .px(px(14.0))
                                                        .py(px(5.0))
                                                        .bg(color(theme::ACCENT))
                                                        .rounded(theme::radius_sm())
                                                        .text_size(px(12.0))
                                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                                        .text_color(color(theme::ACCENT_TEXT))
                                                        .cursor_pointer()
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            cx.listener(move |this, _, _, cx| {
                                                                this.save_edit_settings(&name_for_save_edit, cx);
                                                            }),
                                                        )
                                                        .child("Save"),
                                                ),
                                        ),
                                )
                            })
                    })),
            )
            .into_any_element()
    }

    fn render_history_page(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let total_backup_bytes = self.manager.total_backup_size();
        let backup_count = self
            .manager
            .list_apps()
            .iter()
            .filter(|a| a.has_backup)
            .count();
        let history: Vec<_> = self.manager.history().iter().rev().cloned().collect();

        div()
            .flex_1()
            .p(px(20.0))
            .flex()
            .flex_col()
            .gap(px(14.0))
            // Backup summary bar
            .child(
                div()
                    .p(px(14.0))
                    .bg(color(theme::BG_SURFACE))
                    .border_1()
                    .border_color(color(theme::BORDER))
                    .rounded(theme::radius_md())
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(13.0))
                            .font_family("monospace")
                            .text_color(color(theme::TEXT_PRIMARY))
                            .child(format!(
                                "{} in {} rollback backup{}",
                                format_bytes(total_backup_bytes),
                                backup_count,
                                if backup_count == 1 { "" } else { "s" }
                            )),
                    )
                    .child(
                        div()
                            .id("clear-backups-btn")
                            .px(px(12.0))
                            .py(px(6.0))
                            .bg(color(theme::BG_ELEVATED))
                            .border_1()
                            .border_color(color(theme::BORDER))
                            .rounded(theme::radius_sm())
                            .text_size(px(12.5))
                            .text_color(if backup_count > 0 {
                                color(theme::TEXT_PRIMARY)
                            } else {
                                color(theme::TEXT_DIM)
                            })
                            .cursor_pointer()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    if let Ok(freed) = this.manager.clean_all_backups() {
                                        this.status_message = Some((
                                            format!("Cleared backups ({} freed)", format_bytes(freed)),
                                            false,
                                        ));
                                        cx.notify();
                                    }
                                }),
                            )
                            .child("Clear Backups"),
                    ),
            )
            // Log list
            .child(
                div()
                    .id("history-scroll")
                    .flex_1()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .when(history.is_empty(), |el| {
                        el.child(
                            div()
                                .py(px(40.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(px(13.0))
                                .text_color(color(theme::TEXT_MUTED))
                                .child("No activity recorded yet."),
                        )
                    })
                    .children(history.into_iter().map(|entry| {
                        let (action_label, action_color) = match entry.action {
                            HistoryAction::Install => ("Install", color(theme::TEXT_PRIMARY)),
                            HistoryAction::Update => ("Update", color(theme::TEXT_PRIMARY)),
                            HistoryAction::Rollback => ("Rollback", color(theme::AMBER)),
                            HistoryAction::Uninstall => ("Uninstall", color(theme::RED)),
                            HistoryAction::CleanBackups => ("Clean", color(theme::TEXT_MUTED)),
                        };
                        let ts = entry.timestamp.format("%Y-%m-%d %H:%M").to_string();
                        let version_str = match entry.details {
                            Some(ref d) => format!("{} ({})", entry.version, d),
                            None => entry.version.clone(),
                        };

                        div()
                            .py(px(11.0))
                            .px(px(4.0))
                            .border_b_1()
                            .border_color(color(theme::BORDER_SUBTLE))
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(16.0))
                                    .child(
                                        div()
                                            .w(px(76.0))
                                            .text_size(px(13.0))
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .text_color(action_color)
                                            .child(action_label),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(13.0))
                                            .text_color(color(theme::TEXT_PRIMARY))
                                            .child(entry.app_name),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.5))
                                            .font_family("monospace")
                                            .text_color(color(theme::TEXT_MUTED))
                                            .child(version_str),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .font_family("monospace")
                                    .text_color(color(theme::TEXT_DIM))
                                    .child(ts),
                            )
                    })),
            )
    }

    fn render_settings_page(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let health = self.manager.check_path_health();
        let paths = self.manager.paths().clone();

        let storage_rows = vec![
            ("Applications", shorten_home(&paths.apps_dir)),
            ("Symlinks", shorten_home(&paths.bin_dir)),
            ("Desktop Entries", shorten_home(&paths.applications_dir)),
            (
                "Companion CLI",
                shorten_home(&paths.bin_dir.join("tarbin")),
            ),
        ];
        let registry_display = shorten_home(&paths.registry_file);

        div()
            .flex_1()
            .p(px(20.0))
            .flex()
            .flex_col()
            .gap(px(18.0))
            // Environment & $PATH
            .child(
                div()
                    .pb(px(14.0))
                    .border_b_1()
                    .border_color(color(theme::BORDER))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .size(px(7.0))
                                    .rounded(px(4.0))
                                    .bg(if health.in_path {
                                        color(theme::ACCENT)
                                    } else {
                                        color(theme::AMBER)
                                    }),
                            )
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(color(theme::TEXT_PRIMARY))
                                    .child("Environment & $PATH"),
                            )
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .font_family("monospace")
                                    .text_color(color(theme::TEXT_MUTED))
                                    .child(if health.in_path {
                                        "Active in $PATH"
                                    } else {
                                        "~/.local/bin missing from $PATH"
                                    }),
                            ),
                    )
                    .when(!health.in_path, |el| {
                        el.child(
                            div()
                                .id("copy-path-cmd")
                                .px(px(10.0))
                                .py(px(5.0))
                                .bg(color(theme::BG_ELEVATED))
                                .border_1()
                                .border_color(color(theme::BORDER))
                                .rounded(theme::radius_sm())
                                .text_size(px(12.0))
                                .text_color(color(theme::TEXT_PRIMARY))
                                .cursor_pointer()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                            "export PATH=\"$HOME/.local/bin:$PATH\"".to_string(),
                                        ));
                                        this.copied_label = Some("path".to_string());
                                        cx.notify();
                                    }),
                                )
                                .child("Copy export PATH"),
                        )
                    }),
            )
            // Storage Locations
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(
                        div()
                            .text_size(px(13.0))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(color(theme::TEXT_PRIMARY))
                            .child("Storage Locations"),
                    )
                    .child(
                        div()
                            .bg(color(theme::BG_SURFACE))
                            .border_1()
                            .border_color(color(theme::BORDER))
                            .rounded(theme::radius_md())
                            .flex()
                            .flex_col()
                            .children(storage_rows.into_iter().enumerate().map(|(idx, (label, path_str))| {
                                let copy_val = path_str.clone();
                                let is_copied = self.copied_label.as_deref() == Some(label);
                                let row = div()
                                    .px(px(14.0))
                                    .py(px(11.0))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_size(px(13.0))
                                            .text_color(color(theme::TEXT_MUTED))
                                            .child(label),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(10.0))
                                            .child(
                                                div()
                                                    .text_size(px(12.5))
                                                    .font_family("monospace")
                                                    .text_color(color(theme::TEXT_PRIMARY))
                                                    .child(path_str),
                                            )
                                            .child(
                                                div()
                                                    .id(SharedString::from(format!("copy-{}", label)))
                                                    .size(px(26.0))
                                                    .rounded(theme::radius_sm())
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .cursor_pointer()
                                                    .hover(|s| s.bg(color(theme::BG_ELEVATED)))
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(move |this, _, _, cx| {
                                                            cx.write_to_clipboard(
                                                                gpui::ClipboardItem::new_string(
                                                                    copy_val.clone(),
                                                                ),
                                                            );
                                                            this.copied_label = Some(label.to_string());
                                                            cx.notify();
                                                        }),
                                                    )
                                                    .child(
                                                        svg()
                                                            .path(if is_copied {
                                                                "icons/check.svg"
                                                            } else {
                                                                "icons/copy.svg"
                                                            })
                                                            .size(px(14.0))
                                                            .text_color(if is_copied {
                                                                color(theme::ACCENT)
                                                            } else {
                                                                color(theme::TEXT_MUTED)
                                                            }),
                                                    ),
                                            ),
                                    );
                                if idx > 0 {
                                    row.border_t_1().border_color(color(theme::BORDER_SUBTLE))
                                } else {
                                    row
                                }
                            })),
                    ),
            )
            // Registry Portability
            .child(
                div()
                    .pt(px(8.0))
                    .border_t_1()
                    .border_color(color(theme::BORDER))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(3.0))
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(color(theme::TEXT_PRIMARY))
                                    .child("Registry Portability"),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .font_family("monospace")
                                    .text_color(color(theme::TEXT_MUTED))
                                    .child(registry_display),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .id("export-reg")
                                    .px(px(12.0))
                                    .py(px(6.0))
                                    .bg(color(theme::BG_ELEVATED))
                                    .border_1()
                                    .border_color(color(theme::BORDER))
                                    .rounded(theme::radius_sm())
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .text_size(px(12.5))
                                    .text_color(color(theme::TEXT_PRIMARY))
                                    .cursor_pointer()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|_this, _, _, cx| {
                                            let bg = cx.background_executor().spawn(async move {
                                                rfd::FileDialog::new()
                                                    .set_file_name("registry.json")
                                                    .save_file()
                                            });
                                            cx.spawn(async move |this, cx| {
                                                if let Some(dest) = bg.await {
                                                    let _ = this.update(cx, |this, cx| {
                                                        match this.manager.export_registry(&dest) {
                                                            Ok(()) => {
                                                                this.status_message = Some((
                                                                    format!("Exported registry to {}", dest.display()),
                                                                    false,
                                                                ));
                                                            }
                                                            Err(e) => {
                                                                this.status_message = Some((e.to_string(), true));
                                                            }
                                                        }
                                                        cx.notify();
                                                    });
                                                }
                                            })
                                            .detach();
                                        }),
                                    )
                                    .child(svg().path("icons/download-simple.svg").size(px(14.0)))
                                    .child("Export registry.json"),
                            )
                            .child(
                                div()
                                    .id("import-reg")
                                    .px(px(12.0))
                                    .py(px(6.0))
                                    .bg(color(theme::BG_ELEVATED))
                                    .border_1()
                                    .border_color(color(theme::BORDER))
                                    .rounded(theme::radius_sm())
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .text_size(px(12.5))
                                    .text_color(color(theme::TEXT_PRIMARY))
                                    .cursor_pointer()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|_this, _, _, cx| {
                                            let bg = cx.background_executor().spawn(async move {
                                                rfd::FileDialog::new()
                                                    .add_filter("JSON", &["json"])
                                                    .pick_file()
                                            });
                                            cx.spawn(async move |this, cx| {
                                                if let Some(src) = bg.await {
                                                    let _ = this.update(cx, |this, cx| {
                                                        match this.manager.import_registry(&src) {
                                                            Ok(()) => {
                                                                this.status_message = Some((
                                                                    "Imported registry.json".to_string(),
                                                                    false,
                                                                ));
                                                            }
                                                            Err(e) => {
                                                                this.status_message = Some((e.to_string(), true));
                                                            }
                                                        }
                                                        cx.notify();
                                                    });
                                                }
                                            })
                                            .detach();
                                        }),
                                    )
                                    .child(svg().path("icons/upload-simple.svg").size(px(14.0)))
                                    .child("Import registry.json"),
                            ),
                    ),
            )
    }
}

impl Render for TarbinApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let status = self.status_message.clone();

        div()
            .size_full()
            .font_family("Archivo")
            .bg(color(theme::BG_BASE))
            .text_color(color(theme::TEXT_PRIMARY))
            .flex()
            .child(self.render_sidebar(cx))
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(self.render_top_bar(cx))
                    .when_some(status, |el, (msg, is_err)| {
                        el.child(
                            div()
                                .mx(px(20.0))
                                .mt(px(12.0))
                                .px(px(12.0))
                                .py(px(8.0))
                                .bg(color(theme::BG_SURFACE))
                                .border_1()
                                .border_color(if is_err {
                                    color(theme::RED)
                                } else {
                                    color(theme::ACCENT)
                                })
                                .rounded(theme::radius_sm())
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .text_size(px(12.5))
                                        .text_color(color(theme::TEXT_PRIMARY))
                                        .child(msg),
                                )
                                .child(
                                    div()
                                        .id("dismiss-status")
                                        .cursor_pointer()
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, _, cx| {
                                                this.status_message = None;
                                                cx.notify();
                                            }),
                                        )
                                        .child(
                                            svg()
                                                .path("icons/x.svg")
                                                .size(px(13.0))
                                                .text_color(color(theme::TEXT_MUTED)),
                                        ),
                                ),
                        )
                    })
                    .child(match self.page {
                        Page::Install => self.render_install_page(cx).into_any_element(),
                        Page::Installed => self.render_installed_page(cx).into_any_element(),
                        Page::History => self.render_history_page(cx).into_any_element(),
                        Page::Settings => self.render_settings_page(cx).into_any_element(),
                    }),
            )
    }
}

fn labeled_field(label: &'static str, input: Entity<TextInput>) -> impl IntoElement {
    div()
        .flex_1()
        .flex()
        .flex_col()
        .gap(px(5.0))
        .child(
            div()
                .text_size(px(12.0))
                .text_color(color(theme::TEXT_MUTED))
                .child(label),
        )
        .child(input)
}

fn summary_row(label: &'static str, value: &str) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .justify_between()
        .child(
            div()
                .text_size(px(12.0))
                .text_color(color(theme::TEXT_MUTED))
                .child(label),
        )
        .child(
            div()
                .text_size(px(12.0))
                .font_family("monospace")
                .text_color(color(theme::TEXT_PRIMARY))
                .child(value.to_string()),
        )
}

fn render_app_icon(app: &AppRecord) -> impl IntoElement {
    let box_el = div()
        .size(px(36.0))
        .bg(color(theme::BG_ELEVATED))
        .border_1()
        .border_color(color(theme::BORDER))
        .rounded(theme::radius_sm())
        .flex()
        .items_center()
        .justify_center();

    if let Some(ref icon_path) = app.icon_path {
        if icon_path.exists() {
            return box_el.child(img(icon_path.clone()).size(px(22.0)));
        }
    }

    let fallback = if app.app_type == AppType::Cli {
        "icons/terminal.svg"
    } else {
        "icons/cube.svg"
    };
    box_el.child(
        svg()
            .path(fallback)
            .size(px(18.0))
            .text_color(color(theme::TEXT_MUTED)),
    )
}

fn shorten_home(path: &Path) -> String {
    let s = path.display().to_string();
    if let Ok(home) = std::env::var("HOME") {
        if let Some(rest) = s.strip_prefix(&home) {
            return format!("~{}", rest);
        }
    }
    s
}

fn sanitize_cmd(name: &str) -> String {
    name.trim()
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' })
        .collect()
}

fn parse_name_and_version(filename: &str) -> (String, String) {
    let base = filename
        .strip_suffix(".tar.gz")
        .or_else(|| filename.strip_suffix(".tgz"))
        .or_else(|| filename.strip_suffix(".tar.xz"))
        .or_else(|| filename.strip_suffix(".txz"))
        .or_else(|| filename.strip_suffix(".tar.zst"))
        .or_else(|| filename.strip_suffix(".tzst"))
        .or_else(|| filename.strip_suffix(".zip"))
        .unwrap_or(filename);

    let parts: Vec<&str> = base.split('-').collect();
    if let Some(pos) = parts
        .iter()
        .position(|p| p.chars().next().map(|c| c.is_ascii_digit() || c == 'v').unwrap_or(false))
    {
        let name = parts[..pos].join("-");
        let ver = parts[pos]
            .trim_start_matches('v')
            .to_string();
        if !name.is_empty() {
            return (name, ver);
        }
    }
    (base.to_string(), "1.0.0".to_string())
}

fn collect_binary_candidates(preview: &ArchivePreview, app_hint: &str) -> Vec<PathBuf> {
    let hint = app_hint.to_lowercase();
    let mut cands: Vec<PathBuf> = preview
        .entries
        .iter()
        .filter(|e| e.is_executable && !e.is_dir && !e.is_symlink)
        .filter_map(|e| {
            let rel = if let Some(ref prefix) = preview.root_prefix {
                e.path.strip_prefix(prefix).ok()?.to_path_buf()
            } else {
                e.path.clone()
            };
            if rel.as_os_str().is_empty() {
                return None;
            }
            let full = rel.to_string_lossy().to_lowercase();
            // Skip shared libraries, scripts, or deeply nested resources
            if full.ends_with(".so")
                || full.contains(".so.")
                || full.ends_with(".sh")
                || full.ends_with(".py")
                || full.contains("resources/")
                || full.contains("node_modules/")
                || full.contains("extensions/")
            {
                return None;
            }
            Some(rel)
        })
        .collect();

    cands.sort_by(|a, b| {
        let score = |p: &PathBuf| -> i32 {
            let mut s = 0;
            let name = p
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default()
                .to_lowercase();
            if name == hint {
                s += 120;
            } else if !hint.is_empty() && name.starts_with(&hint) {
                s += 60;
            }
            let depth = p.components().count();
            if depth == 1 {
                s += 60;
            } else if depth == 2 && p.starts_with("bin") {
                s += 55;
            } else {
                s -= (depth as i32) * 15;
            }
            if matches!(
                name.as_str(),
                "bun" | "node" | "rg" | "chrome-sandbox" | "chrome_crashpad_handler"
            ) {
                s -= 80;
            }
            s
        };
        score(b).cmp(&score(a)).then_with(|| a.cmp(b))
    });
    cands.truncate(6);
    cands
}

fn extract_preview_icon(
    archive_path: &Path,
    preview: &ArchivePreview,
    app_hint: &str,
) -> Option<PathBuf> {
    let hint = app_hint.to_lowercase();
    let best_entry = preview
        .entries
        .iter()
        .filter(|e| !e.is_dir && !e.is_symlink)
        .filter(|e| {
            e.path
                .extension()
                .and_then(|x| x.to_str())
                .map(|x| matches!(x.to_lowercase().as_str(), "png" | "svg"))
                .unwrap_or(false)
        })
        .max_by_key(|e| {
            let p = &e.path;
            let mut score = 0i32;
            let depth = p.components().count();
            let stem = p
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or_default()
                .to_lowercase();
            let full = p.to_string_lossy().to_lowercase();

            if !hint.is_empty() && stem == hint {
                score += 120;
            } else if !hint.is_empty() && stem.contains(&hint) {
                score += 60;
            }
            if depth <= 2 {
                score += 70;
            } else if full.contains("share/icons") || full.contains("resources/linux") {
                score += 55;
            } else {
                score -= (depth as i32) * 15;
            }
            if full.contains("extensions/")
                || full.contains("node_modules/")
                || full.contains("sponsors/")
                || full.contains("docs/")
            {
                score -= 120;
            }
            score
        })?;

    let bytes = extract_single_entry(archive_path, &best_entry.path).ok()??;
    let ext = best_entry
        .path
        .extension()
        .and_then(|x| x.to_str())
        .unwrap_or("png");
    let out_path = std::env::temp_dir().join(format!("tarbin-preview-{}.{}", hint, ext));
    std::fs::write(&out_path, bytes).ok()?;
    Some(out_path)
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
