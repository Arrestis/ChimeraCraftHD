#!/bin/bash
# Make every Linux download for one kind of computer:
#   packaging/linux/package.sh <program> <label> <version, e.g. 1.2.3> <folder for the results>
# Needs nfpm (.deb, .rpm, Arch) and appimagetool on the PATH.
set -euo pipefail
program=$(realpath "$1") label=$2 version=$3
mkdir -p "$4"; out=$(realpath "$4")
here=$(cd "$(dirname "$0")" && pwd); root=$(realpath "$here/../..")
case $label in
  x64)   nfpm_arch=amd64 app_arch=x86_64  mark='()(64bit)' ;;
  x86)   nfpm_arch=386   app_arch=i686    mark='' ;;
  arm64) nfpm_arch=arm64 app_arch=aarch64 mark='()(64bit)' ;;
  armhf) nfpm_arch=arm7  app_arch=armhf   mark='' ;;
  *) echo "unknown kind $label"; exit 1 ;;
esac
name="ChimeraCraftHD-v$version-linux-$label"
work=$(mktemp -d)

# Portable.
mkdir "$work/$name"
install -m755 "$program" "$work/$name/ChimeraCraftHD"
cp "$root/README.md" "$work/$name/README.txt"; cp "$root/LICENSE" "$work/$name/LICENSE.txt"
tar -czf "$out/$name.tar.gz" -C "$work" "$name"

# Installers. The window, graphics and sound libraries load when the program starts, so they're listed by hand.
rpm_needs=""
for lib in libX11.so.6 libXcursor.so.1 libXrandr.so.2 libXi.so.6 libxkbcommon.so.0 libGL.so.1 libEGL.so.1 libasound.so.2; do
  rpm_needs+="      - \"$lib$mark\""$'\n'
done
cat > "$work/nfpm.yaml" <<EOF
name: chimeracrafthd
arch: $nfpm_arch
version: "$version"
release: "1"
section: video
maintainer: ChimeraCraftHD <97264905+Arrestis@users.noreply.github.com>
description: Media encoder with DTS-HD and Dolby Atmos audio
homepage: https://github.com/Arrestis/ChimeraCraftHD
license: GPL-3.0-or-later
contents:
  - { src: "$program", dst: /usr/bin/chimeracrafthd, file_info: { mode: 0755 } }
  - { src: "$here/chimeracrafthd.desktop", dst: /usr/share/applications/chimeracrafthd.desktop }
  - { src: "$here/hicolor", dst: /usr/share/icons/hicolor, type: tree }
  - { src: "$root/README.md", dst: /usr/share/doc/chimeracrafthd/README.md }
  - { src: "$root/LICENSE", dst: /usr/share/licenses/chimeracrafthd/LICENSE }
scripts:
  postinstall: $here/refresh-icons.sh
  postremove: $here/refresh-icons.sh
recommends: [ffmpeg]
overrides:
  deb:
    depends: [libc6, libgcc-s1 | libgcc1, libasound2 | libasound2t64, libx11-6, libx11-xcb1, libxcursor1, libxrandr2, libxi6, libxkbcommon0, libxkbcommon-x11-0, libwayland-client0, libwayland-cursor0, libwayland-egl1, libgl1, libegl1]
  rpm:
    depends:
$rpm_needs
  archlinux:
    depends: [glibc, gcc-libs, alsa-lib, libx11, libxcursor, libxrandr, libxi, libxkbcommon, libxkbcommon-x11, wayland, libglvnd]
EOF
nfpm package -f "$work/nfpm.yaml" -p deb -t "$out/$name.deb"
nfpm package -f "$work/nfpm.yaml" -p rpm -t "$out/$name.rpm"
nfpm package -f "$work/nfpm.yaml" -p archlinux -t "$out/$name.pkg.tar.zst"

# AppImage: everything it links is part of any desktop Linux, so nothing has to be bundled.
app="$work/AppDir"
mkdir -p "$app/usr/bin" "$app/usr/share/applications"
install -m755 "$program" "$app/usr/bin/chimeracrafthd"
cp "$here/chimeracrafthd.desktop" "$app/"; cp "$here/chimeracrafthd.desktop" "$app/usr/share/applications/"
cp "$here/hicolor/256x256/apps/chimeracrafthd.png" "$app/"; cp "$app/chimeracrafthd.png" "$app/.DirIcon"
ln -s usr/bin/chimeracrafthd "$app/AppRun"
curl -fsSL --retry 5 -o "$work/runtime" "https://github.com/AppImage/type2-runtime/releases/download/continuous/runtime-$app_arch"
ARCH=$app_arch appimagetool --no-appstream --runtime-file "$work/runtime" "$app" "$out/$name.AppImage"
chmod +x "$out/$name.AppImage"
rm -rf "$work"
