# PluriMail

`v0.0.18` · [Resmî web sitesi](https://plurimail.com/) · [English](README.md) · [Español](README.es.md) · [Deutsch](README.de.md) · [Français](README.fr.md) · [Sürüm notları](CHANGELOG.tr.md) · [Lisans](LICENSE)

PluriMail, mevcut posta hesaplarınızı tek gelen kutusunda toplayan ücretsiz ve açık kaynaklı bir posta istemcisidir. Windows veya Linux bilgisayarınıza kurabilir ya da kendi Linux sunucunuzda tarayıcıdan kullanabilirsiniz.

| Bölüm | Ne var? |
| --- | --- |
| [Sistem](#sistem) | Ne olduğu, hangi bileşenlerle çalıştığı ve sınırlar |
| [Özellikler](#özellikler) | Ortak gelen kutusu, klasörler, arama, yazma ve gönderim |
| [Masaüstü kurulumu](#masaüstü-kurulumu) | Windows x64 ve Linux amd64 paketleri, ilk açılış ve yedek |
| [Çalışma biçimi](#çalışma-biçimi) | IMAP eşitleme, PostgreSQL ve SMTP kuyruğu |
| [Gerekenler](#gerekenler) | Hazır paket ve kaynak derleme gereksinimleri |
| [Linux kurulumu](#linux-kurulumu) | Veritabanı, ayar, systemd ve ilk giriş |
| [HTTPS](#https-ile-dış-erişim) | Ters vekil ve sertifika |
| [Posta hesabı ekleme](#posta-hesabı-ekleme) | Parola ve OAuth bağlantıları |
| [Güvenlik ve gizlilik](#güvenlik-ve-gizlilik) | Şifreleme, oturum ve veri yeri |
| [Yedekleme ve yükseltme](#yedekleme-ve-yükseltme) | Yedek, geri dönüş ve sürüm geçişi |

## Sistem

PluriMail tek bir Rust uygulamasıdır. HTTP katmanı Axum, arka plan görevleri Tokio, veri erişimi SQLx ve PostgreSQL üzerindedir. Hızlı posta görünümü React ve TypeScript ile yazılır, Vite ile paketlenir ve Rust ikilisine eklenir. Hazır pakette kaynak kodu, Node.js veya derleyici bulundurmanız gerekmez.

| İhtiyaç | PluriMail’deki karşılık |
| --- | --- |
| Rust ile yazılmış webmail | Tek Rust ikilisi, Axum ve Tokio. |
| Mevcut hesapları kullanma | IMAP ve SMTP; sağlayıcı değiştirme gerekmez. |
| Self-hosted | Kendi PostgreSQL veritabanınız, ayar dizininiz ve kasınız. |
| Çok hesap | Tüm Gelen Kutuları ortak listesi. |
| Denetlenebilirlik | GNU AGPL-3.0 lisansı, GitHub deposu, sürüm etiketi. |

PluriMail **posta sunucusu değildir**. Posta hizmetiniz bağlı olduğunuz sağlayıcıda kalır. JMAP konuşmaz; mevcut IMAP/SMTP sunucularına bağlanır. Her kurulum tek kullanıcı içindir; sürekli taslak kaydı, çevrimdışı okuma ve masaüstü bildirimi yoktur.

## Özellikler

- İki veya daha fazla hesapta açılış görünümü **Tüm Gelen Kutuları** olur. Her satırda kaynak hesap adresi görünür; okunmamış sayısı, sıralama ve sayfalama tüm kapsamı içerir.
- Adresle sunucu bulma, posta/uygulama parolası, gelişmiş sunucu ayarları ve Google/Microsoft/Yandex OAuth bağlantısı desteklenir.
- Sol paneldeki **Hesaplar → Sırala** ile posta hesaplarının sırasını değiştirebilirsiniz.
- Altı hazır yerel klasör gelir. İlk bağlantıda tek bir seçilebilir sunucu klasörüne karşılık gelen standart roller otomatik eşlenir. **Ayarlar → Klasörler** ekranında mevcut IMAP klasörlerini yerel adlarla eşleyebilirsiniz.
- Arama gönderen, konu, önizleme ve kayıtlı ileti metnini kapsar. Okunmamış/yıldızlı filtreleri, tarih/gönderen/konu sıralaması ve 50 satırlık sayfalama vardır.
- Uzak görseller ilk okumada kapalıdır; ekler istek üzerine IMAP’ten alınır. Biçimlendirilmiş ileti, imza, taslak ve iletmede özgün ekleri kaldırma desteklenir.
- Yönlendirilmiş posta için gönderim adresleri bağlanır; güvenilir teslimat başlığından tek eşleşme varsa **Kimden** alanı otomatik doldurulur.
- SMTP kabulü ve Gönderilen kopyası ayrı izlenir; belirsiz gönderimler inceleme için saklanır.

## Çalışma biçimi

Açılışta kasa doğrulanır, gönderim kuyruğu toparlanır ve hesap görevleri zamana yayılır. İlk istekte ana kutu basılır; gezinmede yalnızca liste, okuma alanı veya klasör bölümü güncellenir. `/uygulama` hızlı görünümü kayıtlı veriyi HTTP üzerinden alır.

Her hesap için bir IMAP görevi çalışır. Gelen Kutusu’nda IDLE beklenir; eşitleme önce Gelen Kutusu’nda, sonra seçili sunucu klasörlerinde yapılır. Künye kayıtları 128’lik gruplarla yazılır; eksik gövdeler sekizerli turlarda alınır; açılan gövde önceliklidir. CONDSTORE değişen işaretleri, QRESYNC ve VANISHED silinen UID’leri alır. Desteklenen sunucularda toplu taşımada MOVE, UIDPLUS ve COPYUID kullanılır.

Liste, arama, filtreleme, sıralama ve sayfalama PostgreSQL’de yapılır; tarayıcıya en çok 50 satır gönderilir. İleti kimliği hesap, klasör, UIDVALIDITY ve UID bileşimidir.

## Masaüstü kurulumu

[v0.0.18 sürüm sayfasından](https://github.com/Varyndor/PluriMail/releases/tag/v0.0.18) işletim sisteminize uygun paketi ve yanındaki `.sha256` dosyasını alın.

### Windows Desktop (.exe)

Windows 10 22H2 ve Windows 11 (x64) için [Windows Desktop kurucusunu indirin](https://github.com/Varyndor/PluriMail/releases/download/v0.0.18/PluriMail_0.0.18_windows-desktop_x64-setup.exe) · [SHA-256](https://github.com/Varyndor/PluriMail/releases/download/v0.0.18/PluriMail_0.0.18_windows-desktop_x64-setup.exe.sha256). Kurulumdan sonra Başlat menüsünden **PluriMail**’i çalıştırın.

### Linux Desktop (.deb)

Debian 13 ve Ubuntu 24.04 LTS (amd64) için aynı paketi kullanın. [Linux Desktop paketini indirin](https://github.com/Varyndor/PluriMail/releases/download/v0.0.18/PluriMail_0.0.18_linux-desktop_amd64.deb) · [SHA-256](https://github.com/Varyndor/PluriMail/releases/download/v0.0.18/PluriMail_0.0.18_linux-desktop_amd64.deb.sha256)

Paket yöneticinizle açın veya indirdiğiniz dizinde APT ile kurun.

```bash
sudo apt install ./PluriMail_0.0.18_linux-desktop_amd64.deb
```

Masaüstü paketi kendi PostgreSQL bileşenini içerir. İlk açılışta PluriMail parolanızı belirleyin ve **Hesap ekle** üzerinden posta hesabınızı bağlayın. Sağlayıcınızın izin verdiği posta veya uygulama parolasını kullanın. **Masaüstü → Arka planda çalış** açıksa pencereyi kapattığınızda eşitleme sürer. Aynı menüden masaüstü açılışında otomatik başlatmayı seçebilir veya **PluriMail’den çık** ile uygulamadan çıkabilirsiniz.

Güncellemeden önce **Dosya → Yedek al** üzerinden profilinizin yedeğini alın. Yeni paketi aynı işletim sistemi kullanıcısıyla kurun. Uygulama bakım isterse **Dosya → Profili güncelle** yolunu kullanın. Yedeğinizi geri yüklemek için **Dosya → Yedekten geri yükle** yolunu kullanın. Geri yüklenen farklı bir profil ilk girişte kendi parolasını ister.

### Dil ve ilk açılış

**Masaüstü → Dil** menüsünde **Otomatik**, **English**, **Türkçe**, **Español**, **Deutsch** ve **Français** seçenekleri vardır. Otomatik seçim, işletim sisteminde desteklenen dili kullanır. Uygun dil yoksa İngilizce açılır. Yeni dil için **Masaüstü → PluriMail’den çık** yolunu kullanıp uygulamayı yeniden açın. Windows kurucusunun dil seçimi ayrıdır.

### Masaüstünde OAuth ile hesap bağlama

Sağlayıcıda kendi uygulama kaydınızı açın. **Ayarlar → Posta sağlayıcıları** ekranındaki yerel dönüş adresini sağlayıcıya kopyalayın. İstemci kimliğini ve sağlayıcının istediği istemci sırrını PluriMail’e kaydedin.

- **Google** için **Desktop app** kaydını ve `https://mail.google.com/` kapsamını kullanın. Uygulama **Testing** durumundaysa posta hesabını **Test users** listesine ekleyin. [Google masaüstü OAuth](https://developers.google.com/identity/protocols/oauth2/native-app)
- **Microsoft** için Entra’da dönüş adresini **Mobile and desktop applications** platformuna ekleyin. Kişisel Outlook hesabı bağlayacaksanız kişisel Microsoft hesaplarını destekleyen kayıt türünü seçin. [Microsoft dönüş adresleri](https://learn.microsoft.com/en-us/entra/identity-platform/reply-url)
- **Yandex** için **For user authorization → Web services** kaydını kullanın ve istemci sırrını girin. Posta erişimi için `mail:imap_full`, gönderim için `mail:smtp` kapsamını ekleyin. [Yandex uygulama kaydı](https://yandex.com/dev/id/doc/en/register-auth)

**Hesap ekle** veya **Ayarlar → Hesaplar → Yeniden bağlan** üzerinden sistem tarayıcısında posta iznini verin.

## Gerekenler

| Yapacağınız iş | Gerekenler |
| --- | --- |
| Hazır PluriMail ikilisini çalıştırmak | İşletim sisteminize ve işlemcinize uygun `plurimail` ikilisi, ulaşılabilir bir PostgreSQL veritabanı, uygulama ayarı ve tarayıcı. Linux ikilisinin bağlandığı sistem kütüphaneleri, TLS bağlantıları için de sistemin güncel sertifika deposu gerekir. |
| İlk veritabanını hazırlamak veya şemayı güncellemek | Aynı sürümün `plurimail-schema` ikilisi ve veritabanında tablo oluşturabilen bir uygulama rolü. Aşağıdaki kurulum örneği PostgreSQL 17 kullanır. |
| Kaynaktan derlemek | Rust 1.100.0 ve Cargo, Node.js ve npm. Linux’ta C derleyicisi, bağlayıcı, CMake, `pkg-config` ve OpenSSL geliştirme başlıkları. Git, kaynağı depodan almak için kullanılır. |
| Kaynak kodu geliştirmek | Derleme araçlarıyla birlikte çalışmak istediğiniz düzenleyici ve kendi doğrulama araçlarınız. `crates/` Rust kodunu, `web/` ön yüz kaynaklarını içerir. Cargo ve npm kilit dosyaları derlemede kullanılacak bağımlılık sürümlerini belirler. |
| Yedek almak ve geri yüklemek | PostgreSQL istemci araçları `pg_dump`, `pg_restore` ve `psql`. |

Hazır ikili, tarayıcıda açılan ön yüzü ve marka görsellerini içinde taşır. Rust, Cargo, Node.js, npm ve derleyici araçları kaynak derlemesinde kullanılır. Kurulum için sunucuya iki ikiliyi ve `plurimail.example.toml` örneğini almanız yeterli. Servis kendi ayar ve veri diziniyle açılır. Hesapları tarayıcıdan yönetirsiniz.

Ön yüz kilidi, isteğe bağlı WASM arka ucu kurulduğunda Node.js 20.x için 20.19 ve sonrasına, 22.x için 22.13 ve sonrasına ve 23.5 ve üzeri sürümlere izin verir. Derlemeyi desteklenen bir Node.js sürümüyle yapın. Örnekler Cargo ve npm kilit dosyalarını kullanır.

### Linux ikilisi ile kitaplıklar

Bir Linux ikilisini kurmadan önce `ldd ./plurimail` komutuyla bağlı kitaplıklara bakabilirsiniz. Eksik görünen kitaplıkları kendi dağıtımınızın paket yöneticisiyle kurun. Özellikle OpenSSL çalışma zamanı kitaplıklarının sürümü, ikilinin derlendiği ortama bağlıdır. Uyumlu ikili bulamadığınızda kullanacağınız Linux ortamında kaynak derlemesi yapın. [PluriMail’in kullandığı TLS kütüphanesi](https://github.com/sfackler/rust-native-tls)

## Linux kurulumu

Paket adları ve PostgreSQL’i başlatma yöntemi dağıtımınıza göre değişir. Sunucunuzda PostgreSQL’i kurup başlatın. Komutlar Bash ve `sudo` ile yazıldı. Yönetici hesabınız farklı bir yöntem kullanıyorsa `sudo` ile verilen adımları o yöntemle uygulayın. PluriMail servisi aşağıdaki ayrı kullanıcı hesabıyla çalışır.

### Hazır Linux paketi kullanacaksanız

[Linux Server arşivini](https://github.com/Varyndor/PluriMail/releases/download/v0.0.18/PluriMail-v0.0.18-linux-x86_64.tar.gz) ve [SHA-256 dosyasını](https://github.com/Varyndor/PluriMail/releases/download/v0.0.18/PluriMail-v0.0.18-linux-x86_64.tar.gz.sha256) aynı dizine alın. Bu arşiv Linux x86_64 içindir. Özeti doğrulayıp paketi açın. `plurimail`, `plurimail-schema` ve `plurimail.example.toml` dosyaları gerekir. İki ikiliyi aşağıdaki konumlara kurduktan sonra **Veritabanını ve ayar dosyasını hazırlayın** adımına geçin.

```bash
sha256sum --check PluriMail-v0.0.18-linux-x86_64.tar.gz.sha256 &&
tar -xzf PluriMail-v0.0.18-linux-x86_64.tar.gz &&
cd PluriMail-v0.0.18-linux-x86_64 &&
sudo install -m 0755 plurimail /usr/local/bin/plurimail &&
sudo install -m 0755 plurimail-schema /usr/local/bin/plurimail-schema
```

### Kaynak kodu derleyecekseniz

Dağıtımınızın paket yöneticisiyle tabloda belirtilen derleme araçlarını, Node.js ve npm’yi, `curl` ve sistemin kök sertifika paketini kurun. Depodan klonlayacaksanız Git’i de kurun. Rust ve Cargo’yu kendi hesabınıza aşağıdaki komutlarla kurabilirsiniz. [Rust kurulumu](https://rust-lang.org/install/)

```bash
curl --proto '=https' --tlsv1.2 -fsSL https://sh.rustup.rs | \
  sh -s -- -y --profile minimal --default-toolchain 1.100.0
. "$HOME/.cargo/env"

rustc +1.100.0 --version
node --version
npm --version
```

Aşağıdaki komutlar `v0.0.18` etiketini ev dizininize indirir. Ön yüz derlendiğinde Rust derlemesi onu ikilinin içine alır. `sudo` yalnız derlenen dosyaları yerlerine koyarken kullanılır.

```bash
cd "$HOME"
git clone --branch v0.0.18 --single-branch https://github.com/Varyndor/PluriMail.git plurimail-kaynak
cd plurimail-kaynak
(cd web && npm ci && npm run build)
cargo +1.100.0 build --release --locked -p plurimail --bins --examples

sudo install -m 0755 target/release/plurimail /usr/local/bin/plurimail
sudo install -m 0755 target/release/examples/schema /usr/local/bin/plurimail-schema
```

### Veritabanını ve ayar dosyasını hazırlayın

Örnek, yerel PostgreSQL’in işletim sistemi hesabının `postgres` olduğunu varsayar. Uzak bir veritabanı kullanıyorsanız rolü ve veritabanını o sunucuda oluşturun. İlk komut uygulamanın PostgreSQL parolasını sorar. `psql` aynı parolayla bağlantı kurup `plurimail` kullanıcısını göstermeli. [PostgreSQL rolü oluşturma](https://www.postgresql.org/docs/17/app-createuser.html) · [Veritabanı sahibi](https://www.postgresql.org/docs/17/app-createdb.html)

```bash
sudo -u postgres createuser --pwprompt --no-superuser --no-createdb --no-createrole plurimail
sudo -u postgres createdb --owner=plurimail plurimail
psql -h 127.0.0.1 -U plurimail -d plurimail -W -c 'select current_user;'
```

PluriMail için ayrı bir işletim sistemi hesabı açın. Ayar dizini bu hesaba ait olmalı. Uygulamada **Ayarlar** ekranından değişiklik yaptığınızda servis bu dizine yazar. Dosyayı `nano` veya tercih ettiğiniz bir metin düzenleyiciyle açın.

```bash
id -u plurimail >/dev/null 2>&1 || \
  sudo useradd --system --user-group --home-dir /srv/plurimail --shell /usr/sbin/nologin plurimail
sudo install -d -o plurimail -g plurimail -m 0700 /etc/plurimail /srv/plurimail /srv/plurimail/veri
sudo test -e /etc/plurimail/plurimail.toml || \
  sudo install -o plurimail -g plurimail -m 0600 plurimail.example.toml /etc/plurimail/plurimail.toml

sudo -u plurimail sh -c '
  test -e /srv/plurimail/veri/key && exit 0
  umask 077
  set -C
  head -c 32 /dev/urandom > /srv/plurimail/veri/key
'

sudo -u plurimail nano /etc/plurimail/plurimail.toml
```

[Örnek ayar dosyasındaki](plurimail.example.toml) `data_dir`, `listen` ve `database_url` alanlarını aşağıdaki gibi düzenleyin. `PAROLA` yerine PostgreSQL için belirlediğiniz parolayı yazın. Parolada `@`, `:`, `/` veya `%` gibi karakterler varsa bağlantı adresinde yüzde kodlaması kullanın. Örneğin `@` karakteri `%40` olur. Diğer yedi ayarı örnekteki değerlerle bırakabilirsiniz. [PostgreSQL bağlantı adresi biçimi](https://www.postgresql.org/docs/17/libpq-connect.html#LIBPQ-CONNSTRING-URIS)

```toml
data_dir = "/srv/plurimail/veri"
listen = "127.0.0.1:8787"
database_url = "postgres://plurimail:PAROLA@127.0.0.1:5432/plurimail"
```

Bu dosyadaki `database_url` değerini aşağıdaki komut istediğinde girin. Komut veritabanı tablolarını oluşturur.

```bash
sudo -u plurimail bash -c '
  read -rs -p "PostgreSQL bağlantı adresi: " PLURIMAIL_DATABASE_URL || exit 1
  printf "\n"
  export PLURIMAIL_DATABASE_URL
  exec /usr/local/bin/plurimail-schema
'
```

### Servisi başlatın

İlk açılışı bir terminalde yapabilirsiniz. Operatör dili için `PLURIMAIL_LANG=tr`, `en`, `es`, `de`, `fr` veya `auto` kullanın. Otomatik seçim sırayla `LC_ALL`, `LC_MESSAGES` ve `LANG` değerlerine bakar. Desteklenen dil bulunamazsa İngilizce kullanılır.

```bash
sudo -u plurimail env PLURIMAIL_LANG=tr PLURIMAIL_CONFIG=/etc/plurimail/plurimail.toml /usr/local/bin/plurimail
```

Servis olarak çalıştıracaksanız açık terminal sürecini kapatın. Aşağıdaki örnek systemd içindir. Başka bir servis yöneticisinde aynı kullanıcıyı, çalıştırılacak ikiliyi ve `PLURIMAIL_CONFIG` değişkenini tanımlayın.

```bash
sudo tee /etc/systemd/system/plurimail.service >/dev/null <<'UNIT'
[Unit]
Description=PluriMail
After=network-online.target
Wants=network-online.target

[Service]
User=plurimail
Group=plurimail
WorkingDirectory=/srv/plurimail
Environment=PLURIMAIL_CONFIG=/etc/plurimail/plurimail.toml
Environment=PLURIMAIL_LANG=tr
ExecStart=/usr/local/bin/plurimail
Restart=on-failure
UMask=0077
NoNewPrivileges=true

[Install]
WantedBy=multi-user.target
UNIT

sudo systemctl daemon-reload
sudo systemctl enable --now plurimail
sudo systemctl status plurimail --no-pager
```

Mevcut birim için `sudo systemctl edit plurimail` komutuyla `[Service]` bölümüne `Environment=PLURIMAIL_LANG=tr` ekleyin veya mevcut değeri değiştirin. Ardından `sudo systemctl daemon-reload` ve `sudo systemctl restart plurimail` çalıştırın.

Servis açılmazsa `sudo journalctl -u plurimail -n 50 --no-pager` ile günlüğe bakın. [systemd hizmet tanımları](https://www.freedesktop.org/software/systemd/man/latest/systemd.service.html)

### İlk giriş parolasını oluşturun

Tarayıcı sunucudaysa `http://127.0.0.1:8787/` adresini açın. Başka bir bilgisayardaysanız aşağıdaki komutu **kendi bilgisayarınızda** çalıştırın. `yonetici@sunucu` yerine SSH hesabınızı ve sunucu adresinizi yazın. Komut açıkken bilgisayarınızdaki tarayıcıdan aynı yerel adresi kullanın. Bu yöntem sunucuda çalışan bir SSH hizmeti gerektirir. [OpenSSH bağlantı yönlendirme seçenekleri](https://man.openbsd.org/ssh)

```bash
ssh -N -L 127.0.0.1:8787:127.0.0.1:8787 yonetici@sunucu
```

Kurulum sayfasında PluriMail giriş parolanızı belirleyin ve giriş yapın. Bu parola, PostgreSQL parolasından ve bağlayacağınız posta hesaplarının parolalarından ayrıdır. **Dil → Otomatik** tarayıcının desteklenen tercihini kullanır. Eşleşme yoksa İngilizce açılır. Giriş ekranında veya **Ayarlar → Genel** altında **English**, **Türkçe**, **Español**, **Deutsch** veya **Français** dilini elle seçebilirsiniz. Web tercihi servis sürecinin dilinden bağımsızdır. Ardından sunucuda hazır durumunu denetleyin. İlk parola oluşturulduktan ve servis hazır olduktan sonra komut `204` yazmalı.

```bash
curl -sS -o /dev/null -w '%{http_code}\n' http://127.0.0.1:8787/ready
```

## HTTPS ile dış erişim

İlk yerel girişi tamamladıktan sonra erişimi internete açabilirsiniz. Aşağıdaki örnekte `posta.ornek.com` geçen her yere kendi alan adınızı yazın. DNS’te `A` kaydını sunucunun IPv4 adresine yönlendirin. Örneği IPv4 ile kullanacaksanız alan adında eski bir `AAAA` kaydı kalmamalı. Sunucu veya barındırma panelindeki güvenlik duvarında TCP `80` ve `443` erişilebilir olmalı. PostgreSQL’in `5432` ve PluriMail’in `8787` bağlantı noktalarını yerel erişime ayırın. [Let’s Encrypt HTTP-01 doğrulaması](https://letsencrypt.org/docs/challenge-types/#http-01-challenge) · [Let’s Encrypt ve IPv6](https://letsencrypt.org/docs/ipv6-support/)

<details>
<summary>Nginx ve Certbot örneği — genişletmek için tıklayın</summary>

Bu örnek için Nginx ve Certbot’u paket yöneticinizle kurun ve Nginx’i başlatın. Örnekte Nginx, `/etc/nginx/conf.d/*.conf` dosyalarını `http` bloğu içinde okuyor. Dağıtımınız başka bir dizin kullanıyorsa aşağıdaki dosyayı Nginx’in okuduğu dizine kaydedin. İlk yapılandırma sertifika doğrulama dosyalarını sunar.

```bash
sudo install -d -m 0755 /var/www/plurimail-acme

sudo tee /etc/nginx/conf.d/plurimail.conf >/dev/null <<'NGINX'
server {
    listen 80;
    server_name posta.ornek.com;
    location ^~ /.well-known/acme-challenge/ {
        root /var/www/plurimail-acme;
    }
    location / { return 404; }
}
NGINX

sudo nginx -t && sudo nginx -s reload
sudo certbot certonly --webroot -w /var/www/plurimail-acme --cert-name posta.ornek.com -d posta.ornek.com
```

Sertifikayı aldıktan sonra aynı dosyayı aşağıdaki yapılandırmayla değiştirin. Alan adını sertifika yollarında da düzeltin. IPv6 kaydı kullanacaksanız sunucunun IPv6 erişimini doğrulayın ve ilgili Nginx bloklarına `[::]:80` ile `[::]:443 ssl` dinlemelerini ekleyin. [Certbot webroot kullanımı](https://eff-certbot.readthedocs.io/en/stable/using.html#webroot) · [Nginx HTTPS yapılandırması](https://nginx.org/en/docs/http/configuring_https_servers.html)

```bash
sudo tee /etc/nginx/conf.d/plurimail.conf >/dev/null <<'NGINX'
server {
    listen 80;
    server_name posta.ornek.com;
    location ^~ /.well-known/acme-challenge/ {
        root /var/www/plurimail-acme;
    }
    location / { return 301 https://posta.ornek.com$request_uri; }
}

server {
    listen 443 ssl;
    server_name posta.ornek.com;
    ssl_certificate /etc/letsencrypt/live/posta.ornek.com/fullchain.pem;
    ssl_certificate_key /etc/letsencrypt/live/posta.ornek.com/privkey.pem;

    location / {
        proxy_pass http://127.0.0.1:8787;
        proxy_http_version 1.1;
        proxy_request_buffering off;
        proxy_set_header Host $http_host;
        proxy_set_header X-Forwarded-Proto $scheme;
        proxy_set_header X-Real-IP $remote_addr;
        client_max_body_size 26m;
    }
}
NGINX

sudo nginx -t && sudo nginx -s reload
```

Bu örnekte Nginx, PluriMail’e `127.0.0.1` üzerinden bağlanır. Giriş denemelerinin tarayıcının IP adresine göre sayılması için `PLURIMAIL_TRUSTED_PROXY_IP=127.0.0.1` değişkenini servise verin. systemd kullanıyorsanız aşağıdaki dosyayı ekleyin. **Ayarlar** ekranında ek sınırını yükseltirseniz Nginx’in `client_max_body_size` değerini de buna göre değiştirin.

```bash
sudo install -d /etc/systemd/system/plurimail.service.d
sudo tee /etc/systemd/system/plurimail.service.d/ters-vekil.conf >/dev/null <<'UNIT'
[Service]
Environment=PLURIMAIL_TRUSTED_PROXY_IP=127.0.0.1
UNIT
sudo systemctl daemon-reload
sudo systemctl restart plurimail

sudo install -d /etc/letsencrypt/renewal-hooks/deploy
sudo tee /etc/letsencrypt/renewal-hooks/deploy/nginx-reload >/dev/null <<'SH'
#!/bin/sh
nginx -s reload
SH
sudo chmod 0755 /etc/letsencrypt/renewal-hooks/deploy/nginx-reload
sudo certbot renew --dry-run
```

Certbot paketiniz `certbot.timer` sağlıyorsa `sudo systemctl enable --now certbot.timer` ile etkinleştirin. Başka bir zamanlayıcı kullanıyorsanız `certbot renew` komutunu düzenli çalıştırın. Yukarıdaki betik sertifika yenilendiğinde Nginx’i yeniden yükler. Son olarak `https://posta.ornek.com/` üzerinden giriş yapın ve `/ready` yolunun `204` verdiğini kontrol edin. [Certbot sertifika yenilemesi](https://eff-certbot.readthedocs.io/en/stable/using.html#renewing-certificates)

</details>

## Posta hesabı ekleme

**Hesap ekle** ekranına tam e-posta adresinizi yazın ve **Sunucuları bul** düğmesine basın. Sağlayıcı uygulama parolası istiyorsa o parolayı kullanın. Otomatik bulunan ayarlar eksikse **Gelişmiş sunucu ayarları** bölümüne sağlayıcınızın IMAP ve SMTP bilgilerini girin. Yalnız okumak istediğiniz hesaplarda **Yalnızca posta al** seçeneğini kullanabilirsiniz. Sunucunuzun DNS’e, HTTPS’e ve sağlayıcının IMAP ile SMTP bağlantı noktalarına çıkabilmesi gerekir.

### Sunucu sürümünde Google, Microsoft ve Yandex bağlantısı

OAuth ile bağlanmak için sağlayıcıda bu kurulumunuza ait bir uygulama kaydı açın. **Ayarlar → Posta sağlayıcıları** ekranında görünen dönüş adresini sağlayıcıya aynen kaydedin. Örnekte bu adres `https://posta.ornek.com/oauth/callback`. İstemci kimliği ve sırrını aynı PluriMail ekranında kaydedin. Sonra **Hesap ekle** ekranından sağlayıcıyla bağlanıp posta hesabınıza izin verin.

- **Gmail** için Google Auth Platform’da **Web application** kaydı açın. Dönüş adresini **Authorized redirect URIs** alanına girin. **Data Access** bölümüne `https://mail.google.com/` kapsamını ekleyin. Kişisel hesapta uygulama **External** ve **Testing** durumundaysa posta hesabınızı **Test users** listesine ekleyin. Bu durumda Gmail yenileme belirtecinin süresi yedi gündür. [Google OAuth kurulumu](https://developers.google.com/identity/protocols/oauth2/web-server) · [Gmail posta kapsamı](https://developers.google.com/workspace/gmail/imap/xoauth2-protocol) · [Yenileme belirtecinin süresi](https://developers.google.com/identity/protocols/oauth2#expiration)
- **Outlook ve Microsoft 365** için Microsoft Entra’da bir uygulama kaydı açın. Outlook.com kullanıyorsanız kişisel Microsoft hesaplarını destekleyen hesap türünü seçin. **Web** platformuna dönüş adresini ekleyin ve istemci sırrı oluşturun. PluriMail posta için `IMAP.AccessAsUser.All`, gönderim için `SMTP.Send`, oturum yenilemek için `offline_access` ister. Outlook.com ayarlarında IMAP’i açın. Kurum hesabında IMAP ve SMTP AUTH izinlerini yöneticinizle kontrol edin. [Microsoft uygulama kaydı](https://learn.microsoft.com/en-us/entra/identity-platform/quickstart-register-app) · [Microsoft posta izinleri](https://learn.microsoft.com/en-us/exchange/client-developer/legacy-protocols/how-to-authenticate-an-imap-pop-smtp-application-by-using-oauth)
- **Yandex Mail** için Yandex OAuth’ta **Web services** kaydı açın. Dönüş adresini ekleyin ve `mail:imap_full` ile gönderim için `mail:smtp` izinlerini seçin. Yandex Mail’in **E-posta istemcileri** ayarlarında IMAP ve OAuth erişimini açın. [Yandex uygulama kaydı](https://yandex.com/dev/id/doc/en/register-auth) · [Yandex posta izinleri](https://yandex.ru/support/yandex-360/business/mail/ru/web/security/oauth.html)

OAuth dönüşü başarısızsa tarayıcıdaki adresi, PluriMail ayarını ve sağlayıcı kaydını karşılaştırın. `https`, alan adı, varsa bağlantı noktası ve `/oauth/callback` yolu üçünde de aynı olmalı. İzin süresi dolan hesaplar için **Ayarlar → Hesaplar → Yeniden bağlan** üzerinden tekrar izin verin.

### Bağlantıdan sonra

Eşleme gereken klasörler için **Ayarlar → Klasörler** ekranını kullanın. Gelen Kutusu eşlemesi tamamlanınca yeni iletiler listelenmeye başlar. İki veya daha fazla hesap bağladığınızda **Tüm Gelen Kutuları** bunları tek listede gösterir. Tek hesabın klasörlerini görmek için sol panelden o hesabı seçin.

Yönlendirilmiş postayı ilgili adresten yanıtlamak için **Ayarlar → Gönderim adresleri** ekranında adresi o posta kutusuna bağlayın. İleti yazarken **Kimden** alanından kullanacağınız adresi seçin.

### Takıldığınızda

- `/ready` ilk giriş parolasını oluşturmadan önce `503` verir. Sonrasında da `503` görürseniz `sudo journalctl -u plurimail -n 50 --no-pager` ile veritabanı bağlantısını, şema kurulumunu ve `key` dosyasının okunabildiğini kontrol edin.
- Nginx `502` döndürüyorsa sunucuda `curl -I http://127.0.0.1:8787/ready` ve `sudo systemctl status plurimail` ile uygulamanın çalıştığını kontrol edin.
- Hesap bağlıyken Gelen Kutusu boş görünüyorsa klasör eşlemesine bakın. Posta sunucusu kimlik doğrulamayı reddediyorsa adresi, uygulama parolası gerekip gerekmediğini ve sağlayıcıdaki IMAP/SMTP izinlerini kontrol edin.

## Güvenlik ve gizlilik

| Konu | PluriMail’deki uygulama |
| --- | --- |
| Giriş parolası | Argon2id ile özetlenir. |
| Posta parolaları ve OAuth sırları | Uygulama anahtarıyla AES-256-GCM kullanılarak şifrelenir. |
| Sunucu oturumu | Süreç belleğinde tutulur ve 12 saat geçerlidir. |
| Masaüstü oturumu | Aynı profil yeniden açıldığında devam eder. **Oturumu kapat** oturum kaydını kaldırır. |
| Uzak görseller | İlk okumada kapalıdır; yalnızca açık ileti için yüklenir. |
| Posta verisi | Bağlı hesaplar, klasörler, künyeler, gövdeler ve arama metni kurulumun PostgreSQL veritabanındadır. Mektup sağlayıcıda kalır. |
| Yedek | PostgreSQL dökümü, anahtar, varsa kasa/OAuth ayarı ve kuyruk dosyaları birlikte saklanır. |

## Yedekleme ve yükseltme

Aşağıdaki servis komutları systemd örneğine ait. Başka bir servis yöneticisi kullanıyorsanız PluriMail’i onun komutlarıyla durdurup başlatın.

### Yedek alın

```bash
sudo -u plurimail env PLURIMAIL_CONFIG=/etc/plurimail/plurimail.toml \
  /usr/local/bin/plurimail --backup
```

Komut, oluşturduğu yedek dizininin yolunu gösterir. Bu kurulumda dizin `/srv/plurimail/veri/backup/` altındadır. Yedeği bir bütün olarak alın. PostgreSQL dökümü, kasa anahtarı, varsa OAuth ayarları ve gönderim kuyruğu birlikte geri yüklenir. `/etc/plurimail/plurimail.toml` dosyasının da korumalı bir kopyasını ayrı saklayın.

### Şema 11’den 14’e yükseltin

v0.0.18 şema 14 kullanır. Bakımdan önce doğrulanmış Linux sunucu arşivini hazırlayın veya v0.0.18 etiketini kaynaktan derleyin. Yükseltme komutlarını aynı Bash oturumunda çalıştırın. Arşiv dizininde aşağıdaki yolları tanımlayın. Kaynaktan derlediyseniz `target/release/plurimail` ve `target/release/examples/schema` dosyalarının tam yollarını kullanın.

```bash
plurimail_new="$PWD/plurimail"
plurimail_schema_new="$PWD/plurimail-schema"
```

Etkin kurulumun şema 11’de olduğunu doğrulayın. Yeni web isteklerini durdurun ve devam eden gönderimlerin sonuçlanmasını bekleyin. Bu adım servisi durdurup veriyi yedeklemeden önce korumalı ve benzersiz bir geri dönüş dizini oluşturur. Komutların yazdırdığı iki yolu kaydedin. Bir deneme servis ayarı veya ikililer değiştikten sonra yarıda kalırsa yeni denemeye başlamadan önce ilk geri dönüş dizinini kullanın.

```bash
backup_dir=
rollback_dir=$(sudo mktemp -d /root/plurimail-onceki.XXXXXXXX) &&
sudo install -m 0755 /usr/local/bin/plurimail "$rollback_dir/plurimail" &&
sudo install -m 0755 /usr/local/bin/plurimail-sema "$rollback_dir/plurimail-sema" &&
sudo install -m 0600 /etc/plurimail/plurimail.toml "$rollback_dir/plurimail.toml" &&
printf '%s\n' "$rollback_dir" &&
sudo systemctl stop plurimail &&
backup_dir=$(sudo -u plurimail env PLURIMAIL_CONFIG=/etc/plurimail/plurimail.toml \
  /usr/local/bin/plurimail --yedek) &&
printf '%s\n' "$backup_dir"
```

Eski veritabanını ve veri dizinini geri dönüş için saklayın. `plurimail_v0018` adlı boş veritabanını ve ayrı ayar dosyasını oluşturun. Düzenleyicide `database_url` değerini yeni veritabanına, `data_dir` değerini üst dizini servis hesabına yazılabilir olan yeni ve boş bir yola yönlendirin. Bağlantı adresini örnek ayardaki gibi tek satırda çift tırnak içinde yazın.

```bash
upgrade_conf=
sudo -u postgres createdb --owner=plurimail plurimail_v0018 &&
upgrade_conf=$(sudo -u plurimail mktemp /etc/plurimail/plurimail.14.XXXXXXXX.toml) &&
sudo install -o plurimail -g plurimail -m 0600 \
  /etc/plurimail/plurimail.toml "$upgrade_conf" &&
sudo -u plurimail nano "$upgrade_conf"
```

Yeni ayardaki iki hedefi doğruladıktan sonra devam edin. Önceki ikili yedeği boş hedefe geri yükler. Yeni şema aracı bağlantı adresini aynı ayardan alır ve geçişten önce örnekteki veritabanı adını doğrular. İkililer ve etkin ayar, geri yükleme ile şema geçişi başarılı olunca değiştirilir.

```bash
test -n "${upgrade_conf:-}" && test -n "${backup_dir:-}" &&
sudo -u plurimail env PLURIMAIL_CONFIG="$upgrade_conf" \
  /usr/local/bin/plurimail --yedekten-don "$backup_dir" &&
sudo install -m 0755 "$plurimail_schema_new" /usr/local/bin/plurimail-schema-v0.0.18 &&
sudo -u plurimail bash -s -- "$upgrade_conf" <<'SCHEMA' &&
db_url=$(sed -nE 's/^[[:blank:]]*database_url[[:blank:]]*=[[:blank:]]*"([^"]+)"[[:blank:]]*$/\1/p' "$1") || exit 1
case "$db_url" in
  postgres://*/plurimail_v0018|postgresql://*/plurimail_v0018) ;;
  *) printf '%s\n' 'Yükseltme ayarındaki database_url değerini plurimail_v0018 veritabanı için tek satırda yazın.' >&2; exit 1 ;;
esac
PLURIMAIL_DATABASE_URL="$db_url" exec /usr/local/bin/plurimail-schema-v0.0.18
SCHEMA
sudo install -m 0755 "$plurimail_new" /usr/local/bin/plurimail &&
sudo install -m 0755 /usr/local/bin/plurimail-schema-v0.0.18 /usr/local/bin/plurimail-schema &&
sudo install -o plurimail -g plurimail -m 0600 \
  "$upgrade_conf" /etc/plurimail/plurimail.toml &&
sudo systemctl start plurimail
```

`/ready` yanıtı `204` olana kadar bekleyin. Dış erişimi açmadan önce giriş, hesaplar ve klasörleri doğrulayın.

```bash
curl -sS -o /dev/null -w '%{http_code}\n' http://127.0.0.1:8787/ready
```

### Önceki sürüme dönün

Servis durdurulmadan önce yazdırılan geri dönüş dizinini kullanın. İnceleme için yeni hedefteki veriyi saklayın. Yeni servis posta işlediyse eski kuyruğu yeniden çalıştırmadan önce gönderim ve IMAP işlemlerini inceleyin. Komutlar servisi durdurup özgün ikilileri ve ayarı geri almadan önce saklanan dosyaları denetler.

```bash
read -r -p 'Kaydedilen geri dönüş dizini ' rollback_dir &&
test -n "$rollback_dir" &&
sudo test -f "$rollback_dir/plurimail" &&
sudo test -f "$rollback_dir/plurimail-sema" &&
sudo test -f "$rollback_dir/plurimail.toml" &&
sudo systemctl stop plurimail &&
sudo install -m 0755 "$rollback_dir/plurimail" /usr/local/bin/plurimail &&
sudo install -m 0755 "$rollback_dir/plurimail-sema" /usr/local/bin/plurimail-sema &&
sudo install -o plurimail -g plurimail -m 0600 \
  "$rollback_dir/plurimail.toml" /etc/plurimail/plurimail.toml &&
sudo systemctl start plurimail
```

Dış erişimi yeniden açmadan önce önceki serviste giriş ve `/hazir` denetimini tekrarlayın.

```bash
curl -sS -o /dev/null -w '%{http_code}\n' http://127.0.0.1:8787/hazir
```

### Yedeği geri yükleyin

Yedeğin şemasıyla uyumlu PluriMail sürümünü kullanın. İstendiğinde tamamlanmış yedek dizininin yolunu girin. Düzenleyicide `database_url` değerini yeni `plurimail_geri` veritabanına, `data_dir` değerini `/srv/plurimail/geri-veri` gibi yeni ve boş bir yola yönlendirin. Üst dizin servis hesabına yazılabilir olmalı. Hedefte anahtar ve şema oluşturmadan devam edin. Komutlar eski ayarı benzersiz ve korumalı bir yola kaydeder. Geri yükleme başarılı olunca yeni ayar etkinleşir.

```bash
read -r -p 'Tamamlanmış yedek dizini ' backup_dir &&
test -n "$backup_dir" &&
sudo systemctl stop plurimail &&
sudo -u postgres createdb --owner=plurimail plurimail_geri &&
restore_conf=$(sudo -u plurimail mktemp /etc/plurimail/plurimail.geri.XXXXXXXX.toml) &&
sudo install -o plurimail -g plurimail -m 0600 \
  /etc/plurimail/plurimail.toml "$restore_conf" &&
sudo -u plurimail nano "$restore_conf" &&
previous_conf=$(sudo mktemp /root/plurimail-ayar-onceki.XXXXXXXX.toml) &&
sudo install -m 0600 /etc/plurimail/plurimail.toml "$previous_conf" &&
printf '%s\n' "$previous_conf" &&
sudo -u plurimail env PLURIMAIL_CONFIG="$restore_conf" \
  /usr/local/bin/plurimail --restore "$backup_dir" &&
sudo install -o plurimail -g plurimail -m 0600 \
  "$restore_conf" /etc/plurimail/plurimail.toml &&
sudo systemctl start plurimail
```

Eski hedefleri devreden çıkarmadan önce giriş, hesaplar ve klasörleri doğrulayın.

## Lisans

PluriMail [GNU Affero Genel Kamu Lisansı v3](LICENSE) (`AGPL-3.0-only`) ile yayımlanır. [Telif bildirimi ve kaynak atfı koşulları](NOTICE.md) · [Ad ve logo kullanım kuralları](TRADEMARKS.md)
