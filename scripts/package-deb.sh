#!/usr/bin/env bash
# Pack the egui app as a .deb. The binary is installed as /usr/bin/clockmanage: the polkit
# rule, the remove script and scripts/linux-smoke.sh all call that path.
#
#   scripts/package-deb.sh [path-to-clockmanage-egui]
#
# Prints the .deb path. Needs dpkg-deb. Build the binary on Ubuntu 22.04 if it must run there.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
bin=${1:-$root/target/release/clockmanage-egui}
[ -f "$bin" ] || { echo "no binary: $bin" >&2; exit 1; }
command -v dpkg-deb >/dev/null || { echo "dpkg-deb is not installed" >&2; exit 1; }

version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -1)
[ -n "$version" ] || { echo "no version in Cargo.toml" >&2; exit 1; }
arch=$(dpkg --print-architecture)
name="ClockManage_${version}_${arch}"

stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
mkdir -p "$stage/DEBIAN" \
  "$stage/usr/bin" \
  "$stage/usr/share/applications" \
  "$stage/usr/share/polkit-1/actions" \
  "$stage/usr/share/icons/hicolor/32x32/apps" \
  "$stage/usr/share/icons/hicolor/128x128/apps"

install -m 755 "$bin" "$stage/usr/bin/clockmanage"
install -m 644 "$root/src-tauri/linux/com.nikgob.clockmanage.policy" \
  "$stage/usr/share/polkit-1/actions/com.nikgob.clockmanage.policy"
install -m 644 "$root/src-tauri/icons/32x32.png" "$stage/usr/share/icons/hicolor/32x32/apps/clockmanage.png"
install -m 644 "$root/src-tauri/icons/128x128.png" "$stage/usr/share/icons/hicolor/128x128/apps/clockmanage.png"
install -m 755 "$root/src-tauri/linux/prerm.sh" "$stage/DEBIAN/prerm"

cat > "$stage/usr/share/applications/ClockManage.desktop" <<'EOF'
[Desktop Entry]
Categories=Utility;
Comment=Study mode: blocking, timer, log
Comment[ru]=Учебный режим: блокировка, таймер, журнал
Exec=clockmanage
StartupWMClass=com.nikgob.clockmanage
Icon=clockmanage
Name=ClockManage
Terminal=false
Type=Application
EOF

# Shared libraries this build actually links, as the packages that provide them.
# libc and libgcc come with the system; polkit is for the hosts step, not a library.
if ldd "$bin" | grep -q 'not found'; then
  echo "the binary is missing shared libraries:" >&2
  ldd "$bin" | grep 'not found' >&2
  exit 1
fi
libs=$(ldd "$bin" | awk '/=> \// { print $3 }')
pkgs=$(dpkg -S $libs 2>/dev/null | cut -d: -f1 | sed 's/^[[:space:]]*//' | sort -u |
  grep -Ev '^(libc6|libgcc-s1|libstdc\+\+6)$' | paste -sd, - || true)
# winit and glow load these with dlopen, so ldd does not put them in Depends.
depends="pkexec | policykit-1, libxkbcommon0, libxkbcommon-x11-0, libgl1, libegl1"
[ -n "$pkgs" ] && depends="$depends, $pkgs"

cat > "$stage/DEBIAN/control" <<EOF
Package: clock-manage
Version: ${version}
Section: utils
Priority: optional
Architecture: ${arch}
Depends: ${depends}
Maintainer: NikGob <nikgob@users.noreply.github.com>
Description: Study mode: blocking, timer, log
 A study day with a timer, a lock on sites and apps, and a log.
EOF

out=$root/target/release/bundle/deb
mkdir -p "$out"
dpkg-deb --root-owner-group --build "$stage" "$out/${name}.deb" >/dev/null
echo "$out/${name}.deb"
