# -*- mode: python ; coding: utf-8 -*-
import sys
from pathlib import Path

ROOT = Path(SPECPATH).parent
SRC = ROOT / "src"

a = Analysis(
    [str(SRC / "litegif" / "__main__.py")],
    pathex=[str(SRC)],
    binaries=[],
    datas=[
        (str(SRC / "litegif" / "i18n" / "locales"), "litegif/i18n/locales"),
    ],
    hiddenimports=[],
    hookspath=[],
    hooksconfig={},
    runtime_hooks=[],
    excludes=["matplotlib", "numpy", "pandas", "scipy", "jupyter"],
    noarchive=False,
)
pyz = PYZ(a.pure)

exe = EXE(
    pyz,
    a.scripts,
    [],
    exclude_binaries=True,
    name="LiteGif",
    debug=False,
    bootloader_ignore_signals=False,
    strip=False,
    upx=False,
    console=False,
)

coll = COLLECT(
    exe,
    a.binaries,
    a.datas,
    strip=False,
    upx=False,
    name="LiteGif",
)

if sys.platform == "darwin":
    app = BUNDLE(
        coll,
        name="LiteGif.app",
        bundle_identifier="com.litegif.app",
        info_plist={
            "NSHighResolutionCapable": True,
            "NSScreenCaptureUsageDescription": (
                "LiteGif needs Screen Recording permission to capture your screen as a GIF."
            ),
        },
    )
