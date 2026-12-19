# USB External DSP Host

The GP-150 can insert a host DSP graph between pedal effects and browse the host's `.nam` files from the same **USB FX Loop** block.
The [Linux reference bridge](../scripts/opengp150_ext_host.py) controls a local JACK graph running `mod-host` and
[Neural Amp Modeler LV2](https://github.com/mikeoliphant/neural-amp-modeler-lv2). Other hosts can implement the same USB-MIDI
interface without using either of those tools. USB-MIDI is optional for the audio loop.

## Linux / Raspberry Pi setup

1. Select **Global → USB Mode → FX Loop** on the GP-150. Put a **USB FX Loop** block after pre-effects and before the pedal's cab and
   post-effects. Disable the pedal's amp model if the host will replace it.
2. Connect the GP-150 as a High-Speed USB Audio and MIDI device. Run a JACK server, or a JACK-compatible graph manager, at **48 kHz**
   with the GP-150 as the capture and playback device. Start with low pedal output volume. Install `mod-host` and the NAM LV2 build
   for your host architecture. Use a plugin build that supports the exact `.nam` formats you intend to run.
3. Start `mod-host` with both the command and feedback ports. Some builds of `mod-host` listen on all network
   interfaces; restrict the ports to localhost with your host firewall before starting it. The bridge connects only via localhost
   and is intended to be the sole command client of this `mod-host` instance.

   ```sh
   mod-host -n -p 5555 -f 5556
   ```

4. On the host, from the OpenGP150 checkout (Python 3.9 or newer):

   ```sh
   python3 -m venv .venv
   .venv/bin/python -m pip install -r scripts/requirements-ext-host.txt
   .venv/bin/python scripts/opengp150_ext_host.py --list-ports
   .venv/bin/python scripts/opengp150_ext_host.py --models "$HOME/nam" --create-mono system
   ```

   `--create-mono system` adds a NAM LV2 instance, sends `system:capture_1` into it, and duplicates its mono output to
   `system:playback_1` and `system:playback_2`. Replace `system` with the GP-150 JACK client name if different. For an existing
   graph, omit `--create-mono` and use `--instance` for the NAM plugin instance already loaded in `mod-host`. Restart `mod-host`
   before re-running `--create-mono`, or reuse its existing instance instead. Set `--midi-in` and `--midi-out` to the exact names
   or unique substrings if the default `GP-150` does not match.
5. On the pedal, select the USB FX Loop block and press **PARA** to open its page. Turn **PARA** to focus the Model row or a
   parameter row; turn **K1** to browse the model list or change the focused parameter. Press **PARA** with Model focused to load the
   selection. **PARA** skips unavailable controls. If the focused control disappears, focus returns to Model.
   The **Active** line reflects the plugin's reported model, not just the requested name. A model change does not alter
   the GP-150 preset. The model list is scanned at bridge startup; restart the bridge to refresh it.

The default bridge exposes the plugin's **Gain** and **Master**. A NAM capture does not necessarily expose tone controls. To control
an EQ or other effects already in `mod-host`, supply up to five `--control LABEL:INSTANCE:PORT:MIN:MAX` mappings. Supplying any
mapping replaces the default set. For example, `--control Gain:0:input_level:-20:20` maps that port onto a 0–100% range.
Gain and Master are gain stages around the model, not controls baked into the capture. The bridge reports JACK DSP load when
`mod-host` exposes it.

### Recording and latency

The descriptors are unchanged: **6 capture and 4 playback channels** at High Speed. The host processes captures **1–2** and returns
on playback **1–2**, leaves dry DI on captures **3–4**, and may record wet guitar on captures **5–6**. Never connect capture 5–6 to
playback 1–2. Disable monitoring on the wet recording tracks. A second computer cannot simultaneously be the pedal's USB host;
record on the DSP host or send the wet track from that host to a separate recorder.

Initialize with pass-through or a lightweight model at low output volume. Measure analog-in to analog-out latency and check for
host xruns and pedal underruns before relying on a given block size or running Standard/A2-Full on stage. USB audio health and bridge
connection are displayed separately: closing the bridge does not mute a valid audio return, and valid silence does not count
as a drop. Stop the host route before exiting FX Loop mode on the pedal.

## USB MIDI wire interface (version 1)

Each message is one MIDI 1.0 SysEx frame. `F0 7D 4F 47 48 01` is the prefix (including the non-commercial `7D` ID and `OGH`),
followed by `[opcode, seq-low, seq-high, payload..., F7]`. All interior bytes are 7-bit. Integers marked `u14` or `u28` use
two or four little-endian 7-bit digits. The pedal initiates traffic, the host echoes the sequence and sets `0x40` on the opcode.
Keep one request in flight. Unknown versions, commands, malformed replies, and mismatched sequence numbers are ignored.

| Opcode | Request | Reply payload |
| --- | --- | --- |
| `01` Status | Empty | 67-byte status record (see below) |
| `02` Entry | Zero-based catalog index `u14` | Echoed index `u14`, stable nonzero model ID `u28`, model name (20 ASCII bytes) |
| `03` Load | Model ID `u28` | `0` confirmed, `1` rejected or missing, `2` unconfirmed |
| `04` Set | Zero-based control index and percentage (`0..100`) | `0` accepted, `1` rejected |

Status fields, in order: model count (`u14`), DSP load (1 byte, `127` unavailable), catalog revision (`u28`), active name
(20 ASCII bytes), then five control records (7 ASCII label bytes and 1 percentage byte each).

Pad labels with ASCII spaces; an empty active name indicates no model. A control value of `127` hides that control. The host
can send actual parameter values in Status after any local or remote edit; the pedal requests Status following Load or Set.
Catalog revisions must change if entry indices, IDs, or display names change. The bridge assigns IDs from relative library file paths;
a rename deliberately changes the ID. The pedal polls Status every 500 ms when idle in FX Loop mode and considers a lost Status/Entry
reply stale after 1 second. A Load can take up to 7 seconds and is not automatically repeated. No messages are generated from the
audio interrupt. Existing USB MIDI PC/CC, regular editor SysEx, BLE MIDI, and update traffic do not use this namespace.
