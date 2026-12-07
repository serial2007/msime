#!/usr/bin/env bash
# Build the checked-in source as a pacman package using the upstream recipe.
set -euo pipefail

if (( $# != 1 )); then
  printf 'Usage: bash %s <package output directory>\n' "$0" >&2
  exit 2
fi

repo=$(git -C "$(dirname -- "$0")" rev-parse --show-toplevel)
revision=$(git -C "$repo" rev-parse HEAD)
version=$(git -C "$repo" show "$revision:platforms/linux/version.txt" | tr -d '\r\n')
if [[ ! $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
  printf 'Invalid Linux version in %s\n' "$revision" >&2
  exit 1
fi
mkdir -p -- "$1"
cd -- "$1"
archive="msime-$version.tar.gz"
recipe="platforms/linux/packaging/arch/msime"
git -C "$repo" archive --format=tar.gz --prefix="msime-linux-v$version/" "$revision" > "$archive"
git -C "$repo" show "$revision:$recipe/msime.install" > msime.install
read -r digest _ < <(sha256sum "$archive")
git -C "$repo" show "$revision:$recipe/PKGBUILD" |
  sed -e "s/^pkgver=.*/pkgver=$version/" \
      -e 's/^pkgrel=.*/pkgrel=1.1/' \
      -e "s/^source=.*/source=(\"$archive\")/" \
      -e "s/^sha256sums=.*/sha256sums=('$digest')/" > PKGBUILD
makepkg --syncdeps
