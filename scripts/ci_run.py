"""Executa um comando no CI e, se falhar, publica o final da saida como anotacao `::error::`.

Anotacoes ficam visiveis publicamente na API de check-runs (os logs completos exigem login),
o que facilita diagnosticar falhas especificas de Linux/macOS sem acesso ao runner.

Uso: python3 scripts/ci_run.py -- <comando> [args...]
"""

from __future__ import annotations

import subprocess
import sys
from collections import deque

TAIL_LINES = 80
MAX_CHARS = 3500


def _escape(text: str) -> str:
    return text.replace("%", "%25").replace("\r", "").replace("\n", "%0A")


def main(argv: list[str]) -> int:
    if argv and argv[0] == "--":
        argv = argv[1:]
    if not argv:
        print("uso: ci_run.py -- <comando> [args...]", file=sys.stderr)
        return 2
    tail: deque[str] = deque(maxlen=TAIL_LINES)
    errors: list[str] = []
    proc = subprocess.Popen(argv, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True,
                            encoding="utf-8", errors="replace", bufsize=1)
    assert proc.stdout is not None
    context = 0
    for line in proc.stdout:
        sys.stdout.write(line)
        sys.stdout.flush()
        text = line.rstrip("\n")
        tail.append(text)
        if text.lstrip().startswith(("error", "Error", "Traceback", "RuntimeError")):
            context = 12  # linha do erro + contexto (arquivo:linha e trecho do rustc)
        if context and len(errors) < 120:
            errors.append(text)
            context -= 1
    code = proc.wait()
    if code != 0:
        summary = "\n".join(errors)
        body = (summary + "\n----- final -----\n" if summary else "") + "\n".join(tail)
        title = " ".join(argv)[:120].replace(":", " ").replace(",", " ")
        print(f"::error title=falhou ({code}) {title}::{_escape(body[-MAX_CHARS:])}")
    return code


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
