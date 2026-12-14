# PluriMail

`v0.0.18` · [Türkçe](README.tr.md) · [Español](README.es.md) · [Deutsch](README.de.md) · [Français](README.fr.md) · [Changelog](CHANGELOG.md) · [License](LICENSE) · [Official website](https://plurimail.com/)

PluriMail is a free, open-source email client that brings your existing email accounts into one inbox. Install it on Windows or Linux, or host it on your own Linux server and use it in a browser.

| Section | What it covers |
| --- | --- |
| [System](#system) | Components and operating limits |
| [Features](#features) | Shared inbox, folders, search, composing and sending |
| [Desktop installation](#desktop-installation) | Windows and Linux packages, first launch and backups |
| [How it works](#how-it-works) | IMAP sync, PostgreSQL and the SMTP queue |
| [Requirements](#requirements) | Prebuilt packages and source builds |
| [Linux server installation](#linux-server-installation) | Database, configuration, systemd and first sign-in |
| [External access over HTTPS](#external-access-over-https) | Reverse proxy and TLS |
| [Add an email account](#add-an-email-account) | Password and OAuth connections |
| [Security and privacy](#security-and-privacy) | Encryption, sessions and data storage |
| [Back up, upgrade and restore](#back-up-upgrade-and-restore) | Protected backups, schema upgrades and rollback |

## System

PluriMail is a single Rust application. Axum serves HTTP, Tokio runs background work, and SQLx accesses PostgreSQL. The fast mailbox view uses React and TypeScript. Vite builds it into assets the Rust binary serves. A prebuilt package includes these assets.

Each installation serves one user. Mail delivery and upstream storage stay with your mail provider. PluriMail connects to IMAP and SMTP. Continuous draft saving, offline reading and desktop notifications are outside the current feature set.

## Features

- With two or more accounts, **All Inboxes** opens by default. Each row shows its source account. Unread counts, sorting and pagination cover the whole selection.
- Connect with a mail or app password, discover server settings by email address, or use Google, Microsoft or Yandex OAuth. **Accounts → Reorder** changes the order of accounts.
- Six built-in local folders are available. On the first connection, a standard role is mapped when the server provides one selectable folder for it. Use **Settings → Folders** to map existing IMAP folders to local names.
- Search sender, subject, preview and stored message text. Filter unread or starred messages and sort by date, sender or subject. Each page holds up to 50 messages.
- Remote images start blocked. Attachments are fetched from IMAP when requested. Compose formatted mail, add signatures, save drafts and remove original attachments when forwarding.
- Configure a sending address for forwarded mail. PluriMail fills **From** when a trusted delivery header matches exactly one configured address.
- SMTP delivery and the Sent copy have separate statuses. Messages with uncertain delivery stay available for review.

## How it works

At startup PluriMail checks its credential store, recovers the outgoing queue and staggers account tasks. It renders the main mailbox on the first request and updates the list, reading pane or folders as you navigate. The fast view at `/uygulama` reads stored mail over HTTP.

Each account has an IMAP task. It waits in IDLE in Inbox and syncs Inbox before other selected folders. It stores headers in batches of 128 and fetches missing bodies in rounds of eight, prioritising the open message. PluriMail uses CONDSTORE for flag changes, QRESYNC and VANISHED for removed UIDs, and MOVE, UIDPLUS and COPYUID for moves when the server supports them.

PostgreSQL handles search, filters, ordering and pagination. An account, folder, UIDVALIDITY and UID identify each message.

## Desktop installation

Get the package for your operating system and its `.sha256` file from the [v0.0.18 release](https://github.com/Varyndor/PluriMail/releases/tag/v0.0.18).

### Windows Desktop (.exe)

For Windows 10 22H2 and Windows 11 (x64), [download the Windows installer](https://github.com/Varyndor/PluriMail/releases/download/v0.0.18/PluriMail_0.0.18_windows-desktop_x64-setup.exe) and its [SHA-256 file](https://github.com/Varyndor/PluriMail/releases/download/v0.0.18/PluriMail_0.0.18_windows-desktop_x64-setup.exe.sha256). Open **PluriMail** from the Start menu after installation.

### Linux Desktop (.deb)

Use the same package on Debian 13 and Ubuntu 24.04 LTS (amd64). [Download the Linux desktop package](https://github.com/Varyndor/PluriMail/releases/download/v0.0.18/PluriMail_0.0.18_linux-desktop_amd64.deb) and its [SHA-256 file](https://github.com/Varyndor/PluriMail/releases/download/v0.0.18/PluriMail_0.0.18_linux-desktop_amd64.deb.sha256).

Open it with your package manager or use APT from the download directory.

```bash
sudo apt install ./PluriMail_0.0.18_linux-desktop_amd64.deb
```

### First launch and language

The desktop package includes PostgreSQL. Create your PluriMail sign-in password on first launch, then choose **Add account**. Use the mail password or app password your provider accepts.

**Desktop → Language** offers **Automatic**, **English**, **Türkçe**, **Español**, **Deutsch** and **Français**. Automatic uses a supported operating system language, with English as the fallback. Changes apply after **Desktop → Quit PluriMail** and reopening. If **Run in background** is enabled, closing the window leaves synchronisation running. The Windows installer has its own language choice. **Start PluriMail at sign-in** controls automatic startup.

Back up the profile with **File → Back up** before updating. Install the new package using the same operating system account. If PluriMail asks you to update the profile, use **File → Update profile**. Use **File → Restore from backup** to restore. A profile from another installation requires its own sign-in password the first time.

### Connect a desktop account with OAuth

Create an application registration with your provider. Copy the local redirect URI shown in **Settings → Mail providers** into the provider registration. Save the client ID and the client secret if required by the provider.

- **Google** uses a **Desktop app** registration with the `https://mail.google.com/` scope. Add your account to **Test users** if the consent screen is in **Testing**. [Google desktop OAuth](https://developers.google.com/identity/protocols/oauth2/native-app)
- **Microsoft** uses the **Mobile and desktop applications** platform in Microsoft Entra. For a personal Outlook account, select an account type that supports personal Microsoft accounts. [Microsoft redirect URIs](https://learn.microsoft.com/en-us/entra/identity-platform/reply-url)
- **Yandex** uses **For user authorization → Web services**. Save the client secret and allow `mail:imap_full` for mail access and `mail:smtp` for sending. [Yandex application registration](https://yandex.com/dev/id/doc/en/register-auth)

Open **Add account** or **Settings → Accounts → Reconnect** and grant permission in your system browser.

<a name="masaüstünde-oauth-ile-hesap-bağlama"></a>

[Türkçe masaüstü OAuth kılavuzu](README.tr.md#masaüstünde-oauth-ile-hesap-bağlama) · [Guía de OAuth de escritorio en español](README.es.md#desktop-oauth) · [Deutsche Desktop-OAuth-Anleitung](README.de.md#desktop-oauth) · [Guide OAuth de bureau en français](README.fr.md#desktop-oauth)

## Requirements

| Task | Requirements |
| --- | --- |
| Run the prebuilt server binary | A compatible Linux x86_64 system, its runtime libraries and system CA certificates, an accessible PostgreSQL database, application configuration and a browser. |
| Initialise or upgrade the database schema | The matching `plurimail-schema` executable and a PostgreSQL role that owns the target database and can create tables. This guide uses PostgreSQL 17. |
| Build from source | Rust and Cargo 1.100.0, Node.js and npm, a C compiler and linker, CMake, `pkg-config` and OpenSSL headers. Use Git to clone the repository. |
| Back up and restore a server | PostgreSQL client commands `pg_dump`, `pg_restore` and `psql`. |

The frontend lock permits Node.js 20.19 or later in 20.x, 22.13 or later in 22.x, and 23.5 or later when the optional WASM backend is installed. Use a supported Node.js release for the build. The examples use the Cargo and npm lockfiles.

### Linux runtime libraries

Run `ldd ./plurimail` to see which libraries the binary needs. Install any missing libraries using your distribution’s package manager. OpenSSL runtime versions depend on the build environment. If you need a binary for another Linux environment, build from source on that environment.

## Linux server installation

Install and start PostgreSQL using your distribution’s packages. The examples use Bash and `sudo`. The service runs under its own operating system account.

### Install the prebuilt Linux server package

Save the [Linux server archive](https://github.com/Varyndor/PluriMail/releases/download/v0.0.18/PluriMail-v0.0.18-linux-x86_64.tar.gz) and its [SHA-256 file](https://github.com/Varyndor/PluriMail/releases/download/v0.0.18/PluriMail-v0.0.18-linux-x86_64.tar.gz.sha256) in the same directory. The archive targets Linux x86_64. Verify and unpack it, then install both binaries.

```bash
sha256sum --check PluriMail-v0.0.18-linux-x86_64.tar.gz.sha256 &&
tar -xzf PluriMail-v0.0.18-linux-x86_64.tar.gz &&
cd PluriMail-v0.0.18-linux-x86_64 &&
sudo install -m 0755 plurimail /usr/local/bin/plurimail &&
sudo install -m 0755 plurimail-schema /usr/local/bin/plurimail-schema
```

Continue with [the database and configuration](#prepare-the-database-and-configuration).

### Build from source

Install the build tools, Node.js, npm, Git, `curl` and the system CA bundle. Install the Rust toolchain in your own user account. [Rust installation](https://rust-lang.org/install/)

```bash
curl --proto '=https' --tlsv1.2 -fsSL https://sh.rustup.rs | \
  sh -s -- -y --profile minimal --default-toolchain 1.100.0
. "$HOME/.cargo/env"

rustc +1.100.0 --version
node --version
npm --version
```

Clone the release tag and build the frontend before the Rust binary. Use `sudo` when installing the results.

```bash
cd "$HOME"
git clone --branch v0.0.18 --single-branch https://github.com/Varyndor/PluriMail.git plurimail-kaynak
cd plurimail-kaynak
(cd web && npm ci && npm run build)
cargo +1.100.0 build --release --locked -p plurimail --bins --examples

sudo install -m 0755 target/release/plurimail /usr/local/bin/plurimail
sudo install -m 0755 target/release/examples/schema /usr/local/bin/plurimail-schema
```

### Prepare the database and configuration

The example assumes the PostgreSQL operating system account is `postgres`. If you use a remote database, create the role and database there. The first command prompts for the PostgreSQL password. Use the same password with `psql`. [PostgreSQL createuser](https://www.postgresql.org/docs/17/app-createuser.html) · [PostgreSQL createdb](https://www.postgresql.org/docs/17/app-createdb.html)

```bash
sudo -u postgres createuser --pwprompt --no-superuser --no-createdb --no-createrole plurimail
sudo -u postgres createdb --owner=plurimail plurimail
psql -h 127.0.0.1 -U plurimail -d plurimail -W -c 'select current_user;'
```

Create the application account and protected directories, install the [example configuration](plurimail.example.toml), and create the vault key if the file is absent. Use your preferred editor to set up the configuration.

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

Set `data_dir`, `listen` and `database_url` as shown. Use your PostgreSQL password in place of `PAROLA` and percent-encode reserved characters such as `@` as `%40`. Keep the other seven positive limits and timeouts in the sample unless you need to tune them. [PostgreSQL connection URIs](https://www.postgresql.org/docs/17/libpq-connect.html#LIBPQ-CONNSTRING-URIS)

```toml
data_dir = "/srv/plurimail/veri"
listen = "127.0.0.1:8787"
database_url = "postgres://plurimail:PAROLA@127.0.0.1:5432/plurimail"
```

Enter the database URL when prompted. The environment variable is passed to the schema tool for this command.

```bash
sudo -u plurimail bash -c '
  read -rs -p "PostgreSQL connection URL: " PLURIMAIL_DATABASE_URL || exit 1
  printf "\n"
  export PLURIMAIL_DATABASE_URL
  exec /usr/local/bin/plurimail-schema
'
```

### Start the service

You can start PluriMail from a terminal for the first run. To set the operator language, use `PLURIMAIL_LANG=en`, `tr`, `es`, `de`, `fr` or `auto`. Automatic selection follows the Linux message locale in `LC_ALL`, `LC_MESSAGES` and `LANG` order and falls back to English.

```bash
sudo -u plurimail env PLURIMAIL_LANG=en PLURIMAIL_CONFIG=/etc/plurimail/plurimail.toml /usr/local/bin/plurimail
```

Stop the terminal instance before enabling the following systemd unit. Use the same service account, executable and `PLURIMAIL_CONFIG` for other service managers.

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

For an existing unit, add or change `Environment=PLURIMAIL_LANG=en` in the `[Service]` section of a drop-in using `sudo systemctl edit plurimail`. Run `sudo systemctl daemon-reload` and `sudo systemctl restart plurimail`. Read startup errors with `sudo journalctl -u plurimail -n 50 --no-pager`. [systemd service configuration](https://www.freedesktop.org/software/systemd/man/latest/systemd.service.html)

### Create the first sign-in password

Open `http://127.0.0.1:8787/` in a browser on the server. To connect from another computer, replace `yonetici@sunucu` with your SSH user and server, run the command from your computer, then open the same loopback address there. Keep the terminal connected. [OpenSSH forwarding](https://man.openbsd.org/ssh)

```bash
ssh -N -L 127.0.0.1:8787:127.0.0.1:8787 yonetici@sunucu
```

Create your PluriMail sign-in password and sign in. This password is separate from the PostgreSQL role’s password and the mail or app passwords used by your provider. **Language → Automatic** uses your browser’s supported preference, with English as the fallback. Choose **English**, **Türkçe**, **Español**, **Deutsch** or **Français** explicitly on the sign-in page or in **Settings → General**. The web preference is independent of the service’s operator language.

Once setup is complete, this check should print `204`.

```bash
curl -sS -o /dev/null -w '%{http_code}\n' http://127.0.0.1:8787/ready
```

## External access over HTTPS

Finish the first local sign-in before exposing the service. Replace `posta.ornek.com` throughout the example with your own hostname. Point its DNS address records at the server. Ensure names advertised over IPv4 and IPv6 can reach the reverse proxy. Allow TCP ports 80 and 443 as needed. Keep PostgreSQL on port 5432 and PluriMail on port 8787 accessible locally. [Let’s Encrypt HTTP-01 validation](https://letsencrypt.org/docs/challenge-types/#http-01-challenge)

<details>
<summary>Example with Nginx and Certbot</summary>

Install and start Nginx and install Certbot. The example assumes Nginx includes `/etc/nginx/conf.d/*.conf` in its `http` block. Create the HTTP-only configuration first for the certificate challenge.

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

Once Certbot issues the certificate, replace the configuration with the following HTTPS reverse proxy. Use the actual certificate paths. The upload size in Nginx should accommodate the attachment limit configured in PluriMail.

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

The example proxy connects over loopback. Set `PLURIMAIL_TRUSTED_PROXY_IP=127.0.0.1` on the service so it can use the client address. Add a certificate renewal hook and check it with Certbot.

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

If your package provides `certbot.timer`, enable it with `sudo systemctl enable --now certbot.timer`. Otherwise schedule `certbot renew`. Verify sign-in over HTTPS and check that `/ready` returns `204`. [Certbot certificate renewal](https://eff-certbot.readthedocs.io/en/stable/using.html#renewing-certificates)

</details>

## Add an email account

In **Add account**, enter the full email address and choose **Find servers**. Use an app password when your provider requires one. Fill in any missing IMAP or SMTP settings under **Advanced server settings**. Choose **Receive mail only** for an account you will use for reading. Your host must be able to resolve provider names and reach the provider’s HTTPS, IMAP and SMTP endpoints.

### Connect Google, Microsoft and Yandex on the server

Create a separate application registration for this installation. In **Settings → Mail providers**, copy the redirect URI into the provider’s registration, for example `https://posta.ornek.com/oauth/callback`. Save the client ID and secret in PluriMail, then connect from **Add account**.

- **Gmail.** Use **Web application** in Google Auth Platform. Add the URI to **Authorized redirect URIs** and the `https://mail.google.com/` scope under **Data Access**. For an **External** app in **Testing**, add your account to **Test users**. Google limits the Gmail refresh token to seven days in this case. [Google web OAuth](https://developers.google.com/identity/protocols/oauth2/web-server) · [Gmail scope](https://developers.google.com/workspace/gmail/imap/xoauth2-protocol) · [Token expiration](https://developers.google.com/identity/protocols/oauth2#expiration)
- **Outlook and Microsoft 365.** Register an application in Microsoft Entra. Pick an account type that supports personal Microsoft accounts if you use Outlook.com. Add the URI under **Web** and create a client secret. PluriMail requests `IMAP.AccessAsUser.All` for mail access, `SMTP.Send` for sending and `offline_access` to renew access. Enable IMAP in Outlook.com. For organisation accounts, check IMAP and SMTP AUTH with your administrator. [Microsoft application registration](https://learn.microsoft.com/en-us/entra/identity-platform/quickstart-register-app) · [Microsoft mail permissions](https://learn.microsoft.com/en-us/exchange/client-developer/legacy-protocols/how-to-authenticate-an-imap-pop-smtp-application-by-using-oauth)
- **Yandex Mail.** Use **Web services**, add the redirect URI, and grant `mail:imap_full` and `mail:smtp` as needed. Enable IMAP and OAuth in the Yandex Mail email client settings. [Yandex application registration](https://yandex.com/dev/id/doc/en/register-auth) · [Yandex mail permissions](https://yandex.ru/support/yandex-360/business/mail/ru/web/security/oauth.html)

If the redirect fails, compare the scheme, hostname, port if present, and `/oauth/callback` path in the browser, PluriMail settings and provider registration. Use **Settings → Accounts → Reconnect** to grant access again.

### After connecting

Map server folders from **Settings → Folders** if needed. Mail appears once Inbox is mapped. **All Inboxes** shows the combined list when you have at least two accounts. Select an individual account in the side panel to see its folders.

To reply to forwarded mail from another address, link the address to the mailbox in **Settings → Sending addresses**. Choose the address from **From** when composing.

### Troubleshooting

- `/ready` returns `503` before the first password is set. If it still returns `503`, use `sudo journalctl -u plurimail -n 50 --no-pager` to check the database, schema and access to the `key` file.
- If Nginx returns `502`, check `curl -I http://127.0.0.1:8787/ready` and `sudo systemctl status plurimail` on the server.
- If an account’s Inbox stays empty, check its folder mapping. If authentication fails, check the mailbox address, app password requirement and provider permissions.

## Security and privacy

| Topic | Behaviour |
| --- | --- |
| Sign-in password | Hashed with Argon2id. |
| Mail credentials and OAuth secrets | Encrypted with the application key using AES-256-GCM. |
| Web session | Kept in process memory for up to 12 hours. |
| Desktop session | Reopens with the same profile. **Sign out** removes the saved session. |
| Remote images | Blocked initially and loaded only for the open message when requested. |
| Email data | Accounts, folders, headers, bodies and search text are stored in the installation’s PostgreSQL database. Original mail stays with your provider. |
| Backup | Includes the PostgreSQL dump, vault key, stored OAuth settings and outgoing queue files. |

## Back up, upgrade and restore

The service commands use systemd. Use your service manager’s equivalent commands if needed.

### Back up the server

```bash
sudo -u plurimail env PLURIMAIL_CONFIG=/etc/plurimail/plurimail.toml \
  /usr/local/bin/plurimail --backup
```

The command prints the backup directory. Keep the whole directory together under protected storage with a copy of `/etc/plurimail/plurimail.toml`. The database dump, vault key, stored OAuth settings and outgoing queue files belong to the same backup.

### Upgrade from schema 11 to 14

v0.0.18 uses schema 14. Prepare the verified Linux server archive or build the v0.0.18 tag before the maintenance window. Use the same Bash session for the upgrade commands. In the extracted archive directory, set the paths below. If building from source, use the absolute paths of `target/release/plurimail` and `target/release/examples/schema` instead.

```bash
plurimail_new="$PWD/plurimail"
plurimail_schema_new="$PWD/plurimail-schema"
```

Confirm that the active installation runs on schema 11. Pause new requests and let in-flight sends settle. This step creates a unique, protected rollback directory before stopping the service and backing up its data. Record both paths printed by the commands. If an attempt stops after switching the service configuration or binaries, use the original rollback directory before starting a new attempt.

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

Leave the original database and data directory available for rollback. Create the empty database `plurimail_v0018` and a separate configuration. In the editor, set `database_url` to that database and `data_dir` to a new empty path with a parent writable by the service account. Use the same single-line, double-quoted URL format as the example configuration.

```bash
upgrade_conf=
sudo -u postgres createdb --owner=plurimail plurimail_v0018 &&
upgrade_conf=$(sudo -u plurimail mktemp /etc/plurimail/plurimail.14.XXXXXXXX.toml) &&
sudo install -o plurimail -g plurimail -m 0600 \
  /etc/plurimail/plurimail.toml "$upgrade_conf" &&
sudo -u plurimail nano "$upgrade_conf"
```

Continue after confirming both targets in the new configuration. The previous binary restores the backup into the empty target. The new schema tool takes the URL from the same configuration and checks the example database name before migrating. The binaries and active configuration are replaced only after restore and migration succeed.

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

Wait for `/ready` to return `204`. Verify sign-in, accounts and folders before reopening public traffic.

```bash
curl -sS -o /dev/null -w '%{http_code}\n' http://127.0.0.1:8787/ready
```

### Roll back the upgrade

Use the rollback directory printed before the service was stopped. Keep the upgraded data for inspection. If the new service processed mail, review sent messages and IMAP actions before bringing the old queue back online. These commands check the saved files before stopping the service and restoring the original binaries and configuration.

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

Verify sign-in and `/hazir` on the restored service before restoring public traffic.

```bash
curl -sS -o /dev/null -w '%{http_code}\n' http://127.0.0.1:8787/hazir
```

### Restore a backup into an empty installation

Use the PluriMail version that matches the backup’s schema. Enter the completed backup directory when prompted. In the editor, point `database_url` at the new `plurimail_geri` database and `data_dir` at a new empty path, such as `/srv/plurimail/geri-veri`. The parent must be writable by the service account. Leave the target without a vault key or schema. The commands save the previous configuration under a unique protected path and activate the new configuration after restore succeeds.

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

Verify sign-in, accounts and folders before retiring the old targets.

## License

PluriMail is released under the [GNU Affero General Public License v3](LICENSE) (`AGPL-3.0-only`). See the [copyright and attribution notice](NOTICE.md) and [name and logo policy](TRADEMARKS.md).
