# ADR-007: Instaladores nativos Windows/macOS, icones reproduziveis e CI de release (v0.2.0)

## Contexto

Com o MVP v0.1.0 entregue, o requisito RF-11 (historias `H-009` e `H-010`, aprovadas pela pessoa em 2026-11-29) exige distribuir o LiteGif como aplicativos instalaveis sem depender de Python instalado na maquina final:
- **Windows x64**: instalador `.exe` (Inno Setup, por usuario, multiligue PT-BR/EN, atalho Menu Iniciar, desinstalador limpo) e versao portatil `.zip`, gerados e verificados localmente neste PC Windows.
- **macOS (Apple Silicon ARM64 e Intel x86_64)**: bundle `.app` com `Info.plist` completo e imagem `.dmg` arrastavel para `/Applications`, alem de workflow do GitHub Actions para compilar e empacotar Windows e macOS automaticamente.
- **Restricoes**: manter custo zero (sem assinatura paga de codigo na v0.2.0), manter o portao de qualidade local rapido (< 5 s no notebook Dell XPS de 8 GB RAM) e nao incluir binarios de icone opacos sem fonte.

## Decisao

1. **Icones reproduziveis por codigo (`scripts/generate_icons.py`)**:
   - Gerar `packaging/assets/litegif.png` (1024x1024), `packaging/assets/litegif.ico` (multi-resolucao: 16, 24, 32, 48, 64, 128, 256 px) e `packaging/assets/litegif.icns` de forma deterministica via Pillow, sem depender de editor grafico externo nem de binarios opacos sem codigo-fonte.
2. **Empacotamento Windows x64 (`H-009`)**:
   - **Bundle**: `PyInstaller` (extra `.[packaging]` no `.venv`) usando `packaging/litegif.spec` com icone `.ico`, versao lida de `litegif.__version__` e traducoes `pt-BR.json`/`en.json` embutidas. Validacao imediata por smoke test `LiteGif.exe --check` com ambiente Python isolado.
   - **Instalador Inno Setup (`packaging/windows/litegif.iss`)**:
     - `PrivilegesRequired=lowest` (instala em `{autopf}\LiteGif` por usuario sem exigir UAC/administrador).
     - Idiomas `BrazilianPortuguese` e `English`.
     - Atalho no Menu Iniciar (`{autoprograms}\LiteGif`), atalho opcional na Area de Trabalho (desmarcado por padrao) e desinstalador limpo (`unins000.exe`).
   - **Pacote portatil**: `LiteGif-<versao>-windows-x64-portable.zip` gerado via `zipfile` (stdlib) a partir de `dist/LiteGif/`.
   - **Integridade**: `scripts/checksums.py` gera `dist/release/SHA256SUMS.txt`.
   - **Verificacao local automatizada**: `scripts/verify_windows_installer.py` executa instalacao silenciosa (`/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /DIR=<tmp>`), valida `<tmp>\LiteGif.exe --check`, executa desinstalacao silenciosa (`unins000.exe /VERYSILENT`) e comprova ausencia de arquivos orfaos.
3. **Empacotamento macOS e CI multiplataforma (`H-010`)**:
   - **Bundle `.app` + `.dmg` (`scripts/build_macos_dmg.py`)**: `packaging/litegif.spec` embute `litegif.icns`, `CFBundleShortVersionString`, `CFBundleVersion`, `NSHighResolutionCapable=True` e `NSScreenCaptureUsageDescription`. O script cria staging com `LiteGif.app` e symlink `Applications -> /Applications` e gera `LiteGif-<versao>-macos-<arch>.dmg` via `hdiutil create -format UDZO` (`arm64` e `x86_64`), com `SHA256SUMS.txt`.
   - **Workflow GitHub Actions (`.github/workflows/release-installers.yml`)**: acionado por `workflow_dispatch` e tags `v*`, executando jobs isolados (`windows-latest` para x64 `.exe` + `.zip`; matriz macOS `macos-14` para `arm64` e runner Intel `macos-13`/`macos-15-intel` para `x86_64`) e consolidando os 4 artefatos + `SHA256SUMS.txt`.
   - **Guia sem assinatura paga (`docs/instalacao.md`)**: instrucoes claras em PT-BR e EN para SmartScreen (Windows), Gatekeeper e permissao de Gravacao de Tela (macOS), verificacao SHA-256 e geracao local de `.dmg` em um Mac.
4. **Portao de qualidade leve preservado**:
   - `equipe/projeto.json` mantem `lint` (`ruff`), `teste` (`pytest`), `build` (`scripts/build_check.py`) e `aceitacao` leves (< 5 s no XPS 8 GB).
   - Os testes no `pytest` validam `generate_icons.py`, `checksums.py`, template `.iss`, bloco `Info.plist`, estrutura YAML do workflow e empacotamento `.zip` em `tmp_path`, sem disparar PyInstaller/Inno Setup a cada execucao do portao.

## Alternativas consideradas

1. **NSIS ou WiX Toolset no Windows**: mais verbosos (WiX exige .NET/SDK adicional; NSIS tem sintaxe menos legivel que Inno Setup para multiligue PT-BR/EN e instalacao por usuario). Rejeitadas em favor do Inno Setup 6 (gratuito, leve e ja aprovado pela pessoa).
2. **Assinatura digital paga (EV Code Signing / Apple Developer ID)**: exige investimento anual pago, fora do orcamento da v0.2.0. Substituida por checksums SHA-256 e documentacao clara PT-BR/EN de abertura inicial.
3. **Rodar PyInstaller e Inno Setup dentro de `DT portao --etapa dev`**: deixaria cada rodada de dev/QA lenta (1-3 min) e pesada em disco/RAM no notebook de 8 GB. Rejeitada.

## Consequencias

- **Positivas**: instalacao em 1 clique no Windows sem admin e arrastar-e-soltar no macOS; 100% gratuito e reproduzivel; portao de desenvolvimento continua rapido (< 5 s); workflow pronto para gerar os 4 artefatos assim que a pessoa autorizar repositorio remoto/release.
- **Negativas / cuidados**: sem certificado pago, Windows SmartScreen e macOS Gatekeeper exibem aviso na primeira execucao (mitigado por `docs/instalacao.md` e `SHA256SUMS.txt`); runners Intel macOS no GitHub Actions tem ciclo de depreciacao (`macos-13` -> `macos-15-intel`), devendo ser verificado/ajustado ao ativar CI.
