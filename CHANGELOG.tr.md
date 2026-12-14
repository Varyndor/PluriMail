# Sürüm notları

[English](CHANGELOG.md) · [Español](CHANGELOG.es.md) · [Deutsch](CHANGELOG.de.md) · [Français](CHANGELOG.fr.md)

## v0.0.18

- Web ve masaüstü uygulamalarına, Windows kurucusuna, Linux başlatıcısına ve sunucu araçlarına İngilizce, Türkçe, İspanyolca, Almanca ve Fransızca eklendi. Otomatik seçim tarayıcı veya işletim sistemi tercihini kullanır. Eşleşme yoksa İngilizce açılır.
- Posta kutusu etiketleri, tarihler, sayaçlar ve işlem sonuçları yerelleştirildi. Posta içeriği ve sunucu klasör kimlikleri korundu.
- Linux sunucu arşivine beş dilde kılavuz ve sürüm geçmişi eklendi. Site ve demo dil seçimi aynı beş dili kapsar.

Bu sürüm şema 14 kullanır. Şema 11’deki kurulumlarda [sunucu yükseltme kılavuzunu](README.tr.md#şema-11den-14e-yükseltin) veya masaüstü profil bakımını kullanın.

## v0.0.17

Windows ve Linux masaüstünde Google, Microsoft ve Yandex için kendi OAuth uygulama kaydınızı **Ayarlar → Posta sağlayıcıları** ekranından girebilirsiniz.

- **Hesap ekle** ve **Yeniden bağlan** işlemleri kaydettiğiniz sağlayıcı bilgilerini kullanır.
- Sağlayıcıya girilecek dönüş adresi ayar ekranında gösterilir ve kopyalanabilir.
- Masaüstü OAuth ayarları profil yedeğine eklenir. Yedekten gelen web izinleri kendi sağlayıcı kayıtlarını kullanmaya devam eder.
- Debian 13 ve Ubuntu 24.04 LTS için tek **Linux Desktop (.deb)** paketi yayımlanır. **Windows Desktop (.exe)** ve Linux sunucu arşiviyle birlikte her paket için bir SHA-256 dosyası sağlanır.

## v0.0.16

- Windows x64, Debian 13 amd64, Ubuntu 24.04 amd64 ve Linux x86_64 sunucu dağıtımlarının dosya adları ve sağlama toplamları belgelendi.
- Kuruculara PluriMail lisans bildirimleri eklendi. Linux sunucu arşivi kaynak commit ve şema gereksinimini kaydeder.
- Kurulum kılavuzu ve hızlı posta görünümünde **Dışa aktar** bağlantısı geri getirildi.

## v0.0.15

Windows sürüm sayfasında uygulama ikilisi yayımlandı. Kurucular ve Linux sunucu arşivi bu sürümde yayımlanmadı.

- Windows x64, Debian 13 amd64 ve Ubuntu 24.04 amd64 için masaüstü uygulaması eklendi. Kurucu, masaüstü için gereken PostgreSQL bileşenini içerir.
- Masaüstünde ilk kurulumdan sonra posta kutusu açılır. Aynı profil yeniden açıldığında oturum sürer. **Oturumu kapat** bir sonraki açılışta parola sorulmasını sağlar.
- Pencere kapalıyken posta eşitlenebilir. Uygulama, işletim sistemi oturumu açılınca otomatik başlatılabilir.
- Uygulama menüsünden yedek alınabilir, yedek yeni bir profile geri yüklenebilir ve önceki profile dönülebilir.

Sunucu kurulumu için şema gereksinimi 11. Masaüstü uygulaması kendi profilinin şemasını ilk açılışta hazırlar.

## v0.0.14

- Seçilen iletiler ve klasörün tamamı okundu veya okunmadı olarak işaretlenebilir. **Tüm Gelen Kutuları** görünümünde klasör işlemi eşlenmiş gelen kutularını kapsar.
- Arama, **Görünüm** ve **Klasör işlemleri** konu listesiyle hizalanır. **Bu sayfayı seç** ve seçili ileti işlemleri listenin altındadır.
- Klasör işlemleri ve kalıcı silme onayları PluriMail içinde açılır. **Vazgeç** ve `Esc` onayı kapatır.

Şema gereksinimi adım 11. Daha eski bir şemayla çalışan kurulumlarda veritabanını yedekleyin ve paketteki `plurimail-sema` aracını çalıştırın.

## v0.0.13

- Sol paneldeki **Hesaplar → Sırala** ile hesapların sırası kaydedilebilir.
- Yeni hesaplarda tek bir seçilebilir sunucu klasörüne karşılık gelen standart roller otomatik eşlenir.
- Mevcut IMAP klasörleri PluriMail’de yeni yerel adlarla eşlenebilir.

Güncellemeden önce veritabanınızı yedekleyin ve bu paketteki plurimail-sema aracıyla 10. ve 11. şema adımlarını uygulayın.

## v0.0.12

- Windows Live, Hotmail ve Outlook.com hesapları kişisel Microsoft giriş adresini kullanıyor.

## v0.0.11

- Masaüstünde ileti listesi genişletildi. Filtreler ve sıralama aynı satırda yer alıyor, dar ekranlarda alt satıra geçiyor.
- Posta kutusunda gezinirken oturum sona ererse giriş sayfası açılıyor.

## v0.0.10

- Birden fazla IMAP ve SMTP hesabı için ortak gelen kutusu, arama, okunmamış ve yıldızlı filtreleri, sıralama ve sayfalama.
- Google, Microsoft ve Yandex için OAuth bağlantısı ile posta ve uygulama parolasıyla hesap bağlama.
- Hesap ayarları, sunucu klasörlerini eşleme, gönderim adresleri ve yönlendirilmiş postaya kaynak kutudan yanıt verme.
- Dosya ekleri, taslaklar, gönderim kuyruğu, verilerin yedeklenmesi ve tarayıcıdaki posta işlemleri.
- Kendi sunucunda derleme, kurulum, hesap bağlama ve yedekleme kılavuzu.
