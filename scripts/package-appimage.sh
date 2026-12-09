#!/usr/bin/env bash
# Pack the egui binary as ClockManage_<version>_amd64.AppImage.
# The AppImage runtime sets APPDIR and APPIMAGE, which is how the app updates itself.
# It does not install the polkit rule, so it closes apps and does not block sites.
#
#   scripts/package-appimage.sh [path-to-clockmanage-egui]
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
bin=${1:-$root/target/release/clockmanage-egui}
[ -f "$bin" ] || { echo "no binary: $bin" >&2; exit 1; }

version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -1)
[ -n "$version" ] || { echo "no version in Cargo.toml" >&2; exit 1; }

tool=${LINUXDEPLOY:-$root/target/linuxdeploy-x86_64.AppImage}
if [ ! -x "$tool" ]; then
  curl -fsSL -o "$tool" https://github.com/linuxdeploy/linuxdeploy/releases/download/continuous/linuxdeploy-x86_64.AppImage
  chmod +x "$tool"
fi

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
app=$work/AppDir
mkdir -p "$app/usr/bin" "$app/usr/share/icons/hicolor/128x128/apps"
install -m 755 "$bin" "$app/usr/bin/clockmanage"
install -m 644 "$root/src-tauri/icons/128x128.png" "$app/usr/share/icons/hicolor/128x128/apps/clockmanage.png"
cp "$app/usr/share/icons/hicolor/128x128/apps/clockmanage.png" "$app/clockmanage.png"
cat > "$app/clockmanage.desktop" <<'EOF'
[Desktop Entry]
Categories=Utility;
Comment=Study mode: blocking, timer, log
Comment[ru]=Учебный режим: блокировка, таймер, журнал
Exec=clockmanage
Icon=clockmanage
Name=ClockManage
StartupWMClass=com.nikgob.clockmanage
Terminal=false
Type=Application
EOF

out=$root/target/release/bundle/appimage
mkdir -p "$out"
(
  cd "$work"
  export APPIMAGE_EXTRACT_AND_RUN=1
  export VERSION=$version
  export LDAI_OUTPUT="$work/ClockManage.AppImage"
  "$tool" --appdir "$app" \
    --executable "$app/usr/bin/clockmanage" \
    --desktop-file "$app/clockmanage.desktop" \
    --icon-file "$app/clockmanage.png" \
    --output appimage
)
built=$(find "$work" -maxdepth 2 -name '*.AppImage' -type f | head -1)
[ -n "$built" ] || { echo "linuxdeploy produced no AppImage" >&2; exit 1; }
dest=$out/ClockManage_${version}_amd64.AppImage
mv "$built" "$dest"
chmod +x "$dest"
echo "$dest"
