#!/usr/bin/env bash
set -euo pipefail

if [[ "${EUID}" -ne 0 ]]; then
  echo "Run this script with sudo: sudo $0" >&2
  exit 1
fi

rm -f /usr/libexec/aegispc-helper
rm -f /usr/share/polkit-1/actions/com.aegispc.helper.policy
rm -f /usr/share/dbus-1/system-services/com.aegispc.Helper1.service
rm -f /usr/share/dbus-1/system.d/com.aegispc.Helper1.conf

if command -v systemctl >/dev/null 2>&1; then
  systemctl reload dbus || true
fi

echo "Removed AegisPC privileged helper and polkit policy."
