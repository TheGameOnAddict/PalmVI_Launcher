"""Check the built launcher's dependency list and reject embedded player settings."""
import argparse
import json
from pathlib import Path
import re
import struct
import sys
import zlib


ROOT = Path(__file__).resolve().parents[1]
# Review new embedded resources here. Cargo includes include_bytes! inputs in
# the binary's .d file, including inputs outside the usual assets directory.
ASSETS = set("""
LICENSE NOTICE
tools/camera-action/camera_action.cpp tools/seat-probe/seat_probe.cpp
tools/camera-action/camera_channel.hpp tools/camera-action/look_actions.hpp tools/camera-action/direct_view.cpp
tools/camera-action/world_rotation.hpp
tools/camera-action/mouse_smoothing.hpp
data/palmvi_native_look.rs data/palmvi_native_look_callhook.rs
fonts/BigShouldersDisplay-ExtraBold.ttf fonts/JosefinSans-Bold.ttf
fonts/JosefinSans-SemiBold.ttf fonts/OFL-BigShouldersDisplay.txt fonts/OFL-JosefinSans.txt
data/agility.c data/palmvi.rc data/palmvi.ico data/hardware-comparison.json
data/arcade.jpg data/bridge.jpg data/hotel.jpg data/marina.jpg
data/palmvi-mark.png data/palmvi.png data/repo-placeholder.png data/controller-pearl.png
data/scheme-hints.png data/scheme-hud.png data/scheme-key-masks.png
data/palmvi_f1.atlas data/palmvi_key_shapes.bin data/palmvi_key_shapes_condensed.bin
data/palmvi_key_shapes_condensed_bold.bin data/palmvi_key_shapes_josefin.bin
""".split())


def check_asset(path):
    # The launcher has no embedded executables or container archives. Detect a
    # game package accidentally renamed to an already approved resource name.
    with path.open("rb") as asset:
        header = asset.read(16)
    if header.startswith((b"MZ", b"PK\x03\x04", b"7z\xbc\xaf\x27\x1c", b"Rar!", b"\x1f\x8b\x08",
                          b"RPF7", b"RPF8", b"7FPR", b"8FPR", b"ASAV", b"XEX2")):
        raise ValueError(f"executable, archive or save header in approved asset: {path.name}")


def check_dependencies(depfile):
    _, sep, inputs = depfile.read_text(encoding="utf-8").partition(": ")
    if not sep or not inputs.strip():
        raise ValueError("Cargo dependency list is missing or empty")
    target = depfile.resolve().parent
    for token in re.findall(r"(?:\\ |[^\s])+", inputs.replace("\\\n", " ")):
        path = Path(token.replace("\\ ", " ")).resolve()
        if path.name == "agility.obj" and path.parent.name == "out" and path.is_relative_to(target / "build"):
            continue  # build.rs compiles our data/agility.c with the MSVC toolchain.
        if path.is_relative_to(ROOT):
            rel = path.relative_to(ROOT)
            if rel.as_posix() in ASSETS:
                check_asset(path)
                continue
            if rel.as_posix() == "build.rs":
                continue
            if rel.suffix == ".rs" and rel.parts[0] in {"src", "data"}:
                continue
        raise ValueError(f"unreviewed release input: {path}")


SNAPSHOT_START = re.compile(rb'\{\s*"(?:manifest|blobs)"\s*:\s*\[\s*\[?\s*\d')


def contains_snapshot(payload):
    for match in SNAPSHOT_START.finditer(payload):
        try:
            # raw_decode lets us check a JSON document embedded in a binary.
            text = payload[match.start():match.start() + 4_194_304].decode("latin1")
            value, _ = json.JSONDecoder().raw_decode(text)
        except (ValueError, RecursionError):
            continue
        if isinstance(value.get("manifest"), list) and isinstance(value.get("blobs"), list):
            return True
    # A raw version-2 player-settings blob has a 368-byte header and JSON body.
    for match in re.finditer(b"ASAV\x02\x00\x00\x00", payload):
        offset = match.start()
        if offset + 368 < len(payload):
            start, _, length = struct.unpack_from("<III", payload, offset + 20)
            if start == 368 and start < length <= len(payload) - offset and payload[offset + start] == ord("{"):
                return True
    return False


def check_binary(binary):
    content = binary.read_bytes()
    if contains_snapshot(content):
        raise ValueError(f"embedded local preference snapshot in {binary.name}")
    # Rust may embed a gzip member amid unrelated bytes in the PE sections.
    for match in re.finditer(b"\x1f\x8b\x08", content):
        try:
            member = zlib.decompressobj(31).decompress(memoryview(content)[match.start():], 4_194_304)
        except zlib.error:
            continue
        if contains_snapshot(member):
            raise ValueError(f"compressed local preference snapshot in {binary.name}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--dependencies", type=Path, help="Cargo's companion .d file")
    args = parser.parse_args()
    try:
        check_binary(args.binary)
        if args.dependencies:
            check_dependencies(args.dependencies)
    except (OSError, ValueError) as error:
        sys.exit(str(error))
    print("Release inputs passed the PalmVI content check.")
