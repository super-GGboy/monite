#!/bin/bash
set -e

# Monite Agent Installer
# Usage: curl -fsSL https://raw.githubusercontent.com/super-GGboy/monite/master/scripts/install-agent.sh | bash -s -- --server ws://PANEL_IP:8080/ws/agent --token YOUR_TOKEN

REPO="https://github.com/super-GGboy/monite"
INSTALL_DIR="/opt/monite-agent"
SERVICE_NAME="monite-agent"
SERVER_URL=""
TOKEN=""
INTERVAL="2"

RED='\033[0;31m'
GREEN='\033[0;32m'
CYAN='\033[0;36m'
NC='\033[0m'

log()  { echo -e "${CYAN}[monite]${NC} $1"; }
ok()   { echo -e "${GREEN}[OK]${NC} $1"; }
err()  { echo -e "${RED}[ERROR]${NC} $1"; exit 1; }

# Parse args
while [[ $# -gt 0 ]]; do
    case "$1" in
        --server)   SERVER_URL="$2"; shift 2 ;;
        --token)    TOKEN="$2"; shift 2 ;;
        --interval) INTERVAL="$2"; shift 2 ;;
        *) shift ;;
    esac
done

if [[ -z "$SERVER_URL" ]]; then
    err "Missing --server parameter. Usage: ... --server ws://IP:PORT/ws/agent --token TOKEN"
fi
if [[ -z "$TOKEN" ]]; then
    err "Missing --token parameter. Get it from the Monite admin panel."
fi

# Check root
if [[ $EUID -ne 0 ]]; then
    log "Requesting root privileges..."
    exec sudo bash "$0" "$@"
fi

log "Installing Monite Agent..."
log "Server: $SERVER_URL"
log "Token:  $TOKEN"

# Install system dependencies
if command -v apt-get &>/dev/null; then
    apt-get update -qq && apt-get install -y -qq curl git build-essential pkg-config libssl-dev 2>/dev/null || true
elif command -v yum &>/dev/null; then
    yum install -y curl git gcc openssl-devel 2>/dev/null || true
fi

# Install Rust if missing
if ! command -v cargo &>/dev/null; then
    log "Installing Rust..."
    curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
    source "$HOME/.cargo/env"
fi

# Clone and build
if [[ -d "$INSTALL_DIR" ]]; then
    log "Directory exists, updating..."
    cd "$INSTALL_DIR"
    git pull
else
    log "Cloning repository..."
    git clone "$REPO" "$INSTALL_DIR"
    cd "$INSTALL_DIR"
fi

log "Building monite-agent (release)..."
cargo build --release -p monite-agent
cp target/release/monite-agent /usr/local/bin/monite-agent

# Create systemd service
log "Creating systemd service..."
cat > /etc/systemd/system/monite-agent.service << EOF
[Unit]
Description=Monite Agent - Resource Monitor Node
After=network.target

[Service]
Type=simple
ExecStart=/usr/local/bin/monite-agent --server $SERVER_URL --token $TOKEN --interval $INTERVAL
Restart=always
RestartSec=10

[Install]
WantedBy=multi-user.target
EOF

systemctl daemon-reload
systemctl enable monite-agent
systemctl restart monite-agent

ok "Monite Agent installed!"
echo ""
echo "  Commands:"
echo "    systemctl status monite-agent"
echo "    systemctl restart monite-agent"
echo "    journalctl -u monite-agent -f"
