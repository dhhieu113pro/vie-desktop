#!/usr/bin/env python3
"""Collect notices for the pinned Windows runtime used by Vie Voices."""

import argparse
import hashlib
from pathlib import Path
import shutil
import tempfile
from urllib.request import urlopen
from zipfile import ZipFile

ORT_URL = ("https://files.pythonhosted.org/packages/45/b2/"
           "793b4051d8dc6acb379ead9b72050f0ffa283ca49a6904add2e218b83e2e/"
           "onnxruntime-1.31.1-cp312-cp312-win_amd64.whl")
ORT_SHA = "ae8a9a351efda685cc59a66226cdefaa37a126c1d66872ca23a2de9425326130"


def collect(core, ort, wheel, output):
    with wheel.open("rb") as file:
        if hashlib.file_digest(file, "sha256").hexdigest() != ORT_SHA:
            raise ValueError("Unexpected ONNX Runtime wheel hash")
        with ZipFile(file) as archive:
            for name in ("onnxruntime.dll", "onnxruntime_providers_shared.dll"):
                with (ort.parent / name).open("rb") as local, archive.open("onnxruntime/capi/" + name) as upstream:
                    if hashlib.file_digest(local, "sha256").digest() != hashlib.file_digest(upstream, "sha256").digest():
                        raise ValueError(f"The staged {name} does not match its notices.")
            onnx = {
                "ONNX-LICENSE.txt": archive.read("onnxruntime/LICENSE"),
                "ONNX-ThirdPartyNotices.txt": archive.read("onnxruntime/ThirdPartyNotices.txt"),
            }
    notices = {
        **onnx, "Vie-NOTICE.md": (core / "NOTICE.md").read_bytes(),
        "Vie-LICENSE.txt": (core / "LICENSE").read_bytes(),
        "SeaG2P-LICENSE.txt": (core / "third_party/sea-g2p/LICENSE").read_bytes(),
        "SoXR-LICENCE.txt": (core / "third_party/soxr-0.1.3-Source/LICENCE").read_bytes(),
    }
    output.mkdir()
    for name, data in notices.items():
        if not data:
            raise ValueError(f"Empty notice: {name}")
        (output / name).write_bytes(data)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--core", type=Path, required=True)
    parser.add_argument("--ort", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--ort-wheel", type=Path, help="Use an existing pinned wheel instead of downloading it")
    args = parser.parse_args()
    if args.ort_wheel:
        collect(args.core, args.ort, args.ort_wheel, args.output)
        return
    with tempfile.TemporaryDirectory() as tmp:
        wheel = Path(tmp) / "onnxruntime.whl"
        with urlopen(ORT_URL, timeout=60) as response, wheel.open("wb") as file:
            shutil.copyfileobj(response, file)
        collect(args.core, args.ort, wheel, args.output)


if __name__ == "__main__":
    main()
