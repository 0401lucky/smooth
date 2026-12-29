"""Check the exact Windows binary before it is trusted as a build or release asset."""
import json
import os
from pathlib import Path
import re
import shutil
import struct
import subprocess
import sys


def standalone(exe, arch):
    metadata = json.loads(subprocess.check_output([
        "cargo", "metadata", "--locked", "--no-deps", "--format-version", "1",
    ]))
    version = next(p["version"] for p in metadata["packages"] if p["name"] == "smooth-shell")
    data = exe.read_bytes()
    machine = {"x64": 0x8664, "arm64": 0xaa64}[arch]
    pe = struct.unpack_from("<I", data, 0x3c)[0]
    if (data[:2] != b"MZ" or data[pe:pe + 4] != b"PE\0\0"
            or struct.unpack_from("<H", data, pe + 4)[0] != machine
            or struct.unpack_from("<H", data, pe + 24)[0] != 0x20b
            or struct.unpack_from("<H", data, pe + 24 + 68)[0] != 2):
        raise ValueError(f"Expected a Windows GUI {arch} PE32+ executable")

    # LLVM reports both ordinary and delay-load imports. Windows includes the Universal
    # CRT, but installing a Visual C++ redistributable should never be necessary.
    reader = shutil.which("llvm-readobj") or str(Path(os.environ["ProgramFiles"]) / "LLVM/bin/llvm-readobj.exe")
    report = subprocess.check_output([reader, "--coff-imports", str(exe)], text=True, encoding="utf-8", timeout=30)
    dlls = {m.lower() for m in re.findall(r"^\s*Name:\s*(\S+\.dll)\s*$", report, re.MULTILINE | re.IGNORECASE)}
    if "kernel32.dll" not in dlls:
        raise ValueError("Could not verify the PE's DLL imports")
    redist = sorted(d for d in dlls if re.match(r"^(vcruntime|msvcp|msvcr[0-9]|concrt|vccorlib|vcamp|vcomp|mfc[0-9]|atl[0-9])", d))
    if redist:
        raise ValueError(f"Unexpected VC redistributable dependencies: {redist}")
    # Smooth is a GUI subsystem executable. Wait for completion and read the pipe,
    # rather than assuming a successful launch from PowerShell's immediate return.
    result = subprocess.run([str(exe), "--version"], capture_output=True, text=True, check=True, timeout=30)
    if result.stdout.strip() != f"Smooth {version}":
        raise ValueError(f"Unexpected version output: {result.stdout!r}")
    print(f"Windows {arch} standalone Smooth {version}: checked {len(dlls)} imports, no VC redistributable dependencies")
    return version, data


if __name__ == "__main__":
    standalone(Path(sys.argv[2]).resolve(strict=True), sys.argv[1])
