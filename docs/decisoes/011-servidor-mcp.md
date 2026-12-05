# ADR-011: Servidor MCP embutido (`litegif mcp`)

Data: 2026-12-05 · Status: aceita · Historia: H-016

## Contexto
A pessoa quer que assistentes de IA (Claude Desktop, Claude Code e outros clientes MCP) usem o
LiteGif para ver a tela, gravar e gerar GIFs. O produto e 100% offline, ultraleve, sem conta e
distribuido como binario unico nas 4 plataformas.

## Decisao
1. O servidor MCP e um **subcomando do mesmo binario** (`litegif mcp`), nao um executavel
   separado: os instaladores e portateis da H-015 ja o entregam sem mudancas.
2. Transporte **stdio** apenas (JSON-RPC 2.0, uma mensagem por linha). Nada de HTTP/porta de
   rede: nenhum acesso remoto e o requisito offline continua valido.
3. Implementacao propria e sincrona em `crates/litegif-app/src/mcp.rs` com `serde_json` (ja
   usado no nucleo) em vez de um SDK (`rmcp`), para nao trazer `tokio` e aumentar o binario.
   Escopo: `initialize` (negociacao de versao 2025-06-18/2025-03-26/2024-11-05), `ping`,
   `tools/list`, `tools/call`; notificacoes ignoradas; sem batching (removido no MCP 2025-06-18).
4. As ferramentas reutilizam `RecordingController`, `TimelineState`, `AnnotationStore`,
   `ExportService` e `ClipboardAdapter` da interface grafica, garantindo o mesmo resultado.
5. Falhas de dominio viram resultado `isError: true` com o codigo `error.*`; argumentos de
   protocolo invalidos ou ferramenta desconhecida viram erro JSON-RPC (-32602).
6. Seguranca: gravacao sem contagem regressiva so quando a IA pede; `output_path` precisa ser
   absoluto; no maximo 16 sessoes; sessoes apagadas ao fechar o stdin ou via `discard_session`.

## Consequencias
- Sem dependencias novas no binario (`image` e `serde_json` ja estavam no workspace).
- Protocolo coberto por testes com adaptadores simulados e por teste ponta a ponta do binario.
- No Windows o binario release usa o subsistema GUI; clientes MCP passam stdin/stdout por pipes,
  entao funciona, mas `litegif mcp` digitado num terminal nao mostra saida (comportamento esperado).
- Recursos/prompts MCP ficam para o futuro, se houver demanda.
