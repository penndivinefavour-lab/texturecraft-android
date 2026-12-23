//! TextureCraft on Android (arm64-v8a): the real 3D texture painter and egui/wgpu interface
//! running on winit's NativeActivity backend.

use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use texturecraft_engine::Session;
use texturecraft_ui_egui::TextureCraftApp;

/// Default loopback port for TextureCraft AI Control Server.
/// (VectorCraft = 7979, PhotoCraft = 7980, LightCraft = 7981, FilmCraft = 7982,
///  WordCraft = 7983, PdfCraft = 7984, EffectCraft = 7985, SoundCraft = 7986,
///  TextureCraft = 7987, MaterialCraft = 7988.)
pub const CONTROL_PORT: u16 = 7987;

/// Static loopback-only 64-hex token for local AntiGem MCP authentication on 127.0.0.1.
const CONTROL_TOKEN: &str = "7465787475726563726166742d616e64726f69642d6c6f63616c2d3739383700";

static DATA_DIR: OnceLock<PathBuf> = OnceLock::new();

struct FileLogger {
    sink: Mutex<Option<std::fs::File>>,
}

impl log::Log for FileLogger {
    fn enabled(&self, _: &log::Metadata) -> bool {
        true
    }
    fn log(&self, record: &log::Record) {
        if let Ok(mut guard) = self.sink.lock()
            && let Some(f) = guard.as_mut()
        {
            use std::io::Write;
            let _ = writeln!(f, "[{}] {} {}", record.level(), record.target(), record.args());
        }
    }
    fn flush(&self) {
        if let Ok(mut guard) = self.sink.lock()
            && let Some(f) = guard.as_mut()
        {
            use std::io::Write;
            let _ = f.flush();
        }
    }
}

static LOGGER: OnceLock<FileLogger> = OnceLock::new();

fn init_logging(dir: &Path) {
    let Ok(file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("texturecraft.log"))
    else {
        return;
    };
    let logger = LOGGER.get_or_init(|| FileLogger { sink: Mutex::new(None) });
    if let Ok(mut guard) = logger.sink.lock() {
        *guard = Some(file);
    }
    if log::set_logger(logger).is_ok() {
        log::set_max_level(log::LevelFilter::Info);
    }
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub fn android_main(app: winit::platform::android::activity::AndroidApp) {
    let data_dir = app.internal_data_path().unwrap_or_else(|| PathBuf::from("."));
    let _ = std::fs::create_dir_all(&data_dir);
    let _ = DATA_DIR.set(data_dir.clone());
    unsafe { std::env::set_var("HOME", &data_dir) };
    if let Some(ext) = app.external_data_path() {
        let _ = std::fs::create_dir_all(&ext);
    }
    init_logging(&data_dir);
    log::info!("TextureCraft {} starting on Android; data dir {}", env!("CARGO_PKG_VERSION"), data_dir.display());

    let mut options = eframe::NativeOptions::default();
    options.android_app = Some(app);

    let result = eframe::run_native(
        "TextureCraft",
        options,
        Box::new(|cc| {
            TextureCraftApp::configure_shader_cache(env!("CARGO_PKG_VERSION"));
            let session = match Session::new_project(
                "Untitled",
                texturecraft_engine::geom::primitives::material_ball(),
                "builtin:material_ball",
                None,
                1024,
            ) {
                Ok(s) => s,
                Err(e) => {
                    log::warn!("new_project failed ({e}); opening closed session");
                    Session::closed().map_err(|e2| Box::new(std::io::Error::other(e2.to_string())) as Box<dyn std::error::Error + Send + Sync>)?
                }
            };
            let mut app = TextureCraftApp::new(cc, session);
            app.set_startup_update_check(false);

            match TcpListener::bind(("127.0.0.1", CONTROL_PORT)) {
                Ok(listener) => {
                    let limits = craft::automation::server::ServerLimits::default().max_request(8 << 20);
                    match craft::automation::server::serve_with(
                        listener,
                        CONTROL_TOKEN.to_string(),
                        craft::ui::runtime::windows::WindowHost::of(&cc.egui_ctx),
                        limits,
                    ) {
                        Ok((requests, listening)) => {
                            log::info!("AI Control Server ready on {}", listening.addr);
                            app.control = Some(craft::automation::ControlChannel::new(requests));
                            app.control_server = Some(listening);
                        }
                        Err(e) => log::error!("control server failed: {e}"),
                    }
                }
                Err(e) => log::error!("control server failed to bind 127.0.0.1:{CONTROL_PORT}: {e}"),
            }

            if let Some(rs) = &cc.wgpu_render_state {
                log::info!("wgpu adapter: {:?}", rs.adapter.get_info());
            } else {
                log::warn!("no wgpu render state");
            }
            Ok(Box::new(app))
        }),
    );

    match result {
        Ok(()) => log::info!("TextureCraft exited normally"),
        Err(e) => log::error!("TextureCraft stopped: {e}"),
    }
}
