# PluriMail

`v0.0.18` · [English](README.md) · [Türkçe](README.tr.md) · [Deutsch](README.de.md) · [Français](README.fr.md) · [Changelog](CHANGELOG.es.md) · [Licencia](LICENSE) · [Sitio oficial](https://plurimail.com/)

PluriMail es un cliente de correo gratuito y de código abierto que reúne tus cuentas de correo existentes en una sola bandeja de entrada. Instálalo en Windows o Linux, o alójalo en tu propio servidor Linux y úsalo en un navegador.

| Sección | Qué cubre |
| --- | --- |
| [Sistema](#sistema) | Componentes y límites de funcionamiento |
| [Funciones](#funciones) | Bandeja de entrada compartida, carpetas, búsqueda, redacción y envío |
| [Instalación en el escritorio](#instalación-en-el-escritorio) | Paquetes para Windows y Linux, primer inicio y copias de seguridad |
| [Cómo funciona](#cómo-funciona) | Sincronización IMAP, PostgreSQL y la cola SMTP |
| [Requisitos](#requisitos) | Paquetes precompilados y compilaciones desde el código fuente |
| [Instalación en un servidor Linux](#instalación-en-un-servidor-linux) | Base de datos, configuración, systemd y primer inicio de sesión |
| [Acceso externo por HTTPS](#acceso-externo-por-https) | Proxy inverso y TLS |
| [Añadir una cuenta de correo](#añadir-una-cuenta-de-correo) | Conexiones con contraseña y OAuth |
| [Seguridad y privacidad](#seguridad-y-privacidad) | Cifrado, sesiones y almacenamiento de datos |
| [Copia de seguridad, actualización y restauración](#copia-de-seguridad-actualización-y-restauración) | Copias protegidas, actualizaciones del esquema y reversión |

## Sistema

PluriMail es una única aplicación Rust. Axum sirve HTTP, Tokio ejecuta el trabajo en segundo plano y SQLx accede a PostgreSQL. La vista rápida del buzón usa React y TypeScript. Vite la compila en recursos que sirve el binario de Rust. Un paquete precompilado incluye estos recursos.

Cada instalación atiende a un solo usuario. La entrega del correo y el almacenamiento en origen siguen a cargo de tu proveedor de correo. PluriMail se conecta por IMAP y SMTP. El guardado continuo de borradores, la lectura sin conexión y las notificaciones de escritorio no forman parte del conjunto de funciones actual.

## Funciones

- Con dos o más cuentas, **Todas las bandejas de entrada** se abre de forma predeterminada. Cada fila muestra su cuenta de origen. Los recuentos de no leídos, la ordenación y la paginación abarcan toda la selección.
- Conecta con una contraseña de correo o de aplicación, descubre la configuración del servidor a partir de la dirección de correo o usa OAuth de Google, Microsoft o Yandex. **Cuentas → Reordenar** cambia el orden de las cuentas.
- Hay seis carpetas locales integradas. En la primera conexión, se asigna un rol estándar cuando el servidor ofrece una única carpeta seleccionable para ese rol. Usa **Configuración → Carpetas** para asignar carpetas IMAP existentes a nombres locales.
- Busca en el remitente, el asunto, la vista previa y el texto almacenado de los mensajes. Filtra los mensajes sin leer o destacados y ordena por fecha, remitente o asunto. Cada página contiene hasta 50 mensajes.
- Las imágenes remotas empiezan bloqueadas. Los archivos adjuntos se obtienen de IMAP cuando los solicitas. Redacta correo con formato, añade firmas, guarda borradores y quita los archivos adjuntos originales al reenviar.
- Configura una dirección de envío para el correo reenviado. PluriMail rellena **De** cuando una cabecera de entrega de confianza coincide exactamente con una dirección configurada.
- La entrega por SMTP y la copia en Enviados tienen estados independientes. Los mensajes con entrega incierta siguen disponibles para revisarlos.

## Cómo funciona

Al iniciar, PluriMail comprueba su almacén de credenciales, recupera la cola saliente y escalona las tareas de las cuentas. Genera el buzón principal en la primera solicitud y actualiza la lista, el panel de lectura o las carpetas mientras navegas. La vista rápida de `/uygulama` lee el correo almacenado por HTTP.

Cada cuenta tiene una tarea IMAP. Espera en IDLE en la Bandeja de entrada y sincroniza la Bandeja de entrada antes que las demás carpetas seleccionadas. Guarda las cabeceras en lotes de 128 y obtiene los cuerpos que faltan en rondas de ocho, dando prioridad al mensaje abierto. PluriMail usa CONDSTORE para los cambios de marca, QRESYNC y VANISHED para los UID eliminados, y MOVE, UIDPLUS y COPYUID para los movimientos cuando el servidor los admite.

PostgreSQL se encarga de la búsqueda, los filtros, la ordenación y la paginación. Una cuenta, una carpeta, UIDVALIDITY y UID identifican cada mensaje.

## Instalación en el escritorio

Obtén el paquete para tu sistema operativo y su archivo `.sha256` en la [versión v0.0.18](https://github.com/Varyndor/PluriMail/releases/tag/v0.0.18).

### Windows Desktop (.exe)

Para Windows 10 22H2 y Windows 11 (x64), [descarga el instalador de Windows](https://github.com/Varyndor/PluriMail/releases/download/v0.0.18/PluriMail_0.0.18_windows-desktop_x64-setup.exe) y su [archivo SHA-256](https://github.com/Varyndor/PluriMail/releases/download/v0.0.18/PluriMail_0.0.18_windows-desktop_x64-setup.exe.sha256). Después de instalar, abre **PluriMail** desde el menú Inicio.

### Linux Desktop (.deb)

Usa el mismo paquete en Debian 13 y Ubuntu 24.04 LTS (amd64). [Descarga el paquete de escritorio para Linux](https://github.com/Varyndor/PluriMail/releases/download/v0.0.18/PluriMail_0.0.18_linux-desktop_amd64.deb) y su [archivo SHA-256](https://github.com/Varyndor/PluriMail/releases/download/v0.0.18/PluriMail_0.0.18_linux-desktop_amd64.deb.sha256).

Ábrelo con tu gestor de paquetes o usa APT desde el directorio de descarga.

```bash
sudo apt install ./PluriMail_0.0.18_linux-desktop_amd64.deb
```

### Primer inicio e idioma

El paquete de escritorio incluye PostgreSQL. Crea tu contraseña de inicio de sesión de PluriMail en el primer inicio y elige **Añadir cuenta**. Usa la contraseña de correo o la contraseña de aplicación que acepte tu proveedor.

**Escritorio → Idioma** ofrece **Automático**, **English**, **Türkçe**, **Español**, **Deutsch** y **Français**. La opción automática usa un idioma compatible del sistema operativo y recurre al inglés si no hay coincidencia. Los cambios se aplican después de **Escritorio → Salir de PluriMail** y de volver a abrir la aplicación. Si **Ejecutar en segundo plano** está activado, cerrar la ventana mantiene la sincronización en marcha. El instalador de Windows tiene su propia selección de idioma. **Iniciar PluriMail al iniciar sesión** controla el inicio automático.

Haz una copia de seguridad del perfil con **Archivo → Copia de seguridad** antes de actualizar. Instala el nuevo paquete con la misma cuenta del sistema operativo. Si PluriMail te pide actualizar el perfil, usa **Archivo → Actualizar perfil**. Para restaurar, usa **Archivo → Restaurar desde copia de seguridad**. Un perfil de otra instalación requiere su propia contraseña de inicio de sesión la primera vez.

<a name="desktop-oauth"></a>
### Conectar una cuenta de escritorio con OAuth

Crea un registro de aplicación en tu proveedor. Copia la URL de devolución local que aparece en **Configuración → Proveedores de correo** en el registro del proveedor. Guarda el ID de cliente y el secreto de cliente si el proveedor lo exige.

- **Google** usa un registro de tipo **Desktop app** con el ámbito `https://mail.google.com/`. Añade tu cuenta a **Test users** si la pantalla de consentimiento está en **Testing**. [OAuth de escritorio de Google](https://developers.google.com/identity/protocols/oauth2/native-app)
- **Microsoft** usa la plataforma **Mobile and desktop applications** en Microsoft Entra. Para una cuenta personal de Outlook, selecciona un tipo de cuenta que admita cuentas personales de Microsoft. [URI de redirección de Microsoft](https://learn.microsoft.com/en-us/entra/identity-platform/reply-url)
- **Yandex** usa **For user authorization → Web services**. Guarda el secreto de cliente y permite `mail:imap_full` para el acceso al correo y `mail:smtp` para el envío. [Registro de aplicaciones de Yandex](https://yandex.com/dev/id/doc/en/register-auth)

Abre **Añadir cuenta** o **Configuración → Cuentas → Volver a conectar** y concede el permiso en el navegador del sistema.

[Türkçe masaüstü OAuth kılavuzu](README.tr.md#masaüstünde-oauth-ile-hesap-bağlama) · [Guía de OAuth de escritorio en español](README.es.md#desktop-oauth) · [Deutsche Desktop-OAuth-Anleitung](README.de.md#desktop-oauth) · [Guide OAuth de bureau en français](README.fr.md#desktop-oauth)

## Requisitos

| Tarea | Requisitos |
| --- | --- |
| Ejecutar el binario precompilado del servidor | Un sistema Linux x86_64 compatible, sus bibliotecas de tiempo de ejecución y los certificados CA del sistema, una base de datos PostgreSQL accesible, la configuración de la aplicación y un navegador. |
| Inicializar o actualizar el esquema de la base de datos | El ejecutable `plurimail-schema` correspondiente y un rol de PostgreSQL que sea propietario de la base de datos de destino y pueda crear tablas. Esta guía usa PostgreSQL 17. |
| Compilar desde el código fuente | Rust y Cargo 1.100.0, Node.js y npm, un compilador y un enlazador de C, CMake, `pkg-config` y las cabeceras de OpenSSL. Usa Git para clonar el repositorio. |
| Hacer copias de seguridad de un servidor y restaurarlas | Los comandos de cliente de PostgreSQL `pg_dump`, `pg_restore` y `psql`. |

El archivo de bloqueo del frontend permite Node.js 20.19 o posterior en la serie 20.x, 22.13 o posterior en 22.x y 23.5 o posterior cuando está instalado el backend WASM opcional. Usa una versión de Node.js compatible para la compilación. Los ejemplos usan los archivos de bloqueo de Cargo y npm.

### Bibliotecas de tiempo de ejecución de Linux

Ejecuta `ldd ./plurimail` para ver qué bibliotecas necesita el binario. Instala las que falten con el gestor de paquetes de tu distribución. Las versiones en tiempo de ejecución de OpenSSL dependen del entorno de compilación. Si necesitas un binario para otro entorno Linux, compílalo desde el código fuente en ese entorno.

## Instalación en un servidor Linux

Instala e inicia PostgreSQL con los paquetes de tu distribución. Los ejemplos usan Bash y `sudo`. El servicio se ejecuta con su propia cuenta del sistema operativo.

### Instalar el paquete de servidor Linux precompilado

Guarda el [archivo del servidor Linux](https://github.com/Varyndor/PluriMail/releases/download/v0.0.18/PluriMail-v0.0.18-linux-x86_64.tar.gz) y su [archivo SHA-256](https://github.com/Varyndor/PluriMail/releases/download/v0.0.18/PluriMail-v0.0.18-linux-x86_64.tar.gz.sha256) en el mismo directorio. El archivo está destinado a Linux x86_64. Verifícalo, descomprímelo e instala ambos binarios.

```bash
sha256sum --check PluriMail-v0.0.18-linux-x86_64.tar.gz.sha256 &&
tar -xzf PluriMail-v0.0.18-linux-x86_64.tar.gz &&
cd PluriMail-v0.0.18-linux-x86_64 &&
sudo install -m 0755 plurimail /usr/local/bin/plurimail &&
sudo install -m 0755 plurimail-schema /usr/local/bin/plurimail-schema
```

Continúa con [la base de datos y la configuración](#preparar-la-base-de-datos-y-la-configuración).

### Compilar desde el código fuente

Instala las herramientas de compilación, Node.js, npm, Git, `curl` y el paquete de certificados CA del sistema. Instala la cadena de herramientas de Rust en tu propia cuenta de usuario. [Instalación de Rust](https://rust-lang.org/install/)

```bash
curl --proto '=https' --tlsv1.2 -fsSL https://sh.rustup.rs | \
  sh -s -- -y --profile minimal --default-toolchain 1.100.0
. "$HOME/.cargo/env"

rustc +1.100.0 --version
node --version
npm --version
```

Clona la etiqueta de la versión y compila el frontend antes que el binario de Rust. Usa `sudo` al instalar los resultados.

```bash
cd "$HOME"
git clone --branch v0.0.18 --single-branch https://github.com/Varyndor/PluriMail.git plurimail-kaynak
cd plurimail-kaynak
(cd web && npm ci && npm run build)
cargo +1.100.0 build --release --locked -p plurimail --bins --examples

sudo install -m 0755 target/release/plurimail /usr/local/bin/plurimail
sudo install -m 0755 target/release/examples/schema /usr/local/bin/plurimail-schema
```

### Preparar la base de datos y la configuración

El ejemplo supone que la cuenta del sistema operativo de PostgreSQL es `postgres`. Si usas una base de datos remota, crea allí el rol y la base de datos. El primer comando pide la contraseña de PostgreSQL. Usa la misma contraseña con `psql`. [createuser de PostgreSQL](https://www.postgresql.org/docs/17/app-createuser.html) · [createdb de PostgreSQL](https://www.postgresql.org/docs/17/app-createdb.html)

```bash
sudo -u postgres createuser --pwprompt --no-superuser --no-createdb --no-createrole plurimail
sudo -u postgres createdb --owner=plurimail plurimail
psql -h 127.0.0.1 -U plurimail -d plurimail -W -c 'select current_user;'
```

Crea la cuenta de la aplicación y los directorios protegidos, instala la [configuración de ejemplo](plurimail.example.toml) y crea la clave del almacén si el archivo no existe. Usa tu editor preferido para preparar la configuración.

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

Define `data_dir`, `listen` y `database_url` como se muestra. Usa tu contraseña de PostgreSQL en lugar de `PAROLA` y codifica como porcentaje los caracteres reservados, por ejemplo `@` como `%40`. Mantén los otros siete límites positivos y tiempos de espera de la muestra salvo que necesites ajustarlos. [URI de conexión de PostgreSQL](https://www.postgresql.org/docs/17/libpq-connect.html#LIBPQ-CONNSTRING-URIS)

```toml
data_dir = "/srv/plurimail/veri"
listen = "127.0.0.1:8787"
database_url = "postgres://plurimail:PAROLA@127.0.0.1:5432/plurimail"
```

Introduce la URL de la base de datos cuando se te pida. La variable de entorno se pasa a la herramienta de esquema para este comando.

```bash
sudo -u plurimail bash -c '
  read -rs -p "PostgreSQL connection URL: " PLURIMAIL_DATABASE_URL || exit 1
  printf "\n"
  export PLURIMAIL_DATABASE_URL
  exec /usr/local/bin/plurimail-schema
'
```

### Iniciar el servicio

Puedes iniciar PluriMail desde un terminal para la primera ejecución. Para establecer el idioma del operador, usa `PLURIMAIL_LANG=en`, `tr`, `es`, `de`, `fr` o `auto`. La selección automática sigue la configuración regional de los mensajes de Linux en el orden `LC_ALL`, `LC_MESSAGES` y `LANG`, y recurre al inglés si no hay coincidencia.

```bash
sudo -u plurimail env PLURIMAIL_LANG=en PLURIMAIL_CONFIG=/etc/plurimail/plurimail.toml /usr/local/bin/plurimail
```

Detén la instancia del terminal antes de habilitar la unidad de systemd siguiente. Usa la misma cuenta de servicio, el mismo ejecutable y `PLURIMAIL_CONFIG` para otros gestores de servicios.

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

Para una unidad existente, añade o cambia `Environment=PLURIMAIL_LANG=en` en la sección `[Service]` de un drop-in con `sudo systemctl edit plurimail`. Ejecuta `sudo systemctl daemon-reload` y `sudo systemctl restart plurimail`. Consulta los errores de inicio con `sudo journalctl -u plurimail -n 50 --no-pager`. [Configuración de servicios de systemd](https://www.freedesktop.org/software/systemd/man/latest/systemd.service.html)

### Crear la primera contraseña de inicio de sesión

Abre `http://127.0.0.1:8787/` en un navegador del servidor. Para conectarte desde otro equipo, sustituye `yonetici@sunucu` por tu usuario y servidor SSH, ejecuta el comando desde tu equipo y abre allí la misma dirección de bucle local. Mantén el terminal conectado. [Reenvío de OpenSSH](https://man.openbsd.org/ssh)

```bash
ssh -N -L 127.0.0.1:8787:127.0.0.1:8787 yonetici@sunucu
```

Crea tu contraseña de inicio de sesión de PluriMail e inicia sesión. Esta contraseña es independiente de la contraseña del rol de PostgreSQL y de las contraseñas de correo o de aplicación que usa tu proveedor. **Idioma → Automático** usa la preferencia compatible de tu navegador y recurre al inglés si no hay coincidencia. Elige **English**, **Türkçe**, **Español**, **Deutsch** o **Français** explícitamente en la página de inicio de sesión o en **Configuración → General**. La preferencia web es independiente del idioma del operador del servicio.

Cuando la configuración esté completa, esta comprobación debe imprimir `204`.

```bash
curl -sS -o /dev/null -w '%{http_code}\n' http://127.0.0.1:8787/ready
```

## Acceso externo por HTTPS

Completa el primer inicio de sesión local antes de exponer el servicio. Sustituye `posta.ornek.com` en todo el ejemplo por tu propio nombre de host. Apunta sus registros de dirección DNS al servidor. Asegúrate de que los nombres anunciados por IPv4 e IPv6 puedan llegar al proxy inverso. Permite los puertos TCP 80 y 443 según sea necesario. Mantén PostgreSQL en el puerto 5432 y PluriMail en el puerto 8787 accesibles localmente. [Validación HTTP-01 de Let’s Encrypt](https://letsencrypt.org/docs/challenge-types/#http-01-challenge)

<details>
<summary>Ejemplo con Nginx y Certbot</summary>

Instala e inicia Nginx y, a continuación, instala Certbot. El ejemplo supone que Nginx incluye `/etc/nginx/conf.d/*.conf` en su bloque `http`. Crea primero la configuración solo HTTP para el desafío del certificado.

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

Cuando Certbot emita el certificado, sustituye la configuración por el siguiente proxy inverso HTTPS. Usa las rutas reales de los certificados. El tamaño de subida en Nginx debe adaptarse al límite de archivos adjuntos configurado en PluriMail.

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

El proxy del ejemplo se conecta a través de la interfaz de bucle local. Define `PLURIMAIL_TRUSTED_PROXY_IP=127.0.0.1` en el servicio para que pueda usar la dirección del cliente. Añade un hook de renovación del certificado y compruébalo con Certbot.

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

Si tu paquete incluye `certbot.timer`, habilítalo con `sudo systemctl enable --now certbot.timer`. De lo contrario, programa `certbot renew`. Verifica el inicio de sesión por HTTPS y comprueba que `/ready` devuelve `204`. [Renovación de certificados de Certbot](https://eff-certbot.readthedocs.io/en/stable/using.html#renewing-certificates)

</details>

## Añadir una cuenta de correo

En **Añadir cuenta**, introduce la dirección de correo completa y elige **Buscar servidores**. Usa una contraseña de aplicación cuando tu proveedor la exija. Completa los datos IMAP o SMTP que falten en **Configuración avanzada del servidor**. Elige **Recibir solo correo** para una cuenta que usarás para leer. Tu host debe poder resolver los nombres de los proveedores y llegar a sus puntos de conexión HTTPS, IMAP y SMTP.

### Conectar Google, Microsoft y Yandex en el servidor

Crea un registro de aplicación independiente para esta instalación. En **Configuración → Proveedores de correo**, copia la URL de devolución en el registro del proveedor, por ejemplo `https://posta.ornek.com/oauth/callback`. Guarda el ID de cliente y el secreto en PluriMail y conecta desde **Añadir cuenta**.

- **Gmail.** Usa **Web application** en Google Auth Platform. Añade la URI a **Authorized redirect URIs** y el ámbito `https://mail.google.com/` en **Data Access**. Para una aplicación **External** en **Testing**, añade tu cuenta a **Test users**. En este caso, Google limita el token de actualización de Gmail a siete días. [OAuth web de Google](https://developers.google.com/identity/protocols/oauth2/web-server) · [Ámbito de Gmail](https://developers.google.com/workspace/gmail/imap/xoauth2-protocol) · [Caducidad de los tokens](https://developers.google.com/identity/protocols/oauth2#expiration)
- **Outlook y Microsoft 365.** Registra una aplicación en Microsoft Entra. Elige un tipo de cuenta que admita cuentas personales de Microsoft si usas Outlook.com. Añade la URI en **Web** y crea un secreto de cliente. PluriMail solicita `IMAP.AccessAsUser.All` para el acceso al correo, `SMTP.Send` para el envío y `offline_access` para renovar el acceso. Habilita IMAP en Outlook.com. Para cuentas de organización, consulta IMAP y SMTP AUTH con tu administrador. [Registro de aplicaciones de Microsoft](https://learn.microsoft.com/en-us/entra/identity-platform/quickstart-register-app) · [Permisos de correo de Microsoft](https://learn.microsoft.com/en-us/exchange/client-developer/legacy-protocols/how-to-authenticate-an-imap-pop-smtp-application-by-using-oauth)
- **Yandex Mail.** Usa **Web services**, añade la URL de devolución y concede `mail:imap_full` y `mail:smtp` según sea necesario. Habilita IMAP y OAuth en la configuración del cliente de correo de Yandex Mail. [Registro de aplicaciones de Yandex](https://yandex.com/dev/id/doc/en/register-auth) · [Permisos de correo de Yandex](https://yandex.ru/support/yandex-360/business/mail/ru/web/security/oauth.html)

Si la redirección falla, compara el esquema, el nombre de host, el puerto si lo hay y la ruta `/oauth/callback` en el navegador, la configuración de PluriMail y el registro del proveedor. Usa **Configuración → Cuentas → Volver a conectar** para conceder el acceso de nuevo.

### Después de conectar

Asigna las carpetas del servidor desde **Configuración → Carpetas** si es necesario. El correo aparece una vez asignada la Bandeja de entrada. **Todas las bandejas de entrada** muestra la lista combinada cuando tienes al menos dos cuentas. Selecciona una cuenta individual en el panel lateral para ver sus carpetas.

Para responder a correo reenviado desde otra dirección, vincula la dirección al buzón en **Configuración → Direcciones de envío**. Elige la dirección en **De** al redactar.

### Solución de problemas

- `/ready` devuelve `503` antes de establecer la primera contraseña. Si sigue devolviendo `503`, usa `sudo journalctl -u plurimail -n 50 --no-pager` para comprobar la base de datos, el esquema y el acceso al archivo `key`.
- Si Nginx devuelve `502`, comprueba `curl -I http://127.0.0.1:8787/ready` y `sudo systemctl status plurimail` en el servidor.
- Si la Bandeja de entrada de una cuenta sigue vacía, comprueba la asignación de carpetas. Si falla la autenticación, comprueba la dirección del buzón, si se exige una contraseña de aplicación y los permisos del proveedor.

## Seguridad y privacidad

| Tema | Comportamiento |
| --- | --- |
| Contraseña de inicio de sesión | Se guarda con hash Argon2id. |
| Credenciales de correo y secretos de OAuth | Se cifran con la clave de la aplicación mediante AES-256-GCM. |
| Sesión web | Se mantiene en la memoria del proceso hasta 12 horas. |
| Sesión de escritorio | Se reabre con el mismo perfil. **Cerrar sesión** elimina la sesión guardada. |
| Imágenes remotas | Empiezan bloqueadas y solo se cargan para el mensaje abierto cuando lo solicitas. |
| Datos de correo | Las cuentas, carpetas, cabeceras, cuerpos y texto de búsqueda se guardan en la base de datos PostgreSQL de la instalación. El correo original permanece en tu proveedor. |
| Copia de seguridad | Incluye el volcado de PostgreSQL, la clave del almacén, la configuración de OAuth guardada y los archivos de la cola saliente. |

## Copia de seguridad, actualización y restauración

Los comandos del servicio usan systemd. Usa los comandos equivalentes de tu gestor de servicios si es necesario.

### Hacer una copia de seguridad del servidor

```bash
sudo -u plurimail env PLURIMAIL_CONFIG=/etc/plurimail/plurimail.toml \
  /usr/local/bin/plurimail --backup
```

El comando imprime el directorio de la copia de seguridad. Conserva todo el directorio junto en un almacenamiento protegido con una copia de `/etc/plurimail/plurimail.toml`. El volcado de la base de datos, la clave del almacén, la configuración de OAuth guardada y los archivos de la cola saliente pertenecen a la misma copia de seguridad.

### Actualizar del esquema 11 al 14

v0.0.18 usa el esquema 14. Prepara el archivo del servidor Linux verificado o compila la etiqueta v0.0.18 antes de la ventana de mantenimiento. Usa la misma sesión de Bash para los comandos de actualización. En el directorio del archivo extraído, define las rutas siguientes. Si compilas desde el código fuente, usa en su lugar las rutas absolutas de `target/release/plurimail` y `target/release/examples/schema`.

```bash
plurimail_new="$PWD/plurimail"
plurimail_schema_new="$PWD/plurimail-schema"
```

Confirma que la instalación activa funciona con el esquema 11. Pausa las solicitudes nuevas y deja que terminen los envíos en curso. Este paso crea un directorio de reversión único y protegido antes de detener el servicio y hacer una copia de seguridad de sus datos. Anota las dos rutas que imprimen los comandos. Si un intento se detiene después de cambiar la configuración del servicio o los binarios, usa el directorio de reversión original antes de empezar un nuevo intento.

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

Deja disponibles la base de datos y el directorio de datos originales para la reversión. Crea la base de datos vacía `plurimail_v0018` y una configuración independiente. En el editor, define `database_url` con esa base de datos y `data_dir` con una ruta nueva y vacía y un directorio padre en el que pueda escribir la cuenta de servicio. Usa el mismo formato de URL de una sola línea y entre comillas dobles que la configuración de ejemplo.

```bash
upgrade_conf=
sudo -u postgres createdb --owner=plurimail plurimail_v0018 &&
upgrade_conf=$(sudo -u plurimail mktemp /etc/plurimail/plurimail.14.XXXXXXXX.toml) &&
sudo install -o plurimail -g plurimail -m 0600 \
  /etc/plurimail/plurimail.toml "$upgrade_conf" &&
sudo -u plurimail nano "$upgrade_conf"
```

Continúa después de confirmar ambos destinos en la nueva configuración. El binario anterior restaura la copia de seguridad en el destino vacío. La nueva herramienta de esquema toma la URL de la misma configuración y comprueba el nombre de la base de datos de ejemplo antes de migrar. Los binarios y la configuración activa se sustituyen solo cuando la restauración y la migración se completan correctamente.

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

Espera a que `/ready` devuelva `204`. Verifica el inicio de sesión, las cuentas y las carpetas antes de reabrir el tráfico público.

```bash
curl -sS -o /dev/null -w '%{http_code}\n' http://127.0.0.1:8787/ready
```

### Revertir la actualización

Usa el directorio de reversión que se imprimió antes de detener el servicio. Conserva los datos actualizados para inspeccionarlos. Si el nuevo servicio procesó correo, revisa los mensajes enviados y las acciones IMAP antes de volver a poner en línea la cola anterior. Estos comandos comprueban los archivos guardados antes de detener el servicio y restaurar los binarios y la configuración originales.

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

Verifica el inicio de sesión y `/hazir` en el servicio restaurado antes de restablecer el tráfico público.

```bash
curl -sS -o /dev/null -w '%{http_code}\n' http://127.0.0.1:8787/hazir
```

### Restaurar una copia de seguridad en una instalación vacía

Usa la versión de PluriMail que coincida con el esquema de la copia de seguridad. Introduce el directorio de la copia de seguridad completada cuando se te pida. En el editor, apunta `database_url` a la nueva base de datos `plurimail_geri` y `data_dir` a una ruta nueva y vacía, como `/srv/plurimail/geri-veri`. El directorio padre debe ser escribible por la cuenta de servicio. Deja el destino sin clave del almacén ni esquema. Los comandos guardan la configuración anterior en una ruta protegida única y activan la nueva configuración cuando la restauración se completa correctamente.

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

Verifica el inicio de sesión, las cuentas y las carpetas antes de retirar los destinos anteriores.

## Licencia

PluriMail se publica bajo la [GNU Affero General Public License v3](LICENSE) (`AGPL-3.0-only`). Consulta el [aviso de derechos de autor y atribución](NOTICE.md) y la [política de nombre y logotipo](TRADEMARKS.md).
