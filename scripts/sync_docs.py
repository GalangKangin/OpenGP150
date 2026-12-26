#!/usr/bin/env python3
"""Synchronizes OpenGP150 version strings, Build ID, and emulator LCD screenshots across docs and manifests.

Usage:
  python3 scripts/sync_docs.py --version 0.5.3-hotfix.5
  python3 scripts/sync_docs.py --version 0.5.3-hotfix.5 --regen-screenshots
  python3 scripts/sync_docs.py --check-consistency
"""

from __future__ import annotations

import argparse
import re
import struct
import subprocess
import sys
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BUILD_ID_FILE = ROOT / "BUILD_ID"
README_FILE = ROOT / "README.md"
DOCS_HTML_FILE = ROOT / "docs" / "index.html"
LINUX_CMAKE_FILE = ROOT / "linux-qt" / "CMakeLists.txt"
LINUX_MAIN_FILE = ROOT / "linux-qt" / "src" / "main.cpp"
ANDROID_GRADLE_FILE = ROOT / "android" / "app" / "build.gradle.kts"
IMAGES_DIR = ROOT / "docs" / "images"
CLI_BIN = ROOT / "target" / "release" / "opengp150"

GUIDE_SCREENS = [
    "home",
    "stomp",
    "params",
    "chain",
    "global",
    "setlist",
    "rhythm",
    "looper",
    "tuner",
    "autotrim",
]


def read_build_id() -> str:
    return BUILD_ID_FILE.read_text(encoding="utf-8").strip()


def read_default_version() -> str:
    text = ANDROID_GRADLE_FILE.read_text(encoding="utf-8")
    m = re.search(r'versionName\s*=\s*propVersionName\?\.takeIf\s*\{\s*it\.isNotBlank\(\)\s*\}\s*\?:\s*"([^"]+)"', text)
    if not m:
        raise RuntimeError(f"Could not extract versionName fallback from {ANDROID_GRADLE_FILE}")
    return m.group(1)


def shields_escape(version: str) -> str:
    return f"v{version.replace('-', '--')}"


def sub_required(pattern: str, repl: str, text: str, label: str, flags: int = 0) -> str:
    new_text, count = re.subn(pattern, repl, text, flags=flags)
    if count == 0:
        raise RuntimeError(f"Pattern not matched for {label}: {pattern}")
    return new_text


def sync_files(version: str, build_id: str) -> None:
    badge = shields_escape(version)

    # README.md
    readme = README_FILE.read_text(encoding="utf-8")
    readme = sub_required(
        r"https://img\.shields\.io/badge/Release-[^-]+(?:--[^-]+)*-orange\.svg",
        f"https://img.shields.io/badge/Release-{badge}-orange.svg",
        readme,
        "README badge",
    )
    readme = sub_required(
        r"\*\*Status:\*\* Release `[^`]+` \(`Build #\d+`\)",
        f"**Status:** Release `{version}` (`Build #{build_id}`)",
        readme,
        "README status",
    )
    readme = re.sub(
        r"OpenGP150-FW-[0-9A-Za-z.\-]+\.bin",
        f"OpenGP150-FW-{version}.bin",
        readme,
    )
    README_FILE.write_text(readme, encoding="utf-8")

    # docs/index.html
    html = DOCS_HTML_FILE.read_text(encoding="utf-8")
    html = sub_required(
        r'"softwareVersion":\s*"v[^"]+"',
        f'"softwareVersion": "v{version}"',
        html,
        "docs/index.html softwareVersion",
    )
    html = sub_required(
        r"Latest release:\s*v[^\s(]+\s*\(Build #\d+\)",
        f"Latest release: v{version} (Build #{build_id})",
        html,
        "docs/index.html hero release badge",
    )
    html = sub_required(
        r"let latestTag = 'v[^']+';",
        f"let latestTag = 'v{version}';",
        html,
        "docs/index.html latestTag",
    )
    html = re.sub(r"Build #\d+", f"Build #{build_id}", html)
    html = re.sub(
        r"OpenGP150-FW-[0-9A-Za-z.\-]+\.bin",
        f"OpenGP150-FW-{version}.bin",
        html,
    )
    html = re.sub(
        r"OpenGP150-Suite-[0-9A-Za-z.\-]+-linux-x64-qt\.tar\.gz",
        f"OpenGP150-Suite-{version}-linux-x64-qt.tar.gz",
        html,
    )
    html = re.sub(
        r"OpenGP150-Suite-[0-9A-Za-z.\-]+-android\.apk",
        f"OpenGP150-Suite-{version}-android.apk",
        html,
    )
    DOCS_HTML_FILE.write_text(html, encoding="utf-8")

    # linux-qt/CMakeLists.txt
    cmake = LINUX_CMAKE_FILE.read_text(encoding="utf-8")
    cmake = sub_required(
        r'set\(OPENGP150_QT_VERSION "[^"]+"',
        f'set(OPENGP150_QT_VERSION "{version}"',
        cmake,
        "linux-qt/CMakeLists.txt OPENGP150_QT_VERSION",
    )
    LINUX_CMAKE_FILE.write_text(cmake, encoding="utf-8")

    # linux-qt/src/main.cpp
    qt_main = LINUX_MAIN_FILE.read_text(encoding="utf-8")
    qt_main = sub_required(
        r'#define OPENGP150_QT_VERSION "[^"]+"',
        f'#define OPENGP150_QT_VERSION "{version}"',
        qt_main,
        "linux-qt/src/main.cpp OPENGP150_QT_VERSION",
    )
    LINUX_MAIN_FILE.write_text(qt_main, encoding="utf-8")

    # android/app/build.gradle.kts
    gradle = ANDROID_GRADLE_FILE.read_text(encoding="utf-8")
    gradle = sub_required(
        r'(versionName\s*=\s*propVersionName\?\.takeIf\s*\{\s*it\.isNotBlank\(\)\s*\}\s*\?:\s*)"[^"]+"',
        rf'\1"{version}"',
        gradle,
        "android/app/build.gradle.kts versionName",
    )
    ANDROID_GRADLE_FILE.write_text(gradle, encoding="utf-8")

    print(f"Synced docs and manifests to v{version} (Build #{build_id}).")


def compress_png(path: Path) -> None:
    """Re-pack PNG IDAT chunks using zlib level 9 so emulator snapshots stay tiny."""
    data = path.read_bytes()
    if data[:8] != b"\x89PNG\r\n\x1a\n":
        return
    pos = 8
    chunks: list[tuple[bytes, bytes]] = []
    idat = bytearray()
    while pos + 8 <= len(data):
        length, kind = struct.unpack(">I4s", data[pos : pos + 8])
        payload = data[pos + 8 : pos + 8 + length]
        pos += 12 + length
        if kind == b"IDAT":
            idat.extend(payload)
        else:
            chunks.append((kind, payload))
    if not idat:
        return
    compressed = zlib.compress(zlib.decompress(bytes(idat)), level=9)
    out = bytearray(b"\x89PNG\r\n\x1a\n")
    for kind, payload in chunks:
        if kind == b"IEND":
            crc = zlib.crc32(b"IDAT" + compressed) & 0xFFFFFFFF
            out.extend(struct.pack(">I4s", len(compressed), b"IDAT"))
            out.extend(compressed)
            out.extend(struct.pack(">I", crc))
        crc = zlib.crc32(kind + payload) & 0xFFFFFFFF
        out.extend(struct.pack(">I4s", len(payload), kind))
        out.extend(payload)
        out.extend(struct.pack(">I", crc))
    path.write_bytes(bytes(out))


def regen_screenshots() -> None:
    if not CLI_BIN.is_file():
        raise RuntimeError(f"CLI binary not found: {CLI_BIN} (build with cargo build --release --bin opengp150)")
    IMAGES_DIR.mkdir(parents=True, exist_ok=True)
    for screen in GUIDE_SCREENS:
        out_path = IMAGES_DIR / f"lcd_{screen}.png"
        subprocess.run(
            [str(CLI_BIN), "--emu-snapshot", screen, str(out_path)],
            check=True,
        )
        compress_png(out_path)
    print(f"Regenerated {len(GUIDE_SCREENS)} emulator LCD screenshots in {IMAGES_DIR}.")


def check_consistency() -> int:
    build_id = read_build_id()
    expected_version = read_default_version()
    expected_badge = shields_escape(expected_version)
    errors: list[str] = []

    readme = README_FILE.read_text(encoding="utf-8")
    if f"Release-{expected_badge}-orange.svg" not in readme:
        errors.append(f"README.md badge does not match {expected_badge}")
    if f"Release `{expected_version}` (`Build #{build_id}`)" not in readme:
        errors.append(f"README.md status line does not match v{expected_version} / Build #{build_id}")
    for m in re.finditer(r"OpenGP150-FW-([0-9A-Za-z.\-]+)\.bin", readme):
        if m.group(1) != expected_version:
            errors.append(f"README.md FW filename mismatch: {m.group(0)} != {expected_version}")

    html = DOCS_HTML_FILE.read_text(encoding="utf-8")
    if f'"softwareVersion": "v{expected_version}"' not in html:
        errors.append(f"docs/index.html softwareVersion does not match v{expected_version}")
    if f"Latest release: v{expected_version} (Build #{build_id})" not in html:
        errors.append(f"docs/index.html hero release badge does not match v{expected_version} / Build #{build_id}")
    if f"let latestTag = 'v{expected_version}';" not in html:
        errors.append(f"docs/index.html latestTag does not match v{expected_version}")
    for m in re.finditer(r"Build #(\d+)", html):
        if m.group(1) != build_id:
            errors.append(f"docs/index.html Build ID mismatch: #{m.group(1)} != #{build_id}")
    for m in re.finditer(r"OpenGP150-FW-([0-9A-Za-z.\-]+)\.bin", html):
        if m.group(1) != expected_version:
            errors.append(f"docs/index.html FW filename mismatch: {m.group(0)} != {expected_version}")

    cmake = LINUX_CMAKE_FILE.read_text(encoding="utf-8")
    if f'set(OPENGP150_QT_VERSION "{expected_version}"' not in cmake:
        errors.append(f"linux-qt/CMakeLists.txt OPENGP150_QT_VERSION does not match {expected_version}")

    qt_main = LINUX_MAIN_FILE.read_text(encoding="utf-8")
    if f'#define OPENGP150_QT_VERSION "{expected_version}"' not in qt_main:
        errors.append(f"linux-qt/src/main.cpp OPENGP150_QT_VERSION does not match {expected_version}")

    if errors:
        print("Documentation/version consistency check FAILED:", file=sys.stderr)
        for err in errors:
            print(f"  - {err}", file=sys.stderr)
        return 1

    print(f"OK: docs and manifests consistent at v{expected_version} (Build #{build_id}).")
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description="Sync OpenGP150 version/Build ID across docs and manifests.")
    parser.add_argument("--version", help="Release version without leading 'v' (default: android build.gradle.kts)")
    parser.add_argument("--regen-screenshots", action="store_true", help="Regenerate all 10 emulator LCD screenshots")
    parser.add_argument("--check-consistency", action="store_true", help="Verify docs and manifests match BUILD_ID/version")
    args = parser.parse_args()

    if args.check_consistency:
        return check_consistency()

    version = (args.version or read_default_version()).lstrip("v").strip()
    build_id = read_build_id()
    sync_files(version, build_id)
    if args.regen_screenshots:
        regen_screenshots()
    return check_consistency()


if __name__ == "__main__":
    raise SystemExit(main())
