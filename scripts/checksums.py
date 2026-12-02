"""Geracao e verificacao de checksums SHA-256 para artefatos de release."""

from __future__ import annotations

import argparse
import hashlib
import sys
from collections.abc import Sequence
from pathlib import Path

CHUNK_SIZE = 65536


def sha256_file(path: Path) -> str:
    """Calcula o digest SHA-256 hexadecimal minusculo de um arquivo."""
    digest = hashlib.sha256()
    with Path(path).open("rb") as fh:
        while True:
            chunk = fh.read(CHUNK_SIZE)
            if not chunk:
                break
            digest.update(chunk)
    return digest.hexdigest()


def generate_checksums(files: Sequence[Path], output_path: Path) -> dict[str, str]:
    """Gera arquivo SHA256SUMS.txt no formato `<hash>  <nome>` ordenado por nome."""
    resolved = [Path(f) for f in files]
    for item in resolved:
        if not item.is_file():
            raise FileNotFoundError(f"Artefato nao encontrado para checksum: {item}")

    entries: list[tuple[str, str]] = []
    for item in sorted(resolved, key=lambda p: p.name):
        entries.append((item.name, sha256_file(item)))

    out = Path(output_path)
    out.parent.mkdir(parents=True, exist_ok=True)
    lines = [f"{digest}  {name}\n" for name, digest in entries]
    out.write_text("".join(lines), encoding="utf-8", newline="\n")
    return dict(entries)


def verify_checksums(checksum_file: Path, base_dir: Path | None = None) -> list[str]:
    """Valida todos os arquivos listados em um arquivo SHA256SUMS.txt.

    Retorna lista vazia se todos conferirem, ou lista de mensagens de erro.
    """
    cs_path = Path(checksum_file)
    if not cs_path.is_file():
        return [f"Arquivo de checksum nao encontrado: {cs_path}"]

    root = Path(base_dir) if base_dir is not None else cs_path.parent
    errors: list[str] = []
    parsed_any = False

    for line_no, raw_line in enumerate(cs_path.read_text(encoding="utf-8").splitlines(), start=1):
        line = raw_line.strip()
        if not line:
            continue
        parsed_any = True
        parts = line.split(maxsplit=1)
        if len(parts) != 2:
            errors.append(f"Linha {line_no} malformada em {cs_path.name}: {raw_line!r}")
            continue
        expected_hash, filename = parts[0].lower(), parts[1].lstrip("*").strip()
        if len(expected_hash) != 64 or any(c not in "0123456789abcdef" for c in expected_hash):
            errors.append(f"Hash SHA-256 invalido na linha {line_no}: {expected_hash!r}")
            continue
        target = root / filename
        if not target.is_file():
            errors.append(f"Arquivo ausente: {filename}")
            continue
        actual_hash = sha256_file(target)
        if actual_hash != expected_hash:
            errors.append(
                f"Checksum divergente para {filename}: "
                f"esperado {expected_hash}, obtido {actual_hash}"
            )

    if not parsed_any:
        errors.append(f"Arquivo de checksum vazio: {cs_path.name}")
    return errors


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Gera ou verifica SHA256SUMS.txt de release.")
    parser.add_argument(
        "--output",
        type=Path,
        default=None,
        help="Caminho do arquivo SHA256SUMS.txt a gerar.",
    )
    parser.add_argument(
        "--verify",
        type=Path,
        default=None,
        help="Verifica integridade a partir de um SHA256SUMS.txt existente.",
    )
    parser.add_argument(
        "files",
        nargs="*",
        type=Path,
        help="Arquivos de artefato para incluir no SHA256SUMS.txt.",
    )
    args = parser.parse_args(argv)

    if args.verify is not None:
        errors = verify_checksums(args.verify)
        if errors:
            for err in errors:
                print(f"ERRO: {err}", file=sys.stderr)
            return 1
        print(f"OK checksums verificados: {args.verify}")
        return 0

    if not args.files or args.output is None:
        parser.error("Informe --output e pelo menos um arquivo, ou use --verify.")

    mapping = generate_checksums(args.files, args.output)
    print(f"OK {len(mapping)} checksums gravados em {args.output}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
