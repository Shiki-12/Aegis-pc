#!/usr/bin/env bash
set -euo pipefail

if [[ "${EUID}" -ne 0 ]]; then
  echo "Run this script with sudo: sudo $0 [path-to-aegispc-helper]" >&2
  exit 1
fi

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/../.." && pwd)"
HELPER_BIN="${1:-${REPO_ROOT}/src-tauri/target/release/aegispc-helper}"

if [[ ! -x "${HELPER_BIN}" ]]; then
  echo "Helper binary not found or not executable: ${HELPER_BIN}" >&2
  echo "Build it first with: (cd src-tauri && cargo build --release --bin aegispc-helper --features linux-helper)" >&2
  exit 1
fi

install -m 0755 "${HELPER_BIN}" /usr/libexec/aegispc-helper
install -m 0644 "${SCRIPT_DIR}/com.aegispc.helper.policy" /usr/share/polkit-1/actions/com.aegispc.helper.policy
install -m 0644 "${SCRIPT_DIR}/com.aegispc.Helper1.service" /usr/share/dbus-1/system-services/com.aegispc.Helper1.service
install -m 0644 "${SCRIPT_DIR}/com.aegispc.Helper1.conf" /usr/share/dbus-1/system.d/com.aegispc.Helper1.conf

if command -v systemctl >/dev/null 2>&1; then
  systemctl reload dbus || true
fi

echo "Installed AegisPC privileged helper and polkit policy."
