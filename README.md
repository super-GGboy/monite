# Monite — 轻量级服务器资源监控系统

全 Rust 实现的服务端/客户端架构服务器监控面板，支持多服务器实时监控、Web 终端、设备 Token 管理。

![stack](https://img.shields.io/badge/Rust-1.95%2B-orange)
![license](https://img.shields.io/badge/license-MIT-green)

## 架构

```
┌──────────────────┐       WebSocket        ┌──────────────────┐
│  monite-agent    │ ◄─────────────────────► │  monite-server   │
│  (被监控服务器)   │    metrics / terminal   │  (中心面板)       │
└──────────────────┘                         └────────┬─────────┘
                                                      │
                                              WebSocket (dashboard)
                                                      │
                                             ┌────────▼─────────┐
                                             │   Browser 浏览器   │
                                             └──────────────────┘
```

| 组件 | 说明 |
|------|------|
| `monite-server` | 中心面板，聚合所有 Agent 数据，提供 Web Dashboard |
| `monite-agent` | 部署在各服务器上，采集指标，执行终端命令 |
| `monite-core` | 共享类型定义 (消息协议) |

## 快速开始

### 1. 启动面板

```bash
# 默认密码 admin, 监听 0.0.0.0:8080
./monite-server

# 自定义密码
MONITE_ADMIN_PASSWORD=mypassword ./monite-server
```

浏览器打开 `http://localhost:8080`

### 2. 添加设备

1. 点击右上角「管理员登录」→ 输入密码 `admin`
2. 点击「+ 添加服务器」→ 输入名称 → 「生成部署命令」
3. 复制命令到目标机器执行

```bash
./monite-agent --server ws://面板IP:8080/ws/agent --token <token>
```

## 功能

### 实时监控

| 指标 | 内容 |
|------|------|
| CPU | 总体使用率 + 进度条 |
| 内存 | 使用率 + 进度条 |
| 网络 | 实时上传/下载速率, 累计总流量 |
| 磁盘 | 各分区使用率 (彩色进度条) |
| 负载 | 1/5/15 分钟负载 |
| 进程 | 进程总数, CPU/内存 Top 10 |
| GPU | NVIDIA GPU 利用率/显存/温度 |

### 详情面板

点击服务器卡片进入详情：
- CPU / 内存 / 网络趋势图 (Chart.js 实时更新)
- 磁盘使用详情
- 系统信息 (OS, 内核, CPU 型号, 内存)
- 网络 IP 地址 + 健康状态 (在线率, 在线时长, 断线次数)
- 进程 Top 列表

### Web 终端 (xterm.js)

点击 `>_` 按钮打开终端，在代理机器上执行命令。支持：
- 实时命令执行
- `cd` 目录切换
- ↑↓ 命令历史
- 中英文编码自适应 (GBK/UTF-8)

### 设备 Token 管理

- 管理员在面板生成 Token
- Agent 通过 Token 认证连接
- 支持撤销 Token
- 设备在线状态追踪

### 在线率监控

- 追踪每台设备的首次上线时间
- 累计在线时长
- 断线次数统计
- 在线率可视化进度条

### 中英文切换

右上角 `English` 按钮一键切换，默认简体中文。

## 编译

### 本地编译 (当前平台)

```bash
cargo build --release
```

### Linux 交叉编译 (从 Windows)

```bash
# 安装 Linux musl target
rustup target add x86_64-unknown-linux-musl

# 编译 (静态链接, 无运行时依赖)
cargo build --release --target x86_64-unknown-linux-musl
```

输出在 `target/x86_64-unknown-linux-musl/release/`

### 从 Linux 直接编译

```bash
cargo build --release
```

## 项目结构

```
monite/
├── Cargo.toml              # workspace 配置
├── monite-core/             # 共享类型 (Metrics, ServerInfo, 消息协议)
│   └── src/lib.rs
├── monite-agent/            # Agent (指标采集 + WebSocket 客户端)
│   ├── Cargo.toml
│   └── src/main.rs
├── monite-server/           # Server (面板 + WebSocket hub + 静态文件)
│   ├── Cargo.toml
│   ├── src/main.rs
│   └── static/              # Dashboard 前端
│       ├── index.html
│       ├── style.css
│       ├── i18n.js          # 中英双语
│       └── app.js           # Dashboard 逻辑 + xterm.js
└── README.md
```

## 命令行参数

### monite-agent

```
--server <URL>    面板 WebSocket 地址 (默认 ws://127.0.0.1:8080/ws/agent)
--token <TOKEN>   设备 Token (面板生成)
--interval <S>    指标采集间隔秒数 (默认 2)
```

### monite-server

- 默认监听 `0.0.0.0:8080`
- 环境变量 `MONITE_ADMIN_PASSWORD` 设置管理员密码
- 密码保存到 `config.json` (通过面板修改后)

## 技术栈

| 层 | 技术 |
|----|------|
| Web 框架 | axum 0.8 |
| 异步运行时 | tokio |
| 系统信息 | sysinfo 0.34 |
| GPU 监控 | nvml-wrapper 0.10 |
| WebSocket | tokio-tungstenite |
| 序列化 | serde + serde_json |
| 前端图表 | Chart.js 4.4 |
| 终端模拟 | xterm.js 4.19 |
| 跨平台编译 | x86_64-unknown-linux-musl + rust-lld |

## License

MIT
