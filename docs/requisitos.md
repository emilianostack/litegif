# Requisitos: LiteGif

## Requisitos funcionais

| ID | Requisito | Prioridade | Historias |
| --- | --- | --- | --- |
| RF-01 | Permitir selecionar o modo de gravacao: area recortada da tela, janela especifica ou tela inteira (com escolha de monitor quando houver mais de um). | Deve | H-001 |
| RF-02 | Permitir iniciar gravacao com contagem regressiva curta (confirmado na aprovacao da v1 em 2026-11-28), acompanhar o tempo decorrido, parar para ir ao editor ou cancelar descartando temporarios. | Deve | H-002 |
| RF-03 | Abrir a gravacao finalizada em uma tela de edicao com pre-visualizacao (reproduzir/pausar), linha do tempo e opcao de descartar para gravar novamente. | Deve | H-003 |
| RF-04 | Permitir fazer cortes na gravacao: ajustar inicio e fim (trim) e remover trechos do meio, com opcao de desfazer/restaurar antes de exportar (confirmado pela pessoa em 2026-11-28). | Deve | H-004 |
| RF-05 | Permitir adicionar, mover, redimensionar, editar e remover anotacoes simples sobre a gravacao — texto, seta e retangulo de destaque — com escolha de cor e intervalo de tempo em que aparecem ou no GIF inteiro (confirmado pela pessoa em 2026-11-28). | Deve | H-005 |
| RF-06 | Permitir controlar a qualidade e o peso do GIF por perfis simples (Leve, Equilibrado, Alta) e ajuste basico opcional de taxa de quadros/escala, exibindo o tamanho estimado ou gerado do arquivo (confirmado pela pessoa em 2026-11-28). | Deve | H-006 |
| RF-07 | Permitir salvar o GIF final em pasta e nome escolhidos (lembrando a ultima pasta) e copiar o arquivo GIF para a area de transferencia do sistema para colar em outros apps. | Deve | H-007 |
| RF-08 | Disponibilizar toda a interface em Portugues (Brasil) e Ingles, iniciando conforme o idioma do sistema (fallback para Ingles) com troca manual imediata e salva entre sessoes. | Deve | H-008 |
| RF-09 | Pausar e retomar gravacao em andamento e configurar atalhos de teclado globais para iniciar/parar. | Deveria | — |
| RF-10 | Recorte (crop) pos-gravacao, ajuste de velocidade, destaque de cliques do mouse, ferramenta de desfoque (blur) e exportacao em MP4/WebM. | Nao agora | — |
| RF-11 | Disponibilizar instalador nativo para Windows (.exe via Inno Setup) com versao portatil (.zip) e imagem instaladora para macOS (.dmg para Apple Silicon ARM64 e Intel x86_64), com automacao de build multiplataforma via GitHub Actions (confirmado pela pessoa em 2026-11-29). | Deve | H-009, H-010 |

## Requisitos nao funcionais

| ID | Requisito | Como medir |
| --- | --- | --- |
| RNF-01 | Compatibilidade multiplataforma: executavel/pacote nativo para Windows (x64) e macOS (Apple Silicon ARM64 e Intel x86_64). | Build automatizado produz artefatos validos para Windows x64, macOS arm64 e macOS x64 sem erro de compilacao ou empacotamento. |
| RNF-02 | Operacao 100% offline e sem conta: nenhuma funcionalidade depende de internet, cadastro ou servidor externo. | Executar todo o fluxo (gravar, cortar, anotar, escolher qualidade, salvar e copiar) com rede desconectada e confirmar zero requisicoes externas. |
| RNF-03 | Geracao de GIF leve: otimizacao efetiva de tamanho mantendo legibilidade de interfaces de tela. | Teste automatizado sobre gravacao de referencia comprova que o perfil Leve gera arquivo GIF valido com tamanho menor ou igual a 50% do perfil Alta (ou reducao mensuravel definida na arquitetura). |
| RNF-04 | Aplicativo leve e simples de usar: fluxo linear (gravar -> editar -> salvar/copiar) e limpeza de temporarios. | Abertura da janela inicial em ate 3 segundos na maquina de referencia; fluxo completo sem telas de configuracao obrigatoria; zero arquivos temporarios orfaos apos cancelar ou fechar. |
| RNF-05 | Tratamento claro de permissoes e erros de sistema (especialmente permissao de gravacao de tela no macOS e erro de escrita em disco). | Testes automatizados simulando falta de permissao e falha ao gravar arquivo verificam exibicao de orientacao clara no idioma ativo sem fechamento inesperado. |
| RNF-06 | Cobertura completa de internacionalizacao em Portugues (Brasil) e Ingles. | Teste automatizado valida 100% de paridade entre chaves de traducao `pt-BR` e `en`, sem textos vazios ou chaves faltantes. |

## Perguntas em aberto

Nenhuma pergunta em aberto para a v1 — todas as suposicoes acima foram aprovadas pela pessoa em 2026-11-28 ("pode fazer").
