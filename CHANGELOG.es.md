# Historial de cambios

[English](CHANGELOG.md) · [Türkçe](CHANGELOG.tr.md) · [Deutsch](CHANGELOG.de.md) · [Français](CHANGELOG.fr.md)

## v0.0.18

- Se añadieron inglés, turco, español, alemán y francés a la aplicación web, la aplicación de escritorio, el instalador de Windows, el lanzador de Linux y las herramientas del servidor. La selección automática usa la preferencia del navegador o del sistema operativo y recurre al inglés como alternativa.
- Se localizaron las etiquetas del buzón, las fechas, los recuentos y los resultados de las operaciones. El contenido del correo y las identidades de las carpetas del servidor se conservan.
- Se añadieron cinco guías y cinco historiales de cambios al archivo del servidor Linux. La selección de idioma del sitio y de la demo abarca los mismos cinco idiomas.

Esta versión usa el esquema 14. En una instalación con el esquema 11, sigue la [guía de actualización del servidor](README.md#upgrade-from-schema-11-to-14) o usa el mantenimiento del perfil de escritorio.

## v0.0.17

En el escritorio de Windows y Linux, puedes introducir tus propios registros de aplicación OAuth de Google, Microsoft y Yandex en **Configuración → Proveedores de correo**.

- **Añadir cuenta** y **Volver a conectar** usan la configuración guardada del proveedor.
- La página de configuración muestra la URL de devolución que debes copiar en el registro del proveedor.
- La configuración de proveedores del escritorio se incluye en la copia de seguridad del perfil. Las autorizaciones web restauradas desde una copia de seguridad siguen usando sus propios registros de proveedor.
- Se publica un único paquete **Linux Desktop (.deb)** para Debian 13 y Ubuntu 24.04 LTS. **Windows Desktop (.exe)**, el paquete de escritorio para Linux y el archivo del servidor Linux tienen cada uno un archivo SHA-256.

## v0.0.16

- Se documentaron los nombres de los paquetes y las sumas de comprobación para Windows x64, Debian 13 amd64, Ubuntu 24.04 amd64 y el servidor Linux x86_64.
- Se añadieron los avisos de licencia de PluriMail a los instaladores. El archivo del servidor Linux registra su commit de origen y el esquema requerido.
- Se restauraron la guía de instalación y el enlace **Exportar** en la vista rápida del buzón.

## v0.0.15

Se publicó el binario de la aplicación para Windows. Los instaladores y el archivo del servidor Linux no estuvieron disponibles en esta versión.

- Se añadió la aplicación de escritorio para Windows x64, Debian 13 amd64 y Ubuntu 24.04 amd64. Los instaladores incluyen el componente PostgreSQL de escritorio.
- El buzón se abre tras la configuración inicial. Al volver a abrir el mismo perfil se reanuda la sesión. **Cerrar sesión** exige la contraseña la próxima vez.
- El correo puede sincronizarse con la ventana cerrada. La aplicación puede iniciarse al iniciar sesión en el sistema operativo.
- Haz una copia de seguridad desde el menú de la aplicación, restaura en un perfil nuevo y cambia al perfil anterior.

El servidor requiere el esquema 11. La aplicación de escritorio prepara el esquema de su propio perfil en el primer inicio.

## v0.0.14

- Marca los mensajes seleccionados o una carpeta entera como leídos o no leídos. **Todas las bandejas de entrada** aplica las operaciones de carpeta a las bandejas de entrada asignadas.
- Se alinearon la búsqueda, **Ver** y **Acciones de carpeta** con la lista de asuntos. **Seleccionar esta página** y las acciones de los mensajes seleccionados aparecen debajo de la lista.
- Las operaciones de carpeta y el borrado permanente usan una confirmación en la aplicación. **Cancelar** y `Esc` la cierran.

Esta versión requiere el esquema 11. Haz una copia de seguridad de la base de datos antes de ejecutar el `plurimail-sema` incluido contra un esquema anterior.

## v0.0.13

- Guarda el orden de las cuentas desde **Cuentas → Reordenar** en el panel lateral.
- Asigna automáticamente los roles estándar que coinciden exactamente con una carpeta seleccionable en una cuenta nueva.
- Asigna carpetas IMAP existentes a nombres locales nuevos en PluriMail.

Haz una copia de seguridad de la base de datos y aplica los pasos 10 y 11 del esquema con el `plurimail-sema` incluido antes de actualizar.

## v0.0.12

- Las cuentas de Windows Live, Hotmail y Outlook.com usan el punto de conexión de inicio de sesión personal de Microsoft.

## v0.0.11

- Se amplió la lista de mensajes del escritorio. Los filtros y la ordenación aparecen en una fila y se ajustan en pantallas estrechas.
- La página de inicio de sesión se abre si la sesión caduca mientras navegas por el buzón.

## v0.0.10

- Bandeja de entrada combinada, búsqueda, filtros de no leídos y destacados, ordenación y paginación en cuentas IMAP y SMTP.
- OAuth de Google, Microsoft y Yandex, además de conexiones con contraseña de correo y de aplicación.
- Configuración de cuentas, asignaciones de carpetas del servidor, direcciones de envío y respuestas desde el buzón de origen para el correo reenviado.
- Archivos adjuntos, borradores, cola de envío, copias de seguridad y operaciones de correo desde el navegador.
- Guías para compilaciones autoalojadas, instalación, configuración de cuentas y copias de seguridad.
