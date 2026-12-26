#!/usr/bin/env bash
# Builds a macOS disk image for IsMe for one CPU architecture.
#
# Usage:
#   bash scripts/package_macos.sh              # arm64 (Apple Silicon, default)
#   bash scripts/package_macos.sh x86_64       # Intel
#
# Output: dist/IsMe-<version>-<arch>.dmg
#   - dist/<arch>/IsMe.app (ad-hoc signed app bundle)
#   - dist/<arch>/dmg-stage (staging folder used to assemble the DMG)
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
APP_NAME="IsMe"
BIN_NAME="isme"
BUNDLE_ID="dev.isme.app"
ARCH="${1:-arm64}"
case "$ARCH" in
    arm64|aarch64) ARCH="arm64"; TARGET="aarch64-apple-darwin" ;;
    x86_64|x86-64|intel|amd64) ARCH="x86_64"; TARGET="x86_64-apple-darwin" ;;
    *) echo "unsupported architecture: $ARCH (use arm64 or x86_64)" >&2; exit 2 ;;
esac
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/Cargo.toml" | head -1)"
DIST="$ROOT/dist"
ARCH_DIST="$DIST/$ARCH"
APP="$ARCH_DIST/$APP_NAME.app"
STAGE="$ARCH_DIST/dmg-stage"
DMG="$DIST/${APP_NAME}-${VERSION}-${ARCH}.dmg"

export PATH="$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"

# 1. Build a release binary for the selected architecture.
echo "==> Building $BIN_NAME $VERSION ($TARGET)"
if ! rustup target list --installed | grep -qx "$TARGET"; then
    rustup target add "$TARGET"
fi
cargo build --release --manifest-path "$ROOT/Cargo.toml" --target "$TARGET"
SRC_BIN="$ROOT/target/$TARGET/release/$BIN_NAME"
test -f "$SRC_BIN"

# 2. Build the .icns from the checked-in project icon (fallback: render it).
echo "==> Preparing app icon"
ICON_DIR="$(mktemp -d "${TMPDIR:-/tmp}/isme-icon.XXXXXX")"
trap 'rm -rf "$ICON_DIR"' EXIT
ICON_SRC="$ROOT/assets/app-icon-1024.png"
if [ ! -f "$ICON_SRC" ]; then
    echo "    assets/app-icon-1024.png missing, rendering with scripts/make_icon.swift"
    ICON_SRC="$ICON_DIR/icon_1024.png"
    swift "$ROOT/scripts/make_icon.swift" "$ICON_SRC" >/dev/null
fi
ICONSET="$ICON_DIR/IsMe.iconset"
mkdir -p "$ICONSET"
for spec in "16 16x16" "32 16x16@2x" "32 32x32" "64 32x32@2x" "128 128x128" \
            "256 128x128@2x" "256 256x256" "512 256x256@2x" "512 512x512" \
            "1024 512x512@2x"; do
    set -- $spec
    sips -z "$1" "$1" "$ICON_SRC" --out "$ICONSET/icon_$2.png" >/dev/null
done
iconutil -c icns "$ICONSET" -o "$ROOT/assets/IsMe.icns"

# 3. Assemble IsMe.app.
echo "==> Assembling $APP_NAME.app"
rm -rf "$APP"
mkdir -p "$ARCH_DIST" "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$SRC_BIN" "$APP/Contents/MacOS/$BIN_NAME"
chmod 755 "$APP/Contents/MacOS/$BIN_NAME"
cp "$ROOT/assets/IsMe.icns" "$APP/Contents/Resources/IsMe.icns"
printf 'APPL????' > "$APP/Contents/PkgInfo"

cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key>
    <string>zh_CN</string>
    <key>CFBundleDisplayName</key>
    <string>$APP_NAME</string>
    <key>CFBundleExecutable</key>
    <string>$BIN_NAME</string>
    <key>CFBundleIconFile</key>
    <string>$APP_NAME</string>
    <key>CFBundleIdentifier</key>
    <string>$BUNDLE_ID</string>
    <key>CFBundleInfoDictionaryVersion</key>
    <string>6.0</string>
    <key>CFBundleName</key>
    <string>$APP_NAME</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>$VERSION</string>
    <key>CFBundleVersion</key>
    <string>$VERSION</string>
    <key>LSApplicationCategoryType</key>
    <string>public.app-category.developer-tools</string>
    <key>LSMinimumSystemVersion</key>
    <string>13.0</string>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>NSPrincipalClass</key>
    <string>NSApplication</string>
    <key>NSSupportsAutomaticGraphicsSwitching</key>
    <true/>
</dict>
</plist>
PLIST

# 4. Ad-hoc sign so the bundle has a valid, sealed code signature on Apple Silicon.
echo "==> Signing (ad-hoc)"
codesign --force --deep --sign - --identifier "$BUNDLE_ID" "$APP"
codesign --verify --deep --strict "$APP"

# 5. Build the drag-to-install DMG (also ships a one-click installer that asks
#    "Cancel / Replace" when IsMe already exists and cleans duplicate copies).
echo "==> Creating $DMG"
rm -rf "$STAGE" "$DMG"
mkdir -p "$STAGE"
cp -R "$APP" "$STAGE/$APP_NAME.app"
ln -s /Applications "$STAGE/Applications"
cp "$ROOT/scripts/install_from_dmg.sh" "$STAGE/安装 IsMe.command"
chmod 755 "$STAGE/安装 IsMe.command"
cat > "$STAGE/安装说明.txt" <<'TXT'
IsMe 安装说明

方式一（推荐）：双击「安装 IsMe.command」
  · 若电脑上已存在 IsMe（/Applications/IsMe.app）或其它位置的重复副本，会弹出「取消 / 替换」对话框。
  · 点击「替换」：安装当前版本到 /Applications，替换旧版本，把重复副本移到废纸篓，并刷新启动台图标缓存。
  · 若提示需要管理员密码，输入后继续即可。

方式二：把 IsMe.app 拖到右侧的 Applications 文件夹
  · /Applications 中已有同名 IsMe.app 时，macOS 会弹出「替换」确认，请选择「替换」。
  · 若下载、桌面等其它位置还有旧的 IsMe.app，建议删除，避免启动台出现多个图标。

应用数据与配置保存在 ~/.isme 与 ~/Library/Application Support/IsMe，安装或替换不会删除它们。
TXT
hdiutil create \
    -volname "$APP_NAME" \
    -srcfolder "$STAGE" \
    -ov -format UDZO \
    "$DMG" >/dev/null
hdiutil verify "$DMG" >/dev/null

ARCH="$(lipo -archs "$APP/Contents/MacOS/$BIN_NAME")"
echo "==> Done"
echo "    app: $APP ($ARCH)"
echo "    dmg: $DMG ($(du -h "$DMG" | cut -f1))"
