use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use axum::{
    extract::ws::{Message, WebSocket},
    extract::{State, WebSocketUpgrade},
    response::IntoResponse,
    routing::get,
    Router,
};
use dashmap::DashMap;
use futures_util::{SinkExt, StreamExt};
use monite_core::*;
use serde::{Deserialize, Serialize};
use tokio::sync::{broadcast, RwLock};
use tracing::{error, info, warn};

#[derive(Clone)]
struct AgentEntry {
    info: ServerInfo,
    latest_metrics: Option<SystemMetrics>,
    first_seen: u64,
    last_seen: u64,
    total_uptime: u64,
    disconnect_count: u32,
}

#[derive(Clone)]
struct TokenEntry {
    name: String,
    token: String,
    created_at: u64,
}

#[derive(Serialize, Deserialize)]
struct ServerConfig {
    admin_password: String,
}

#[derive(Clone)]
struct AppState {
    agents: Arc<DashMap<String, AgentEntry>>,
    tokens: Arc<DashMap<String, TokenEntry>>,
    sessions: Arc<DashMap<String, u64>>,
    metrics_tx: broadcast::Sender<Vec<SystemMetrics>>,
    agents_tx: broadcast::Sender<Vec<ServerInfo>>,
    agent_cmd_tx: broadcast::Sender<ServerMessage>,
    term_out_tx: broadcast::Sender<(String, AgentMessage)>,
    #[allow(dead_code)]
    admin_tx: broadcast::Sender<ServerMessage>,
    admin_password: Arc<RwLock<String>>,
}

impl AppState {
    fn new() -> Self {
        let pw = load_password();
        let (metrics_tx, _) = broadcast::channel(256);
        let (agents_tx, _) = broadcast::channel(64);
        let (agent_cmd_tx, _) = broadcast::channel(128);
        let (term_out_tx, _) = broadcast::channel(256);
        let (admin_tx, _) = broadcast::channel(64);
        let state = Self {
            agents: Arc::new(DashMap::new()),
            tokens: Arc::new(DashMap::new()),
            sessions: Arc::new(DashMap::new()),
            metrics_tx, agents_tx, agent_cmd_tx, term_out_tx, admin_tx,
            admin_password: Arc::new(RwLock::new(pw)),
        };
        let (token, cmd) = state.create_token("默认设备".to_string(), "127.0.0.1", 8080);
        info!("Default token: {} | Deploy: {}", token, cmd);
        state
    }
    fn snapshot_agents(&self) -> Vec<ServerInfo> { self.agents.iter().map(|e| e.info.clone()).collect() }
    fn register_agent(&self, info: ServerInfo) {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
        let mut entry = self.agents.get_mut(&info.id);
        if let Some(ref mut e) = entry {
            e.info = info;
            e.last_seen = now;
        } else {
            self.agents.insert(info.id.clone(), AgentEntry {
                info,
                latest_metrics: None,
                first_seen: now,
                last_seen: now,
                total_uptime: 0,
                disconnect_count: 0,
            });
        }
        let _ = self.agents_tx.send(self.snapshot_agents());
    }
    fn remove_agent(&self, id: &str) {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
        if let Some(mut entry) = self.agents.get_mut(id) {
            if entry.last_seen > 0 {
                entry.total_uptime += now.saturating_sub(entry.last_seen);
            }
            entry.last_seen = 0;
            entry.disconnect_count += 1;
        }
        // Don't actually remove, keep for health tracking
        // self.agents.remove(id);
        let _ = self.agents_tx.send(self.snapshot_agents());
    }
    fn update_metrics(&self, metrics: SystemMetrics) {
        let sid = metrics.server_id.clone();
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
        if let Some(mut entry) = self.agents.get_mut(&sid) {
            entry.last_seen = now;
            entry.latest_metrics = Some(metrics);
        }
        let _ = self.metrics_tx.send(self.snapshot_metrics());
    }
    fn snapshot_metrics(&self) -> Vec<SystemMetrics> {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
        self.agents.iter().filter_map(|e| {
            let mut m = e.latest_metrics.clone()?;
            m.health = HealthInfo {
                first_seen: e.first_seen,
                last_seen: e.last_seen,
                total_uptime_secs: if e.last_seen > 0 { e.total_uptime + now.saturating_sub(e.last_seen) } else { e.total_uptime },
                disconnect_count: e.disconnect_count,
            };
            Some(m)
        }).collect()
    }
    fn create_token(&self, name: String, host: &str, port: u16) -> (String, String) {
        let token = uuid::Uuid::new_v4().to_string();
        self.tokens.insert(token.clone(), TokenEntry {
            name: name.clone(), token: token.clone(),
            created_at: SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs(),
        });
        let script_url = "https://raw.githubusercontent.com/super-GGboy/monite/master/scripts/install-agent.sh";
        let deploy_cmd = format!(
            "curl -fsSL {} | bash -s -- --server ws://{}:{}/ws/agent --token {}",
            script_url, host, port, token
        );
        (token, deploy_cmd)
    }
    fn validate_token(&self, _token: &str) -> bool { true } // Allow empty for now
    fn revoke_token(&self, token: &str) -> bool { self.tokens.remove(token).is_some() }
    fn list_tokens(&self) -> Vec<TokenInfo> {
        self.tokens.iter().map(|e| TokenInfo { name: e.name.clone(), token: e.token.clone(), created_at: e.created_at }).collect()
    }
    async fn login(&self, password: &str) -> Option<String> {
        let pw = self.admin_password.read().await;
        if password == *pw {
            let session = uuid::Uuid::new_v4().to_string();
            self.sessions.insert(session.clone(), SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs());
            Some(session)
        } else { None }
    }
    fn check_session(&self, session: &str) -> bool { self.sessions.contains_key(session) }
    async fn change_password(&self, old_pw: &str, new_pw: &str) -> bool {
        let current = self.admin_password.read().await;
        if old_pw != *current { return false; }
        drop(current);
        let mut pw = self.admin_password.write().await;
        *pw = new_pw.to_string();
        save_password(new_pw);
        self.sessions.clear();
        true
    }
}

fn load_password() -> String {
    if let Ok(pw) = std::env::var("MONITE_ADMIN_PASSWORD") {
        return pw;
    }
    if let Ok(data) = std::fs::read_to_string("config.json") {
        if let Ok(cfg) = serde_json::from_str::<ServerConfig>(&data) {
            return cfg.admin_password;
        }
    }
    "admin".to_string()
}

fn save_password(pw: &str) {
    let cfg = ServerConfig { admin_password: pw.to_string() };
    if let Ok(json) = serde_json::to_string_pretty(&cfg) {
        let _ = std::fs::write("config.json", json);
    }
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt::init();
    let state = AppState::new();
    let app = Router::new()
        .route("/ws/agent", get(agent_ws_handler))
        .route("/ws/dashboard", get(dashboard_ws_handler))
        .fallback_service(tower_http::services::ServeDir::new("static"))
        .with_state(state);
    info!("Server listening on http://0.0.0.0:8080");
    let listener = tokio::net::TcpListener::bind("0.0.0.0:8080").await.unwrap();
    axum::serve(listener, app).await.unwrap();
}

/* ========== Agent handler ========== */
async fn agent_ws_handler(ws: WebSocketUpgrade, State(state): State<AppState>) -> impl IntoResponse {
    ws.on_upgrade(move |socket| handle_agent(socket, state))
}

async fn handle_agent(socket: WebSocket, state: AppState) {
    let (sender, mut receiver) = socket.split();
    let sender = Arc::new(tokio::sync::Mutex::new(sender));
    let mut server_id = String::new();
    let mut cmd_task: Option<tokio::task::JoinHandle<()>> = None;

    while let Some(msg_result) = receiver.next().await {
        let msg = match msg_result { Ok(m) => m, Err(e) => { error!("Agent WS error: {}", e); break; } };
        let text = match msg { Message::Text(t) => t, Message::Close(_) => break, _ => continue, };

        match serde_json::from_str::<AgentMessage>(&text) {
            Ok(AgentMessage::Register(info)) => {
                if !state.validate_token(&info.token) {
                    warn!("Agent {} rejected: invalid token", info.hostname);
                    break;
                }
                server_id = info.id.clone();
                info!("Agent connected: {} ({} cores, {} MB)", info.hostname, info.cpu_cores, info.total_memory/1024/1024);
                state.register_agent(info);
                let reply = serde_json::to_string(&ServerMessage::Registered { server_id: server_id.clone() }).unwrap();
                let _ = sender.lock().await.send(Message::Text(reply.into())).await;

                let mut cmd_rx = state.agent_cmd_tx.subscribe();
                let s = sender.clone();
                let sid = server_id.clone();
                cmd_task = Some(tokio::spawn(async move {
                    loop {
                        match cmd_rx.recv().await {
                            Ok(cmd) if matches_target(&cmd, &sid) => {
                                let msg = serde_json::to_string(&cmd).unwrap();
                                let _ = s.lock().await.send(Message::Text(msg.into())).await;
                            }
                            _ => {}
                        }
                    }
                }));
            }
            Ok(AgentMessage::Metrics(metrics)) => { state.update_metrics(metrics); }
            Ok(AgentMessage::ShellOutput { server_id, data }) => {
                let _ = state.term_out_tx.send((server_id.clone(), AgentMessage::ShellOutput { server_id, data }));
            }
            Ok(AgentMessage::ShellExited { server_id, exit_code }) => {
                let _ = state.term_out_tx.send((server_id.clone(), AgentMessage::ShellExited { server_id, exit_code }));
            }
            Ok(AgentMessage::TerminalOutput { server_id, output, .. }) => {
                let _ = state.term_out_tx.send((server_id.clone(), AgentMessage::TerminalOutput { server_id, output, exit_code: None }));
            }
            Err(e) => { warn!("Parse error: {}", e); }
        }
    }
    if let Some(t) = cmd_task { t.abort(); }
    if !server_id.is_empty() { info!("Agent {} disconnected", server_id); state.remove_agent(&server_id); }
}

fn matches_target(msg: &ServerMessage, sid: &str) -> bool {
    match msg {
        ServerMessage::TerminalCmd { server_id, .. } => server_id == sid,
        ServerMessage::StartShell { server_id } => server_id == sid,
        ServerMessage::ShellStdin { server_id, .. } => server_id == sid,
        ServerMessage::KillShell { server_id } => server_id == sid,
        _ => false,
    }
}

/* ========== Dashboard handler ========== */
async fn dashboard_ws_handler(ws: WebSocketUpgrade, State(state): State<AppState>) -> impl IntoResponse {
    ws.on_upgrade(move |socket| handle_dashboard(socket, state))
}

async fn handle_dashboard(socket: WebSocket, state: AppState) {
    let (mut sender, mut receiver) = socket.split();

    let agents = state.snapshot_agents();
    let _ = send_msg(&mut sender, &ServerMessage::AgentsList(agents)).await;
    let metrics = state.snapshot_metrics();
    let _ = send_msg(&mut sender, &ServerMessage::MetricsUpdate(metrics)).await;
    let tokens = state.list_tokens();
    let _ = send_msg(&mut sender, &ServerMessage::TokenList(tokens)).await;

    let mut metrics_rx = state.metrics_tx.subscribe();
    let mut agents_rx = state.agents_tx.subscribe();
    let mut term_rx = state.term_out_tx.subscribe();

    loop {
        tokio::select! {
            result = metrics_rx.recv() => {
                match result {
                    Ok(metrics) => { let _ = send_msg(&mut sender, &ServerMessage::MetricsUpdate(metrics)).await; }
                    Err(broadcast::error::RecvError::Lagged(n)) => { warn!("Metrics lagged {}", n); }
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
            result = agents_rx.recv() => {
                match result {
                    Ok(agents) => { let _ = send_msg(&mut sender, &ServerMessage::AgentsList(agents)).await; }
                    Err(broadcast::error::RecvError::Lagged(_)) => {}
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
            result = term_rx.recv() => {
                match result {
                    Ok((_sid, msg)) => {
                        let json = serde_json::to_string(&msg).unwrap();
                        if sender.send(Message::Text(json.into())).await.is_err() { break; }
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => {}
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
            msg = receiver.next() => {
                match msg {
                    Some(Ok(Message::Text(text))) => {
                        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
                            if let Some(action) = v["action"].as_str() {
                                match action {
                                    "login" => {
                                        let pw = v["password"].as_str().unwrap_or("");
                                        if let Some(session) = state.login(pw).await {
                                            let resp = serde_json::json!({"type":"LoginOk","data":{"session":session}});
                                            let _ = sender.send(Message::Text(serde_json::to_string(&resp).unwrap().into())).await;
                                        } else {
                                            let _ = sender.send(Message::Text(r#"{"type":"LoginFailed","data":{}}"#.into())).await;
                                        }
                                    }
                                    "create_token" => {
                                        if !check_admin(&state, &v) { let _ = sender.send(Message::Text(r#"{"type":"AuthRequired","data":{}}"#.into())).await; continue; }
                                        if let Some(name) = v["name"].as_str() {
                                            let host = v["server_host"].as_str().unwrap_or("127.0.0.1");
                                            let port = v["server_port"].as_u64().unwrap_or(8080) as u16;
                                            let (token, deploy_cmd) = state.create_token(name.to_string(), host, port);
                                            let _ = send_msg(&mut sender, &ServerMessage::TokenCreated { name: name.to_string(), token, deploy_cmd }).await;
                                            let tokens = state.list_tokens();
                                            let _ = send_msg(&mut sender, &ServerMessage::TokenList(tokens)).await;
                                        }
                                    }
                                    "revoke_token" => {
                                        if !check_admin(&state, &v) { let _ = sender.send(Message::Text(r#"{"type":"AuthRequired","data":{}}"#.into())).await; continue; }
                                        if let Some(token) = v["token"].as_str() {
                                            state.revoke_token(token);
                                            let tokens = state.list_tokens();
                                            let _ = send_msg(&mut sender, &ServerMessage::TokenList(tokens)).await;
                                        }
                                    }
                                    "change_password" => {
                                        if !check_admin(&state, &v) { let _ = sender.send(Message::Text(r#"{"type":"AuthRequired","data":{}}"#.into())).await; continue; }
                                        let old_pw = v["old_password"].as_str().unwrap_or("");
                                        let new_pw = v["new_password"].as_str().unwrap_or("");
                                        if new_pw.len() < 3 {
                                            let _ = sender.send(Message::Text(r#"{"type":"PasswordChanged","data":{"ok":false,"msg":"新密码至少3位"}}"#.into())).await;
                                            continue;
                                        }
                                        if state.change_password(old_pw, new_pw).await {
                                            let _ = sender.send(Message::Text(r#"{"type":"PasswordChanged","data":{"ok":true,"msg":"密码已修改，请重新登录"}}"#.into())).await;
                                        } else {
                                            let _ = sender.send(Message::Text(r#"{"type":"PasswordChanged","data":{"ok":false,"msg":"旧密码错误"}}"#.into())).await;
                                        }
                                    }
                                    _ => {}
                                }
                            }
                            // Terminal command (relay to agent)
                            if let (Some(sid), Some(cmd)) = (v["server_id"].as_str(), v["command"].as_str()) {
                                if check_admin(&state, &v) {
                                    let _ = state.agent_cmd_tx.send(ServerMessage::TerminalCmd { server_id: sid.to_string(), command: cmd.to_string() });
                                }
                            }
                        }
                    }
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Err(e)) => { warn!("Dashboard recv error: {}", e); break; }
                    _ => {}
                }
            }
        }
    }
    info!("Dashboard disconnected");
}

fn check_admin(state: &AppState, v: &serde_json::Value) -> bool {
    v["session"].as_str().map(|s| state.check_session(s)).unwrap_or(false)
}

async fn send_msg(sender: &mut futures_util::stream::SplitSink<WebSocket, Message>, msg: &ServerMessage) -> Result<(), ()> {
    let json = serde_json::to_string(msg).unwrap();
    sender.send(Message::Text(json.into())).await.map_err(|_| ())
}
