#!/usr/bin/env bash
# ---------------------------------------------------------------------------
# install-linux-riscv64-deps.sh — Install Ubuntu 22.04 (Jammy) multiarch
# cross-compilation toolchain and riscv64 system libraries on an x86_64
# container for OxideTerm Linux RISC-V 64 release builds (glibc 2.35 baseline).
# ---------------------------------------------------------------------------
set -euo pipefail

echo "::group::Install Linux riscv64 cross-compilation dependencies"

export DEBIAN_FRONTEND=noninteractive

SUDO=()
if [[ "$(id -u)" -ne 0 ]]; then
  SUDO=(sudo)
fi

readonly APT_RETRY_COUNT=3
APT_GET_OPTIONS=(
  -o "Acquire::Retries=${APT_RETRY_COUNT}"
  -o Acquire::ForceIPv4=true
)

# Pin default Ubuntu archive sources to amd64 so adding riscv64 does not query
# archive.ubuntu.com for ports-only architectures.
"${SUDO[@]}" sed -i \
  -E 's|^deb (http://archive\.ubuntu\.com/ubuntu\|http://security\.ubuntu\.com/ubuntu)|deb [arch=amd64] \1|g' \
  /etc/apt/sources.list

# Install ca-certificates before adding the HTTPS Ubuntu Ports source.
"${SUDO[@]}" apt-get "${APT_GET_OPTIONS[@]}" -o APT::Update::Error-Mode=any update
"${SUDO[@]}" apt-get "${APT_GET_OPTIONS[@]}" install -y --no-install-recommends ca-certificates

"${SUDO[@]}" tee /etc/apt/sources.list.d/riscv64-ports.list >/dev/null <<'EOF'
deb [arch=riscv64] https://ports.ubuntu.com/ubuntu-ports jammy main universe
deb [arch=riscv64] https://ports.ubuntu.com/ubuntu-ports jammy-updates main universe
deb [arch=riscv64] https://ports.ubuntu.com/ubuntu-ports jammy-security main universe
EOF

"${SUDO[@]}" dpkg --add-architecture riscv64
"${SUDO[@]}" apt-get "${APT_GET_OPTIONS[@]}" -o APT::Update::Error-Mode=any update

HOST_PACKAGES=(
  build-essential
  binutils-riscv64-linux-gnu
  cmake
  curl
  desktop-file-utils
  dpkg-dev
  file
  g++-riscv64-linux-gnu
  gcc-riscv64-linux-gnu
  libclang-dev
  patchelf
  pkg-config
  python3
  rpm
)

TARGET_PACKAGES=(
  libasound2-dev:riscv64
  libdbus-1-dev:riscv64
  libegl-dev:riscv64
  libfontconfig1-dev:riscv64
  libfreetype-dev:riscv64
  libgstreamer-plugins-base1.0-dev:riscv64
  libgstreamer1.0-dev:riscv64
  libkrb5-dev:riscv64
  libssl-dev:riscv64
  libudev-dev:riscv64
  libwayland-dev:riscv64
  libx11-dev:riscv64
  libxcb-cursor-dev:riscv64
  libxcb-icccm4-dev:riscv64
  libxcb-image0-dev:riscv64
  libxcb-keysyms1-dev:riscv64
  libxcb-randr0-dev:riscv64
  libxcb-render0-dev:riscv64
  libxcb-shape0-dev:riscv64
  libxcb-xfixes0-dev:riscv64
  libxcb-xinerama0-dev:riscv64
  libxkbcommon-dev:riscv64
  libxkbcommon-x11-dev:riscv64
)

if apt-cache show libunwind-dev:riscv64 >/dev/null 2>&1; then
  TARGET_PACKAGES+=(libunwind-dev:riscv64)
fi

echo "Installing host packages: ${HOST_PACKAGES[*]}"
echo "Installing riscv64 target packages: ${TARGET_PACKAGES[*]}"
"${SUDO[@]}" apt-get "${APT_GET_OPTIONS[@]}" install -y --no-install-recommends \
  "${HOST_PACKAGES[@]}" \
  "${TARGET_PACKAGES[@]}"

echo "::endgroup::"
