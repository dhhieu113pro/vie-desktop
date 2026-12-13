#!/usr/bin/env python3
"""Exercise the MSIX staging CLI without requiring a Windows SDK."""

import importlib.util
from pathlib import Path
import struct
import subprocess
import sys
import tempfile
import unittest
import xml.etree.ElementTree as ET

SCRIPT = Path(__file__).with_name("build-msix.py")
SPEC = importlib.util.spec_from_file_location("build_msix", SCRIPT)
msix = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(msix)
FOUNDATION = "http://schemas.microsoft.com/appx/manifest/foundation/windows10"
UAP = "http://schemas.microsoft.com/appx/manifest/uap/windows10"
RESTRICTED = FOUNDATION + "/restrictedcapabilities"


def fixture_pe(path, machine=0x8664, dll=True):
    data = bytearray(88)
    data[:2] = b"MZ"
    struct.pack_into("<I", data, 60, 64)
    data[64:68] = b"PE\0\0"
    struct.pack_into("<H", data, 68, machine)
    struct.pack_into("<H", data, 86, 0x2000 if dll else 0)
    path.write_bytes(data)


class Staging(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.path = Path(self.tmp.name)
        for name in msix.RUNTIME_DLLS + msix.SPEAKER_DLLS:
            fixture_pe(self.path / name)
        fixture_pe(self.path / "release.exe", dll=False)
        self.notices = self.path / "notice-inputs"
        self.notices.mkdir()
        for name in msix.LICENSES:
            (self.notices / name).write_text("test only", encoding="utf-8")
        self.output = self.path / "stage"
        self.command = [
            sys.executable, str(SCRIPT), "--stage-only",
            "--name", "90000Example.VieVoices", "--publisher", "CN=Test & Co, O=Example",
            "--publisher-display-name", 'Test "Studio" & Co', "--version", "1.2.3.0",
            "--exe", str(self.path / "release.exe"), "--ort", str(self.path / "onnxruntime.dll"),
            "--sea", str(self.path / "sea_g2p_rs.dll"), "--licenses", str(self.notices),
            "--output", str(self.output),
        ]

    def test_complete_cli_stage(self):
        subprocess.run(self.command, check=True)
        for name in msix.SPEAKER_DLLS:
            self.assertTrue((self.output / name).is_file())
        root = ET.parse(self.output / "AppxManifest.xml").getroot()
        identity = root.find(f"{{{FOUNDATION}}}Identity")
        self.assertEqual(identity.get("Publisher"), "CN=Test & Co, O=Example")
        self.assertEqual(identity.get("ProcessorArchitecture"), "x64")
        self.assertEqual(identity.get("Version"), "1.2.3.0")
        self.assertEqual(root.findtext(f".//{{{FOUNDATION}}}DisplayName"), "Vie Voices")
        self.assertEqual(root.findtext(f".//{{{FOUNDATION}}}PublisherDisplayName"), 'Test "Studio" & Co')
        self.assertEqual(root.find(f".//{{{UAP}}}VisualElements").get("DisplayName"), "Vie Voices")
        self.assertEqual(root.find(f".//{{{RESTRICTED}}}Capability").get("Name"), "runFullTrust")
        for file, size in msix.ASSETS.items():
            png = (self.output / "Assets" / file).read_bytes()
            self.assertEqual(png[:8], b"\x89PNG\r\n\x1a\n")
            self.assertEqual(struct.unpack(">II", png[16:24]), (size, size))
        self.assertEqual(set(p.name for p in (self.output / "runtime").iterdir()), set(msix.RUNTIME_DLLS))
        self.assertEqual(set(p.name for p in (self.output / "licenses").iterdir()), set(msix.LICENSES))
        self.assertEqual((self.output / "vie-desktop.exe").read_bytes(),
                         (self.path / "release.exe").read_bytes())
        self.assertNotEqual(subprocess.run(self.command, capture_output=True).returncode, 0)

    def test_bad_architecture_refuses_stage(self):
        fixture_pe(self.path / "sea_g2p_rs.dll", machine=0xAA64)
        result = subprocess.run(self.command, capture_output=True, text=True)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("Windows x64 DLL", result.stderr)
        self.assertFalse(self.output.exists())

    def test_missing_notice_refuses_stage(self):
        (self.notices / msix.LICENSES[0]).unlink()
        result = subprocess.run(self.command, capture_output=True, text=True)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("Missing third-party notice", result.stderr)
        self.assertFalse(self.output.exists())

    def test_store_version_and_identity_validation(self):
        for version in ("0.1.0.0", "1.2.3", "1.2.3.4", "1.2.65536.0", "01.2.3.0"):
            with self.subTest(version=version), self.assertRaisesRegex(ValueError, "Version|version"):
                msix.manifest("Example.VieVoices", "CN=Example", "Example", version)
        for name in ("", "Ünicode", "invalid package", "a*b"):
            with self.subTest(name=name), self.assertRaisesRegex(ValueError, "Identity"):
                msix.manifest(name, "CN=Example", "Example", "1.0.0.0")


if __name__ == "__main__":
    unittest.main()
