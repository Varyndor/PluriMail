// Bu dosyaya uygulanan AGPL-3.0 ek koşulları depo kökündeki NOTICE.md dosyasındadır.

import { createRoot } from "react-dom/client";
import { Ekran } from "./ekran";

const root = document.getElementById("kok");
const veri = document.getElementById("kutu");
const gelen = veri?.textContent ? JSON.parse(veri.textContent) as {
  hesaplar?: { adres: string }[];
  klasorler?: { ad: string; rol: string }[];
  mektuplar?: { hesap: string; klasor: string; uid: string; kimden: string; konu: string; tarih: string; yildiz?: boolean }[];
  govde?: string;
  acik?: string;
} : null;
const shell = document.querySelector(".shell");
if (root && !shell) {
  root.hidden = false;
  createRoot(root).render(<Ekran
    hesaplar={(gelen?.hesaplar ?? []).map((satir) => satir.adres)}
    klasorler={gelen?.klasorler ?? []}
    mektuplar={gelen?.mektuplar ?? []}
    mektup={gelen?.govde}
    acik={gelen?.acik}
  />);
}
