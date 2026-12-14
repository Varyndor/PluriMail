# Journal des modifications

[English](CHANGELOG.md) · [Türkçe](CHANGELOG.tr.md) · [Español](CHANGELOG.es.md) · [Deutsch](CHANGELOG.de.md)

## v0.0.18

- L’anglais, le turc, l’espagnol, l’allemand et le français ont été ajoutés à l’application web, à l’application de bureau, à l’installateur Windows, au lanceur Linux et aux outils serveur. La sélection automatique utilise la préférence du navigateur ou du système d’exploitation, avec l’anglais comme solution de repli.
- Les libellés de boîte aux lettres, les dates, les compteurs et les résultats des opérations sont localisés. Le contenu du courrier et l’identité des dossiers du serveur sont préservés.
- Cinq guides et cinq journaux des modifications ont été ajoutés à l’archive serveur Linux. Le choix de langue du site et de la démo couvre les mêmes cinq langues.

Cette version utilise le schéma 14. Pour une installation sur le schéma 11, suivez le [guide de mise à niveau du serveur](README.fr.md#mettre-à-niveau-le-schéma-11-vers-14) ou utilisez la maintenance du profil de bureau.

## v0.0.17

Sur les applications de bureau Windows et Linux, vous pouvez saisir vos propres enregistrements d’application OAuth Google, Microsoft et Yandex dans **Paramètres → Fournisseurs de messagerie**.

- **Ajouter un compte** et **Reconnecter** utilisent les paramètres du fournisseur enregistrés.
- La page des paramètres affiche l’URI de redirection à copier dans l’enregistrement du fournisseur.
- Les paramètres du fournisseur de bureau sont inclus dans la sauvegarde du profil. Les autorisations web restaurées depuis une sauvegarde continuent d’utiliser leurs propres enregistrements de fournisseur.
- Un seul paquet **Linux Desktop (.deb)** est publié pour Debian 13 et Ubuntu 24.04 LTS. **Windows Desktop (.exe)**, le paquet de bureau Linux et l’archive serveur Linux disposent chacun d’un fichier SHA-256.

## v0.0.16

- Documentation des noms de paquets et des sommes de contrôle pour Windows x64, Debian 13 amd64, Ubuntu 24.04 amd64 et le serveur Linux x86_64.
- Ajout des avis de licence PluriMail aux installateurs. L’archive serveur Linux enregistre son commit source et le schéma requis.
- Rétablissement du guide d’installation et du lien **Exporter** dans la vue rapide de la boîte aux lettres.

## v0.0.15

Le binaire de l’application Windows a été publié. Les installateurs et l’archive serveur Linux n’étaient pas disponibles dans cette version.

- Ajout de l’application de bureau pour Windows x64, Debian 13 amd64 et Ubuntu 24.04 amd64. Les installateurs incluent le composant PostgreSQL de bureau.
- La boîte aux lettres s’ouvre après la configuration initiale. La réouverture du même profil reprend la session. **Se déconnecter** exige le mot de passe à la prochaine ouverture.
- Le courrier peut se synchroniser lorsque la fenêtre est fermée. L’application peut démarrer à l’ouverture de session du système d’exploitation.
- Vous pouvez sauvegarder depuis le menu de l’application, restaurer vers un nouveau profil et revenir au profil précédent.

Le serveur exige le schéma 11. L’application de bureau prépare le schéma de son propre profil au premier lancement.

## v0.0.14

- Marquez les messages sélectionnés ou un dossier entier comme lus ou non lus. **Toutes les boîtes de réception** applique les opérations de dossier aux boîtes de réception associées.
- Alignement de la recherche, du menu **Affichage** et des **Actions du dossier** sur la liste des objets. **Sélectionner cette page** et les actions sur les messages sélectionnés apparaissent sous la liste.
- Les opérations de dossier et la suppression définitive utilisent une confirmation dans l’application. **Annuler** et `Esc` la ferment.

Cette version exige le schéma 11. Sauvegardez la base de données avant d’exécuter le `plurimail-sema` fourni sur un schéma plus ancien.

## v0.0.13

- Enregistrez l’ordre des comptes depuis **Comptes → Réorganiser** dans le panneau latéral.
- Associez automatiquement les rôles standard qui correspondent à exactement un dossier sélectionnable sur un nouveau compte.
- Associez des dossiers IMAP existants à de nouveaux noms locaux dans PluriMail.

Sauvegardez la base de données et appliquez les étapes 10 et 11 du schéma avec le `plurimail-sema` fourni avant la mise à niveau.

## v0.0.12

- Les comptes Windows Live, Hotmail et Outlook.com utilisent le point de terminaison de connexion Microsoft pour les comptes personnels.

## v0.0.11

- Élargissement de la liste des messages de bureau. Les filtres et le tri apparaissent sur une seule ligne et passent à la ligne sur les écrans étroits.
- La page de connexion s’ouvre si la session expire pendant la navigation dans la boîte aux lettres.

## v0.0.10

- Boîte de réception commune, recherche, filtres non lus et suivis d’une étoile, tri et pagination sur les comptes IMAP et SMTP.
- OAuth Google, Microsoft et Yandex, ainsi que les connexions par mot de passe de messagerie et d’application.
- Paramètres des comptes, associations des dossiers du serveur, adresses d’envoi et réponses depuis la boîte source pour les messages transférés.
- Pièces jointes, brouillons, file d’envoi, sauvegardes et opérations de messagerie dans le navigateur.
- Guides pour les compilations auto-hébergées, l’installation, la configuration des comptes et les sauvegardes.
