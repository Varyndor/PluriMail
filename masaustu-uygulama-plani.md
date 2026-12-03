# PluriMail masaüstü uygulama ve kodlama planı

## Hedef ve destek kapsamı

PluriMail, kullanıcının kendi bilgisayarında çalışan bir posta istemcisi olacak. Kullanıcı tek PluriMail paketini kuracak, uygulamayı simgesinden açacak, mevcut ilk kurulum ekranında uygulama parolasını belirleyecek ve posta hesaplarını ekleyecek. Rust motoru, posta önbelleği, gönderim kuyruğu, arama, kasa ve ayarlar o bilgisayarda çalışacak. Posta alma, gönderme ve hesap yetkilendirmesi için uygulama doğrudan ilgili sağlayıcılara bağlanacak.

| Hedef | Önerilen ilk destek kapsamı | Kullanıcıya verilen paket |
| --- | --- | --- |
| Windows | **Windows 10 22H2 x64 ve Windows 11 x64** | Her iki sistem için aynı NSIS `Setup.exe` |
| Linux | Ubuntu 24.04 LTS ve Debian 13 masaüstü kurulumları, amd64 | Dağıtımın paket yöneticisiyle açılan `.deb` |

Linux sürümleri ilk doğrulama hedefidir. Aynı `.deb` ancak iki dağıtımda da doğrulanırsa ortak paket olarak sunulur. Gerektiğinde aynı kaynak ağacından dağıtım başına paket üretilir. Windows derlemesi `x86_64-pc-windows-msvc` hedefini kullanır. Windows 10 22H2 tabanı, Microsoft'un WebView2 güncelleme kapsamıyla uyumludur. [Rust Windows desteği](https://doc.rust-lang.org/rustc/platform-support/windows-msvc.html) · [Microsoft WebView2 desteği](https://learn.microsoft.com/en-us/deployedge/microsoft-edge-supported-operating-systems) · [Ubuntu 24.04 LTS](https://documentation.ubuntu.com/release-notes/24.04/) · [Debian 13](https://www.debian.org/releases/trixie/)

## 29 Kasım 2026 çalışma durumu

### Tamamlanan çalışmalar

- **Masaüstü uygulaması.** Ortak Rust posta motoru Tauri penceresine bağlandı. Uygulama paket içindeki PostgreSQL ile ayrı bir kullanıcı profili açıyor. Windows'ta ilk açılış, giriş, açılış hatasından sonra yeniden deneme, arka planda eşitleme, oturumla başlatma ve düzgün kapanış doğrulandı. Yerel v0.0.14 servisi ana sayfada HTTP 200 ve `/hazir` yolunda HTTP 204 döndü. [Açılış testi](tmp/deneme/masaustu/acilis-tekrar/acilis-davranis.log) · [Masaüstü ayarları](tmp/deneme/masaustu/masaustu-ayar/ayar.log) · [Yerel servis](tmp/deneme/masaustu/oauth-devam/yerel-etkinlestirme.log)
- **Windows posta ve bakım.** Yerel test hesaplarıyla IMAP eşitleme, klasör eşleme, ortak gelen kutusu, arama, ek açma ve kaydetme, SMTP gönderimi ve gönderim kuyruğu doğrulandı. Yedek alma, geri yükleme, hata ve iptalde etkin profilin korunması ve önceki profile dönüş sınandı. PostgreSQL 16.16 için hazırlanan geçici derlemeden alınan yedek 17.12'ye aktarıldı. Giriş, ileti, arama, kasa anahtarı ve kuyruk korundu. [Posta testi](tmp/deneme/masaustu/posta-akisi/posta-davranis.log) · [Yedek alma](tmp/deneme/masaustu/yedek-al/yedek-davranis.log) · [Geri yükleme](tmp/deneme/masaustu/geri-yukle/davranis.log) · [Bakım](tmp/deneme/masaustu/bakim/v14-kurucu-davranis.log) · [Ana sürüm geçişi](tmp/deneme/masaustu/pg-ana-surum/gecis.log)
- **Windows kurucusu.** v0.0.14 x64 geliştirme kurucusu Windows 10 22H2 tezgâhında kuruldu. Boş profilde ilk açılış, giriş ve kaldırma çalıştı. Paket içindeki 1.164 PostgreSQL dosyasının SHA-256 özeti eşleşti. [Kurucu](tmp/deneme/masaustu/windows-paket/20261129-220121-620/PluriMail_0.0.14_x64-gelistirme-setup.exe) · [Kurulum testi](tmp/deneme/masaustu/son-dogrulama/paket.log)
- **Yerel OAuth.** Windows'ta Google ve Microsoft izin adresleri, PKCE, tarayıcı dönüşünün otomatik görünmesi, iptal, oturum ayrımı, yinelenen dönüşün reddi ve uygulama kapanınca dönüş portunun kapanması doğrulandı. Önceki süreli deneme, 10 dakika dolunca dönüşü ve sonuç sorgusunu reddetti. Test betiğinin tamamı hata ile bitti ve 10 dakikalık koşu yeniden çalıştırılmadı. [Yerel OAuth](tmp/deneme/masaustu/son-dogrulama/kayitli.log) · [Pencere dönüşü](tmp/deneme/masaustu/son-dogrulama/pencere.log) · [Süreli deneme](tmp/deneme/masaustu/oauth-devam/sureli.log)
- **Debian paketi.** Fedora üzerindeki Debian 13 amd64 Podman konteynerinde v0.0.14 `.deb` geliştirme paketi üretildi. Ayrı, temiz Debian 13 konteynerinde paket `apt` ile kuruldu. Normal kullanıcıyla Xvfb üzerinde pencere açıldı ve uygulama hesabı oluşturuldu. Paketteki PostgreSQL 17.12 ve `pg_trgm` çalıştı. Pencereyle birlikte PostgreSQL kapandı. Paket kaldırılıp yeniden kurulduğunda aynı profil açıldı. [Paketleme betiği](ops/masaustu/linux-paket.sh) · [Paket](tmp/deneme/masaustu/linux-paket/PluriMail_0.0.14_amd64-gelistirme.deb) · [SHA-256](tmp/deneme/masaustu/linux-paket/PluriMail_0.0.14_amd64-gelistirme.deb.sha256) · [Kurulum testi](tmp/deneme/masaustu/linux-paket/deneme.log)

### Kalan doğrulamalar ve yayın

1. **Linux.** Yerel test hesaplarıyla IMAP ve SMTP akışını ve Windows'ta alınan yedeğin Linux'ta açılmasını sınamak. Linux'ta arka planda çalışma ve oturumla başlatmayı doğrulamak. Ubuntu 24.04 LTS paket uyumluluğunu ayrı sınamak. Fiziksel Debian masaüstü denemesi, masaüstü menüsü ve oturum davranışını hedef ortamda ayrıca sınamak için kullanılabilir.
2. **Windows.** Aynı v0.0.14 kurucusunu temiz Windows 10 22H2 ve Windows 11 x64 ortamlarında sınamak. WebView2 mevcutken ve eksikken çevrimdışı kurulumu doğrulamak.
3. **Gerçek OAuth.** Yetkili Gmail, Outlook ve Yandex hesaplarıyla denemeleri kullanıcı yapacak. Google ve Microsoft yayıncı istemci kimlikleri paketlere eklenmeli. Yandex masaüstü izni, uygun sağlayıcı kaydıyla belirteç yenilemesi doğrulanınca açılacak. Yerel süreli OAuth koşusunun tamamının başarılı sonuç vermesi de açık.
4. **Yayın.** Doğrulama matrisinde açık kalan kesinti, yerel erişim ve performans senaryolarını tamamlamak. Windows kurucusunu imzalamak ve açık depoya aktarımı, sürüm etiketini ve yayını kullanıcı onayından sonra yapmak.

## 2 Aralık 2026 doğrulaması

- Masaüstünde oturum çerezi, WebKitGTK'nin yerel HTTP bağlantısında kullanabileceği biçimde yazılıyor. GTK'nin asenkron onay penceresinden gelen olumlu sonuç, geri yükleme, profil bakımı ve yeniden deneme eylemlerinde doğru işleniyor. [Oturum çerezi](crates/plurimail/src/http.rs#L1516) · [GTK onayı](crates/plurimail/src/masaustu/yedek.rs#L454)
- Güncel Debian 13 ve Ubuntu 24.04 paketleriyle normal kullanıcı penceresinde giriş, Gelen Kutusu satırı ve ileti gövdesi doğrulandı. Yerel test sunucusu bir SMTP teslimi ve Gönderilenler klasörüne tek IMAP kopyası aldı. Pencere kapalıyken ikinci bir ileti eşitlendi. Debian Xfce oturumunda yeniden açma mevcut pencereyi gösterdi. Yeni oturum uygulamayı otomatik başlattı. Menüden çıkış PostgreSQL'i kapattı. [Debian posta](tmp/deneme/masaustu/linux-paket/debian-devam-posta-son.log) · [Ubuntu posta](tmp/deneme/masaustu/linux-paket/ubuntu-devam-posta.log) · [Xfce oturumu](tmp/deneme/masaustu/linux-paket/debian-devam-xfce-3.log)
- Windows'ta alınan sentetik yedek, Debian ve Ubuntu'da **Dosya → Yedekten geri yükle** menüsünden açıldı. PluriMail yeni etkin profille yeniden açıldı. Kasa anahtarı, uygulama hesabı, arama metni ve kuyruk doğrulandı. Önceki profil korundu. [Debian geri yükleme](tmp/deneme/masaustu/linux-paket/debian-devam-yedek-son.log) · [Ubuntu geri yükleme](tmp/deneme/masaustu/linux-paket/ubuntu-devam-yedek.log)
- Linux paketleme betiği Debian 13 için `libicu76`, Ubuntu 24.04 için `libicu74` kullanarak ayrı amd64 paketleri üretiyor. Ubuntu paketi temiz Ubuntu 24.04.5 ortamında ve doğrulanmış Linux Mint 22.3 Xfce ISO'sundan oluşturulan ayrı bir konteynerde kuruldu. Xvfb altında pencere, PostgreSQL 17.12, uygulama hesabı oluşturma ve yeniden kurulumda profilin korunması doğrulandı. Mint konteynerinde FUSE ve PipeWire ile ilgili oturum uyarıları görüldü. [Paketleme betiği](ops/masaustu/linux-paket.sh) · [Ubuntu kurulum](tmp/deneme/masaustu/linux-paket/ubuntu-devam-kurulum.log) · [Mint kurulum](tmp/deneme/masaustu/linux-paket/mint-devam-kurulum-son.log)
- Güncel Windows x64 geliştirme kurucusu yerel Windows 10 22H2'de normal kullanıcıyla sınandı. Kurulum, boş profilde ilk açılış, giriş, `/hazir` için HTTP 204 ve kaldırma geçti. Paket içindeki 1.164 PostgreSQL dosyasının özeti eşleşti. Yerel servis derlemesi de ana sayfada HTTP 200 ve `/hazir` yolunda HTTP 204 döndü. Deneme sonunda iki servis başlangıçtaki kapalı durumlarına döndürüldü. [Windows kurucu testi](tmp/deneme/masaustu/yerel-devam/windows-deneme/gorev-son.log) · [Yerel servis kaydı](tmp/deneme/masaustu/yerel-devam/servis-acilis.log)

**v0.0.14 geliştirme paketleri** Deneme için paylaşılacak paketler ve SHA-256 dosyaları `dist/masaustu/v0.0.14/` dizininde. [Windows x64](dist/masaustu/v0.0.14/PluriMail_0.0.14_x64-gelistirme-setup.exe) · [Debian 13 amd64](dist/masaustu/v0.0.14/PluriMail_0.0.14_amd64-gelistirme-debian-13.deb) · [Ubuntu 24.04 ve Mint 22.3 amd64](dist/masaustu/v0.0.14/PluriMail_0.0.14_amd64-gelistirme-ubuntu-24.04.deb)

**Kalan doğrulamalar** Temiz Windows 10 22H2 ve Windows 11 x64 makinelerinde aynı kurucunun denenmesi, WebView2 bulunmadığında çevrimdışı kurulum, gerçek sağlayıcı hesaplarıyla izin ve belirteç yenileme ve yayın matrisindeki açık senaryolar.

## 3 Aralık 2026 Windows açılış düzeltmesi

Windows'ta yükseltilmiş bir ilk açılış, profilin sahibi olarak Yönetici grubunu yazabiliyordu. Bu profil normal kullanıcıyla açılmadan önce izin denetiminde duruyordu. Yeni profil, işlem yükseltilmiş olsa da oturumdaki kullanıcının kimliğiyle ve kullanıcıya özel izinlerle oluşturuluyor. İlk açılış hatası yerel iletişim penceresinde gösteriliyor. Yönetici belirteciyle oluşturulan deneme profilinin sahibi doğrulandı. Aynı profil normal kullanıcıyla açıldı ve PostgreSQL düzgün kapandı. [Normal kullanıcı sınaması](tmp/deneme/masaustu/acilis-kurulu/sahiplik-normal.log) · [Güncellenen Windows kurucusu](dist/masaustu/v0.0.14/PluriMail_0.0.14_x64-gelistirme-setup.exe)

## 3 Aralık 2026 masaüstü oturumu

Windows WebView2 ile Debian 13 ve Ubuntu 24.04 WebKitGTK pencerelerinde ilk kurulum doğrudan posta kutusunu açtı. Uygulama tamamen kapanıp yeniden açılınca oturum devam etti. **Oturumu kapat** seçildikten sonra yeniden açılan uygulama parola istedi. Üç geliştirme paketi güncellendi ve SHA-256 özetleri doğrulandı. [Windows](tmp/deneme/masaustu/kalici-oturum/windows-davranis.log) · [Debian](tmp/deneme/masaustu/kalici-oturum/debian-davranis.log) · [Ubuntu](tmp/deneme/masaustu/kalici-oturum/ubuntu-davranis.log)

## Mimari ve kaynak yerleşimi

- **Rust ve Cargo.** Mevcut tek Cargo paketi, `plurimail` ikili hedefi, Rust 1.100 ve edition 2024 kullanılır. Varsayılan derleme servis girişini seçer. İsteğe bağlı `masaustu` özelliği Tauri 2 girişini ve bağımlılıklarını etkinleştirir. Tauri olay döngüsü ana iş parçacığında, yerel HTTP ve posta görevleri Tokio üzerinde çalışır. Önce ortak açılış kodu çıkarılır, ardından masaüstü girişi ona bağlanır.
- **Arayüz.** Tauri mevcut Axum arayüzünü bir masaüstü penceresinde gösterir. Hem Rust'ın sunduğu ana posta görünümü hem de gömülü Vite paketi aynı kaynaklardan derlenir. Tauri yalnızca açılış durumu, pencere, işletim sistemiyle dosya ve bağlantı etkileşimi için kullanılır. Windows'ta WebView2, Linux'ta WebKitGTK kullanılır. [Mevcut arayüz yapısı](docs/03-proje-yapisi.md#react-ve-ön-yüz-paketi) · [Tauri sistem bağımlılıkları](https://v2.tauri.app/start/prerequisites/)
- **PostgreSQL.** Projenin kullandığı PostgreSQL 17 ana sürümüyle başlanır. Desteklenen 17.x yaması paket üretiminde sabitlenir. PluriMail veritabanı motorunu kendi paketinden başlatır. Mevcut PostgreSQL şeması, `pg_trgm` sorguları, danışma kilitleri, SQLx erişimi ve yedekleme biçimi kullanılır. [Mevcut şema](crates/plurimail/src/schema.rs) · [PostgreSQL lisansı](https://www.postgresql.org/about/licence/)
- **Veri ve çalışma zamanı.** Uygulama ikilisi ve değişmez paket kaynakları kurulum dizininde tutulur. Posta, PostgreSQL kümesi, WebView profili ve kasa işletim sistemi kullanıcısına özel dizinlerde saklanır. Paket kurulumu ve profil hazırlığı birbirinden bağımsız yürütülür. Uygulama Windows'ta normal kullanıcı, Linux'ta yetkisiz kullanıcı olarak çalışır.

Önerilen dosya yerleşimi ilk derleme denemesinde kesinleştirilir.

| Yol | İş |
| --- | --- |
| `Cargo.toml`, `Cargo.lock`, `crates/plurimail/Cargo.toml` | İsteğe bağlı masaüstü özelliği, sabit bağımlılık sürümleri ve tek kilit dosyası |
| `crates/plurimail/src/main.rs`, `crates/plurimail/src/calisma.rs` | Giriş seçimi ve ortak kasa, görev, kuyruk, HTTP açılışı ile kapanış akışı |
| `crates/plurimail/src/masaustu/` | Tauri girişi, profil, PostgreSQL süreç sahibi, ilk açılış ve işletim sistemi bağlantıları |
| `crates/plurimail/build.rs`, `crates/plurimail/tauri.conf.json` | Özelliğe bağlı Tauri derlemesi ve paket tanımı |
| `crates/plurimail/src/http.rs`, `setup.rs`, `config.rs`, `backup.rs` | Mevcut işlevleri masaüstü başlatıcısına bağlayan dar değişiklikler |
| `web/` | Ortak Vite ve React paketi. İşletim sistemi uyumluluğu için gereken arayüz düzeltmeleri burada yapılır. |
| `ops/masaustu/` | Doğrulanmış PostgreSQL kaynaklarını hazırlayan ve Windows ile Linux paketlerini üreten betikler |
| `tmp/deneme/masaustu/` | Geliştirme profilleri, deneme paketleri ve işlem çıktıları |

## 1. Derleme ve bağımlılık denemesi

1. Mevcut girişleri `main.rs`, `http.rs`, `setup.rs`, `schema.rs` ve `backup.rs` üzerinden haritala. Sunucu açılışı, şema komutu, yedek ve geri yükleme için karşılaştırma kayıtlarını yerel geliştirme ortamından al.
2. Tek Cargo paketinde Tauri 2 derleyecek `masaustu` özelliğini dene. `tauri`, `tauri-build`, gerekiyorsa Tauri eklentileri ve CLI için birbirine uyumlu sabit sürümleri seç. Masaüstü devre dışıyken `build.rs` Tauri işlemlerini çağırmaz ve servis hedefi WebView veya GTK derleme bağımlılığı taşımaz. `Cargo.lock` değişikliğini gözden geçir.
3. Aynı `plurimail` ikilisinin masaüstü derlemesini, yerel bir deneme penceresi ve gerçek uygulama simgesiyle başlat. Tauri'nin öğeleri ana paketin kökünden bulduğunu, yerel web içeriğinin mevcut Vite derlemesiyle gömüldüğünü ve paketleyicinin doğru ikiliyi seçtiğini kontrol et.
4. Aynı Windows 10 ve 11 makinelerinde aday PostgreSQL arşivinden `initdb`, `postgres`, `pg_ctl`, `pg_dump`, `pg_restore` ve `psql` araçlarını normal kullanıcıyla çalıştır. Dizin düzeni, Türkçe karakter ve boşluk içeren yollar, gerekli DLL'ler ve `pg_trgm` sınanır. PostgreSQL sitesi Windows için kurucusuz ikili arşive bağlantı verir. İndirme kaynağının yeniden dağıtım koşulları ve beraberindeki kütüphanelerin lisansları incelenir. Gerekirse PostgreSQL 17 resmî kaynağından paket için ikili üretilir. [PostgreSQL Windows indirmeleri](https://www.postgresql.org/download/windows/) · [PostgreSQL platform notları](https://www.postgresql.org/docs/17/installation-platform-notes.html)
5. Linux'ta `bin`, `lib` ve `share` düzeniyle paket içinden çalışan PostgreSQL kaynağını belirle. Çalışma zamanı kütüphanelerini, yükleyici yollarını, uzantı ve yerel ayar dosyalarını temiz Ubuntu ve Debian kurulumlarında kontrol et. İkilinin hedef dağıtımın desteklediği glibc sürümüyle bağlandığını doğrula. [Tauri Debian paketleme tabanı](https://v2.tauri.app/distribute/debian/)
6. Sağlayıcı kayıtlarının tasarımını bu aşamada incele. Özellikle Yandex'in yetki kodu değişimiyle belirteç yenilemesi için farklı gereksinimleri var. `6` numaralı aşamadaki yenileme koşulu, ilk sağlayıcı denemesinde sınanır.

**Bitiş koşulu.** Özelliksiz servis derlemesi ve masaüstü deneme penceresi ayrı çıktılarda çalışır. Denenen PostgreSQL kaynakları, araçlar, bağımlılıklar, kaynak sürümleri, lisanslar ve iki Windows sürümünün sonuçları kayda geçer.

## 2. Ortak çalışma akışı ve profil

1. `main.rs` içindeki kasa doğrulama, gönderim kuyruğu kurtarma, arama hazırlama, hesap görevlerini başlatma ve dakikalık kayıt akışını ortak çalıştırma koduna taşı. Varsayılan girişin `PLURIMAIL_CONFIG`, `--yenile`, `--yedek`, `--yedekten-don` ve kök kullanıcı denetimini koru. Sunucu şema geçişi ayrı `sema` komutu üzerinden yürür. [Mevcut açılış](crates/plurimail/src/main.rs) · [Şema komutu](crates/plurimail/examples/sema.rs)
2. Masaüstü için başlatıcının açıkça verdiği yapılandırma, veri dizini, araç dizini ve yerel dinleyiciyi kullan. `config.rs` içindeki mevcut yedi süre ve sınırı bir kez yaz ve sonraki açılışlarda kullanıcının değerlerini oku. Masaüstü PostgreSQL adresi bellekte oluşturulur. Yedek araçlarının dizini mevcut `PLURIMAIL_PG_BIN` davranışıyla uyumlu kalacak biçimde masaüstünden açık bir parametreyle geçirilir. [Ayar örneği](plurimail.example.toml) · [Yedek araçlarının seçimi](crates/plurimail/src/backup.rs)
3. Windows'ta `LocalAppData\PluriMail`, Linux'ta `XDG_DATA_HOME/plurimail` veya varsayılan `~/.local/share/plurimail` altında uygulamaya özel kök oluştur. Yolları işletim sistemi dizin API'sinden çöz. Her profilin PostgreSQL kümesini, `veri` dizinini ve ayarlarını birlikte yönet. Etkin profil kaydı, bakım ve geri yükleme sırasında atomik olarak değiştirilebilir. Günlükleri sınırlı boyutta döndür. Parolaları, belirteçleri, ileti içeriğini ve bağlantı dizesi sırlarını günlüklerden ayıkla.
4. Yerel profil dizini ve kasa için Linux'ta kullanıcıya özel dosya izinlerini, Windows'ta kullanıcıya özel dizin erişim listelerini uygula ve doğrula. WebView verilerini ayrı bir uygulama profilinde tut. Her profil için işletim sistemi kilidi al. İkinci çalıştırma mevcut pencereyi öne getirir. Uygulamalar arası çakışma ve işlem ölümü sonrasında yeniden başlatma sınanır.
5. Ortak görevleri yönetilebilir kapanışa bağla. **Çıkış** eyleminde yeni işlemleri durdur, WebSocket ve IMAP IDLE bağlantılarını kapat, devam eden kayıt ve gönderim işlerine sınırlı süre ver, HTTP dinleyicisini ve PostgreSQL havuzunu kapat. Yeniden açılışta eşitleme ve kuyruk mevcut kayıtlarından devam eder. SMTP kabulü kesinleşmeden kesilen gönderim için mevcut `belirsiz` kurtarma davranışını koru. [Kuyruk kurtarma](crates/plurimail/src/outbound.rs)
6. **Arka planda çalış** seçeneği açıksa pencere kapatıldığında posta motoru çalışır. **Masaüstü açılınca PluriMail’i de aç** seçeneği, Windows veya Linux masaüstü açıldığında uygulamayı otomatik açar. PluriMail simgesi açık uygulamanın penceresini gösterir. **PluriMail’i kapat** uygulamayı durdurur. **Oturumu kapat** sonraki açılışta parola gerektirir.

**Bitiş koşulu.** Varsayılan sunucu açılışı proje tezgâhında doğrulanır. Masaüstü profilinin ayar, veri ve araçları kendi yollarından çözülür. Normal çıkıştan sonra bağlantı ve süreçler kapanır. İkinci açılış aynı profilde ikinci motor başlatmaz.

## 3. PostgreSQL hazırlığı ve süreç yaşam döngüsü

1. Paket içindeki araçların mutlak yollarını ve PostgreSQL ana sürümünü doğrula. Boş profil hazırlığını bir geçici kümede yap. `initdb` ile UTF-8 kümesi ve SCRAM kimlik doğrulaması kur. Dağıtılan ikililerle çalışan ortak yerel ayarı belirle ve Türkçe `i`, `İ`, `ı`, `I` ile arama, sıralama ve geri yüklemeyi sınayarak seç. [initdb seçenekleri](https://www.postgresql.org/docs/17/app-initdb.html) · [PostgreSQL parola doğrulama](https://www.postgresql.org/docs/17/auth-password.html)
2. Her profil için rastgele veritabanı kimlik bilgileri üret. `initdb` için gereken kısa ömürlü parola dosyasını kullanıcıya özel başlangıç dizininde oluştur ve işlem bitince kaldır. Kurulum rolü ile veritabanının sahibi olan uygulama rolünü ayır. Günlük PluriMail bağlantısı veritabanının sahibi olan ve küme yöneticisi yetkisi bulunmayan rolü kullanır. Şema ve yedekleme işlemlerinin bu rolle çalıştığını doğrula. İhtiyaç duyulan kalıcı kimlik bilgilerini kasa ile sakla.
3. `setup.rs` içindeki kasa yazma ve doğrulama mantığını yeniden kullan. İlk açılış için yeni profilde `key` ve şifreli `db.vault` hazırlama girişini ekle. İlk hazırlık ve kurtarma için ayrı, kalıcı profil durumları tanımla. Var olan bir profilde anahtar okunamadığında Türkçe kurtarma bildirimi göster.
4. PostgreSQL'i yalnızca `127.0.0.1` üzerinde ve profile ayrılan bir portta başlat. Port seçimi ile çocuk sürecin dinlemeye geçmesi arasındaki çakışmayı yeniden dene. `pg_hba.conf` erişimini yerel ve SCRAM doğrulamalı bağlantılarla sınırla. Paket içi ikiliyi, profil dizinini ve o süreç için belirlenen bağlantıyı kullan. Uygulama sorgusuyla veritabanının gerçekten açıldığını ve beklenen profil olduğunu doğrula. [Dinleme ayarları](https://www.postgresql.org/docs/17/runtime-config-connection.html) · [pg_hba.conf](https://www.postgresql.org/docs/17/auth-pg-hba-conf.html)
5. Yeni veya yükseltilen masaüstü profiline, posta görevleri başlamadan önce `schema::migrate` uygula. Önceki şema sürümünden yükseltmede yedek al. Hata durumunda işlem geri alımını ve önceki verinin okunabilirliğini sınayarak uygulamayı bakım ekranında tut. Şema ve kasa hazır olmadan profili etkin sayma. Yarım oluşturulmuş bir profilde adımları tanımlı son durumdan sürdür.
6. PostgreSQL işlemini başlatan nesneye süreç sahipliğini ver. Normal çıkışta `pg_ctl stop -m fast -w` benzeri kontrollü kapanışı yalnız o küme için işlet. Windows'ta Job Object ile çocuk süreçleri uygulama örneğine bağlamayı dene. Linux'ta ebeveyn ölümü ve askıya alma sonrasında kümeyi tanıma ve kurtarma yolunu doğrula. Başka bir uygulamanın PID'sine veya veritabanı kümesine müdahale etmeden, kendi kümesini ve süreç kimliğini doğruladıktan sonra yeniden aç veya bakım göster. [pg_ctl](https://www.postgresql.org/docs/17/app-pg-ctl.html) · [Windows Job Objects](https://learn.microsoft.com/en-us/windows/win32/procthread/job-objects)

**Bitiş koşulu.** PostgreSQL yüklü olmayan Windows ve Linux makinelerinde ilk açılış kendi kümesini oluşturur. Yeniden açılış aynı profilin verisini okur. Dolu port, yetersiz disk alanı, kesilen ilk kurulum, eksik kasa ve beklenmeyen kapanış senaryoları ayrı ayrı geçer.

## 4. Masaüstü penceresi ve yerel HTTP

1. Gömülü açılış ekranında hazırlık durumunu ve işlem yapılamadığında Türkçe hata ile yeniden deneme seçeneğini göster. Ağ veya veritabanı beklemeleri Tauri olay döngüsünü kilitlemez. Açılış durumu arka plan görevinden gelir.
2. Axum dinleyicisini `127.0.0.1:0` üzerinden işletim sistemine bağlat ve elde edilen adresi aynı dinleyiciyle kullan. Masaüstü penceresi yalnızca bu yerel kökeni açar. `/hazir` halen ilk kullanıcı, kasa ve görevler hazır olana kadar `503` döndürür. Veritabanı ile HTTP hazır olduğunda masaüstü başlatıcısı `/` üzerinden ilk kurulum ekranını açar. Bu geçiş, kullanıcının oluşturacağı uygulama parolasına bağlı bir bekleme döngüsüne girmez. [HTTP dinleyicisi ve hazır olma kontrolü](crates/plurimail/src/http.rs) · [Yerel kullanıcı kurulumu](crates/plurimail/src/setup.rs)
3. Yerel erişim sınırını ilk kurulum için de uygula. Rust başlatıcısı çalıştırmaya özgü rastgele erişim değerini WebView'un özel profiline yerel `HttpOnly` çerezi olarak verir. Uygulama yollarında bu değeri, `Host` başlığını ve yazma istekleriyle WebSocket için beklenen kökeni denetle. Posta ve ayar işlemlerinde mevcut kullanıcı oturumu da doğrulanır. Çerez yazma, yönlenme ve köken davranışını WebView2 ile WebKitGTK üzerinde gerçek pencereyle sınayarak uygulamaya al. [Tauri WebView çerez API'si](https://docs.rs/tauri/latest/tauri/webview/struct.WebviewWindow.html)
4. E-posta içeriğini mevcut HTML temizleme akışından geçir. Tauri'nin dosya, kabuk ve süreç yetkileri posta görünümüne açılmaz. Yerel uygulama gezintisini tanımlı kökenle sınırla. Kullanıcının açtığı dış `http` ve `https` bağlantılarını sistem tarayıcısına aktar. Yerel dosya, çalıştırılabilir komut ve beklenmeyen URL şemalarını engelle. [Mevcut HTML temizleme kodu](crates/plurimail/src/html.rs) · [Tauri yetki modeli](https://v2.tauri.app/security/capabilities/)
5. Mevcut ek yükleme, ek indirme ve ileti dışa aktarmayı her işletim sisteminde pencereden çalıştır. Kaydetme işlemi kullanıcı seçimiyle başlar. Dosya adı önerisi, iptal, çakışan dosya adı, Türkçe karakter, uzun yol ve indirme hatası sınanır.

**Bitiş koşulu.** Uygulama penceresinden parola kurma, giriş, çıkış ve mevcut posta arayüzü açılır. Ayrı bir tarayıcı oturumu yerel portu bilse bile posta ekranına veya ilk kurulum işlemine erişemez. Mevcut HTTP hazır olma sözleşmesi sunucuda ve masaüstü motorunda doğrulanır.

## 5. Posta işlevleri ve yedekleme

1. Mevcut posta ekranı ve HTTP yollarıyla tüm posta işlemlerini bağla. Parola ve uygulama parolası ile hesap ekleme, yeniden bağlanma, klasörleri eşleme, ortak gelen kutusu, arama, yazma ve gönderim kuyruğu için var olan yol kullanılır. Windows ve Linux arasında ekranın klavye kullanımı, yazı ölçeği, Türkçe karakterleri ve dar pencere düzeni karşılaştırılır. [İşlev listesi](docs/05-islev.md)
2. Masaüstü menüsünden **Yedek al** ve **Yedekten geri yükle** işlemlerine erişim sağla. Kullanıcının seçtiği klasöre yedek yaz, biten paketi göster ve hata halinde yeniden deneme sun. Mevcut yedek biçimindeki PostgreSQL dökümü, kasa, OAuth ayarları ve kuyruk dosyaları birlikte korunur. Yedek araçları paket içindeki PostgreSQL sürümünden çağrılır. [Mevcut yedek ve geri yükleme](crates/plurimail/src/backup.rs)
3. Geri yükleme için ayrı ve boş bir hedef veritabanı ile boş bir veri dizini aç. `restore_database` çağrısından önce bu hedefe şema veya kasa dosyası yazma. Geri yükleme bittikten sonra şemayı ve kasa anahtarını doğrula, gerekirse şema geçişini uygula ve kuyruk yollarını kontrol et. Kaynak yedekten gelen `db.vault` ile hedef profilin PostgreSQL parolası farklı olabileceği için hedef bağlantı kasasını geri yüklenen `key` ile yeniden mühürle. OAuth ve hesap sırları için yedeğin anahtarı korunur. Etkin profil kaydı ancak bütün doğrulamalar geçtiğinde yeni profile çevrilir. Önceki profil geri dönüş için saklanır.
4. Bakım sürümünde PostgreSQL 17.x ikililerini ve gerekli kütüphaneleri birlikte güncelle. Ana sürüm değişikliği için yeni küme, yedek, geri yükleme ve doğrulama prosedürü uygulanır. Sürüm geriye alınırken eski uygulama ancak yedeklenen şema ve profil ile açılır. Yeni şemayı eski ikiliye otomatik açtırma.

**Bitiş koşulu.** Farklı Windows ve Linux yolları arasında yapılan deneme yedekleri açılır. Hesap, arama, kayıtlı gövde, gönderim kimliği ve bekleyen kuyruk kayıtları doğru profilde bulunur. Hatalı yedek ve iptal, etkin profili kullanılabilir bırakır.

## 6. Gmail, Outlook ve Yandex yetkilendirmesi

1. Dağıtılan masaüstü sürümü için yayıncıya ait sağlayıcı kayıtlarını hazırla. Microsoft'ta kişisel, ayrıca proje kapsamına giren kurum hesabı tiplerini ve IMAP ile SMTP kapsamlarını doğrula. Google'da masaüstü istemci türünü ve Gmail IMAP/SMTP kapsamını kullan. Son kullanıcı için ekran akışı hesabını seçmek ve sağlayıcının izin ekranını onaylamakla tamamlanır. Gmail'in herkese açık IMAP ve SMTP erişimi için yayıncı doğrulamasını erken başlat. [Microsoft posta OAuth](https://learn.microsoft.com/en-us/exchange/client-developer/legacy-protocols/how-to-authenticate-an-imap-pop-smtp-application-by-using-oauth) · [Google masaüstü OAuth](https://developers.google.com/identity/protocols/oauth2/native-app) · [Gmail OAuth kapsamı](https://developers.google.com/workspace/gmail/imap/xoauth2-protocol)
2. `accounts.rs` içindeki sağlayıcı kapsamlarını, PKCE üretimini ve belirteç takasını yeniden kullan. `http.rs` içindeki web sürümü onayı mevcut oturum çerezine bağlı. Masaüstü, isteği uygulama oturumuna bağlayıp izin sayfasını sistem tarayıcısında açar. Yetkilendirme dönüşü için sağlayıcının desteklediği yerel adresi ya da uygulama geri dönüş yöntemini kullan. Ayrı bir yerel dönüş dinleyicisi kullanıldığında yalnız dönüş yolunu açık tut. Tek kullanımlık `state`, PKCE, zaman sınırı ve işlemi başlatan yerel oturumla eşleşme doğrulandıktan sonra sonucu uygulamaya işle. [Mevcut OAuth işlem kaydı ve dönüşü](crates/plurimail/src/http.rs#L1561)
3. İptal, süresi dolan onay, yinelenen dönüş, uygulama kapalıyken dönüş ve izin yenileme hatasını ayrı sınamalarla doğrula. Belirteçleri mevcut şifreli hesap kaydında tut. Sağlayıcının dağıtılabilir masaüstü kimlik bilgisi olarak belgelediği değerleri kullan. Gizli web istemcisi anahtarları dağıtım paketinin dışında kalır. [Google uygulama türleri](https://developers.google.com/identity/protocols/oauth2)
4. **Yandex yenilemesi erken doğrulanır.** Yandex, PKCE ile ilk kod takasında istemci sırrının atlanabileceğini belgeliyor. Yenileme belgesi ise istemci parolasıyla bir istek tarif ediyor. Seçilen masaüstü kaydında ilk izin, süre dolduktan sonra otomatik yenileme ve dönen belirteçle gerçek IMAP/SMTP erişimi ayrı ayrı sınanır. Dağıtılabilir bir istemci kaydıyla yenileme doğrulanamazsa, sağlayıcının desteklediği masaüstü yolunu netleştir. Kullanıcı tarafından sağlanan uygulama parolası veya özel istemci kaydı ancak açık bir ürün kararıyla ayrı seçenek olarak sunulur. [Yandex PKCE kod takası](https://www.yandex.com/dev/id/doc/en/codes/screen-code) · [Yandex belirteç yenilemesi](https://yandex.com/dev/id/doc/en/tokens/refresh-client)

**Bitiş koşulu.** Desteklenen sağlayıcılar yetkili test hesaplarıyla gerçek izin, posta alma, gönderme ve otomatik yenileme senaryolarını geçer. Kum ile yerel OAuth sınamaları ve gerçek sağlayıcı sonuçları ayrı kaydedilir. Tüm işlevleriyle yayın, sağlayıcı doğrulama ve yenileme sonuçlarına bağlıdır.

Masaüstü derlemesine yayıncının herkese açık istemci kimlikleri `PLURIMAIL_DESKTOP_GOOGLE_CLIENT_ID` ve `PLURIMAIL_DESKTOP_MICROSOFT_CLIENT_ID` ile verilir. Google için **Desktop app**, Microsoft için kişisel ve kurum hesaplarını destekleyen **Mobile and desktop applications** kaydı kullanılır. Microsoft kaydında `http://127.0.0.1/oauth/donus` mobil ve masaüstü dönüş adresi olarak tanımlanır. Uygulama her açılışta geçici bir yerel port seçer. Web istemcisi sırları masaüstü derleme girdisi değildir. Yandex masaüstü izni, gizli web istemcisi sırrı gerektirmeyen bir kayıtla yenileme doğrulandığında açılır. [Google masaüstü OAuth](https://developers.google.com/identity/protocols/oauth2/native-app) · [Microsoft dönüş adresleri](https://learn.microsoft.com/en-us/entra/identity-platform/reply-url)

## 7. Kurucular ve yeniden üretilebilir paketleme

### Windows x64

- `ops/masaustu/` içinde paket girdilerini hazırlayan PowerShell betiği oluştur. PostgreSQL ikilileri, `pg_trgm`, yedek araçları, ihtiyaç duyulan DLL'ler ve ilgili lisanslar sabit sürüm ve SHA-256 kaydıyla hazırlanır.
- Tauri NSIS kurucusunu kullanıcı hesabına kurulum ve `offlineInstaller` WebView2 seçeneğiyle üret. Mevcut WebView2'yi algıla ve gerekli olduğunda paketteki Evergreen kurucuyu çalıştır. Başlat menüsü simgesi, normal kullanıcı ilk açılışı ve kaldırma sınanır. Paketli ikili veya PostgreSQL bileşenleri ek bir Microsoft çalışma zamanı gerektiriyorsa kurucu bunu uygun lisansla otomatik sağlar. [Tauri NSIS ve WebView2 seçenekleri](https://v2.tauri.app/distribute/windows-installer/) · [Microsoft çevrimdışı WebView2 kurulumu](https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/distribution)
- Aynı SHA-256 değerine sahip kurucuyu temiz Windows 10 22H2 ve Windows 11 x64 makinelerinde dene. WebView2 mevcutken ve kapalı ağda kurucu tarafından sağlanırken ayrı doğrula. Yükseltme yerel veriyi korur ve çalışan süreçleri güvenli biçimde kapatır. Kaldırıcı uygulama dosyalarını kaldırır ve posta profilini korur.
- Açık yayın aşamasında uygulama ikilisini ve kurucuyu yayıncı sertifikasıyla Authenticode olarak imzala, zaman damgasını ve imzayı doğrula. İmzalama kimliği geliştirme ve paket kaynak dosyalarının dışında tutulur. [Microsoft SignTool](https://learn.microsoft.com/en-us/windows/win32/seccrypto/using-signtool-to-sign-a-file)

### Linux amd64

- Linux hazırlama betiği, derlemenin hedef dağıtım tabanında çalıştığını ve paket içi PostgreSQL dosyalarının tüm gerekli paylaşımlı kütüphaneleri bulduğunu denetler. Karşılanacak sistem bağımlılıklarını `.deb` paketinde bildir. WebKitGTK ve GTK gibi bileşenleri paket yöneticisi gerekli olduğunda otomatik çözer. [Tauri Debian paketi](https://v2.tauri.app/distribute/debian/)
- Masaüstü simgesini, `.desktop` kaydındaki PluriMail adını, dosya izinlerini ve normal kullanıcı açılışını doğrula. Gerekli sistem paketleri hedef bilgisayarda yoksa dağıtımın paket yöneticisi onları kendi depolarından alabilir. Çevrimdışı kurulum, sistem bağımlılıklarının makinede veya yerel paket kaynağında bulunmasına bağlıdır.
- Güncelleme paket dizininde yürür. PostgreSQL kümesi ve posta verileri kullanıcının profilinde kalır. Kaldırma ve yeniden kurulum sonrasında aynı profil ile açılışı doğrula.

### Derleme komutları ve çıktı

Aşağıdaki komutlar masaüstü özelliği ve paket kaynakları eklendikten sonra kullanılacak komut şablonlarıdır. Vite derlemesi `web/` içinde, Cargo doğrulamaları depo kökünde, Tauri çağrıları ise Tauri yapılandırmasının bulunduğu `crates/plurimail/` içinde çalışır. Tauri CLI sürümü de dağıtım araçları arasında sabitlenir. [Tauri CLI derleme seçenekleri](https://v2.tauri.app/reference/cli/)

```text
npm ci
npm run build

cargo check --locked -p plurimail
cargo check --locked -p plurimail --features masaustu

cargo tauri build --features masaustu --target x86_64-pc-windows-msvc --bundles nsis -- --locked
cargo tauri build --features masaustu --target x86_64-unknown-linux-gnu --bundles deb -- --locked
```

Paketleme betikleri derleme hedeflerini ayırır ve doğrulanacak çıktıları yerel deneme dizininde toplar. Çıktıya hedef işletim sistemi, mimari, uygulama sürümü, kaynak commit'i, PostgreSQL ve Tauri sürümleri, kullanılan üçüncü taraf lisansları ve SHA-256 değerleri eklenir. PluriMail kaynak kodu ile paketleme betikleri açık kaynak dağıtıma hazırlanır. Windows'ta Microsoft'un dağıtılabilir WebView2 çalışma zamanı kendi lisansıyla kullanılır. [Tauri kaynak lisansları](https://github.com/tauri-apps/tauri#licenses) · [WebView2 dağıtım belgeleri](https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/distribution)

## 8. Doğrulama matrisi ve yayın koşulları

| Sınama | Beklenen davranış |
| --- | --- |
| Temiz Windows 10 ve 11 x64 | Aynı kurucu, normal kullanıcı kurulumu, Başlat menüsünden açılış, ilk parola ve hesap kurulumu |
| Temiz Ubuntu ve Debian amd64 | Paket yöneticisinden kurulum, simgeden açılış, paket içi PostgreSQL ve yerel profil |
| İlk ve sonraki açılış | Yeni küme bir kez hazırlanır. Yeniden açılışta ayarlar, posta verileri ve kasa okunur. |
| Posta akışı | Hesap, klasör eşleme, iki hesaplı ortak gelen kutusu, arama, sıralama, filtre, okuma, bayrak, taşıma, çöp ve toplu işlemler |
| Yazma ve dosyalar | Yeni ileti, taslak, yanıt, tümünü yanıtla, iletme, gönderim adresi, ek yükleme ve indirme, ileti dışa aktarma ve gönderim kuyruğu |
| Kesintiler ve kapanış | Arka planda eşitleme, oturumla başlatma, ağ kesintisi, askıya alma, kapatıp açma, bekleyen SMTP işi, süreç ölümü ve dolu porttan sonra doğru kurtarma |
| Yetkilendirme | Gmail, Outlook ve Yandex için yetkili hesapla izin, iptal, belirteç yenileme, gerçek IMAP/SMTP ve yeniden bağlanma |
| Yedek ve yükseltme | Kurulu sürümden yeni sürüme geçiş, Windows ve Linux arasında yedek, hatalı yedeğin reddi, önceki profile geri dönüş |
| Yerel erişim | Dış arayüzlerden erişim, yabancı tarayıcı oturumu, çapraz kökenden yazma ve ileti HTML'inden yerel komut çağrısı engellenir. |
| Boyut ve hız | Kurucu boyutu, ilk açılış, sonraki açılış, boşta toplam süreç belleği ve büyük kutu liste/arama ortancası ölçülür. |

Önce varsa mevcut `web` doğrulaması, ardından iki Cargo özelliğinin sözdizimi ve derleme kontrolü yapılır. Rust davranış testleri kullanıcı istediğinde proje betiği üzerinden çalıştırılır. `ops/dogrula.ps1` ve `ops/run-test.sh` mevcut Kum, ön yüz, tarayıcı ve performans senaryolarını sağlar. Masaüstü için bunlara gerçek WebView penceresi, kurulum ve süreç yaşam döngüsü senaryoları eklenir. Kurulum testleri ayrı makinelerde veya temiz sanal makine görüntülerinde, yerel test hesabı ve sentetik posta ile yürütülür. Canlı posta profilleri, sunucu, üretim veritabanı, kasa ve yedekleri bu doğrulamanın dışında tutulur. [Proje doğrulama kuralları](AGENTS.md#test)

Ölçümlerde donanım, işletim sistemi, paket sürümü, ileti sayısı, tekrar sayısı ve birimler kaydedilir. Mevcut tarayıcı tezgâhı ile aynı sentetik kutu kullanıldığında masaüstü farkı karşılaştırılır. Hedef süre ve bellek bütçesi ilk gerçek ölçümden sonra belirlenir.

Yayın için iki Windows sürümü ve duyurulan Linux dağıtımları kurulum matrisini geçer. Paket kurulur, uygulama açılır, posta alır ve gönderir, yedek geri yükler ve tekrar açıldığında veriyi okur. Açık depoya aktarım, sürüm commit'i, etiket, push ve GitHub Release ilgili kullanıcı onayından sonra proje kurallarıyla yapılır. [Dağıtım modeli](AGENTS.md#dağıtım-modeli)

## İlk kodlama oturumu

İlk iş, **tek Cargo paketinden çalışan Tauri penceresi ile yerel PostgreSQL açılışını ayrı ayrı kanıtlamak**. `tmp/deneme/masaustu/` altında geliştirici profili oluşturulur. Vite paketi üretilir, `masaustu` özelliğinin servis derlemesinden bağımsız çalıştığı gösterilir ve aday PostgreSQL paketiyle Windows 10 ile 11 üzerinde boş küme oluşturma, sorgu ve kapanış denenir. Aynı denemenin Linux ayağında dinamik kütüphaneler ve yerel paket yolları sınanır. Elde edilen sonuçlardan sonra ortak çalışma akışı ayrılır ve ilk açılışta `kurulum.html` pencerede gösterilir. Bu ilk teslimin ölçütü, temiz profilden kurulum ekranına ulaşmak ve kapattıktan sonra aynı profili tekrar açabilmektir.
