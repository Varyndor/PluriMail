(() => {
  const data = JSON.parse(document.getElementById("ui-language").textContent);
  const numbers = new Intl.NumberFormat(data.format);
  const plurals = new Intl.PluralRules(data.lang);
  const isolate = value => data.dir === "rtl" ? "\u2068" + value + "\u2069" : value;
  let outdated = false;
  let mismatches = 0;

  function t(key, values = {}) {
    const message = data.messages[key];
    const pattern = typeof message === "string" ? message : message?.[plurals.select(values.count)];
    if (pattern === undefined) throw new Error("Missing UI message: " + key);
    return pattern.replace(/\{\$([\w-]+)\}/g, (_, name) => {
      const value = values[name];
      return isolate(typeof value === "number" ? numbers.format(value) : String(value ?? ""));
    });
  }

  function check() {
    window.dispatchEvent(new Event("plurimail:language-check"));
  }

  function matches(response) {
    const language = response.headers?.get("Content-Language");
    const format = response.headers?.get("X-PluriMail-Format");
    if (language && (language !== data.lang || (format && format !== data.format))) {
      outdated = true;
      mismatches++;
      check();
      return false;
    }
    return true;
  }

  function watch(refresh, busy, warn) {
    let probeRequest;
    let refreshing = false;
    let warningVisible = false;
    function update() {
      if (refreshing) return;
      if (!outdated) {
        if (warningVisible) warn("");
        warningVisible = false;
        return;
      }
      if (busy()) {
        warningVisible = true;
        warn(t("web-language-changed"));
      } else {
        refreshing = true;
        refresh();
      }
    }
    function probe() {
      if (document.visibilityState === "hidden") return;
      probeRequest?.abort();
      probeRequest = new AbortController();
      const { signal } = probeRequest;
      const observedMismatches = mismatches;
      fetch("/language", { cache: "no-store", signal }).then(response => {
        if (signal.aborted || !response.ok) return;
        if (observedMismatches !== mismatches) {
          probe();
          return;
        }
        if (matches(response) && outdated && response.headers.get("Content-Language") === data.lang
            && response.headers.get("X-PluriMail-Format") === data.format) {
          outdated = false;
          check();
        }
      }).catch(() => {});
    }
    window.addEventListener("plurimail:language-check", update);
    window.addEventListener("pageshow", probe);
    document.addEventListener("visibilitychange", probe);
    return () => {
      probeRequest?.abort();
      window.removeEventListener("plurimail:language-check", update);
      window.removeEventListener("pageshow", probe);
      document.removeEventListener("visibilitychange", probe);
    };
  }

  globalThis.plurimailLocale = { ...data, t, matches, check, watch, isolate, number: value => numbers.format(value), get outdated() { return outdated; } };
})();
