# LiteGif website and free domain

The static website lives in `site/` (HTML + CSS + JS, no build step) and is published by the
`.github/workflows/pages.yml` workflow on every push to `main` that touches `site/` (it can also be
run by hand: Actions > Pages > Run workflow). The download links are filled in the browser from the
latest GitHub Release (public API). The site opens in English by default; the language button
switches to Portuguese and the choice is remembered in the browser.

- Home page: `site/index.html` · User manual: `site/manual.html`
- Shared files: `site/style.css` (look and dark mode) and `site/app.js` (language, OS tabs, copy
  buttons, downloads)
- Live at `https://emilianostack.github.io/litegif/`

## 1. Enable GitHub Pages (once — already done)
1. GitHub > `emilianostack/litegif` > **Settings > Pages**.
2. Under **Build and deployment > Source**, choose **GitHub Actions**.
3. Run the **Pages** workflow (Actions tab > Pages > Run workflow) or push a change to `site/`.

## 2. Register the free domain (DigitalPlat FreeDomain — pending)
Project: https://github.com/DigitalPlatDev/FreeDomain — suffixes `.dpdns.org`, `.us.kg`, `.qzz.io`,
`.xx.kg`, `.qd.je`; one free domain per account.

1. **External DNS first** (FreeDomain has no DNS editor; it only delegates nameservers).
   E.g. Cloudflare (free) > **Add a domain** > type `litegif.dpdns.org` > Free plan.
   Write down the 2 nameservers it shows (e.g. `ana.ns.cloudflare.com`, `bob.ns.cloudflare.com`).
2. Create an account on the FreeDomain dashboard (link in the project README) with your real data.
3. **Register** > name `litegif` > suffix (e.g. `.dpdns.org`) > **Check availability** > enter the
   nameservers from step 1 > confirm. The domain shows up under **Domain List**.
4. In Cloudflare, create the record:
   - `CNAME` `litegif.dpdns.org` -> `emilianostack.github.io` (**DNS only**, grey cloud).
5. In the repository, create the file `site/CNAME` containing only `litegif.dpdns.org` and push it
   (or ask Claude). Under **Settings > Pages > Custom domain**, confirm the domain and tick
   **Enforce HTTPS** once the certificate is ready (it can take up to an hour).
6. Check: `nslookup -type=NS litegif.dpdns.org` should list the Cloudflare nameservers.

Renewal: manual, on the dashboard (**Domain List**); set reminders before it expires.
