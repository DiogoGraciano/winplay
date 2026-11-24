#!/usr/bin/env bash
# Tira um print da tela da VM do test/vm/run.sh, pelo monitor do QEMU.
# Uso: test/vm/shot.sh [diretório] [arquivo.png]
set -euo pipefail
DIR=${1:-$HOME/.cache/winplay-vm}
OUT=${2:-$DIR/shots/$(date +%H%M%S).png}
mkdir -p "$(dirname "$OUT")"
python3 -I - "$DIR/monitor.sock" "$OUT" <<'EOF'
import socket, sys, time
sock, out = sys.argv[1], sys.argv[2]
s = socket.socket(socket.AF_UNIX)
s.connect(sock)
s.settimeout(2)
time.sleep(0.2)
try:
    s.recv(65536)
except OSError:
    pass
s.sendall(f"screendump {out} -f png\n".encode())
time.sleep(1.5)
s.close()
EOF
echo "$OUT"
