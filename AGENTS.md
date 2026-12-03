## Agent çalışma kuralları

Bu kurallar mevcut proje, güvenlik, test ve işletim sınırlarını değiştirmez. Çalışma yöntemi ile proje kuralları çelişirse proje sınırları korunur.

### Görev kapsamı

Kullanıcının isteği görev kapsamını belirler. İstek genişletilmez. İlgisiz dosya, işlev, tasarım, bağımlılık ve ayar değiştirilmez.

Belirsiz teknik ayrıntılar önce mevcut koddan, belgelerden ve gerçek işlem çıktılarından araştırılır. Kanıtsız varsayım yapılmaz.

Analiz, inceleme, okuma ve ölçüm salt okunur işlemlerdir. Açık düzeltme isteği olmadan değişiklik yapılmaz.

Yetkilendirilmiş iş gereksiz onay soruları sorulmadan tamamlanır. Mevcut yetki sınırları aşılmaz. Tamamlanamayan iş tamamlanmış gibi gösterilmez.

### Araştırma ve düzenleme

Önce soruna neden olan davranış ve ilgili kod yolu belirlenir. Belirtiyle neden birbirinden ayrılır.

Aynı dosyadaki ilişkili değişiklikler önceden belirlenir ve mümkün olduğunca tek düzenleme geçişinde uygulanır. İlgili kod yeterli genişlikte okunur. Gereksiz dosya okuma, arama ve düzenleme tekrarı yapılmaz.

Başarısız komut veya düzenleme aynı koşullarla körlemesine tekrarlanmaz. Hata çıktısı incelenir ve nedeni giderilir.

Yeni derleme veya çalışma zamanı bulgusu ek düzenleme gerektiriyorsa yapılır. İlgisiz iyileştirme, yeniden yapılandırma ve temizlik görev kapsamına eklenmez.

Düzeltme sırası: davranışı belirle, nedenini bul, gerekli değişiklikleri uygula, proje kurallarına göre doğrula ve sonucu bildir.

### Bağlam ve çalışma sürekliliği

Bağlam sınırına yaklaşılırsa mevcut çalışma durumu kısa ve somut biçimde özetlenir.

Değişen dosyalar, ilgili kod konumları, çalıştırılan komutlar, önemli çıktılar, elenen ihtimaller ve tamamlanan işlemler kaydedilir. Bir sonraki adım açıkça belirtilir.

Bağlam yenilendiğinde doğrulanmış bulgular korunur. Araştırma gereksiz yere baştan başlatılmaz. Elenen ihtimaller yeni kanıt olmadan tekrar denenmez.

Çalışma özetine parola, belirteç, anahtar veya başka gizli bilgi yazılmaz.

### Kanıt ve doğrulama

Bir düzeltmenin başarılı olduğu ancak değişiklikten sonraki gerçek doğrulama sonucuyla söylenir.

Sözdizimi kontrolü, tip kontrolü, derleme, servis açılışı ve davranış doğrulaması birbirinden farklıdır. Biri diğerinin yerine gösterilmez.

Komutun çıkış kodu tek başına yeterli değildir. İlgili çıktı ve beklenen etkinin gerçekleşip gerçekleşmediği incelenir.

Görülmeyen hata mesajı, çalıştırılmayan komut sonucu, yapılmayan test, ölçülmeyen performans değeri ve var olmayan dosya yolu yazılmaz.

Yeni kullanılan değişkenlerin, işlevlerin ve bağımlılıkların mevcut kapsamda geçerli olduğu kontrol edilir.

Doğrulama mevcut proje kurallarına göre yapılır. `cargo test` kullanıcı istemeden başlatılmaz. Yetki, ortam veya araç eksikliği nedeniyle doğrulanamayan davranış açıkça belirtilir.

İşe yaramayan düzeltme mevcut geri alma kuralına göre kaldırılır. Kullanıcının önceden yaptığı değişiklikler korunur.

### Geçici dosyalar ve süreçler

Yeni geçici araştırma betikleri, deneme çıktıları ve geçici günlükler `tmp/deneme/` altında tutulur. Mevcut doğrulama ve işletim betiklerinin kullandığı dizinler değiştirilmez.

Proje köküne geçici dosya bırakılmaz. Kalıcı testler, kaynaklar ve işletim araçları mevcut proje yapısındaki yerlerine konur.

Geçici süreçler, bağlantılar ve kaynaklar işlem sonunda uygun yöntemle kapatılır. Çalışan proje servisleri gereksiz yere durdurulmaz.

Temizlik yalnız açıkça belirtilen geçici dosya ve dizinleri kapsar. `tmp/yerel`, veritabanı, uygulama verileri, kasa, anahtarlar ve yedekler genel geçici dosya temizliğine dahil edilmez.

### Yanıt ve iletişim

Kullanıcının son mesajındaki dil kullanılır. Yanıt doğrudan sonuç, teşhis veya istenen bilgiyle başlar.

Gereksiz giriş, niyet açıklaması, onay sorusu ve tekrar yapılmaz. Uzun işlemlerde yalnız yeni ve önemli bulgular bildirilir.

Sonuçta yapılan değişiklik, doğrulanan davranış ve varsa doğrulama sınırı kısa biçimde belirtilir.

Araç çalıştırmak yerine çalıştırılmış gibi metin yazılmaz. Gerçek araç çağrıları kullanılır. Görev tamamlandığında ilgisiz başka bir işe geçilmez.


# PluriMail

Tek kişinin çok posta hesabını tek tarayıcıda toplayan istemci. Posta sunucusu değildir. IMAP okur, SMTP gönderir. Posta Dovecot ve Postfix'tedir. Uygulama onu açmaz.

Tek crate `crates/plurimail`. On sekiz modül, ayrı crate yok: accounts, backup, config, db, engine, html, http, log, mailbox, mime, outbound, schedule, schema, session, setup, store, sync, vault. Rust 1.100, edition 2024. Sürümler `=` ile pinli. `cargo` komutları `--locked` ile gider.

Depo ağacı, modül ve dosya görevleri, testler, işletim betikleri ve çalışma dizinleri proje yapısı rehberinde yer alır. [Proje yapısı](docs/03-proje-yapisi.md)

Ayar `PLURIMAIL_CONFIG`, yoksa `plurimail.toml`. Zorunlu alanlar `data_dir`, `listen` ve `database_url`. Yedi süre ve sınır değerinden biri eksikse süreç açılmaz. Dinleme yalnız `127.0.0.1` ya da `172.18.0.1` adresinde olur. Unix'te etkin kullanıcı root ise ikili posta işlemlerinden önce çıkar. `PLURIMAIL_UID=0` durumunda da çıkar. `PLURIMAIL_TRUSTED_PROXY_IP` verilirse giriş sayacı yalnız o doğrudan bağlantının `X-Real-IP` başlığını kullanır.

## Dağıtım modeli

PluriMail, GitHub'da açık kaynak olarak yayımlanır. Her kurulum, sahibinin sunucusunda bağımsız bir posta istemcisi olarak çalışır.

`D:\PluriMail-Gelistirme` geliştirme deposudur. Uygulama değişiklikleri bu depoda yapılır ve yerel tezgâhta doğrulanır. Tanıtım sitesi, testler, işletim araçları ve yerel çalışma dosyaları bu depoya aittir. `D:\PluriMail` açık uygulama deposudur ve onaylanmış, paylaşılabilir uygulama kaynağını tutar. Git'e uygulama kaynakları, derleme girdileri, örnek ayar ve açık dağıtım belgeleri girer.

Yerel doğrulamanın ardından yayın kapsamı ve sonuçlar kullanıcıya sunulur. Açık depoya dosya veya yama aktarmak, commit oluşturmak, etiketlemek, push etmek, GitHub Release yayımlamak ve canlıya dağıtmak için ilgili işlemi kapsayan açık kullanıcı onayı gerekir. Kullanıcı hangi değişikliklerin açık sürüme gireceğine karar verir.

Onaylanan uygulama değişiklikleri `ops/acik-surum.ps1` ile aktarılır. Betik `-Baslangic` ile geliştirme commit'inden fark çıkarır veya `-Yama` ile gözden geçirilmiş yamayı alır. `-Dosya` aktarılacak yolları seçer. Varsayılan çağrı önizler. Açık depoya yazan `-Uygula` seçeneği yalnız aktarım onaylandığında kullanılır. Açık depoya özgü lisans bildirimleri, kullanıcı belgeleri ve derleme bağımlılıkları korunur.

Yayımlanan Linux x86_64 sunucu arşivi ve desteklenen masaüstü kurucuları açık deponun aynı etiketlenen commit'inden üretilir. Windows x64 için `.exe`, Debian 13 ve Ubuntu 24.04 amd64 için ayrı `.deb` dosyaları hazırlanır. Paketler ve doğrulanmış SHA-256 dosyaları GitHub Release'e eklenir. Açık deponun Git dışında kalan `dist/` dizini son yayımlanan sürümün paketlerini tutar. Yayın adayları doğrulama tamamlanana kadar `tmp/deneme/` altında hazırlanır. Tanıtım sitesinin indirme bağlantıları GitHub Release dosyalarını gösterir.

Linux paketleri Fedora test tezgâhında ayrı Podman konteynerlerinde hazırlanır. Sunucu arşivi için açık depodaki `ops/linux-sunucu-paket.sh`, masaüstü kurucuları için `ops/masaustu/` altındaki paketleme betikleri kullanılır.

İlk açık sürüm `v0.0.10`. Her açık sürüm commit'inde son sayı bir artırılır ve commit aynı sürümle etiketlenir. Geliştirme commit'leri sürüm numarasını değiştirmez. Yayında `Cargo.toml`, `Cargo.lock`, tanıtım ana sayfası ve README aynı sürümü gösterir. Uygulama sürümü derlenen paketten okur. Açık deponun GitHub web sitesi alanı `https://plurimail.com/` adresini gösterir.

OAuth kullanan sağlayıcıların uygulama kayıtlarını ve geri dönüş adresini kurulum yöneticisi kendi ortamı için tanımlar. Posta hesabının sahibi sağlayıcının izin ekranını onaylar. İstemci sırları, hesap belirteçleri ve posta verileri ilgili kurulum ortamında tutulur. [Kendi sunucunda kurulum](docs/kendi-sunucunda-kurulum.md)

## Açılış

Ayar, süre, log, ortak PostgreSQL havuzu ve kasa doğrulaması. Açılış işleri gönderim kuyruğunu kurtarır, eksik arama metnini hazırlar, hesap görevlerini zamana yayar ve dakikalık sayaç başlar. Veri yedeği ayrı `--yedek` komutuyla alınır. Yeni hesap eklenince görevi başlar, hesap silinince durur. `GET /hazir` hazırken `204`, diğer durumda `503` döner. Şema geçişi kilit `904217`, kurulum `904218`, yedek `904219` numaralı PostgreSQL danışma kilitlerini kullanır.

Görev bir IMAP bağlantısını çekiş, bekleyen yazılar, eksik gövde ve INBOX IDLE için sırayla kullanır. INBOX önce gelir, ardından kayıtlı seçilebilir klasörler çekilir. Künye 128'lik gruplarla yazılır, gövdeler sekizerli turlarda tek tek alınır. Sunucu destekliyorsa QRESYNC/CONDSTORE ile yalnız değişen bayraklar ve VANISHED ile silinen UID'ler alınır; imleç `folder_mark` içinde UIDVALIDITY bazında tutulur. Toplu taşıma MOVE + UIDPLUS ile yapılır ve COPYUID makbuzu kaydedilir. Hesaplar bağımsız çalışır, `dolum_hesap` henüz sınır uygulamaz. IMAP ve SMTP kayıtlı bağlantı güvenliğini kullanır. Eski IMAP kayıtları güvenliği porttan seçer. IDLE süresi `komut_suresi` üzerinden belirlenir. Keşif, ek indirme, geri yükleme ve Gönderilenler kopyası gibi görev dışı yollar ayrı bağlantı açabilir. [İlk eşitleme](docs/01-sistem.md#ilk-eşitleme)

Havuz ilk denemede açılmazsa HTTP dinler ve arka plan başlatıcısı havuzu yeniden dener. İlk denemede havuz açılır ve `db.pass`, `db.vault`, `key` üçü de yoksa süreç çıkar. Anahtar okunamazsa hesap defteri ve görevler açılmaz. Web oturumu bellektedir ve 12 saat geçerlidir. Web servisi düşünce çerez tanınmaz. Masaüstünde kurulum tamamlanınca oturum açılır. Uygulama ve bilgisayar yeniden açıldığında aynı profilin oturumu devam eder. **Oturumu kapat** masaüstü oturum kaydını kaldırır. Başka bir kurulumdan geri yüklenen profil için ilk girişte o profilin parolası kullanılır. **Masaüstü açılınca PluriMail’i de aç** seçeneği, Windows veya Linux masaüstü açıldığında uygulamayı otomatik açar.

## HTTP ve arayüz

`/` oturumla `hesap.html`, oturumsuz giriş veya kurulum sayfasını basar. `/ayar` oturumlu ayar sayfasıdır ve yedi sınırı dosyaya kaydeder. Ek ve ileti sınırı KB olarak düzenlenir ve MB karşılığı görünür. Ayarlar ve ana kutu aynı logo ölçülerini ve üst çubuk düzenini kullanır. Bu dört şablonun stili kendi içindedir. Ana kutu ilk belgeyi tam açar, sonra `?parca=liste|govde|klasor` ile parçaları günceller. Boş gövde hesap görevinden istenir.

`/ayar/saglayicilar` Microsoft, Google ve Yandex için istemci bilgilerini ve dönüş adresini düzenler. Dönüş adresi tarayıcıdaki siteye göre önerilir. İstemci sırları `data_dir/oauth.toml` içinde kasayla şifrelenir. Hesap izinleri sağlayıcının tarayıcı ekranından alınır. [OAuth kurulumu](docs/hesap-baglanti-plani.md#oauth-uygulama-kaydı)

`/ayar/hesaplar` parola kullanan hesabın kayıtlı bağlantı bilgilerini düzenler. **Yeniden bağlan** parola hesabında IMAP'i doğrular, OAuth hesabında sağlayıcı izin akışını başlatır. SMTP için yenileme izni geçersizse bekleyen ileti `izin_gerekli` durumuna alınır. Gönderimi etkin bağlantı doğrulanarak kaydedilince kuyruk yeniden işler. [Hesap ve oturum](docs/05-islev.md#hesap-ve-oturum)

Sol panelde klasörler Yeni ileti düğmesinin hemen altında durur. İki veya daha fazla hesapla **Tüm Gelen Kutuları** açılış görünümü ve klasör grubunun ilk öğesidir. Hesaplar panelin en altında yer alır ve liste yukarı doğru büyür. Taşan listeler kendi içinde kayar. Okuma araçları doğrudan görünür ve dar panelde gruplar alt satıra geçer. Liste başlığında filtreler, sıralama, sayfa seçimi ve toplu eylemler bulunur. Bildirim kartı sağ altta açılır. Başarı ve bilgi bildirimleri 3 saniye, hatalar 7 saniye görünür.

`gorunum=tum-gelen` ortak listeyi açar. Kapsama her hesabın **Gelen Kutusu** yerel klasörüne eşlenen sunucu yolu girer. Liste ve okunmamış toplamı PostgreSQL'de görünür iletilerden hesaplanır. Arama ortak gelen kutularıyla sınırlıdır, sıralama ve 50 satırlık sayfalama bütün kapsamda uygulanır. Satırda kaynak hesap adresi görünür. İleti açıldığında liste kapsamı korunur. Ortak görünümde açık ileti `mektup_hesap`, `mektup_klasor`, `gecerlilik` ve `mektup` ile tanımlanır. Bayrak, taşıma, yanıt ve eksik gövde işlemleri gerçek ileti kimliğini kullanır. Ortak kutudan yeni ileti yazarken gönderen hesap seçilir. [Kullanıcı işlevleri](docs/05-islev.md#tüm-gelen-kutuları)

Hesap başına altı sabit Türkçe klasör oluşturulur. Yeni hesabın ilk başarılı IMAP listesinde tek bir seçilebilir klasöre karşılık gelen standart roller otomatik eşlenir. Altı eşleşme tamamlanınca gelen kutusu açılır. Eksik veya birden fazla aday içeren roller için klasör ayarları açılır. `/ayar/klasorler` seçili hesaba ait mevcut IMAP klasörlerini sunucu adlarıyla birer satırda gösterir. Yeni klasörler yalnızca PluriMail’de oluşturulur. Kullanıcı sunucu klasörünün satırında **Yeni yerel klasör** seçeneğiyle bir ad girer ve bağlantıları tek işlemde kaydeder. `/klasor-sil` seçili hesaba eklenen yerel klasörü ve eşleşmesini kaldırır.

`/uygulama` `web/dist` paketini basar. `/assets/index.js` betiği verir. Paket `#kutu` içinde açılır, tek hesap veya ortak görünümün sayfalanmış listesini `/kutu`, eksik gövdeyi `/kutu/govde` yolundan ister. Gövde isteği hesap, klasör, UIDVALIDITY ve UID taşır. `.shell` görürse açılmaz.

Paket gömülüdür. `web/dist` yoksa Rust derlemesi kırılır. Önce `web` içinde `npx.cmd vite build`.

`/bayrak`, `/mektup-sil` ve `/tasi` yerel durumu yazar, hesap görevini uyandırır ve başarıda `200 JSON` döner. Form hesap, klasör, UID ve `gecerlilik` taşır. Arşiv ve gereksiz taşıması IMAP onayı bekler ve bekleyen iş için `202` dönebilir. `/kutu` geçerliliği ve kayıtlı gövdeyi döndürür. Bayrak isteği başarısızsa iyimser gösterim geri alınır. `/gonder` formda yönlendirme, JSON isteklerinde sonuç ve varsa kuyruk kimliği döndürür. Arayüz bekleyen gönderimi `/gonder/{id}` ile izler.

`/ayar/gonderim-adresleri` posta kutusuna gönderim adresi bağlar. Adres kutunun SMTP bağlantısını veya ayrı SMTP kimliğini kullanabilir. Yanıt ve tümünü yanıtla kaynak kutunun adresleriyle sınırlıdır. Yalnızca kutu için güvenilir olarak ayarlanan tek teslimat başlığındaki eşleşme otomatik seçilir. Belirsiz eşleşmede Kimden alanı seçim ister. Taslak ve PluriMail'in oluşturduğu Gönderilenler kopyası bağlı kutuya yazılır. Bağlı kutunun kendi Gmail SMTP oturumu kullanıldığında uygulama sağlayıcının oluşturduğu kopyayı kullanır.

`POST /klasoru-cope-tasi`, seçili hesap ve klasördeki eşitlenmiş, taşınabilir iletilerin sayısını ve onay özetini verir. Aynı kapsama onayla yapılan ikinci istek işi `mail_row` üzerinden kuyruğa alır. Kapsam değişirse `409` döner. **Bu sayfayı seç** açık liste sayfasıyla sınırlıdır. Ortak kutuda **Seçilenleri çöpe taşı** seçimleri gerçek hesap, klasör ve UIDVALIDITY bazında gruplar. **Tümünü çöpe taşı** tek hesap görünümünde açık klasörün tamamını kapsar. Çöp klasörü **Çöp kutusunu boşalt** eylemini kullanır.

Yerel bakış `http://127.0.0.1:8787/`. Chrome'da doğrudan açılır. Yerel tarayıcı profili kullanılırsa `tmp/` altında tutulur.

Tanıtım sitesinde yerel kullanım testlerinde doğrulanan kaynak kullanımı ve işlem süreleri tarih verilmeden gösterilir. Canlı ortama özgü donanım ve işletim ayrıntıları kapalı işletim kayıtlarında tutulur.

## Veri

Yazılan tablolar `account`, `sender_identity`, `folder`, `local_folder`, `folder_map`, `message_text`, `mail_row`, `folder_mark`, `mail_revision`, `outbound` ve `app_user`. Hesap ekleme ve klasör oluşturma `folder` tablosuna yazar. Liste `mail_row` üzerinden bekleyen taşıma ve silmeyi hesaba katar. `mail_revision` tetikleyicileri okunmamış sayısı önbelleğini geçersiz kılar.

Etkin OAuth akışı bekleyen isteği bellekte, şifreli yenileme belirtecini `account.secret` içinde tutar. `oauth_request` ve `oauth_account` eski yardımcı API'nin tablolarıdır. Güncel şema adımı `9` üç sağlayıcının `account.oauth_provider` değerini doğrular. `--yedek` varsa `oauth.toml` dosyasını kapsar. Önceki yedeklerde bu dosya ayrı saklanmış kopyadan tamamlanır. [Şema](docs/04-yigin.md#postgresql) · [Yedek ve geri dönüş](docs/02-canli.md#yedek-ve-geri-dönüş)

Ana posta akışında doldurulmayan tablolar `message`, `thread`, `attachment` ve `flag_op`.

Gövde `message_text.body` kolonundadır. `search_body` arama metnini, `mime_parts` uzak MIME bölüm bilgisini tutar. Ekler genellikle IMAP'ten istek üzerine gelir. `move_ready` gövdeyi dosyaya taşır, açılış onu çağırmaz. Sayfa kolonu okur.

Posta sırları AES-256-GCM ile şifrelenir. Anahtar `key`, 32 bayt. Giriş Argon2id. PostgreSQL bağlantısı `database_url` üzerinden açılır. Varsa `db.pass` açılışta `db.vault` içine alınıp silinir. `db.pass` ile kasadaki karşılığı farklıysa servis açılmaz.

## Test

Kum `crates/plurimail/tests/kum.rs` içindedir. Her Rust test ikilisi gerektiğinde ayrı PostgreSQL 17 motoru açar. Senaryo kendi `test_<süreç>_<sayaç>` şeması, geçici dizin ve ayar dosyasını kullanır. Uçlar `127.0.0.1` üzerindedir. Kum uygulama ve veritabanı tezgâh portlarını kullanmaz. TLS kimliği `kum.pfx`.

Gerçek yedek komutlarının sınaması Kum motorunda iki ayrı geçici veritabanı kullanır. Yandex testi yerel protokol akışında XOAUTH2 ilk satırını, diğer OAuth testi sağlayıcı ayarının kaydını ve yönlendirmeyi doğrular. Gerçek sağlayıcı izinleri ve posta erişimi ayrı sağlayıcı kaydı ve yetkili test hesabı gerektirir.

Windows'ta tam yerel doğrulama `./ops/dogrula.ps1` ile yapılır. Rust, React, TypeScript, gerçek Chrome ve büyük kutu ölçümü çalışır. Test ikilisi `tmp/dogrulama/target` altında derlenir. `PluriMailArka` üzerinde çalışan ikiliye dokunulmaz. Sonuçlar ve alt test logları `tmp/dogrulama` altında tutulur. 22 Kasım 2026 yerel doğrulamasında 12.000 iletilik kutudaki ortanca süreler listede 17,0 ms, aramada 30,6 ms ve `/kutu` yanıtında 17,3 ms oldu. Ayrı Kum senaryosunda sayfalama, filtreleme ve arama 20 istekte 43,5 ms, sonraki koşuda 23,9 ms ortanca süre verdi. [Ölçümler](docs/olcumler.md#22-kasım-2026-yerel-doğrulama-d825601)

Ortak kutunun Kum ve Chrome senaryoları aynı UID'ye sahip farklı hesapların iletilerini açar. Chrome doğru SMTP hesabıyla yanıtı ve seçili iletilerin kendi çöp klasörlerine taşınmasını doğrular. İki hesapta 24.000 sentetik iletiyle ortak listenin ortanca yanıt süresi 66,8 ms ölçüldü. [Ortak kutu doğrulaması](docs/olcumler.md#tüm-gelen-kutuları-yerel-doğrulaması)

```text
./ops/dogrula.ps1 -Grup Kum
./ops/dogrula.ps1 -Grup Tarayici
./ops/dogrula.ps1 -Grup Performans
./ops/kapsam.ps1
```

Test için `PLURIMAIL_DATABASE_URL` verme. PostgreSQL URL'sini Kum üretir. Gerçek ikili açılışında ayar yolu yalnız çocuk sürece verilir. `ops/run-test.sh` yerel Rust ve ön yüz doğrulamasıdır.

Ön yüzde Vitest ve jsdom davranışı sınar. Gerçek tarayıcı ve büyük kutu senaryoları varsayılan Cargo özetinde ayrı gösterilir, tam doğrulama komutu ikisini de çalıştırır. Chrome yolu gerekiyorsa `PLURIMAIL_CHROME` ile seçilir. Kapsam raporu Rust `llvm-tools-preview` bileşenini kullanır.

Windows'ta yerel test uygulamaları için kalıcı Güvenlik Duvarı izinleri yönetici PowerShell ile `./ops/kum-ag-izni.ps1` üzerinden tanımlanır. Kurallar yalnız kayıtlı program yollarında iki ucu da `127.0.0.1` olan trafiğe izin verir. Derleme yolu değişirse betik yeni ikilileri ekler.

## Yerel tezgah

Kod bu PC'de denenir. Canlı veritabanı, hesap ve servis sunucuda kalır. Onlar buraya kopyalanmaz, buradan oraya yazılmaz.

Yerel küme `tmp/yerel/pg`. Postgres 17.12, `127.0.0.1:5434`, veritabanı `plurimail`. Veri `tmp/yerel/veri`. Ayar `tmp/yerel/plurimail.toml`. Dinleme `127.0.0.1:8787`. İkili `target/debug/plurimail.exe`.

İkisi Windows servisidir ve otomatik kalkar. `PluriMailPostgres` kümeyi açar. `PluriMailArka` uygulamayı açar, ortam `PLURIMAIL_CONFIG`, Postgres servisine bağlıdır. Sarmal `ops/nssm.exe` yerel bağımlılıktır ve Git'te izlenmez. Servis oturum kabuğundan bağımsız çalışır. `cmd` çocuk süreci servis yerine geçmez.

Windows `PluriMailYedek` görevi her gün yerel saat 03.00'te `ops/yedek-yerel.ps1` üzerinden yedek alır. Yedek `tmp/yerel/yedek`, görev günlüğü `tmp/yerel/yedek.log` yolundadır. [Yedek içeriği ve geri dönüş](docs/02-canli.md#yedek-ve-geri-dönüş)

Servis kaydı yönetici ister. Bu kabuk yönetici değilse kayıt yazılmaz, onay penceresi açılır. Startup kısayolu yalnız oturum açıkken yaşar, servisin yerine konmaz.

Sayfa ikilinin içinden çıkar. Her düzeltme ve değişiklikten sonra yerel sürüm derlenir, `PluriMailArka` servisinde etkinleştirilir ve açılış doğrulanır. Önce gerektiğinde `web` paketi üretilir, sonra `cargo build --locked -p plurimail` ile Rust ikilisi derlenir. Servis çalışırken yeni ikili ayrı bir hedef dizininde hazırlanabilir. Servis durdurulduğunda ikili `target/debug/plurimail.exe` konumuna alınır, servis başlatılır ve `http://127.0.0.1:8787/` üzerinden doğrulanır.

`PluriMailArka` çalışırken o dosya kilitlidir. Servis `LocalSystem` ve otomatiktir. Durdurma, kopyalama ve açma yönetici yetkisi ister. Mevcut kabuk yükseltilmemişse işlemler yükseltilmiş ayrı süreçte yapılır. 8787'de kim dinliyor, süreç numarası nedir, kabuktan yeniden ölçülmez.

Durdurma ve açma kullanıcıya pencere göstermez. Ayrı `powershell.exe`, `-WindowStyle Hidden`, yükseltilmiş. Onay kutusu çıkabilir, konsol çıkmaz. Görünen pencere açılmaz.

Yerel giriş ve posta parolaları bu depoya veya belgelere yazılmaz. Denemelerde yerel test hesabı ya da Kum kullanılır.

Şema üretim açılışında kurulmaz. Boş kümede bir kez `cargo run --locked -p plurimail --example sema` çalışır. `PLURIMAIL_DATABASE_URL` yalnız bu komuta verilir, kabukta bırakılmaz.

`db.pass` düz metin paroladır. Yanında 32 bayt `key` durur. Açılış parolayı `db.vault` içine alıp `db.pass` dosyasını siler. Anahtar yoksa kasa kurulamaz.

`tmp/` commit edilmez. Veritabanı, `key`, `db.vault` ve hesaplar kendi ortamlarında tutulur.

## Canlı yayın

Canlı işlem ve yayın yetkisi, kullanıcının onayladığı hedef ve işlemle sınırlıdır. [Canlı kurulum](docs/02-canli.md)

- **Kişisel Seodenetim kurulumu** `plurimail.seodenetim.com` adresinde çalışır. Kullanıcının gerçek posta hesapları ve sağlayıcı ayarları bu kurulumda kalır. Güncelleme, GitHub Release'deki Linux arşiviyle yapılır. Şema salt okunur denetlenir. Önceki ikili yedeklenir ve `plurimail-sdn.service` yeniden başlatılır. HTTPS giriş ve `/hazir` kontrolleri başarısız olursa önceki ikili geri yüklenir. Etkin açık depo commit'i ve ikili özeti `~/.local/state/plurimail-sdn/etkin.tsv` dosyasına yazılır.
- **Demo posta kutusu** `mail.plurimail.com` adresinde herkese açık örnek hesaplar ve iletilerle çalışır. Kişisel kurulumun posta verileri ve sağlayıcı ayarları kendi ortamında tutulur.
- **Tanıtım sitesi** `plurimail.com` adresinde ürün bilgilerini ve kurulum kılavuzunu sunar, demo posta kutusuna bağlantı verir. Statik dosyaları geliştirme deposundaki `ops/site/` dizinindedir. Site `ops/install-site.sh` ile ayrı yayımlanır.

## Sınır

Yerel geliştirme ve doğrulama sırasında canlı makineye dokunma. 5433 kapısına ve `/var/lib/plurimail` yoluna dokunma. `docs/02-canli.md` sayıları okumadır. Orada olmayan sayı yazılmaz. Sunucu adresi, SSH kullanıcısı ve anahtar yolu bu dosyada durmaz. Kaynağı `docs/02-canli.md`.

Sistem anlatımı `docs/01-sistem.md`. Yığın ve test araçları `docs/04-yigin.md`. İşlevler ve bilinen sınırlar `docs/05-islev.md`. Okuma sırası `docs/00-okuma.md`. Tasarım sınırı `docs/plurimail-tasarim-briefi.md`.

Kullanıcının verdiği kalıcı kural bu dosyaya yazılır. Tek seferlik istek yazılmaz.

Tanıtım sitesinde, uygulama arayüzünde ve proje belgelerinde açık, doğal ve tutarlı Türkçe kullan. Kullanıcıya gösterilen başlıklarda, alanlarda ve bildirimlerde anlaşılır Türkçe karşılıkları seç. Standart teknik kısaltmaları gerektiğinde açıkla. Ölçüm metinlerinde ortanca süreyi ve birimleri açık yaz.

Geliştirme bu PC'deki proje kopyasında yapılır. Git kod yedeğidir. Tek dal `main`. Commit ve push kullanıcı istediğinde yapılır.

Analiz, incele, bak, oku ve ölç yalnız okumadır. Dosya, servis, süreç, veri ve ayar değişmez. Düzeltme ancak açık istek olursa yapılır.

Üretim kodunu test bahanesiyle geri alma. Eksik bağ duruyorsa düzelt, sonra bırak. Test işi ana Rust dosyasına kendiliğinden taşmaz. Taşması gerekiyorsa önce söylenir, sonra yapılır, geri alınmaz. `cargo test` istenmeden başlatılmaz.

Düzeltme sorunu gidermezse o düzeltmede yapılan değişiklik geri alınır. İşe yaramayan fark dosyada kalmaz.
