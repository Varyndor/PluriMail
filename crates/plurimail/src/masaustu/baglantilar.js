(() => {
  if (window.top !== window || location.hostname !== "127.0.0.1") return;

  function notice(text, error) {
    if (typeof window.bildirim === "function") {
      window.bildirim(text, error ? "hata" : "bilgi");
    } else if (error) {
      const dialog = document.createElement("dialog");
      const message = document.createElement("p");
      message.textContent = text;
      const close = document.createElement("button");
      close.textContent = "Kapat";
      close.onclick = () => dialog.close();
      dialog.append(message, close);
      dialog.addEventListener("close", () => dialog.remove(), { once: true });
      document.body.append(dialog);
      dialog.showModal();
    }
  }

  function follow(event) {
    if (!event.isTrusted || event.defaultPrevented || event.button > 1) return;
    const link = event.target instanceof Element && event.target.closest("a[href]");
    if (!link) return;
    const url = new URL(link.href, location.href);
    const file = link.hasAttribute("download") && url.origin === location.origin
      && (url.pathname === "/ek" || url.pathname === "/disa");
    const external = url.origin !== location.origin && (url.protocol === "http:" || url.protocol === "https:");
    if (!file && !external) return;
    event.preventDefault();
    event.stopImmediatePropagation();
    const command = file ? "masaustu_indir" : "masaustu_baglanti_ac";
    const args = file ? { adres: url.href, ad: link.download } : { adres: url.href };
    const bridge = window.__TAURI_INTERNALS__;
    if (!bridge) {
      notice("Masaüstü işlemi başlatılamadı.", true);
      return;
    }
    bridge.invoke(command, args).then((saved) => {
      if (file && saved) notice("Dosya kaydedildi.", false);
    }, (error) => {
      notice(typeof error === "string" ? error : "Masaüstü işlemi tamamlanamadı.", true);
    });
  }

  document.addEventListener("click", follow, true);
  document.addEventListener("auxclick", follow, true);
})();
