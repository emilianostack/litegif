"""Testes de aceitacao da historia H-009 (instalador Windows .exe e portatil .zip)."""

from __future__ import annotations

import importlib.util
import json
import shutil
import subprocess
import sys
import zipfile
from pathlib import Path
from types import ModuleType

import pytest
from PIL import Image

from litegif import __version__
from litegif.core import i18n

ROOT = Path(__file__).resolve().parent.parent.parent


def _load_script(script_name: str) -> ModuleType:
    path = ROOT / "scripts" / script_name
    module_name = f"litegif_acc_script_{path.stem}"
    spec = importlib.util.spec_from_file_location(module_name, path)
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    sys.modules[module_name] = module
    spec.loader.exec_module(module)
    return module


def test_ct_h009_01_icons_reproducible_and_spec_complete(tmp_path: Path) -> None:
    """CT-H-009-01: icones validos/reproduziveis e litegif.spec com versao, icones e i18n."""
    assets_dir = ROOT / "packaging" / "assets"
    png_path = assets_dir / "litegif.png"
    ico_path = assets_dir / "litegif.ico"
    icns_path = assets_dir / "litegif.icns"

    assert png_path.is_file()
    assert ico_path.is_file()
    assert icns_path.is_file()

    with Image.open(png_path) as png:
        assert png.format == "PNG"
        assert png.size == (1024, 1024)

    with Image.open(ico_path) as ico:
        assert ico.format == "ICO"
        sizes = set(ico.info.get("sizes", set()))
        assert {(16, 16), (32, 32), (48, 48), (256, 256)}.issubset(sizes)

    assert icns_path.read_bytes()[:4] == b"icns"

    # Regenera icones em pasta temporaria e confirma determinismo para PNG/ICO/ICNS.
    gen_mod = _load_script("generate_icons.py")
    out_dir = tmp_path / "icons_regen"
    gen_mod.generate_icons(out_dir)
    assert (out_dir / "litegif.png").read_bytes() == png_path.read_bytes()
    assert (out_dir / "litegif.ico").read_bytes() == ico_path.read_bytes()
    assert (out_dir / "litegif.icns").read_bytes() == icns_path.read_bytes()

    spec_text = (ROOT / "packaging" / "litegif.spec").read_text(encoding="utf-8")
    assert "__version__" in spec_text
    assert "litegif.ico" in spec_text
    assert "litegif.icns" in spec_text
    assert "litegif/i18n/locales" in spec_text
    assert "litegif.i18n.locales" in spec_text
    assert "console=False" in spec_text


def test_ct_h009_02_frozen_meipass_i18n_loads_ptbr_and_en(
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    """CT-H-009-02 (RNF-06): carregamento de pt-BR e en via sys._MEIPASS em modo frozen."""
    meipass_dir = tmp_path / "meipass_bundle"
    bundled_locales = meipass_dir / "litegif" / "i18n" / "locales"
    bundled_locales.mkdir(parents=True)

    src_locales = ROOT / "src" / "litegif" / "i18n" / "locales"
    for lang in i18n.SUPPORTED_LANGUAGES:
        shutil.copy2(src_locales / f"{lang}.json", bundled_locales / f"{lang}.json")

    def _fail_resources(_pkg: str) -> object:
        raise ModuleNotFoundError("frozen resources fallback test")

    monkeypatch.setattr(sys, "_MEIPASS", str(meipass_dir), raising=False)
    monkeypatch.setattr(i18n.resources, "files", _fail_resources)

    assert i18n.locales_directory() == bundled_locales

    pt_catalog = i18n._load_locale_dict("pt-BR")
    en_catalog = i18n._load_locale_dict("en")
    assert set(pt_catalog.keys()) == set(en_catalog.keys())
    assert len(pt_catalog) > 0
    assert all(v.strip() for v in pt_catalog.values())
    assert all(v.strip() for v in en_catalog.values())


def test_ct_h009_03_isolated_smoke_env_and_error_checks(
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    """CT-H-009-03: smoke test isolado remove Python do PATH e valida exit code e saida."""
    mod = _load_script("build_bundle.py")
    cfg_dir = tmp_path / "isolated_cfg"
    env = mod.build_isolated_env(
        {
            "PATH": r"C:\Python312;C:\work\.venv\Scripts;C:\Windows\System32;C:\Windows",
            "PYTHONPATH": r"C:\src",
            "PYTHONHOME": r"C:\Python312",
            "VIRTUAL_ENV": r"C:\work\.venv",
            "SYSTEMROOT": r"C:\Windows",
        },
        config_dir=cfg_dir,
    )
    assert "PYTHONPATH" not in env
    assert "PYTHONHOME" not in env
    assert "VIRTUAL_ENV" not in env
    assert "Python312" not in env["PATH"]
    assert ".venv" not in env["PATH"]
    assert r"C:\Windows\System32" in env["PATH"]
    assert env["LITEGIF_CONFIG_DIR"] == str(cfg_dir)

    fake_exe = tmp_path / "LiteGif.exe"
    fake_exe.write_bytes(b"MZ")

    class _Done:
        def __init__(self, rc: int, stdout: str = "", stderr: str = "") -> None:
            self.returncode = rc
            self.stdout = stdout
            self.stderr = stderr

    # Sucesso com versao correta
    monkeypatch.setattr(
        mod.subprocess,
        "run",
        lambda *_a, **_kw: _Done(0, f"LiteGif {__version__} check OK (lang=pt-BR)\n"),
    )
    ok_res = mod.run_isolated_smoke_test(fake_exe, expected_version=__version__)
    assert f"LiteGif {__version__} check OK" in ok_res.stdout

    # Falha por codigo de retorno != 0
    monkeypatch.setattr(mod.subprocess, "run", lambda *_a, **_kw: _Done(2, "", "boom"))
    with pytest.raises(RuntimeError, match="codigo 2"):
        mod.run_isolated_smoke_test(fake_exe, expected_version=__version__)

    # Falha por saida sem versao esperada
    monkeypatch.setattr(
        mod.subprocess,
        "run",
        lambda *_a, **_kw: _Done(0, "LiteGif 9.9.9 check OK\n"),
    )
    with pytest.raises(RuntimeError, match="Saida inesperada"):
        mod.run_isolated_smoke_test(fake_exe, expected_version=__version__)


def test_ct_h009_04_inno_setup_script_contracts() -> None:
    """CT-H-009-04: litegif.iss atende RF-11/RNF-04/RNF-06 (usuario, PT-BR/EN, desinstalacao)."""
    iss_path = ROOT / "packaging" / "windows" / "litegif.iss"
    assert iss_path.is_file()
    text = iss_path.read_text(encoding="utf-8")

    # Instalacao por usuario sem admin + x64
    assert "PrivilegesRequired=lowest" in text
    assert "ArchitecturesAllowed=x64compatible" in text
    assert "ArchitecturesInstallIn64BitMode=x64compatible" in text
    assert "DefaultDirName={autopf}\\LiteGif" in text
    # Interface bilingue PT-BR e EN
    assert 'Name: "brazilianportuguese"' in text
    assert "BrazilianPortuguese.isl" in text
    assert 'Name: "english"' in text
    assert "Default.isl" in text
    # Atalho no Menu Iniciar e icone opcional na Area de Trabalho desmarcado
    assert 'Name: "{autoprograms}\\LiteGif"' in text
    assert 'Name: "{autodesktop}\\LiteGif"' in text
    assert "Flags: unchecked" in text
    # Pos-instalacao respeitando modo silencioso e desinstalador limpo
    assert "skipifsilent" in text
    assert "UninstallDisplayIcon={app}\\LiteGif.exe" in text
    assert "[UninstallDelete]" in text


def test_ct_h009_05_distribution_pipeline_and_sha256_integrity(
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    """CT-H-009-05: distribuicao gera .exe, .zip portatil atomico e SHA256SUMS.txt integro."""
    dist_mod = _load_script("build_windows_installer.py")
    cs_mod = _load_script("checksums.py")

    bundle = tmp_path / "dist" / "LiteGif"
    locales_dir = bundle / "_internal" / "litegif" / "i18n" / "locales"
    locales_dir.mkdir(parents=True)
    (bundle / "LiteGif.exe").write_bytes(b"MZ-litegif-test")
    (locales_dir / "pt-BR.json").write_text('{"app.title": "LiteGif"}', encoding="utf-8")
    (locales_dir / "en.json").write_text('{"app.title": "LiteGif"}', encoding="utf-8")

    fake_iscc = tmp_path / "ISCC.exe"
    fake_iscc.write_bytes(b"MZ-iscc")

    class _Done:
        returncode = 0

    def _fake_iscc_run(cmd: list[str], **_kwargs: object) -> _Done:
        out_dir = Path(next(a for a in cmd if a.startswith("/DOutputDir=")).split("=", 1)[1])
        base = next(a for a in cmd if a.startswith("/DOutputBaseFilename=")).split("=", 1)[1]
        out_dir.mkdir(parents=True, exist_ok=True)
        (out_dir / f"{base}.exe").write_bytes(b"MZ-inno-setup-installer")
        return _Done()

    monkeypatch.setattr(dist_mod.subprocess, "run", _fake_iscc_run)

    release_dir = tmp_path / "dist" / "release"
    artifacts = dist_mod.build_windows_release(
        bundle_dir=bundle,
        release_dir=release_dir,
        iscc_path=fake_iscc,
        version=__version__,
    )

    assert artifacts.installer_exe.name == f"LiteGif-{__version__}-windows-x64-setup.exe"
    assert artifacts.portable_zip.name == f"LiteGif-{__version__}-windows-x64-portable.zip"
    assert artifacts.checksums_file.name == "SHA256SUMS.txt"
    assert artifacts.installer_exe.is_file()
    assert artifacts.portable_zip.is_file()
    assert artifacts.checksums_file.is_file()
    assert list(release_dir.glob("*.tmp*")) == []

    # Conteudo do .zip portatil
    with zipfile.ZipFile(artifacts.portable_zip, "r") as zf:
        names = set(zf.namelist())
        assert "LiteGif/LiteGif.exe" in names
        assert "LiteGif/_internal/litegif/i18n/locales/pt-BR.json" in names
        assert "LiteGif/_internal/litegif/i18n/locales/en.json" in names

    # Checksums validos, depois detecta adulteracao e ausencia
    assert cs_mod.verify_checksums(artifacts.checksums_file) == []

    artifacts.portable_zip.write_bytes(b"corrupted-zip")
    tamper_errors = cs_mod.verify_checksums(artifacts.checksums_file)
    assert len(tamper_errors) == 1
    assert artifacts.portable_zip.name in tamper_errors[0]

    artifacts.installer_exe.unlink()
    missing_errors = cs_mod.verify_checksums(artifacts.checksums_file)
    assert any("Arquivo ausente" in err for err in missing_errors)


def test_ct_h009_06_installer_verifier_lifecycle_and_cleanup_on_failure(
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    """CT-H-009-06: verify_windows_installer valida SHA-256, instala, checa e limpa no finally."""
    ver_mod = _load_script("verify_windows_installer.py")
    cs_mod = _load_script("checksums.py")

    release_dir = tmp_path / "release"
    release_dir.mkdir()
    installer = release_dir / f"LiteGif-{__version__}-windows-x64-setup.exe"
    installer.write_bytes(b"MZ-setup-payload")
    cs_file = release_dir / "SHA256SUMS.txt"
    cs_mod.generate_checksums([installer], cs_file)

    uninstalled_calls: list[list[str]] = []

    class _Done:
        def __init__(self, rc: int = 0, stdout: str = "") -> None:
            self.returncode = rc
            self.stdout = stdout
            self.stderr = ""

    def _fake_run(cmd: list[str], **_kwargs: object) -> _Done:
        exe_arg = Path(cmd[0])
        if exe_arg == installer:
            target_dir = Path(next(a for a in cmd if a.startswith("/DIR=")).split("=", 1)[1])
            target_dir.mkdir(parents=True, exist_ok=True)
            (target_dir / "LiteGif.exe").write_bytes(b"MZ")
            (target_dir / "unins000.exe").write_bytes(b"MZ")
            return _Done(0)
        if exe_arg.name == "unins000.exe":
            uninstalled_calls.append(cmd)
            for item in list(exe_arg.parent.iterdir()):
                item.unlink()
            exe_arg.parent.rmdir()
            return _Done(0)
        return _Done(0)

    monkeypatch.setattr(ver_mod.subprocess, "run", _fake_run)

    # 1. Caminho feliz com SHA-256 valido
    monkeypatch.setattr(
        ver_mod.build_bundle,
        "run_isolated_smoke_test",
        lambda _exe, **_kw: _Done(0, f"LiteGif {__version__} check OK (lang=pt-BR)\n"),
    )
    work_ok = tmp_path / "work_ok"
    res = ver_mod.verify_windows_installer(
        installer, work_root=work_ok, uninstall_timeout=1.0, verify_sha256=True
    )
    assert res.leftover_entries == ()
    assert not res.install_dir.exists()
    assert len(uninstalled_calls) == 1

    # 2. Falha no --check ainda dispara desinstalacao limpa no finally
    def _fail_smoke(_exe: Path, **_kw: object) -> _Done:
        raise RuntimeError("smoke failure simulated")

    monkeypatch.setattr(ver_mod.build_bundle, "run_isolated_smoke_test", _fail_smoke)
    work_fail = tmp_path / "work_fail"
    with pytest.raises(RuntimeError, match="smoke failure simulated"):
        ver_mod.verify_windows_installer(
            installer, work_root=work_fail, uninstall_timeout=1.0, verify_sha256=True
        )
    assert len(uninstalled_calls) == 2
    assert not (work_fail / "LiteGif-installed").exists()

    # 3. SHA-256 corrompido bloqueia antes mesmo de executar o instalador
    installer.write_bytes(b"tampered")
    with pytest.raises(RuntimeError, match="SHA256SUMS.txt"):
        ver_mod.verify_windows_installer(
            installer, work_root=tmp_path / "work_bad_sha", verify_sha256=True
        )


def test_ct_h009_07_lightweight_gate_and_no_tracked_build_artifacts() -> None:
    """CT-H-009-07: portao leve preservado e nenhum binario de dist/ ou build/ versionado no git."""
    projeto = json.loads((ROOT / "equipe" / "projeto.json").read_text(encoding="utf-8"))
    comandos = projeto.get("comandos", {})
    for name, cmd in comandos.items():
        lowered = str(cmd).lower()
        assert "pyinstaller" not in lowered, f"Comando {name} nao deve disparar PyInstaller"
        assert "iscc" not in lowered, f"Comando {name} nao deve disparar Inno Setup"
        assert "build_windows_installer" not in lowered

    res = subprocess.run(
        ["git", "ls-files", "dist", "build"],
        cwd=ROOT,
        capture_output=True,
        text=True,
        check=True,
    )
    assert res.stdout.strip() == ""
