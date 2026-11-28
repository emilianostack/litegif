"""Verificacao rapida de build para o portao de qualidade (dev/qa/release)."""

from __future__ import annotations

import compileall
import json
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SRC_DIR = ROOT / "src"
TESTS_DIR = ROOT / "tests"
LOCALES_DIR = SRC_DIR / "litegif" / "i18n" / "locales"
SPEC_FILE = ROOT / "packaging" / "litegif.spec"


def main() -> int:
    print("1/3 Compilando bytecode Python...")
    ok_src = compileall.compile_dir(str(SRC_DIR), quiet=1, force=False)
    ok_tests = compileall.compile_dir(str(TESTS_DIR), quiet=1, force=False)
    if not (ok_src and ok_tests):
        print("ERRO: falha ao compilar arquivos Python.", file=sys.stderr)
        return 1

    print("2/3 Validando recursos de internacionalizacao e especificacao de empacotamento...")
    for locale in ("pt-BR.json", "en.json"):
        path = LOCALES_DIR / locale
        if not path.exists():
            print(f"ERRO: arquivo de idioma ausente: {path}", file=sys.stderr)
            return 1
        data = json.loads(path.read_text(encoding="utf-8"))
        if not isinstance(data, dict) or not data:
            print(f"ERRO: arquivo de idioma invalido ou vazio: {path}", file=sys.stderr)
            return 1

    if not SPEC_FILE.exists():
        print(f"ERRO: arquivo de empacotamento ausente: {SPEC_FILE}", file=sys.stderr)
        return 1

    print("3/3 Executando smoke test headless do ponto de entrada...")
    res = subprocess.run(
        [sys.executable, "-m", "litegif", "--check"],
        cwd=ROOT,
        capture_output=True,
        text=True,
        check=False,
    )
    if res.returncode != 0:
        print(res.stdout)
        print(res.stderr, file=sys.stderr)
        return res.returncode

    print(res.stdout.strip())
    print("OK build_check concluido com sucesso.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
