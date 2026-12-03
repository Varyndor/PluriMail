// Bu dosyaya uygulanan AGPL-3.0 ek koşulları depo kökündeki NOTICE.md dosyasındadır.

import { useEffect, useRef, useState, type FormEvent } from "react";

type Mektup = { hesap: string; klasor: string; uid: string; gecerlilik?: string; kimden: string; konu: string; tarih: string; yildiz?: boolean; okundu?: boolean; cop?: string | null; taslak?: boolean };
type Ek = { id: string; ad: string; url: string };

type Klasor = { ad: string; rol: string | null; bagli?: boolean };
type Kutu = {
  hesaplar?: { adres: string }[];
  klasorler?: Klasor[];
  tasi_hedefleri?: string[];
  mektuplar?: Mektup[];
  govde?: string;
  govde_html?: string;
  ekler?: Ek[];
  secili_mektup?: Mektup;
  sayfa?: number;
  sayfa_sayisi?: number;
  gorunum?: string;
  secili_hesap?: string;
  secili_klasor?: string;
  tum_gelen_okunmamis?: number;
  mektup_erisilemiyor?: boolean;
};

type Props = {
  bağlanır?: boolean;
  mektup?: string;
  ret?: boolean;
  hesaplar?: string[];
  klasorler?: Klasor[];
  mektuplar?: Mektup[];
  acik?: string;
};

async function gonder(yol: string, alan: Record<string, string>): Promise<Response> {
  const govde = new URLSearchParams(alan);
  return fetch(yol, { method: "POST", headers: { "content-type": "application/x-www-form-urlencoded", Accept: "application/json" }, body: govde });
}

export function Ekran({ mektup, hesaplar: ilkHesaplar = [], klasorler = [], mektuplar = [], acik }: Props) {
  const [adres, setAdres] = useState("");
  const [hesaplar, setHesaplar] = useState<string[]>(ilkHesaplar);
  const [uzak, setUzak] = useState({ hesaplar: [] as string[], klasorler: [] as Klasor[], hedefler: [] as string[], mektuplar: [] as Mektup[],
    govde: "", govdeHtml: "", ekler: [] as Ek[], tumGelen: false, hesap: "", klasor: "Gelen Kutusu", okunmamis: 0, erisilemiyor: false });
  const gosterilenHesaplar = [...new Set([...uzak.hesaplar, ...hesaplar])];
  const gosterilenKlasorler = klasorler.length > 0 ? klasorler : uzak.klasorler;
  const gosterilenMektuplar = mektuplar.length > 0 ? mektuplar : uzak.mektuplar;
  const [hata, setHata] = useState("");
  const [saltAlim, setSaltAlim] = useState(false);
  const [klasorAyari, setKlasorAyari] = useState("");
  const [okundu, setOkundu] = useState<string | null>(null);
  const [durum, setDurum] = useState("");
  const [yükleniyor, setYükleniyor] = useState(true);
  const [sayfalama, setSayfalama] = useState({ sayfa: 1, toplam: 0 });
  const [secilenMektup, setSecilenMektup] = useState<Mektup>();
  const [listeSurumu, setListeSurumu] = useState(0);
  const silmeOnayi = useRef<HTMLDialogElement>(null);
  const bekleyenSilme = useRef<(() => void) | null>(null);

  useEffect(() => {
    const istek = new AbortController();
    const sorgu = new URLSearchParams(window.location.search);
    if (!sorgu.get("mektup")) sorgu.delete("mektup");
    fetch(`/kutu?${sorgu}`, { signal: istek.signal })
      .then((cevap) => cevap.ok ? cevap.json() : null)
      .then((gelen: Kutu | null) => {
        if (!gelen) throw new Error("Posta kutusu yüklenemedi.");
        if (istek.signal.aborted) return;
        setSayfalama({ sayfa: gelen.sayfa ?? 1, toplam: gelen.sayfa_sayisi ?? 0 });
        setSecilenMektup(gelen.secili_mektup ?? undefined);
        setUzak({
          hesaplar: (gelen.hesaplar ?? []).map((satir) => satir.adres),
          klasorler: gelen.klasorler ?? [],
          hedefler: gelen.tasi_hedefleri ?? [],
          mektuplar: gelen.mektuplar ?? [],
          govde: gelen.govde ?? "",
          govdeHtml: gelen.govde_html ?? "",
          ekler: gelen.ekler ?? [],
          tumGelen: gelen.gorunum === "tum-gelen",
          hesap: gelen.secili_hesap ?? "",
          klasor: gelen.secili_klasor ?? "Gelen Kutusu",
          okunmamis: gelen.tum_gelen_okunmamis ?? 0,
          erisilemiyor: gelen.mektup_erisilemiyor ?? false,
        });
        if (gelen.secili_mektup && !gelen.govde_html && !gelen.govde) {
          const secili = gelen.secili_mektup;
          const sorgu = new URLSearchParams({ hesap: secili.hesap, mektup_hesap: secili.hesap, mektup_klasor: secili.klasor, mektup: secili.uid });
          if (secili.gecerlilik) sorgu.set("gecerlilik", secili.gecerlilik);
          void fetch(`/kutu/govde?${sorgu}`, { signal: istek.signal })
            .then(cevap => { if (!cevap.ok) throw new Error(); return cevap.json() as Promise<Kutu>; })
            .then(mektup => { if (!istek.signal.aborted) setUzak(onceki => ({ ...onceki, govdeHtml: mektup.govde_html ?? "", ekler: mektup.ekler ?? [] })); })
            .catch(() => { if (!istek.signal.aborted) setDurum("İleti gövdesi yüklenemedi."); });
        }
      })
      .catch(() => { if (!istek.signal.aborted) setDurum("Posta kutusu yüklenemedi. Ana posta kutusunu açmayı deneyin."); })
      .finally(() => { if (!istek.signal.aborted) setYükleniyor(false); });
    return () => istek.abort();
  }, [listeSurumu]);

  const acikMektup = secilenMektup ?? (acik && !uzak.erisilemiyor ? mektuplar.find((satir) => satir.uid === acik) : undefined);
  const anaAdres = uzak.tumGelen ? tumGelenAdresi("/", acikMektup)
    : acikMektup ? hesapMektupAdresi(acikMektup)
    : uzak.hesap ? `/?${new URLSearchParams({ hesap: uzak.hesap, klasor: uzak.klasor })}` : "/";

  function yazmaAdresi(islem: string) {
    const sorgu = new URLSearchParams(anaAdres.split("?")[1]);
    sorgu.set("yaz", islem);
    return `/?${sorgu}`;
  }

  function hesapMektupAdresi(satir: Mektup): string {
    const sorgu = new URLSearchParams(window.location.search);
    sorgu.delete("gorunum");
    sorgu.set("hesap", satir.hesap);
    sorgu.set("klasor", uzak.klasor);
    sorgu.set("mektup_hesap", satir.hesap);
    sorgu.set("mektup_klasor", satir.klasor);
    sorgu.set("mektup", satir.uid);
    if (satir.gecerlilik) sorgu.set("gecerlilik", satir.gecerlilik);
    else sorgu.delete("gecerlilik");
    return `/?${sorgu}`;
  }

  function tumGelenAdresi(yol: string, satir?: Mektup): string {
    const sorgu = new URLSearchParams(window.location.search);
    for (const alan of ["hesap", "klasor", "mektup", "mektup_hesap", "mektup_klasor", "gecerlilik"]) sorgu.delete(alan);
    sorgu.set("gorunum", "tum-gelen");
    if (satir) {
      sorgu.set("mektup_hesap", satir.hesap);
      sorgu.set("mektup_klasor", satir.klasor);
      sorgu.set("mektup", satir.uid);
      if (satir.gecerlilik) sorgu.set("gecerlilik", satir.gecerlilik);
    }
    return `${yol}?${sorgu}`;
  }

  function sayfaAdresi(sayfa: number): string {
    const sorgu = new URLSearchParams(window.location.search);
    sorgu.set("sayfa", String(sayfa));
    return `/uygulama?${sorgu}`;
  }

  function kimlik() {
    if (!acikMektup?.gecerlilik || Number(acikMektup.gecerlilik) <= 0) return null;
    return {
      hesap: acikMektup.hesap,
      klasor: acikMektup.klasor,
      mektup: acikMektup.uid,
      gecerlilik: acikMektup.gecerlilik,
    };
  }

  async function ekle(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const veri = new FormData(event.currentTarget);
    const yanit = await gonder("/hesap", {
      adres, kullanici: veri.get("kullanici")?.toString() || adres,
      imap: veri.get("imap")?.toString() || "", imap_port: veri.get("imap_port")?.toString() || "993",
      smtp: veri.get("smtp")?.toString() || "", smtp_port: veri.get("smtp_port")?.toString() || "587",
      parola: veri.get("parola")?.toString() || "",
      imap_guvenlik: veri.get("imap_guvenlik")?.toString() || "tls",
      ...(saltAlim ? { salt_alim: "1" } : {
        smtp_guvenlik: veri.get("smtp_guvenlik")?.toString() || "starttls",
        smtp_kullanici: veri.get("smtp_kullanici")?.toString() || "",
        smtp_parola: veri.get("smtp_parola")?.toString() || "",
      }),
    }).catch(() => null);
    const sonuc = await yanit?.json().catch(() => null) as { sonuc?: string; ayar?: string | null; hata?: string } | null | undefined;
    if (!yanit?.ok || sonuc?.sonuc !== "hesap eklendi") {
      setHata(sonuc?.hata || "Posta sunucusuna bağlanılamadı.");
      return;
    }
    setHata("");
    setHesaplar((liste) => [...new Set([...liste, adres])]);
    setKlasorAyari(sonuc.ayar ?? "");
  }

  async function işaretle(bayrak: string) {
    const kaynak = kimlik();
    if (!kaynak) return;
    const once = okundu;
    if (bayrak === "okundu") setOkundu("true");
    const yanit = await gonder("/bayrak", { ...kaynak, bayrak }).catch(() => null);
    if (!yanit || (!yanit.ok && yanit.status !== 303)) {
      setOkundu(once);
      setDurum("İleti işareti güncellenemedi.");
    } else {
      setDurum("İleti işareti güncellendi.");
      if (uzak.tumGelen) setListeSurumu((surum) => surum + 1);
    }
  }

  function silmeIstegi(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const kaynak = kimlik();
    const cop = acikMektup?.cop;
    if (!kaynak || cop === null) return;
    if (cop !== kaynak.klasor) {
      void sil(kaynak, cop);
      return;
    }
    const pencere = silmeOnayi.current;
    if (!pencere || pencere.open) return;
    bekleyenSilme.current = () => { void sil(kaynak, cop); };
    pencere.showModal();
  }

  function silmeOnayiniBitir(uygula: boolean) {
    const islem = bekleyenSilme.current;
    bekleyenSilme.current = null;
    silmeOnayi.current?.close();
    if (uygula) islem?.();
  }

  async function sil(kaynak: NonNullable<ReturnType<typeof kimlik>>, cop?: string) {
    const kalici = cop === kaynak.klasor;
    const yanit = await gonder("/mektup-sil", { ...kaynak, kalici: kalici ? "1" : "0", ...(cop ? { cop } : {}) }).catch(() => null);
    const basarili = yanit?.ok || yanit?.status === 303;
    setDurum(basarili ? "Silme işlemi alındı." : "İleti silinemedi.");
    if (basarili) setListeSurumu((surum) => surum + 1);
  }

  async function tasi(hedef: string) {
    const kaynak = kimlik();
    if (!kaynak) return;
    const yanit = await gonder("/tasi", { ...kaynak, hedef, hedef_turu: "yerel" }).catch(() => null);
    const basarili = yanit?.ok || yanit?.status === 303;
    setDurum(basarili ? "Taşıma işlemi alındı." : "İleti taşınamadı.");
    if (basarili) setListeSurumu((surum) => surum + 1);
  }

  return (
    <>
    <header className="paket-ust">
      <a href="/" aria-label="PluriMail"><img src="/logo.png" alt="PluriMail" /></a>
      <h1>Hızlı posta görünümü</h1>
      {gosterilenHesaplar.length > 0 && <a className="dugme" href={yazmaAdresi("yeni")}>Yeni ileti</a>}
      <a className="dugme" href={anaAdres}>Ana posta kutusuna geç</a>
    </header>
    <p className="paket-durum" role="status">{durum || (yükleniyor ? "Posta kutusu yükleniyor…" : "")}</p>
    {klasorAyari && <p className="paket-durum">Hesap eklendi. <a href={klasorAyari}>Klasörleri eşleştir</a></p>}
    <main className="ekran">
      <nav aria-label="Hesaplar ve klasörler">
        <h2>Hesaplar</h2>
        <ul>
          {gosterilenHesaplar.map((hesap) => <li key={hesap}><a href={`/?hesap=${encodeURIComponent(hesap)}`} aria-current={hesap === uzak.hesap ? "true" : undefined}>{hesap}</a></li>)}
        </ul>
        <h2>Klasörler</h2>
        <ul className="folders">
          {(gosterilenHesaplar.length > 1 || uzak.tumGelen) && <li><a href="/uygulama?gorunum=tum-gelen" aria-current={uzak.tumGelen ? "true" : undefined}>Tüm Gelen Kutuları{uzak.okunmamis > 0 && <b aria-label={`${uzak.okunmamis} okunmamış`}> {uzak.okunmamis}</b>}</a></li>}
          {gosterilenKlasorler.map((klasor) => <li key={klasor.ad}><a href={`/?hesap=${encodeURIComponent(uzak.hesap || gosterilenHesaplar[0] || "")}&klasor=${encodeURIComponent(klasor.ad)}`}>{klasor.ad}</a></li>)}
        </ul>
        <form className="paket-hesap" onSubmit={(event) => void ekle(event)}>
          <label>E-posta adresi<input type="email" value={adres} onChange={(event) => setAdres(event.target.value)} required /></label>
          <a className="dugme" href={`/hesap-ekle?adres=${encodeURIComponent(adres)}`}>Sunucuları bul veya sağlayıcıyla bağlan</a>
          <details>
            <summary>Sunucu bilgileri</summary>
            <label>Kullanıcı adı<input name="kullanici" /></label>
            <label>IMAP sunucusu<input name="imap" /></label>
            <label>IMAP bağlantı noktası<input name="imap_port" inputMode="numeric" defaultValue="993" /></label>
              <label>IMAP bağlantı güvenliği<select name="imap_guvenlik" defaultValue="tls">
                <option value="tls">TLS</option><option value="starttls">STARTTLS</option><option value="plain">Şifreleme yok</option>
              </select></label>
              <label><input type="checkbox" checked={saltAlim} onChange={(event) => setSaltAlim(event.target.checked)} />Yalnızca posta al</label>
              <fieldset hidden={saltAlim} disabled={saltAlim}>
                <legend>Giden posta</legend>
                <label>SMTP sunucusu<input name="smtp" /></label>
                <label>SMTP bağlantı noktası<input name="smtp_port" inputMode="numeric" defaultValue="587" /></label>
                <label>SMTP bağlantı güvenliği<select name="smtp_guvenlik" defaultValue="starttls">
                  <option value="tls">TLS</option><option value="starttls">STARTTLS</option><option value="plain">Şifreleme yok</option>
                </select></label>
                <label>Ayrı SMTP kullanıcı adı<input name="smtp_kullanici" placeholder="IMAP kullanıcı adını kullan" /></label>
                <label>Ayrı SMTP parolası<input type="password" name="smtp_parola" autoComplete="new-password" placeholder="IMAP parolasını kullan" /></label>
              </fieldset>
          </details>
          <label>Posta parolası<input name="parola" type="password" autoComplete="new-password" /></label>
          <button className="dugme" type="submit">Hesabı bağla</button>
          {hata ? <p role="alert">{hata}</p> : null}
        </form>
      </nav>
      <section className="paket-liste" aria-labelledby="paket-liste-başlık">
      <h2 id="paket-liste-başlık">{uzak.tumGelen ? "Tüm Gelen Kutuları" : "İletiler"}</h2>
      <ul aria-label="İleti listesi" aria-busy={yükleniyor}>
        {gosterilenMektuplar.map((satir) => (
          <li key={JSON.stringify([satir.hesap, satir.klasor, satir.gecerlilik, satir.uid])}>
            <a href={uzak.tumGelen ? tumGelenAdresi("/uygulama", satir) : hesapMektupAdresi(satir)}
              aria-current={acikMektup && satir.hesap === acikMektup.hesap && satir.klasor === acikMektup.klasor
                && satir.gecerlilik === acikMektup.gecerlilik && satir.uid === acikMektup.uid ? "true" : undefined}>
              <span className="from">{satir.yildiz ? "★ " : ""}{satir.kimden}</span>
              <span className="when">{satir.tarih}</span>
              <span className="subject">{satir.konu}</span>
              {uzak.tumGelen && <span className="paket-satir-hesap">{satir.hesap}</span>}
            </a>
          </li>
        ))}
        {!yükleniyor && gosterilenMektuplar.length === 0 ? <li className="empty">E-posta yok.</li> : null}
      </ul>
      {sayfalama.toplam > 1 && <nav aria-label="Posta listesi sayfaları">
        {sayfalama.sayfa > 1 && <a href={sayfaAdresi(sayfalama.sayfa - 1)}>Önceki</a>}
        <span aria-current="page">{sayfalama.sayfa} / {sayfalama.toplam}</span>
        {sayfalama.sayfa < sayfalama.toplam && <a href={sayfaAdresi(sayfalama.sayfa + 1)}>Sonraki</a>}
      </nav>}
      </section>
      <article aria-label="İleti içeriği">
        {uzak.erisilemiyor ? <p className="empty">Bu ileti artık erişilebilir değil.</p>
          : !mektup && !uzak.govde && gosterilenMektuplar.length === 0 ? <p className="empty">Henüz bir ileti seçilmedi.</p> : null}
        {acikMektup || acik ? (
          <>
            <header className="paket-konu">
              <h2>{acikMektup?.konu || "İleti"}</h2>
              {acikMektup && <p className="paket-meta">{acikMektup.kimden} · {acikMektup.tarih}</p>}
              {uzak.ekler.length > 0 && <section className="paket-ekler" aria-label="Ekler">
                <strong>Ekler ({uzak.ekler.length})</strong>
                <ul>{uzak.ekler.map(ek => <li key={ek.id}><a href={ek.url} download={ek.ad}>{ek.ad}<span>İndir</span></a></li>)}</ul>
              </section>}
            </header>
            <div className="paket-araclari">
            <form method="post" action="/bayrak" onSubmit={(event) => event.preventDefault()}>
              <button name="bayrak" value="okundu" type="button" aria-pressed={okundu === "true" || acikMektup?.okundu === true} onClick={() => void işaretle("okundu")}>Okundu</button>
              <button name="bayrak" value="yildiz" type="button" onClick={() => void işaretle("yildiz")}>Yıldız</button>
            </form>
            <form method="post" action="/mektup-sil" onSubmit={silmeIstegi}><button disabled={acikMektup?.cop === null}>{acikMektup?.cop && acikMektup.cop === acikMektup.klasor ? "Kalıcı sil" : "Sil"}</button></form>
            <form method="post" action="/tasi" onSubmit={(event) => { event.preventDefault(); void tasi(new FormData(event.currentTarget).get("hedef")?.toString() ?? ""); }}>
              <select name="hedef" aria-label="Taşıma hedefi" required disabled={!uzak.hedefler.length}>
                <option value="">Klasör seçin</option>
                {uzak.hedefler.map((hedef) => <option key={hedef} value={hedef}>{hedef}</option>)}
              </select><button disabled={!uzak.hedefler.length}>Taşı</button>
            </form>
            {acikMektup?.gecerlilik && (uzak.govde || uzak.govdeHtml) &&
              <a className="dugme" download={acikMektup.uid + ".html"} href={"/disa?" + new URLSearchParams({
                hesap: acikMektup.hesap, klasor: acikMektup.klasor, mektup: acikMektup.uid, gecerlilik: acikMektup.gecerlilik,
              })}>Dışa aktar</a>}
            {acikMektup?.taslak
              ? <a className="dugme" href={yazmaAdresi("taslak")}>Taslağı düzenle</a>
              : acikMektup && <>
                <a className="dugme" href={yazmaAdresi("yanit")}>Yanıtla</a>
                <a className="dugme" href={yazmaAdresi("tum")}>Tümünü yanıtla</a>
                <a className="dugme" href={yazmaAdresi("ilet")}>İlet</a>
              </>}
            </div>
          </>
        ) : null}
        {mektup ? <div className="mektup duz">{mektup}</div>
          : uzak.govdeHtml ? <div className="mektup" dangerouslySetInnerHTML={{ __html: uzak.govdeHtml }} />
          : uzak.govde ? <div className="mektup duz">{uzak.govde}</div> : null}
      </article>
    </main>
    <dialog className="paket-onayi" ref={silmeOnayi} aria-labelledby="paket-silme-basligi" aria-describedby="paket-silme-metni"
      onCancel={(event) => { event.preventDefault(); silmeOnayiniBitir(false); }}>
      <h2 id="paket-silme-basligi">İletiyi kalıcı sil</h2>
      <p id="paket-silme-metni">Bu ileti kalıcı olarak silinecek.</p>
      <div className="paket-onay-araclari">
        <button className="dugme" type="button" value="vazgec" autoFocus onClick={() => silmeOnayiniBitir(false)}>Vazgeç</button>
        <button className="dugme tehlike" type="button" value="uygula" onClick={() => silmeOnayiniBitir(true)}>Kalıcı sil</button>
      </div>
    </dialog>
    </>
  );
}
