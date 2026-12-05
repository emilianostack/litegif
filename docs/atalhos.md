# Atalhos globais e segundo plano / Global shortcuts and background mode

## Portugues (Brasil)

Com o LiteGif aberto (mesmo minimizado), use as teclas abaixo em qualquer programa. **Aperte uma
vez para comecar a gravar e aperte de novo (qualquer um dos tres) para parar**: o LiteGif volta
com o editor aberto. Gravacoes por atalho comecam sem contagem regressiva e o LiteGif sai da
frente antes do primeiro quadro.

| Gravar | Windows / Linux (X11) | macOS |
| --- | --- | --- |
| Area: abre a selecao e grava assim que voce solta o mouse | `Alt+Shift+1` | `⌃⇧1` (Control+Shift+1) |
| Janela em primeiro plano | `Alt+Shift+2` | `⌃⇧2` |
| Tela inteira (monitor do cursor no Windows; principal nos demais) | `Alt+Shift+3` | `⌃⇧3` |

- Escolhidas para nao conflitar com o sistema: `Ctrl+Alt` vira AltGr no teclado ABNT2, a tecla
  Windows tem atalhos proprios e `⌘⇧3/4/5` sao as capturas do macOS.
- Na selecao de area, apertar o atalho de novo (ou `Esc`) cancela sem gravar.
- Se voce estiver no editor, um novo atalho descarta a gravacao aberta e comeca outra.
- Se outro programa ja usa uma das combinacoes, as demais continuam ativas e a tela de captura
  mostra qual nao funcionou.

### Segundo plano
- Painel **Atalhos globais e segundo plano** na tela de captura: ligar/desligar os atalhos e
  escolher se fechar a janela mantem o LiteGif rodando.
- **Windows/macOS** (padrao ligado): fechar minimiza; o icone na bandeja / barra de menus tem
  Abrir LiteGif, os 3 modos de gravacao e **Sair**.
- **Linux** (padrao desligado, nao ha icone na bandeja): com a opcao ligada a janela fica
  minimizada na barra de tarefas; desligue-a e feche para sair.
- `litegif --background` inicia ja minimizado — util para colocar nos programas de inicializacao.

### Limitacoes
- **Wayland** nao permite atalhos globais para aplicativos: use uma sessao X11 (ou "GNOME em
  Xorg") ou os botoes da janela.
- **macOS**: a gravacao precisa da permissao **Gravacao de Tela** (Ajustes do Sistema >
  Privacidade e Seguranca).

## English

With LiteGif running (even minimized), press the keys below in any app. **Press once to start
recording and press again (any of the three) to stop**; LiteGif comes back with the editor.
Shortcut recordings start without a countdown and LiteGif gets out of the way first.

| Record | Windows / Linux (X11) | macOS |
| --- | --- | --- |
| Area (select, then it records) | `Alt+Shift+1` | `⌃⇧1` |
| Foreground window | `Alt+Shift+2` | `⌃⇧2` |
| Full screen (monitor under the cursor on Windows, primary elsewhere) | `Alt+Shift+3` | `⌃⇧3` |

Background: with "keep running in the background" on (default on Windows/macOS), closing the
window minimizes it; use the tray / menu bar icon to open or **Quit**. On Linux there is no tray
icon, so the option is off by default. `litegif --background` starts minimized. Wayland does not
allow global shortcuts for apps.
