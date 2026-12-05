# Changelog

## [Nao lancado]

## [0.4.1] - 2026-12-05

### Adicionado
- Moldura vermelha com etiqueta "● REC" e tempo em volta da area durante a gravacao (e na contagem regressiva), por fora da area e excluida de capturas de tela, para nao aparecer no GIF; Windows (H-020).

### Alterado
- Editor mais intuitivo: anotacoes com ferramentas Texto, Seta e Retangulo desenhadas direto na imagem, cor e texto aplicados na hora, botoes "agora" para o tempo de exibicao, lista de anotacoes e teclas Espaco, Delete, Ctrl+Z e Esc. Remover trecho ficou direto: arraste na linha do tempo e use a barra que aparece logo abaixo (Remover trecho / Cancelar); trechos removidos ficam riscados em vermelho e voltam com um clique ou pela lista "Trechos removidos"; teclas I e O marcam pela agulha (H-019).

### Corrigido
- Desfazer depois de arrastar uma alca de corte voltava so um passo minusculo; agora cada arrasto e um passo (H-019).
- Clicar na linha do tempo ou em Inicio/Fim do trecho com o video tocando marcava o ponto errado; a reproducao agora pausa (H-019).
- Arrastar uma alca por cima da outra deixava piscando uma mensagem de erro (H-019).
- "Fim do trecho" sem inicio marcado cortava a partir de 0:00 mesmo com o comeco aparado (H-019).

## [0.4.0] - 2026-12-05

### Adicionado
- Servidor MCP embutido (`litegif mcp`) para assistentes de IA como Claude Desktop e Claude Code: listar monitores e janelas, capturar a tela, gravar e exportar GIFs com cortes e anotacoes ou copia-los para a area de transferencia, tudo local e offline (H-016).
- Site estatico bilingue do LiteGif publicado pelo GitHub Pages.
- Atalhos globais para gravar com o LiteGif em segundo plano: `Alt+Shift+1` (area), `Alt+Shift+2` (janela em primeiro plano) e `Alt+Shift+3` (tela inteira) no Windows e Linux X11, `⌃⇧1/2/3` no macOS; aperte de novo para parar e abrir o editor. Fechar a janela pode manter o LiteGif minimizado, com icone na bandeja / barra de menus (Windows/macOS) e a opcao `--background` (H-018).

### Alterado
- Gravacao cerca de 2x mais fluida: os quadros sao gravados em disco em paralelo a captura, com compressao rapida (1080p de ~5 para ~10 quadros por segundo no notebook de referencia) (H-017).

## [0.3.0] - 2026-12-05

### Adicionado
- Instaladores nativos e versoes portateis para Windows x64 (`setup.exe` sem admin e `portable.zip`), Linux x64 (`.deb`, `.rpm`, `.AppImage` e `portable.tar.gz`) e macOS Apple Silicon e Intel (`.dmg` e `portable.zip`), com `SHA256SUMS.txt`, guia de instalacao bilingue e CI/CD no GitHub Actions validando e empacotando nos 3 sistemas (H-015).
- Interface grafica desktop nativa em Rust (`egui`/`eframe`) bilingue PT-BR/EN: tela de captura (area recortada com selecao sobre a tela congelada, janela especifica ou tela inteira), barra de gravacao, editor com pre-visualizacao em loop, linha do tempo com cortes, anotacoes no canvas e painel de qualidade com geracao em segundo plano, salvar e copiar GIF; verificacao headless `litegif --check [--portable]` (H-014).
- Adaptadores nativos de captura de tela, enumeracao de janelas/monitores, verificacao de permissoes e copia de arquivo `.gif` na area de transferencia para Windows x64, Linux (X11 e Wayland via XDG Desktop Portal + PipeWire) e macOS (ARM64 e Intel), acompanhados de `RecordingController` em thread dedicada com gravacao deterministica e descarte seguro de sessoes (H-013).
- Renderizador grafico de anotacoes (`FrameRenderer`) com fonte TrueType embutida, perfis de qualidade (`Leve`, `Equilibrado` e `Alta`), motor GIF89a em streaming com deduplicacao temporal e cancelamento cooperativo, e servico de exportacao (`ExportService`) com cache deterministico e salvamento atomico (H-012).
- Nucleo de dominio em Rust (`litegif-core`) com configuracoes persistentes e modo portatil (`portable.marker` / `--portable`), internacionalizacao imediata PT-BR/EN com fallback seguro, sessoes temporarias isoladas em disco com protecao contra path traversal, linha do tempo nao-destrutiva com historico de desfazer/restaurar e anotacoes visuais (texto, seta e retangulo) com validacao estrita de intervalos finitos (H-011).

### Corrigido
- O LiteGif volta a compilar no Linux com Rust 1.100 ou superior (H-015).
- A janela do aplicativo passa a abrir em placas de video e drivers com OpenGL abaixo de 3.3 (ex.: Intel HD Graphics 3000 no Windows 10 e maquinas virtuais) (B-016).
- A selecao de area volta a aparecer e a registrar as coordenadas corretas em telas com escala diferente de 100% (125%, 150%, Retina) e em placas de video antigas (B-017).

## [0.2.0-python] - 2026-12-01

### Adicionado
- Empacotamento completo para Windows com instalador Inno Setup (`.exe`), versao portatil (`.zip`), geracao deterministica de icones multiplataforma (`.ico`, `.icns`, `.png`), verificacao automatizada de instalacao silenciosa e arquivo de checksums `SHA256SUMS.txt` (H-009).

## [0.1.0] - 2026-11-29

### Adicionado
- Alternancia imediata do idioma da interface entre Portugues (Brasil) e Ingles, com deteccao automatica do idioma do sistema e preferencia salva entre sessoes (H-008).
- Selecao do modo de captura antes de gravar: area livre desenhada na tela, janela aberta especifica ou monitor inteiro (H-001).
- Gravacao da tela com contagem regressiva, indicador visual de gravacao com tempo decorrido, opcao de parar para editar ou cancelar descartando os arquivos temporarios (H-002).
- Pre-visualizacao da gravacao na tela de edicao com reproducao, pausa, navegacao pela linha do tempo e opcao de descartar e voltar para a captura (H-003).
- Cortes nao destrutivos na linha do tempo do editor: ajustar inicio e fim da gravacao, remover trechos do meio, desfazer cortes e restaurar a gravacao original (H-004).
- Anotacoes simples na tela de edicao: adicionar, mover, editar cor/texto, definir intervalo de tempo e remover textos, setas e retangulos sem alterar a gravacao original (H-005).
- Escolha de qualidade do GIF (Leve, Equilibrado e Alta), ajustes opcionais de FPS e largura maxima, estimativa e tamanho real apos gerar o arquivo otimizado com cortes e anotacoes aplicados (H-006).
- Exportacao do GIF para a pasta escolhida (lembrando a ultima pasta usada) e copia do arquivo .gif para a area de transferencia pronto para colar em chats, documentos e e-mails (H-007).

### Corrigido
- Abertura do aplicativo garantida com configuracoes padrao mesmo quando o arquivo de preferencias (config.json) estiver corrompido ou com formato invalido (B-001).
- Reproducao no editor passa a pausar automaticamente ao falhar o carregamento de um quadro em disco, exibindo erro sem manter o temporizador ativo (B-004).
- Selecao de trecho na linha do tempo com Shift + arraste continua estendendo o intervalo normalmente mesmo ao soltar a tecla Shift antes do botao do mouse (B-005).
- Validacao dos campos de tempo (Inicio/Fim) das anotacoes para rejeitar valores nao finitos (como inf, -inf, nan ou numeros extremos) exibindo aviso claro sem erro interno (B-007).
- Ao informar um intervalo de tempo invalido em uma anotacao, a opcao "Exibir no GIF inteiro" permanece desmarcada e os campos Inicio/Fim continuam editaveis para correcao imediata (B-008).
- Editar cortes, anotacoes ou opcoes de qualidade apos gerar o GIF passa a limpar o resultado anterior e voltar a exibir "Tamanho estimado" ate nova geracao (B-012).
- Salvar GIF com nome contendo ponto sem extensao .gif (ex.: demo.v1) agora acrescenta .gif preservando o nome completo (ex.: demo.v1.gif) (B-014).
