"""Stage optional speech workers for a Windows x64 Vie build with CUDA synthesis."""
import argparse
import hashlib
from pathlib import Path
import shutil
import tempfile
from zipfile import ZipFile

WHISPER_SHA = "e81c86c542be6e3d7b7245392d4e1c52ab6e5c61dbe38721754bc0ab59d4d027"
CUBLAS_SHA = "6ab12b1302bef8ac1ff4414edd1c059e57f4833abef9151683fb8f4de25900be"


def unpack(archive, expected, destination, names):
    with archive.open("rb") as data:
        if hashlib.file_digest(data, "sha256").hexdigest() != expected:
            raise ValueError(f"Unexpected SHA-256 for {archive}")
        data.seek(0)
        with ZipFile(data) as bundle:
            for member in bundle.namelist():
                name = Path(member).name
                if name not in names:
                    continue
                with bundle.open(member) as source, (destination / name).open("xb") as out:
                    shutil.copyfileobj(source, out)
                names.remove(name)
    if names:
        raise ValueError(f"Missing files in {archive}: {names}")


def stage(release, whisper, cublas):
    cuda = release / "runtime" / "cuda"
    # The worker loads these at process startup. Do not overwrite synthesis DLLs.
    for name in ("onnxruntime.dll", "onnxruntime_providers_cuda.dll",
                 "onnxruntime_providers_shared.dll", "cudnn64_9.dll"):
        if not (cuda / name).is_file():
            raise FileNotFoundError(cuda / name)
    for name in ("vie-speakers.exe", "sherpa-onnx-c-api.dll"):
        shutil.copyfile(release / name, cuda / name)
    with tempfile.TemporaryDirectory(dir=cuda.parent) as temp:
        folder = Path(temp)
        unpack(whisper, WHISPER_SHA, folder, {
            "whisper-cli.exe", "whisper.dll", "ggml.dll", "ggml-base.dll",
            "ggml-cuda.dll", "cudart64_110.dll", "nvrtc64_112_0.dll",
            "nvrtc-builtins64_118.dll",
            *("ggml-cpu-" + cpu + ".dll" for cpu in (
                "alderlake", "cannonlake", "cascadelake", "haswell", "icelake",
                "sandybridge", "skylakex", "sse42", "x64")),
        })
        unpack(cublas, CUBLAS_SHA, folder, {"cublas64_11.dll", "cublasLt64_11.dll"})
        destination = cuda.parent / "whisper-cuda"
        destination.mkdir(exist_ok=True)
        for item in folder.iterdir():
            item.replace(destination / item.name)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("release", type=Path)
    parser.add_argument("whisper_zip", type=Path)
    parser.add_argument("cublas_wheel", type=Path)
    args = parser.parse_args()
    stage(args.release, args.whisper_zip, args.cublas_wheel)
