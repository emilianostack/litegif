"""Testes de aceitacao da historia H-001 (RF-01, RNF-05 e RNF-06)."""

from __future__ import annotations

import json
import string
import tkinter as tk
from pathlib import Path
from typing import cast

import pytest
from PIL import Image

from litegif.app import create_app_context
from litegif.core.capture import CaptureTargetService
from litegif.core.i18n import SUPPORTED_LANGUAGES, locales_directory
from litegif.core.models import CaptureMode, CaptureTarget, Region
from litegif.platform.contracts import MonitorInfo, PermissionStatus, WindowInfo
from litegif.platform.macos_os import MacOSPermissionChecker
from litegif.ui.area_overlay import (
    AreaSelectionOverlay,
    format_dimensions,
    format_tk_geometry,
    normalize_drag_rectangle,
)
from litegif.ui.main_window import MainWindow


class _FakeScreenCapturer:
    def __init__(
        self,
        monitors: list[MonitorInfo],
        virtual_bounds: Region | None = None,
    ) -> None:
        self._monitors = monitors
        self._virtual_bounds = virtual_bounds

    def list_monitors(self) -> list[MonitorInfo]:
        return list(self._monitors)

    def virtual_desktop_region(self) -> Region:
        if self._virtual_bounds is not None:
            return self._virtual_bounds
        if not self._monitors:
            return Region(0, 0, 1280, 720)
        left = min(m.region.left for m in self._monitors)
        top = min(m.region.top for m in self._monitors)
        right = max(m.region.left + m.region.width for m in self._monitors)
        bottom = max(m.region.top + m.region.height for m in self._monitors)
        return Region(left=left, top=top, width=right - left, height=bottom - top)

    def grab(self, region: Region) -> Image.Image:
        return Image.new("RGB", (region.width, region.height))


class _FakeWindowProvider:
    def __init__(self, windows: list[WindowInfo]) -> None:
        self._windows = windows

    def list_windows(self) -> list[WindowInfo]:
        return list(self._windows)


class _FakePermissionChecker:
    def __init__(self, granted: bool = True) -> None:
        self.granted = granted

    def check_screen_recording(self) -> PermissionStatus:
        if self.granted:
            return PermissionStatus(granted=True, message_key="")
        return PermissionStatus(granted=False, message_key="error.permission.screen_recording")


def _new_host(tk_root: tk.Tk) -> tk.Tk:
    host = tk.Toplevel(tk_root)
    host.withdraw()
    return cast(tk.Tk, host)


def _placeholders(template: str) -> set[str]:
    names: set[str] = set()
    for _, field_name, _, _ in string.Formatter().parse(template):
        if field_name is not None:
            assert field_name.strip()
            names.add(field_name)
    return names


def _build_main_window(
    tk_root: tk.Tk,
    config_dir: Path,
    *,
    monitors: list[MonitorInfo] | None = None,
    windows: list[WindowInfo] | None = None,
    permission_granted: bool = True,
    system_locale: str = "pt_BR",
) -> tuple[tk.Tk, MainWindow, CaptureTargetService, _FakePermissionChecker]:
    mons = (
        monitors
        if monitors is not None
        else [
            MonitorInfo(
                id=1,
                name="Monitor 1",
                region=Region(0, 0, 1920, 1080),
                is_primary=True,
            ),
            MonitorInfo(
                id=2,
                name="Monitor 2",
                region=Region(-1920, -200, 1920, 1080),
                is_primary=False,
            ),
        ]
    )
    wins = (
        windows
        if windows is not None
        else [
            WindowInfo(id=101, title="Editor — Código.py", region=Region(100, 100, 800, 600)),
            WindowInfo(id=102, title="Navegador", region=Region(50, 50, 1200, 800)),
            WindowInfo(id=103, title="Navegador", region=Region(-1400, 40, 900, 700)),
        ]
    )
    perm = _FakePermissionChecker(granted=permission_granted)
    service = CaptureTargetService(
        screen_capturer=_FakeScreenCapturer(mons),
        window_provider=_FakeWindowProvider(wins),
        permission_checker=perm,
    )
    ctx = create_app_context(config_dir, system_locale=system_locale)
    host = _new_host(tk_root)
    window = MainWindow(
        root=host,
        i18n=ctx.i18n,
        settings_store=ctx.settings_store,
        settings=ctx.settings,
        capture_service=service,
    )
    return host, window, service, perm


def test_ct_h001_01_area_mode_drag_and_ready(
    isolated_config_dir: Path,
    tk_root: tk.Tk,
) -> None:
    """CT-H-001-01 (CA-1): modo Area recortada destaca retangulo em px e deixa alvo pronto."""
    host, window, service, _ = _build_main_window(
        tk_root,
        isolated_config_dir,
        monitors=[
            MonitorInfo(id=1, name="Monitor 1", region=Region(0, 0, 1280, 720), is_primary=True)
        ],
    )
    started: list[CaptureTarget] = []
    window.capture_view._on_start_recording = started.append
    try:
        cv = window.capture_view
        cv.select_mode(CaptureMode.AREA)
        cv.open_area_selector()
        overlay = cv._active_overlay
        assert overlay is not None

        overlay.start_drag(100, 80)
        preview = overlay.update_drag(420, 320)
        assert preview == Region(left=100, top=80, width=320, height=240)
        assert overlay._rect_id is not None
        assert overlay._dim_text_id is not None
        assert overlay.canvas.itemcget(overlay._rect_id, "outline") == "#22c55e"
        assert overlay.canvas.itemcget(overlay._dim_text_id, "text") == "320 x 240 px"

        overlay.finish_drag(420, 320)
        assert cv._active_overlay is None
        assert not overlay.window.winfo_exists()
        assert service.current_target == CaptureTarget(
            mode=CaptureMode.AREA,
            region=Region(left=100, top=80, width=320, height=240),
            label="320x240",
        )
        assert "320 x 240 px" in cv._area_info_lbl.cget("text")
        assert "320 x 240 px" in cv._target_lbl.cget("text")

        target = cv.start_recording()
        assert target == service.current_target
        assert started == [target]
        assert "320 x 240 px" in window._status_lbl.cget("text")
    finally:
        host.destroy()


def test_ct_h001_02_negative_multimonitor_and_reverse_drag(
    isolated_config_dir: Path,
    tk_root: tk.Tk,
) -> None:
    """CT-H-001-02 (CA-1): overlay multi-monitor com origem negativa e arraste inverso."""
    host, window, service, _ = _build_main_window(tk_root, isolated_config_dir)
    try:
        bounds = service.virtual_desktop_bounds()
        assert bounds == Region(left=-1920, top=-200, width=3840, height=1280)
        assert format_tk_geometry(bounds) == "3840x1280+-1920+-200"

        selected: list[Region] = []
        overlay = AreaSelectionOverlay(
            host,
            bounds=bounds,
            i18n=window.i18n,
            on_selected=selected.append,
        )
        try:
            host.update()
            assert overlay.window.winfo_x() == -1920
            assert overlay.window.winfo_y() == -200

            # Arraste direita->esquerda e baixo->cima sobre o monitor secundario negativo.
            overlay.start_drag(500, 400)
            preview = overlay.update_drag(300, 250)
            assert preview == Region(left=-1620, top=50, width=200, height=150)
            assert format_dimensions(preview) == "200 x 150 px"
            overlay.finish_drag(300, 250)
        finally:
            overlay.close()

        assert selected == [Region(left=-1620, top=50, width=200, height=150)]
        scaled = normalize_drag_rectangle(
            300,
            250,
            100,
            50,
            offset_x=-1920,
            offset_y=-200,
            scale_factor=1.5,
        )
        assert scaled == Region(left=-2730, top=-225, width=300, height=300)
    finally:
        host.destroy()


def test_ct_h001_03_window_mode_selection(
    isolated_config_dir: Path,
    tk_root: tk.Tk,
) -> None:
    """CT-H-001-03 (CA-2): modo Janela especifica define a janela selecionada como alvo."""
    host, window, service, _ = _build_main_window(tk_root, isolated_config_dir)
    try:
        cv = window.capture_view
        cv.select_mode(CaptureMode.WINDOW)

        # Primeira janela selecionada inicialmente.
        assert service.current_target is not None
        assert service.current_target.mode == CaptureMode.WINDOW
        assert service.current_target.window_id == 101
        assert service.current_target.label == "Editor — Código.py"

        # Seleciona terceira janela (titulo duplicado "Navegador" no monitor negativo).
        cv._window_combo.current(2)
        cv._on_window_selected(None)
        assert service.current_target == CaptureTarget(
            mode=CaptureMode.WINDOW,
            region=Region(left=-1400, top=40, width=900, height=700),
            label="Navegador",
            window_id=103,
        )
        target = cv.start_recording()
        assert target == service.current_target
        assert "Navegador" in cv._target_lbl.cget("text")
        assert "900 x 700 px" in cv._target_lbl.cget("text")
    finally:
        host.destroy()


def test_ct_h001_04_fullscreen_single_and_multi_monitor(
    isolated_config_dir: Path,
    tk_root: tk.Tk,
) -> None:
    """CT-H-001-04 (CA-3): modo Tela inteira funciona com 1 ou multiplos monitores."""
    # Cenario 1: multi-monitor (seleciona primario por padrao e troca para secundario).
    host1, win1, svc1, _ = _build_main_window(tk_root, isolated_config_dir)
    try:
        cv1 = win1.capture_view
        cv1.select_mode(CaptureMode.SCREEN)
        assert svc1.current_target is not None
        assert svc1.current_target.mode == CaptureMode.SCREEN
        assert svc1.current_target.monitor_id == 1
        assert "Principal" in cv1._screen_var.get()

        cv1._screen_combo.current(1)
        cv1._on_monitor_selected(None)
        assert svc1.current_target == CaptureTarget(
            mode=CaptureMode.SCREEN,
            region=Region(left=-1920, top=-200, width=1920, height=1080),
            label="Monitor 2",
            monitor_id=2,
        )
        assert cv1.start_recording() == svc1.current_target
    finally:
        host1.destroy()

    # Cenario 2: computador com apenas 1 monitor.
    single_mon = [
        MonitorInfo(id=1, name="Monitor 1", region=Region(0, 0, 1366, 768), is_primary=True)
    ]
    host2, win2, svc2, _ = _build_main_window(
        tk_root,
        isolated_config_dir,
        monitors=single_mon,
    )
    try:
        cv2 = win2.capture_view
        cv2.select_mode(CaptureMode.SCREEN)
        assert svc2.current_target == CaptureTarget(
            mode=CaptureMode.SCREEN,
            region=Region(left=0, top=0, width=1366, height=768),
            label="Monitor 1",
            monitor_id=1,
        )
        assert cv2.start_recording() == svc2.current_target
    finally:
        host2.destroy()


@pytest.mark.parametrize(
    "small_region",
    [
        Region(10, 10, 0, 0),
        Region(10, 10, 15, 15),
        Region(10, 10, 15, 40),
        Region(10, 10, 40, 15),
    ],
)
def test_ct_h001_05_min_area_16x16_boundary_and_errors(
    isolated_config_dir: Path,
    tk_root: tk.Tk,
    small_region: Region,
) -> None:
    """CT-H-001-05 (CA-4): area < 16x16 exibe erro claro sem travar; 16x16 e aceita."""
    host, window, service, _ = _build_main_window(tk_root, isolated_config_dir)
    try:
        cv = window.capture_view
        cv.select_mode(CaptureMode.AREA)
        cv.apply_selected_area(small_region)
        assert service.current_target is None
        assert "16x16" in window._error_lbl.cget("text")
        assert "Selecione uma área" in window._error_lbl.cget("text")

        # Verifica feedback visual vermelho no overlay para retangulo < 16x16.
        overlay = AreaSelectionOverlay(
            host,
            bounds=Region(0, 0, 400, 300),
            i18n=window.i18n,
            on_selected=lambda _r: None,
        )
        try:
            overlay.start_drag(50, 50)
            overlay.update_drag(60, 60)
            assert overlay._rect_id is not None
            assert overlay.canvas.itemcget(overlay._rect_id, "outline") == "#ef4444"
        finally:
            overlay.close()

        # Limite exato valido: 16x16 px deve ser aceito e limpar o erro.
        cv.apply_selected_area(Region(10, 10, 16, 16))
        assert service.current_target is not None
        assert service.current_target.region == Region(10, 10, 16, 16)
        assert window._error_lbl.cget("text") == ""
        assert cv.start_recording() == service.current_target
    finally:
        host.destroy()


def test_ct_h001_06_missing_screen_permission_no_crash(
    isolated_config_dir: Path,
    tk_root: tk.Tk,
) -> None:
    """CT-H-001-06 (CA-4 / RNF-05): falta de permissao mostra orientacao clara sem travar."""
    # Valida contrato do MacOSPermissionChecker quando permissao e negada.
    class _DeniedCoreGraphics:
        @staticmethod
        def CGPreflightScreenCaptureAccess() -> bool:
            return False

    mac_status = MacOSPermissionChecker(cg_lib=_DeniedCoreGraphics()).check_screen_recording()
    assert not mac_status.granted
    assert mac_status.message_key == "error.permission.screen_recording"

    host, window, _, _ = _build_main_window(
        tk_root,
        isolated_config_dir,
        permission_granted=False,
    )
    try:
        cv = window.capture_view
        # Modo Area: tentar abrir seletor nao abre overlay e exibe erro de permissao.
        cv.select_mode(CaptureMode.AREA)
        cv.open_area_selector()
        assert cv._active_overlay is None
        assert "Permissão de gravação de tela necessária" in window._error_lbl.cget("text")

        # Modo Janela: tentar iniciar gravacao nao trava e exibe erro de permissao.
        cv.select_mode(CaptureMode.WINDOW)
        assert cv.start_recording() is None
        assert "Permissão de gravação de tela necessária" in window._error_lbl.cget("text")

        # Modo Tela inteira: tentar iniciar gravacao nao trava e exibe erro de permissao.
        cv.select_mode(CaptureMode.SCREEN)
        assert cv.start_recording() is None
        assert "Permissão de gravação de tela necessária" in window._error_lbl.cget("text")
    finally:
        host.destroy()


def test_ct_h001_07_overlay_cancel_escape_and_reopen(
    isolated_config_dir: Path,
    tk_root: tk.Tk,
) -> None:
    """CT-H-001-07 (CA-1): Esc cancela overlay preservando alvo; reabrir fecha overlay anterior."""
    host, window, service, _ = _build_main_window(
        tk_root,
        isolated_config_dir,
        monitors=[
            MonitorInfo(id=1, name="Monitor 1", region=Region(0, 0, 800, 600), is_primary=True)
        ],
    )
    try:
        cv = window.capture_view
        cv.select_mode(CaptureMode.AREA)
        initial = Region(20, 20, 200, 120)
        cv.apply_selected_area(initial)
        assert service.current_target is not None

        # Abre overlay e cancela via evento real de teclado <Escape>.
        cv.open_area_selector()
        ov1 = cv._active_overlay
        assert ov1 is not None
        assert ov1.canvas.bind("<Escape>")
        assert ov1.window.bind("<Escape>")
        ov1.window.update()
        ov1.canvas.focus_force()
        ov1.canvas.event_generate("<Escape>")
        host.update()

        assert cv._active_overlay is None
        assert not ov1.window.winfo_exists()
        assert service.current_target is not None
        assert service.current_target.region == initial

        # Reabrir seletor enquanto overlay ja existe fecha o overlay anterior.
        cv.open_area_selector()
        ov2 = cv._active_overlay
        assert ov2 is not None
        cv.open_area_selector()
        ov3 = cv._active_overlay
        assert ov3 is not None and ov3 is not ov2
        assert not ov2.window.winfo_exists()
        ov3.cancel()
        assert cv._active_overlay is None
        assert not ov3.window.winfo_exists()
    finally:
        host.destroy()


def test_ct_h001_08_empty_lists_and_no_target_error(
    isolated_config_dir: Path,
    tk_root: tk.Tk,
) -> None:
    """CT-H-001-08: sem alvo ou listas vazias de janelas/monitores nao trava e informa erro."""
    host, window, service, _ = _build_main_window(
        tk_root,
        isolated_config_dir,
        monitors=[],
        windows=[],
    )
    try:
        cv = window.capture_view
        # Modo Area sem alvo definido.
        assert cv.start_recording() is None
        assert "Selecione uma área, janela ou monitor" in window._error_lbl.cget("text")

        # Modo Janela sem janelas disponiveis.
        cv.select_mode(CaptureMode.WINDOW)
        assert cv._window_var.get() == "Nenhuma janela aberta disponível"
        assert service.current_target is None
        assert cv.start_recording() is None
        assert "Selecione uma área, janela ou monitor" in window._error_lbl.cget("text")

        # Modo Tela inteira sem monitores disponiveis.
        cv.select_mode(CaptureMode.SCREEN)
        assert cv._screen_var.get() == "Nenhum monitor encontrado"
        assert service.current_target is None
        assert cv.start_recording() is None
        assert "Selecione uma área, janela ou monitor" in window._error_lbl.cget("text")
    finally:
        host.destroy()


def test_ct_h001_09_live_language_switch_capture_ui_and_errors(
    isolated_config_dir: Path,
    tk_root: tk.Tk,
) -> None:
    """CT-H-001-09 (CA-4 / RF-08 / RNF-06): troca PT-BR/EN retraduz CaptureView e erros ao vivo."""
    host, window, _, perm = _build_main_window(
        tk_root,
        isolated_config_dir,
        permission_granted=False,
        system_locale="pt_BR",
    )
    try:
        cv = window.capture_view
        cv.select_mode(CaptureMode.SCREEN)
        assert cv._mode_frame.cget("text") == "Modo de captura"
        assert cv._area_radio.cget("text") == "Área recortada"
        assert cv._window_radio.cget("text") == "Janela específica"
        assert cv._screen_radio.cget("text") == "Tela inteira"
        assert cv._record_btn.cget("text") == "Gravar"
        assert "Principal" in cv._screen_var.get()

        # Dispara erro de permissao em PT-BR e alterna idioma para EN imediatamente.
        assert cv.start_recording() is None
        assert "Permissão de gravação de tela necessária" in window._error_lbl.cget("text")

        window.select_language("English")
        host.update()

        assert cv._mode_frame.cget("text") == "Capture mode"
        assert cv._area_radio.cget("text") == "Selected area"
        assert cv._window_radio.cget("text") == "Specific window"
        assert cv._screen_radio.cget("text") == "Full screen"
        assert cv._select_area_btn.cget("text") == "Select area"
        assert cv._record_btn.cget("text") == "Record"
        assert "Primary" in cv._screen_var.get()
        assert "Screen Recording permission is required" in window._error_lbl.cget("text")

        # Verifica erro de area pequena em EN e retraducao de volta para PT-BR.
        perm.granted = True
        cv.select_mode(CaptureMode.AREA)
        cv.apply_selected_area(Region(0, 0, 8, 8))
        assert window._error_lbl.cget("text") == "Please select an area of at least 16x16 pixels."

        window.select_language("Português (Brasil)")
        host.update()
        assert (
            window._error_lbl.cget("text")
            == "Selecione uma área de pelo menos 16x16 pixels."
        )
    finally:
        host.destroy()


def test_ct_h001_10_rnf06_capture_i18n_parity() -> None:
    """CT-H-001-10 (RNF-06): paridade 100% pt-BR/en nas chaves de captura e erro."""
    loc_dir = locales_directory()
    catalogs = {
        lang: json.loads((loc_dir / f"{lang}.json").read_text(encoding="utf-8"))
        for lang in SUPPORTED_LANGUAGES
    }
    pt_br = catalogs["pt-BR"]
    en = catalogs["en"]

    assert set(pt_br.keys()) == set(en.keys())
    required_capture_keys = {
        "capture.mode.title",
        "capture.mode.area",
        "capture.mode.window",
        "capture.mode.screen",
        "capture.action.record",
        "capture.action.refresh",
        "capture.area.select_btn",
        "capture.area.none",
        "capture.area.selected",
        "capture.overlay.hint",
        "capture.window.label",
        "capture.window.empty",
        "capture.screen.label",
        "capture.screen.empty",
        "capture.screen.item",
        "capture.screen.item_primary",
        "capture.target.none",
        "capture.target.ready",
        "capture.status.target_ready",
        "error.area.too_small",
        "error.permission.screen_recording",
        "error.capture.no_target",
        "error.capture.failed",
    }
    assert required_capture_keys.issubset(pt_br.keys())
    for key in required_capture_keys:
        assert pt_br[key].strip()
        assert en[key].strip()
        assert _placeholders(pt_br[key]) == _placeholders(en[key])
