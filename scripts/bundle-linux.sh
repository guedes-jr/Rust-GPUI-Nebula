#!/usr/bin/env bash
# Gera dist/nebula_<versão>_<arquitetura>.deb e, se o appimagetool estiver
# disponível (ou NEBULA_APPIMAGETOOL apontar para ele), dist/Nebula-<versão>.AppImage.
# Roda no Linux (as dependências estão no README).
set -euo pipefail
cd "$(dirname "$0")/.."

VERSION=$(grep -m1 '^version' Cargo.toml | sed -E 's/.*"(.*)".*/\1/')
ARCH=$(dpkg --print-architecture 2>/dev/null || echo amd64)
DIST=dist

echo "› build release ($VERSION)"
cargo build --release -p nebula-app
mkdir -p "$DIST"

install_tree() {
  local root=$1
  install -Dm755 target/release/nebula "$root/usr/bin/nebula"
  install -Dm644 assets/linux/nebula.desktop "$root/usr/share/applications/nebula.desktop"
  install -Dm644 assets/app/icon.png "$root/usr/share/icons/hicolor/1024x1024/apps/nebula.png"
}

echo "› .deb"
DEB=$(mktemp -d)
install_tree "$DEB"
mkdir -p "$DEB/DEBIAN"
cat > "$DEB/DEBIAN/control" <<CONTROL
Package: nebula
Version: $VERSION
Section: editors
Priority: optional
Architecture: $ARCH
Maintainer: Nebula
Depends: libxkbcommon0, libxkbcommon-x11-0, libwayland-client0, libvulkan1, libfontconfig1, libfreetype6
Description: Documentação técnica com código e imagens
 App desktop no estilo Notion, 100% Rust, focado em documentação técnica.
CONTROL
dpkg-deb --build --root-owner-group "$DEB" "$DIST/nebula_${VERSION}_${ARCH}.deb"

TOOL=${NEBULA_APPIMAGETOOL:-$(command -v appimagetool || true)}
if [[ -n "$TOOL" ]]; then
  echo "› AppImage"
  APPDIR=$(mktemp -d)/Nebula.AppDir
  install_tree "$APPDIR"
  cp assets/linux/nebula.desktop "$APPDIR/nebula.desktop"
  cp assets/app/icon.png "$APPDIR/nebula.png"
  cat > "$APPDIR/AppRun" <<'RUN'
#!/bin/sh
HERE="$(dirname "$(readlink -f "$0")")"
exec "$HERE/usr/bin/nebula" "$@"
RUN
  chmod +x "$APPDIR/AppRun"
  ARCH=$(uname -m) "$TOOL" "$APPDIR" "$DIST/Nebula-$VERSION.AppImage"
else
  echo "  (appimagetool não encontrado: AppImage pulado)"
fi

ls -la "$DIST"
