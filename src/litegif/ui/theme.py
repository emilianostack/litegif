"""Configuracao de tema visual leve para Tkinter/ttk."""

from __future__ import annotations

import tkinter as tk
from tkinter import ttk


def apply_theme(root: tk.Tk) -> None:
    """Aplica estilo limpo e consistente em Windows e macOS."""
    style = ttk.Style(root)
    available = style.theme_names()
    if "clam" in available:
        style.theme_use("clam")
    style.configure("Title.TLabel", font=("TkDefaultFont", 14, "bold"))
    style.configure("Subtitle.TLabel", font=("TkDefaultFont", 10))
    style.configure("Error.TLabel", foreground="#b91c1c")
    style.configure("Recording.TLabel", foreground="#dc2626", font=("TkDefaultFont", 10, "bold"))
    style.configure("TButton", padding=(10, 6))
