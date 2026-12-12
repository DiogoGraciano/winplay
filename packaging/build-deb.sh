#!/usr/bin/env bash
# Empacota os binários já compilados (cargo build --release) em um .deb amd64.
#
#   VERSION=0.1.0 OUT_DIR=dist packaging/build-deb.sh
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/.." && pwd)
OUT_DIR=${OUT_DIR:-$ROOT/dist}
ARCH=${ARCH:-amd64}
VERSION=${VERSION:-$(sed -n 's/^version = "\([^"]*\)"/\1/p' "$ROOT/Cargo.toml" | head -n1)}
VERSION=${VERSION#v}

STAGE=$(mktemp -d)
trap 'rm -rf "$STAGE"' EXIT

DESTDIR="$STAGE" PREFIX=/usr "$ROOT/packaging/install.sh"
install -Dm644 "$ROOT/LICENSE" "$STAGE/usr/share/doc/winplay/LICENSE"

INSTALLED_SIZE=$(du -sk "$STAGE" | cut -f1)
mkdir -p "$STAGE/DEBIAN"
cat > "$STAGE/DEBIAN/control" <<EOF
Package: winplay
Version: ${VERSION}
Section: games
Priority: optional
Architecture: ${ARCH}
Installed-Size: ${INSTALLED_SIZE}
Maintainer: Diogo Graciano <diogo.dg691@gmail.com>
Homepage: https://github.com/DiogoGraciano/winplay
Depends: util-linux, gdisk, ntfs-3g, dosfstools, wimtools, efibootmgr, pkexec | policykit-1, udisks2, 7zip | p7zip-full, systemd
Recommends: libvulkan1
Suggests: steamcmd
Description: Instala e abre um Windows enxuto para jogos a partir do Linux
 Ferramenta para Linux (CLI e interface gráfica em GPUI) que instala um Windows
 11 dedicado a jogos em bare metal e permite iniciar jogos nele com um comando,
 voltando automaticamente para o Linux quando o jogo fecha.
EOF

mkdir -p "$OUT_DIR"
OUT_FILE="$OUT_DIR/winplay_${VERSION}_${ARCH}.deb"
dpkg-deb --build --root-owner-group "$STAGE" "$OUT_FILE"
echo "Gerado: $OUT_FILE"
