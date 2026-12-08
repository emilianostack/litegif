# Global shortcuts and background mode

**English** · [Português (Brasil)](#português-brasil)

## English

With LiteGif running (even minimized), use the keys below from any app. **Press once to start
recording and press again (any of the three) to stop**: LiteGif comes back with the editor open.
Shortcut recordings start without a countdown, and LiteGif gets out of the way before the first
frame.

| Record | Windows / Linux (X11) | macOS |
| --- | --- | --- |
| Area: opens the selection and records as soon as you release the mouse | `Ctrl+Shift+F1` | `⌃⌥1` (Control+Option+1) |
| Window: the screen freezes, the window under the mouse lights up and a click picks it | `Ctrl+Shift+F2` | `⌃⌥2` |
| Full screen (monitor under the cursor on Windows; primary monitor elsewhere) | `Ctrl+Shift+F3` | `⌃⌥3` |

- Chosen to avoid system shortcuts: `Ctrl+Alt` is AltGr on many international layouts (e.g.
  Brazilian ABNT2), the Windows key has its own shortcuts, `⌘⇧3/4/5` are macOS screenshots and `⌃⇧1/2/3` clashed with
  macOS's own shortcuts.
- While picking an area or a window, pressing the shortcut again (or `Esc`) cancels without
  recording.
- If you are in the editor, a new shortcut discards the open recording and starts another.
- If another app already uses one of the combinations, the others stay active and the capture
  screen shows which one failed.
- When recording an area or a window, a red "● REC" frame marks it on screen and never shows up
  in the GIF (Windows, macOS, Linux X11).

### Background mode
- **Global shortcuts and background** panel on the capture screen: turn the shortcuts on/off and
  choose whether closing the window keeps LiteGif running.
- **Windows/macOS** (on by default): closing minimizes; the tray / menu bar icon has Open LiteGif,
  the 3 recording modes and **Quit**.
- **Linux** (off by default, there is no tray icon): with the option on, the window stays
  minimized in the taskbar; turn it off and close the window to quit.
- `litegif --background` starts already minimized — handy for login/startup items.

### Limitations
- **Wayland** does not allow global shortcuts for apps: use an X11 session (e.g. "GNOME on Xorg")
  or the buttons in the window.
- **macOS**: recording needs the **Screen Recording** permission (System Settings > Privacy &
  Security).

## Português (Brasil)

Com o LiteGif aberto (mesmo minimizado), use as teclas abaixo em qualquer programa. **Aperte uma
vez para comecar a gravar e aperte de novo (qualquer um dos tres) para parar**: o LiteGif volta
com o editor aberto. Gravacoes por atalho comecam sem contagem regressiva e o LiteGif sai da
frente antes do primeiro quadro.

| Gravar | Windows / Linux (X11) | macOS |
| --- | --- | --- |
| Area: abre a selecao e grava assim que voce solta o mouse | `Ctrl+Shift+F1` | `⌃⌥1` (Control+Option+1) |
| Janela: a tela congela, a janela sob o mouse fica destacada e um clique a escolhe | `Ctrl+Shift+F2` | `⌃⌥2` |
| Tela inteira (monitor do cursor no Windows; principal nos demais) | `Ctrl+Shift+F3` | `⌃⌥3` |

- Escolhidas para nao conflitar com o sistema: `Ctrl+Alt` vira AltGr no teclado ABNT2, a tecla
  Windows tem atalhos proprios, `⌘⇧3/4/5` sao as capturas do macOS e `⌃⇧1/2/3`
  conflitava com atalhos do proprio macOS.
- Escolhendo a area ou a janela, apertar o atalho de novo (ou `Esc`) cancela sem gravar.
- Se voce estiver no editor, um novo atalho descarta a gravacao aberta e comeca outra.
- Se outro programa ja usa uma das combinacoes, as demais continuam ativas e a tela de captura
  mostra qual nao funcionou.
- Na gravacao de area ou de janela, uma moldura vermelha "● REC" marca o que esta sendo gravado,
  sem aparecer no GIF (Windows, macOS, Linux X11).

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
