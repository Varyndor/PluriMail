// Bu dosyaya uygulanan AGPL-3.0 ek koşulları depo kökündeki NOTICE.md dosyasındadır.

import { createRoot } from "react-dom/client";
import { Mailbox } from "./mailbox";

const root = document.getElementById("root");
const mailboxElement = document.getElementById("mailbox-data");
const mailboxData = mailboxElement?.textContent ? JSON.parse(mailboxElement.textContent) as {
  hesaplar?: { adres: string }[];
  klasorler?: { id?: string; ad: string; rol: string }[];
  mektuplar?: { hesap: string; klasor: string; uid: string; kimden: string; konu: string; tarih: string; yildiz?: boolean }[];
  govde?: string;
  acik?: string;
} : null;
const shell = document.querySelector(".shell");
if (root && !shell && globalThis.plurimailLocale) {
  root.hidden = false;
  createRoot(root).render(<Mailbox
    locale={globalThis.plurimailLocale}
    accounts={(mailboxData?.hesaplar ?? []).map((row) => row.adres)}
    folders={mailboxData?.klasorler ?? []}
    messages={mailboxData?.mektuplar ?? []}
    messageText={mailboxData?.govde}
    openUid={mailboxData?.acik}
  />);
}
