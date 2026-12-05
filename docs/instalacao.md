# Instalacao do LiteGif / Installing LiteGif

[Portugues (Brasil)](#portugues-brasil) · [English](#english)

Todos os arquivos ficam na pagina de Releases do GitHub / All files are on the GitHub Releases page:
<https://github.com/emilianostack/litegif/releases>

| Sistema / System | Instalador / Installer | Portatil / Portable |
| --- | --- | --- |
| Windows 10/11 x64 | `LiteGif-<ver>-windows-x64-setup.exe` | `LiteGif-<ver>-windows-x64-portable.zip` |
| Linux x64 (Debian/Ubuntu) | `LiteGif-<ver>-linux-x64.deb` | `LiteGif-<ver>-linux-x64.AppImage` |
| Linux x64 (Fedora/openSUSE) | `LiteGif-<ver>-linux-x64.rpm` | `LiteGif-<ver>-linux-x64-portable.tar.gz` |
| macOS 11+ Apple Silicon (M1/M2/M3/M4) | `LiteGif-<ver>-macos-arm64.dmg` | `LiteGif-<ver>-macos-arm64-portable.zip` |
| macOS 11+ Intel | `LiteGif-<ver>-macos-x64.dmg` | `LiteGif-<ver>-macos-x64-portable.zip` |

---

## Portugues (Brasil)

### Instalador ou portatil?

- **Instalador**: cria atalho no menu do sistema e desinstalador. As configuracoes ficam na pasta
  do usuario (`%APPDATA%\LiteGif`, `~/.config/litegif` ou `~/Library/Application Support/LiteGif`).
- **Portatil**: nada e instalado. Descompacte e execute. O arquivo `portable.marker` ao lado do
  programa faz o LiteGif gravar as configuracoes **somente** em `data/config.json` na mesma pasta
  (ideal para pendrive ou computador sem permissao de instalar). Apague `portable.marker` para
  voltar ao modo normal.

### Windows

1. Baixe `...-windows-x64-setup.exe` e execute. Nao precisa de administrador: instala so para o
   seu usuario, em portugues ou ingles.
2. **Aviso do SmartScreen** ("O Windows protegeu o computador"): o LiteGif e gratuito e nao tem
   certificado pago de assinatura. Clique em **Mais informacoes** > **Executar assim mesmo**.
   Confira antes o SHA-256 (abaixo) se quiser ter certeza de que o arquivo e o original.
3. Desinstalar: *Configuracoes > Aplicativos > LiteGif > Desinstalar*.
4. Portatil: descompacte o `.zip` e abra `litegif.exe`.

Placas de video antigas (ex. Intel HD Graphics 3000) e maquinas virtuais sao suportadas: o
LiteGif usa OpenGL 2.1 ou superior.

### Linux

- **Debian/Ubuntu/Mint**: `sudo apt install ./LiteGif-<ver>-linux-x64.deb`
- **Fedora/openSUSE**: `sudo dnf install ./LiteGif-<ver>-linux-x64.rpm`
  (ou `sudo zypper install ./LiteGif-<ver>-linux-x64.rpm`)
- **AppImage (portatil)**: `chmod +x LiteGif-<ver>-linux-x64.AppImage` e execute. Para o modo
  portatil, crie um arquivo vazio `portable.marker` na mesma pasta do `.AppImage`.
- **tar.gz (portatil)**: `tar xzf LiteGif-<ver>-linux-x64-portable.tar.gz` e execute `./litegif`.

Wayland: a captura passa pelo portal do desktop (XDG Desktop Portal) e o sistema pode pedir
permissao na primeira gravacao. Copiar o GIF usa `wl-copy` (pacote `wl-clipboard`) no Wayland
ou `xclip`/`xsel` no X11 — instale um deles se o botao *Copiar GIF* avisar que falta.

### macOS

1. Abra o `.dmg` e arraste **LiteGif** para **Aplicativos**. Escolha `arm64` para Mac com chip
   Apple (M1 ou mais novo) e `x64` para Mac com processador Intel.
2. **Aviso do Gatekeeper** ("nao pode ser aberto porque a Apple nao pode verificar"): o app nao
   tem certificado Apple Developer pago. Clique com o botao direito em LiteGif > **Abrir** >
   **Abrir**. No macOS 15+, se nao aparecer a opcao, va em *Ajustes do Sistema > Privacidade e
   Seguranca* e clique em **Abrir Mesmo Assim**.
3. **Permissao de Gravacao de Tela**: na primeira gravacao, autorize em *Ajustes do Sistema >
   Privacidade e Seguranca > Gravacao de Tela* e reabra o LiteGif.
4. Portatil: descompacte o `.zip`; mantenha `portable.marker` na mesma pasta do `LiteGif.app`.

### Conferir a integridade (SHA-256)

Cada release tem `SHA256SUMS.txt`. Compare com o hash do arquivo baixado:

- Windows (PowerShell): `Get-FileHash .\LiteGif-<ver>-windows-x64-setup.exe -Algorithm SHA256`
- Linux: `sha256sum -c SHA256SUMS.txt --ignore-missing`
- macOS: `shasum -a 256 -c SHA256SUMS.txt --ignore-missing`

### Verificacao rapida sem abrir janela

`litegif --check` (ou `litegif --check --portable`) imprime `LiteGif <versao> check OK` quando o
programa, as traducoes e os perfis estao integros.

---

## English

### Installer or portable?

- **Installer**: adds a menu shortcut and an uninstaller. Settings live in the user folder
  (`%APPDATA%\LiteGif`, `~/.config/litegif` or `~/Library/Application Support/LiteGif`).
- **Portable**: nothing is installed. Extract and run. The `portable.marker` file next to the
  program makes LiteGif store settings **only** in `data/config.json` in the same folder (great for
  USB drives or locked-down computers). Delete `portable.marker` to go back to normal mode.

### Windows

1. Download `...-windows-x64-setup.exe` and run it. No administrator needed: it installs for your
   user only, in Portuguese or English.
2. **SmartScreen warning** ("Windows protected your PC"): LiteGif is free and has no paid
   code-signing certificate. Click **More info** > **Run anyway**. Check the SHA-256 (below) first
   if you want to be sure the file is the original.
3. Uninstall: *Settings > Apps > LiteGif > Uninstall*.
4. Portable: extract the `.zip` and open `litegif.exe`.

Older graphics (e.g. Intel HD Graphics 3000) and virtual machines are supported: LiteGif needs
OpenGL 2.1 or newer.

### Linux

- **Debian/Ubuntu/Mint**: `sudo apt install ./LiteGif-<ver>-linux-x64.deb`
- **Fedora/openSUSE**: `sudo dnf install ./LiteGif-<ver>-linux-x64.rpm`
  (or `sudo zypper install ./LiteGif-<ver>-linux-x64.rpm`)
- **AppImage (portable)**: `chmod +x LiteGif-<ver>-linux-x64.AppImage` and run it. For portable
  mode, create an empty `portable.marker` file in the same folder as the `.AppImage`.
- **tar.gz (portable)**: `tar xzf LiteGif-<ver>-linux-x64-portable.tar.gz` and run `./litegif`.

Wayland: capture goes through the desktop portal (XDG Desktop Portal) and the system may ask for
permission on the first recording. Copying the GIF uses `wl-copy` (`wl-clipboard`
package) on Wayland or `xclip`/`xsel` on X11 — install one if *Copy GIF* says it is missing.

### macOS

1. Open the `.dmg` and drag **LiteGif** to **Applications**. Pick `arm64` for Apple-chip Macs (M1
   or newer) and `x64` for Intel Macs.
2. **Gatekeeper warning** ("cannot be opened because Apple cannot check it"): the app has no paid
   Apple Developer certificate. Right-click LiteGif > **Open** > **Open**. On macOS 15+, if that
   option is missing, go to *System Settings > Privacy & Security* and click **Open Anyway**.
3. **Screen Recording permission**: on the first recording, allow it in *System Settings > Privacy
   & Security > Screen Recording* and reopen LiteGif.
4. Portable: extract the `.zip`; keep `portable.marker` in the same folder as `LiteGif.app`.

### Verify integrity (SHA-256)

Each release ships `SHA256SUMS.txt`. Compare it with the downloaded file's hash:

- Windows (PowerShell): `Get-FileHash .\LiteGif-<ver>-windows-x64-setup.exe -Algorithm SHA256`
- Linux: `sha256sum -c SHA256SUMS.txt --ignore-missing`
- macOS: `shasum -a 256 -c SHA256SUMS.txt --ignore-missing`

### Quick headless check

`litegif --check` (or `litegif --check --portable`) prints `LiteGif <version> check OK` when the
program, translations and quality profiles are intact.
