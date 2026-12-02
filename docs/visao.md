# Visao do produto: LiteGif

## Problema

Pessoas que precisam mostrar o funcionamento de uma tela ou registrar um exemplo rapido em GIF — no Linux, Windows ou macOS — nao encontram com facilidade um aplicativo nativo leve, rapido e simples de usar que permita fazer edicoes basicas (como cortes e anotacoes) e gere arquivos GIF realmente leves, disponivel tanto com instalador tradicional quanto em versao portatil (sem instalacao), sem exigir contas, internet ou ferramentas pesadas.

## Para quem

Pessoas usuarias de computadores **Linux (x64)**, **Windows (x64)** e **macOS (Apple Silicon ARM64 e Intel x86_64)** em uso geral — como profissionais de produto, suporte, engenharia, educacao ou uso cotidiano — que gravam telas para explicar um fluxo ou demonstrar um exemplo rapidamente.

## Objetivo e resultado esperado

Reescrever e evoluir o **LiteGif** integralmente em **Rust**, entregando um aplicativo desktop nativo multiplataforma, ultraleve (binario unico compilado, sem runtime externo), 100% offline e sem conta, disponivel em Portugues (Brasil) e Ingles, focado em gravar a tela, editar de forma descomplicada (cortes, qualidade e anotacoes) e gerar GIFs leves prontos para salvar em arquivo ou copiar direto para colar em outros aplicativos — com **instaladores nativos e versoes portateis** para todas as plataformas suportadas.

Como saberemos que deu certo:
- A pessoa grava uma tela (area recortada, janela ou monitor inteiro), faz cortes, adiciona anotacoes simples, escolhe a qualidade e salva ou copia o GIF em poucos passos, sem configuracao previa.
- O aplicativo roda 100% nativo em Rust, offline e sem conta em **Linux (x64)**, **Windows (x64)**, **macOS ARM64** e **macOS Intel (x86_64)**.
- Cada plataforma conta com **instalador nativo** (`.exe` no Windows, `.deb`/`.rpm` no Linux, `.dmg` no macOS ARM/Intel) e **versao portatil** (`.zip` com modo portatil no Windows, `.AppImage` + `.tar.gz` no Linux, `.zip` com `.app` autocontido no macOS ARM/Intel).
- Os perfis de qualidade geram arquivos GIF comprovadamente leves mantendo legibilidade da tela gravada, com velocidade nativa de codificacao em Rust.

## Fora do escopo

Itens explicitamente fora desta versao:
- Gravacao de audio ou microfone (o formato GIF nao suporta audio).
- Gravacao de webcam (picture-in-picture).
- Conta de usuario, login, nuvem, links hospedados ou telemetria online.
- Exportacao para outros formatos de video/imagem (MP4, WebM, APNG).
- Edicoes avancadas: recorte de area (crop) pos-gravacao, controle de velocidade por trecho, destaque automatico de cliques/teclas, desfoque/ocultacao (blur) e camadas complexas de animacao.

## Restricoes (prazo, plataforma, orcamento, tecnologia)

- **Linguagem obrigatoria**: **Rust** (workspace nativo compilado, substituindo a implementacao legada em Python preservada na branch `legacy/python-v0.2` / tag `v0.2.0-python`).
- **Plataformas e arquiteturas**: Linux (`x86_64`), Windows (`x86_64`), macOS Apple Silicon (`aarch64-apple-darwin`) e macOS Intel (`x86_64-apple-darwin`).
- **Distribuicao**: instaladores nativos **e** versoes portateis para todas as 4 plataformas/arquiteturas, automatizados via GitHub Actions.
- **Funcionamento**: 100% offline, sem conta e sem envio de dados externos.
- **Idiomas**: Portugues (Brasil) e Ingles, com troca direta em tempo real na interface.
- **Orcamento**: zero servicos ou certificados pagos obrigatorios.
- **Ambiente da equipe**: notebook Dell XPS L502X com 8 GB de RAM (compilacoes locais e execucao de agentes sequenciais para preservar memoria).
- **Publicacao e Git**: sincronizacao autorizada com o repositorio oficial `https://github.com/emilianostack/litegif.git` (sem `push --force` na `main`).

## Glossario

- **Area recortada (regiao)**: retangulo livre selecionado pela pessoa na tela antes de gravar.
- **Corte (trim e remocao de trecho)**: exclusao do inicio/fim da gravacao ou de um ou mais trechos no meio antes de exportar o GIF.
- **Anotacao**: elemento visual simples (texto, seta ou retangulo de destaque) exibido sobre a gravacao em um intervalo de tempo ou durante todo o GIF.
- **Perfil de qualidade**: predefinicao simples (Leve, Equilibrado, Alta) que combina resolucao, quadros por segundo e otimizacao de cores/deduplicacao para controlar o tamanho final do GIF.
- **Modo portatil (portable)**: execucao direta do aplicativo sem instalacao no sistema, armazenando preferencias (`config.json`) localmente quando houver marcador portatil (`portable.marker`) ao lado do executavel.
