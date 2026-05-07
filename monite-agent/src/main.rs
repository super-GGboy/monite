use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use clap::Parser;
use futures_util::{SinkExt, StreamExt};
use monite_core::*;
use nvml_wrapper::Nvml;
use sysinfo::{Disks, Networks, System};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::Mutex;
use tokio::time::interval;
use tokio_tungstenite::connect_async;
use tracing::{error, info, warn};
use url::Url;

#[derive(Parser)]
#[command(name = "monite-agent")]
struct Cli {
    #[arg(long, default_value = "ws://127.0.0.1:8080/ws/agent")]
    server: String,
    #[arg(long, default_value = "")]
    token: String,
    #[arg(long, default_value = "2")]
    interval: u64,
}

struct AgentConfig {
    server_url: String,
    server_id: String,
    interval_secs: u64,
    token: String,
}

struct Collector {
    sys: System,
    disks: Disks,
    networks: Networks,
    nvml: Option<Nvml>,
    prev_network_rx: Vec<(String, u64, u64)>,
    prev_network_ts: u64,
}

impl Collector {
    fn new() -> Self {
        let sys = System::new_all();
        let nvml = Nvml::init().ok();
        Self { sys, disks: Disks::new_with_refreshed_list(), networks: Networks::new_with_refreshed_list(), nvml, prev_network_rx: Vec::new(), prev_network_ts: 0 }
    }

    fn collect_server_info(&self) -> ServerInfo {
        let hostname = hostname::get().ok().and_then(|h| h.to_str().map(String::from)).unwrap_or_else(|| "unknown".to_string());
        let os = System::long_os_version().unwrap_or_else(|| "unknown".to_string());
        let kernel = System::kernel_version().unwrap_or_else(|| "unknown".to_string());
        let cpu = self.sys.cpus();
        let cpu_model = cpu.first().map(|c| c.brand().to_string()).unwrap_or_else(|| "unknown".to_string());
        let mut ips = Vec::new();
        if cfg!(target_os = "windows") {
            if let Ok(output) = std::process::Command::new("ipconfig").output() {
                let text = String::from_utf8_lossy(&output.stdout);
                for line in text.lines() {
                    let line = line.trim();
                    if let Some(idx) = line.find("IPv4") {
                        if let Some(colon) = line[idx..].find(':') {
                            let ip_part = line[idx+colon+1..].trim();
                            if !ip_part.is_empty() && ip_part != "0.0.0.0" && ip_part.contains('.') {
                                ips.push(ip_part.to_string());
                            }
                        }
                    }
                }
            }
        } else {
            if let Ok(output) = std::process::Command::new("hostname").arg("-I").output() {
                for ip in String::from_utf8_lossy(&output.stdout).split_whitespace() {
                    ips.push(ip.to_string());
                }
            }
        }
        ServerInfo { id: hostname.clone(), hostname, os, kernel_version: kernel, cpu_model, cpu_cores: cpu.len(), total_memory: self.sys.total_memory(), token: String::new(), ips }
    }

    fn collect_metrics(&mut self) -> SystemMetrics {
        self.sys.refresh_all();
        self.disks.refresh(false);
        self.networks.refresh(false);
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
        SystemMetrics {
            server_id: String::new(), timestamp: now,
            cpu: self.collect_cpu(), memory: self.collect_memory(),
            disks: self.collect_disks(), networks: self.collect_networks(),
            processes: self.collect_processes(), load: self.collect_load(), gpu: self.collect_gpu(), health: HealthInfo { first_seen: 0, last_seen: 0, total_uptime_secs: 0, disconnect_count: 0 },
        }
    }

    fn collect_cpu(&self) -> CpuMetrics {
        let cpus = self.sys.cpus();
        let per_core: Vec<f32> = cpus.iter().map(|c| c.cpu_usage()).collect();
        let usage_percent = if per_core.is_empty() { 0.0 } else { per_core.iter().sum::<f32>() / per_core.len() as f32 };
        CpuMetrics { usage_percent, per_core }
    }

    fn collect_memory(&self) -> MemoryMetrics {
        MemoryMetrics {
            total: self.sys.total_memory(), used: self.sys.used_memory(), available: self.sys.available_memory(),
            swap_total: self.sys.total_swap(), swap_used: self.sys.used_swap(),
            usage_percent: self.sys.used_memory() as f32 / self.sys.total_memory() as f32 * 100.0,
        }
    }

    fn collect_disks(&self) -> Vec<DiskMetrics> {
        self.disks.list().iter().map(|d| DiskMetrics {
            name: d.name().to_string_lossy().to_string(), mount_point: d.mount_point().to_string_lossy().to_string(),
            total: d.total_space(), used: d.total_space() - d.available_space(), available: d.available_space(),
            usage_percent: (d.total_space() - d.available_space()) as f32 / d.total_space() as f32 * 100.0,
        }).collect()
    }

    fn collect_networks(&mut self) -> Vec<NetworkMetrics> {
        let now_ms = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64;
        let elapsed_ms = if self.prev_network_ts > 0 { now_ms.saturating_sub(self.prev_network_ts) } else { 0 };
        self.prev_network_ts = now_ms;
        let elapsed_secs = (elapsed_ms as f64 / 1000.0).max(0.1);
        let mut metrics = Vec::new();
        for (name, data) in self.networks.list() {
            let total_rx = data.total_received(); let total_tx = data.total_transmitted();
            let (rx_rate, tx_rate) = self.prev_network_rx.iter().find(|(n,_,_)| n == name)
                .map(|(_,prx,ptx)| { let rd = total_rx.saturating_sub(*prx) as f64; let td = total_tx.saturating_sub(*ptx) as f64; (rd/elapsed_secs, td/elapsed_secs) })
                .unwrap_or((0.0, 0.0));
            metrics.push(NetworkMetrics { name: name.clone(), total_rx, total_tx, rx_rate, tx_rate });
        }
        self.prev_network_rx = metrics.iter().map(|m| (m.name.clone(), m.total_rx, m.total_tx)).collect();
        metrics
    }

    fn collect_processes(&self) -> ProcessMetrics {
        let total_count = self.sys.processes().len();
        let mut procs: Vec<ProcessInfo> = self.sys.processes().iter().map(|(pid,p)| ProcessInfo {
            pid: pid.as_u32(), name: p.name().to_string_lossy().to_string(), cpu_percent: p.cpu_usage(), memory_bytes: p.memory(),
        }).collect();
        procs.sort_by(|a,b| b.cpu_percent.partial_cmp(&a.cpu_percent).unwrap());
        let top_by_cpu: Vec<ProcessInfo> = procs.iter().take(10).cloned().collect();
        procs.sort_by(|a,b| b.memory_bytes.cmp(&a.memory_bytes));
        let top_by_memory: Vec<ProcessInfo> = procs.iter().take(10).cloned().collect();
        ProcessMetrics { total_count, top_by_cpu, top_by_memory }
    }

    fn collect_load(&self) -> LoadMetrics {
        let load_avg = System::load_average();
        LoadMetrics { load1: load_avg.one, load5: load_avg.five, load15: load_avg.fifteen, uptime_secs: System::uptime() }
    }

    fn collect_gpu(&self) -> Vec<GpuMetrics> {
        let mut gpus = Vec::new();
        if let Some(ref nvml) = self.nvml {
            if let Ok(count) = nvml.device_count() {
                for i in 0..count {
                    if let Ok(device) = nvml.device_by_index(i) {
                        let name = device.name().unwrap_or_default();
                        let util = device.utilization_rates().map(|u| u.gpu).unwrap_or(0);
                        let mem = device.memory_info().map(|m| (m.total, m.used)).unwrap_or((0, 0));
                        let temp = device.temperature(nvml_wrapper::enum_wrappers::device::TemperatureSensor::Gpu).unwrap_or(0);
                        gpus.push(GpuMetrics { name, utilization_percent: util, memory_total: mem.0, memory_used: mem.1, temperature: temp });
                    }
                }
            }
        }
        gpus
    }
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt::init();
    let cli = Cli::parse();
    let config = AgentConfig {
        server_url: cli.server,
        token: cli.token,
        server_id: hostname::get().ok().and_then(|h| h.to_str().map(String::from)).unwrap_or_else(|| "unknown".to_string()),
        interval_secs: cli.interval,
    };
    let collector = Arc::new(Mutex::new(Collector::new()));
    info!("Agent starting, server_id={}, target={}", config.server_id, config.server_url);
    let url = Url::parse(&config.server_url).expect("Invalid server URL");
    loop {
        match connect_and_run(&url, &config, &collector).await {
            Ok(()) => info!("Disconnected, reconnecting..."),
            Err(e) => { error!("Error: {}. Reconnecting in 5s...", e); tokio::time::sleep(Duration::from_secs(5)).await; }
        }
    }
}

async fn connect_and_run(
    url: &Url, config: &AgentConfig, collector: &Arc<Mutex<Collector>>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let (ws_stream, _) = connect_async(url.as_str()).await?;
    info!("Connected to server");
    let (write, mut read) = ws_stream.split();
    let write = Arc::new(Mutex::new(write));

    let mut server_info = { let c = collector.lock().await; c.collect_server_info() };
    server_info.token = config.token.clone();
    let server_id = server_info.id.clone();
    let reg = serde_json::to_string(&AgentMessage::Register(server_info)).unwrap();
    write.lock().await.send(tokio_tungstenite::tungstenite::Message::Text(reg.into())).await?;
    info!("Sent register for {}", server_id);

    let mut tick = interval(Duration::from_secs(config.interval_secs));
    let mut cwd = std::env::current_dir().unwrap_or_default();
    let mut shell_kill: Option<tokio::sync::oneshot::Sender<()>> = None;
    let mut shell_stdin_tx: Option<tokio::sync::mpsc::UnboundedSender<String>> = None;

    loop {
        tokio::select! {
            _ = tick.tick() => {
                let mut metrics = { let mut c = collector.lock().await; c.collect_metrics() };
                metrics.server_id = server_id.clone();
                let msg = serde_json::to_string(&AgentMessage::Metrics(metrics)).unwrap();
                if write.lock().await.send(tokio_tungstenite::tungstenite::Message::Text(msg.into())).await.is_err() {
                    warn!("Send failed"); break;
                }
            }
            msg = read.next() => {
                match msg {
                    Some(Ok(tokio_tungstenite::tungstenite::Message::Text(text))) => {
                        match serde_json::from_str::<ServerMessage>(&text) {
                            Ok(ServerMessage::Registered { server_id: sid }) => { info!("Registered as {}", sid); }
                            Ok(ServerMessage::TerminalCmd { command, .. }) => {
                                let output = execute_command(&command, &mut cwd);
                                let reply = serde_json::to_string(&AgentMessage::TerminalOutput {
                                    server_id: server_id.clone(), output, exit_code: Some(0),
                                }).unwrap();
                                let _ = write.lock().await.send(tokio_tungstenite::tungstenite::Message::Text(reply.into())).await;
                            }
                            Ok(ServerMessage::StartShell { .. }) => {
                                if let Some(tx) = shell_kill.take() { let _ = tx.send(()); }
                                let (kill_tx, kill_rx) = tokio::sync::oneshot::channel::<()>();
                                let (stdin_tx, stdin_rx) = tokio::sync::mpsc::unbounded_channel();
                                shell_kill = Some(kill_tx);
                                shell_stdin_tx = Some(stdin_tx);
                                let w = write.clone();
                                let sid = server_id.clone();
                                tokio::spawn(async move { run_shell(sid, w, kill_rx, stdin_rx).await; });
                            }
                            Ok(ServerMessage::ShellStdin { data, .. }) => {
                                if let Some(ref tx) = shell_stdin_tx {
                                    let _ = tx.send(data);
                                }
                            }
                            Ok(ServerMessage::KillShell { .. }) => {
                                if let Some(tx) = shell_kill.take() { let _ = tx.send(()); }
                                shell_stdin_tx = None;
                            }
                            _ => {}
                        }
                    }
                    Some(Ok(tokio_tungstenite::tungstenite::Message::Close(_))) | None => { info!("Server closed connection"); break; }
                    Some(Err(e)) => { warn!("Read error: {}", e); break; }
                    _ => {}
                }
            }
        }
    }
    if let Some(tx) = shell_kill.take() { let _ = tx.send(()); }
    Ok(())
}

fn execute_command(cmd: &str, cwd: &mut std::path::PathBuf) -> String {
    let trimmed = cmd.trim();
    if trimmed.is_empty() { return String::new(); }
    if trimmed.starts_with("cd ") || trimmed == "cd" {
        let dir = trimmed.strip_prefix("cd ").unwrap_or(".").trim();
        let target = if dir.is_empty() { cwd.clone() } else { cwd.join(dir) };
        if let Ok(canon) = target.canonicalize() { if canon.is_dir() { *cwd = canon; return format!("{}\r\n", cwd.display()); } }
        if target.is_dir() { *cwd = target; return format!("{}\r\n", cwd.display()); }
        return format!("cd: no such directory: {}\r\n", dir);
    }
    let output = Command::new("cmd").args(&["/C", trimmed]).current_dir(&*cwd).output();
    match output {
        Ok(out) => {
            // Try UTF-8 first, fall back to GBK
            let stdout = String::from_utf8(out.stdout.clone())
                .unwrap_or_else(|_| {
                    
                    let (cow, _, _) = encoding_rs::GBK.decode(&out.stdout);
                    cow.into_owned()
                });
            let stderr = if !out.stderr.is_empty() {
                String::from_utf8(out.stderr.clone())
                    .unwrap_or_else(|_| {
                        
                        let (cow, _, _) = encoding_rs::GBK.decode(&out.stderr);
                        cow.into_owned()
                    })
            } else { String::new() };
            let mut result = String::new();
            if !stdout.is_empty() { result.push_str(&stdout); }
            if !stderr.is_empty() { result.push_str(&stderr); }
            result
        }
        Err(e) => format!("err: {}\r\n", e),
    }
}

fn decode_shell_output(buf: &[u8]) -> String {
    if let Ok(s) = std::str::from_utf8(buf) {
        return s.to_owned();
    }
    // Fall back to GBK for Chinese Windows
    let (cow, _, _) = encoding_rs::GBK.decode(buf);
    cow.into_owned()
}

async fn run_shell(server_id: String, write: Arc<Mutex<futures_util::stream::SplitSink<tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>, tokio_tungstenite::tungstenite::Message>>>,
    mut kill_rx: tokio::sync::oneshot::Receiver<()>,
    mut stdin_rx: tokio::sync::mpsc::UnboundedReceiver<String>,
) {
    let shell = if cfg!(target_os = "windows") { "cmd" } else { "sh" };
    let mut child = match tokio::process::Command::new(shell)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
    {
        Ok(c) => c,
        Err(e) => {
            let msg = serde_json::to_string(&AgentMessage::ShellOutput { server_id, data: format!("Failed to start shell: {}\r\n", e) }).unwrap();
            let _ = write.lock().await.send(tokio_tungstenite::tungstenite::Message::Text(msg.into())).await;
            return;
        }
    };

    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = child.stdout.take().unwrap();
    let mut stderr = child.stderr.take().unwrap();

    let w_out = write.clone();
    let sid_out = server_id.clone();
    let out_task = tokio::spawn(async move {
        let mut buf = [0u8; 4096];
        loop {
            match stdout.read(&mut buf).await {
                Ok(0) => break,
                Ok(n) => {
                    let text = decode_shell_output(&buf[..n]);
                    if !text.is_empty() {
                        let msg = serde_json::to_string(&AgentMessage::ShellOutput { server_id: sid_out.clone(), data: text }).unwrap();
                        let _ = w_out.lock().await.send(tokio_tungstenite::tungstenite::Message::Text(msg.into())).await;
                    }
                }
                Err(_) => break,
            }
        }
    });

    let w_err = write.clone();
    let sid_err = server_id.clone();
    let err_task = tokio::spawn(async move {
        let mut buf = [0u8; 4096];
        loop {
            let n = match stderr.read(&mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(n) => n,
            };
            let text = decode_shell_output(&buf[..n]);
            if !text.is_empty() {
                let msg = serde_json::to_string(&AgentMessage::ShellOutput { server_id: sid_err.clone(), data: text }).unwrap();
                let _ = w_err.lock().await.send(tokio_tungstenite::tungstenite::Message::Text(msg.into())).await;
            }
        }
    });

    // Stdin forwarder: read from mpsc, write to shell stdin
    let stdin_task = tokio::spawn(async move {
        while let Some(data) = stdin_rx.recv().await {
            if stdin.write_all(data.as_bytes()).await.is_err() { break; }
            let _ = stdin.flush().await;
        }
    });

    // Wait for shell to exit or kill signal
    let status = tokio::select! {
        s = child.wait() => { let _ = kill_rx; s }
        _ = &mut kill_rx => { let _ = child.kill().await; child.wait().await }
    };

    let _ = out_task.abort();
    let _ = err_task.abort();
    let _ = stdin_task.abort();

    let exit_code = status.ok().and_then(|s| s.code()).unwrap_or(-1);
    let msg = serde_json::to_string(&AgentMessage::ShellExited { server_id, exit_code }).unwrap();
    let _ = write.lock().await.send(tokio_tungstenite::tungstenite::Message::Text(msg.into())).await;
}
