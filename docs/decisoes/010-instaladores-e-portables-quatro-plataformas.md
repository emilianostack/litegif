# ADR-010: Estrategia de instaladores nativos, versoes portateis e CI/CD nas quatro plataformas

## Contexto

Os requisitos RF-11, RF-12, RNF-01, RNF-02 e RNF-07 determinam que o **LiteGif v0.3.0** seja distribuido tanto com **instalador nativo** quanto em **versao portatil (portable)** com isolamento real de configuracoes (`portable.marker` -> `data/config.json`) para todas as 4 plataformas/arquiteturas suportadas, mantendo custo zero (sem certificados pagos) e o portao de qualidade local leve na maquina de 8 GB de RAM.

## Decisao

1. **Matriz oficial de artefatos de release (`dist/release/`)**:

| Plataforma / Alvo Rust | Instalador nativo | Versao portatil (sem instalacao) |
| --- | --- | --- |
| Windows x64 (`x86_64-pc-windows-gnu` / `msvc`) | `LiteGif-<ver>-windows-x64-setup.exe` (Inno Setup 6, `PrivilegesRequired=lowest`, PT-BR/EN, Menu Iniciar + desinstalador limpo) | `LiteGif-<ver>-windows-x64-portable.zip` (`litegif.exe` + `portable.marker` + `README-PORTABLE.txt`) |
| Linux x64 (`x86_64-unknown-linux-gnu`) | `LiteGif-<ver>-linux-x64.deb` e `LiteGif-<ver>-linux-x64.rpm` (binario `/usr/bin/litegif`, `litegif.desktop` e icone PNG) | `LiteGif-<ver>-linux-x64.AppImage` e `LiteGif-<ver>-linux-x64-portable.tar.gz` (`litegif` + `portable.marker`) |
| macOS Apple Silicon (`aarch64-apple-darwin`) | `LiteGif-<ver>-macos-arm64.dmg` (`LiteGif.app` + symlink `/Applications`, `Info.plist` com `NSScreenCaptureUsageDescription`) | `LiteGif-<ver>-macos-arm64-portable.zip` (`LiteGif.app` autocontido + `portable.marker`) |
| macOS Intel (`x86_64-apple-darwin`) | `LiteGif-<ver>-macos-x64.dmg` (`LiteGif.app` + symlink `/Applications`, `Info.plist` com `NSScreenCaptureUsageDescription`) | `LiteGif-<ver>-macos-x64-portable.zip` (`LiteGif.app` autocontido + `portable.marker`) |

2. **Modo portatil com isolamento real (RNF-07)**:
   - `SettingsStore::resolve` detecta `--portable` ou a presenca do arquivo `portable.marker` no mesmo diretorio do executavel (ou ao lado do `.app` / `$APPIMAGE` no Linux AppImage) e grava exclusivamente em `./data/config.json`, sem tocar em `%APPDATA%`, `~/.config` ou `~/Library/Application Support`.
3. **Scripts modulares em Python stdlib (`scripts/`) e verificacao silenciosa**:
   - `scripts/cargo_gate.py`: portao leve para `dev` e `qa` (`CARGO_BUILD_JOBS=4`, `fmt`, `clippy -D warnings`, `cargo test`, `cargo build` + `litegif --check`).
   - `scripts/package_windows.py` + `scripts/verify_windows_installer.py`: compila `--release`, gera `portable.zip` e `setup.exe` via Inno Setup (`packaging/windows/litegif.iss`), instala silenciosamente em pasta temporaria (`/VERYSILENT /DIR=<tmp>`), valida `litegif.exe --check` e desinstala sem deixar arquivos orfaos.
   - `scripts/package_linux.py`: monta arvore FHS + `packaging/linux/litegif.desktop`, gera `.deb` (`dpkg-deb`), `.rpm` (`rpmbuild` / empacotador padrao CI), `portable.tar.gz` e `.AppImage` (`AppRun` + `appimagetool`).
   - `scripts/package_macos.py`: monta `LiteGif.app` (`Contents/MacOS/litegif`, `Contents/Resources/litegif.icns`, `Contents/Info.plist`), aplica assinatura ad-hoc (`codesign --force --deep -s -`) para compatibilidade Apple Silicon, gera `.dmg` (`hdiutil UDZO`) e `portable.zip`.
   - `scripts/checksums.py`: gera e verifica `SHA256SUMS.txt` consolidado para todos os artefatos.
4. **Automacao CI/CD no GitHub Actions (`.github/workflows/`)**:
   - `ci.yml`: dispara em `push` e `pull_request`, rodando `fmt`, `clippy -D warnings`, `cargo test` e `litegif --check` em Linux (`ubuntu-latest`), Windows (`windows-latest`) e macOS (`macos-14`).
   - `release.yml`: dispara em tags `v*` e `workflow_dispatch`, compilando os 4 alvos (`ubuntu-22.04` para maior compatibilidade glibc no Linux, `windows-latest` para Windows x64, `macos-14` para `aarch64-apple-darwin` e cross-target/runner macOS para `x86_64-apple-darwin`), gerando todos os instaladores + portables + `SHA256SUMS.txt` e publicando na GitHub Release.

## Alternativas consideradas

1. **Distribuir apenas binarios avulsos sem instaladores (`.deb`/`.rpm`/`.exe`/`.dmg`)**: dificulta integracao com menu do sistema, icones e desinstalacao para pessoas nao tecnicas. Rejeitada (contraria RF-11).
2. **Distribuir apenas instaladores sem versoes portateis**: impede uso imediato em maquinas corporativas restritas ou pendrive sem tocar nas pastas do sistema. Rejeitada (contraria RF-12 e RNF-07).
3. **Executar builds `--release` LTO e empacotadores dentro de `DT portao --etapa dev`**: tornaria cada ciclo de desenvolvimento lento e intensivo em RAM na maquina de 8 GB. Rejeitada.

## Consequencias

- **Positivas**: cobertura completa de instalacao nativa e execucao portatil nos 4 alvos; checksums SHA-256 verificaveis; portao de desenvolvimento rapido e seguro em 8 GB de RAM; publicacao automatizada via GitHub Actions.
- **Negativas / cuidados**: sem certificados pagos EV/Apple Developer ID, a primeira abertura exibe aviso do SmartScreen (Windows) ou Gatekeeper (macOS), documentado passo a passo em PT-BR e EN em `docs/instalacao.md`.
