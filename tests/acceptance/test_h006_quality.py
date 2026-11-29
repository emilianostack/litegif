"""Testes de aceitacao da historia H-006 (RF-06, RNF-03, RNF-04 e RNF-06)."""

from __future__ import annotations

import gc
import hashlib
import json
import string
import threading
import time
import tkinter as tk
from collections.abc import Callable, Iterator, Sequence
from pathlib import Path
from typing import cast

import pytest
from PIL import Image, ImageDraw

from litegif.app import create_app_context
from litegif.core.annotations import Annotation
from litegif.core.capture import CaptureTargetService, RecordingController
from litegif.core.errors import LiteGifError
from litegif.core.gif_encoder import EncodeResult, GifEncoder
from litegif.core.i18n import SUPPORTED_LANGUAGES, locales_directory
from litegif.core.models import RecordingSession, Region
from litegif.core.profiles import ExportOptions, estimate_gif_size_bytes, resolve_export_settings
from litegif.core.session import SESSION_DIR_PREFIX, SessionManager
from litegif.core.timeline import TimelineState
from litegif.platform.contracts import MonitorInfo, PermissionStatus, WindowInfo
from litegif.ui.editor_view import EditorView
from litegif.ui.main_window import MainWindow


@pytest.fixture(autouse=True)
def _collect_tk_vars_on_main_thread() -> Iterator[None]:
    """Garante coleta de tk.Variable na main thread antes/depois de testes com Tk."""
    gc.collect()
    yield
    gc.collect()


class _StubCapturer:
    def list_monitors(self) -> list[MonitorInfo]:
        return [
            MonitorInfo(
                id=1,
                name="Monitor 1",
                region=Region(0, 0, 1280, 720),
                is_primary=True,
            )
        ]

    def grab(self, region: Region) -> Image.Image:
        return Image.new("RGB", (region.width, region.height), color=(40, 80, 120))


class _StubWindowProvider:
    def list_windows(self) -> list[WindowInfo]:
        return []


class _StubPermissionChecker:
    def check_screen_recording(self) -> PermissionStatus:
        return PermissionStatus(granted=True, message_key="")


def _new_host(tk_root: tk.Tk) -> tk.Tk:
    host = tk.Toplevel(tk_root)
    host.withdraw()
    return cast(tk.Tk, host)


def _leftover_session_dirs(temp_dir: Path) -> list[Path]:
    if not temp_dir.exists():
        return []
    return [
        p
        for p in temp_dir.iterdir()
        if p.is_dir() and p.name.startswith(SESSION_DIR_PREFIX)
    ]


def _placeholders(template: str) -> set[str]:
    names: set[str] = set()
    for _, field_name, _, _ in string.Formatter().parse(template):
        if field_name is not None:
            assert field_name.strip()
            names.add(field_name)
    return names


def _build_window(
    tk_root: tk.Tk,
    config_dir: Path,
    temp_dir: Path,
    *,
    confirm_discard=None,
    system_locale: str = "pt_BR",
) -> tuple[tk.Tk, MainWindow, SessionManager]:
    cap = _StubCapturer()
    ctx = create_app_context(config_dir, system_locale=system_locale, temp_dir=temp_dir)
    service = CaptureTargetService(
        screen_capturer=cap,
        window_provider=_StubWindowProvider(),
        permission_checker=_StubPermissionChecker(),
    )
    controller = RecordingController(
        screen_capturer=cap,
        session_manager=ctx.session_manager,
        fps=30,
        countdown_seconds=0,
        countdown_step_seconds=0.0,
    )
    host = _new_host(tk_root)
    window = MainWindow(
        root=host,
        i18n=ctx.i18n,
        settings_store=ctx.settings_store,
        settings=ctx.settings,
        capture_service=service,
        session_manager=ctx.session_manager,
        recording_controller=controller,
        confirm_discard=confirm_discard,
    )
    return host, window, ctx.session_manager


def _create_ui_reference_session(
    sm: SessionManager,
    *,
    frame_count: int = 15,
    width: int = 960,
    height: int = 540,
    step_ms: int = 67,
) -> RecordingSession:
    """Cria gravacao de referencia realista (tela com gradientes, cards e movimento)."""
    session = sm.create_session(width=width, height=height)
    for idx in range(frame_count):
        img = Image.new("RGB", (width, height), color=(245, 247, 250))
        draw = ImageDraw.Draw(img)
        # Barra superior + grade rica em cores para exercitar quantizacao/escala/dedup.
        draw.rectangle([0, 0, width, 48], fill=(30, 41, 59))
        for band in range(0, width, 16):
            r = (band * 3 + idx * 17) % 256
            g = (band * 5 + idx * 11) % 256
            b = (band * 7 + 80) % 256
            draw.rectangle([band, 60, band + 14, 180], fill=(r, g, b))
        # Elemento animado + alguns quadros quase identicos para deduplicacao.
        phase = idx // 2
        bx = 40 + phase * 65
        draw.rectangle([bx, 220, bx + 180, 360], fill=(37, 99, 235), outline=(15, 23, 42), width=3)
        draw.ellipse([bx + 30, 390, bx + 150, 500], fill=(239, 68, 68))
        try:
            sm.add_frame(session, img, timestamp_ms=idx * step_ms, duration_ms=step_ms)
        finally:
            img.close()
    sm.save_manifest(session)
    return session


def _create_colored_session(
    sm: SessionManager,
    colors: list[tuple[int, int, int]],
    *,
    width: int = 240,
    height: int = 160,
    step_ms: int = 100,
) -> RecordingSession:
    session = sm.create_session(width=width, height=height)
    for idx, color in enumerate(colors):
        img = Image.new("RGB", (width, height), color=color)
        try:
            sm.add_frame(session, img, timestamp_ms=idx * step_ms, duration_ms=step_ms)
        finally:
            img.close()
    sm.save_manifest(session)
    return session


def _wait_for_generation(host: tk.Tk, ev: EditorView, *, timeout_s: float = 15.0) -> None:
    deadline = time.monotonic() + timeout_s
    while time.monotonic() < deadline:
        ev.drain_encode_events()
        host.update_idletasks()
        if not ev.is_generating_gif and ev._encode_thread is None:
            ev.drain_encode_events()
            return
        time.sleep(0.02)
    raise AssertionError("Tempo esgotado aguardando termino da geracao de GIF")


def _hash_pngs(session: RecordingSession) -> dict[str, str]:
    return {
        p.name: hashlib.sha256(p.read_bytes()).hexdigest()
        for p in sorted(session.frames_dir.glob("*.png"))
    }


def _assert_valid_gif(path: Path) -> tuple[tuple[int, int], int]:
    assert path.exists()
    raw = path.read_bytes()
    assert raw[:6] in (b"GIF87a", b"GIF89a")
    with Image.open(path) as img:
        assert img.format == "GIF"
        return img.size, getattr(img, "n_frames", 1)


def test_ct_h006_01_profiles_apply_settings_and_show_size(
    isolated_config_dir: Path,
    tmp_path: Path,
    tk_root: tk.Tk,
) -> None:
    """CT-H-006-01 (CA-1): perfis Leve/Equilibrado/Alta aplicam parametros e mostram tamanho."""
    temp_dir = tmp_path / "sessions"
    temp_dir.mkdir()
    host, window, sm = _build_window(tk_root, isolated_config_dir, temp_dir)
    try:
        session = _create_colored_session(
            sm,
            [(220, 40, 40), (40, 220, 40), (40, 40, 220), (220, 220, 40)],
            width=400,
            height=240,
            step_ms=125,
        )
        window.open_editor_for_session(session)
        host.update_idletasks()
        ev = window.editor_view
        qp = ev.quality_panel

        # Estimativas para os 3 perfis: Leve < Equilibrado < Alta.
        estimates: dict[str, int] = {}
        for pid in ("light", "balanced", "high"):
            qp.select_profile(pid)
            assert ev.current_export_options().profile_id == pid
            assert qp._size_lbl.cget("text").startswith("Tamanho estimado:")
            settings = resolve_export_settings(ev.current_export_options())
            estimates[pid] = estimate_gif_size_bytes(
                session.width, session.height, 500, settings, frame_count=4
            )
            assert qp._size_bytes == estimates[pid]

        assert estimates["light"] < estimates["balanced"] < estimates["high"]

        # Gera GIF no perfil Leve e confirma troca de "Tamanho estimado" -> "Tamanho gerado".
        qp.select_profile("light")
        out_path = tmp_path / "profile_light.gif"
        assert ev.start_gif_generation(output_path=out_path) is True
        _wait_for_generation(host, ev)

        assert ev.last_encode_result is not None
        assert ev.last_encode_result.output_path == out_path
        assert ev.last_encode_result.size_bytes == out_path.stat().st_size
        assert qp._size_lbl.cget("text").startswith("Tamanho gerado:")
        size, frames = _assert_valid_gif(out_path)
        assert size == (240, 144)  # 400x240 * 0.60
        assert frames >= 1
    finally:
        window.close()
    assert _leftover_session_dirs(temp_dir) == []


def test_ct_h006_02_fps_and_scale_overrides_applied(
    isolated_config_dir: Path,
    tmp_path: Path,
    tk_root: tk.Tk,
) -> None:
    """CT-H-006-02 (CA-2): overrides de FPS e escala (50%, 75%, 100%) aplicados na geracao."""
    temp_dir = tmp_path / "sessions"
    temp_dir.mkdir()
    host, window, sm = _build_window(tk_root, isolated_config_dir, temp_dir)
    colors = [((i * 29) % 256, (i * 53) % 256, (i * 89) % 256) for i in range(15)]
    try:
        session = _create_colored_session(sm, colors, width=1000, height=600, step_ms=67)
        window.open_editor_for_session(session)
        host.update_idletasks()
        ev = window.editor_view
        qp = ev.quality_panel

        # Seleciona perfil Leve, mas aplica overrides: 50% de escala e 5 FPS.
        qp.select_profile("light")
        qp.set_fps_override(5)
        qp.set_scale_override(0.50)
        out_50 = tmp_path / "override_50_5fps.gif"
        assert ev.start_gif_generation(output_path=out_50) is True
        _wait_for_generation(host, ev)
        size_50, frames_5fps = _assert_valid_gif(out_50)
        assert size_50 == (500, 300)

        # Override 100% de escala e 15 FPS (sem max_width de 800 limitando).
        qp.select_profile("light")
        qp.set_fps_override(15)
        qp.set_scale_override(1.00)
        out_100 = tmp_path / "override_100_15fps.gif"
        assert ev.start_gif_generation(output_path=out_100) is True
        _wait_for_generation(host, ev)
        size_100, frames_15fps = _assert_valid_gif(out_100)
        assert size_100 == (1000, 600)
        assert frames_15fps > frames_5fps

        # Override 75% via selecao de combobox e volta para Padrao (None).
        qp._scale_combo.current(2)  # 75%
        qp._on_scale_selected(None)
        assert ev.current_export_options().scale_override == 0.75
        qp._scale_combo.current(0)  # Padrao
        qp._on_scale_selected(None)
        assert ev.current_export_options().scale_override is None
    finally:
        window.close()
    assert _leftover_session_dirs(temp_dir) == []


def test_ct_h006_03_rnf03_light_at_most_half_of_high(tmp_path: Path) -> None:
    """CT-H-006-03 (CA-3 / RNF-03): Leve <= 50% de Alta e todos os perfis geram GIF valido."""
    sm = SessionManager(base_temp_dir=tmp_path / "sessions")
    try:
        session = _create_ui_reference_session(sm, frame_count=15, width=960, height=540)
        encoder = GifEncoder()

        out_light = tmp_path / "ref_light.gif"
        out_balanced = tmp_path / "ref_balanced.gif"
        out_high = tmp_path / "ref_high.gif"

        res_light = encoder.encode(session, out_light, ExportOptions(profile_id="light"))
        res_balanced = encoder.encode(session, out_balanced, ExportOptions(profile_id="balanced"))
        res_high = encoder.encode(session, out_high, ExportOptions(profile_id="high"))

        _assert_valid_gif(out_light)
        _assert_valid_gif(out_balanced)
        _assert_valid_gif(out_high)

        assert res_light.size_bytes < res_balanced.size_bytes < res_high.size_bytes
        assert res_light.size_bytes <= res_high.size_bytes * 0.50
    finally:
        sm.cleanup_all_active()


def test_ct_h006_04_cancel_generation_in_encoder_and_ui(
    isolated_config_dir: Path,
    tmp_path: Path,
    tk_root: tk.Tk,
) -> None:
    """CT-H-006-04 (CA-4 / RNF-04): cancelar no encoder e na UI sem travar nem deixar parcial."""
    temp_dir = tmp_path / "sessions"
    temp_dir.mkdir()
    host, window, sm = _build_window(tk_root, isolated_config_dir, temp_dir)
    colors = [((i * 37) % 256, 90, 170) for i in range(10)]
    try:
        session = _create_colored_session(sm, colors, width=200, height=120, step_ms=100)

        # Parte 1: cancelamento cooperativo direto no GifEncoder no meio do loop.
        cancel_ev = threading.Event()
        out_direct = tmp_path / "direct_cancelled.gif"
        progress_calls: list[float] = []

        def _on_prog(frac: float) -> None:
            progress_calls.append(frac)
            if len(progress_calls) >= 2:
                cancel_ev.set()

        direct_res = GifEncoder().encode(
            session,
            out_direct,
            ExportOptions(profile_id="high"),
            cancel_event=cancel_ev,
            on_progress=_on_prog,
        )
        assert direct_res.cancelled is True
        assert direct_res.output_path is None
        assert not out_direct.exists()
        assert not out_direct.with_name(out_direct.name + ".tmp").exists()

        # Parte 2: cancelamento via UI (EditorView + QualityPanel) sem travar a interface.
        window.open_editor_for_session(session)
        host.update_idletasks()
        ev = window.editor_view
        qp = ev.quality_panel

        worker_started = threading.Event()
        real_encoder = GifEncoder()

        class _PausingEncoder(GifEncoder):
            def encode(
                self,
                sess: RecordingSession,
                output_path: Path,
                options: ExportOptions | None = None,
                *,
                timeline: TimelineState | None = None,
                annotations: Sequence[Annotation] = (),
                cancel_event: threading.Event | None = None,
                on_progress: Callable[[float], None] | None = None,
            ) -> EncodeResult:
                if on_progress is not None:
                    on_progress(0.25)
                worker_started.set()
                if cancel_event is not None:
                    cancel_event.wait(timeout=3.0)
                return real_encoder.encode(
                    sess,
                    output_path,
                    options,
                    timeline=timeline,
                    annotations=annotations,
                    cancel_event=cancel_event,
                    on_progress=on_progress,
                )

        ev._gif_encoder = _PausingEncoder()
        out_ui = tmp_path / "ui_cancelled.gif"
        assert ev.start_gif_generation(output_path=out_ui) is True
        assert worker_started.wait(timeout=3.0)
        assert ev.is_generating_gif is True
        assert not qp._cancel_btn.instate(["disabled"])
        assert qp._generate_btn.instate(["disabled"])

        ev.cancel_gif_generation(wait=True)
        host.update_idletasks()

        assert ev.is_generating_gif is False
        assert ev.last_encode_result is None
        assert not out_ui.exists()
        assert not out_ui.with_name(out_ui.name + ".tmp").exists()
        assert qp._status_lbl.cget("text") == "Geração cancelada"
        assert qp._cancel_btn.instate(["disabled"])
        assert not qp._generate_btn.instate(["disabled"])

        # Nova geracao apos cancelamento funciona normalmente.
        ev._gif_encoder = real_encoder
        out_ok = tmp_path / "after_cancel.gif"
        assert ev.start_gif_generation(output_path=out_ok) is True
        _wait_for_generation(host, ev)
        assert ev.last_encode_result is not None
        _assert_valid_gif(out_ok)
    finally:
        window.close()
    assert _leftover_session_dirs(temp_dir) == []


def test_ct_h006_05_gif_respects_cuts_and_annotations(
    isolated_config_dir: Path,
    tmp_path: Path,
    tk_root: tk.Tk,
) -> None:
    """CT-H-006-05 (Integracao): GIF gerado omite trechos cortados e renderiza anotacao no tempo."""
    temp_dir = tmp_path / "sessions"
    temp_dir.mkdir()
    host, window, sm = _build_window(tk_root, isolated_config_dir, temp_dir)
    # 5 quadros distintos (200 ms cada -> 0, 200, 400, 600, 800).
    colors = [
        (200, 20, 20),  # q1 (0..200) -> cortado pelo trim
        (20, 180, 20),  # q2 (200..400) -> mantido, sem anotacao
        (20, 20, 200),  # q3 (400..600) -> removido no meio
        (20, 20, 20),   # q4 (600..800) -> mantido, COM anotacao amarela no centro
        (180, 180, 20),  # q5 (800..1000) -> cortado pelo trim
    ]
    try:
        session = _create_colored_session(sm, colors, width=200, height=120, step_ms=200)
        window.open_editor_for_session(session)
        host.update_idletasks()
        ev = window.editor_view

        # Trim [200, 800) + remove q3 [400, 600) -> restam apenas q2 (200ms) e q4 (600ms).
        assert ev.apply_trim(200, 800) is True
        ev.set_cut_selection(400, 600)
        assert ev.remove_selected_segment() is True

        # Adiciona retangulo amarelo apenas em [600, 800] (so no q4).
        ann = ev.add_rect_annotation()
        assert ann is not None
        ev._ann_color_var.set("Amarelo")
        ev._ann_full_gif_var.set(False)
        ev._on_full_gif_toggled()
        ev._ann_start_var.set("0.6")
        ev._ann_end_var.set("0.8")
        assert ev.apply_annotation_properties() is True

        ev.quality_panel.select_profile("high")
        out_path = tmp_path / "cuts_and_ann.gif"
        assert ev.start_gif_generation(output_path=out_path) is True
        _wait_for_generation(host, ev)

        _size, n_frames = _assert_valid_gif(out_path)
        assert n_frames == 2

        with Image.open(out_path) as gif:
            gif.seek(0)
            f0 = gif.convert("RGB")
            # Quadro 0 e q2 (verde uniforme sem anotacao).
            colors_f0 = f0.getcolors(maxcolors=256)
            assert colors_f0 is not None and len(colors_f0) == 1
            r0, g0, b0 = f0.getpixel((10, 10))
            assert g0 > r0 and g0 > b0

            gif.seek(1)
            f1 = gif.convert("RGB")
            # Quadro 1 e q4 (fundo escuro + retangulo amarelo -> multiplas cores).
            colors_f1 = f1.getcolors(maxcolors=256)
            assert colors_f1 is None or len(colors_f1) > 1
    finally:
        window.close()
    assert _leftover_session_dirs(temp_dir) == []


def test_ct_h006_06_single_frame_empty_and_validation_errors(tmp_path: Path) -> None:
    """CT-H-006-06 (Limites/Erro): 1 quadro ok; 0 quadros, erro de disco e overrides falham."""
    sm = SessionManager(base_temp_dir=tmp_path / "sessions")
    encoder = GifEncoder()
    try:
        # 1) Sessao com 1 unico quadro gera GIF valido.
        s1 = _create_colored_session(sm, [(10, 120, 200)], width=160, height=90, step_ms=200)
        out1 = tmp_path / "single.gif"
        res1 = encoder.encode(s1, out1, ExportOptions(profile_id="light"))
        assert res1.frame_count == 1
        _assert_valid_gif(out1)

        # 2) Sessao vazia (0 quadros) levanta error.timeline.empty.
        s0 = sm.create_session(width=160, height=90)
        sm.save_manifest(s0)
        with pytest.raises(LiteGifError) as exc_empty:
            encoder.encode(s0, tmp_path / "empty.gif")
        assert exc_empty.value.code == "error.timeline.empty"

        # 3) Erro de escrita em disco (destino e um diretorio) levanta error.save.failed sem .tmp.
        bad_target = tmp_path / "dir_as_file.gif"
        bad_target.mkdir()
        with pytest.raises(LiteGifError) as exc_save:
            encoder.encode(s1, bad_target)
        assert exc_save.value.code == "error.save.failed"
        assert not bad_target.with_name(bad_target.name + ".tmp").exists()

        # 4) Perfil e overrides invalidos levantam ValueError.
        with pytest.raises(ValueError):
            resolve_export_settings(ExportOptions(profile_id="ultra"))
        with pytest.raises(ValueError):
            resolve_export_settings(ExportOptions(fps_override=60))
        with pytest.raises(ValueError):
            resolve_export_settings(ExportOptions(scale_override=0.33))
    finally:
        sm.cleanup_all_active()


def test_ct_h006_07_atomic_write_non_destructive_and_cleanup(
    isolated_config_dir: Path,
    tmp_path: Path,
    tk_root: tk.Tk,
) -> None:
    """CT-H-006-07 (RNF-04): escrita atomica preserva destino anterior, PNGs intactos e limpa."""
    temp_dir = tmp_path / "sessions"
    temp_dir.mkdir()
    host, window, sm = _build_window(
        tk_root,
        isolated_config_dir,
        temp_dir,
        confirm_discard=lambda _t, _m: True,
    )
    try:
        session = _create_colored_session(sm, [(20, 40, 60), (80, 100, 120)], step_ms=150)
        before_hashes = _hash_pngs(session)

        # Arquivo destino pre-existente nao e corrompido se uma nova codificacao for cancelada.
        dest = tmp_path / "existing.gif"
        dest.write_bytes(b"GIF89a-original-content")
        cancel_ev = threading.Event()
        cancel_ev.set()
        res = GifEncoder().encode(session, dest, cancel_event=cancel_ev)
        assert res.cancelled is True
        assert dest.read_bytes() == b"GIF89a-original-content"
        assert not dest.with_name(dest.name + ".tmp").exists()

        # Geracao completa nao altera PNGs originais; descarte limpa tudo.
        window.open_editor_for_session(session)
        host.update_idletasks()
        ev = window.editor_view
        assert ev.start_gif_generation() is True
        _wait_for_generation(host, ev)

        assert _hash_pngs(session) == before_hashes
        assert ev.request_discard() is True
        assert _leftover_session_dirs(temp_dir) == []
    finally:
        window.close()
    assert _leftover_session_dirs(temp_dir) == []


def test_ct_h006_08_live_language_switch_quality_panel(
    isolated_config_dir: Path,
    tmp_path: Path,
    tk_root: tk.Tk,
) -> None:
    """CT-H-006-08 (RF-06/RF-08/RNF-06): troca PT-BR/EN atualiza QualityPanel preservando estado."""
    temp_dir = tmp_path / "sessions"
    temp_dir.mkdir()
    host, window, sm = _build_window(tk_root, isolated_config_dir, temp_dir, system_locale="pt_BR")
    try:
        session = _create_colored_session(sm, [(50, 50, 50), (90, 90, 90)], step_ms=150)
        window.open_editor_for_session(session)
        ev = window.editor_view
        qp = ev.quality_panel

        qp.select_profile("light")
        qp.set_fps_override(None)
        qp.set_scale_override(0.75)
        qp.set_cancelled()
        host.update()

        assert qp.cget("text") == "Qualidade e leveza do GIF"
        assert qp._light_radio.cget("text") == "Leve"
        assert qp._balanced_radio.cget("text") == "Equilibrado"
        assert qp._high_radio.cget("text") == "Alta"
        assert qp._fps_var.get() == "Padrão"
        assert qp._scale_var.get() == "75%"
        assert qp._generate_btn.cget("text") == "Gerar GIF"
        assert qp._cancel_btn.cget("text") == "Cancelar geração"
        assert qp._status_lbl.cget("text") == "Geração cancelada"

        # Alterna ao vivo para English preservando perfil e overrides.
        window.select_language("English")
        host.update()

        assert qp.cget("text") == "GIF quality and size"
        assert qp._light_radio.cget("text") == "Light"
        assert qp._balanced_radio.cget("text") == "Balanced"
        assert qp._high_radio.cget("text") == "High"
        assert qp._fps_var.get() == "Auto"
        assert qp._scale_var.get() == "75%"
        assert qp._generate_btn.cget("text") == "Generate GIF"
        assert qp._cancel_btn.cget("text") == "Cancel generation"
        assert qp._status_lbl.cget("text") == "Generation cancelled"
        assert ev.current_export_options() == ExportOptions(
            profile_id="light", fps_override=None, scale_override=0.75
        )

        # Volta para Portugues (Brasil).
        window.select_language("Português (Brasil)")
        host.update()
        assert qp.cget("text") == "Qualidade e leveza do GIF"
        assert qp._fps_var.get() == "Padrão"
    finally:
        window.close()
    assert _leftover_session_dirs(temp_dir) == []


def test_ct_h006_09_rnf06_quality_i18n_parity() -> None:
    """CT-H-006-09 (RNF-06): paridade 100% pt-BR/en nas chaves de qualidade e geracao de GIF."""
    loc_dir = locales_directory()
    catalogs = {
        lang: json.loads((loc_dir / f"{lang}.json").read_text(encoding="utf-8"))
        for lang in SUPPORTED_LANGUAGES
    }
    pt_br = catalogs["pt-BR"]
    en = catalogs["en"]

    assert set(pt_br.keys()) == set(en.keys())
    required_keys = {
        "profile.light",
        "profile.balanced",
        "profile.high",
        "editor.quality.section",
        "editor.quality.profile_label",
        "editor.quality.fps_label",
        "editor.quality.scale_label",
        "editor.quality.auto",
        "editor.quality.size_estimated",
        "editor.quality.size_generated",
        "editor.quality.generate_btn",
        "editor.quality.cancel_btn",
        "editor.quality.generating",
        "editor.quality.cancelled",
        "error.save.failed",
    }
    assert required_keys.issubset(pt_br.keys())
    for key in required_keys:
        assert pt_br[key].strip()
        assert en[key].strip()
        assert _placeholders(pt_br[key]) == _placeholders(en[key])


def test_ct_b012_01_edits_after_generate_invalidate_result_and_restore_estimate(
    isolated_config_dir: Path,
    tmp_path: Path,
    tk_root: tk.Tk,
) -> None:
    """CT-B-012-01 (B-012): editar cortes ou anotacoes invalida resultado e volta para estimado."""
    temp_dir = tmp_path / "sessions"
    temp_dir.mkdir()
    host, window, sm = _build_window(tk_root, isolated_config_dir, temp_dir, system_locale="pt_BR")
    try:
        session = _create_colored_session(
            sm,
            [(220, 40, 40), (40, 220, 40), (40, 40, 220), (220, 220, 40), (120, 60, 180)],
            width=200,
            height=120,
            step_ms=150,
        )
        window.open_editor_for_session(session)
        host.update_idletasks()
        ev = window.editor_view
        qp = ev.quality_panel

        def _gen() -> None:
            assert ev.start_gif_generation() is True
            _wait_for_generation(host, ev)
            assert ev.last_encode_result is not None
            assert qp._size_lbl.cget("text").startswith("Tamanho gerado:")

        # 1) Corte (trim) invalida last_encode_result e volta para Tamanho estimado.
        _gen()
        assert ev.apply_trim(150, 750) is True
        assert ev.last_encode_result is None
        assert qp._size_lbl.cget("text").startswith("Tamanho estimado:")

        # 2) Salvar GIF exibe feedback; adicionar anotacao limpa feedback e invalida resultado.
        saved_path = tmp_path / "b012_saved.gif"
        ev._ask_save_path = lambda _i, _n: str(saved_path)
        assert ev.save_gif() is True
        _wait_for_generation(host, ev)
        assert "GIF salvo em" in qp._status_lbl.cget("text")

        ann = ev.add_rect_annotation()
        assert ann is not None
        assert ev.last_encode_result is None
        assert qp._size_lbl.cget("text").startswith("Tamanho estimado:")
        assert qp._status_lbl.cget("text") == ""

        # 3) Erro de validacao nao invalida resultado gerado; mover e remover anotacao invalidam.
        _gen()
        assert ev.add_text_annotation("   ") is None
        assert ev.last_encode_result is not None
        assert qp._size_lbl.cget("text").startswith("Tamanho gerado:")

        assert ev.move_selected_annotation(12, 8) is not None
        assert ev.last_encode_result is None
        assert qp._size_lbl.cget("text").startswith("Tamanho estimado:")

        _gen()
        assert ev.remove_selected_annotation() is True
        assert ev.last_encode_result is None
        assert qp._size_lbl.cget("text").startswith("Tamanho estimado:")
    finally:
        window.close()
    assert _leftover_session_dirs(temp_dir) == []
