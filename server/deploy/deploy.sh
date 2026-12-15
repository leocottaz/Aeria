#!/bin/sh
# Met à jour le relais sur le VPS : compile (WSL), copie, redémarre. Usage : server/deploy/deploy.sh [hôte ssh]
set -e
HOST=${1:-MyVPS}
cd "$(dirname "$0")/.."
wsl -d archlinux -- bash -lc "cd \"\$(wslpath -a '$(pwd -W)')\" && CARGO_TARGET_DIR=\$HOME/aeria-relay/target cargo build --release"
wsl -d archlinux -- bash -lc 'cat $HOME/aeria-relay/target/release/aeria-relay' > /tmp/aeria-relay
scp -q /tmp/aeria-relay "$HOST":/tmp/aeria-relay
ssh "$HOST" 'sudo install -o root -g root -m 755 /tmp/aeria-relay /opt/aeria-relay/aeria-relay && rm /tmp/aeria-relay && sudo ln -sf /opt/aeria-relay/aeria-relay /usr/local/bin/aeria-relay && sudo systemctl restart aeria-relay && systemctl is-active aeria-relay'
