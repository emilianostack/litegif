// LiteGif site: idioma PT/EN, abas de sistema, copiar comandos, downloads da ultima release.
(function () {
  "use strict";
  var REPO = "emilianostack/litegif";
  var body = document.body;

  function store(key, value) {
    try {
      if (value === undefined) return localStorage.getItem(key);
      localStorage.setItem(key, value);
    } catch (e) { return null; }
    return null;
  }

  // Idioma
  var langBtn = document.getElementById("lang");
  function setLang(l) {
    body.setAttribute("data-lang", l);
    var root = document.documentElement;
    root.lang = l === "pt" ? "pt-BR" : "en";
    var title = root.getAttribute(l === "pt" ? "data-title-pt" : "data-title-en");
    if (title) document.title = title;
    if (langBtn) langBtn.textContent = l === "pt" ? "EN" : "PT";
    store("litegif-lang", l);
  }
  // Ingles por padrao; a escolha feita no botao de idioma fica salva neste navegador.
  var saved = store("litegif-lang");
  setLang(saved === "pt" ? "pt" : "en");
  if (langBtn) langBtn.addEventListener("click", function () {
    setLang(body.getAttribute("data-lang") === "pt" ? "en" : "pt");
  });

  // Sistema operacional (abas sincronizadas na pagina inteira)
  function detectOs() {
    var p = ((navigator.userAgentData && navigator.userAgentData.platform) || navigator.platform || navigator.userAgent || "").toLowerCase();
    if (p.indexOf("mac") >= 0) return "macos";
    if (p.indexOf("linux") >= 0 || p.indexOf("x11") >= 0) return "linux";
    return "windows";
  }
  function setOs(os) {
    body.setAttribute("data-os", os);
    document.querySelectorAll(".ostabs button").forEach(function (b) {
      b.setAttribute("aria-pressed", b.getAttribute("data-os") === os ? "true" : "false");
    });
    store("litegif-os", os);
  }
  setOs(store("litegif-os") || detectOs());
  document.querySelectorAll(".ostabs button").forEach(function (b) {
    b.addEventListener("click", function () { setOs(b.getAttribute("data-os")); });
  });

  // Copiar blocos de codigo
  document.querySelectorAll(".copyable").forEach(function (box) {
    var btn = document.createElement("button");
    btn.type = "button";
    btn.className = "copy";
    btn.innerHTML = '<span class="pt">Copiar</span><span class="en">Copy</span>';
    btn.addEventListener("click", function () {
      var pre = box.querySelector("pre");
      var text = pre ? pre.innerText.replace(/\n$/, "") : "";
      var done = function () {
        btn.innerHTML = '<span class="pt">Copiado</span><span class="en">Copied</span>';
        setTimeout(function () { btn.innerHTML = '<span class="pt">Copiar</span><span class="en">Copy</span>'; }, 1600);
      };
      if (navigator.clipboard && navigator.clipboard.writeText) navigator.clipboard.writeText(text).then(done, function () {});
    });
    box.appendChild(btn);
  });

  // Sumario do manual: destaca a secao visivel
  var tocLinks = document.querySelectorAll(".toc a[href^='#']");
  if (tocLinks.length && "IntersectionObserver" in window) {
    var byId = {};
    tocLinks.forEach(function (a) { byId[a.getAttribute("href").slice(1)] = a; });
    var io = new IntersectionObserver(function (entries) {
      entries.forEach(function (e) {
        if (!e.isIntersecting) return;
        tocLinks.forEach(function (a) { a.classList.remove("on"); });
        var a = byId[e.target.id];
        if (a) a.classList.add("on");
      });
    }, { rootMargin: "-20% 0px -70% 0px" });
    Object.keys(byId).forEach(function (id) {
      var el = document.getElementById(id);
      if (el) io.observe(el);
    });
  }

  // Downloads da ultima release
  var GROUPS = {
    "dl-windows": [["-windows-x64-setup.exe", "Instalador .exe", "Installer .exe"],
                   ["-windows-x64-portable.zip", "Portátil .zip", "Portable .zip"]],
    "dl-linux":   [["-linux-x64.deb", "Debian/Ubuntu .deb", "Debian/Ubuntu .deb"],
                   ["-linux-x64.rpm", "Fedora/openSUSE .rpm", "Fedora/openSUSE .rpm"],
                   ["-linux-x64.AppImage", "AppImage", "AppImage"],
                   ["-linux-x64-portable.tar.gz", "Portátil .tar.gz", "Portable .tar.gz"]],
    "dl-macos":   [["-macos-arm64.dmg", "Apple Silicon .dmg", "Apple Silicon .dmg"],
                   ["-macos-x64.dmg", "Intel .dmg", "Intel .dmg"],
                   ["-macos-arm64-portable.zip", "Apple Silicon portátil", "Apple Silicon portable"],
                   ["-macos-x64-portable.zip", "Intel portátil", "Intel portable"]]
  };
  var hasDl = Object.keys(GROUPS).some(function (id) { return document.getElementById(id); });
  var verEls = document.querySelectorAll("[data-version]");
  if (!hasDl && !verEls.length) return;

  function mb(n) { return (n / 1048576).toFixed(1) + " MB"; }
  function item(href, pt, en, size) {
    var li = document.createElement("li"), a = document.createElement("a");
    a.href = href;
    a.innerHTML = '<b><span class="pt"></span><span class="en"></span></b><span></span>';
    a.querySelector(".pt").textContent = pt;
    a.querySelector(".en").textContent = en;
    a.lastChild.textContent = size;
    li.appendChild(a);
    return li;
  }
  fetch("https://api.github.com/repos/" + REPO + "/releases/latest", { headers: { Accept: "application/vnd.github+json" } })
    .then(function (r) { if (!r.ok) throw new Error(r.status); return r.json(); })
    .then(function (rel) {
      verEls.forEach(function (el) { el.textContent = rel.tag_name; });
      Object.keys(GROUPS).forEach(function (id) {
        var ul = document.getElementById(id);
        if (!ul) return;
        ul.innerHTML = "";
        GROUPS[id].forEach(function (g) {
          var asset = (rel.assets || []).filter(function (a) { return a.name.slice(-g[0].length) === g[0]; })[0];
          if (asset) ul.appendChild(item(asset.browser_download_url, g[1], g[2], mb(asset.size)));
        });
      });
    })
    .catch(function () { /* mantem o link para a pagina de releases */ });
})();
