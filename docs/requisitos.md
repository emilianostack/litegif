# Requisitos: LiteGif (Edicao Rust Multiplataforma)

## Requisitos funcionais

| ID | Requisito | Prioridade | Historias |
| --- | --- | --- | --- |
| RF-01 | Permitir selecionar o modo de gravacao: area recortada da tela, janela especifica ou tela inteira (com escolha de monitor quando houver mais de um) em Linux, Windows e macOS. | Deve | H-013, H-014 |
| RF-02 | Permitir iniciar gravacao com contagem regressiva curta (3 s), acompanhar o tempo decorrido, parar para ir ao editor ou cancelar descartando temporarios imediatamente. | Deve | H-013, H-014 |
| RF-03 | Abrir a gravacao finalizada em uma tela de edicao nativa com pre-visualizacao em loop (reproduzir/pausar), linha do tempo interativa e opcao de descartar com confirmacao para gravar novamente. | Deve | H-011, H-014 |
| RF-04 | Permitir fazer cortes nao destrutivos na gravacao: ajustar inicio e fim (trim) e remover multiplos trechos do meio, com opcao de desfazer passo a passo e restaurar original antes de exportar. | Deve | H-011, H-014 |
| RF-05 | Permitir adicionar, mover, redimensionar, editar e remover anotacoes simples sobre a gravacao — texto, seta e retangulo de destaque — com escolha entre 6 cores e intervalo de tempo em que aparecem ou no GIF inteiro. | Deve | H-011, H-012, H-014 |
| RF-06 | Permitir controlar a qualidade e o peso do GIF por perfis simples (Leve, Equilibrado, Alta) e overrides opcionais de FPS (`5, 8, 10, 12, 15`) e escala (`50%, 75%, 100%`), exibindo tamanho estimado ou tamanho real gerado com barra de progresso e cancelamento. | Deve | H-012, H-014 |
| RF-07 | Permitir salvar o GIF final em pasta e nome escolhidos (lembrando a ultima pasta e preservando pontos intermediarios no nome) e copiar o arquivo GIF para a area de transferencia do sistema em Windows (`CF_HDROP`), macOS (`POSIX file`) e Linux (`text/uri-list` / GNOME/KDE). | Deve | H-012, H-013, H-014 |
| RF-08 | Disponibilizar toda a interface em Portugues (Brasil) e Ingles, iniciando conforme o idioma do sistema (fallback para Ingles) com troca manual imediata em tempo real e persistencia entre sessoes. | Deve | H-011, H-014 |
| RF-09 | Pausar e retomar gravacao em andamento e configurar atalhos de teclado globais para iniciar/parar. | Deveria | — |
| RF-10 | Recorte (crop) pos-gravacao, ajuste de velocidade, destaque de cliques do mouse, ferramenta de desfoque (blur) e exportacao em MP4/WebM. | Nao agora | — |
| RF-11 | Disponibilizar **instaladores nativos** para Linux (`.deb` e `.rpm`), Windows x64 (`setup.exe` via Inno Setup sem exigir admin) e macOS (`.dmg` para Apple Silicon `arm64` e Intel `x86_64`). | Deve | H-015 |
| RF-12 | Disponibilizar **versoes portateis (portable)** para Linux (`.AppImage` e `portable.tar.gz`), Windows x64 (`portable.zip` com executavel unico e `portable.marker` salvando configuracoes localmente) e macOS (`arm64` e `x86_64` `portable.zip` com `LiteGif.app` autocontido), com build automatizado em CI (GitHub Actions) e `SHA256SUMS.txt`. | Deve | H-011, H-015 |

## Requisitos nao funcionais

| ID | Requisito | Como medir |
| --- | --- | --- |
| RNF-01 | Reescrita 100% nativa em Rust com compatibilidade multiplataforma: Linux (`x86_64`), Windows (`x86_64`), macOS ARM64 (`aarch64-apple-darwin`) e macOS Intel (`x86_64-apple-darwin`). | Workspace Cargo compila sem warnings (`clippy -D warnings`) e pipeline CI produz instaladores e pacotes portateis validos para os 4 alvos. |
| RNF-02 | Operacao 100% offline, sem conta e sem runtime externo (sem Python, Node, Electron ou FFmpeg externo). | Binario Rust executa `--check` e fluxo completo desconectado da rede, sem dependencias de interpretador instalado. |
| RNF-03 | Geracao de GIF leve: otimizacao efetiva de tamanho mantendo legibilidade de interfaces de tela. | Teste automatizado sobre gravacao de referencia comprova que o perfil `Leve` gera arquivo GIF89a valido com tamanho `<= 50%` do perfil `Alta`. |
| RNF-04 | Leveza de memoria e disco: quadros gravados em sessao temporaria em disco (`litegif-session-*`), cache LRU enxuto no player e limpeza garantida. | Abertura `< 1 s` na maquina de referencia (8 GB RAM); zero pastas temporarias orfas apos cancelar, descartar ou reiniciar o app. |
| RNF-05 | Tratamento claro e resiliente de permissoes, disco e configuracao corrompida (incluindo nao-regressao de `B-001` a `B-015`). | Suite automatizada de testes unitarios e de aceitacao valida todos os cenarios de erro e borda sem panics (`unwrap` proibido em I/O de usuario). |
| RNF-06 | Cobertura completa de internacionalizacao em Portugues (Brasil) e Ingles. | Teste automatizado valida 100% de paridade de chaves e placeholders `{...}` entre `pt-BR.json` e `en.json`. |
| RNF-07 | Isolamento real no modo portatil. | Quando `portable.marker` existe ao lado do binario (ou `--portable` e passado), `config.json` e gravado em subpasta local `data/config.json` sem criar arquivos em `%APPDATA%`, `~/.config` ou `~/Library`. |

## Perguntas em aberto

Nenhuma — escopo da reescrita em Rust, preservacao da versao Python em `legacy/python-v0.2`, instalacao do toolchain GNU e publicacao no GitHub foram aprovados pela pessoa em 2026-12-01.
