"""Empacota o LiteGif para macOS Apple Silicon (arm64) ou Intel (x64) (H-015 T3).

Artefatos em dist/release/ (por arquitetura):
    LiteGif-<ver>-macos-<arch>.dmg            (LiteGif.app + atalho /Applications; hdiutil UDZO)
    LiteGif-<ver>-macos-<arch>-portable.zip   (LiteGif.app + portable.marker + README-PORTABLE.txt)

Uso:
    python3 scripts/package_macos.py --arch arm64
    python3 scripts/package_macos.py --arch x64 --skip-build --binary target/x86_64-apple-darwin/release/litegif
    python3 scripts/package_macos.py --arch arm64 --bundle-only --skip-build --binary <qualquer>  # estrutura

Sem certificado Apple Developer ID: aplica assinatura ad-hoc (`codesign -s -`), exigida para
executar binarios arm64; a primeira abertura mostra aviso do Gatekeeper (ver docs/instalacao.md).
"""

from __future__ import annotations

import argparse
import os
import plistlib
import shutil
import subprocess
import sys
import tempfile
import zipfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import release_common as rc  # noqa: E402

MACOS_DIR = rc.PACKAGING_DIR / "macos"
ARCHES = {"arm64": "aarch64-apple-darwin", "x64": "x86_64-apple-darwin"}


def render_info_plist(version: str) -> bytes:
    text = (MACOS_DIR / "Info.plist").read_text(encoding="utf-8").replace("@VERSION@", version)
    data = plistlib.loads(text.encode("utf-8"))  # valida o XML e os campos obrigatorios
    for key in ("CFBundleExecutable", "CFBundleIdentifier", "NSScreenCaptureUsageDescription",
                "NSHighResolutionCapable"):
        if key not in data:
            raise ValueError(f"Info.plist sem {key}")
    return text.encode("utf-8")


def build_app_bundle(binary: Path, dest_parent: Path, version: str) -> Path:
    app = dest_parent / "LiteGif.app"
    if app.exists():
        shutil.rmtree(app)
    (app / "Contents/MacOS").mkdir(parents=True)
    (app / "Contents/Resources").mkdir(parents=True)
    shutil.copy2(binary, app / "Contents/MacOS/litegif")
    os.chmod(app / "Contents/MacOS/litegif", 0o755)
    shutil.copy2(rc.ASSETS_DIR / "litegif.icns", app / "Contents/Resources/litegif.icns")
    (app / "Contents/Info.plist").write_bytes(render_info_plist(version))
    (app / "Contents/PkgInfo").write_text("APPL????", encoding="ascii")
    return app


def codesign_adhoc(app: Path) -> None:
    rc.run(["codesign", "--force", "--deep", "--sign", "-", "--timestamp=none", app])
    rc.run(["codesign", "--verify", "--deep", "--strict", app])


def zip_with_ditto(src_parent: Path, out: Path) -> Path:
    """No macOS usa `ditto` (preserva assinatura, xattrs e permissoes do .app)."""
    out.parent.mkdir(parents=True, exist_ok=True)
    if out.exists():
        out.unlink()
    rc.run(["ditto", "-c", "-k", "--sequesterRsrc", "--keepParent", src_parent, out])
    return out


def build_dmg(app: Path, out: Path) -> Path:
    with tempfile.TemporaryDirectory(prefix="litegif-dmg-") as tmp:
        stage = Path(tmp) / "LiteGif"
        stage.mkdir()
        rc.run(["ditto", app, stage / "LiteGif.app"])
        os.symlink("/Applications", stage / "Applications")
        out.parent.mkdir(parents=True, exist_ok=True)  # hdiutil nao cria a pasta de saida
        if out.exists():
            out.unlink()
        rc.run(["hdiutil", "create", "-volname", "LiteGif", "-srcfolder", stage, "-ov",
                "-format", "UDZO", out])
    return out


def verify_bundle_zip(zip_path: Path, root: str) -> None:
    with zipfile.ZipFile(zip_path) as zf:
        names = set(zf.namelist())
    for required in (f"{root}/LiteGif.app/Contents/MacOS/litegif",
                     f"{root}/LiteGif.app/Contents/Info.plist", f"{root}/{rc.PORTABLE_MARKER}"):
        if required not in names:
            raise RuntimeError(f"{zip_path.name} sem {required}")


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Empacota o LiteGif para macOS.")
    parser.add_argument("--arch", choices=sorted(ARCHES), required=True)
    parser.add_argument("--skip-build", action="store_true")
    parser.add_argument("--binary", type=Path, default=None)
    parser.add_argument("--bundle-only", action="store_true",
                        help="so monta LiteGif.app e a pasta portatil (qualquer SO; para testes)")
    parser.add_argument("--no-verify", action="store_true")
    args = parser.parse_args(argv)

    version = rc.read_app_version()
    target = ARCHES[args.arch]
    platform_tag = f"macos-{args.arch}"
    if args.skip_build:
        binary = args.binary or rc.ROOT / "target" / target / "release" / "litegif"
        if not binary.is_file():
            parser.error(f"binario nao encontrado: {binary}")
    else:
        binary = rc.build_release_binary(target)

    staging = rc.reset_dir(rc.STAGING_DIR / platform_tag)
    app = build_app_bundle(binary, staging, version)
    portable_root = f"LiteGif-{version}-portable"
    portable = staging / portable_root
    portable.mkdir()
    rc.write_portable_files(portable, version)
    print(f"[macos] montado {app}")
    if args.bundle_only:
        shutil.copytree(app, portable / "LiteGif.app")
        print(f"[macos] estrutura portatil em {portable} (bundle-only)")
        return 0

    if sys.platform != "darwin":
        parser.error("gerar .dmg/.zip assinados exige macOS (use --bundle-only fora dele)")

    codesign_adhoc(app)
    rc.run(["ditto", app, portable / "LiteGif.app"])

    if not args.no_verify:
        exe = portable / "LiteGif.app/Contents/MacOS/litegif"
        print("[macos] --check portatil ->", rc.smoke_check(exe, expect_portable=True))
        shutil.rmtree(portable / "data", ignore_errors=True)
        print("[macos] --check instalado ->",
              rc.smoke_check(app / "Contents/MacOS/litegif", expect_portable=False))

    dmg = build_dmg(app, rc.RELEASE_DIR / rc.artifact_name(version, platform_tag, ".dmg"))
    zip_path = zip_with_ditto(portable, rc.RELEASE_DIR / rc.artifact_name(
        version, platform_tag, "-portable.zip"))
    verify_bundle_zip(zip_path, portable_root)
    if not args.no_verify:
        subprocess.run(["hdiutil", "verify", str(dmg)], check=True)
    for art in (dmg, zip_path):
        print(f"[macos] gerado {art.name}")
    rc.write_checksums([dmg, zip_path], rc.RELEASE_DIR / f"SHA256SUMS-{platform_tag}.txt")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
