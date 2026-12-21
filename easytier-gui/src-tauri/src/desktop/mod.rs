mod backend;
mod config;
mod tray;
mod ui;

use anyhow::{Context as _, Result};
use backend::{Command, Settings};
use easytier::common::{
    config::{FileLoggerConfig, LoggingConfig},
    log,
};
use easytier_core::management::application_snapshot::SnapshotBackend;
use gpui::{App, AppContext, Application, Bounds, WindowBounds, WindowOptions, px, size};
use gpui_component::{Root, Theme};
use std::{fs, path::Path};
use tokio::sync::mpsc;

fn tr(zh: &'static str, en: &'static str) -> &'static str {
    if gpui_component::locale().starts_with("zh") {
        zh
    } else {
        en
    }
}
fn set_language(pref: &str) {
    let locale = match pref {
        "en" | "zh-CN" => pref,
        _ if sys_locale::get_locale().is_some_and(|s| s.starts_with("zh")) => "zh-CN",
        _ => "en",
    };
    gpui_component::set_locale(locale);
}
fn apply_theme(window: &mut gpui::Window, cx: &mut App) {
    Theme::sync_system_appearance(Some(window), cx);
    let theme = Theme::global_mut(cx);
    let dark = theme.is_dark();
    theme.colors.primary = gpui::rgb(if dark { 0x83acff } else { 0x285ddd }).into();
    theme.colors.primary_hover = gpui::rgb(if dark { 0xa1c0ff } else { 0x204fc5 }).into();
    theme.colors.primary_active = gpui::rgb(if dark { 0x7295ea } else { 0x1943ab }).into();
}

pub fn run() -> Result<()> {
    let dir = dirs::data_dir()
        .context("Missing application data directory")?
        .join("com.kkrainbow.easytier");
    let logs = dir.join("logs");
    fs::create_dir_all(&logs)?;
    let lock = fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join("desktop.lock"))?;
    let activation = dir.join("desktop.show");
    match lock.try_lock() {
        Ok(()) => (),
        Err(fs::TryLockError::WouldBlock) => {
            fs::write(activation, b"")?;
            return Ok(());
        }
        Err(fs::TryLockError::Error(e)) => return Err(e.into()),
    }
    set_language(&fs::read_to_string(dir.join("language")).unwrap_or_default());
    easytier::utils::init_crypto_provider();
    let runtime = tokio::runtime::Runtime::new()?;
    let _guard = runtime.enter();
    log::init(
        &LoggingConfig::builder()
            .file_logger(FileLoggerConfig {
                dir: Some(logs.to_string_lossy().into_owned()),
                level: None,
                file: None,
                size_mb: None,
                count: None,
            })
            .build(),
        true,
    )?;
    #[cfg(target_os = "linux")]
    if let Err(error) = easytier::instance::dns_server::recover_system_dns_at_startup() {
        eprintln!("Could not restore system DNS before startup: {error}");
    }
    let (tx, rx) = mpsc::unbounded_channel();
    let (events, updates) = mpsc::unbounded_channel();
    let settings = load_settings(&dir)?;
    // The lock owner consumes activation requests even when its window is hidden.
    let activate = events.clone();
    runtime.spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_millis(350));
        loop {
            interval.tick().await;
            if activation.exists()
                && fs::remove_file(&activation).is_ok()
                && activate.send(backend::Event::Show).is_err()
            {
                break;
            }
        }
    });
    let tray = tray::Tray {
        commands: tx.clone(),
        events: events.clone(),
    };
    let task = runtime.spawn(backend::worker(dir.clone(), rx, events));
    tx.send(Command::Connect(settings.clone())).ok();
    #[cfg(unix)]
    {
        let tx = tx.clone();
        let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
        runtime.spawn(async move {
            tokio::select! { _ = tokio::signal::ctrl_c() => (), _ = term.recv() => () }
            let _ = tx.send(Command::Quit);
        });
    }
    let quit = tx.clone();
    Application::new()
        .with_assets(gpui_component_assets::Assets)
        .run(move |cx: &mut App| {
            gpui_component::init(cx);
            let bounds = Bounds::centered(None, size(px(1080.), px(740.)), cx);
            let result = cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    window_min_size: Some(size(px(700.), px(510.))),
                    app_id: Some("com.kkrainbow.easytier".into()),
                    ..Default::default()
                },
                move |window, cx| {
                    window.set_window_title("EasyTier");
                    apply_theme(window, cx);
                    window.observe_window_appearance(apply_theme).detach();
                    let tray = tray::install(tray).ok();
                    let view = cx
                        .new(|cx| ui::Dashboard::new(tx, updates, settings, dir, tray, window, cx));
                    let weak = view.downgrade();
                    window.on_window_should_close(cx, move |window, cx| {
                        let weak = weak.clone();
                        window.defer(cx, move |window, cx| {
                            let _ = weak.update(cx, |view, cx| view.hide(window, cx));
                        });
                        false
                    });
                    cx.new(|cx| Root::new(view, window, cx))
                },
            );
            if let Err(error) = result {
                eprintln!("Cannot open EasyTier window: {error:#}");
                cx.quit();
            }
            cx.activate(true);
            cx.refresh_windows();
        });
    let _ = quit.send(Command::Quit);
    drop(_guard);
    runtime.block_on(task)?;
    Ok(())
}

fn load_settings(dir: &Path) -> Result<Settings> {
    Ok(
        match config::FileStore(dir.join("connection.json")).read()? {
            Some(text) => serde_json::from_str(&text)?,
            None => Settings::default(),
        },
    )
}
