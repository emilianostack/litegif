# Visao do produto: LiteGif

## Problema

Pessoas que precisam mostrar o funcionamento de uma tela ou registrar um exemplo rapido em GIF — especialmente no macOS, mas tambem no Windows — nao encontram com facilidade um aplicativo simples de usar que permita fazer edicoes basicas (como cortes e anotacoes) e que gere arquivos GIF realmente leves, sem exigir contas, internet ou ferramentas complexas.

## Para quem

Pessoas usuarias de computadores Windows e macOS (Apple Silicon/ARM e Intel) em uso geral — como profissionais de produto, suporte, tecnologia, educacao ou uso cotidiano — que gravam telas para explicar um fluxo ou demonstrar um exemplo rapidamente.

## Objetivo e resultado esperado

Criar o **LiteGif**, um aplicativo desktop multiplataforma, leve, simples de usar, 100% offline e sem conta, disponivel em Portugues (Brasil) e Ingles, focado em gravar a tela, editar de forma descomplicada (cortes, qualidade e anotacoes) e gerar GIFs leves prontos para salvar em arquivo ou copiar direto para colar em outros aplicativos.

Como saberemos que deu certo:
- A pessoa grava uma tela, faz um corte, adiciona uma anotacao simples, escolhe a qualidade e salva ou copia o GIF em poucos passos, sem precisar de configuracao previa.
- O aplicativo funciona 100% offline e sem conta no Windows e no macOS (ARM e Intel).
- Os perfis de qualidade permitem gerar arquivos GIF comprovadamente leves mantendo legibilidade da tela gravada.

## Fora do escopo

Itens explicitamente fora da primeira versao (MVP):
- Gravacao de audio ou microfone (o formato GIF nao suporta audio).
- Gravacao de webcam (picture-in-picture).
- Conta de usuario, login, nuvem, links hospedados ou telemetria online.
- Exportacao para outros formatos de video/imagem (MP4, WebM, APNG).
- Edicoes avancadas: recorte de area (crop) pos-gravacao, controle de velocidade por trecho, destaque automatico de cliques/teclas, desfoque/ocultacao (blur) e camadas complexas de animacao.
- Pausar/retomar durante a gravacao e atalhos globais personalizaveis (avaliados para versoes seguintes).

## Restricoes (prazo, plataforma, orcamento, tecnologia)

- **Plataformas**: Windows (x64) e macOS (Apple Silicon ARM64 e Intel x86_64).
- **Funcionamento**: 100% offline, sem conta e sem envio de dados externos.
- **Idiomas**: Portugues (Brasil) e Ingles, com troca direta na interface.
- **Leveza**: aplicativo leve no consumo de recursos e focado em gerar arquivos GIF leves.
- **Orcamento**: sem servicos ou dependencias pagas na primeira versao.
- **Ambiente da equipe**: notebook Dell XPS L502X com 8 GB de RAM (escolhas tecnicas devem priorizar build e execucao leves).
- **Publicacao e Git**: nao criar repositorio remoto, nao fazer push e nao publicar pacotes sem autorizacao explicita da pessoa.

## Glossario

- **Area recortada (regiao)**: retangulo livre selecionado pela pessoa na tela antes de gravar.
- **Corte (trim e remocao de trecho)**: exclusao do inicio/fim da gravacao ou de um trecho no meio antes de exportar o GIF.
- **Anotacao**: elemento visual simples (texto, seta ou retangulo de destaque) exibido sobre a gravacao em um intervalo de tempo ou durante todo o GIF.
- **Perfil de qualidade**: predefinicao simples (Leve, Equilibrado, Alta) que combina resolucao, quadros por segundo e otimizacao de cores para controlar o tamanho final do GIF.
- **Area de transferencia (clipboard)**: memoria temporaria do sistema para colar o arquivo GIF diretamente em chats, e-mails ou documentos.
