// Bu dosyaya uygulanan AGPL-3.0 ek koşulları depo kökündeki NOTICE.md dosyasındadır.

import { useEffect, useRef, useState, type FormEvent } from "react";
import type { MailboxLocale } from "./localization";

type Message = {
  hesap: string; klasor: string; uid: string; gecerlilik?: string; kimden: string; konu: string;
  tarih: string; tarih_iso?: string | null; tarih_gosterim?: string | null;
  yildiz?: boolean; okundu?: boolean; cop?: string | null; taslak?: boolean;
};
type Attachment = { id: string; ad: string; url: string };
type BodyState = "content" | "too_large" | "unreadable" | null;
type Body = { govde_html?: string; ekler?: Attachment[]; govde_durumu?: BodyState };

type FolderLabel = { id?: string; ad: string; etiket?: string };
type Folder = FolderLabel & { rol: string | null; bagli?: boolean };
type MailboxData = Body & {
  hesaplar?: { adres: string }[];
  klasorler?: Folder[];
  tasi_hedefleri?: string[];
  tasi_hedef_secenekleri?: FolderLabel[];
  mektuplar?: Message[];
  govde?: string;
  govde_tekrar?: string;
  govde_yukleme_hatasi?: string;
  secili_mektup?: Message;
  sayfa?: number;
  sayfa_sayisi?: number;
  gorunum?: string;
  secili_hesap?: string;
  secili_klasor?: string;
  secili_klasor_id?: string;
  secili_klasor_etiket?: string;
  tum_gelen_etiket?: string;
  tum_gelen_okunmamis?: number;
  mektup_erisilemiyor?: boolean;
};

type MailboxProps = {
  locale?: MailboxLocale;
  messageText?: string;
  accounts?: string[];
  folders?: Folder[];
  messages?: Message[];
  openUid?: string;
};

async function send(path: string, fields: Record<string, string>): Promise<Response> {
  const body = new URLSearchParams(fields);
  return fetch(path, { method: "POST", headers: { "content-type": "application/x-www-form-urlencoded", Accept: "application/json" }, body });
}

function MessageDate({ message }: { message: Message }) {
  const date = message.tarih_gosterim === undefined ? message.tarih : message.tarih_gosterim;
  const time = message.tarih_iso?.replace(/(\.\d{3})\d+Z$/, "$1Z");
  return time && date ? <time dateTime={time}>{date}</time> : date;
}

async function fetchBody(locale: MailboxLocale, message: Message, signal: AbortSignal, retry = false): Promise<Body> {
  const params = new URLSearchParams({ hesap: message.hesap, mektup_hesap: message.hesap, mektup_klasor: message.klasor, mektup: message.uid });
  if (message.gecerlilik) params.set("gecerlilik", message.gecerlilik);
  if (retry) params.set("tekrar", "1");
  const response = await fetch(`/kutu/govde?${params}`, { signal });
  if (signal.aborted || !locale.matches(response) || !response.ok) throw new Error();
  return response.json();
}

export function Mailbox({ locale = globalThis.plurimailLocale!, messageText, accounts: initialAccounts = [], folders = [], messages = [], openUid }: MailboxProps) {
  const { t } = locale;
  const [address, setAddress] = useState("");
  const [accounts, setAccounts] = useState<string[]>(initialAccounts);
  const [remote, setRemote] = useState({ accounts: [] as string[], folders: [] as Folder[], targets: [] as FolderLabel[], messages: [] as Message[],
    body: "", bodyHtml: "", attachments: [] as Attachment[], allInboxes: false, account: "", folderId: "", folder: "", folderLabel: "",
    allInboxesLabel: t("web-default-all-inboxes"), unread: 0, inaccessible: false,
    bodyState: undefined as BodyState | undefined, bodyRetry: "", bodyLoadError: "" });
  const visibleAccounts = [...new Set([...remote.accounts, ...accounts])];
  const visibleFolders = folders.length > 0 ? folders : remote.folders;
  const visibleMessages = messages.length > 0 ? messages : remote.messages;
  const [error, setError] = useState("");
  const [receiveOnly, setReceiveOnly] = useState(false);
  const [folderSettings, setFolderSettings] = useState("");
  const [read, setRead] = useState<boolean>();
  const [starred, setStarred] = useState<boolean>();
  const [status, setStatus] = useState("");
  const [languageWarning, setLanguageWarning] = useState("");
  const [isLoading, setIsLoading] = useState(true);
  const [pagination, setPagination] = useState({ page: 1, total: 0 });
  const [selectedMessage, setSelectedMessage] = useState<Message>();
  const [listVersion, setListVersion] = useState(0);
  const [isBodyLoading, setIsBodyLoading] = useState(false);
  const mailboxRequest = useRef<AbortController>(null);
  const deleteDialog = useRef<HTMLDialogElement>(null);
  const pendingDelete = useRef<(() => void) | null>(null);
  const accountFormChanged = useRef(false);
  const folderSettingsPending = useRef(false);
  const operationCount = useRef(0);

  useEffect(() => locale.watch(() => location.reload(),
    () => accountFormChanged.current || folderSettingsPending.current || operationCount.current > 0 || Boolean(deleteDialog.current?.open),
    setLanguageWarning), [locale]);

  async function submitAction(
    path: string, fields: Record<string, string>,
    complete: (response: Response | null, sameLocale: boolean) => void | Promise<void>,
  ) {
    operationCount.current++;
    try {
      const response = await send(path, fields).catch(() => null);
      await complete(response, Boolean(response && locale.matches(response)));
    } finally {
      operationCount.current--;
      locale.check();
    }
  }

  useEffect(() => {
    const request = new AbortController();
    mailboxRequest.current = request;
    setIsBodyLoading(false);
    const params = new URLSearchParams(window.location.search);
    if (!params.get("mektup")) params.delete("mektup");
    fetch(`/kutu?${params}`, { signal: request.signal })
      .then((response) => {
        if (request.signal.aborted) return null;
        if (response.status === 401) { location.assign("/"); return null; }
        return locale.matches(response) && response.ok ? response.json() : null;
      })
      .then((data: MailboxData | null) => {
        if (!data) throw new Error();
        if (request.signal.aborted || locale.outdated) return;
        setPagination({ page: data.sayfa ?? 1, total: data.sayfa_sayisi ?? 0 });
        setSelectedMessage(data.secili_mektup ?? undefined);
        setRemote({
          accounts: (data.hesaplar ?? []).map((row) => row.adres),
          folders: data.klasorler ?? [],
          targets: data.tasi_hedef_secenekleri ?? (data.tasi_hedefleri ?? []).map((name) => ({ ad: name })),
          messages: data.mektuplar ?? [],
          body: data.govde ?? "",
          bodyHtml: data.govde_html ?? "",
          attachments: data.ekler ?? [],
          allInboxes: data.gorunum === "tum-gelen",
          account: data.secili_hesap ?? "",
          folderId: data.secili_klasor_id ?? visibleFolders.find(folder => folder.rol === "inbox")?.id ?? "",
          folder: data.secili_klasor ?? visibleFolders.find(folder => folder.rol === "inbox")?.ad ?? "",
          folderLabel: data.secili_klasor_etiket ?? "",
          allInboxesLabel: data.tum_gelen_etiket ?? t("web-default-all-inboxes"),
          unread: data.tum_gelen_okunmamis ?? 0,
          inaccessible: data.mektup_erisilemiyor ?? false,
          bodyState: data.govde_durumu,
          bodyRetry: data.govde_tekrar ?? "",
          bodyLoadError: data.govde_yukleme_hatasi ?? t("web-load-body-failed"),
        });
        if (data.secili_mektup && !data.govde_html && !data.govde) {
          setIsBodyLoading(true);
          void loadBody(data.secili_mektup, request.signal, false, data.govde_yukleme_hatasi ?? t("web-load-body-failed"));
        }
      })
      .catch(() => { if (!request.signal.aborted && !locale.outdated) setStatus(t("web-load-mailbox-failed")); })
      .finally(() => { if (!request.signal.aborted) setIsLoading(false); });
    return () => request.abort();
  }, [listVersion]);

  const openMessage = selectedMessage ?? (openUid && !remote.inaccessible ? messages.find((row) => row.uid === openUid) : undefined);
  const isRead = read ?? Boolean(openMessage?.okundu);
  const isStarred = starred ?? Boolean(openMessage?.yildiz);
  const query = new URLSearchParams(location.search).get("ara") ?? "";
  const bodyWarning = remote.bodyState === "too_large" || remote.bodyState === "unreadable";
  const homeUrl = remote.allInboxes ? allInboxesUrl("/", openMessage)
    : openMessage ? messageUrl(openMessage)
    : remote.account ? `/?${new URLSearchParams({
      hesap: remote.account,
      ...(remote.folderId ? { folder_id: remote.folderId } : { klasor: remote.folder }),
    })}` : "/";

  async function loadBody(message: Message, signal: AbortSignal, retry: boolean, errorText: string) {
    try {
      const body = await fetchBody(locale, message, signal, retry);
      if (signal.aborted || locale.outdated) return;
      setRemote(previous => ({ ...previous, body: "", bodyHtml: body.govde_html ?? "",
        attachments: body.ekler ?? [], bodyState: body.govde_durumu }));
    } catch {
      if (!signal.aborted && !locale.outdated) setStatus(errorText);
    } finally {
      if (!signal.aborted) setIsBodyLoading(false);
    }
  }

  function retryBody() {
    if (!openMessage || !mailboxRequest.current || isBodyLoading) return;
    setIsBodyLoading(true);
    setStatus("");
    void loadBody(openMessage, mailboxRequest.current.signal, true, remote.bodyLoadError);
  }

  function composeUrl(action: string) {
    const params = new URLSearchParams(homeUrl.split("?")[1]);
    params.set("yaz", action);
    return `/?${params}`;
  }

  function messageUrl(row: Message): string {
    const params = new URLSearchParams(window.location.search);
    params.delete("gorunum");
    params.set("hesap", row.hesap);
    if (remote.folderId) {
      params.delete("klasor");
      params.delete("klasor_id");
      params.set("folder_id", remote.folderId);
    } else {
      params.delete("folder_id");
      params.delete("klasor_id");
      if (remote.folder) params.set("klasor", remote.folder);
      else params.delete("klasor");
    }
    params.set("mektup_hesap", row.hesap);
    params.set("mektup_klasor", row.klasor);
    params.set("mektup", row.uid);
    if (row.gecerlilik) params.set("gecerlilik", row.gecerlilik);
    else params.delete("gecerlilik");
    return `/?${params}`;
  }

  function allInboxesUrl(path: string, row?: Message): string {
    const params = new URLSearchParams(window.location.search);
    for (const field of ["hesap", "klasor", "folder_id", "klasor_id", "mektup", "mektup_hesap", "mektup_klasor", "gecerlilik"]) params.delete(field);
    params.set("gorunum", "tum-gelen");
    if (row) {
      params.set("mektup_hesap", row.hesap);
      params.set("mektup_klasor", row.klasor);
      params.set("mektup", row.uid);
      if (row.gecerlilik) params.set("gecerlilik", row.gecerlilik);
    }
    return `${path}?${params}`;
  }

  function folderUrl(folder: FolderLabel): string {
    const params = new URLSearchParams({ hesap: remote.account || visibleAccounts[0] || "" });
    if (folder.id) params.set("folder_id", folder.id);
    else params.set("klasor", folder.ad);
    return `/?${params}`;
  }

  function pageUrl(page: number): string {
    const params = new URLSearchParams(window.location.search);
    params.set("sayfa", String(page));
    return `/uygulama?${params}`;
  }

  function search(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const value = String(new FormData(event.currentTarget).get("ara") ?? "").trim();
    const params = new URLSearchParams(location.search);
    if (remote.folderId) {
      params.delete("klasor");
      params.delete("klasor_id");
      params.set("folder_id", remote.folderId);
    }
    for (const field of ["mektup", "mektup_hesap", "mektup_klasor", "gecerlilik", "sayfa"]) params.delete(field);
    if (value) params.set("ara", value);
    else params.delete("ara");
    location.assign("/uygulama?" + params);
  }

  function identity() {
    if (!openMessage?.gecerlilik || Number(openMessage.gecerlilik) <= 0) return null;
    return {
      hesap: openMessage.hesap,
      klasor: openMessage.klasor,
      mektup: openMessage.uid,
      gecerlilik: openMessage.gecerlilik,
    };
  }

  async function addAccount(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (operationCount.current > 0) return;
    const formData = new FormData(event.currentTarget);
    await submitAction("/hesap", {
      adres: address, kullanici: formData.get("kullanici")?.toString() || address,
      imap: formData.get("imap")?.toString() || "", imap_port: formData.get("imap_port")?.toString() || "993",
      smtp: formData.get("smtp")?.toString() || "", smtp_port: formData.get("smtp_port")?.toString() || "587",
      parola: formData.get("parola")?.toString() || "",
      imap_guvenlik: formData.get("imap_guvenlik")?.toString() || "tls",
      ...(receiveOnly ? { salt_alim: "1" } : {
        smtp_guvenlik: formData.get("smtp_guvenlik")?.toString() || "starttls",
        smtp_kullanici: formData.get("smtp_kullanici")?.toString() || "",
        smtp_parola: formData.get("smtp_parola")?.toString() || "",
      }),
    }, async (response, sameLocale) => {
      const result = await response?.json().catch(() => null) as { sonuc?: string; ayar?: string | null; hata?: string } | null | undefined;
      if (!response?.ok || result?.sonuc !== "hesap eklendi") {
        setError((sameLocale && result?.hata) || t("web-connection-failed"));
        return;
      }
      setError("");
      accountFormChanged.current = false;
      folderSettingsPending.current = Boolean(result.ayar);
      setAccounts((list) => [...new Set([...list, address])]);
      setFolderSettings(result.ayar ?? "");
    });
  }

  async function toggleFlag(flag: string) {
    const source = identity();
    if (!source || operationCount.current > 0) return;
    const readAction = flag === "okundu" || flag === "okunmadi";
    const previous = readAction ? read : starred;
    const update = readAction ? setRead : setStarred;
    update(flag === "okundu" || flag === "yildiz");
    await submitAction("/bayrak", { ...source, bayrak: flag }, (response) => {
      if (!response || (!response.ok && response.status !== 303)) {
        update(previous);
        setStatus(t(response?.status === 409 ? "web-scope-retry" : "web-flag-failed"));
      } else {
        setStatus(t("web-flag-updated"));
        if (remote.allInboxes) setListVersion((version) => version + 1);
      }
    });
  }

  function requestDelete(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const source = identity();
    const trash = openMessage?.cop;
    if (!source || trash === null || operationCount.current > 0) return;
    if (trash !== source.klasor) {
      void deleteMessage(source, trash);
      return;
    }
    const dialog = deleteDialog.current;
    if (!dialog || dialog.open) return;
    pendingDelete.current = () => { void deleteMessage(source, trash); };
    dialog.showModal();
  }

  function finishDeleteConfirm(confirm: boolean) {
    const action = pendingDelete.current;
    pendingDelete.current = null;
    deleteDialog.current?.close();
    if (confirm) action?.();
    locale.check();
  }

  async function deleteMessage(source: NonNullable<ReturnType<typeof identity>>, trash?: string) {
    const permanent = trash === source.klasor;
    await submitAction("/mektup-sil", { ...source, kalici: permanent ? "1" : "0", ...(trash ? { cop: trash } : {}) }, (response) => {
      const ok = response?.ok || response?.status === 303;
      setStatus(ok ? t("web-delete-accepted") : t("web-delete-failed"));
      if (ok) setListVersion((version) => version + 1);
    });
  }

  async function moveMessage(target: string) {
    const source = identity();
    if (!source || operationCount.current > 0) return;
    const choice = remote.targets.find(item => (item.id ?? item.ad) === target);
    const targetFields: Record<string, string> = choice?.id ? { target_id: choice.id } : { hedef: target };
    await submitAction("/tasi", { ...source, ...targetFields, hedef_turu: "yerel" }, (response) => {
      const ok = response?.ok || response?.status === 303;
      setStatus(t(response?.status === 202 ? "web-move-awaiting-server" : ok ? "web-move-accepted" : "web-move-failed"));
      if (ok) setListVersion((version) => version + 1);
    });
  }

  return (
    <>
    <header className="mail-header">
      <a href="/" aria-label="PluriMail"><img src="/logo.png" alt="PluriMail" /></a>
      <h1>{t("web-quick-view")}</h1>
      {visibleAccounts.length > 0 && <a className="button" href={composeUrl("yeni")}>{t("web-new-message")}</a>}
      <a className="button" href={homeUrl}>{t("web-switch-to-mailbox")}</a>
    </header>
    <p className="mail-status" role="status">{languageWarning || status || (isLoading ? t("web-loading-mailbox") : "")}</p>
    {folderSettings && <p className="mail-status">{t("web-account-added")}{" "}<a href={folderSettings}>{t("web-map-folders")}</a></p>}
    <main className="screen">
      <nav aria-label={t("web-account-and-folders")}>
        <h2>{t("web-accounts")}</h2>
        <ul>
          {visibleAccounts.map((account) => <li key={account}><a href={`/?hesap=${encodeURIComponent(account)}`} aria-current={account === remote.account ? "true" : undefined}><bdi>{account}</bdi></a></li>)}
        </ul>
        <h2>{t("web-folders")}</h2>
        <ul className="folders">
          {(visibleAccounts.length > 1 || remote.allInboxes) && <li><a href="/uygulama?gorunum=tum-gelen" aria-current={remote.allInboxes ? "true" : undefined}>{remote.allInboxesLabel}{remote.unread > 0 && <b aria-label={t("web-unread-count", { count: remote.unread })}> {locale.number(remote.unread)}</b>}</a></li>}
          {visibleFolders.map((folder) => <li key={folder.id ?? folder.ad}><a href={folderUrl(folder)}><bdi>{folder.etiket ?? folder.ad}</bdi></a></li>)}
        </ul>
        <form className="mail-account" onChange={() => { accountFormChanged.current = true; }} onSubmit={(event) => void addAccount(event)}>
          <label>{t("web-email-address")}<input type="email" value={address} onChange={(event) => setAddress(event.target.value)} required /></label>
          <a className="button" href={`/hesap-ekle?adres=${encodeURIComponent(address)}`}>{t("web-discover-provider")}</a>
          <details>
            <summary>{t("web-server-information")}</summary>
            <label>{t("web-username")}<input name="kullanici" /></label>
            <label>{t("web-imap-server")}<input name="imap" /></label>
            <label>{t("web-imap-port")}<input name="imap_port" inputMode="numeric" defaultValue="993" /></label>
              <label>{t("web-imap-security")}<select name="imap_guvenlik" defaultValue="tls">
                <option value="tls">TLS</option><option value="starttls">STARTTLS</option><option value="plain">{t("web-no-encryption")}</option>
              </select></label>
              <label><input type="checkbox" checked={receiveOnly} onChange={(event) => setReceiveOnly(event.target.checked)} />{t("web-receive-only")}</label>
              <fieldset hidden={receiveOnly} disabled={receiveOnly}>
                <legend>{t("web-outgoing-mail")}</legend>
                <label>{t("web-smtp-server")}<input name="smtp" /></label>
                <label>{t("web-smtp-port")}<input name="smtp_port" inputMode="numeric" defaultValue="587" /></label>
                <label>{t("web-smtp-security")}<select name="smtp_guvenlik" defaultValue="starttls">
                  <option value="tls">TLS</option><option value="starttls">STARTTLS</option><option value="plain">{t("web-no-encryption")}</option>
                </select></label>
                <label>{t("web-smtp-user")}<input name="smtp_kullanici" placeholder={t("web-use-imap-user")} /></label>
                <label>{t("web-smtp-password")}<input type="password" name="smtp_parola" autoComplete="new-password" placeholder={t("web-use-imap-password")} /></label>
              </fieldset>
          </details>
          <label>{t("web-mail-password")}<input name="parola" type="password" autoComplete="new-password" /></label>
          <button className="button" type="submit">{t("web-connect-account")}</button>
          {error ? <p role="alert">{error}</p> : null}
        </form>
      </nav>
      <section className="mail-list" aria-labelledby="mail-list-heading">
      <h2 id="mail-list-heading">{query ? t("web-search-results") : remote.folderLabel || (remote.allInboxes ? remote.allInboxesLabel : t("web-messages"))}</h2>
      <form className="mail-search" onSubmit={search} role="search">
        <input type="search" name="ara" dir="auto" defaultValue={query} aria-label={t(remote.allInboxes ? "web-search-all" : "web-search-account")} />
        <button>{t("web-search-submit")}</button>
      </form>
      <ul aria-label={t("web-message-list")} aria-busy={isLoading}>
        {visibleMessages.map((row) => (
          <li key={JSON.stringify([row.hesap, row.klasor, row.gecerlilik, row.uid])}>
            <a href={remote.allInboxes ? allInboxesUrl("/uygulama", row) : messageUrl(row)}
              aria-current={openMessage && row.hesap === openMessage.hesap && row.klasor === openMessage.klasor
                && row.gecerlilik === openMessage.gecerlilik && row.uid === openMessage.uid ? "true" : undefined}>
              <span className="from" dir="auto">{row.yildiz ? "★ " : ""}{row.kimden}</span>
              <span className="when"><MessageDate message={row} /></span>
              <span className="subject" dir="auto">{row.konu.trim() ? row.konu : t("web-no-subject")}</span>
              {remote.allInboxes && <bdi className="mail-row-account">{row.hesap}</bdi>}
            </a>
          </li>
        ))}
        {!isLoading && visibleMessages.length === 0 ? <li className="empty">{t(query ? "web-no-search-results" : "web-no-messages")}</li> : null}
      </ul>
      {pagination.total > 1 && <nav aria-label={t("web-list-pages")}>
        {pagination.page > 1 && <a href={pageUrl(pagination.page - 1)}>{t("web-previous")}</a>}
        <span aria-current="page">{locale.number(pagination.page)} / {locale.number(pagination.total)}</span>
        {pagination.page < pagination.total && <a href={pageUrl(pagination.page + 1)}>{t("web-next")}</a>}
      </nav>}
      </section>
      <article data-message-content aria-label={t("web-reading")}>
        {remote.inaccessible ? <p className="empty">{t("web-inaccessible-message")}</p>
          : !messageText && !remote.body && visibleMessages.length === 0 ? <p className="empty">{t("web-no-selection")}</p> : null}
        {openMessage || openUid ? (
          <>
            <header className="mail-subject">
              <h2 dir="auto">{openMessage?.konu.trim() ? openMessage.konu : t("web-no-subject")}</h2>
              {openMessage && <p className="mail-meta"><bdi>{openMessage.kimden}</bdi> · <MessageDate message={openMessage} /></p>}
              {remote.attachments.length > 0 && <section className="mail-attachments" aria-label={t("web-attachments")}>
                <strong>{t("web-attachment-count", { count: remote.attachments.length })}</strong>
                <ul>{remote.attachments.map(attachment => <li key={attachment.id}><a href={attachment.url} download><bdi>{attachment.ad}</bdi><span>{t("web-download")}</span></a></li>)}</ul>
              </section>}
            </header>
            <div className="mail-actions">
            <form method="post" action="/bayrak" onSubmit={(event) => event.preventDefault()}>
              <button name="bayrak" value={isRead ? "okunmadi" : "okundu"} type="button" aria-pressed={isRead}
                onClick={() => void toggleFlag(isRead ? "okunmadi" : "okundu")}>{t(isRead ? "web-mark-unread" : "web-mark-read")}</button>
              <button name="bayrak" value={isStarred ? "yildiz-kaldir" : "yildiz"} type="button" aria-pressed={isStarred}
                onClick={() => void toggleFlag(isStarred ? "yildiz-kaldir" : "yildiz")}>{t(isStarred ? "web-unstar" : "web-star")}</button>
            </form>
            <form method="post" action="/mektup-sil" onSubmit={requestDelete}><button disabled={openMessage?.cop === null}>{openMessage?.cop && openMessage.cop === openMessage.klasor ? t("web-delete-permanently") : t("web-delete")}</button></form>
            <form method="post" action="/tasi" onSubmit={(event) => { event.preventDefault(); void moveMessage(new FormData(event.currentTarget).get("hedef")?.toString() ?? ""); }}>
              <select name="hedef" aria-label={t("web-move-destination")} required disabled={!remote.targets.length}>
                <option value="">{t("web-select-folder")}</option>
                {remote.targets.map((target) => <option key={target.id ?? target.ad} value={target.id ?? target.ad}>{target.etiket ?? target.ad}</option>)}
              </select><button disabled={!remote.targets.length}>{t("web-move")}</button>
            </form>
            {openMessage?.gecerlilik && (remote.bodyState === undefined || remote.bodyState === "content") && (remote.body || remote.bodyHtml) &&
              <a className="button" download={openMessage.uid + ".html"} href={"/disa?" + new URLSearchParams({
                hesap: openMessage.hesap, klasor: openMessage.klasor, mektup: openMessage.uid, gecerlilik: openMessage.gecerlilik,
              })}>{t("web-export")}</a>}
            {openMessage?.taslak
              ? <a className="button" href={composeUrl("taslak")}>{t("web-edit-draft")}</a>
              : openMessage && !bodyWarning && <>
                <a className="button" href={composeUrl("yanit")}>{t("web-reply")}</a>
                <a className="button" href={composeUrl("tum")}>{t("web-reply-all")}</a>
                <a className="button" href={composeUrl("ilet")}>{t("web-forward")}</a>
              </>}
            </div>
          </>
        ) : null}
        {messageText ? <div className="message plain" dir="auto">{messageText}</div>
          : remote.bodyHtml ? <div className="message" dir="auto" dangerouslySetInnerHTML={{ __html: remote.bodyHtml }} />
          : remote.body ? <div className="message plain" dir="auto">{remote.body}</div> : null}
        {openMessage?.gecerlilik && Number(openMessage.gecerlilik) > 0
          && (bodyWarning || remote.bodyState === null) && remote.bodyRetry
          && <button className="button" type="button" disabled={isBodyLoading} onClick={retryBody}>{remote.bodyRetry}</button>}
      </article>
    </main>
    <dialog className="mail-confirm" ref={deleteDialog} aria-labelledby="mail-delete-heading" aria-describedby="mail-delete-text"
      onCancel={(event) => { event.preventDefault(); finishDeleteConfirm(false); }}>
      <h2 id="mail-delete-heading">{t("web-delete-message")}</h2>
      <p id="mail-delete-text">{t("web-delete-message-confirm")}</p>
      {languageWarning && <p role="status">{languageWarning}</p>}
      <div className="mail-confirm-actions">
        <button className="button" type="button" value="vazgec" autoFocus onClick={() => finishDeleteConfirm(false)}>{t("web-cancel")}</button>
        <button className="button danger" type="button" value="confirm" onClick={() => finishDeleteConfirm(true)}>{t("web-delete-permanently")}</button>
      </div>
    </dialog>
    </>
  );
}
