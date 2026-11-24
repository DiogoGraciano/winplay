#!/usr/bin/env bash
# Instala os binários já compilados (cargo build --release) em DESTDIR.
# Usado pelo PKGBUILD e serve de referência para .deb e .rpm.
#
#   DESTDIR=/tmp/pkg PREFIX=/usr packaging/install.sh
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/.." && pwd)
DESTDIR=${DESTDIR:-}
PREFIX=${PREFIX:-/usr}
TARGET=${CARGO_TARGET_DIR:-$ROOT/target}/release

install -Dm755 "$TARGET/winplay" "$DESTDIR$PREFIX/bin/winplay"
[ -f "$TARGET/winplay-gui" ] && install -Dm755 "$TARGET/winplay-gui" "$DESTDIR$PREFIX/bin/winplay-gui"
# Os helpers ficam fora do PATH e nunca num caminho gravável pelo usuário (spec, seção 11).
install -Dm755 "$TARGET/winplay-helper" "$DESTDIR$PREFIX/lib/winplay/winplay-helper"
install -Dm755 "$TARGET/winplay-helper-session" "$DESTDIR$PREFIX/lib/winplay/winplay-helper-session"
install -Dm644 "$ROOT/packaging/polkit/org.winplay.policy" "$DESTDIR$PREFIX/share/polkit-1/actions/org.winplay.policy"
install -Dm644 "$ROOT/assets/icon.svg" "$DESTDIR$PREFIX/share/icons/hicolor/scalable/apps/winplay.svg"
[ -f "$ROOT/packaging/winplay-gui.desktop" ] && install -Dm644 "$ROOT/packaging/winplay-gui.desktop" "$DESTDIR$PREFIX/share/applications/winplay-gui.desktop"
install -Dm644 "$ROOT/examples/winplay.yaml" "$DESTDIR$PREFIX/share/doc/winplay/winplay.yaml"
install -Dm644 "$ROOT/docs/spec.md" "$DESTDIR$PREFIX/share/doc/winplay/spec.md"
