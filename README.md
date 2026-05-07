# Monite — 轻量级服务器资源监控系统

全 Rust 实现的服务端/客户端架构服务器监控面板，支持多服务器实时监控、Web 终端、设备 Token 管理。

支持 **Windows** 和 **Linux amd64** 双平台部署。

![stack](https://img.shields.io/badge/Rust-1.95%2B-orange)
![license](https://img.shields.io/badge/license-MIT-green)
![platform](https://img.shields.io/badge/platform-Windows%20%7C%20Linux-blue)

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

## 一键部署 (Linux)

### 面板 (Server)

```bash
curl -fsSL https://raw.githubusercontent.com/super-GGboy/monite/master/scripts/install-server.sh | bash
```

脚本自动完成：安装 Rust → 编译 → 创建 systemd 服务 → 防火墙放行 → 开机自启。

```bash
# 自定义密码和端口
curl -fsSL https://raw.githubusercontent.com/super-GGboy/monite/master/scripts/install-server.sh | bash -s -- --password mypwd --port 9090
```

### Agent (被监控节点)

登录面板 → 管理员登录 (默认密码 `admin`) → 添加服务器 → 生成部署命令 → 复制到目标机器执行：

```bash
curl -fsSL https://raw.githubusercontent.com/super-GGboy/monite/master/scripts/install-agent.sh | bash -s -- --server ws://面板IP:8080/ws/agent --token <TOKEN>
```

### Windows

```bash
# 直接编译运行
git clone https://github.com/super-GGboy/monite
cd monite
cargo build --release

# 启动面板
./target/release/monite-server

# 启动 Agent
./target/release/monite-agent --server ws://面板IP:8080/ws/agent --token <TOKEN>
```

## 功能

### 实时监控

| 指标 | 内容 |
|------|------|
| CPU | 总体使用率 + 进度条 |
| 内存 | 使用率 + 进度条 |
| 网络 | 实时上传/下载速率, 累计总流量 |
| 磁盘 | 各分区使用率 (彩色进度条, 绿<70%<黄<90%<红) |
| 负载 | 1/5/15 分钟负载 |
| 进程 | 进程总数, CPU/内存 Top 10 |
| GPU | NVIDIA GPU 利用率/显存/温度 |

### 详情面板

点击服务器卡片进入详情（需管理员登录）：
- CPU / 内存 / 网络趋势图 (Chart.js 实时更新)
- 磁盘使用详情
- 系统信息 (OS, 内核, CPU 型号, 总内存)
- IP 地址 + 在线率 (可视化进度条)
- 运行时长 / 断线次数 / 首次上线时间
- 进程 Top 10 (CPU / 内存)

### Web 终端 (xterm.js)

点击 `>_` 打开终端，在 Agent 机器上执行命令。支持：
- 实时命令执行
- `cd` 目录切换
- ↑↓ 命令历史
- Windows GBK / Linux UTF-8 自动编码适配

### 设备 Token 管理

- 管理员在面板生成 Token → 一键部署命令自动包含 Token
- Agent 通过 Token 认证连接
- 撤销 Token 即时生效
- 设备在线/离线状态实时追踪

### 管理员认证

- 登录面板解锁详情查看 / 终端 / Token 管理
- 支持面板内修改密码 (保存在 `config.json`)
- 环境变量 `MONITE_ADMIN_PASSWORD` 设定初始密码

### 中英文切换

右上角 `English` 按钮一键切换，默认简体中文。

## 编译

### 本地编译

```bash
# Windows (需要 MSYS2 MinGW 或 MSVC Build Tools)
cargo build --release

# Linux
cargo build --release
```

### Linux 交叉编译 (从 Windows)

```bash
# 安装 Linux musl target
rustup target add x86_64-unknown-linux-musl

# 编译 (静态链接 musl, 无运行时依赖)
cargo build --release --target x86_64-unknown-linux-musl
# 输出: target/x86_64-unknown-linux-musl/release/
```

> 需创建 musl libdl.a 存根：`cp $(rustc --target x86_64-unknown-linux-musl --print sysroot)/lib/rustlib/x86_64-unknown-linux-musl/lib/self-contained/libc.a .../libdl.a`

## 项目结构

```
monite/
├── Cargo.toml                  # workspace 配置
├── .gitignore
├── README.md
├── scripts/                    # 一键部署脚本
│   ├── install-server.sh        # 面板 systemd 部署
│   └── install-agent.sh         # Agent systemd 部署
├── monite-core/                 # 共享类型 (Metrics, ServerInfo, 消息协议)
│   └── src/lib.rs
├── monite-agent/                # Agent (指标采集 + WebSocket + 终端)
│   ├── Cargo.toml
│   └── src/main.rs
├── monite-server/               # Server (面板 + WebSocket Hub + 静态文件)
│   ├── Cargo.toml
│   ├── src/main.rs
│   └── static/                  # Dashboard 前端
│       ├── index.html
│       ├── style.css
│       ├── i18n.js              # 中英双语
│       └── app.js               # Dashboard 逻辑 + xterm.js
└── target/                      # 编译输出 (.gitignore)
```

## 命令行参数

### monite-agent

```
--server <URL>    面板 WebSocket 地址 (默认 ws://127.0.0.1:8080/ws/agent)
--token <TOKEN>   设备 Token (面板生成)
--interval <S>    指标采集间隔秒数 (默认 2)
```

### monite-server

```
环境变量:
  MONITE_ADMIN_PASSWORD   管理员密码 (默认 admin, 首次登录后可通过面板修改)
```

- 默认监听 `0.0.0.0:8080`
- 密码保存到 `config.json` (通过面板修改后持久化)

## systemd 服务管理

```bash
# 面板
systemctl status  monite-server
systemctl restart monite-server
journalctl -u monite-server -f

# Agent
systemctl status  monite-agent
systemctl restart monite-agent
journalctl -u monite-agent -f
```

## 技术栈

| 层 | 技术 |
|----|------|
| Web 框架 | axum 0.8 |
| 异步运行时 | tokio |
| 系统信息 | sysinfo 0.34 |
| GPU 监控 | nvml-wrapper 0.10 |
| WebSocket | tokio-tungstenite (rustls) |
| 序列化 | serde + serde_json |
| CLI 参数 | clap 4 |
| 前端图表 | Chart.js 4.4 |
| 终端模拟 | xterm.js 4.19 |
| 静态站点 | tower-http |
| 跨平台编译 | x86_64-unknown-linux-musl + rust-lld |

## License

MIT
