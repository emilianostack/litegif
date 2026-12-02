"""Testes unitarios do empacotamento Windows (H-009 T2 e T3, leves sem rodar PyInstaller/ISCC)."""

from __future__ import annotations

import importlib.util
import sys
import zipfile
from pathlib import Path
from types import ModuleType

import pytest

from litegif import __version__

ROOT = Path(__file__).resolve().parent.parent


def _load_script(script_name: str) -> ModuleType:
    path = ROOT / "scripts" / script_name
    module_name = f"litegif_script_{path.stem}"
    spec = importlib.util.spec_from_file_location(module_name, path)
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    sys.modules[module_name] = module
    spec.loader.exec_module(module)
    return module


def test_pyinstaller_spec_embeds_icons_version_and_locales() -> None:
    spec_text = (ROOT / "packaging" / "litegif.spec").read_text(encoding="utf-8")

    # Versao lida dinamicamente de __init__.py (sem hardcode)
    assert "__init__.py" in spec_text
    assert "__version__" in spec_text
    # Icones Windows e macOS
    assert "litegif.ico" in spec_text
    assert "litegif.icns" in spec_text
    # Traducoes PT-BR / EN e pacote de locales embutidos
    assert "litegif/i18n/locales" in spec_text
    assert "litegif.i18n.locales" in spec_text
    # Bloco macOS com Info.plist consistente com ADR-007
    assert "CFBundleShortVersionString" in spec_text
    assert "NSHighResolutionCapable" in spec_text
    assert "NSScreenCaptureUsageDescription" in spec_text


def test_inno_setup_script_enforces_user_install_bilingual_shortcuts_and_clean_uninstall() -> None:
    iss_path = ROOT / "packaging" / "windows" / "litegif.iss"
    assert iss_path.is_file()
    text = iss_path.read_text(encoding="utf-8")

    # Instalacao por usuario sem exigir administrador
    assert "PrivilegesRequired=lowest" in text
    assert "DefaultDirName={autopf}\\LiteGif" in text
    # Multilingue PT-BR e EN
    assert "BrazilianPortuguese.isl" in text
    assert "Default.isl" in text
    # Atalho no Menu Iniciar e opcional na Area de Trabalho (desmarcado por padrao)
    assert "{autoprograms}\\LiteGif" in text
    assert "{autodesktop}\\LiteGif" in text
    assert "Flags: unchecked" in text
    # Icone e desinstalador limpo
    assert "SetupIconFile=" in text
    assert "UninstallDisplayIcon={app}\\LiteGif.exe" in text
    assert "[UninstallDelete]" in text


def test_build_bundle_isolated_env_and_smoke_test_validation(
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    mod = _load_script("build_bundle.py")
    assert mod.read_app_version() == __version__

    assert mod.expected_bundle_executable(tmp_path, "win32") == tmp_path / "LiteGif" / "LiteGif.exe"
    assert (
        mod.expected_bundle_executable(tmp_path, "darwin")
        == tmp_path / "LiteGif.app" / "Contents" / "MacOS" / "LiteGif"
    )

    cfg_dir = tmp_path / "cfg"
    env = mod.build_isolated_env(
        {
            "PATH": r"C:\Python312;C:\project\.venv\Scripts;C:\Windows\System32",
            "PYTHONPATH": r"C:\some\lib",
            "PYTHONHOME": r"C:\Python312",
            "VIRTUAL_ENV": r"C:\project\.venv",
        },
        config_dir=cfg_dir,
    )
    assert "PYTHONPATH" not in env
    assert "PYTHONHOME" not in env
    assert "VIRTUAL_ENV" not in env
    assert env["LITEGIF_CONFIG_DIR"] == str(cfg_dir)
    assert "Python312" not in env["PATH"]
    assert ".venv" not in env["PATH"]
    assert r"C:\Windows\System32" in env["PATH"]

    fake_exe = tmp_path / "LiteGif.exe"
    fake_exe.write_bytes(b"MZ")

    class _FakeCompleted:
        def __init__(self, rc: int, stdout: str, stderr: str = "") -> None:
            self.returncode = rc
            self.stdout = stdout
            self.stderr = stderr

    captured_calls: list[list[str]] = []

    def _ok_run(cmd: list[str], **_kwargs: object) -> _FakeCompleted:
        captured_calls.append(cmd)
        return _FakeCompleted(0, f"LiteGif {__version__} check OK (lang=pt-BR)\n")

    monkeypatch.setattr(mod.subprocess, "run", _ok_run)
    res = mod.run_isolated_smoke_test(fake_exe)
    assert res.returncode == 0
    assert captured_calls == [[str(fake_exe), "--check"]]

    def _bad_run(_cmd: list[str], **_kwargs: object) -> _FakeCompleted:
        return _FakeCompleted(1, "", "missing dll")

    monkeypatch.setattr(mod.subprocess, "run", _bad_run)
    with pytest.raises(RuntimeError, match="Smoke test falhou"):
        mod.run_isolated_smoke_test(fake_exe)


def test_checksums_generate_and_verify_detects_tampering_and_missing(tmp_path: Path) -> None:
    mod = _load_script("checksums.py")
    art_a = tmp_path / "LiteGif-0.1.0-windows-x64-setup.exe"
    art_b = tmp_path / "LiteGif-0.1.0-windows-x64-portable.zip"
    art_a.write_bytes(b"installer-binary-content")
    art_b.write_bytes(b"portable-zip-content")

    cs_file = tmp_path / "SHA256SUMS.txt"
    result = mod.generate_checksums([art_a, art_b], cs_file)
    assert set(result.keys()) == {art_a.name, art_b.name}
    assert all(len(h) == 64 for h in result.values())
    assert mod.verify_checksums(cs_file) == []

    # Adulteracao de conteudo deve ser detectada
    art_b.write_bytes(b"tampered-content")
    errors = mod.verify_checksums(cs_file)
    assert len(errors) == 1
    assert art_b.name in errors[0]

    # Arquivo ausente tambem deve ser detectado
    art_a.unlink()
    errors_missing = mod.verify_checksums(cs_file)
    assert len(errors_missing) == 2


def test_create_portable_zip_preserves_structure_without_temp_files(tmp_path: Path) -> None:
    mod = _load_script("build_windows_installer.py")
    bundle = tmp_path / "dist" / "LiteGif"
    (bundle / "_internal" / "litegif" / "i18n" / "locales").mkdir(parents=True)
    (bundle / "LiteGif.exe").write_bytes(b"fake-exe")
    (bundle / "_internal" / "litegif" / "i18n" / "locales" / "pt-BR.json").write_text(
        '{"app.title": "LiteGif"}', encoding="utf-8"
    )
    (bundle / "_internal" / "litegif" / "i18n" / "locales" / "en.json").write_text(
        '{"app.title": "LiteGif"}', encoding="utf-8"
    )

    out_dir = tmp_path / "release"
    zip_path = mod.create_portable_zip(bundle, out_dir / "LiteGif-test-portable.zip")
    assert zip_path.is_file()
    assert list(out_dir.glob("*.tmp")) == []

    with zipfile.ZipFile(zip_path, "r") as zf:
        names = set(zf.namelist())
        assert "LiteGif/LiteGif.exe" in names
        assert "LiteGif/_internal/litegif/i18n/locales/pt-BR.json" in names
        assert "LiteGif/_internal/litegif/i18n/locales/en.json" in names


def test_verify_windows_installer_runs_silent_install_check_and_clean_uninstall(
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    mod = _load_script("verify_windows_installer.py")
    installer = tmp_path / f"LiteGif-{__version__}-windows-x64-setup.exe"
    installer.write_bytes(b"fake-setup")

    commands: list[list[str]] = []

    class _FakeCompleted:
        def __init__(self, rc: int = 0, stdout: str = "") -> None:
            self.returncode = rc
            self.stdout = stdout
            self.stderr = ""

    def _fake_run(cmd: list[str], **_kwargs: object) -> _FakeCompleted:
        commands.append(cmd)
        exe_arg = Path(cmd[0])
        if exe_arg == installer:
            dir_arg = next(a for a in cmd if a.startswith("/DIR="))
            target_dir = Path(dir_arg.split("=", 1)[1])
            target_dir.mkdir(parents=True, exist_ok=True)
            (target_dir / "LiteGif.exe").write_bytes(b"MZ")
            (target_dir / "unins000.exe").write_bytes(b"MZ")
            return _FakeCompleted(0)
        if exe_arg.name == "unins000.exe":
            for item in list(exe_arg.parent.iterdir()):
                item.unlink()
            exe_arg.parent.rmdir()
            return _FakeCompleted(0)
        return _FakeCompleted(0)

    def _fake_smoke(exe: Path, **_kwargs: object) -> _FakeCompleted:
        commands.append([str(exe), "--check"])
        return _FakeCompleted(0, f"LiteGif {__version__} check OK (lang=pt-BR)\n")

    monkeypatch.setattr(mod.subprocess, "run", _fake_run)
    monkeypatch.setattr(mod.build_bundle, "run_isolated_smoke_test", _fake_smoke)

    work_dir = tmp_path / "verify_work"
    result = mod.verify_windows_installer(
        installer,
        work_root=work_dir,
        uninstall_timeout=1.0,
        verify_sha256=False,
    )
    assert f"LiteGif {__version__} check OK" in result.smoke_output
    assert result.leftover_entries == ()
    assert not result.install_dir.exists()
    assert any("/VERYSILENT" in c and any(a.startswith("/DIR=") for a in c) for c in commands)
    assert any(c[-1] == "--check" for c in commands)
    assert any(Path(c[0]).name == "unins000.exe" and "/VERYSILENT" in c for c in commands)


def test_verify_windows_installer_fails_when_uninstall_leaves_orphans(
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    mod = _load_script("verify_windows_installer.py")
    installer = tmp_path / f"LiteGif-{__version__}-windows-x64-setup.exe"
    installer.write_bytes(b"fake-setup")

    class _FakeCompleted:
        def __init__(self, rc: int = 0, stdout: str = "") -> None:
            self.returncode = rc
            self.stdout = stdout
            self.stderr = ""

    def _fake_run(cmd: list[str], **_kwargs: object) -> _FakeCompleted:
        exe_arg = Path(cmd[0])
        if exe_arg == installer:
            dir_arg = next(a for a in cmd if a.startswith("/DIR="))
            target_dir = Path(dir_arg.split("=", 1)[1])
            target_dir.mkdir(parents=True, exist_ok=True)
            (target_dir / "LiteGif.exe").write_bytes(b"MZ")
            (target_dir / "unins000.exe").write_bytes(b"MZ")
            (target_dir / "orphan.dll").write_bytes(b"leftover")
            return _FakeCompleted(0)
        if exe_arg.name == "unins000.exe":
            (exe_arg.parent / "LiteGif.exe").unlink(missing_ok=True)
            exe_arg.unlink(missing_ok=True)
            return _FakeCompleted(0)
        return _FakeCompleted(0)

    monkeypatch.setattr(mod.subprocess, "run", _fake_run)
    monkeypatch.setattr(
        mod.build_bundle,
        "run_isolated_smoke_test",
        lambda _exe, **_kw: _FakeCompleted(0, f"LiteGif {__version__} check OK (lang=pt-BR)\n"),
    )

    with pytest.raises(RuntimeError, match="arquivos orfaos"):
        mod.verify_windows_installer(
            installer,
            work_root=tmp_path / "verify_orphan",
            uninstall_timeout=0.3,
            verify_sha256=False,
        )
