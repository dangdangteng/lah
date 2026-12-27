//! 本机单实例 IPC：CLI 子命令与运行中的 GUI 通过 Unix socket 协同。
//! Local single-instance IPC: CLI subcommands talk to the running GUI over a Unix socket.

use crate::config;
use async_channel::{Receiver, Sender};
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::thread;

/// Socket file name inside `~/.isme`.
pub const SOCKET_FILE_NAME: &str = "isme.sock";
/// Maximum length of one IPC JSON line (bytes).
pub const MAX_LINE_BYTES: usize = 256 * 1024;

/// One IPC request sent by a CLI subcommand.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct IpcRequest {
    /// Command name: run | status | list | cancel | ping.
    pub command: String,
    /// Bot name or id for `run`.
    #[serde(default)]
    pub bot: String,
    /// Task prompt for `run`.
    #[serde(default)]
    pub prompt: String,
    /// Task id for `cancel`.
    #[serde(default)]
    pub task_id: String,
}

/// One IPC response returned by the running GUI.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct IpcResponse {
    /// Whether the request succeeded.
    pub ok: bool,
    /// Human-readable message printed to stdout by the CLI subcommand.
    pub message: String,
}

/// A request paired with the channel used to send its response back.
pub struct IpcEnvelope {
    /// Parsed request.
    pub request: IpcRequest,
    /// One-shot reply channel.
    pub reply_tx: Sender<IpcResponse>,
}

/// 返回本机 IPC socket 路径。
/// Returns the local IPC socket path.
pub fn socket_path() -> Result<PathBuf, String> {
    Ok(config::config_dir()?.join(SOCKET_FILE_NAME))
}

/// 向运行中的 GUI 发送一条 IPC 请求并读取响应。
/// Sends one IPC request to the running GUI and reads its response.
pub fn send_request(request: &IpcRequest) -> Result<IpcResponse, String> {
    let path = socket_path()?;
    let mut stream = UnixStream::connect(&path)
        .map_err(|_| "IsMe 主窗口未运行，请先启动应用后重试。".to_string())?;
    let line = serde_json::to_string(request).map_err(|err| err.to_string())?;
    stream
        .write_all(line.as_bytes())
        .and_then(|_| stream.write_all(b"\n"))
        .and_then(|_| stream.flush())
        .map_err(|err| format!("发送 IPC 请求失败：{err}"))?;
    let mut reader = BufReader::new(stream);
    let mut response = String::new();
    let read = reader
        .read_line(&mut response)
        .map_err(|err| format!("读取 IPC 响应失败：{err}"))?;
    if read == 0 {
        return Err("IPC 连接已关闭".to_string());
    }
    serde_json::from_str::<IpcResponse>(response.trim())
        .map_err(|err| format!("解析 IPC 响应失败：{err}"))
}

/// 启动本机单实例 IPC 监听线程，返回请求通道。
/// Starts the local single-instance IPC listener thread and returns its request channel.
pub fn start_listener() -> Result<Receiver<IpcEnvelope>, String> {
    let path = socket_path()?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|err| format!("创建 IPC 目录失败：{err}"))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700));
        }
    }
    // A stale socket left by a crashed instance is safe to replace here.
    if path.exists() {
        let _ = std::fs::remove_file(&path);
    }
    let listener =
        UnixListener::bind(&path).map_err(|err| format!("绑定 IPC socket 失败：{err}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    }
    let (tx, rx) = async_channel::bounded::<IpcEnvelope>(32);
    thread::spawn(move || {
        for incoming in listener.incoming() {
            let Ok(stream) = incoming else {
                continue;
            };
            let tx = tx.clone();
            thread::spawn(move || {
                let _ = handle_connection(stream, &tx);
            });
        }
    });
    Ok(rx)
}

/// 处理单个 IPC 连接：读取一行请求、投递给 GUI 并回写响应。
/// Handles one IPC connection: reads one request line, forwards it to the GUI and writes the reply.
fn handle_connection(stream: UnixStream, tx: &Sender<IpcEnvelope>) -> Option<()> {
    let mut reader = BufReader::new(stream.try_clone().ok()?);
    let mut line = String::new();
    let read = reader.read_line(&mut line).ok()?;
    if read == 0 || line.len() > MAX_LINE_BYTES {
        return None;
    }
    let request: IpcRequest = serde_json::from_str(line.trim()).ok()?;
    let (reply_tx, reply_rx) = async_channel::bounded::<IpcResponse>(1);
    tx.send_blocking(IpcEnvelope { request, reply_tx }).ok()?;
    let reply = reply_rx.recv_blocking().ok()?;
    let text = serde_json::to_string(&reply).ok()?;
    let mut stream = stream;
    let _ = stream.write_all(text.as_bytes());
    let _ = stream.write_all(b"\n");
    let _ = stream.flush();
    Some(())
}

/// 返回 CLI 子命令帮助文本。
/// Returns the help text for CLI subcommands.
pub fn help_text() -> &'static str {
    "IsMe CLI 子命令（需主窗口运行中）:\n\
     \x20 isme run <机器人名或ID> <任务文本>   提交任务\n\
     \x20 isme status                         查看任务队列概览\n\
     \x20 isme list                           列出机器人\n\
     \x20 isme cancel <任务ID>                取消排队或运行中的任务\n\
     \x20 isme ping                           检测主窗口是否在线\n\
     \x20 isme --selftest                     运行内置自检"
}

/// 解析并分发 CLI 子命令，返回进程退出码。
/// Parses and dispatches a CLI subcommand, returning the process exit code.
pub fn dispatch_cli_args(args: &[String]) -> Option<i32> {
    let first = args.first()?.as_str();
    if first == "--help" || first == "-h" || first == "help" {
        println!("{}", help_text());
        return Some(0);
    }
    let request = match first {
        "run" => {
            if args.len() < 3 {
                eprintln!("用法：isme run <机器人名或ID> <任务文本>");
                return Some(2);
            }
            let bot = args[1].clone();
            let prompt = args[2..].join(" ");
            IpcRequest {
                command: "run".to_string(),
                bot,
                prompt,
                task_id: String::new(),
            }
        }
        "status" => IpcRequest {
            command: "status".to_string(),
            bot: String::new(),
            prompt: String::new(),
            task_id: String::new(),
        },
        "list" => IpcRequest {
            command: "list".to_string(),
            bot: String::new(),
            prompt: String::new(),
            task_id: String::new(),
        },
        "cancel" => {
            if args.len() < 2 {
                eprintln!("用法：isme cancel <任务ID>");
                return Some(2);
            }
            IpcRequest {
                command: "cancel".to_string(),
                bot: String::new(),
                prompt: String::new(),
                task_id: args[1].clone(),
            }
        }
        "ping" => IpcRequest {
            command: "ping".to_string(),
            bot: String::new(),
            prompt: String::new(),
            task_id: String::new(),
        },
        _ => return None,
    };
    match send_request(&request) {
        Ok(reply) => {
            println!("{}", reply.message);
            Some(if reply.ok { 0 } else { 1 })
        }
        Err(err) => {
            eprintln!("{err}");
            Some(1)
        }
    }
}
