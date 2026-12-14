# PluriMail

`v0.0.18` · [English](README.md) · [Türkçe](README.tr.md) · [Español](README.es.md) · [Français](README.fr.md) · [Changelog](CHANGELOG.de.md) · [Lizenz](LICENSE) · [Offizielle Website](https://plurimail.com/)

PluriMail ist ein kostenloser Open-Source-E-Mail-Client, der Ihre vorhandenen E-Mail-Konten in einem Posteingang zusammenführt. Installieren Sie ihn unter Windows oder Linux oder betreiben Sie ihn auf Ihrem eigenen Linux-Server, um ihn im Browser zu nutzen.

| Abschnitt | Inhalt |
| --- | --- |
| [System](#system) | Komponenten und Betriebsgrenzen |
| [Funktionen](#funktionen) | Gemeinsamer Posteingang, Ordner, Suche, Verfassen und Senden |
| [Desktop-Installation](#desktop-installation) | Windows- und Linux-Pakete, erster Start und Sicherungen |
| [Funktionsweise](#funktionsweise) | IMAP-Synchronisierung, PostgreSQL und die SMTP-Warteschlange |
| [Voraussetzungen](#voraussetzungen) | Vorgefertigte Pakete und Erstellung aus dem Quellcode |
| [Installation auf einem Linux-Server](#installation-auf-einem-linux-server) | Datenbank, Konfiguration, systemd und erste Anmeldung |
| [Externer Zugriff über HTTPS](#externer-zugriff-über-https) | Reverse-Proxy und TLS |
| [E-Mail-Konto hinzufügen](#e-mail-konto-hinzufügen) | Passwort- und OAuth-Verbindungen |
| [Sicherheit und Datenschutz](#sicherheit-und-datenschutz) | Verschlüsselung, Sitzungen und Datenspeicherung |
| [Sichern, aktualisieren und wiederherstellen](#sichern-aktualisieren-und-wiederherstellen) | Geschützte Sicherungen, Schema-Aktualisierungen und Rollback |

## System

PluriMail ist eine einzelne Rust-Anwendung. Axum stellt HTTP bereit, Tokio führt Hintergrundaufgaben aus und SQLx greift auf PostgreSQL zu. Die schnelle Postfachansicht verwendet React und TypeScript. Vite baut sie zu Assets, die die Rust-Binärdatei ausliefert. Ein vorgefertigtes Paket enthält diese Assets.

Jede Installation dient genau einem Benutzer. Die Zustellung und die Speicherung der Post erfolgen weiterhin bei Ihrem E-Mail-Anbieter. PluriMail verbindet sich über IMAP und SMTP. Fortlaufendes Speichern von Entwürfen, Offline-Lesen und Desktop-Benachrichtigungen gehören nicht zum aktuellen Funktionsumfang.

## Funktionen

- Bei zwei oder mehr Konten öffnet sich standardmäßig **Alle Posteingänge**. Jede Zeile zeigt das Konto, aus dem sie stammt. Zähler ungelesener Nachrichten, Sortierung und Paginierung gelten für die gesamte Auswahl.
- Verbinden Sie ein Konto mit einem E-Mail- oder App-Passwort, ermitteln Sie die Servereinstellungen über die E-Mail-Adresse oder nutzen Sie OAuth von Google, Microsoft oder Yandex. **Konten → Neu anordnen** ändert die Reihenfolge der Konten.
- Sechs integrierte lokale Ordner stehen zur Verfügung. Bei der ersten Verbindung wird eine Standardrolle zugeordnet, wenn der Server genau einen auswählbaren Ordner dafür bereitstellt. Über **Einstellungen → Ordner** ordnen Sie vorhandene IMAP-Ordner lokalen Namen zu.
- Durchsuchen Sie Absender, Betreff, Vorschau und gespeicherten Nachrichtentext. Filtern Sie ungelesene oder markierte Nachrichten und sortieren Sie nach Datum, Absender oder Betreff. Jede Seite enthält bis zu 50 Nachrichten.
- Externe Bilder sind zunächst blockiert. Anhänge werden bei Bedarf über IMAP abgerufen. Verfassen Sie formatierte Nachrichten, fügen Sie Signaturen hinzu, speichern Sie Entwürfe und entfernen Sie beim Weiterleiten die ursprünglichen Anhänge.
- Konfigurieren Sie eine Sendeadresse für weitergeleitete Post. PluriMail füllt **Von** aus, wenn ein vertrauenswürdiger Zustellheader genau einer konfigurierten Adresse entspricht.
- Die SMTP-Zustellung und die Kopie in **Gesendet** haben getrennte Status. Nachrichten mit unbestätigter Zustellung bleiben zur Prüfung verfügbar.

## Funktionsweise

Beim Start prüft PluriMail seinen Zugangsdatenspeicher, stellt die Warteschlange für ausgehende Nachrichten wieder her und startet die Kontoaufgaben zeitlich versetzt. Beim ersten Aufruf rendert es das Hauptpostfach und aktualisiert beim Navigieren die Liste, die Nachrichtenansicht oder die Ordner. Die schnelle Ansicht unter `/uygulama` liest gespeicherte Post über HTTP.

Jedes Konto hat eine IMAP-Aufgabe. Sie wartet im IDLE-Zustand im Posteingang und synchronisiert den Posteingang vor den anderen ausgewählten Ordnern. Sie speichert Kopfzeilen in Stapeln von 128 und ruft fehlende Nachrichtentexte in Runden von acht ab, wobei die geöffnete Nachricht Vorrang hat. PluriMail verwendet CONDSTORE für Flag-Änderungen, QRESYNC und VANISHED für entfernte UIDs sowie MOVE, UIDPLUS und COPYUID für Verschiebungen, wenn der Server sie unterstützt.

PostgreSQL übernimmt Suche, Filter, Sortierung und Paginierung. Konto, Ordner, UIDVALIDITY und UID identifizieren jede Nachricht.

## Desktop-Installation

Beziehen Sie das Paket für Ihr Betriebssystem und die zugehörige `.sha256`-Datei aus dem [Release v0.0.18](https://github.com/Varyndor/PluriMail/releases/tag/v0.0.18).

### Windows Desktop (.exe)

Für Windows 10 22H2 und Windows 11 (x64) laden Sie den [Windows-Installer](https://github.com/Varyndor/PluriMail/releases/download/v0.0.18/PluriMail_0.0.18_windows-desktop_x64-setup.exe) und die zugehörige [SHA-256-Datei](https://github.com/Varyndor/PluriMail/releases/download/v0.0.18/PluriMail_0.0.18_windows-desktop_x64-setup.exe.sha256) herunter. Öffnen Sie **PluriMail** nach der Installation über das Startmenü.

### Linux Desktop (.deb)

Verwenden Sie dasselbe Paket unter Debian 13 und Ubuntu 24.04 LTS (amd64). Laden Sie das [Linux-Desktop-Paket](https://github.com/Varyndor/PluriMail/releases/download/v0.0.18/PluriMail_0.0.18_linux-desktop_amd64.deb) und die zugehörige [SHA-256-Datei](https://github.com/Varyndor/PluriMail/releases/download/v0.0.18/PluriMail_0.0.18_linux-desktop_amd64.deb.sha256) herunter.

Öffnen Sie es mit Ihrem Paketmanager oder verwenden Sie APT im Download-Verzeichnis.

```bash
sudo apt install ./PluriMail_0.0.18_linux-desktop_amd64.deb
```

### Erster Start und Sprache

Das Desktop-Paket enthält PostgreSQL. Legen Sie beim ersten Start Ihr Anmeldepasswort für PluriMail fest und wählen Sie dann **Konto hinzufügen**. Verwenden Sie das E-Mail- oder App-Passwort, das Ihr Anbieter akzeptiert.

**Desktop → Sprache** bietet **Automatisch**, **English**, **Türkçe**, **Español**, **Deutsch** und **Français**. Automatisch verwendet eine unterstützte Sprache des Betriebssystems, andernfalls Englisch. Änderungen gelten nach **Desktop → PluriMail beenden** und erneutem Öffnen. Wenn **Im Hintergrund ausführen** aktiviert ist, läuft die Synchronisierung nach dem Schließen des Fensters weiter. Der Windows-Installer hat eine eigene Sprachauswahl. **PluriMail bei der Anmeldung starten** steuert den automatischen Start.

Sichern Sie das Profil vor der Aktualisierung über **Datei → Sichern**. Installieren Sie das neue Paket mit demselben Betriebssystemkonto. Wenn PluriMail Sie zum Aktualisieren des Profils auffordert, verwenden Sie **Datei → Profil aktualisieren**. Zum Wiederherstellen verwenden Sie **Datei → Aus Sicherung wiederherstellen**. Ein Profil aus einer anderen Installation verlangt beim ersten Mal sein eigenes Anmeldepasswort.

<a name="desktop-oauth"></a>
### Desktop-Konto mit OAuth verbinden

Erstellen Sie beim Anbieter eine Anwendungsregistrierung. Kopieren Sie die lokale Callback-URL aus **Einstellungen → E-Mail-Anbieter** in die Anbieterregistrierung. Speichern Sie die Client-ID und, falls der Anbieter es verlangt, das Client-Secret.

- **Google** verwendet eine Registrierung als **Desktop app** mit dem Bereich `https://mail.google.com/`. Fügen Sie Ihr Konto zu **Test users** hinzu, wenn der Zustimmungsbildschirm auf **Testing** steht. [Google Desktop-OAuth](https://developers.google.com/identity/protocols/oauth2/native-app)
- **Microsoft** verwendet die Plattform **Mobile and desktop applications** in Microsoft Entra. Wählen Sie für ein persönliches Outlook-Konto einen Kontotyp, der persönliche Microsoft-Konten unterstützt. [Microsoft-Weiterleitungs-URIs](https://learn.microsoft.com/en-us/entra/identity-platform/reply-url)
- **Yandex** verwendet **For user authorization → Web services**. Speichern Sie das Client-Secret und erlauben Sie `mail:imap_full` für den Postzugriff und `mail:smtp` für das Senden. [Yandex-Anwendungsregistrierung](https://yandex.com/dev/id/doc/en/register-auth)

Öffnen Sie **Konto hinzufügen** oder **Einstellungen → Konten → Erneut verbinden** und erteilen Sie die Berechtigung im Systembrowser.

[Türkçe masaüstü OAuth kılavuzu](README.tr.md#masaüstünde-oauth-ile-hesap-bağlama) · [Guía de OAuth de escritorio en español](README.es.md#desktop-oauth) · [Deutsche Desktop-OAuth-Anleitung](README.de.md#desktop-oauth) · [Guide OAuth de bureau en français](README.fr.md#desktop-oauth)

## Voraussetzungen

| Aufgabe | Voraussetzungen |
| --- | --- |
| Die vorgefertigte Server-Binärdatei ausführen | Ein kompatibles Linux-x86_64-System, dessen Laufzeitbibliotheken und System-CA-Zertifikate, eine erreichbare PostgreSQL-Datenbank, eine Anwendungskonfiguration und ein Browser. |
| Das Datenbankschema initialisieren oder aktualisieren | Die passende ausführbare Datei `plurimail-schema` und eine PostgreSQL-Rolle, die Eigentümerin der Zieldatenbank ist und Tabellen anlegen darf. Diese Anleitung verwendet PostgreSQL 17. |
| Aus dem Quellcode bauen | Rust und Cargo 1.100.0, Node.js und npm, ein C-Compiler und Linker, CMake, `pkg-config` und OpenSSL-Header. Verwenden Sie Git, um das Repository zu klonen. |
| Einen Server sichern und wiederherstellen | Die PostgreSQL-Clientbefehle `pg_dump`, `pg_restore` und `psql`. |

Die Frontend-Lockdatei erlaubt Node.js 20.19 oder neuer innerhalb von 20.x, 22.13 oder neuer innerhalb von 22.x sowie 23.5 oder neuer, wenn das optionale WASM-Backend installiert ist. Verwenden Sie für den Build eine unterstützte Node.js-Version. Die Beispiele verwenden die Cargo- und npm-Lockdateien.

### Laufzeitbibliotheken unter Linux

Führen Sie `ldd ./plurimail` aus, um zu sehen, welche Bibliotheken die Binärdatei benötigt. Installieren Sie fehlende Bibliotheken mit dem Paketmanager Ihrer Distribution. Die OpenSSL-Laufzeitversionen hängen von der Build-Umgebung ab. Wenn Sie eine Binärdatei für eine andere Linux-Umgebung benötigen, bauen Sie sie aus dem Quellcode in dieser Umgebung.

## Installation auf einem Linux-Server

Installieren und starten Sie PostgreSQL mit den Paketen Ihrer Distribution. Die Beispiele verwenden Bash und `sudo`. Der Dienst läuft unter einem eigenen Betriebssystemkonto.

### Vorgefertigtes Linux-Serverpaket installieren

Legen Sie das [Linux-Serverarchiv](https://github.com/Varyndor/PluriMail/releases/download/v0.0.18/PluriMail-v0.0.18-linux-x86_64.tar.gz) und die zugehörige [SHA-256-Datei](https://github.com/Varyndor/PluriMail/releases/download/v0.0.18/PluriMail-v0.0.18-linux-x86_64.tar.gz.sha256) im selben Verzeichnis ab. Das Archiv ist für Linux x86_64 vorgesehen. Prüfen und entpacken Sie es und installieren Sie dann beide Binärdateien.

```bash
sha256sum --check PluriMail-v0.0.18-linux-x86_64.tar.gz.sha256 &&
tar -xzf PluriMail-v0.0.18-linux-x86_64.tar.gz &&
cd PluriMail-v0.0.18-linux-x86_64 &&
sudo install -m 0755 plurimail /usr/local/bin/plurimail &&
sudo install -m 0755 plurimail-schema /usr/local/bin/plurimail-schema
```

Fahren Sie mit [der Datenbank und Konfiguration](#datenbank-und-konfiguration-vorbereiten) fort.

### Aus dem Quellcode bauen

Installieren Sie die Build-Werkzeuge, Node.js, npm, Git, `curl` und das System-CA-Bundle. Installieren Sie die Rust-Toolchain in Ihrem eigenen Benutzerkonto. [Rust-Installation](https://rust-lang.org/install/)

```bash
curl --proto '=https' --tlsv1.2 -fsSL https://sh.rustup.rs | \
  sh -s -- -y --profile minimal --default-toolchain 1.100.0
. "$HOME/.cargo/env"

rustc +1.100.0 --version
node --version
npm --version
```

Klonen Sie das Release-Tag und bauen Sie zuerst das Frontend und dann die Rust-Binärdatei. Verwenden Sie `sudo`, wenn Sie die Ergebnisse installieren.

```bash
cd "$HOME"
git clone --branch v0.0.18 --single-branch https://github.com/Varyndor/PluriMail.git plurimail-kaynak
cd plurimail-kaynak
(cd web && npm ci && npm run build)
cargo +1.100.0 build --release --locked -p plurimail --bins --examples

sudo install -m 0755 target/release/plurimail /usr/local/bin/plurimail
sudo install -m 0755 target/release/examples/schema /usr/local/bin/plurimail-schema
```

### Datenbank und Konfiguration vorbereiten

Das Beispiel setzt voraus, dass das PostgreSQL-Betriebssystemkonto `postgres` heißt. Wenn Sie eine entfernte Datenbank verwenden, legen Sie Rolle und Datenbank dort an. Der erste Befehl fragt nach dem PostgreSQL-Passwort. Verwenden Sie dasselbe Passwort mit `psql`. [PostgreSQL createuser](https://www.postgresql.org/docs/17/app-createuser.html) · [PostgreSQL createdb](https://www.postgresql.org/docs/17/app-createdb.html)

```bash
sudo -u postgres createuser --pwprompt --no-superuser --no-createdb --no-createrole plurimail
sudo -u postgres createdb --owner=plurimail plurimail
psql -h 127.0.0.1 -U plurimail -d plurimail -W -c 'select current_user;'
```

Legen Sie das Anwendungskonto und die geschützten Verzeichnisse an, installieren Sie die [Beispielkonfiguration](plurimail.example.toml) und erstellen Sie den Tresorschlüssel, falls die Datei fehlt. Richten Sie die Konfiguration mit Ihrem bevorzugten Editor ein.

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

Legen Sie `data_dir`, `listen` und `database_url` wie gezeigt fest. Verwenden Sie Ihr PostgreSQL-Passwort anstelle von `PAROLA` und kodieren Sie reservierte Zeichen wie `@` prozentual als `%40`. Belassen Sie die übrigen sieben positiven Grenzwerte und Zeitüberschreitungen im Beispiel, sofern Sie sie nicht anpassen müssen. [PostgreSQL-Verbindungs-URIs](https://www.postgresql.org/docs/17/libpq-connect.html#LIBPQ-CONNSTRING-URIS)

```toml
data_dir = "/srv/plurimail/veri"
listen = "127.0.0.1:8787"
database_url = "postgres://plurimail:PAROLA@127.0.0.1:5432/plurimail"
```

Geben Sie bei Aufforderung die Datenbank-URL ein. Die Umgebungsvariable wird für diesen Befehl an das Schema-Werkzeug übergeben.

```bash
sudo -u plurimail bash -c '
  read -rs -p "PostgreSQL connection URL: " PLURIMAIL_DATABASE_URL || exit 1
  printf "\n"
  export PLURIMAIL_DATABASE_URL
  exec /usr/local/bin/plurimail-schema
'
```

### Dienst starten

Für den ersten Lauf können Sie PluriMail in einem Terminal starten. Die Sprache der Dienst- und Kommandozeilenmeldungen legen Sie mit `PLURIMAIL_LANG=en`, `tr`, `es`, `de`, `fr` oder `auto` fest. Die automatische Auswahl folgt der Linux-Meldungssprache in der Reihenfolge `LC_ALL`, `LC_MESSAGES` und `LANG` und fällt auf Englisch zurück.

```bash
sudo -u plurimail env PLURIMAIL_LANG=en PLURIMAIL_CONFIG=/etc/plurimail/plurimail.toml /usr/local/bin/plurimail
```

Beenden Sie die Terminal-Instanz, bevor Sie die folgende systemd-Unit aktivieren. Verwenden Sie bei anderen Dienstmanagern dasselbe Dienstkonto, dieselbe ausführbare Datei und denselben Wert für `PLURIMAIL_CONFIG`.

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
Environment=PLURIMAIL_LANG=en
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

Fügen Sie bei einer vorhandenen Unit `Environment=PLURIMAIL_LANG=en` im Abschnitt `[Service]` eines Drop-ins über `sudo systemctl edit plurimail` hinzu oder ändern Sie den Eintrag. Führen Sie `sudo systemctl daemon-reload` und `sudo systemctl restart plurimail` aus. Lesen Sie Startfehler mit `sudo journalctl -u plurimail -n 50 --no-pager`. [systemd-Dienstkonfiguration](https://www.freedesktop.org/software/systemd/man/latest/systemd.service.html)

### Erstes Anmeldepasswort anlegen

Öffnen Sie `http://127.0.0.1:8787/` in einem Browser auf dem Server. Um von einem anderen Computer aus eine Verbindung herzustellen, ersetzen Sie `yonetici@sunucu` durch Ihren SSH-Benutzer und Server, führen Sie den Befehl auf Ihrem Computer aus und öffnen Sie dort dieselbe Loopback-Adresse. Lassen Sie das Terminal verbunden. [OpenSSH-Weiterleitung](https://man.openbsd.org/ssh)

```bash
ssh -N -L 127.0.0.1:8787:127.0.0.1:8787 yonetici@sunucu
```

Legen Sie Ihr Anmeldepasswort für PluriMail fest und melden Sie sich an. Dieses Passwort ist vom Passwort der PostgreSQL-Rolle und von den E-Mail- oder App-Passwörtern Ihres Anbieters getrennt. **Sprache → Automatisch** verwendet die unterstützte Spracheinstellung Ihres Browsers, andernfalls Englisch. Wählen Sie auf der Anmeldeseite oder unter **Einstellungen → Allgemein** ausdrücklich **English**, **Türkçe**, **Español**, **Deutsch** oder **Français**. Die Webeinstellung ist von der Sprache der Dienst- und Kommandozeilenmeldungen unabhängig.

Nach Abschluss der Einrichtung sollte diese Prüfung `204` ausgeben.

```bash
curl -sS -o /dev/null -w '%{http_code}\n' http://127.0.0.1:8787/ready
```

## Externer Zugriff über HTTPS

Schließen Sie die erste lokale Anmeldung ab, bevor Sie den Dienst öffentlich bereitstellen. Ersetzen Sie `posta.ornek.com` im gesamten Beispiel durch Ihren eigenen Hostnamen. Richten Sie die DNS-Adresseinträge auf den Server aus. Stellen Sie sicher, dass über IPv4 und IPv6 angekündigte Namen den Reverse-Proxy erreichen. Erlauben Sie die TCP-Ports 80 und 443 nach Bedarf. Halten Sie PostgreSQL auf Port 5432 und PluriMail auf Port 8787 lokal erreichbar. [Let’s-Encrypt-HTTP-01-Validierung](https://letsencrypt.org/docs/challenge-types/#http-01-challenge)

<details>
<summary>Beispiel mit Nginx und Certbot</summary>

Installieren und starten Sie Nginx und installieren Sie Certbot. Das Beispiel setzt voraus, dass Nginx `/etc/nginx/conf.d/*.conf` in seinem `http`-Block einbindet. Erstellen Sie zuerst die reine HTTP-Konfiguration für die Zertifikatsprüfung.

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

Sobald Certbot das Zertifikat ausstellt, ersetzen Sie die Konfiguration durch den folgenden HTTPS-Reverse-Proxy. Verwenden Sie die tatsächlichen Zertifikatspfade. Die Upload-Größe in Nginx sollte das in PluriMail konfigurierte Anhangslimit abdecken.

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

Der Beispiel-Proxy verbindet sich über Loopback. Legen Sie `PLURIMAIL_TRUSTED_PROXY_IP=127.0.0.1` für den Dienst fest, damit er die Clientadresse verwenden kann. Fügen Sie einen Hook für die Zertifikatserneuerung hinzu und prüfen Sie ihn mit Certbot.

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

Wenn Ihr Paket `certbot.timer` bereitstellt, aktivieren Sie ihn mit `sudo systemctl enable --now certbot.timer`. Andernfalls planen Sie `certbot renew` ein. Prüfen Sie die Anmeldung über HTTPS und stellen Sie sicher, dass `/ready` `204` zurückgibt. [Zertifikatserneuerung mit Certbot](https://eff-certbot.readthedocs.io/en/stable/using.html#renewing-certificates)

</details>

## E-Mail-Konto hinzufügen

Geben Sie in **Konto hinzufügen** die vollständige E-Mail-Adresse ein und wählen Sie **Server suchen**. Verwenden Sie ein App-Passwort, wenn Ihr Anbieter eines verlangt. Ergänzen Sie fehlende IMAP- oder SMTP-Einstellungen unter **Erweiterte Servereinstellungen**. Wählen Sie **Nur E-Mails empfangen** für ein Konto, das Sie zum Lesen verwenden. Ihr Host muss Anbieternamen auflösen und die HTTPS-, IMAP- und SMTP-Endpunkte des Anbieters erreichen können.

### Google, Microsoft und Yandex auf dem Server verbinden

Erstellen Sie eine separate Anwendungsregistrierung für diese Installation. Kopieren Sie unter **Einstellungen → E-Mail-Anbieter** die Callback-URL in die Registrierung beim Anbieter, zum Beispiel `https://posta.ornek.com/oauth/callback`. Speichern Sie Client-ID und Secret in PluriMail und verbinden Sie sich dann über **Konto hinzufügen**.

- **Gmail.** Verwenden Sie **Web application** in der Google Auth Platform. Fügen Sie die URL zu **Authorized redirect URIs** und den Bereich `https://mail.google.com/` unter **Data Access** hinzu. Fügen Sie bei einer **External**-App im Status **Testing** Ihr Konto zu **Test users** hinzu. Google begrenzt das Gmail-Refresh-Token in diesem Fall auf sieben Tage. [Google Web-OAuth](https://developers.google.com/identity/protocols/oauth2/web-server) · [Gmail-Bereich](https://developers.google.com/workspace/gmail/imap/xoauth2-protocol) · [Token-Ablauf](https://developers.google.com/identity/protocols/oauth2#expiration)
- **Outlook und Microsoft 365.** Registrieren Sie eine Anwendung in Microsoft Entra. Wählen Sie einen Kontotyp, der persönliche Microsoft-Konten unterstützt, wenn Sie Outlook.com verwenden. Fügen Sie die URL unter **Web** hinzu und erstellen Sie ein Client-Secret. PluriMail fordert `IMAP.AccessAsUser.All` für den Postzugriff, `SMTP.Send` für das Senden und `offline_access` zum Erneuern des Zugriffs an. Aktivieren Sie IMAP in Outlook.com. Prüfen Sie bei Organisationskonten IMAP und SMTP AUTH mit Ihrem Administrator. [Microsoft-Anwendungsregistrierung](https://learn.microsoft.com/en-us/entra/identity-platform/quickstart-register-app) · [Microsoft-Postberechtigungen](https://learn.microsoft.com/en-us/exchange/client-developer/legacy-protocols/how-to-authenticate-an-imap-pop-smtp-application-by-using-oauth)
- **Yandex Mail.** Verwenden Sie **Web services**, fügen Sie die Callback-URL hinzu und erteilen Sie `mail:imap_full` und `mail:smtp` nach Bedarf. Aktivieren Sie IMAP und OAuth in den E-Mail-Client-Einstellungen von Yandex Mail. [Yandex-Anwendungsregistrierung](https://yandex.com/dev/id/doc/en/register-auth) · [Yandex-Postberechtigungen](https://yandex.ru/support/yandex-360/business/mail/ru/web/security/oauth.html)

Wenn die Weiterleitung fehlschlägt, vergleichen Sie das URL-Schema, den Hostnamen, gegebenenfalls den Port und den Pfad `/oauth/callback` im Browser, in den PluriMail-Einstellungen und in der Anbieterregistrierung. Verwenden Sie **Einstellungen → Konten → Erneut verbinden**, um den Zugriff erneut zu erteilen.

### Nach dem Verbinden

Ordnen Sie bei Bedarf Serverordner über **Einstellungen → Ordner** zu. Post erscheint, sobald der Posteingang zugeordnet ist. **Alle Posteingänge** zeigt die kombinierte Liste, wenn Sie mindestens zwei Konten haben. Wählen Sie im Seitenbereich ein einzelnes Konto aus, um seine Ordner zu sehen.

Um auf weitergeleitete Post von einer anderen Adresse zu antworten, verknüpfen Sie die Adresse unter **Einstellungen → Sendeadressen** mit dem Postfach. Wählen Sie beim Verfassen die Adresse unter **Von** aus.

### Fehlerbehebung

- `/ready` gibt `503` zurück, bevor das erste Passwort festgelegt ist. Wenn weiterhin `503` zurückgegeben wird, prüfen Sie mit `sudo journalctl -u plurimail -n 50 --no-pager` die Datenbank, das Schema und den Zugriff auf die Datei `key`.
- Wenn Nginx `502` zurückgibt, prüfen Sie auf dem Server `curl -I http://127.0.0.1:8787/ready` und `sudo systemctl status plurimail`.
- Wenn der Posteingang eines Kontos leer bleibt, prüfen Sie seine Ordnerzuordnung. Wenn die Authentifizierung fehlschlägt, prüfen Sie die Postfachadresse, die Anforderung eines App-Passworts und die Berechtigungen des Anbieters.

## Sicherheit und Datenschutz

| Thema | Verhalten |
| --- | --- |
| Anmeldepasswort | Mit Argon2id gehasht. |
| E-Mail-Zugangsdaten und OAuth-Secrets | Mit dem Anwendungsschlüssel über AES-256-GCM verschlüsselt. |
| Websitzung | Bis zu 12 Stunden im Prozessspeicher gehalten. |
| Desktop-Sitzung | Öffnet sich mit demselben Profil erneut. **Abmelden** entfernt die gespeicherte Sitzung. |
| Externe Bilder | Anfangs blockiert und nur für die geöffnete Nachricht auf Anfrage geladen. |
| E-Mail-Daten | Konten, Ordner, Kopfzeilen, Nachrichtentexte und Suchtext werden in der PostgreSQL-Datenbank der Installation gespeichert. Die Originalpost bleibt bei Ihrem Anbieter. |
| Sicherung | Enthält den PostgreSQL-Dump, den Tresorschlüssel, gespeicherte OAuth-Einstellungen und Dateien der Warteschlange für ausgehende Nachrichten. |

## Sichern, aktualisieren und wiederherstellen

Die Dienstbefehle verwenden systemd. Verwenden Sie bei Bedarf die entsprechenden Befehle Ihres Dienstmanagers.

### Server sichern

```bash
sudo -u plurimail env PLURIMAIL_CONFIG=/etc/plurimail/plurimail.toml \
  /usr/local/bin/plurimail --backup
```

Der Befehl gibt das Sicherungsverzeichnis aus. Bewahren Sie das gesamte Verzeichnis zusammen mit einer Kopie von `/etc/plurimail/plurimail.toml` an einem geschützten Ort auf. Der Datenbank-Dump, der Tresorschlüssel, gespeicherte OAuth-Einstellungen und Dateien der Warteschlange für ausgehende Nachrichten gehören zur selben Sicherung.

### Von Schema 11 auf 14 aktualisieren

v0.0.18 verwendet Schema 14. Bereiten Sie vor dem Wartungsfenster das geprüfte Linux-Serverarchiv vor oder bauen Sie PluriMail aus dem Tag v0.0.18. Verwenden Sie für die Aktualisierungsbefehle dieselbe Bash-Sitzung. Legen Sie im entpackten Archivverzeichnis die folgenden Pfade fest. Wenn Sie aus dem Quellcode bauen, verwenden Sie stattdessen die absoluten Pfade von `target/release/plurimail` und `target/release/examples/schema`.

```bash
plurimail_new="$PWD/plurimail"
plurimail_schema_new="$PWD/plurimail-schema"
```

Stellen Sie sicher, dass die aktive Installation mit Schema 11 läuft. Nehmen Sie keine neuen Anfragen mehr an und lassen Sie laufende Sendevorgänge abschließen. Dieser Schritt erstellt ein eindeutiges, geschütztes Rollback-Verzeichnis, bevor der Dienst gestoppt und seine Daten gesichert werden. Notieren Sie beide von den Befehlen ausgegebenen Pfade. Wenn ein Versuch nach dem Wechsel der Dienstkonfiguration oder der Binärdateien abbricht, verwenden Sie vor einem neuen Versuch das ursprüngliche Rollback-Verzeichnis.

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

Lassen Sie die ursprüngliche Datenbank und das Datenverzeichnis für ein Rollback verfügbar. Legen Sie die leere Datenbank `plurimail_v0018` und eine separate Konfiguration an. Legen Sie im Editor `database_url` auf diese Datenbank und `data_dir` auf einen neuen leeren Pfad fest, dessen übergeordnetes Verzeichnis für das Dienstkonto beschreibbar ist. Verwenden Sie dasselbe einzeilige URL-Format in doppelten Anführungszeichen wie in der Beispielkonfiguration.

```bash
upgrade_conf=
sudo -u postgres createdb --owner=plurimail plurimail_v0018 &&
upgrade_conf=$(sudo -u plurimail mktemp /etc/plurimail/plurimail.14.XXXXXXXX.toml) &&
sudo install -o plurimail -g plurimail -m 0600 \
  /etc/plurimail/plurimail.toml "$upgrade_conf" &&
sudo -u plurimail nano "$upgrade_conf"
```

Fahren Sie fort, nachdem Sie beide Ziele in der neuen Konfiguration geprüft haben. Die vorherige Binärdatei stellt die Sicherung im leeren Ziel wieder her. Das neue Schema-Werkzeug übernimmt die URL aus derselben Konfiguration und prüft den Beispieldatenbanknamen vor der Migration. Die Binärdateien und die aktive Konfiguration werden erst ersetzt, wenn Wiederherstellung und Migration erfolgreich waren.

```bash
test -n "${upgrade_conf:-}" && test -n "${backup_dir:-}" &&
sudo -u plurimail env PLURIMAIL_CONFIG="$upgrade_conf" \
  /usr/local/bin/plurimail --yedekten-don "$backup_dir" &&
sudo install -m 0755 "$plurimail_schema_new" /usr/local/bin/plurimail-schema-v0.0.18 &&
sudo -u plurimail bash -s -- "$upgrade_conf" <<'SCHEMA' &&
db_url=$(sed -nE 's/^[[:blank:]]*database_url[[:blank:]]*=[[:blank:]]*"([^"]+)"[[:blank:]]*$/\1/p' "$1") || exit 1
case "$db_url" in
  postgres://*/plurimail_v0018|postgresql://*/plurimail_v0018) ;;
  *) printf '%s\n' 'Use a single-line database_url for the plurimail_v0018 database in the upgrade configuration.' >&2; exit 1 ;;
esac
PLURIMAIL_DATABASE_URL="$db_url" exec /usr/local/bin/plurimail-schema-v0.0.18
SCHEMA
sudo install -m 0755 "$plurimail_new" /usr/local/bin/plurimail &&
sudo install -m 0755 /usr/local/bin/plurimail-schema-v0.0.18 /usr/local/bin/plurimail-schema &&
sudo install -o plurimail -g plurimail -m 0600 \
  "$upgrade_conf" /etc/plurimail/plurimail.toml &&
sudo systemctl start plurimail
```

Warten Sie, bis `/ready` `204` zurückgibt. Prüfen Sie Anmeldung, Konten und Ordner, bevor Sie den öffentlichen Datenverkehr wieder freigeben.

```bash
curl -sS -o /dev/null -w '%{http_code}\n' http://127.0.0.1:8787/ready
```

### Aktualisierung zurücknehmen

Verwenden Sie das Rollback-Verzeichnis, das vor dem Stoppen des Dienstes ausgegeben wurde. Bewahren Sie die aktualisierten Daten für eine Prüfung auf. Wenn der neue Dienst Post verarbeitet hat, prüfen Sie gesendete Nachrichten und IMAP-Aktionen, bevor Sie die alte Warteschlange wieder in Betrieb nehmen. Diese Befehle prüfen die gesicherten Dateien, bevor der Dienst gestoppt wird und die ursprünglichen Binärdateien und die Konfiguration wiederhergestellt werden.

```bash
read -r -p 'Saved rollback directory ' rollback_dir &&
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

Prüfen Sie Anmeldung und `/hazir` am wiederhergestellten Dienst, bevor Sie den öffentlichen Datenverkehr wieder freigeben.

```bash
curl -sS -o /dev/null -w '%{http_code}\n' http://127.0.0.1:8787/hazir
```

### Sicherung in eine leere Installation wiederherstellen

Verwenden Sie die PluriMail-Version, die zum Schema der Sicherung passt. Geben Sie bei Aufforderung das abgeschlossene Sicherungsverzeichnis ein. Richten Sie im Editor `database_url` auf die neue Datenbank `plurimail_geri` und `data_dir` auf einen neuen leeren Pfad wie `/srv/plurimail/geri-veri`. Das übergeordnete Verzeichnis muss für das Dienstkonto beschreibbar sein. Lassen Sie das Ziel ohne Tresorschlüssel und ohne Schema. Die Befehle speichern die vorherige Konfiguration unter einem eindeutigen geschützten Pfad und aktivieren die neue Konfiguration, nachdem die Wiederherstellung erfolgreich war.

```bash
read -r -p 'Completed backup directory ' backup_dir &&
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

Prüfen Sie Anmeldung, Konten und Ordner, bevor Sie die alten Ziele außer Betrieb nehmen.

## Lizenz

PluriMail wird unter der [GNU Affero General Public License v3](LICENSE) (`AGPL-3.0-only`) veröffentlicht. Beachten Sie den [Urheberrechts- und Namensnennungshinweis](NOTICE.md) und die [Richtlinie zu Name und Logo](TRADEMARKS.md).
