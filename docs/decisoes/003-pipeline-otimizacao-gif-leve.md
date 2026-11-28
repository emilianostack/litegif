# ADR-003: Pipeline de geracao e otimizacao de GIF leve em Pillow

## Contexto

O diferencial central do LiteGif e gerar arquivos GIF leves mantendo boa legibilidade de telas e interfaces (RF-06, RNF-03: perfil Leve com tamanho <= 50% do perfil Alta), operando 100% offline em Windows e macOS (ARM64/Intel) sem depender de servicos externos nem inflar o instalador.

## Decisao

Implementar o motor `GifEncoder` sobre **Pillow (`PIL`)** com pipeline em etapas deterministicas e cancelamento cooperativo (`threading.Event`):
1. **Selecao de quadros ativos** a partir do `TimelineState` (respeitando trim e trechos removidos).
2. **Reamostragem temporal (FPS)** conforme o perfil ou ajuste manual (5 a 15 fps).
3. **Redimensionamento proporcional (`LANCZOS`)** conforme escala/largura maxima do perfil.
4. **Renderizacao de anotacoes** (`FrameRenderer`) apenas nos quadros dentro do intervalo da anotacao.
5. **Deduplicacao de quadros consecutivos**: quadros identicos ou com diferenca media por pixel abaixo da tolerancia do perfil sao fundidos somando suas duracoes em milissegundos (muito eficiente em capturas de tela com pausas).
6. **Quantizacao adaptativa de paleta** (`64` cores sem dithering no perfil **Leve**; `128` cores sem dithering no **Equilibrado**; `256` cores com `FLOYDSTEINBERG` no **Alta**).
7. **Gravacao GIF LZW otimizada** (`save_all=True, optimize=True, loop=0, disposal=2`).

## Alternativas consideradas

1. **FFmpeg embutido (`palettegen` + `paletteuse`)**: produz otima compressao, mas embutir FFmpeg aumenta o pacote em ~70-100 MB por plataforma e exige distribuir binarios separados para Windows x64, macOS arm64 e macOS x86_64 (alem de cuidados de licenca LGPL/GPL). Rejeitada como dependencia obrigatoria do MVP.
2. **gifsicle embutido**: excelente pos-otimizador (~300 KB), porem exige compilar/distribuir binarios nativos separados por plataforma e arquitetura. Fica como melhoria opcional futura atras da mesma interface `GifEncoder`.
3. **Pillow padrao sem deduplicacao nem controle de paleta**: gera GIFs grandes demais e nao garante RNF-03. Rejeitada.

## Consequencias

- **Positivas**: 100% embutido via Pillow (ja instalado e com wheels oficiais para Win x64, macOS arm64 e x86_64); deterministico em testes automatizados; reducao comprovada >= 50% entre perfil Alta e Leve em gravacoes de tela; cancelamento seguro entre quadros.
- **Negativas / cuidados**: o algoritmo de diferenca de quadros e quantizacao deve ser mantido simples (Pillow/downsampled diff) para nao deixar a exportacao lenta em CPUs mais antigas como o XPS L502X.
