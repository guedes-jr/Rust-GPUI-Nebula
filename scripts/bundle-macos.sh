#!/usr/bin/env bash
# Gera dist/Nebula.app e dist/Nebula-<versão>.dmg, universal (Apple Silicon e
# Intel). NEBULA_UNIVERSAL=0 compila só para a arquitetura desta máquina, mais
# rápido para testar.
#
# Assinatura e notarização são opcionais:
#   NEBULA_SIGN_IDENTITY="Developer ID Application: Nome (TEAMID)"  assina o app
#   NEBULA_NOTARY_PROFILE="perfil"   notariza (perfil criado com
#                                    `xcrun notarytool store-credentials`)
# Sem elas, o app abre na máquina que o gerou (em outras, o Gatekeeper pede
# "Abrir" com o botão direito).
set -euo pipefail
cd "$(dirname "$0")/.."

VERSION=$(grep -m1 '^version' Cargo.toml | sed -E 's/.*"(.*)".*/\1/')
DIST=dist
APP="$DIST/Nebula.app"
DMG="$DIST/Nebula-$VERSION.dmg"

# O mesmo mínimo do Info.plist, nas duas arquiteturas.
export MACOSX_DEPLOYMENT_TARGET=11.0

if [[ "${NEBULA_UNIVERSAL:-1}" == "1" ]]; then
  TARGETS=(aarch64-apple-darwin x86_64-apple-darwin)
  rustup target add "${TARGETS[@]}" >/dev/null
  BINARIES=()
  for target in "${TARGETS[@]}"; do
    echo "› build release ($VERSION, $target)"
    cargo build --release -p nebula-app --target "$target"
    BINARIES+=("target/$target/release/nebula")
  done
  BINARY=$(mktemp -d)/nebula
  lipo -create "${BINARIES[@]}" -output "$BINARY"
else
  echo "› build release ($VERSION, só $(uname -m))"
  cargo build --release -p nebula-app
  BINARY=target/release/nebula
fi

echo "› montando $APP"
rm -rf "$APP" "$DMG"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$BINARY" "$APP/Contents/MacOS/nebula"
lipo -info "$APP/Contents/MacOS/nebula"

# Ícone: o PNG de 1024px vira um .icns com todos os tamanhos.
ICONSET=$(mktemp -d)/Nebula.iconset
mkdir -p "$ICONSET"
for size in 16 32 128 256 512; do
  sips -z $size $size assets/app/icon.png --out "$ICONSET/icon_${size}x${size}.png" >/dev/null
  double=$((size * 2))
  sips -z $double $double assets/app/icon.png --out "$ICONSET/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$ICONSET" -o "$APP/Contents/Resources/Nebula.icns"

cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>Nebula</string>
  <key>CFBundleDisplayName</key><string>Nebula</string>
  <key>CFBundleIdentifier</key><string>dev.nebula.Nebula</string>
  <key>CFBundleVersion</key><string>$VERSION</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundleExecutable</key><string>nebula</string>
  <key>CFBundleIconFile</key><string>Nebula</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleDevelopmentRegion</key><string>pt-BR</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.productivity</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSSupportsAutomaticGraphicsSwitching</key><true/>
  <key>NSHumanReadableCopyright</key><string>Nebula</string>
</dict>
</plist>
PLIST

if [[ -n "${NEBULA_SIGN_IDENTITY:-}" ]]; then
  echo "› assinando com $NEBULA_SIGN_IDENTITY"
  codesign --force --options runtime --timestamp --sign "$NEBULA_SIGN_IDENTITY" "$APP"
else
  # Assinatura ad hoc: o app abre nesta máquina sem avisos.
  codesign --force --sign - "$APP"
fi

echo "› gerando $DMG"
STAGE=$(mktemp -d)
cp -R "$APP" "$STAGE/"
ln -s /Applications "$STAGE/Applications"
# O tamanho que o hdiutil calcula sozinho pode ficar curto ("Não resta espaço no
# dispositivo"). A folga não pesa no .dmg, que é comprimido.
SIZE_MB=$(($(du -sm "$STAGE" | cut -f1) * 3 / 2 + 50))
hdiutil create -volname "Nebula" -srcfolder "$STAGE" -size "${SIZE_MB}m" -ov -format UDZO "$DMG" >/dev/null

if [[ -n "${NEBULA_SIGN_IDENTITY:-}" ]]; then
  codesign --force --sign "$NEBULA_SIGN_IDENTITY" "$DMG"
fi
if [[ -n "${NEBULA_NOTARY_PROFILE:-}" ]]; then
  echo "› notarizando"
  xcrun notarytool submit "$DMG" --keychain-profile "$NEBULA_NOTARY_PROFILE" --wait
  xcrun stapler staple "$DMG"
fi

echo "✓ $APP"
echo "✓ $DMG"
