#!/usr/bin/env bash
set -euo pipefail

INSTALL_APP=false
for arg in "$@"; do
    case "$arg" in
        --install) INSTALL_APP=true ;;
        *)
            echo "Usage: $0 [--install]" >&2
            exit 1
            ;;
    esac
done

APP_NAME="fun-copilot-cli"
DISPLAY_NAME="fun-copilot-cli"
BUNDLE_ID="com.fun-copilot-cli.app"
VERSION=$(grep -m1 '^version' Cargo.toml | sed -E 's/.*"([^"]+)".*/\1/')

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
DIST_DIR="$ROOT_DIR/dist"
APP_BUNDLE="$DIST_DIR/${APP_NAME}.app"
CONTENTS_DIR="$APP_BUNDLE/Contents"
MACOS_DIR="$CONTENTS_DIR/MacOS"
RESOURCES_DIR="$CONTENTS_DIR/Resources"
DMG_PATH="$DIST_DIR/${APP_NAME}-${VERSION}-macos.dmg"

cd "$ROOT_DIR"

echo "==> Building release binary (${APP_NAME} v${VERSION})..."
cargo build --release

echo "==> Assembling macOS .app bundle..."
rm -rf "$APP_BUNDLE" "$DMG_PATH"
mkdir -p "$MACOS_DIR" "$RESOURCES_DIR"

cp "$ROOT_DIR/target/release/${APP_NAME}" "$MACOS_DIR/${APP_NAME}"
chmod +x "$MACOS_DIR/${APP_NAME}"

cat > "$CONTENTS_DIR/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key>
    <string>zh_CN</string>
    <key>CFBundleDisplayName</key>
    <string>${DISPLAY_NAME}</string>
    <key>CFBundleExecutable</key>
    <string>${APP_NAME}</string>
    <key>CFBundleIconFile</key>
    <string>AppIcon</string>
    <key>CFBundleIdentifier</key>
    <string>${BUNDLE_ID}</string>
    <key>CFBundleInfoDictionaryVersion</key>
    <string>6.0</string>
    <key>CFBundleName</key>
    <string>${DISPLAY_NAME}</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>${VERSION}</string>
    <key>CFBundleVersion</key>
    <string>${VERSION}</string>
    <key>LSMinimumSystemVersion</key>
    <string>12.0</string>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>NSSupportsAutomaticGraphicsSwitching</key>
    <true/>
</dict>
</plist>
EOF

echo "==> Generating AppIcon.icns..."
ICONSET_DIR="$DIST_DIR/AppIcon.iconset"
rm -rf "$ICONSET_DIR"
mkdir -p "$ICONSET_DIR"

python3 - "$ICONSET_DIR/icon_1024x1024.png" <<'PY'
import math, struct, sys, zlib

out_path = sys.argv[1]
size = 1024
buf = bytearray(size * size * 4)

def blend(idx, r, g, b, a):
    if a <= 0.0:
        return
    if a >= 1.0:
        buf[idx] = int(r)
        buf[idx + 1] = int(g)
        buf[idx + 2] = int(b)
        buf[idx + 3] = 255
        return
    inv = 1.0 - a
    buf[idx] = int(r * a + buf[idx] * inv)
    buf[idx + 1] = int(g * a + buf[idx + 1] * inv)
    buf[idx + 2] = int(b * a + buf[idx + 2] * inv)
    buf[idx + 3] = min(255, int(255 * a + buf[idx + 3] * inv))

def sdf_round_rect(x, y, cx, cy, hw, hh, rad):
    dx = abs(x - cx) - (hw - rad)
    dy = abs(y - cy) - (hh - rad)
    return math.hypot(max(dx, 0.0), max(dy, 0.0)) + min(max(dx, dy), 0.0) - rad

def dist_seg(px, py, ax, ay, bx, by):
    vx, vy = bx - ax, by - ay
    wx, wy = px - ax, py - ay
    t = max(0.0, min(1.0, (wx * vx + wy * vy) / (vx * vx + vy * vy)))
    return math.hypot(px - (ax + t * vx), py - (ay + t * vy))

for y in range(size):
    for x in range(size):
        idx = (y * size + x) * 4
        # Outer dark Apple-style squircle
        d = sdf_round_rect(x, y, 512.0, 512.0, 430.0, 430.0, 196.0)
        if d < 1.5:
            cov = max(0.0, min(1.0, 0.5 - d))
            t = y / size
            r = 22 + 10 * t
            g = 24 + 12 * t
            b = 32 + 18 * t
            # Subtle blue glow in top-left
            glow = max(0.0, 1.0 - math.hypot(x - 320.0, y - 280.0) / 560.0)
            r += 24 * glow * glow
            g += 58 * glow * glow
            b += 120 * glow * glow
            blend(idx, min(255, r), min(255, g), min(255, b), cov)
            # Crisp inner border
            if -6.0 < d < 0.0:
                blend(idx, 110, 155, 235, 0.35 * cov)

        # Prompt chevron "> " in vibrant sky blue
        d1 = dist_seg(x, y, 275.0, 365.0, 445.0, 512.0)
        d2 = dist_seg(x, y, 445.0, 512.0, 275.0, 659.0)
        dc = min(d1, d2) - 34.0
        if dc < 1.5:
            blend(idx, 96, 175, 255, max(0.0, min(1.0, 0.5 - dc)))

        # Prompt underscore "_" in emerald green
        du = sdf_round_rect(x, y, 625.0, 650.0, 135.0, 28.0, 24.0)
        if du < 1.5:
            blend(idx, 78, 214, 134, max(0.0, min(1.0, 0.5 - du)))

        # Playful 4-point sparkle in top-right (AI vibe)
        sx, sy = x - 710.0, y - 330.0
        adx, ady = abs(sx), abs(sy)
        # Star SDF approximation
        star = (adx ** 0.6 + ady ** 0.6) - (92.0 ** 0.6)
        if star < 1.5:
            blend(idx, 178, 135, 255, max(0.0, min(1.0, 0.5 - star * 0.6)))

def chunk(tag, data):
    return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)

raw = bytearray()
for y in range(size):
    raw.append(0)
    raw.extend(buf[y * size * 4:(y + 1) * size * 4])

png = b"\x89PNG\r\n\x1a\n"
png += chunk(b"IHDR", struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0))
png += chunk(b"IDAT", zlib.compress(bytes(raw), 6))
png += chunk(b"IEND", b"")

with open(out_path, "wb") as f:
    f.write(png)
PY

for px in 16 32 128 256 512; do
    sips -z $px $px "$ICONSET_DIR/icon_1024x1024.png" --out "$ICONSET_DIR/icon_${px}x${px}.png" >/dev/null
    px2=$((px * 2))
    sips -z $px2 $px2 "$ICONSET_DIR/icon_1024x1024.png" --out "$ICONSET_DIR/icon_${px}x${px}@2x.png" >/dev/null
done
rm -f "$ICONSET_DIR/icon_1024x1024.png"
iconutil -c icns "$ICONSET_DIR" -o "$RESOURCES_DIR/AppIcon.icns"
rm -rf "$ICONSET_DIR"

echo "==> Ad-hoc code signing ${APP_BUNDLE}..."
codesign --force --deep --sign - "$APP_BUNDLE"

echo "==> Creating DMG installer (${DMG_PATH})..."
TMP_DMG="$DIST_DIR/${APP_NAME}-tmp.dmg"
MOUNT_DIR="$(mktemp -d /private/tmp/${APP_NAME}-dmg.XXXXXX)"
ATTACHED_DEV=""
cleanup_dmg() {
    if [ -n "$ATTACHED_DEV" ]; then
        hdiutil detach "$ATTACHED_DEV" -force -quiet 2>/dev/null || true
    fi
    rm -rf "$MOUNT_DIR" "$TMP_DMG"
}
trap cleanup_dmg EXIT

rm -f "$DMG_PATH" "$TMP_DMG"
APP_SIZE_MB=$(du -sm "$APP_BUNDLE" | awk '{print $1}')
DMG_SIZE_MB=$((APP_SIZE_MB + 16))
if [ "$DMG_SIZE_MB" -lt 32 ]; then
    DMG_SIZE_MB=32
fi
hdiutil create -size "${DMG_SIZE_MB}m" -fs HFS+ -volname "${DISPLAY_NAME}" -ov "$TMP_DMG" >/dev/null
ATTACHED_DEV="$(hdiutil attach "$TMP_DMG" -mountpoint "$MOUNT_DIR" -nobrowse | awk 'NR==1{print $1}')"
cp -R "$APP_BUNDLE" "$MOUNT_DIR/"
ln -s /Applications "$MOUNT_DIR/Applications"
sync
hdiutil detach "$ATTACHED_DEV" -force -quiet
ATTACHED_DEV=""
hdiutil convert "$TMP_DMG" -format UDZO -o "$DMG_PATH" >/dev/null
rm -rf "$MOUNT_DIR" "$TMP_DMG"
trap - EXIT

if [ "$INSTALL_APP" = true ]; then
    echo "==> Installing to /Applications/${APP_NAME}.app..."
    rm -rf "/Applications/${APP_NAME}.app"
    cp -R "$APP_BUNDLE" "/Applications/${APP_NAME}.app"
else
    echo "==> Skipping /Applications install (pass --install to install locally)."
fi

echo "==> Done!"
ls -lh "$DIST_DIR"
