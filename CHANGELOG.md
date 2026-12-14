# Changelog

[Türkçe](CHANGELOG.tr.md) · [Español](CHANGELOG.es.md) · [Deutsch](CHANGELOG.de.md) · [Français](CHANGELOG.fr.md)

## v0.0.18

- Added English, Turkish, Spanish, German and French to the web application, desktop application, Windows installer, Linux launcher and server tools. Automatic selection uses the browser or operating system preference, with English as the fallback.
- Localized mailbox labels, dates, counts and operation results. Mail content and server folder identities are preserved.
- Added five guides and five changelogs to the Linux server archive. The site and demo language choice covers the same five languages.

This release uses schema 14. For an installation on schema 11, follow the [server upgrade guide](README.md#upgrade-from-schema-11-to-14) or use desktop profile maintenance.

## v0.0.17

On Windows and Linux desktop, you can enter your own Google, Microsoft and Yandex OAuth application registrations in **Settings → Mail providers**.

- **Add account** and **Reconnect** use the saved provider settings.
- The settings page displays the redirect URI to copy into the provider registration.
- The desktop provider settings are included in the profile backup. Web grants restored from a backup continue to use their own provider registrations.
- A single **Linux Desktop (.deb)** package is published for Debian 13 and Ubuntu 24.04 LTS. **Windows Desktop (.exe)**, the Linux desktop package and the Linux server archive each have a SHA-256 file.

## v0.0.16

- Documented package names and checksums for Windows x64, Debian 13 amd64, Ubuntu 24.04 amd64 and Linux x86_64 server.
- Added the PluriMail license notices to installers. The Linux server archive records its source commit and required schema.
- Restored the installation guide and the **Export** link in the fast mailbox view.

## v0.0.15

The Windows application binary was published. Installers and the Linux server archive were unavailable in this release.

- Added the desktop application for Windows x64, Debian 13 amd64 and Ubuntu 24.04 amd64. Installers include the desktop PostgreSQL component.
- The mailbox opens after initial setup. Reopening the same profile resumes the session. **Sign out** requires the password next time.
- Mail can sync while the window is closed. The app can launch at operating system sign-in.
- Back up from the app menu, restore to a new profile and switch to the previous profile.

The server requires schema 11. The desktop app prepares its own profile schema on first launch.

## v0.0.14

- Mark selected messages or a whole folder as read or unread. **All Inboxes** applies folder operations to mapped inboxes.
- Aligned search, **View** and **Folder actions** with the subject list. **Select this page** and selected-message actions appear below the list.
- Folder operations and permanent deletion use in-app confirmation. **Cancel** and `Esc` dismiss it.

This release requires schema 11. Back up the database before running the packaged `plurimail-sema` on an older schema.

## v0.0.13

- Save account order from **Accounts → Reorder** in the side panel.
- Automatically map standard roles that match exactly one selectable folder on a new account.
- Map existing IMAP folders to new local names in PluriMail.

Back up the database and apply schema steps 10 and 11 with the packaged `plurimail-sema` before upgrading.

## v0.0.12

- Windows Live, Hotmail and Outlook.com accounts use the personal Microsoft sign-in endpoint.

## v0.0.11

- Widened the desktop message list. Filters and sorting appear on one row and wrap on narrow screens.
- The sign-in page opens if the session expires while navigating the mailbox.

## v0.0.10

- Combined inbox, search, unread and starred filters, sorting and pagination across IMAP and SMTP accounts.
- Google, Microsoft and Yandex OAuth, plus mail and app password connections.
- Account settings, server folder mappings, sending addresses, and replies from the source mailbox for forwarded mail.
- Attachments, drafts, send queue, backups and browser-based mail operations.
- Guides for self-hosted builds, installation, account setup and backups.
