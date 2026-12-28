OpenGP150 Suite for Windows (x64)
====================================

Overview
--------
This package contains the GPLv3 open-source desktop suite and CLI tools for the
GP-150 multi-effects processor:

- gp150-suite.exe       -- Desktop GUI controller (DirectX 12 + OpenGL fallback, DPI-aware)
- opengp150.exe         -- Command-line tool for PowerShell / Command Prompt
- Run-With-Debug-Log.bat -- Launches Suite with diagnostic logging printed to console
- LICENSE               -- GNU General Public License v3.0
- Citrus_Roar120_Whitebox.amp -- Example schematic Whitebox amp netlist

Troubleshooting & Logs
----------------------
If gp150-suite.exe fails to open or crashes on a specific GPU/driver:
1. Check %LOCALAPPDATA%\OpenGP150\suite.log (or double-click Run-With-Debug-Log.bat).
2. The Windows build defaults to DirectX 12 (wgpu) and automatically falls back
   to OpenGL (glow) if needed. You can force a backend with:
     set OPENGP150_RENDERER=wgpu   (or glow)
3. All dependencies are statically linked — only standard Windows inbox DLLs are used.

Plug-and-Play Drivers (No Zadig / No WinUSB / No libusb-1.0.dll Required)
-------------------------------------------------------------------------
The OpenGP150 firmware exposes class-compliant USB endpoints that work
out-of-the-box on Windows 10 and Windows 11 using inbox Microsoft drivers:

1. USB-MIDI 1.0 (`midir` -> Windows Multimedia `winmm.dll`) for patch control,
   rig editing, IR/NAM uploads, Stomp Deck, MIDI Learn, and firmware updates.
2. USB Audio Class 2.0 (`usbaudio2.sys`) for 6-in / 2-out 48 kHz studio audio.

Do NOT replace the device driver with WinUSB/Zadig when using gp150-suite.exe
or opengp150.exe over USB-MIDI.

MIDI Client Note on Windows
---------------------------
Windows WinMM USB-MIDI drivers often allow only one application at a time to
open the GP-150 MIDI IN/OUT port. Close any DAW (Reaper, Ableton Live, Cubase,
FL Studio, etc.) holding the "GP-150" MIDI port before launching
`gp150-suite.exe` or running `opengp150.exe` CLI commands.

Quick CLI Usage (PowerShell / CMD)
----------------------------------
  .\opengp150.exe --ports
  .\opengp150.exe --probe 1
  .\opengp150.exe --audio-diag
  .\opengp150.exe --verify-fw OpenGP150-FW-<ver>.bin
  .\opengp150.exe --flash-fw OpenGP150-FW-<ver>.bin

Note: Low-level NXP ROM SDP sector-0 brick recovery (`--recover-fcb`) currently
requires macOS IOKit. Normal `--flash-fw` firmware updates over Mode 2 USB-MIDI
work directly on Windows 10/11.

Disclaimer: OpenGP150 is an independent open-source project and is not affiliated
with, endorsed by, or associated with Valeton or any third-party hardware,
amplifier, or effects brand.
