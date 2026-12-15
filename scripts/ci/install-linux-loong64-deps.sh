#!/usr/bin/env bash
# ---------------------------------------------------------------------------
# install-linux-loong64-deps.sh — Install Deepin 25 (crimson) multiarch
# cross-compilation toolchain and loong64 system libraries on an x86_64
# Deepin crimson container (glibc 2.38 New World baseline) for OxideTerm
# LoongArch64 release builds.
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
# Deepin crimson's Multi-Arch: same amd64/loong64 packages can carry differing
# changelog.gz timestamps (e.g. linux-libc-dev), which official Debian Docker
# images avoid via path-exclude. Skip /usr/share/doc/* on this ephemeral build
# container without relaxing real header/library overwrite checks.
"${SUDO[@]}" apt-get "${APT_GET_OPTIONS[@]}" \
  -o Dpkg::Options::="--path-exclude=/usr/share/doc/*" \
  install -y --no-install-recommends \
  "${HOST_PACKAGES[@]}" \
  "${TARGET_PACKAGES[@]}"

# Fail fast if the target sysroot silently drifted past the glibc 2.38 baseline
# or if the cross-linker cannot produce a valid LP64D loong64 binary.
dpkg-query -W -f='${Package}:${Architecture} ${Version}\n' \
  libc6:loong64 libglib2.0-0:loong64 libasound2:loong64
LIBC_VERSION="$(dpkg-query -W -f='${Version}' libc6:loong64)"
if dpkg --compare-versions "${LIBC_VERSION}" ge "2.39~"; then
  echo "error: libc6:loong64 ${LIBC_VERSION} exceeds the supported 2.38 baseline" >&2
  exit 1
fi
PKG_CONFIG_ALLOW_CROSS=1 \
  PKG_CONFIG_LIBDIR="/usr/lib/loongarch64-linux-gnu/pkgconfig:/usr/share/pkgconfig" \
  pkg-config --modversion gstreamer-1.0 gstreamer-video-1.0 dbus-1 xcb xkbcommon-x11 krb5-gssapi
PROBE_DIR="$(mktemp -d)"
trap 'rm -rf "${PROBE_DIR}"' EXIT
printf 'int main(void) { return 0; }\n' > "${PROBE_DIR}/probe.c"
loongarch64-linux-gnu-gcc "${PROBE_DIR}/probe.c" -o "${PROBE_DIR}/probe"
file "${PROBE_DIR}/probe"

# Rust 1.100+ passes -Wl,--no-rosegment on Linux ELF targets, which binutils
# earlier than 2.40 (as shipped in Deepin crimson) rejects. Install a minimal
# linker wrapper when the probe confirms GNU ld lacks --no-rosegment.
if ! loongarch64-linux-gnu-gcc -Wl,--no-rosegment "${PROBE_DIR}/probe.c" -o "${PROBE_DIR}/probe-rosegment" 2>/dev/null; then
  WRAPPER="/usr/local/bin/loongarch64-linux-gnu-gcc-ldwrap"
  "${SUDO[@]}" tee "${WRAPPER}" >/dev/null <<'WRAP'
#!/usr/bin/env bash
set -euo pipefail
args=()
for arg in "$@"; do
  if [[ "${arg}" == "-Wl,--no-rosegment" || "${arg}" == "--no-rosegment" ]]; then
    continue
  elif [[ "${arg}" == -Wl,*--no-rosegment* ]]; then
    cleaned="${arg#-Wl,}"
    cleaned="${cleaned//--no-rosegment,/}"
    cleaned="${cleaned//,--no-rosegment/}"
    cleaned="${cleaned//--no-rosegment/}"
    if [[ -n "${cleaned}" ]]; then
      args+=("-Wl,${cleaned}")
    fi
  else
    args+=("${arg}")
  fi
done
exec /usr/bin/loongarch64-linux-gnu-gcc "${args[@]}"
WRAP
  "${SUDO[@]}" chmod 0755 "${WRAPPER}"
  "${WRAPPER}" -Wl,--no-rosegment "${PROBE_DIR}/probe.c" -o "${PROBE_DIR}/probe-wrapped"
  echo "Installed loongarch64 linker compatibility wrapper at ${WRAPPER}"
fi

echo "::endgroup::"
