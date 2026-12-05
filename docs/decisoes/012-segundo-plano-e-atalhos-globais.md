# ADR-012: Segundo plano e atalhos globais (`Alt+Shift+1/2/3`)

Data: 2026-12-05 · Status: aceita · Historia: H-018

## Contexto
A pessoa quer deixar o LiteGif rodando em segundo plano e gravar com combinacoes de teclas
globais, como as capturas do macOS: uma para area, uma para janela e uma para a tela inteira;
apertar uma vez inicia e apertar de novo para. As teclas precisam existir nos 3 sistemas, nao
conflitar com atalhos do sistema operacional e ser faceis de usar.

## Decisao
1. **Teclas padrao**

   | Acao | Windows / Linux (X11) | macOS |
   | --- | --- | --- |
   | Area (seleciona e ja grava) | `Alt+Shift+1` | `⌃⇧1` (Ctrl+Shift+1) |
   | Janela em primeiro plano | `Alt+Shift+2` | `⌃⇧2` |
   | Tela inteira | `Alt+Shift+3` | `⌃⇧3` |

   Evitados: `Ctrl+Alt+…` (e AltGr no ABNT2 e digita ¹²³), `Win+Shift+S`, `Win+Alt+R`,
   `Alt+PrtScn`, `Win+Shift+numero` (barra de tarefas), `Ctrl+Shift+7/8` (listas no Gmail/Docs) e
   `⌘⇧3/4/5/6` (capturas do macOS). `Alt+Shift` sozinho troca o layout do teclado no Windows quando
   ha mais de um layout instalado, mas so quando nenhuma outra tecla e apertada junto, entao
   `Alt+Shift+digito` nao dispara a troca.
2. **Crates**: `global-hotkey 0.9.0` (Windows `RegisterHotKey`, macOS Carbon, Linux X11 via
   `x11rb`, sem GTK) e `tray-icon 0.26.1` apenas no Windows/macOS, sem recursos padrao. No Linux a
   bandeja exigiria GTK/libappindicator; fica sem icone.
3. **Segundo plano = janela minimizada, nunca oculta.** Experimento no Windows: com
   `Visible(false)` o eframe para de chamar `update()` e nao aplica nem comandos de outras threads;
   minimizada ou fora da tela continua. Gravacao por atalho minimiza o LiteGif, espera 400 ms (fim
   da animacao) e grava sem contagem regressiva; ao parar, restaura a janela com o editor.
4. Fechar a janela com "continuar em segundo plano" ligado (padrao no Windows/macOS) minimiza; a
   bandeja tem Abrir, os 3 modos de gravacao e Sair. No Linux a opcao vem desligada.
5. **Wayland**: o protocolo nao oferece atalhos globais para aplicativos; detectamos
   (`XDG_SESSION_TYPE`/`WAYLAND_DISPLAY`) e mostramos a limitacao em vez de registrar via XWayland.
6. Alvos: janela em primeiro plano (`GetForegroundWindow` no Windows; demais: primeira janela
   listada que nao seja o LiteGif) e monitor sob o cursor (`GetCursorPos` no Windows; demais:
   principal). Se um atalho ja estiver em uso, os outros continuam e a tela de captura avisa.
7. `litegif --background` inicia minimizado (para atalhos de inicializacao do sistema).

## Consequencias
- Binario release Windows ~6,0 MB (+~0,3 MB).
- A janela minimizada continua na barra de tarefas/Dock (comportamento nativo e previsivel).
- Atalho de gravar a partir do editor descarta a gravacao aberta (pressupoe intencao explicita).
- Futuro: teclas configuraveis, iniciar com o sistema, alvo sob o cursor no macOS/Linux e um
  comando `litegif --toggle` para atalhos de sistema no Wayland (exige instancia unica/IPC).
