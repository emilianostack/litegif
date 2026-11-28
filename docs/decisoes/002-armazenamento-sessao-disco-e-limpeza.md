# ADR-002: Armazenamento de quadros temporarios em disco por sessao

## Contexto

Uma gravacao de tela de 30 segundos em 15 fps gera 450 quadros. Em resolucao Full HD RGBA (~8 MB por quadro descomprimido), manter todos os quadros na memoria RAM consumiria mais de 3,5 GB — inviavel em um notebook de 8 GB de RAM e contrario ao requisito RNF-04 (aplicativo leve e zero arquivos temporarios orfaos).

## Decisao

Armazenar cada sessao de gravacao em um diretorio temporario proprio (`<temp>/litegif-session-<uuid>/`) contendo:
- `frames/000001.png`, `000002.png`, ... (compressao rapida PNG nivel 1 durante gravacao).
- `manifest.json` com metadados da sessao e lista de quadros (`index`, `file`, `timestamp_ms`, `duration_ms`).

Na tela de edicao, a pre-visualizacao carrega quadros sob demanda usando um pequeno cache LRU (ate 30 quadros dimensionados para o canvas). A limpeza da pasta da sessao e garantida em quatro momentos: cancelar gravacao, descartar no editor, fechar o aplicativo (`WM_DELETE_WINDOW` + `atexit`) e varredura inicial de pastas orfas antigas na abertura do app.

## Alternativas consideradas

1. **Manter todos os quadros em RAM**: simples de programar, mas explode memoria em gravacoes maiores que 10-15 segundos em telas Full HD/Retina. Rejeitada.
2. **Gravar video temporario MP4 via FFmpeg**: exige embutir binario FFmpeg (~90 MB) em todos os pacotes e complica acesso aleatorio exato por quadro na linha do tempo. Rejeitada para o MVP.

## Consequencias

- **Positivas**: uso de RAM estavel (< 120 MB mesmo em gravacoes longas); acesso instantaneo a qualquer quadro no scrubbing da linha do tempo; edicao 100% nao destrutiva (desfazer/restaurar sem regravar).
- **Negativas / cuidados**: requer espaco temporario em disco durante a edicao e tratamento de erro de disco cheio (`OSError`), alem de testes automatizados garantindo zero arquivos orfaos apos cancelar/descartar/fechar.
