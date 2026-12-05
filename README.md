# MediaDrop Music

Un lecteur de musique pour Android, dans l'esprit de Spotify, mais **100 % hors ligne et personnel** : il lit les fichiers audio présents sur le téléphone. Pas de compte, pas d'abonnement, pas de serveur, pas de publicité : ta musique reste sur ton téléphone.

Les morceaux viennent d'un dossier du téléphone (par défaut `Music/MediaDrop`). Chaque sous-dossier devient une playlist. L'appli peut aussi chercher et télécharger un morceau directement sur le téléphone.

> L'interface de l'appli est en anglais.

## Sommaire

- [Fonctionnalités](#fonctionnalités)
- [Installation](#installation)
- [Organiser sa musique](#organiser-sa-musique)
- [Télécharger depuis l'appli](#télécharger-depuis-lappli)
- [Sauvegarde](#sauvegarde)
- [Synchronisation avec un PC](#synchronisation-avec-un-pc)
- [Technique](#technique)
- [Mentions légales](#mentions-légales)

## Fonctionnalités

**Écoute**
- Accueil avec pochettes en mosaïque, écoutés récemment, « Latest songs » (derniers ajouts) et « Most played » (les plus écoutés).
- Lecture aléatoire façon Spotify « Fewer repeats » : les morceaux d'un même artiste sont répartis sur toute la file, et parmi 10 ordres tirés au hasard l'appli garde celui qui place le plus tard les morceaux écoutés récemment (Réglages → *Fewer repeats in shuffle* ; désactivé : aléatoire pur).
- Répétition (off / tout / un seul), lecture en arrière-plan avec notification, contrôles sur l'écran verrouillé, boutons des écouteurs et du Bluetooth.
- **Reprise** : à la réouverture, l'appli revient sur le dernier morceau, au même endroit, avec la même file d'attente.
- **File d'attente modifiable** : glisser pour réordonner, `×` pour retirer, « Clear » pour vider la suite.
- **Paroles** synchronisées avec la musique quand elles existent (on touche une ligne pour y aller), gardées sur le téléphone une fois chargées.
- **Minuteur de sommeil** : arrêt après 5 min à 1 h 30, ou à la fin du morceau.
- **Volume identique pour chaque morceau** (réglable) : les morceaux trop forts sont baissés au niveau des autres.
- **Widget** d'écran d'accueil : pochette, titre, précédent / lecture / suivant.

**Bibliothèque**
- Playlists à partir des dossiers, plus des **playlists créées dans l'appli** (un morceau peut être dans plusieurs, les fichiers ne bougent pas), réordonnables à la main, renommables, supprimables.
- **Titres likés**, tous les morceaux, pages **Artiste** et **Album**.
- **Tri** de chaque playlist : ordre perso, titre, artiste, album, date d'ajout (mémorisé par playlist).
- **Recherche** dans les morceaux et les artistes.
- **Masquer** un morceau : il n'est plus jamais choisi par la lecture ou l'aléatoire, mais reste visible en grisé pour pouvoir le réafficher.
- **Supprimer** un morceau du téléphone (Android demande confirmation).
- **Statistiques d'écoute** : temps d'écoute par mois, et un **récap façon Wrapped** consultable à tout moment (Réglages → Listening stats) pour l'année en cours, les 4 dernières semaines, les 6 derniers mois, chaque année passée ou depuis toujours : minutes écoutées, top morceaux / artistes / albums, jours d'écoute, plus longue série, plus grosse journée, découvertes, heures et jours d'écoute, top du mois. Chaque écoute est datée dans un historique (`history.log`), inclus dans la sauvegarde.

## Installation

Il n'y a pas d'APK publié : il faut compiler l'appli.

Prérequis : le SDK Android (plateforme 36) et un JDK 17 ou 21. Le plus simple est d'ouvrir ce dossier dans **Android Studio** et de cliquer sur *Run*. En ligne de commande :

```bat
gradlew assembleDebug
adb install -r app\build\outputs\apk\debug\app-debug.apk
```

Android 8.0 ou plus. Au premier lancement, l'appli demande l'accès à la musique et aux notifications.

## Organiser sa musique

Mets tes fichiers audio (MP3, M4A, FLAC, OGG, OPUS, WAV…) dans `Music/MediaDrop` sur le téléphone (le dossier se change dans les réglages) :

```
Music/MediaDrop/
  Ma playlist/
    Artiste - Titre.mp3
    Ma playlist.m3u8      (facultatif : donne l'ordre des morceaux)
  Autre playlist/
    ...
  Morceau seul.mp3        (va dans « Unsorted »)
```

- Chaque sous-dossier est une playlist. Un fichier `.m3u8` dans le dossier fixe l'ordre ; les autres morceaux suivent, du plus ancien au plus récent.
- Les fichiers à la racine vont dans « Unsorted », sauf s'ils sont déjà dans une playlist créée dans l'appli.
- Titre, artiste, album et pochette sont lus dans les tags des fichiers.
- La bibliothèque se met à jour quand on tire l'écran vers le bas, quand on revient dans l'appli, ou avec « Rescan » dans les réglages.

## Télécharger depuis l'appli

Le bouton de téléchargement (accueil ou bibliothèque) ouvre une fenêtre :

- **Par nom** : on tape le nom d'un morceau, le meilleur résultat s'affiche avec sa pochette, son titre, son artiste et sa durée, et les autres résultats en dessous pour choisir.
- **Par lien** : on colle un lien Spotify, YouTube ou YouTube Music, ou on le **partage** vers l'appli depuis une autre appli (Partager → MediaDrop Music). Un lien d'album ou de playlist liste tous ses morceaux et télécharge ceux qui manquent dans une nouvelle playlist du même nom.
- **Anti-doublon** : un morceau déjà présent est signalé (« Already in … ») avant de le télécharger une deuxième fois.
- On choisit la playlist de destination. Les téléchargements continuent en arrière-plan avec une notification ; on peut les annuler ou les relancer.

Tout se passe sur le téléphone (yt-dlp et ffmpeg embarqués). Le fichier est enregistré en `Artiste - Titre.mp3` avec ses tags et sa pochette.

## Sauvegarde

Réglages → **Save backup** enregistre dans un seul fichier les titres likés, les morceaux masqués, les playlists de l'appli, les statistiques et les tris, à l'endroit de ton choix (Google Drive compris). **Restore** les ajoute à ce qui est déjà sur le téléphone.

Les morceaux sont reconnus par artiste, titre et durée : les likes survivent au renommage d'un fichier, et un nouveau téléphone avec la même musique les retrouve.

## Synchronisation avec un PC

L'appli sait échanger des morceaux avec un PC, par câble USB (adb) ou en **Wi-Fi** (Réglages → *Sync with PC over Wi-Fi*, qui affiche un code à 6 chiffres). Le côté PC (scripts `sync-phone.cmd` et `sync-wifi.cmd`) fait partie d'un projet séparé et **n'est pas inclus dans ce dépôt** : sans lui, l'appli fonctionne normalement, cette partie reste simplement inutilisée.

Quand l'écran de synchro Wi-Fi est ouvert, l'appli écoute sur le réseau local (TCP 47680, UDP 47681) et ne répond qu'aux demandes qui portent le code affiché. Elle s'arrête dès qu'on quitte l'écran.

## Technique

- Kotlin, Jetpack Compose (Material 3), Media3 / ExoPlayer avec un `MediaSessionService`.
- Téléchargements : [youtubedl-android](https://github.com/yausername/youtubedl-android) (yt-dlp + ffmpeg sur le téléphone, yt-dlp se met à jour au plus une fois par jour).
- Paroles : [LRCLIB](https://lrclib.net).
- Aucune donnée n'est envoyée ailleurs que vers ces services, et seulement quand on cherche, télécharge ou affiche des paroles.

Tests : `gradlew testDebugUnitTest` (tests unitaires) et `gradlew connectedDebugAndroidTest` (sur un téléphone branché).

## Mentions légales

Projet personnel, partagé tel quel, sans aucune garantie.

- MediaDrop Music n'est ni affilié, ni approuvé, ni lié à Spotify, YouTube, Google ou un autre service. Leurs noms servent uniquement à dire quels liens l'appli comprend.
- L'appli ne contient aucune musique et n'utilise que des pages publiques (aucune connexion à un compte, aucune clé privée).
- Ne télécharge que ce que tu as le droit de télécharger : ton propre contenu, du contenu sous licence libre, ou ce que la loi de ton pays autorise pour la copie privée. Respecte le droit d'auteur et les conditions des sites utilisés. Chacun est responsable de l'usage qu'il en fait.
