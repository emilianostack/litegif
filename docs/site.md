# Site do LiteGif e dominio gratuito

O site estatico fica em `site/` (HTML + CSS + JS sem build) e e publicado pelo workflow
`.github/workflows/pages.yml` a cada push na `main` que altere `site/`. Os links de download
sao preenchidos no navegador a partir da ultima GitHub Release (API publica).

## 1. Ativar o GitHub Pages (uma vez)
1. GitHub > `emilianostack/litegif` > **Settings > Pages**.
2. Em **Build and deployment > Source**, escolha **GitHub Actions**.
3. Rode o workflow **Pages** (aba Actions > Pages > Run workflow) ou faca push em `site/`.
4. O site fica em `https://emilianostack.github.io/litegif/`.

## 2. Registrar o dominio gratuito (DigitalPlat FreeDomain)
Projeto: https://github.com/DigitalPlatDev/FreeDomain — sufixos `.dpdns.org`, `.us.kg`,
`.qzz.io`, `.xx.kg`, `.qd.je`; 1 dominio gratuito por conta.

1. **DNS externo primeiro** (o FreeDomain nao tem editor de DNS, so delega nameservers).
   Ex.: Cloudflare (gratis) > **Add a domain** > digite `litegif.dpdns.org` > plano Free.
   Anote os 2 nameservers mostrados (ex. `ana.ns.cloudflare.com`, `bob.ns.cloudflare.com`).
2. Crie a conta no painel do FreeDomain (link no README do projeto) com seus dados reais.
3. **Register** > nome `litegif` > sufixo (ex. `.dpdns.org`) > **Check availability** >
   informe os nameservers do passo 1 > confirme. Veja o dominio em **Domain List**.
4. No Cloudflare, crie o registro:
   - `CNAME` `litegif.dpdns.org` -> `emilianostack.github.io` (**DNS only**, nuvem cinza).
5. No repositorio, crie o arquivo `site/CNAME` contendo apenas `litegif.dpdns.org` e faca push
   (ou peca ao Claude). Em **Settings > Pages > Custom domain** confirme o dominio e marque
   **Enforce HTTPS** quando o certificado ficar pronto (pode levar ate 1 hora).
6. Verifique: `nslookup -type=NS litegif.dpdns.org` deve listar os nameservers do Cloudflare.

Renovacao: manual no painel (**Domain List**); configure lembretes antes do vencimento.
