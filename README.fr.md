# PluriMail

`v0.0.18` · [English](README.md) · [Türkçe](README.tr.md) · [Español](README.es.md) · [Deutsch](README.de.md) · [Changelog](CHANGELOG.fr.md) · [Licence](LICENSE) · [Site officiel](https://plurimail.com/)

PluriMail est un client de messagerie libre et open source : il réunit vos comptes de messagerie existants dans une seule boîte de réception. Installez-le sous Windows ou Linux, ou hébergez-le sur votre propre serveur Linux et utilisez-le dans un navigateur.

| Section | Contenu |
| --- | --- |
| [Système](#système) | Composants et limites de fonctionnement |
| [Fonctionnalités](#fonctionnalités) | Boîte de réception commune, dossiers, recherche, rédaction et envoi |
| [Installation de bureau](#installation-de-bureau) | Paquets Windows et Linux, premier lancement et sauvegardes |
| [Fonctionnement](#fonctionnement) | Synchronisation IMAP, PostgreSQL et file d’envoi SMTP |
| [Prérequis](#prérequis) | Paquets précompilés et compilation depuis les sources |
| [Installation sur serveur Linux](#installation-sur-serveur-linux) | Base de données, configuration, systemd et première connexion |
| [Accès externe en HTTPS](#accès-externe-en-https) | Proxy inverse et TLS |
| [Ajouter un compte de messagerie](#ajouter-un-compte-de-messagerie) | Connexions par mot de passe et OAuth |
| [Sécurité et confidentialité](#sécurité-et-confidentialité) | Chiffrement, sessions et stockage des données |
| [Sauvegarder, mettre à niveau et restaurer](#sauvegarder-mettre-à-niveau-et-restaurer) | Sauvegardes protégées, mises à niveau du schéma et retour arrière |

## Système

PluriMail est une application Rust unique. Axum sert le HTTP, Tokio exécute les tâches d’arrière-plan et SQLx accède à PostgreSQL. La vue rapide de la boîte aux lettres repose sur React et TypeScript. Vite la compile en ressources servies par le binaire Rust. Un paquet précompilé inclut ces ressources.

Chaque installation sert un seul utilisateur. La distribution du courrier et le stockage en amont restent chez votre fournisseur de messagerie. PluriMail se connecte en IMAP et SMTP. L’enregistrement continu des brouillons, la lecture hors ligne et les notifications de bureau ne font pas partie des fonctionnalités actuelles.

## Fonctionnalités

- Avec au moins deux comptes, **Toutes les boîtes de réception** s’ouvre par défaut. Chaque ligne indique son compte source. Les compteurs de non-lus, le tri et la pagination couvrent l’ensemble de la sélection.
- Connectez-vous avec un mot de passe de messagerie ou d’application, découvrez les paramètres du serveur à partir de l’adresse électronique, ou utilisez OAuth Google, Microsoft ou Yandex. **Comptes → Réorganiser** modifie l’ordre des comptes.
- Six dossiers locaux intégrés sont disponibles. Lors de la première connexion, un rôle standard est associé lorsque le serveur fournit un seul dossier sélectionnable pour ce rôle. Utilisez **Paramètres → Dossiers** pour associer des dossiers IMAP existants à des noms locaux.
- Recherchez l’expéditeur, l’objet, l’aperçu et le texte stocké des messages. Filtrez les messages non lus ou suivis d’une étoile et triez par date, expéditeur ou objet. Chaque page contient jusqu’à 50 messages.
- Les images distantes sont bloquées par défaut. Les pièces jointes sont récupérées depuis IMAP à la demande. Rédigez des messages mis en forme, ajoutez des signatures, enregistrez des brouillons et supprimez les pièces jointes d’origine lors d’un transfert.
- Configurez une adresse d’envoi pour les messages transférés. PluriMail renseigne **De** lorsqu’un en-tête de remise de confiance correspond exactement à une adresse configurée.
- La distribution SMTP et la copie dans les Envoyés ont des états distincts. Les messages dont la distribution est incertaine restent disponibles pour vérification.

## Fonctionnement

Au démarrage, PluriMail vérifie son coffre de justificatifs, récupère la file d’envoi et échelonne les tâches des comptes. Il affiche la boîte principale dès la première requête et actualise la liste, le volet de lecture ou les dossiers au fil de la navigation. La vue rapide disponible à l’adresse `/uygulama` lit la messagerie stockée via HTTP.

Chaque compte dispose d’une tâche IMAP. Elle attend en IDLE dans la boîte de réception et synchronise celle-ci avant les autres dossiers sélectionnés. Elle stocke les en-têtes par lots de 128 et récupère les corps manquants par séries de huit, en donnant la priorité au message ouvert. PluriMail utilise CONDSTORE pour les changements d’indicateurs, QRESYNC et VANISHED pour les UID supprimés, ainsi que MOVE, UIDPLUS et COPYUID pour les déplacements lorsque le serveur les prend en charge.

PostgreSQL gère la recherche, les filtres, le tri et la pagination. Un compte, un dossier, un UIDVALIDITY et un UID identifient chaque message.

## Installation de bureau

Récupérez le paquet correspondant à votre système d’exploitation et son fichier `.sha256` dans la [version v0.0.18](https://github.com/Varyndor/PluriMail/releases/tag/v0.0.18).

### Windows Desktop (.exe)

Pour Windows 10 22H2 et Windows 11 (x64), [téléchargez l’installateur Windows](https://github.com/Varyndor/PluriMail/releases/download/v0.0.18/PluriMail_0.0.18_windows-desktop_x64-setup.exe) et son [fichier SHA-256](https://github.com/Varyndor/PluriMail/releases/download/v0.0.18/PluriMail_0.0.18_windows-desktop_x64-setup.exe.sha256). Ouvrez **PluriMail** depuis le menu Démarrer après l’installation.

### Linux Desktop (.deb)

Utilisez le même paquet sur Debian 13 et Ubuntu 24.04 LTS (amd64). [Téléchargez le paquet de bureau Linux](https://github.com/Varyndor/PluriMail/releases/download/v0.0.18/PluriMail_0.0.18_linux-desktop_amd64.deb) et son [fichier SHA-256](https://github.com/Varyndor/PluriMail/releases/download/v0.0.18/PluriMail_0.0.18_linux-desktop_amd64.deb.sha256).

Ouvrez-le avec votre gestionnaire de paquets ou utilisez APT depuis le répertoire de téléchargement.

```bash
sudo apt install ./PluriMail_0.0.18_linux-desktop_amd64.deb
```

### Premier lancement et langue

Le paquet de bureau inclut PostgreSQL. Créez votre mot de passe de connexion PluriMail au premier lancement, puis choisissez **Ajouter un compte**. Utilisez le mot de passe de messagerie ou le mot de passe d’application accepté par votre fournisseur.

**Bureau → Langue** propose **Automatique**, **English**, **Türkçe**, **Español**, **Deutsch** et **Français**. Le mode automatique utilise une langue prise en charge du système d’exploitation, avec l’anglais comme solution de repli. Les changements s’appliquent après **Bureau → Quitter PluriMail** et une nouvelle ouverture. Si **Exécuter en arrière-plan** est activé, la fermeture de la fenêtre laisse la synchronisation se poursuivre. L’installateur Windows dispose de son propre choix de langue. **Démarrer PluriMail à l’ouverture de session** contrôle le démarrage automatique.

Sauvegardez le profil avec **Fichier → Sauvegarder** avant la mise à jour. Installez le nouveau paquet avec le même compte du système d’exploitation. Si PluriMail vous demande de mettre à jour le profil, utilisez **Fichier → Mettre à jour le profil**. Utilisez **Fichier → Restaurer à partir d’une sauvegarde** pour restaurer. Un profil provenant d’une autre installation exige son propre mot de passe de connexion lors de la première utilisation.

<a name="desktop-oauth"></a>
### Connecter un compte de bureau avec OAuth

Créez un enregistrement d’application auprès de votre fournisseur. Copiez l’URI de redirection locale affichée dans **Paramètres → Fournisseurs de messagerie** dans l’enregistrement du fournisseur. Enregistrez l’ID client et le secret client si le fournisseur l’exige.

- **Google** utilise un enregistrement **Desktop app** avec la portée `https://mail.google.com/`. Ajoutez votre compte aux **Test users** si l’écran de consentement est en mode **Testing**. [OAuth de bureau Google](https://developers.google.com/identity/protocols/oauth2/native-app)
- **Microsoft** utilise la plateforme **Mobile and desktop applications** dans Microsoft Entra. Pour un compte Outlook personnel, sélectionnez un type de compte qui prend en charge les comptes Microsoft personnels. [URI de redirection Microsoft](https://learn.microsoft.com/en-us/entra/identity-platform/reply-url)
- **Yandex** utilise **For user authorization → Web services**. Enregistrez le secret client et autorisez `mail:imap_full` pour l’accès à la messagerie et `mail:smtp` pour l’envoi. [Enregistrement d’application Yandex](https://yandex.com/dev/id/doc/en/register-auth)

Ouvrez **Ajouter un compte** ou **Paramètres → Comptes → Reconnecter** et accordez l’autorisation dans le navigateur du système.

[Türkçe masaüstü OAuth kılavuzu](README.tr.md#masaüstünde-oauth-ile-hesap-bağlama) · [Guía de OAuth de escritorio en español](README.es.md#desktop-oauth) · [Deutsche Desktop-OAuth-Anleitung](README.de.md#desktop-oauth) · [Guide OAuth de bureau en français](README.fr.md#desktop-oauth)

## Prérequis

| Tâche | Prérequis |
| --- | --- |
| Exécuter le binaire serveur précompilé | Un système Linux x86_64 compatible, ses bibliothèques d’exécution et les certificats CA du système, une base PostgreSQL accessible, la configuration de l’application et un navigateur. |
| Initialiser ou mettre à niveau le schéma de la base de données | L’exécutable `plurimail-schema` correspondant et un rôle PostgreSQL propriétaire de la base cible et autorisé à créer des tables. Ce guide utilise PostgreSQL 17. |
| Compiler depuis les sources | Rust et Cargo 1.100.0, Node.js et npm, un compilateur C et un éditeur de liens, CMake, `pkg-config` et les en-têtes OpenSSL. Utilisez Git pour cloner le dépôt. |
| Sauvegarder et restaurer un serveur | Les commandes clientes PostgreSQL `pg_dump`, `pg_restore` et `psql`. |

Le verrou du frontend autorise Node.js 20.19 ou une version ultérieure de la branche 20.x, 22.13 ou une version ultérieure de la branche 22.x, et 23.5 ou une version ultérieure lorsque le backend WASM facultatif est installé. Utilisez une version de Node.js prise en charge pour la compilation. Les exemples utilisent les fichiers de verrouillage Cargo et npm.

### Bibliothèques d’exécution Linux

Exécutez `ldd ./plurimail` pour voir les bibliothèques nécessaires au binaire. Installez les bibliothèques manquantes avec le gestionnaire de paquets de votre distribution. Les versions d’exécution d’OpenSSL dépendent de l’environnement de compilation. Si vous avez besoin d’un binaire pour un autre environnement Linux, compilez-le depuis les sources sur cet environnement.

## Installation sur serveur Linux

Installez et démarrez PostgreSQL avec les paquets de votre distribution. Les exemples utilisent Bash et `sudo`. Le service s’exécute sous son propre compte du système d’exploitation.

### Installer le paquet serveur Linux précompilé

Enregistrez [l’archive serveur Linux](https://github.com/Varyndor/PluriMail/releases/download/v0.0.18/PluriMail-v0.0.18-linux-x86_64.tar.gz) et son [fichier SHA-256](https://github.com/Varyndor/PluriMail/releases/download/v0.0.18/PluriMail-v0.0.18-linux-x86_64.tar.gz.sha256) dans le même répertoire. L’archive cible Linux x86_64. Vérifiez-la et décompressez-la, puis installez les deux binaires.

```bash
sha256sum --check PluriMail-v0.0.18-linux-x86_64.tar.gz.sha256 &&
tar -xzf PluriMail-v0.0.18-linux-x86_64.tar.gz &&
cd PluriMail-v0.0.18-linux-x86_64 &&
sudo install -m 0755 plurimail /usr/local/bin/plurimail &&
sudo install -m 0755 plurimail-schema /usr/local/bin/plurimail-schema
```

Poursuivez avec [la base de données et la configuration](#préparer-la-base-de-données-et-la-configuration).

### Compiler depuis les sources

Installez les outils de compilation, Node.js, npm, Git, `curl` et le paquet de certificats CA du système. Installez la chaîne d’outils Rust dans votre propre compte utilisateur. [Installation de Rust](https://rust-lang.org/install/)

```bash
curl --proto '=https' --tlsv1.2 -fsSL https://sh.rustup.rs | \
  sh -s -- -y --profile minimal --default-toolchain 1.100.0
. "$HOME/.cargo/env"

rustc +1.100.0 --version
node --version
npm --version
```

Clonez l’étiquette de version et compilez le frontend avant le binaire Rust. Utilisez `sudo` lors de l’installation des résultats.

```bash
cd "$HOME"
git clone --branch v0.0.18 --single-branch https://github.com/Varyndor/PluriMail.git plurimail-kaynak
cd plurimail-kaynak
(cd web && npm ci && npm run build)
cargo +1.100.0 build --release --locked -p plurimail --bins --examples

sudo install -m 0755 target/release/plurimail /usr/local/bin/plurimail
sudo install -m 0755 target/release/examples/schema /usr/local/bin/plurimail-schema
```

### Préparer la base de données et la configuration

L’exemple suppose que le compte du système d’exploitation PostgreSQL est `postgres`. Si vous utilisez une base de données distante, créez-y le rôle et la base. La première commande demande le mot de passe PostgreSQL. Utilisez le même mot de passe avec `psql`. [Création de rôle PostgreSQL](https://www.postgresql.org/docs/17/app-createuser.html) · [Création de base PostgreSQL](https://www.postgresql.org/docs/17/app-createdb.html)

```bash
sudo -u postgres createuser --pwprompt --no-superuser --no-createdb --no-createrole plurimail
sudo -u postgres createdb --owner=plurimail plurimail
psql -h 127.0.0.1 -U plurimail -d plurimail -W -c 'select current_user;'
```

Créez le compte de l’application et les répertoires protégés, installez la [configuration d’exemple](plurimail.example.toml) et créez la clé du coffre si le fichier est absent. Utilisez votre éditeur préféré pour renseigner la configuration.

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

Définissez `data_dir`, `listen` et `database_url` comme indiqué. Remplacez `PAROLA` par votre mot de passe PostgreSQL et encodez en pourcentage les caractères réservés tels que `@` sous la forme `%40`. Conservez les sept autres limites positives et délais d’attente de l’exemple, sauf si vous devez les ajuster. [URI de connexion PostgreSQL](https://www.postgresql.org/docs/17/libpq-connect.html#LIBPQ-CONNSTRING-URIS)

```toml
data_dir = "/srv/plurimail/veri"
listen = "127.0.0.1:8787"
database_url = "postgres://plurimail:PAROLA@127.0.0.1:5432/plurimail"
```

Saisissez l’URL de la base de données lorsque vous y êtes invité. La variable d’environnement est transmise à l’outil de schéma pour cette commande.

```bash
sudo -u plurimail bash -c '
  read -rs -p "PostgreSQL connection URL: " PLURIMAIL_DATABASE_URL || exit 1
  printf "\n"
  export PLURIMAIL_DATABASE_URL
  exec /usr/local/bin/plurimail-schema
'
```

### Démarrer le service

Vous pouvez démarrer PluriMail depuis un terminal pour le premier lancement. Pour définir la langue de l’opérateur, utilisez `PLURIMAIL_LANG=en`, `tr`, `es`, `de`, `fr` ou `auto`. La sélection automatique suit la locale de message Linux dans l’ordre `LC_ALL`, `LC_MESSAGES` et `LANG`, puis revient à l’anglais.

```bash
sudo -u plurimail env PLURIMAIL_LANG=en PLURIMAIL_CONFIG=/etc/plurimail/plurimail.toml /usr/local/bin/plurimail
```

Arrêtez l’instance du terminal avant d’activer l’unité systemd suivante. Utilisez le même compte de service, le même exécutable et la même variable `PLURIMAIL_CONFIG` avec les autres gestionnaires de services.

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

Pour une unité existante, ajoutez ou modifiez `Environment=PLURIMAIL_LANG=en` dans la section `[Service]` d’un fichier « drop-in » avec `sudo systemctl edit plurimail`. Exécutez `sudo systemctl daemon-reload` puis `sudo systemctl restart plurimail`. Consultez les erreurs de démarrage avec `sudo journalctl -u plurimail -n 50 --no-pager`. [Configuration des services systemd](https://www.freedesktop.org/software/systemd/man/latest/systemd.service.html)

### Créer le premier mot de passe de connexion

Ouvrez `http://127.0.0.1:8787/` dans un navigateur sur le serveur. Pour vous connecter depuis un autre ordinateur, remplacez `yonetici@sunucu` par votre utilisateur SSH et votre serveur, exécutez la commande depuis votre ordinateur, puis ouvrez-y la même adresse de bouclage. Gardez le terminal connecté. [Redirection OpenSSH](https://man.openbsd.org/ssh)

```bash
ssh -N -L 127.0.0.1:8787:127.0.0.1:8787 yonetici@sunucu
```

Créez votre mot de passe de connexion PluriMail et connectez-vous. Ce mot de passe est distinct de celui du rôle PostgreSQL et des mots de passe de messagerie ou d’application utilisés par votre fournisseur. **Langue → Automatique** utilise la préférence prise en charge de votre navigateur, avec l’anglais comme solution de repli. Choisissez explicitement **English**, **Türkçe**, **Español**, **Deutsch** ou **Français** sur la page de connexion ou dans **Paramètres → Général**. La préférence web est indépendante de la langue de l’opérateur du service.

Une fois la configuration terminée, cette vérification doit afficher `204`.

```bash
curl -sS -o /dev/null -w '%{http_code}\n' http://127.0.0.1:8787/ready
```

## Accès externe en HTTPS

Terminez la première connexion locale avant d’exposer le service. Remplacez `posta.ornek.com` dans tout l’exemple par votre propre nom d’hôte. Faites pointer ses enregistrements d’adresse DNS vers le serveur. Vérifiez que les noms annoncés en IPv4 et IPv6 peuvent atteindre le proxy inverse. Autorisez les ports TCP 80 et 443 selon vos besoins. Laissez PostgreSQL sur le port 5432 et PluriMail sur le port 8787 accessibles localement. [Validation HTTP-01 de Let’s Encrypt](https://letsencrypt.org/docs/challenge-types/#http-01-challenge)

<details>
<summary>Exemple avec Nginx et Certbot</summary>

Installez et démarrez Nginx, puis installez Certbot. L’exemple suppose que Nginx inclut `/etc/nginx/conf.d/*.conf` dans son bloc `http`. Créez d’abord la configuration HTTP seule pour la validation du certificat.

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

Une fois le certificat délivré par Certbot, remplacez la configuration par le proxy inverse HTTPS suivant. Utilisez les chemins réels des certificats. La taille de téléversement dans Nginx doit être adaptée à la limite de pièces jointes configurée dans PluriMail.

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

Le proxy de l’exemple se connecte via la boucle locale. Définissez `PLURIMAIL_TRUSTED_PROXY_IP=127.0.0.1` sur le service pour qu’il puisse utiliser l’adresse du client. Ajoutez un hook de renouvellement de certificat et vérifiez-le avec Certbot.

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

Si votre paquet fournit `certbot.timer`, activez-le avec `sudo systemctl enable --now certbot.timer`. Sinon, planifiez `certbot renew`. Vérifiez la connexion en HTTPS et assurez-vous que `/ready` renvoie `204`. [Renouvellement des certificats avec Certbot](https://eff-certbot.readthedocs.io/en/stable/using.html#renewing-certificates)

</details>

## Ajouter un compte de messagerie

Dans **Ajouter un compte**, saisissez l’adresse électronique complète et choisissez **Rechercher les serveurs**. Utilisez un mot de passe d’application lorsque votre fournisseur l’exige. Renseignez les paramètres IMAP ou SMTP manquants dans **Paramètres avancés du serveur**. Choisissez **Recevoir uniquement le courrier** pour un compte que vous utiliserez en lecture. Votre hôte doit pouvoir résoudre les noms des fournisseurs et joindre leurs points de terminaison HTTPS, IMAP et SMTP.

### Connecter Google, Microsoft et Yandex sur le serveur

Créez un enregistrement d’application distinct pour cette installation. Dans **Paramètres → Fournisseurs de messagerie**, copiez l’URI de redirection dans l’enregistrement du fournisseur, par exemple `https://posta.ornek.com/oauth/callback`. Enregistrez l’ID client et le secret dans PluriMail, puis connectez le compte depuis **Ajouter un compte**.

- **Gmail.** Utilisez **Web application** dans Google Auth Platform. Ajoutez l’URI aux **Authorized redirect URIs** et la portée `https://mail.google.com/` sous **Data Access**. Pour une application **External** en mode **Testing**, ajoutez votre compte aux **Test users**. Dans ce cas, Google limite le jeton de rafraîchissement Gmail à sept jours. [OAuth web Google](https://developers.google.com/identity/protocols/oauth2/web-server) · [Portée Gmail](https://developers.google.com/workspace/gmail/imap/xoauth2-protocol) · [Expiration des jetons](https://developers.google.com/identity/protocols/oauth2#expiration)
- **Outlook et Microsoft 365.** Enregistrez une application dans Microsoft Entra. Choisissez un type de compte qui prend en charge les comptes Microsoft personnels si vous utilisez Outlook.com. Ajoutez l’URI sous **Web** et créez un secret client. PluriMail demande `IMAP.AccessAsUser.All` pour l’accès à la messagerie, `SMTP.Send` pour l’envoi et `offline_access` pour renouveler l’accès. Activez IMAP dans Outlook.com. Pour les comptes d’organisation, vérifiez IMAP et SMTP AUTH auprès de votre administrateur. [Enregistrement d’application Microsoft](https://learn.microsoft.com/en-us/entra/identity-platform/quickstart-register-app) · [Autorisations de messagerie Microsoft](https://learn.microsoft.com/en-us/exchange/client-developer/legacy-protocols/how-to-authenticate-an-imap-pop-smtp-application-by-using-oauth)
- **Yandex Mail.** Utilisez **Web services**, ajoutez l’URI de redirection et accordez `mail:imap_full` et `mail:smtp` selon vos besoins. Activez IMAP et OAuth dans les paramètres du client de messagerie de Yandex Mail. [Enregistrement d’application Yandex](https://yandex.com/dev/id/doc/en/register-auth) · [Autorisations de messagerie Yandex](https://yandex.ru/support/yandex-360/business/mail/ru/web/security/oauth.html)

Si la redirection échoue, comparez le schéma, le nom d’hôte, le port s’il est présent et le chemin `/oauth/callback` dans le navigateur, les paramètres de PluriMail et l’enregistrement du fournisseur. Utilisez **Paramètres → Comptes → Reconnecter** pour accorder à nouveau l’accès.

### Après la connexion

Associez les dossiers du serveur depuis **Paramètres → Dossiers** si nécessaire. Le courrier apparaît une fois la boîte de réception associée. **Toutes les boîtes de réception** affiche la liste combinée lorsque vous avez au moins deux comptes. Sélectionnez un compte individuel dans le panneau latéral pour voir ses dossiers.

Pour répondre à un message transféré depuis une autre adresse, associez l’adresse à la boîte de réception dans **Paramètres → Adresses d’envoi**. Choisissez l’adresse dans **De** lors de la rédaction.

### Dépannage

- `/ready` renvoie `503` tant que le premier mot de passe n’est pas défini. S’il renvoie toujours `503`, utilisez `sudo journalctl -u plurimail -n 50 --no-pager` pour vérifier la base de données, le schéma et l’accès au fichier `key`.
- Si Nginx renvoie `502`, vérifiez `curl -I http://127.0.0.1:8787/ready` et `sudo systemctl status plurimail` sur le serveur.
- Si la boîte de réception d’un compte reste vide, vérifiez l’association de ses dossiers. Si l’authentification échoue, vérifiez l’adresse de la boîte aux lettres, l’exigence de mot de passe d’application et les autorisations du fournisseur.

## Sécurité et confidentialité

| Sujet | Comportement |
| --- | --- |
| Mot de passe de connexion | Haché avec Argon2id. |
| Identifiants de messagerie et secrets OAuth | Chiffrés avec la clé de l’application via AES-256-GCM. |
| Session web | Conservée dans la mémoire du processus pendant 12 heures au maximum. |
| Session de bureau | Rouverte avec le même profil. **Se déconnecter** supprime la session enregistrée. |
| Images distantes | Bloquées par défaut et chargées uniquement pour le message ouvert, à la demande. |
| Données de messagerie | Les comptes, dossiers, en-têtes, corps et textes de recherche sont stockés dans la base PostgreSQL de l’installation. Le courrier d’origine reste chez votre fournisseur. |
| Sauvegarde | Comprend le vidage PostgreSQL, la clé du coffre, les paramètres OAuth enregistrés et les fichiers de la file d’envoi. |

## Sauvegarder, mettre à niveau et restaurer

Les commandes du service utilisent systemd. Utilisez les commandes équivalentes de votre gestionnaire de services si nécessaire.

### Sauvegarder le serveur

```bash
sudo -u plurimail env PLURIMAIL_CONFIG=/etc/plurimail/plurimail.toml \
  /usr/local/bin/plurimail --backup
```

La commande affiche le répertoire de sauvegarde. Conservez l’ensemble du répertoire dans un stockage protégé avec une copie de `/etc/plurimail/plurimail.toml`. Le vidage de la base de données, la clé du coffre, les paramètres OAuth enregistrés et les fichiers de la file d’envoi font partie de la même sauvegarde.

### Mettre à niveau le schéma 11 vers 14

v0.0.18 utilise le schéma 14. Préparez l’archive serveur Linux vérifiée ou compilez l’étiquette v0.0.18 avant la fenêtre de maintenance. Utilisez la même session Bash pour les commandes de mise à niveau. Dans le répertoire de l’archive extraite, définissez les chemins ci-dessous. Si vous compilez depuis les sources, utilisez plutôt les chemins absolus de `target/release/plurimail` et `target/release/examples/schema`.

```bash
plurimail_new="$PWD/plurimail"
plurimail_schema_new="$PWD/plurimail-schema"
```

Confirmez que l’installation active fonctionne sur le schéma 11. Suspendez les nouvelles requêtes et laissez les envois en cours se terminer. Cette étape crée un répertoire de retour arrière unique et protégé avant l’arrêt du service et la sauvegarde de ses données. Notez les deux chemins affichés par les commandes. Si une tentative s’arrête après le changement de configuration ou des binaires du service, utilisez le répertoire de retour arrière d’origine avant d’en commencer une nouvelle.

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

Laissez la base de données et le répertoire de données d’origine disponibles pour le retour arrière. Créez la base vide `plurimail_v0018` et une configuration distincte. Dans l’éditeur, définissez `database_url` sur cette base et `data_dir` sur un nouveau chemin vide dont le répertoire parent est accessible en écriture au compte de service. Utilisez le même format d’URL sur une seule ligne, entre guillemets doubles, que dans la configuration d’exemple.

```bash
upgrade_conf=
sudo -u postgres createdb --owner=plurimail plurimail_v0018 &&
upgrade_conf=$(sudo -u plurimail mktemp /etc/plurimail/plurimail.14.XXXXXXXX.toml) &&
sudo install -o plurimail -g plurimail -m 0600 \
  /etc/plurimail/plurimail.toml "$upgrade_conf" &&
sudo -u plurimail nano "$upgrade_conf"
```

Poursuivez après avoir confirmé les deux cibles dans la nouvelle configuration. L’ancien binaire restaure la sauvegarde dans la cible vide. Le nouvel outil de schéma lit l’URL dans la même configuration et vérifie le nom de la base d’exemple avant de migrer. Les binaires et la configuration active ne sont remplacés qu’après la réussite de la restauration et de la migration.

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

Attendez que `/ready` renvoie `204`. Vérifiez la connexion, les comptes et les dossiers avant de rouvrir le trafic public.

```bash
curl -sS -o /dev/null -w '%{http_code}\n' http://127.0.0.1:8787/ready
```

### Revenir à la version précédente

Utilisez le répertoire de retour arrière affiché avant l’arrêt du service. Conservez les données mises à niveau pour inspection. Si le nouveau service a traité du courrier, examinez les messages envoyés et les actions IMAP avant de remettre l’ancienne file en ligne. Ces commandes vérifient les fichiers enregistrés avant d’arrêter le service et de restaurer les binaires et la configuration d’origine.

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

Vérifiez la connexion et `/hazir` sur le service restauré avant de rétablir le trafic public.

```bash
curl -sS -o /dev/null -w '%{http_code}\n' http://127.0.0.1:8787/hazir
```

### Restaurer une sauvegarde dans une installation vide

Utilisez la version de PluriMail correspondant au schéma de la sauvegarde. Saisissez le répertoire de la sauvegarde terminée lorsque vous y êtes invité. Dans l’éditeur, pointez `database_url` vers la nouvelle base `plurimail_geri` et `data_dir` vers un nouveau chemin vide, par exemple `/srv/plurimail/geri-veri`. Le répertoire parent doit être accessible en écriture au compte de service. Laissez la cible sans clé de coffre ni schéma. Les commandes enregistrent la configuration précédente sous un chemin protégé unique et activent la nouvelle configuration une fois la restauration réussie.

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

Vérifiez la connexion, les comptes et les dossiers avant de retirer les anciennes cibles.

## Licence

PluriMail est publié sous la [GNU Affero General Public License v3](LICENSE) (`AGPL-3.0-only`). Consultez [l’avis de copyright et d’attribution](NOTICE.md) et la [politique relative au nom et au logo](TRADEMARKS.md).
