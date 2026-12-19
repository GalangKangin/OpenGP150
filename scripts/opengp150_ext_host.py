#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-only
"""External DSP host for OpenGP150. Run with --help; see docs/EXTERNAL_HOST.md."""

import argparse
from contextlib import ExitStack
from dataclasses import dataclass
import logging
import math
from pathlib import Path
import re
import socket
import time
import unicodedata
import zlib

HEADER = b"\x7dOGH\x01"  # mido adds F0/F7
STATUS, ENTRY, LOAD, SET = range(1, 5)
NAME_LEN, LABEL_LEN, CONTROL_COUNT = 20, 7, 5
UNAVAILABLE = 127
MAX_MODELS = 16383
NAM_URI = "http://github.com/mikeoliphant/neural-amp-modeler-lv2"
LOG = logging.getLogger("opengp150-ext-host")


def fixed_label(label, size):
    normalized = unicodedata.normalize("NFKD", label).encode("ascii", "ignore")
    return bytes(c if 32 <= c <= 126 else 32 for c in normalized[:size]).ljust(size, b" ")


def pack7(value, width):
    return bytes((value >> (i * 7)) & 127 for i in range(width))


def unpack7(data):
    return sum(value << (i * 7) for i, value in enumerate(data))


def quote_arg(value):
    value = str(value)
    if '"' in value or "\\" in value or any(ord(char) < 32 for char in value):
        raise ValueError(f"mod-host cannot safely quote {value!r}")
    return f'"{value}"'


@dataclass(frozen=True)
class Model:
    id: int
    title: str
    path: Path


def scan_models(root):
    if not root.is_dir():
        raise ValueError(f"model library is not a directory: {root}")
    paths = sorted(
        (p for p in root.rglob("*") if p.is_file() and p.suffix.lower() == ".nam"),
        key=lambda p: (str(p.relative_to(root)).casefold(), str(p.relative_to(root))),
    )
    if len(paths) > MAX_MODELS:
        raise ValueError(f"model library exceeds the protocol limit of {MAX_MODELS}")
    models, ids = [], set()
    for path in paths:
        absolute = path.resolve()
        if not absolute.is_relative_to(root):
            LOG.warning("Skipping a model outside the library: %s", path)
            continue
        try:
            quote_arg(absolute)
        except ValueError as exc:
            LOG.warning("%s", exc)
            continue
        name = path.relative_to(root).as_posix()
        model_id = (zlib.crc32(name.encode("utf-8")) & 0x0FFFFFFF) or 1
        if model_id in ids:
            raise ValueError(f"model ID collision in library; rename {name!r}")
        ids.add(model_id)
        models.append(Model(model_id, path.stem, absolute))
    return models


@dataclass(frozen=True)
class Control:
    label: str
    instance: int
    port: str
    minimum: float
    maximum: float

    def from_percent(self, percent):
        return self.minimum + (self.maximum - self.minimum) * (percent / 100)

    def to_percent(self, value):
        return min(100, max(0, round((value - self.minimum) * 100 / (self.maximum - self.minimum))))


def parse_control(text):
    try:
        label, instance, port, minimum, maximum = text.split(":")
        instance, minimum, maximum = int(instance), float(minimum), float(maximum)
        if not label.strip() or not 0 <= instance <= 9990 or not re.fullmatch(r"[a-zA-Z_]\w*", port, re.ASCII):
            raise ValueError
        if not math.isfinite(minimum) or not math.isfinite(maximum - minimum) or not minimum < maximum:
            raise ValueError
    except ValueError as exc:
        raise argparse.ArgumentTypeError("expected LABEL:INSTANCE:PORT:MIN:MAX with a finite increasing range") from exc
    return Control(label, instance, port, minimum, maximum)


class ModHostError(RuntimeError):
    pass


class FramedSocket:
    def __init__(self, sock):
        self.sock, self.pending = sock, bytearray()

    def read(self):
        while b"\0" not in self.pending:
            chunk = self.sock.recv(4096)
            if not chunk:
                raise ConnectionError("mod-host closed the socket")
            self.pending.extend(chunk)
            if len(self.pending) > 32768:
                raise ModHostError("mod-host returned an oversized message")
        message, _, self.pending = self.pending.partition(b"\0")
        return message.decode("utf-8", "replace")


class ModHost:
    """Translate model and control requests to an already-running, local JACK/LV2 graph."""

    def __init__(self, commands, feedback, instance, plugin_uri):
        self.commands, self.feedback = FramedSocket(commands), FramedSocket(feedback)
        self.instance = instance
        self.property = plugin_uri + "#model"
        self.feedback_prefix = f"patch_set {instance} {self.property} p "
        self.active_path = None

    def command(self, text):
        self.commands.sock.sendall(text.encode("utf-8") + b"\0")
        reply = self.commands.read().split(maxsplit=2)
        if len(reply) < 2 or reply[0] != "resp" or not re.fullmatch(r"-?\d+", reply[1]) or int(reply[1]) < 0:
            raise ModHostError(f"{text.split()[0]} rejected by mod-host: {' '.join(reply)}")
        return reply[2] if len(reply) == 3 else None

    def read_model_path(self):
        # Drain the feedback queue before granting another batch.
        for _ in range(64):
            try:
                message = self.feedback.read()
            except socket.timeout:
                break
            if message.startswith(self.feedback_prefix):
                path = message[len(self.feedback_prefix):]
                self.active_path = Path(path) if path else None
        self.command("output_data_ready")
        return self.active_path

    def load(self, path):
        self.read_model_path()
        self.command(f"patch_set {self.instance} {quote_arg(self.property)} {quote_arg(path)}")
        deadline = time.monotonic() + 5.0
        while time.monotonic() < deadline:
            self.command(f"patch_get {self.instance} {quote_arg(self.property)}")
            if self.read_model_path() == path:
                return True
            time.sleep(0.05)
        return False

    def model_path(self):
        self.command(f"patch_get {self.instance} {quote_arg(self.property)}")
        return self.read_model_path()

    def dsp_load(self):
        try:
            response = self.command("cpu_load")
            value = float(response) if response is not None else -1
        except (ModHostError, ValueError):
            return None
        return min(100, round(value)) if math.isfinite(value) and value >= 0 else None

    def get(self, control):
        value = self.command(f"param_get {control.instance} {control.port}")
        if value is None:
            raise ModHostError(f"missing readback for {control.port}")
        try:
            value = float(value)
        except ValueError as exc:
            raise ModHostError(f"invalid readback for {control.port}") from exc
        if not math.isfinite(value):
            raise ModHostError(f"non-finite readback for {control.port}")
        return control.to_percent(value)

    def set(self, control, percent):
        value = control.from_percent(percent)
        self.command(f"param_set {control.instance} {control.port} {value:.9g}")


class Bridge:
    def __init__(self, models, controls, backend):
        self.models, self.controls, self.backend = models, controls, backend
        self.by_id = {model.id: model for model in models}
        self.by_path = {model.path: model.title for model in models}
        self.catalog = zlib.crc32(b"".join(pack7(model.id, 4) for model in models)) & 0x0FFFFFFF

    def reply(self, frame):
        if len(frame) < 8 or frame[:5] != HEADER or any(value > 127 for value in frame):
            return None
        command = frame[5]
        body = frame[8:]
        if command == STATUS and not body:
            active = self.backend.model_path()
            title = self.by_path.get(active, active.stem if active else "")
            load = self.backend.dsp_load()
            data = (
                pack7(len(self.models), 2)
                + bytes([UNAVAILABLE if load is None else load])
                + pack7(self.catalog, 4)
                + fixed_label(title, NAME_LEN)
            )
            for control in self.controls:
                try:
                    value = self.backend.get(control)
                except ModHostError as exc:
                    LOG.warning("%s", exc)
                    value = UNAVAILABLE
                data += fixed_label(control.label, LABEL_LEN) + bytes([value])
            data += (b" " * LABEL_LEN + bytes([UNAVAILABLE])) * (CONTROL_COUNT - len(self.controls))
        elif command == ENTRY and len(body) == 2:
            index = unpack7(body)
            if index >= len(self.models):
                return None
            model = self.models[index]
            data = body + pack7(model.id, 4) + fixed_label(model.title, NAME_LEN)
        elif command == LOAD and len(body) == 4:
            model = self.by_id.get(unpack7(body))
            code = 1
            if model is not None and model.path.is_file():
                try:
                    code = 0 if self.backend.load(model.path) else 2
                except ModHostError as exc:
                    LOG.error("%s", exc)
                if code == 2:
                    LOG.warning("Plugin did not confirm loading %s", model.path)
            data = bytes([code])
        elif command == SET and len(body) == 2:
            index, percent = body
            code = 1
            if index < len(self.controls) and percent <= 100:
                try:
                    self.backend.set(self.controls[index], percent)
                    code = 0
                except ModHostError as exc:
                    LOG.error("%s", exc)
            data = bytes([code])
        else:
            return None
        return HEADER + bytes([command | 0x40]) + frame[6:8] + data


def pick_port(ports, target):
    if target in ports:
        return target
    matches = [
        port for port in ports
        if re.sub(r"\W+", "", target.casefold()) in re.sub(r"\W+", "", port.casefold())
    ]
    return matches[0] if len(matches) == 1 else None


def run_midi(mido, bridge, input_hint, output_hint):
    while True:
        rx_name = pick_port(mido.get_input_names(), input_hint)
        tx_name = pick_port(mido.get_output_names(), output_hint)
        if rx_name is None or tx_name is None:
            LOG.info("Waiting for one matching GP-150 MIDI input and output")
            time.sleep(2)
            continue
        try:
            with mido.open_input(rx_name) as rx, mido.open_output(tx_name) as tx:
                LOG.info("Connected to %s / %s", rx_name, tx_name)
                check_at = time.monotonic()
                while True:
                    message = rx.poll()
                    if message is not None and message.type == "sysex":
                        reply = bridge.reply(bytes(message.data))
                        if reply is not None:
                            tx.send(mido.Message("sysex", data=reply))
                    elif message is None:
                        time.sleep(0.005)
                    if time.monotonic() >= check_at:
                        if rx_name not in mido.get_input_names() or tx_name not in mido.get_output_names():
                            break
                        check_at = time.monotonic() + 1
        except (RuntimeError, OSError) as exc:
            if isinstance(exc, (ModHostError, ConnectionError, TimeoutError, socket.timeout)):
                raise
            LOG.warning("MIDI disconnected: %s", exc)
            time.sleep(1)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--models", type=Path, help="directory containing local .nam models")
    parser.add_argument("--list-ports", action="store_true", help="list available USB MIDI endpoints and exit")
    parser.add_argument("--midi-in", default="GP-150", help="exact port name or unique substring")
    parser.add_argument("--midi-out", default="GP-150", help="exact port name or unique substring")
    parser.add_argument("--command-port", type=int, default=5555, help="local mod-host command port")
    parser.add_argument("--feedback-port", type=int, default=5556, help="local mod-host feedback port")
    parser.add_argument("--instance", type=int, default=0, help="mod-host NAM instance")
    parser.add_argument("--plugin-uri", default=NAM_URI, help="configured NAM LV2 plugin URI")
    parser.add_argument("--create-mono", metavar="JACK_CLIENT", help="add the plugin and route capture_1 to playback_1/2")
    parser.add_argument("--control", action="append", type=parse_control, help="LABEL:INSTANCE:PORT:MIN:MAX (up to five)")
    args = parser.parse_args()
    if not args.list_ports and (args.models is None or not 0 <= args.instance <= 9990):
        parser.error("--models is required, and --instance must be between 0 and 9990")
    if args.control and len(args.control) > CONTROL_COUNT:
        parser.error("at most five --control mappings are supported")
    logging.basicConfig(level=logging.INFO, format="%(levelname)s: %(message)s")
    try:
        import mido
    except ImportError:
        parser.exit(1, "Install the requirements: python3 -m pip install -r scripts/requirements-ext-host.txt\n")
    mido.set_backend("mido.backends.rtmidi")
    if args.list_ports:
        for heading, names in (("Input", mido.get_input_names()), ("Output", mido.get_output_names())):
            for name in names:
                print(f"{heading}: {name}")
        return
    try:
        models = scan_models(args.models.resolve())
        controls = args.control or [
            Control("Gain", args.instance, "input_level", -20, 20),
            Control("Master", args.instance, "output_level", -20, 20),
        ]
        with ExitStack() as stack:
            commands = stack.enter_context(socket.create_connection(("127.0.0.1", args.command_port), timeout=0.5))
            feedback = stack.enter_context(socket.create_connection(("127.0.0.1", args.feedback_port), timeout=0.5))
            feedback.settimeout(0.05)
            backend = ModHost(commands, feedback, args.instance, args.plugin_uri)
            if args.create_mono:
                backend.command(f"add {quote_arg(args.plugin_uri)} {args.instance}")
                client = args.create_mono
                effect = f"effect_{args.instance}"
                backend.command(f"connect {quote_arg(client + ':capture_1')} {quote_arg(effect + ':input')}")
                for channel in (1, 2):
                    backend.command(f"connect {quote_arg(effect + ':output')} {quote_arg(f'{client}:playback_{channel}')}")
            LOG.info("Serving %d models", len(models))
            run_midi(mido, Bridge(models, controls, backend), args.midi_in, args.midi_out)
    except (OSError, ValueError, RuntimeError) as exc:
        parser.exit(1, f"{exc}\n")
    except KeyboardInterrupt:
        pass


if __name__ == "__main__":
    main()
