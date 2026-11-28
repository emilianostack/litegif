"""Garante 100% de paridade entre pt-BR e en (RNF-06)."""

from __future__ import annotations

import json
import re

from litegif.core.i18n import I18nService, detect_system_language, locales_directory

PLACEHOLDER_RE = re.compile(r"\{([a-zA-Z0-9_]+)\}")


def test_locales_have_exact_key_and_placeholder_parity() -> None:
    loc_dir = locales_directory()
    pt_br = json.loads((loc_dir / "pt-BR.json").read_text(encoding="utf-8"))
    en = json.loads((loc_dir / "en.json").read_text(encoding="utf-8"))

    assert set(pt_br.keys()) == set(en.keys())
    for key in pt_br:
        assert pt_br[key].strip(), f"Valor vazio em pt-BR para chave {key}"
        assert en[key].strip(), f"Valor vazio em en para chave {key}"
        assert set(PLACEHOLDER_RE.findall(pt_br[key])) == set(PLACEHOLDER_RE.findall(en[key])), (
            f"Placeholders diferentes na chave {key}"
        )


def test_system_language_detection_and_switching() -> None:
    assert detect_system_language("pt_BR") == "pt-BR"
    assert detect_system_language("pt-PT") == "pt-BR"
    assert detect_system_language("en_US") == "en"
    assert detect_system_language("fr_FR") == "en"

    i18n = I18nService(initial_language="pt-BR")
    events: list[str] = []
    i18n.subscribe(events.append)

    assert i18n.t("profile.light") == "Leve"
    i18n.set_language("en")
    assert i18n.t("profile.light") == "Light"
    assert events == ["en"]
