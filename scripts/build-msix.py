#!/usr/bin/env python3
"""Build a Windows x64 MSIX; --stage-only works without the Windows SDK."""

import argparse
import binascii
import os
from pathlib import Path
import re
import shutil
import struct
import subprocess
import tempfile
from xml.sax.saxutils import escape
from zipfile import ZipFile
import zlib

ROOT = Path(__file__).resolve().parents[1]
ASSETS = {"StoreLogo.png": 50, "Square150x150Logo.png": 150, "Square44x44Logo.png": 44}
LICENSES = ("Vie-NOTICE.md", "Vie-LICENSE.txt", "ONNX-LICENSE.txt", "ONNX-ThirdPartyNotices.txt",
            "SeaG2P-LICENSE.txt", "SoXR-LICENCE.txt")
SPEAKER_DLLS = ("sherpa-onnx-c-api.dll", "onnxruntime.dll", "onnxruntime_providers_shared.dll")
RUNTIME_DLLS = ("onnxruntime.dll", "onnxruntime_providers_shared.dll", "sea_g2p_rs.dll")


def manifest(name, publisher, display_name, version):
    if not re.fullmatch(r"[a-zA-Z0-9.-]{3,50}", name):
        raise ValueError("Use the exact Partner Center Package/Identity/Name (3 to 50 characters).")
    if not re.match(r"^(CN|O|OU|E|S|L|C)=", publisher.strip(), re.IGNORECASE):
        raise ValueError("Use the exact Partner Center Publisher distinguished name.")
    if not display_name.strip() or len(display_name) > 256:
        raise ValueError("Use the exact Partner Center PublisherDisplayName.")
    if not re.fullmatch(r"(0|[1-9][0-9]{0,4})(\.(0|[1-9][0-9]{0,4})){3}", version):
        raise ValueError("Version must have four numeric components, e.g. 1.0.0.0.")
    parts = tuple(map(int, version.split(".")))
    if parts[0] == 0 or max(parts) > 65535 or parts[-1] != 0:
        raise ValueError("Use a nonzero major Store version, max 65535 per field, with fourth field 0.")
    template = (ROOT / "packaging/windows/AppxManifest.xml").read_text(encoding="utf-8")
    values = {
        "VIE_PACKAGE_NAME": name, "CN=VIE_PACKAGE_PUBLISHER": publisher,
        "VIE_PUBLISHER_DISPLAY_NAME": display_name, "0.0.0.0": version,
    }
    return re.sub("|".join(map(re.escape, values)),
                  lambda m: escape(values[m[0]], {'"': "&quot;"}), template)


def png_icon(size):
    """A monochrome waveform, sampled at four subpixels per axis."""
    def chunk(kind, data):
        return (struct.pack(">I", len(data)) + kind + data
                + struct.pack(">I", binascii.crc32(kind + data)))

    def fg(x, y):
        for i, height in enumerate((0.20, 0.38, 0.57, 0.38, 0.20)):
            dx = abs(x - (0.24 + i * 0.13))
            dy = max(0, abs(y - 0.5) - height / 2 + 0.034)
            if dx * dx + dy * dy < 0.034 ** 2:
                return True
        return False

    rows = bytearray()
    for y in range(size):
        rows.append(0)
        for x in range(size):
            count = sum(fg((x + (i + .5) / 4) / size, (y + (j + .5) / 4) / size)
                        for i in range(4) for j in range(4))
            rows.extend([23 + (247 - 23) * count // 16] * 3)
    return (b"\x89PNG\r\n\x1a\n"
            + chunk(b"IHDR", struct.pack(">IIBBBBB", size, size, 8, 2, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(rows))
            + chunk(b"IEND", b""))


def require_x64_pe(path, *, dll):
    with path.open("rb") as file:
        dos = file.read(64)
        if len(dos) == 64 and dos[:2] == b"MZ":
            file.seek(struct.unpack_from("<I", dos, 60)[0])
            pe = file.read(24)
            if (len(pe) == 24 and pe[:4] == b"PE\0\0"
                    and struct.unpack_from("<H", pe, 4)[0] == 0x8664
                    and bool(struct.unpack_from("<H", pe, 22)[0] & 0x2000) == dll):
                return
    raise ValueError(f"Expected a Windows x64 {'DLL' if dll else 'EXE'}: {path}")


def stage(args, folder):
    xml = manifest(args.name, args.publisher, args.publisher_display_name, args.version)
    runtime = {
        "onnxruntime.dll": args.ort,
        "onnxruntime_providers_shared.dll": args.ort.with_name("onnxruntime_providers_shared.dll"),
        "sea_g2p_rs.dll": args.sea,
    }
    require_x64_pe(args.exe, dll=False)
    # Windows resolves the diarizer imports before the app configures the
    # separate synthesis runtime in runtime/.
    for name in SPEAKER_DLLS:
        require_x64_pe(args.exe.with_name(name), dll=True)
    for dll in runtime.values():
        require_x64_pe(dll, dll=True)
    for notice in LICENSES:
        path = args.licenses / notice
        if not path.is_file() or not path.stat().st_size:
            raise ValueError(f"Missing third-party notice: {path}")

    folder.mkdir()
    (folder / "AppxManifest.xml").write_text(xml, encoding="utf-8")
    (folder / "Assets").mkdir()
    (folder / "runtime").mkdir()
    (folder / "licenses").mkdir()
    for filename, size in ASSETS.items():
        (folder / "Assets" / filename).write_bytes(png_icon(size))
    shutil.copyfile(args.exe, folder / "vie-desktop.exe")
    for name in SPEAKER_DLLS:
        shutil.copyfile(args.exe.with_name(name), folder / name)
    for filename, path in runtime.items():
        shutil.copyfile(path, folder / "runtime" / filename)
    for filename in LICENSES:
        shutil.copyfile(args.licenses / filename, folder / "licenses" / filename)


def makeappx():
    if hit := shutil.which("makeappx.exe"):
        return hit
    root = Path(os.environ.get("ProgramFiles(x86)", r"C:\Program Files (x86)"))
    tools = (root / "Windows Kits/10/bin").glob("*/x64/makeappx.exe")
    candidates = sorted((p for p in tools if re.fullmatch(r"\d+(\.\d+){3}", p.parent.parent.name)),
                        key=lambda p: tuple(map(int, p.parent.parent.name.split("."))))
    if not candidates:
        raise FileNotFoundError("Install the Windows SDK (MakeAppx.exe).")
    return str(candidates[-1])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--name", required=True, help="Partner Center Package/Identity/Name")
    parser.add_argument("--publisher", required=True, help="Partner Center Package/Identity/Publisher")
    parser.add_argument("--publisher-display-name", required=True)
    parser.add_argument("--version", required=True, help="Increasing four-part version ending in .0")
    parser.add_argument("--exe", type=Path, required=True)
    parser.add_argument("--ort", type=Path, required=True, help="Path to onnxruntime.dll")
    parser.add_argument("--sea", type=Path, required=True, help="Path to sea_g2p_rs.dll")
    parser.add_argument("--licenses", type=Path, required=True, help="Directory of notices")
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--stage-only", action="store_true", help="Output a new folder, not an MSIX")
    args = parser.parse_args()
    try:
        if args.stage_only:
            stage(args, args.output)
            return
        if os.name != "nt" or args.output.suffix.lower() != ".msix":
            raise ValueError("Packing requires Windows and an output filename ending in .msix.")
        if args.output.exists():
            raise FileExistsError(args.output)
        sdk_tool = makeappx()
        args.output.parent.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory(dir=args.output.parent) as tmp:
            folder = Path(tmp) / "stage"
            package = Path(tmp) / "VieVoices.msix"
            stage(args, folder)
            subprocess.run([sdk_tool, "pack", "/d", str(folder), "/p", str(package)], check=True)
            with ZipFile(package) as zip_file:
                required = {"AppxManifest.xml", "AppxBlockMap.xml", "[Content_Types].xml",
                            "vie-desktop.exe", *("runtime/" + name for name in RUNTIME_DLLS),
                            *("Assets/" + name for name in ASSETS),
                            *("licenses/" + name for name in LICENSES)}
                if not required.issubset(zip_file.namelist()) or zip_file.testzip():
                    raise ValueError("The MSIX is missing files or failed ZIP integrity validation.")
            package.rename(args.output)
        print(args.output)
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        parser.exit(1, f"MSIX error: {error}\n")


if __name__ == "__main__":
    main()
