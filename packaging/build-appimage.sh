#!/usr/bin/env bash
# Empacota os binários já compilados (cargo build --release) em um AppImage x86_64.
#
#   VERSION=0.1.0 OUT_DIR=dist APPIMAGETOOL=/path/to/appimagetool packaging/build-appimage.sh
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/.." && pwd)
OUT_DIR=${OUT_DIR:-$ROOT/dist}
ARCH=${ARCH:-x86_64}
VERSION=${VERSION:-$(sed -n 's/^version = "\([^"]*\)"/\1/p' "$ROOT/Cargo.toml" | head -n1)}
VERSION=${VERSION#v}
APPIMAGETOOL=${APPIMAGETOOL:-appimagetool}

WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
APPDIR="$WORK/AppDir"

DESTDIR="$APPDIR" PREFIX=/usr "$ROOT/packaging/install.sh"
install -Dm644 "$ROOT/LICENSE" "$APPDIR/usr/share/doc/winplay/LICENSE"
install -Dm644 "$ROOT/packaging/winplay-gui.desktop" "$APPDIR/winplay.desktop"
install -Dm644 "$ROOT/assets/icon.svg" "$APPDIR/winplay.svg"
ln -sf winplay.svg "$APPDIR/.DirIcon"

cat > "$APPDIR/AppRun" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
HERE=$(cd "$(dirname "$0")" && pwd)
export PATH="$HERE/usr/bin:$PATH"
export WINPLAY_BUNDLED_DIR="$HERE"

case "${1:-}" in
  --cli)
    shift
    exec "$HERE/usr/bin/winplay" "$@"
    ;;
  --install-helpers)
    # Os helpers precisam estar em /usr/lib/winplay como root e a ação polkit
    # em /usr/share/polkit-1/actions/ (um AppImage montado em /tmp pelo FUSE
    # não pode ser lido pelo root diretamente). Copiamos para um estágio fora
    # do FUSE antes de chamar o pkexec.
    STAGE=$(mktemp -d /tmp/winplay-helpers.XXXXXX)
    trap 'rm -rf "$STAGE"' EXIT
    chmod 755 "$STAGE"
    cp "$HERE/usr/lib/winplay/winplay-helper" "$STAGE/winplay-helper"
    cp "$HERE/usr/lib/winplay/winplay-helper-session" "$STAGE/winplay-helper-session"
    cp "$HERE/usr/share/polkit-1/actions/org.winplay.policy" "$STAGE/org.winplay.policy"
    chmod 755 "$STAGE/winplay-helper" "$STAGE/winplay-helper-session"
    chmod 644 "$STAGE/org.winplay.policy"
    pkexec /bin/sh -eu -c '
      install -Dm755 "$1" /usr/lib/winplay/winplay-helper
      install -Dm755 "$2" /usr/lib/winplay/winplay-helper-session
      install -Dm644 "$3" /usr/share/polkit-1/actions/org.winplay.policy
    ' -- \
      "$STAGE/winplay-helper" \
      "$STAGE/winplay-helper-session" \
      "$STAGE/org.winplay.policy"
    ;;
  *)
    exec "$HERE/usr/bin/winplay-gui" "$@"
    ;;
esac
EOF
chmod +x "$APPDIR/AppRun"

mkdir -p "$OUT_DIR"
OUT_FILE="$OUT_DIR/winplay-${VERSION}-${ARCH}.AppImage"
if [[ "$APPIMAGETOOL" == *.AppImage ]]; then
  ARCH="$ARCH" "$APPIMAGETOOL" --appimage-extract-and-run --no-appstream "$APPDIR" "$OUT_FILE"
else
  ARCH="$ARCH" "$APPIMAGETOOL" --no-appstream "$APPDIR" "$OUT_FILE"
fi
chmod +x "$OUT_FILE"
echo "Gerado: $OUT_FILE"
