#!/usr/bin/env bash
# Empaquette Aeria pour Linux : archive portable et paquet .deb. Ne publie rien : les fichiers vont dans dist/.
#
#   tools/package-linux.sh 1.5.0          # ou 1.5.0-dev1 pour un tag de test
#
# Il faut Rust, CMake, Ninja, g++ (la voix compile whisper.cpp), les paquets de développement de GTK 3 et de
# libcurl, et dpkg-deb pour le .deb (sans lui, seule l'archive est produite).
# Fichiers : Aeria-v<version>-linux-<arch>.tar.gz et aeria_<version>_<arch Debian>.deb, comme l'ancienne version :
# un `apt install` du nouveau .deb remplace l'ancien paquet « aeria ».
set -euo pipefail

version="${1:?usage : tools/package-linux.sh <version>}"
[[ "$version" =~ ^[0-9]{1,5}\.[0-9]{1,5}\.[0-9]{1,5}(-[0-9A-Za-z.]{1,20})?$ ]] || { echo "version invalide : $version" >&2; exit 1; }

root="$(cd "$(dirname "$0")/.." && pwd)"
target="${CARGO_TARGET_DIR:-$root/target}"
stage="$root/stage"
dist="$root/dist"
arch="$(uname -m)"
case "$arch" in
  x86_64) deb_arch=amd64 ;;
  aarch64) deb_arch=arm64 ;;
  *) deb_arch="$arch" ;;
esac

cd "$root"
AERIA_VERSION="$version" cargo build --release
bin="$target/release/aeria"

rm -rf "$stage" && mkdir -p "$stage" "$dist"
rm -f "$dist"/Aeria-*-linux-* "$dist"/aeria_*.deb

# Archive portable : l'exécutable, son icône et l'entrée de menu (à copier soi-même si on veut).
mkdir -p "$stage/tgz"
install -m 755 "$bin" "$stage/tgz/aeria"
install -m 644 installer/linux/aeria.desktop installer/linux/aeria.svg "$stage/tgz/"
tar -C "$stage/tgz" -czf "$dist/Aeria-v$version-linux-$arch.tar.gz" aeria aeria.desktop aeria.svg

# Paquet .deb : /usr/bin/aeria, menu et icône. Version Debian : « 1.5.0-dev1 » → « 1.5.0~dev1 » (avant 1.5.0).
if command -v dpkg-deb >/dev/null; then
  deb_version="${version/-/\~}"
  pkg="$stage/deb"
  install -Dm 755 "$bin" "$pkg/usr/bin/aeria"
  install -Dm 644 installer/linux/aeria.desktop "$pkg/usr/share/applications/aeria.desktop"
  install -Dm 644 installer/linux/aeria.svg "$pkg/usr/share/icons/hicolor/scalable/apps/aeria.svg"
  mkdir -p "$pkg/DEBIAN"
  size="$(du -sk "$pkg/usr" | cut -f1)"
  cat > "$pkg/DEBIAN/control" <<EOF
Package: aeria
Version: $deb_version
Architecture: $deb_arch
Maintainer: Aeria
Installed-Size: $size
Section: utils
Priority: optional
Depends: libstdc++6, libgtk-3-0t64 | libgtk-3-0, libcurl4t64 | libcurl4, libx11-6, libcairo2, libpango-1.0-0, libpangocairo-1.0-0, libgdk-pixbuf-2.0-0, libglib2.0-0t64 | libglib2.0-0
Recommends: xdg-utils, wireplumber | pulseaudio-utils, pulseaudio-utils | alsa-utils
Description: Dock en verre : rappels, to-do, minuteur, notes, musique et Claude
 Dock natif qui descend du haut de l'écran (GTK 3, Cairo).
EOF
  dpkg-deb --root-owner-group --build "$pkg" "$dist/aeria_${deb_version}_${deb_arch}.deb" >/dev/null
else
  echo "dpkg-deb introuvable : pas de .deb, seulement l'archive." >&2
fi

ls -l "$dist"
