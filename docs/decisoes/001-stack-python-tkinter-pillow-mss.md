# ADR-001: Escolha da stack Python 3.12 + Tkinter/ttk + Pillow + mss

## Contexto

O LiteGif precisa rodar nativamente em Windows (x64) e macOS (Apple Silicon ARM64 e Intel x86_64), funcionar 100% offline, iniciar em ate 3 segundos, ser leve no consumo de recursos e gerar GIFs leves. A maquina da equipe e um Dell XPS L502X (Windows 10, 7,9 GB RAM) que ja possui Python 3.12.10, Tkinter, Pillow 13.0.0 e Git instalados, e nao possui Rust, .NET, compiladores C/C++ nem SDKs pesados. Alem disso, instalacoes grandes ou ferramentas pagas exigem aprovacao previa.

## Decisao

Adotar **Python 3.12 + Tkinter (`ttk` e `tk.Canvas`) + `Pillow` + `mss`**, com `ruff` para lint e `pytest` para testes em ambiente virtual local (`.venv`).

## Alternativas consideradas

1. **Tauri (Rust + Web)**: gera executaveis muito leves, mas exige instalar Rust toolchain e MSVC C++ Build Tools (~5-6 GB) no Windows, alem de depender de WebView e crates nativos para captura/clipboard. Rejeitada pelo peso de instalacao e complexidade para o MVP.
2. **Electron (Node.js + Chromium)**: facilita UI web, mas consome 250-500 MB de RAM em execucao, gera instaladores de 150-250 MB (contrariando a proposta de leveza) e exige modulos nativos ou binarios extras para captura de janela e clipboard de arquivo. Rejeitada.
3. **Python + PySide6 (Qt 6)**: otima qualidade visual e clipboard nativo, porem `PySide6` exige ~150-200 MB de download (~450 MB instalados) e gera pacotes finais de 100-150 MB, sendo mais pesado no notebook de 8 GB. Rejeitada para o MVP (pode ser reconsiderada na v2 se a pessoa desejar).

## Consequencias

- **Positivas**: abertura em < 0,5 s; consumo tipico de 40-70 MB de RAM; dependencias totais de desenvolvimento e runtime ~16 MB; 100% gratuito e offline; logica de dominio totalmente testavel em Python puro; pacote final leve (~25-35 MB).
- **Negativas / cuidados**: interface `ttk` exige cuidado de tema e espacamento (`ui/theme.py`) para ficar limpa e agradavel em Windows e macOS; adaptadores de janelas, permissoes e clipboard precisam ser escritos por SO (`platform/`), mantendo contratos claros e testaveis.
