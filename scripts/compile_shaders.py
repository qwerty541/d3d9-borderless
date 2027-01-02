#!/usr/bin/env python3
"""Compiles the shaders in ``src/shaders/fsr.hlsl``.

They are small programs for the graphics card. Their compiler, ``fxc.exe``, comes with the Windows SDK,
and not everybody who builds the DLL has that. So the compiled files are in the repository, next to
their source. Run this script on Windows after every change of the source.

Usage:

    python scripts/compile_shaders.py [--check]

``--check`` changes nothing. It fails if the files are not what the compiler makes of the source, and
prints those that are wrong. This is what CI does, so nobody has to trust a file that cannot be read. It
also helps if you have no Windows: what it prints can be turned into the files.
"""

import base64
import glob
import os
import subprocess
import sys
import tempfile

FOLDER = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "src", "shaders")
SOURCE = os.path.join(FOLDER, "fsr.hlsl")
SHADERS = {"corner": "vs_3_0", "enlarge": "ps_3_0", "sharpen": "ps_3_0"}

COMMENT, END = 0xFFFE, 0xFFFF


def compiler():
    """The newest one that is there."""
    kits = os.path.join(os.environ.get("ProgramFiles(x86)", r"C:\Program Files (x86)"),
                        "Windows Kits", "10", "bin", "*", "x86", "fxc.exe")
    found = sorted(glob.glob(kits))
    if not found:
        sys.exit("there is no fxc.exe here: install the Windows SDK")
    return found[-1]


def without_comments(code):
    """The compiler adds its version and a list of the constants, which nobody needs. A shader is made of
    words of four bytes. Each instruction tells how many words belong to it."""
    words = [code[at:at + 4] for at in range(0, len(code), 4)]
    kept, at = words[:1], 1
    while True:
        token = int.from_bytes(words[at], "little")
        kind = token & 0xFFFF
        if kind == END:
            return b"".join(kept + words[at:at + 1])
        length = token >> 16 if kind == COMMENT else token >> 24 & 0xF
        if kind != COMMENT:
            kept += words[at:at + 1 + length]
        at += 1 + length


def compile_shader(name, profile):
    with tempfile.TemporaryDirectory() as folder:
        result = os.path.join(folder, name)
        command = [compiler(), "/nologo", "/WX", "/O3", "/T", profile, "/E", name, "/Fo", result, SOURCE]
        done = subprocess.run(command, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
        if done.returncode:
            sys.exit(f"{name} does not compile:\n{done.stdout}")
        with open(result, "rb") as file:
            return without_comments(file.read())


def main():
    only_check = sys.argv[1:] == ["--check"]
    if sys.argv[1:] and not only_check:
        sys.exit(__doc__)
    wrong = 0
    for name, profile in SHADERS.items():
        path = os.path.join(FOLDER, name + ".cso")
        new = compile_shader(name, profile)
        old = b""
        if os.path.exists(path):
            with open(path, "rb") as file:
                old = file.read()
        if new == old:
            print(f"OK   {name}.cso, {len(new)} bytes")
        elif only_check:
            wrong += 1
            print(f"FAIL {name}.cso is not made from fsr.hlsl. This is how it should be, in base64:")
            print(base64.b64encode(new).decode())
        else:
            with open(path, "wb") as file:
                file.write(new)
            print(f"NEW  {name}.cso, {len(new)} bytes")
    sys.exit(1 if wrong else 0)


if __name__ == "__main__":
    main()
