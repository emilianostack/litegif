# -*- mode: python ; coding: utf-8 -*-
import re
import sys
from pathlib import Path

ROOT = Path(SPECPATH).parent
SRC = ROOT / "src"
ASSETS = ROOT / "packaging" / "assets"


def _read_app_version() -> str:
    init_text = (SRC / "litegif" / "__init__.py").read_text(encoding="utf-8")
    match = re.search(r'__version__\s*=\s*["\']([^"\']+)["\']', init_text)
    if not match:
        raise RuntimeError("Nao foi possivel ler __version__ em src/litegif/__init__.py")
    return match.group(1)


def _version_tuple(version_str: str) -> tuple[int, int, int, int]:
    parts = [int(p) for p in re.findall(r"\d+", version_str)[:4]]
    while len(parts) < 4:
        parts.append(0)
    return (parts[0], parts[1], parts[2], parts[3])


APP_VERSION = _read_app_version()
ICON_ICO = ASSETS / "litegif.ico"
ICON_ICNS = ASSETS / "litegif.icns"

exe_icon: str | None = None
if sys.platform == "win32" and ICON_ICO.is_file():
    exe_icon = str(ICON_ICO)
elif sys.platform == "darwin" and ICON_ICNS.is_file():
    exe_icon = str(ICON_ICNS)

win_version_info = None
if sys.platform == "win32":
    try:
        from PyInstaller.utils.win32.versioninfo import (
            FixedFileInfo,
            StringFileInfo,
            StringStruct,
            StringTable,
            VarFileInfo,
            VarStruct,
            VSVersionInfo,
        )

        ver_tuple = _version_tuple(APP_VERSION)
        win_version_info = VSVersionInfo(
            ffi=FixedFileInfo(
                filevers=ver_tuple,
                prodvers=ver_tuple,
                mask=0x3F,
                flags=0x0,
                OS=0x40004,
                fileType=0x1,
                subtype=0x0,
                date=(0, 0),
            ),
            kids=[
                StringFileInfo(
                    [
                        StringTable(
                            "040904B0",
                            [
                                StringStruct("CompanyName", "LiteGif"),
                                StringStruct("FileDescription", "LiteGif Screen Recorder to GIF"),
                                StringStruct("FileVersion", APP_VERSION),
                                StringStruct("InternalName", "LiteGif"),
                                StringStruct("OriginalFilename", "LiteGif.exe"),
                                StringStruct("ProductName", "LiteGif"),
                                StringStruct("ProductVersion", APP_VERSION),
                            ],
                        )
                    ]
                ),
                VarFileInfo([VarStruct("Translation", [1033, 1200])]),
            ],
        )
    except Exception:
        win_version_info = None

a = Analysis(
    [str(SRC / "litegif" / "__main__.py")],
    pathex=[str(SRC)],
    binaries=[],
    datas=[
        (str(SRC / "litegif" / "i18n" / "locales"), "litegif/i18n/locales"),
    ],
    hiddenimports=[
        "litegif.i18n",
        "litegif.i18n.locales",
    ],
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
    icon=exe_icon,
    version=win_version_info,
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
        icon=str(ICON_ICNS) if ICON_ICNS.is_file() else None,
        bundle_identifier="com.litegif.app",
        version=APP_VERSION,
        info_plist={
            "CFBundleShortVersionString": APP_VERSION,
            "CFBundleVersion": APP_VERSION,
            "NSHighResolutionCapable": True,
            "NSScreenCaptureUsageDescription": (
                "LiteGif needs Screen Recording permission to capture your screen as a GIF."
            ),
        },
    )
