"""Excecoes de dominio traduziveis do LiteGif."""

from __future__ import annotations

from typing import Any


class LiteGifError(Exception):
    """Erro base com codigo de chave i18n e parametros opcionais."""

    def __init__(self, code: str, **params: Any) -> None:
        self.code = code
        self.params = params
        super().__init__(code)
