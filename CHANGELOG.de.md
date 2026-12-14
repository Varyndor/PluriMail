# Änderungsprotokoll

[English](CHANGELOG.md) · [Türkçe](CHANGELOG.tr.md) · [Español](CHANGELOG.es.md) · [Français](CHANGELOG.fr.md)

## v0.0.18

- Englisch, Türkisch, Spanisch, Deutsch und Französisch für Weboberfläche, Desktop-Anwendung, Windows-Installer, Linux-Starter und Serverwerkzeuge hinzugefügt. Die automatische Auswahl verwendet die Browser- oder Betriebssystemeinstellung und fällt auf Englisch zurück.
- Postfachbeschriftungen, Datumsangaben, Zähler und Ergebnisse von Vorgängen lokalisiert. Postinhalte und die Identität der Serverordner bleiben erhalten.
- Fünf Anleitungen und fünf Änderungsprotokolle zum Linux-Serverarchiv hinzugefügt. Die Sprachauswahl von Website und Demo umfasst dieselben fünf Sprachen.

Diese Version verwendet Schema 14. Bei einer Installation mit Schema 11 befolgen Sie die [Anleitung zur Serveraktualisierung](README.md#upgrade-from-schema-11-to-14) oder verwenden Sie die Profilwartung der Desktop-App.

## v0.0.17

Auf dem Windows- und Linux-Desktop können Sie Ihre eigenen OAuth-Anwendungsregistrierungen für Google, Microsoft und Yandex unter **Einstellungen → E-Mail-Anbieter** eingeben.

- **Konto hinzufügen** und **Erneut verbinden** verwenden die gespeicherten Anbietereinstellungen.
- Die Einstellungsseite zeigt die Callback-URL zum Kopieren in die Anbieterregistrierung an.
- Die Anbietereinstellungen der Desktop-App sind in der Profilsicherung enthalten. Aus einer Sicherung wiederhergestellte Webfreigaben verwenden weiterhin ihre eigenen Anbieterregistrierungen.
- Für Debian 13 und Ubuntu 24.04 LTS wird ein einziges **Linux Desktop (.deb)**-Paket veröffentlicht. **Windows Desktop (.exe)**, das Linux-Desktop-Paket und das Linux-Serverarchiv haben jeweils eine SHA-256-Datei.

## v0.0.16

- Paketnamen und Prüfsummen für Windows x64, Debian 13 amd64, Ubuntu 24.04 amd64 und Linux-x86_64-Server dokumentiert.
- PluriMail-Lizenzhinweise zu den Installern hinzugefügt. Das Linux-Serverarchiv zeichnet seinen Quellcommit und das erforderliche Schema auf.
- Die Installationsanleitung und den Link **Exportieren** in der schnellen Postfachansicht wiederhergestellt.

## v0.0.15

Die Binärdatei der Windows-Anwendung wurde veröffentlicht. Installer und das Linux-Serverarchiv waren in dieser Version nicht verfügbar.

- Desktop-Anwendung für Windows x64, Debian 13 amd64 und Ubuntu 24.04 amd64 hinzugefügt. Die Installer enthalten die PostgreSQL-Komponente für den Desktop.
- Das Postfach öffnet sich nach der Ersteinrichtung. Beim erneuten Öffnen desselben Profils wird die Sitzung fortgesetzt. **Abmelden** verlangt beim nächsten Mal das Passwort.
- Die Post kann synchronisiert werden, während das Fenster geschlossen ist. Die App kann bei der Anmeldung am Betriebssystem gestartet werden.
- Über das App-Menü sichern, in ein neues Profil wiederherstellen und zum vorherigen Profil wechseln.

Der Server benötigt Schema 11. Die Desktop-App bereitet ihr eigenes Profilschema beim ersten Start vor.

## v0.0.14

- Ausgewählte Nachrichten oder einen ganzen Ordner als gelesen oder ungelesen markieren. **Alle Posteingänge** wendet Ordneraktionen auf zugeordnete Posteingänge an.
- Suche, **Ansicht** und **Ordneraktionen** an die Betreffliste angeglichen. **Diese Seite auswählen** und Aktionen für ausgewählte Nachrichten erscheinen unter der Liste.
- Ordneraktionen und endgültiges Löschen verwenden eine Bestätigung in der App. **Abbrechen** und `Esc` schließen sie.

Diese Version benötigt Schema 11. Sichern Sie die Datenbank, bevor Sie das mitgelieferte `plurimail-sema` auf einem älteren Schema ausführen.

## v0.0.13

- Speichern Sie die Kontoreihenfolge über **Konten → Neu anordnen** im Seitenbereich.
- Standardrollen automatisch zuordnen, wenn bei einem neuen Konto genau ein auswählbarer Ordner passt.
- Vorhandene IMAP-Ordner in PluriMail neuen lokalen Namen zuordnen.

Sichern Sie die Datenbank und wenden Sie die Schemaschritte 10 und 11 mit dem mitgelieferten `plurimail-sema` an, bevor Sie aktualisieren.

## v0.0.12

- Konten von Windows Live, Hotmail und Outlook.com verwenden den Anmeldeendpunkt für persönliche Microsoft-Konten.

## v0.0.11

- Die Nachrichtenliste der Desktop-App verbreitert. Filter und Sortierung erscheinen in einer Zeile und brechen auf schmalen Bildschirmen um.
- Die Anmeldeseite öffnet sich, wenn die Sitzung beim Navigieren im Postfach abläuft.

## v0.0.10

- Kombinierter Posteingang, Suche, Filter für ungelesene und markierte Nachrichten, Sortierung und Paginierung über IMAP- und SMTP-Konten hinweg.
- OAuth für Google, Microsoft und Yandex sowie Verbindungen mit E-Mail- und App-Passwort.
- Kontoeinstellungen, Zuordnungen von Serverordnern, Sendeadressen und Antworten aus dem Quellpostfach für weitergeleitete Post.
- Anhänge, Entwürfe, Sendewarteschlange, Sicherungen und Postvorgänge im Browser.
- Anleitungen für selbst gehostete Builds, Installation, Kontoeinrichtung und Sicherungen.
