#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PREFIX="${PREFIX:-/usr/local}"
BIN_DIR="${PREFIX}/bin"
DESKTOP_DIR="${PREFIX}/share/applications"

if [[ "$(id -u)" -ne 0 ]]; then
  echo "Tip: run with sudo for /usr/local + udev rules, or set PREFIX=\$HOME/.local"
fi

install -d "${BIN_DIR}" "${DESKTOP_DIR}"
install -m 0755 "${SCRIPT_DIR}/opengp150-qt" "${BIN_DIR}/opengp150-qt"
if [[ -f "${SCRIPT_DIR}/opengp150" ]]; then
  install -m 0755 "${SCRIPT_DIR}/opengp150" "${BIN_DIR}/opengp150"
fi
if [[ -f "${SCRIPT_DIR}/gp150-suite" ]]; then
  install -m 0755 "${SCRIPT_DIR}/gp150-suite" "${BIN_DIR}/gp150-suite"
fi
install -m 0644 "${SCRIPT_DIR}/opengp150-qt.desktop" "${DESKTOP_DIR}/opengp150-qt.desktop"

if [[ -d /etc/udev/rules.d && "$(id -u)" -eq 0 ]]; then
  install -m 0644 "${SCRIPT_DIR}/99-opengp150.rules" /etc/udev/rules.d/99-opengp150.rules
  udevadm control --reload-rules && udevadm trigger || true
  echo "Installed udev rules to /etc/udev/rules.d/99-opengp150.rules"
fi

echo "Installed OpenGP150 Qt6 Suite to ${BIN_DIR}"
