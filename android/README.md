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
- Titre, artiste, album et pochette sont lus dans les tags des fichiers. Les accents sont lus selon l'alphabet indiqué dans le fichier, sans laisser Android le deviner.
- La bibliothèque se met à jour quand on tire l'écran vers le bas, quand on revient dans l'appli, ou avec « Rescan » dans les réglages.

## Télécharger depuis l'appli

Le bouton de téléchargement (accueil ou bibliothèque) ouvre une fenêtre :

- **Par nom** : on tape le nom d'un morceau, le meilleur résultat s'affiche avec sa pochette, son titre, son artiste et sa durée, et les autres résultats en dessous pour choisir.
- **Par lien** : on colle un lien Spotify, YouTube ou YouTube Music, ou on le **partage** vers l'appli depuis une autre appli (Partager → MediaDrop Music). Un lien d'album ou de playlist liste tous ses morceaux et télécharge ceux qui manquent dans une nouvelle playlist du même nom.
- **Anti-doublon** : un morceau déjà présent est signalé (« Already in … ») avant de le télécharger une deuxième fois.
- **Album et pochette** : pendant le téléchargement, l'album, l'année, le numéro de piste et la pochette sont cherchés sur MusicBrainz et la Cover Art Archive (mêmes règles que *Fix metadata* sur le PC). Seule une correspondance sûre est écrite ; sinon le morceau garde l'album et l'image de la source. Si la réponse tarde, le morceau est enregistré tel quel et complété plus tard. Réglage : « Find the album and cover of downloaded songs ».
- On choisit la playlist de destination. Les téléchargements continuent en arrière-plan avec une notification ; on peut les annuler ou les relancer.

Tout se passe sur le téléphone (yt-dlp et ffmpeg embarqués). Le fichier est enregistré en `Artiste - Titre.mp3` avec ses tags et sa pochette.

## Sauvegarde

Réglages → **Save backup** enregistre dans un seul fichier les titres likés, les morceaux masqués, les playlists de l'appli, les statistiques et les tris, à l'endroit de ton choix (Google Drive compris). **Restore** les ajoute à ce qui est déjà sur le téléphone.

Les morceaux sont reconnus par artiste, titre et durée : les likes survivent au renommage d'un fichier, et un nouveau téléphone avec la même musique les retrouve.

## Synchronisation avec un PC

La version Windows de l'appli, **MediaDrop Music pour PC** (dossier [`../pc`](../pc)), se synchronise avec le téléphone en **Wi-Fi** :

1. Sur le téléphone : Réglages → *Sync with PC over Wi-Fi*. L'écran affiche un code à 6 chiffres et l'adresse du téléphone ; il faut le laisser ouvert pendant la synchro.
2. Sur le PC : bouton *Sync with phone* (en haut à droite), puis on tape le code. Le PC trouve le téléphone tout seul sur le réseau local ; l'adresse affichée sous le code ne sert que s'il ne le trouve pas (lien *Phone not found? Enter its address*).
   Pour envoyer au téléphone un morceau ajouté sur le PC (téléchargé ou copié dans le dossier de musique), il suffit de refaire une synchro : il arrive dans la même playlist (même dossier).
4. **Depuis le téléphone** : après une première synchro faite avec le code, le téléphone est appairé au PC (« Paired with <nom du PC> » sur l'écran de synchro et dans Réglages, avec *Forget*). Le bouton *Sync with PC now* (écran de synchro, ou raccourci dans Réglages) lance alors la synchro sans rien taper sur le PC : il suffit que MediaDrop Music y soit ouvert, sur le même Wi-Fi. Sans aperçu possible, plus de 20 morceaux supprimés ne partent pas à la corbeille du PC : ils attendent une synchro lancée depuis le PC. Sans réponse en 30 s : « PC not found — is MediaDrop Music open on the PC, same Wi-Fi? ». La demande est signée (HMAC-SHA256 avec un secret échangé à l'appairage, horodatée, à usage unique) ; ni le secret ni le code ne passent sur le réseau. Le code est dans `sync/SyncAuth.kt` (testé par `SyncAuthTest`, mêmes valeurs que le PC).
3. Le PC montre ce qui va se passer **avant** de commencer, puis lance la synchro :
   - les morceaux qui ne sont que sur le PC sont envoyés au téléphone, ceux qui ne sont que sur le téléphone sont copiés sur le PC (les morceaux sont reconnus par dossier et nom de fichier) ;
   - les morceaux supprimés dans l'appli du téléphone partent dans la **corbeille** du PC (jamais supprimés définitivement), et le téléphone oublie ensuite ces suppressions ;
   - les likes, les morceaux masqués, les playlists et les statistiques d'écoute sont fusionnés dans les deux sens : après la synchro, les deux côtés ont les mêmes ;
   - les albums, années et pochettes corrigés sur le PC (*Fix metadata*) sont mis à jour sur le téléphone, et remis comme avant si la correction est annulée sur le PC. Seules les étiquettes sont envoyées : le son, le titre, l'artiste, le nom et la date du fichier ne changent pas. Android demande une fois l'accord pour les morceaux que l'appli n'a pas enregistrés elle-même (bouton *Update N songs* sur l'écran de synchro) ; un morceau en cours de lecture est mis à jour quand un autre démarre. MP3 seulement, et pas sous Android 10.

Le dernier changement gagne, d'un côté ou de l'autre : un like retiré, un morceau réaffiché ou une playlist supprimée se répercutent, et une playlist modifiée des deux côtés garde en entier la version modifiée en dernier. Les likes et playlists d'avant cette version n'ont pas de date : ils restent tant qu'on ne les retire pas. Restaurer un fichier de sauvegarde ne fait toujours qu'ajouter.

Limites : l'ordre des playlists dans la liste reste propre à chaque appareil. Un morceau supprimé sur le PC n'est pas recopié depuis le téléphone, mais il reste sur le téléphone (à supprimer aussi là-bas). Une coupure du Wi-Fi au milieu d'un transfert ne laisse aucun fichier à moitié copié ; il suffit de relancer.

Quand l'écran de synchro Wi-Fi est ouvert, l'appli écoute sur le réseau local (TCP 47680, UDP 47681) et ne répond qu'aux demandes qui portent le code affiché. Elle s'arrête dès qu'on quitte l'écran. Les morceaux supprimés sont aussi notés dans `Android/data/com.mediadrop.music/files/deleted.txt`, lisible par câble USB (adb) pour d'autres outils.

## Technique

- Kotlin, Jetpack Compose (Material 3), Media3 / ExoPlayer avec un `MediaSessionService`.
- Albums et pochettes des téléchargements : [MusicBrainz](https://musicbrainz.org) et [Cover Art Archive](https://coverartarchive.org), une question par seconde au plus (`data/AlbumLookup.kt`). Les règles (`data/AlbumMatch.kt`) sont celles du PC ; les tests des deux applis partagent les mêmes cas (`pc/core/src/fixmeta/cases.json`).
- Téléchargements : [youtubedl-android](https://github.com/yausername/youtubedl-android) (yt-dlp + ffmpeg sur le téléphone, yt-dlp se met à jour au plus une fois par jour).
- Paroles : [LRCLIB](https://lrclib.net).
- Aucune donnée n'est envoyée ailleurs que vers ces services, et seulement quand on cherche, télécharge ou affiche des paroles.

Tests : `gradlew testDebugUnitTest` (tests unitaires) et `gradlew connectedDebugAndroidTest` (sur un téléphone branché).

## Mentions légales

Projet personnel, partagé tel quel, sans aucune garantie.

- MediaDrop Music n'est ni affilié, ni approuvé, ni lié à Spotify, YouTube, Google ou un autre service. Leurs noms servent uniquement à dire quels liens l'appli comprend.
- L'appli ne contient aucune musique et n'utilise que des pages publiques (aucune connexion à un compte, aucune clé privée).
- Ne télécharge que ce que tu as le droit de télécharger : ton propre contenu, du contenu sous licence libre, ou ce que la loi de ton pays autorise pour la copie privée. Respecte le droit d'auteur et les conditions des sites utilisés. Chacun est responsable de l'usage qu'il en fait.
