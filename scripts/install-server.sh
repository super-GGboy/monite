#!/bin/bash
set -e

# Monite Server (Panel) Installer
# Usage: curl -fsSL https://raw.githubusercontent.com/super-GGboy/monite/master/scripts/install-server.sh | bash

REPO="https://github.com/super-GGboy/monite"
INSTALL_DIR="/opt/monite"
SERVICE_NAME="monite-server"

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
        --password) ADMIN_PASSWORD="$2"; shift 2 ;;
        --port)     PORT="$2"; shift 2 ;;
        *) shift ;;
    esac
done
ADMIN_PASSWORD="${ADMIN_PASSWORD:-admin}"
PORT="${PORT:-8080}"

# Check root
if [[ $EUID -ne 0 ]]; then
    log "Requesting root privileges..."
    exec sudo bash "$0" "$@"
fi

log "Installing Monite Server (Panel)..."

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

log "Building monite-server (release)..."
cargo build --release -p monite-server
cp target/release/monite-server /usr/local/bin/monite-server

# Copy static files
mkdir -p /etc/monite/static
cp -r monite-server/static/* /etc/monite/static/

# Create systemd service
log "Creating systemd service..."
cat > /etc/systemd/system/monite-server.service << EOF
[Unit]
Description=Monite Server - Resource Monitoring Panel
After=network.target

[Service]
Type=simple
ExecStart=/usr/local/bin/monite-server
WorkingDirectory=/etc/monite
Environment=MONITE_ADMIN_PASSWORD=$ADMIN_PASSWORD
Restart=always
RestartSec=5

[Install]
WantedBy=multi-user.target
EOF

systemctl daemon-reload
systemctl enable monite-server
systemctl restart monite-server

# Firewall
if command -v ufw &>/dev/null; then
    ufw allow $PORT/tcp 2>/dev/null || true
elif command -v firewall-cmd &>/dev/null; then
    firewall-cmd --add-port=$PORT/tcp --permanent 2>/dev/null || true
    firewall-cmd --reload 2>/dev/null || true
fi

ok "Monite Server installed!"
echo ""
echo -e "  ${GREEN}Panel URL:${NC}  http://$(hostname -I | awk '{print $1}'):$PORT"
echo -e "  ${GREEN}Password:${NC}  $ADMIN_PASSWORD"
echo ""
echo "  Commands:"
echo "    systemctl status monite-server"
echo "    systemctl restart monite-server"
echo "    journalctl -u monite-server -f"
