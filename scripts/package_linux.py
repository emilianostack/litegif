"""Empacota o LiteGif para Linux x64 (H-015 T2).

Artefatos em dist/release/:
    LiteGif-<ver>-linux-x64.deb              (gerado em Python puro; nao exige dpkg-deb)
    LiteGif-<ver>-linux-x64.rpm              (rpmbuild)
    LiteGif-<ver>-linux-x64.AppImage         (appimagetool; ARCH=x86_64)
    LiteGif-<ver>-linux-x64-portable.tar.gz  (litegif + portable.marker + README-PORTABLE.txt)

Uso:
    python3 scripts/package_linux.py                      # compila e gera o que for possivel
    python3 scripts/package_linux.py --require-all        # CI: falha se faltar rpmbuild/appimagetool
    python3 scripts/package_linux.py --skip-build --binary target/release/litegif

O .deb e o .tar.gz podem ser gerados em qualquer SO (usados nos testes de estrutura no Windows).
"""

from __future__ import annotations

import argparse
import gzip
import hashlib
import io
import os
import shutil
import sys
import tarfile
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import release_common as rc  # noqa: E402

PLATFORM_TAG = "linux-x64"
LINUX_DIR = rc.PACKAGING_DIR / "linux"
DEB_ARCH = "amd64"
RPM_ARCH = "x86_64"
MAINTAINER = "LiteGif <noreply@users.noreply.github.com>"
# Bibliotecas carregadas pelo binario (glibc, X11/xcb via winit/xcap, dbus via xcap/portal,
# xkbcommon e OpenGL/EGL via eframe-glow). Wayland e carregado dinamicamente quando presente.
DEB_DEPENDS = ("libc6 (>= 2.31), libgcc-s1, libdbus-1-3, libxcb1, libxcb-randr0, libxkbcommon0, "
               "libxkbcommon-x11-0, libx11-6, libxcursor1, libxrandr2, libxi6, libgl1, libegl1")
RPM_REQUIRES = "dbus-libs, libxcb, libxkbcommon, libxkbcommon-x11, libX11, libXcursor, " \
               "libXrandr, libXi, mesa-libGL, mesa-libEGL"
LONG_DESCRIPTION = (
    "LiteGif records an area, a window or the whole screen, allows quick non-destructive\n"
    "cuts and simple annotations (text, arrow, rectangle) and exports lightweight GIFs.\n"
    "Bilingual (Portuguese/English) and fully offline."
)


# ------------------------------------------------------------------------------- staging

def stage_fhs(binary: Path, root: Path) -> Path:
    """Arvore FHS usada pelo .deb e pelo .rpm."""
    rc.reset_dir(root)
    (root / "usr/bin").mkdir(parents=True)
    shutil.copy2(binary, root / "usr/bin/litegif")
    os.chmod(root / "usr/bin/litegif", 0o755)
    apps = root / "usr/share/applications"
    apps.mkdir(parents=True)
    shutil.copy2(LINUX_DIR / "litegif.desktop", apps / "litegif.desktop")
    icons = root / "usr/share/icons/hicolor/1024x1024/apps"
    icons.mkdir(parents=True)
    shutil.copy2(rc.ASSETS_DIR / "litegif.png", icons / "litegif.png")
    pix = root / "usr/share/pixmaps"
    pix.mkdir(parents=True)
    shutil.copy2(rc.ASSETS_DIR / "litegif.png", pix / "litegif.png")
    doc = root / "usr/share/doc/litegif"
    doc.mkdir(parents=True)
    (doc / "copyright").write_text(
        f"LiteGif\nSource: {rc.HOMEPAGE}\nLicense: MIT\n", encoding="utf-8", newline="\n")
    return root


def stage_portable(binary: Path, folder: Path, version: str) -> Path:
    rc.reset_dir(folder)
    shutil.copy2(binary, folder / "litegif")
    os.chmod(folder / "litegif", 0o755)
    shutil.copy2(rc.ASSETS_DIR / "litegif.png", folder / "litegif.png")
    rc.write_portable_files(folder, version)
    return folder


def stage_appdir(binary: Path, appdir: Path) -> Path:
    rc.reset_dir(appdir)
    (appdir / "usr/bin").mkdir(parents=True)
    shutil.copy2(binary, appdir / "usr/bin/litegif")
    os.chmod(appdir / "usr/bin/litegif", 0o755)
    shutil.copy2(LINUX_DIR / "AppRun", appdir / "AppRun")
    os.chmod(appdir / "AppRun", 0o755)
    shutil.copy2(LINUX_DIR / "litegif.desktop", appdir / "litegif.desktop")
    shutil.copy2(rc.ASSETS_DIR / "litegif.png", appdir / "litegif.png")
    shutil.copy2(rc.ASSETS_DIR / "litegif.png", appdir / ".DirIcon")
    return appdir


# ---------------------------------------------------------------------------------- .deb

def _unix_mode(path: Path, rel: str) -> int:
    if path.is_dir():
        return 0o755
    if rel.startswith("usr/bin/"):
        return 0o755
    return 0o644


def _tar_gz_bytes(entries: list[tuple[str, bytes | None, int]]) -> bytes:
    """Monta tar.gz em memoria a partir de (nome, conteudo|None para dir, modo)."""
    raw = io.BytesIO()
    with tarfile.open(fileobj=raw, mode="w", format=tarfile.GNU_FORMAT) as tf:
        for name, data, mode in entries:
            ti = tarfile.TarInfo(name)
            ti.uid = ti.gid = 0
            ti.uname = ti.gname = "root"
            ti.mtime = 1767225600
            ti.mode = mode
            if data is None:
                ti.type = tarfile.DIRTYPE
                tf.addfile(ti)
            else:
                ti.size = len(data)
                tf.addfile(ti, io.BytesIO(data))
    return gzip.compress(raw.getvalue(), compresslevel=9, mtime=0)


def _ar_member(name: str, data: bytes) -> bytes:
    header = (f"{name:<16}{0:<12}{0:<6}{0:<6}{'100644':<8}{len(data):<10}`\n").encode("ascii")
    assert len(header) == 60
    return header + data + (b"\n" if len(data) % 2 else b"")


def build_deb(fhs_root: Path, version: str, out: Path) -> Path:
    """Gera .deb (formato ar: debian-binary, control.tar.gz, data.tar.gz) sem dpkg-deb."""
    data_entries: list[tuple[str, bytes | None, int]] = []
    md5_lines: list[str] = []
    installed_kb = 0
    for path in sorted(fhs_root.rglob("*")):
        rel = path.relative_to(fhs_root).as_posix()
        if path.is_dir():
            data_entries.append((f"./{rel}/", None, 0o755))
        else:
            content = path.read_bytes()
            installed_kb += (len(content) + 1023) // 1024
            data_entries.append((f"./{rel}", content, _unix_mode(path, rel)))
            md5_lines.append(f"{hashlib.md5(content).hexdigest()}  {rel}\n")  # noqa: S324
    control = (
        "Package: litegif\n"
        f"Version: {version}\n"
        f"Architecture: {DEB_ARCH}\n"
        f"Maintainer: {MAINTAINER}\n"
        f"Installed-Size: {installed_kb}\n"
        f"Depends: {DEB_DEPENDS}\n"
        "Section: graphics\n"
        "Priority: optional\n"
        f"Homepage: {rc.HOMEPAGE}\n"
        f"Description: {rc.SUMMARY_EN}\n"
        + "".join(f" {line if line else '.'}\n" for line in LONG_DESCRIPTION.splitlines())
    )
    control_tar = _tar_gz_bytes([
        ("./", None, 0o755),
        ("./control", control.encode("utf-8"), 0o644),
        ("./md5sums", "".join(md5_lines).encode("utf-8"), 0o644),
    ])
    data_tar = _tar_gz_bytes(data_entries)
    out.parent.mkdir(parents=True, exist_ok=True)
    with out.open("wb") as fh:
        fh.write(b"!<arch>\n")
        fh.write(_ar_member("debian-binary", b"2.0\n"))
        fh.write(_ar_member("control.tar.gz", control_tar))
        fh.write(_ar_member("data.tar.gz", data_tar))
    return out


# ---------------------------------------------------------------------------------- .rpm

def build_rpm(fhs_root: Path, version: str, out: Path) -> Path:
    rpmbuild = shutil.which("rpmbuild")
    if not rpmbuild:
        raise FileNotFoundError("rpmbuild nao encontrado (apt install rpm / dnf install rpm-build)")
    files = sorted("/" + p.relative_to(fhs_root).as_posix()
                   for p in fhs_root.rglob("*") if p.is_file())
    spec = f"""Name: litegif
Version: {version.replace('-', '~')}
Release: 1
Summary: {rc.SUMMARY_EN}
License: MIT
URL: {rc.HOMEPAGE}
BuildArch: {RPM_ARCH}
Requires: {RPM_REQUIRES}
AutoReqProv: no

%description
{LONG_DESCRIPTION}

%install
mkdir -p %{{buildroot}}
cp -a {fhs_root}/. %{{buildroot}}/

%files
{chr(10).join(files)}
"""
    with tempfile.TemporaryDirectory(prefix="litegif-rpm-") as top:
        spec_path = Path(top) / "litegif.spec"
        spec_path.write_text(spec, encoding="utf-8")
        rc.run([rpmbuild, "-bb", "--define", f"_topdir {top}", "--define",
                "__os_install_post %{nil}", spec_path])
        built = list((Path(top) / "RPMS").rglob("*.rpm"))
        if len(built) != 1:
            raise RuntimeError(f"rpmbuild gerou {len(built)} pacotes: {built}")
        out.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(built[0], out)
    return out


# ------------------------------------------------------------------------------ AppImage

def build_appimage(appdir: Path, out: Path) -> Path:
    tool = os.environ.get("APPIMAGETOOL") or shutil.which("appimagetool") \
        or shutil.which("appimagetool-x86_64.AppImage")
    if not tool:
        raise FileNotFoundError("appimagetool nao encontrado (defina APPIMAGETOOL)")
    env = os.environ.copy()
    env["ARCH"] = "x86_64"
    # --appimage-extract-and-run dispensa FUSE nos runners de CI.
    cmd = [tool]
    if str(tool).endswith(".AppImage"):
        cmd.append("--appimage-extract-and-run")
    rc.run([*cmd, "--no-appstream", appdir, out], env=env)
    os.chmod(out, 0o755)
    return out


# ---------------------------------------------------------------------------------- main

def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Empacota o LiteGif para Linux x64.")
    parser.add_argument("--skip-build", action="store_true")
    parser.add_argument("--binary", type=Path, default=None)
    parser.add_argument("--target", default=None)
    parser.add_argument("--require-all", action="store_true",
                        help="falha se .rpm ou .AppImage nao puderem ser gerados")
    parser.add_argument("--no-verify", action="store_true",
                        help="nao executa o binario (necessario fora do Linux)")
    args = parser.parse_args(argv)

    version = rc.read_app_version()
    if args.skip_build:
        binary = args.binary or rc.ROOT / "target" / "release" / "litegif"
        if not binary.is_file():
            parser.error(f"binario nao encontrado: {binary}")
    else:
        binary = rc.build_release_binary(args.target)

    staging = rc.STAGING_DIR / "linux"
    fhs = stage_fhs(binary, staging / "fhs")
    portable_root = f"LiteGif-{version}-portable"
    portable = stage_portable(binary, staging / portable_root, version)
    appdir = stage_appdir(binary, staging / "LiteGif.AppDir")

    artifacts: list[Path] = []
    artifacts.append(build_deb(fhs, version, rc.RELEASE_DIR / rc.artifact_name(
        version, PLATFORM_TAG, ".deb")))
    artifacts.append(rc.make_tar_gz(portable, rc.RELEASE_DIR / rc.artifact_name(
        version, PLATFORM_TAG, "-portable.tar.gz"), root_name=portable_root,
        executables=["litegif"]))

    optional = [
        ("rpm", lambda: build_rpm(fhs, version, rc.RELEASE_DIR / rc.artifact_name(
            version, PLATFORM_TAG, ".rpm"))),
        ("AppImage", lambda: build_appimage(appdir, rc.RELEASE_DIR / rc.artifact_name(
            version, PLATFORM_TAG, ".AppImage"))),
    ]
    for label, builder in optional:
        try:
            artifacts.append(builder())
        except FileNotFoundError as exc:
            if args.require_all:
                raise
            print(f"[linux] AVISO: {label} nao gerado: {exc}")

    if not args.no_verify:
        print("[linux] --check portatil ->", rc.smoke_check(portable / "litegif",
                                                           expect_portable=True))
        print("[linux] --check instalado ->", rc.smoke_check(fhs / "usr/bin/litegif",
                                                            expect_portable=False))

    for art in artifacts:
        print(f"[linux] gerado {art.name}")
    rc.write_checksums(artifacts, rc.RELEASE_DIR / f"SHA256SUMS-{PLATFORM_TAG}.txt")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
