// 发布版在 Windows 上使用 GUI 子系统：双击 exe 不再弹出黑色命令行窗口
#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::time::Duration;

use clap::{Parser, Subcommand};
use getlog_core::config::portable_config_dir;
use getlog_core::engine::SerialEngine;
use getlog_core::models::{PortSettings, SendRequest};

#[derive(Parser, Debug)]
#[command(
    name = "GetLog",
    version,
    about = "GetLog 串口调试工具（免安装便携版，原生桌面窗口，Windows/macOS/Linux）"
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,

    /// 绑定地址（默认 127.0.0.1，仅本机可访问，仅 serve 模式使用）
    #[arg(long, global = true, default_value = "127.0.0.1")]
    host: IpAddr,

    /// 服务端口（0 = 自动分配空闲端口，仅 serve 模式使用）
    #[arg(short, long, global = true, default_value_t = 0)]
    port: u16,

    /// 访问令牌（可选，仅 serve 模式使用）
    #[arg(long, global = true)]
    token: Option<String>,

    /// 前端静态资源目录（仅 serve 模式使用）
    #[arg(long, global = true)]
    web_dir: Option<PathBuf>,

    /// 启动后不自动打开界面（仅 serve 模式使用）
    #[arg(long, global = true)]
    no_open: bool,

    /// 配置文件路径（默认便携模式：exe 同目录 config/config.json）
    #[arg(long, global = true)]
    config: Option<PathBuf>,

    /// 允许任意 Origin（仅局域网部署时使用）
    #[arg(long, global = true)]
    allow_any_origin: bool,

    /// 强制以新实例窗口启动（使用独立配置与日志文件名，不占用默认窗口槽位）
    #[arg(long, global = true)]
    new_instance: bool,
}

#[derive(Subcommand, Debug, Clone)]
enum Commands {
    /// 以原生桌面窗口启动（双击 exe 的默认行为）
    App,
    /// 仅启动本地 HTTP + WebSocket 服务，用浏览器访问界面（可选，本机调试/远程调试用）
    Serve,
    /// 枚举当前串口
    Ports,
    /// 核心自检（依赖、路径、编解码）
    Check,
    /// 连接指定串口并打印 3 秒接收内容（用于验收）
    Demo {
        #[arg(short, long)]
        port: String,
        #[arg(short, long, default_value_t = 115200)]
        baud: u32,
        #[arg(long, default_value = "AT\\r\\n")]
        send: String,
    },
}

fn main() {
    let cli = Cli::parse();
    let command = cli.command.clone().unwrap_or_else(default_command);
    let app_mode = matches!(command, Commands::App);

    #[cfg(target_os = "windows")]
    if !app_mode {
        // GUI 子系统下需要手动附着父控制台，命令行子命令才能输出到终端
        attach_parent_console();
    }

    init_tracing(app_mode);

    if app_mode {
        // 原生桌面窗口：直接在当前线程运行 GUI 事件循环，不启动本地 HTTP 服务，也不依赖浏览器
        // 未显式指定 --config 时自动申请实例槽位：第一个窗口沿用 config/config.json，
        // 后续窗口各自使用独立配置与日志文件名，互不覆盖。
        let lease = if cli.config.is_none() {
            Some(getlog_core::config::acquire_gui_instance(cli.new_instance))
        } else {
            None
        };
        let config_path = cli
            .config
            .clone()
            .or_else(|| lease.as_ref().map(|l| l.config_path.clone()));
        let title = match &lease {
            Some(l) if l.slot > 0 => format!("GetLog - 窗口 {}", l.slot + 1),
            _ => "GetLog".to_string(),
        };
        let result = getlog_gui::run_window(config_path, title);
        drop(lease);
        if let Err(e) = result {
            tracing::error!("GetLog 启动失败: {}", e);
            eprintln!("GetLog 启动失败: {}", e);
            #[cfg(target_os = "windows")]
            show_error_dialog(&format!("GetLog 启动失败：\n{}", e));
            std::process::exit(1);
        }
        return;
    }

    let rt = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("启动运行时失败: {}", e);
            std::process::exit(1);
        }
    };
    if let Err(e) = rt.block_on(run(cli, command)) {
        tracing::error!("GetLog 执行失败: {}", e);
        eprintln!("GetLog 执行失败: {}", e);
        std::process::exit(1);
    }
}

fn default_command() -> Commands {
    Commands::App
}

fn init_tracing(app_mode: bool) {
    let filter =
        tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into());
    if app_mode {
        // 没有控制台，日志写到便携配置目录，便于排查问题
        let log_path = portable_config_dir().join("getlog.log");
        if let Ok(file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log_path)
        {
            let _ = tracing_subscriber::fmt()
                .with_ansi(false)
                .with_env_filter(filter)
                .with_writer(std::sync::Mutex::new(file))
                .try_init();
            return;
        }
    }
    let _ = tracing_subscriber::fmt().with_env_filter(filter).try_init();
}

async fn run(cli: Cli, command: Commands) -> Result<(), Box<dyn std::error::Error>> {
    match command {
        Commands::App => Ok(()),
        Commands::Serve => run_serve(cli).await,
        Commands::Ports => {
            let engine = SerialEngine::new(cli.config)?;
            let ports = engine.list_ports();
            if ports.is_empty() {
                println!("未发现可用串口");
            } else {
                for p in ports {
                    let extra = [p.friendly_name, p.manufacturer, p.vid_pid]
                        .into_iter()
                        .flatten()
                        .collect::<Vec<_>>()
                        .join(" | ");
                    println!("{}  [{}]  {}", p.name, p.port_type, extra);
                }
            }
            Ok(())
        }
        Commands::Check => {
            let engine = SerialEngine::new(cli.config)?;
            println!("配置目录 : {}", portable_config_dir().display());
            println!("配置文件 : {}", engine.config_path().display());
            println!(
                "默认日志 : {}",
                getlog_core::config::resolve_log_dir(&engine.config().log.dir).display()
            );
            println!("波特率列表: {:?}", engine.standard_baud_rates());
            println!("可用串口 : {}", engine.list_ports().len());
            let mut rx = engine.subscribe();
            if let Err(e) = engine.connect(Some(PortSettings {
                name: "/dev/null".into(),
                ..Default::default()
            })) {
                println!("自检连接(预期失败): {}", e);
            }
            let _ = rx.try_recv();
            engine.shutdown();
            println!("自检完成");
            Ok(())
        }
        Commands::Demo { port, baud, send } => {
            let engine = SerialEngine::new(cli.config)?;
            let mut rx = engine.subscribe();
            engine.connect(Some(PortSettings {
                name: port.clone(),
                baud_rate: baud,
                ..Default::default()
            }))?;
            println!("已打开 {} @ {}", port, baud);
            let payload = send.replace("\\r", "\r").replace("\\n", "\n");
            let sent = engine.send(SendRequest {
                data: payload,
                format: None,
                line_ending: None,
            })?;
            println!("发送: {} ({} 字节)", sent.hex, sent.raw.len());
            let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
            while tokio::time::Instant::now() < deadline {
                match tokio::time::timeout(Duration::from_millis(200), rx.recv()).await {
                    Ok(Ok(getlog_core::models::EngineEvent::Frame { frame })) => {
                        println!(
                            "{} {:?} {}",
                            frame.timestamp_text,
                            frame.direction,
                            frame.text.replace('\r', "\\r").replace('\n', "\\n")
                        );
                    }
                    Ok(Err(_)) => break,
                    _ => {}
                }
            }
            engine.shutdown();
            println!("状态: {:?}", engine.status());
            Ok(())
        }
    }
}

/// 可选服务模式：仅启动本地 HTTP + WebSocket 服务，用浏览器访问界面
async fn run_serve(cli: Cli) -> Result<(), Box<dyn std::error::Error>> {
    let engine = SerialEngine::new(cli.config.clone())?;
    let addr = SocketAddr::new(cli.host, cli.port);
    let token = cli.token.clone();
    let no_open = cli.no_open;
    let opts = getlog_server::ServerOptions {
        bind: addr,
        token: cli.token.clone(),
        web_dir: cli.web_dir.clone(),
        allow_any_origin: cli.allow_any_origin,
        idle_exit: None,
    };
    let config_path = engine.config_path();
    let engine_cb = engine.clone();
    let auth = token
        .as_ref()
        .map(|t| format!("?token={}", t))
        .unwrap_or_default();
    let result = getlog_server::run_server(engine.clone(), opts, move |actual| {
        println!("GetLog 服务已启动（浏览器模式）");
        println!("  界面 : http://{}/{}", actual, auth);
        println!("  HTTP : http://{}/api/health", actual);
        println!("  配置 : {}", config_path.display());
        println!("  端口 : {}", engine_cb.list_ports().len());
        if !no_open && token.is_none() {
            let _ = open_browser(&format!("http://{}/", actual));
        }
    })
    .await;
    engine.shutdown();
    result.map_err(|e| -> Box<dyn std::error::Error> { e.into() })
}

fn open_browser(url: &str) -> std::io::Result<()> {
    #[cfg(target_os = "windows")]
    {
        let mut cmd = std::process::Command::new("rundll32");
        cmd.arg("url.dll,FileProtocolHandler").arg(url);
        cmd.spawn().map(|_| ())
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(url)
            .spawn()
            .map(|_| ())
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        if std::env::var_os("DISPLAY").is_some() || std::env::var_os("WAYLAND_DISPLAY").is_some() {
            std::process::Command::new("xdg-open")
                .arg(url)
                .spawn()
                .map(|_| ())
        } else {
            Ok(())
        }
    }
}

#[cfg(target_os = "windows")]
fn attach_parent_console() {
    use windows_sys::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
    unsafe {
        AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

#[cfg(target_os = "windows")]
fn show_error_dialog(message: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
    let wide: Vec<u16> = message.encode_utf16().chain(std::iter::once(0)).collect();
    let title: Vec<u16> = "GetLog".encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        MessageBoxW(0, wide.as_ptr(), title.as_ptr(), MB_OK | MB_ICONERROR);
    }
}
