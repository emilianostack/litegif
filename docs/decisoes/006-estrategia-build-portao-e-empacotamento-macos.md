# ADR-006: Portao de qualidade leve local e estrategia de empacotamento multiplataforma

## Contexto

O projeto precisa:
1. Rodar o portao de qualidade (`instalar`, `lint`, `teste`, `build`, `aceitacao`) com agilidade em um notebook Dell XPS L502X com 8 GB de RAM (Windows 10).
2. Entregar pacotes nativos para **Windows x64**, **macOS Apple Silicon (ARM64)** e **macOS Intel (x86_64)** (RNF-01).
3. Respeitar a restricao atual de nao criar repositorio remoto nem publicar sem autorizacao explicita.

## Decisao

Dividir o processo de build em dois niveis complementares:
1. **Build de verificacao do portao (`scripts/build_check.py`)**: executado a cada rodada de `DT portao --etapa dev|qa|release`. Compila todo o bytecode (`compileall`), valida empacotamento dos recursos (`locales/*.json`), verifica importacao limpa do pacote e executa smoke test do entrypoint (`python -m litegif --check`). Roda em < 3 segundos e consome pouquissima RAM.
2. **Empacotamento nativo de release (`packaging/litegif.spec` + `scripts/build_bundle.py` via PyInstaller)**:
   - **Windows x64**: executado localmente na maquina Windows apos instalar o extra leve `pip install -e ".[packaging]"` (~3 MB), gerando `dist/LiteGif/LiteGif.exe`.
   - **macOS ARM64 e Intel x86_64**: `PyInstaller` nao realiza cross-compile de Windows para macOS (binarios Mach-O e frameworks Tcl/Tk/CoreGraphics sao nativos do macOS). O mesmo `scripts/build_bundle.py` e `packaging/litegif.spec` geram `dist/LiteGif.app` nativamente quando executados em:
     - um Mac Apple Silicon (`arm64`) e um Mac Intel (`x86_64`) com Python 3.12 oficial (Universal2), **ou**
     - runners gratuitos de CI (ex.: GitHub Actions `macos-14` para ARM64 e `macos-13`/`macos-15-intel` para Intel x86_64), caso a pessoa autorize no futuro criar repositorio remoto/CI.

## Alternativas consideradas

1. **Rodar PyInstaller em todo `DT portao --etapa dev`**: demorado (~30-60 s) e pesado em disco/RAM a cada pequena historia no notebook de 8 GB. Rejeitada.
2. **Tentar cross-compile nao oficial Windows -> macOS**: fragil, nao produz `.app` valido nem frameworks Tcl/Tk assinaveis ad-hoc para Apple Silicon. Rejeitada.

## Consequencias

- **Positivas**: ciclo de desenvolvimento e portao extremamente rapidos (< 5 s no XPS de 8 GB); especificacao unica de empacotamento pronta para Windows e macOS.
- **Negativas / cuidados**: o Engenheiro de Release e a pessoa usuaria ficam cientes desde o inicio que a geracao fisica dos binarios `.app`/`.dmg` de macOS (ARM64 e Intel) exigira um ambiente macOS (local ou CI gratuito apos autorizacao).

> **Evolucao (v0.2.0)**: ver [ADR-007](007-instaladores-windows-macos-e-workflow-release.md) para detalhes dos instaladores nativos (Inno Setup `.exe`, portatil `.zip`, macOS `.dmg`), icones reproduziveis e workflow `.github/workflows/release-installers.yml`.
