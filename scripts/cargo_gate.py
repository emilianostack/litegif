"""Cross-platform Cargo quality gate runner for LiteGif (devtool portao integration).

Uses only the Python standard library and enforces CARGO_BUILD_JOBS=4 by default
to keep memory usage low on 8 GB RAM machines.
"""

from __future__ import annotations

import argparse
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def _prepend_path(env: dict[str, str], directory: Path) -> None:
    dir_str = str(directory)
    current = env.get("PATH", "")
    parts = current.split(os.pathsep) if current else []
    if dir_str not in parts:
        env["PATH"] = dir_str + (os.pathsep + current if current else "")


def _configure_windows_gnu_toolchain(env: dict[str, str]) -> None:
    if os.name != "nt":
        return

    legacy_shim_dir = ROOT / "target" / "llvm-shims"
    if legacy_shim_dir.exists():
        shutil.rmtree(legacy_shim_dir, ignore_errors=True)

    # Crates that use raw-dylib (e.g. webbrowser via windows-link) need a dlltool able to
    # assemble import stubs. The rustup self-contained dlltool has no `as` and fails, so prefer
    # llvm-dlltool from llvm-mingw (kept OFF the PATH so its clang does not become the linker).
    custom = env.get("LITEGIF_DLLTOOL") or ""
    if not custom:
        local = os.environ.get("LOCALAPPDATA", "")
        for folder in ("llvm-mingw-tools", "llvm-mingw"):
            cand = Path(local) / "Programs" / folder / "bin" / "x86_64-w64-mingw32-dlltool.exe"
            if local and cand.is_file():
                custom = str(cand)
                break
    if custom and Path(custom).is_file():
        key = "CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUSTFLAGS"
        flag = f"-Cdlltool={Path(custom).as_posix()}"
        if flag not in env.get(key, ""):
            env[key] = (env.get(key, "") + " " + flag).strip()
        return

    if shutil.which("dlltool", path=env.get("PATH")):
        return

    rustc = shutil.which("rustc", path=env.get("PATH"))
    if not rustc:
        return

    vv = subprocess.run(
        [rustc, "-vV"],
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
        env=env,
        check=False,
    )
    if "x86_64-pc-windows-gnu" not in (vv.stdout or ""):
        return

    sr = subprocess.run(
        [rustc, "--print", "sysroot"],
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
        env=env,
        check=False,
    )
    sysroot_str = (sr.stdout or "").strip()
    if sr.returncode != 0 or not sysroot_str:
        return

    sc_dir = Path(sysroot_str) / "lib" / "rustlib" / "x86_64-pc-windows-gnu" / "bin" / "self-contained"
    if (sc_dir / "dlltool.exe").is_file():
        _prepend_path(env, sc_dir)


def resolve_cargo_env() -> tuple[str, dict[str, str]]:
    """Locate the cargo executable and prepare a safe build environment."""
    env = os.environ.copy()
    cargo_bin_dir = Path.home() / ".cargo" / "bin"
    if cargo_bin_dir.is_dir():
        _prepend_path(env, cargo_bin_dir)

    cargo_exe_name = "cargo.exe" if os.name == "nt" else "cargo"
    cargo_path = shutil.which("cargo", path=env.get("PATH"))
    if not cargo_path:
        candidate = cargo_bin_dir / cargo_exe_name
        if candidate.is_file():
            cargo_path = str(candidate)

    if not cargo_path:
        raise FileNotFoundError(
            "Cargo executable not found in PATH or ~/.cargo/bin. Install Rust via rustup."
        )

    env.setdefault("CARGO_BUILD_JOBS", "4")
    _configure_windows_gnu_toolchain(env)
    return cargo_path, env


def run_cmd(cmd: list[str], env: dict[str, str]) -> None:
    """Run a command in the repository root and fail fast on non-zero exit."""
    printable = " ".join(cmd)
    print(f"[cargo_gate] $ {printable}", flush=True)
    completed = subprocess.run(cmd, cwd=ROOT, env=env, check=False)
    if completed.returncode != 0:
        raise SystemExit(completed.returncode)


def resolve_debug_binary(env: dict[str, str]) -> Path:
    """Resolve the compiled debug binary path respecting CARGO_TARGET_DIR if set."""
    target_root = Path(env.get("CARGO_TARGET_DIR", str(ROOT / "target")))
    if not target_root.is_absolute():
        target_root = ROOT / target_root
    bin_name = "litegif.exe" if os.name == "nt" else "litegif"
    return target_root / "debug" / bin_name


def step_instalar(cargo: str, env: dict[str, str]) -> None:
    lockfile = ROOT / "Cargo.lock"
    if lockfile.is_file():
        run_cmd([cargo, "fetch", "--locked"], env)
    else:
        run_cmd([cargo, "fetch"], env)


def step_lint(cargo: str, env: dict[str, str]) -> None:
    run_cmd([cargo, "fmt", "--all", "--", "--check"], env)
    run_cmd([cargo, "clippy", "--workspace", "--all-targets", "--", "-D", "warnings"], env)


def step_teste(cargo: str, env: dict[str, str]) -> None:
    run_cmd([cargo, "test", "--workspace", "--lib", "--bins"], env)


def step_build(cargo: str, env: dict[str, str]) -> None:
    run_cmd([cargo, "build", "--workspace", "--bins"], env)
    binary = resolve_debug_binary(env)
    if not binary.is_file():
        print(f"ERRO: binario compilado nao encontrado em {binary}", file=sys.stderr)
        raise SystemExit(1)

    with tempfile.TemporaryDirectory(prefix="litegif-gate-cfg-") as tmp_cfg:
        check_env = env.copy()
        check_env["LITEGIF_CONFIG_DIR"] = tmp_cfg
        print(f"[cargo_gate] $ {binary} --check", flush=True)
        proc = subprocess.run(
            [str(binary), "--check"],
            cwd=ROOT,
            env=check_env,
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            check=False,
        )
        output = (proc.stdout or "").strip()
        if proc.returncode != 0 or "check OK" not in output:
            sys.stderr.write(proc.stdout or "")
            sys.stderr.write(proc.stderr or "")
            print(
                f"ERRO: falha no smoke check do binario (exit={proc.returncode}, out={output!r})",
                file=sys.stderr,
            )
            raise SystemExit(proc.returncode or 1)
        print(f"[cargo_gate] {output}", flush=True)


def step_aceitacao(cargo: str, env: dict[str, str]) -> None:
    run_cmd([cargo, "test", "--workspace", "--tests"], env)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="LiteGif Cargo quality gate runner.")
    parser.add_argument(
        "step",
        choices=("instalar", "lint", "teste", "build", "aceitacao"),
        help="Quality gate step to execute.",
    )
    args = parser.parse_args(argv)

    try:
        cargo, env = resolve_cargo_env()
    except FileNotFoundError as exc:
        print(f"ERRO: {exc}", file=sys.stderr)
        return 1

    dispatch = {
        "instalar": step_instalar,
        "lint": step_lint,
        "teste": step_teste,
        "build": step_build,
        "aceitacao": step_aceitacao,
    }
    dispatch[args.step](cargo, env)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
