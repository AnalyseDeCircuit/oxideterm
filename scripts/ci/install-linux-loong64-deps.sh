#!/usr/bin/env bash
# ---------------------------------------------------------------------------
# install-linux-loong64-deps.sh — Install Debian multiarch cross-compilation
# toolchain and loong64 system libraries on an x86_64 Debian testing (forky)
# container for OxideTerm LoongArch64 New World release builds.
# ---------------------------------------------------------------------------
set -euo pipefail

echo "::group::Install Linux loong64 cross-compilation dependencies"

SUDO=()
if [[ "$(id -u)" -ne 0 ]]; then
  SUDO=(sudo)
fi

readonly APT_RETRY_COUNT=3
APT_GET_OPTIONS=(
  -o "Acquire::Retries=${APT_RETRY_COUNT}"
  -o Acquire::ForceIPv4=true
)

"${SUDO[@]}" dpkg --add-architecture loong64
"${SUDO[@]}" apt-get "${APT_GET_OPTIONS[@]}" -o APT::Update::Error-Mode=any update

HOST_PACKAGES=(
  build-essential
  binutils-loongarch64-linux-gnu
  ca-certificates
  cmake
  curl
  desktop-file-utils
  dpkg-dev
  file
  g++-loongarch64-linux-gnu
  gcc-loongarch64-linux-gnu
  libclang-dev
  patchelf
  pkg-config
  python3
  rpm
)

TARGET_PACKAGES=(
  libasound2-dev:loong64
  libdbus-1-dev:loong64
  libegl-dev:loong64
  libfontconfig1-dev:loong64
  libfreetype-dev:loong64
  libgstreamer-plugins-base1.0-dev:loong64
  libgstreamer1.0-dev:loong64
  libkrb5-dev:loong64
  libssl-dev:loong64
  libudev-dev:loong64
  libwayland-dev:loong64
  libx11-dev:loong64
  libxcb-cursor-dev:loong64
  libxcb-icccm4-dev:loong64
  libxcb-image0-dev:loong64
  libxcb-keysyms1-dev:loong64
  libxcb-randr0-dev:loong64
  libxcb-render0-dev:loong64
  libxcb-shape0-dev:loong64
  libxcb-xfixes0-dev:loong64
  libxcb-xinerama0-dev:loong64
  libxkbcommon-dev:loong64
  libxkbcommon-x11-dev:loong64
)

if apt-cache show libunwind-dev:loong64 >/dev/null 2>&1; then
  TARGET_PACKAGES+=(libunwind-dev:loong64)
fi

echo "Installing host packages: ${HOST_PACKAGES[*]}"
echo "Installing loong64 target packages: ${TARGET_PACKAGES[*]}"
"${SUDO[@]}" apt-get "${APT_GET_OPTIONS[@]}" install -y --no-install-recommends \
  "${HOST_PACKAGES[@]}" \
  "${TARGET_PACKAGES[@]}"

echo "::endgroup::"
