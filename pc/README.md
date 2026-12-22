# MediaDrop Music — Windows

Version Windows de MediaDrop Music, en Rust (egui) : un lecteur de musique **hors ligne et
personnel**, sans compte ni serveur. Même bibliothèque, mêmes fichiers JSON que l'app Android
(`android/README.md` sert de spécification) ; une sauvegarde passe de l'un à l'autre et les deux
se synchronisent en Wi-Fi.

> L'interface est en anglais, thème sombre.

## Fonctionnalités

**Écoute**
- Accueil : raccourcis vers les playlists, écoutés récemment, « Latest songs » et « Most played ».
- Lecture aléatoire « Fewer repeats » (artistes répartis, morceaux récents placés plus loin ;
  réglable), répétition off / tout / un seul.
- **Reprise** à la réouverture : même morceau, même position, même file d'attente.
- **File d'attente** modifiable (glisser pour réordonner, retirer, vider) ; « Play next » /
  « Add to queue » depuis le clic droit.
- **Paroles** (panneau de droite) via LRCLIB, synchronisées quand elles le sont ; un clic sur
  une ligne y place la lecture. Gardées en cache dans `lyrics/` (même format que le téléphone).
- **Minuteur de sommeil** : 5 min à 1 h 30, ou fin du morceau.
- **Même volume pour chaque morceau** (Settings → Playback) : chaque fichier est mesuré une fois
  (LUFS, `loudness.json`), les plus forts sont baissés à −14 LUFS.
- **Touches multimédia** du clavier et contrôles de Windows (lecture / pause / suivant /
  précédent, titre et pochette dans le panneau média de Windows).

**Bibliothèque**
- Chaque sous-dossier du dossier de musique est une playlist (un `.m3u8` dedans fixe l'ordre) ;
  les fichiers à la racine vont dans « Unsorted ».
- Playlists créées dans l'app, titres likés, tous les morceaux, pages Artiste et Album.
- Tri par playlist (ordre perso, titre, artiste, album, date d'ajout), mémorisé.
- Recherche dans les morceaux et les artistes ; recherche dans la bibliothèque (barre de gauche).
- Masquer un morceau (grisé, jamais joué), supprimer un fichier (vers la corbeille de Windows),
  « Show in folder ».
- **Statistiques** et **récap façon Wrapped** (année, 4 semaines, 6 mois, années passées, depuis
  toujours), à partir du même historique `history.log` que le téléphone.

**Télécharger** (icône flèche en haut à droite)
- Par nom (meilleur résultat YouTube Music avec sa pochette, et d'autres au choix) ou par lien
  (Spotify, YouTube, autres sites gérés par yt-dlp ; playlists et albums), avertissement
  « Already in … », choix du dossier de destination, annulation et nouvel essai.
- **Album et pochette tout seuls** : pendant que le son se télécharge, l'album, l'année, le numéro
  de piste et la pochette sont cherchés sur MusicBrainz, avec les règles de *Fix metadata*. Seule
  une correspondance sûre est écrite, avant que le morceau entre dans la bibliothèque ; sinon il
  garde l'album et l'image de la source. Le titre, l'artiste et le nom du fichier ne changent
  jamais. Si la réponse tarde (plus de 4 s après l'audio), le morceau est enregistré tel quel et
  complété plus tard, même après un redémarrage. À désactiver dans *Settings* → *Downloads* →
  « Find the album and cover of downloaded songs ». Un morceau reçu du téléphone sans album est
  cherché de la même façon, et la synchro suivante le donne au téléphone.
- yt-dlp et ffmpeg ne sont **pas fournis** et l'app ne les télécharge jamais : ils doivent être
  dans le PATH, ou leur chemin indiqué dans Settings → Downloads. S'ils manquent, l'app le dit
  clairement. ffmpeg sert aussi à lire les `.opus` / `.wma`.

**Sauvegarde** (Settings → Backup) : likes, morceaux masqués, playlists et statistiques dans un
fichier JSON que l'app Android lit aussi ; la restauration ajoute sans rien retirer (morceaux
reconnus par artiste, titre et durée).

**Sync with phone** (icône téléphone en haut à droite, ou Settings) : voir plus bas.

**Fenêtre** : taille, position, largeur des panneaux et barre latérale repliée sont mémorisées.
Sous 1200 px de large, la bibliothèque de gauche se replie en icônes et le panneau de droite se
rétrécit ; l'app reste utilisable jusqu'à 900 × 600.

## Données

- Données : `%APPDATA%\MediaDrop Music` (`prefs.json`, `library.json`, `queue.json`,
  `stats.json`, `history.log`, `covers/`, `lyrics/`, `loudness.json`, `deleted.txt`).
  `--data-dir <dossier>` en utilise un autre.
- Musique : `%USERPROFILE%\Music\MediaDrop` par défaut (Settings → Music folder).
- Au démarrage, la bibliothèque déjà connue (`library.json`) s'affiche tout de suite ; le dossier
  est relu en arrière-plan et seuls les fichiers nouveaux ou modifiés sont relus.

## Compiler et lancer

Prérequis : Rust (stable, édition 2024) avec la chaîne MSVC. Le SDK Windows (`rc.exe`) met
l'icône dans l'exe ; sans lui, la compilation passe quand même (avertissement, exe sans icône).

Depuis la racine du dépôt :

```powershell
cargo run --manifest-path pc/Cargo.toml -p mediadrop-music
```

(ou `cargo run -p mediadrop-music` depuis `pc/`).

Version optimisée, sans fenêtre de console :

```powershell
cargo build --release --manifest-path pc/Cargo.toml -p mediadrop-music
```

L'exe est `pc\target\release\mediadrop-music.exe` (un seul fichier, à copier où l'on veut).
La version de debug garde une console pour les messages.

Organisation du code :
- `core/` : la logique sans interface (scan, file de lecture, aléatoire, playlists, stats, récap,
  paroles LRCLIB, mesure de volume BS.1770, téléchargements yt-dlp, sauvegarde, synchro avec le
  téléphone, et un faux téléphone pour les tests).
- `app/` : l'application (`mediadrop-music`) : fenêtre (egui), lecture audio (rodio /
  symphonia), touches multimédia (souvlaki), corbeille, auto-test de l'interface.
- Mémoire : environ 150 Mo (working set) avec quelques centaines de morceaux, dont environ 125 Mo pour l'app
  vide (pilote graphique OpenGL, audio, polices). Les pochettes des cartes sont réduites à
  320 px au chargement et les grandes pochettes inutilisées sont libérées.
- `app/assets/` : l'icône (`icon.ico` pour l'exe, `icon-256.png` pour la fenêtre).

## Synchronisation avec le téléphone

1. Sur le téléphone : MediaDrop Music → Settings → *Sync with PC over Wi-Fi*. L'écran affiche un
   code à 6 chiffres ; le laisser ouvert. Le téléphone et le PC doivent être sur le même Wi-Fi.
2. Sur le PC : *Sync with phone*, puis taper le code (le 6ᵉ chiffre lance la connexion ; *Entrée*
   ou *Connect* aussi). Rien d'autre à choisir : tant que la page est ouverte, le PC cherche le
   téléphone tout seul (diffusion UDP, port 47681, depuis chaque carte réseau, et le téléphone de
   la dernière fois directement) et affiche « Looking for your phone… » puis « Found <modèle du téléphone> ».
   À la connexion il essaie le code sur chaque téléphone trouvé : celui qui l'accepte est le bon ;
   si tous le refusent, « Wrong code ». Si aucun téléphone ne répond au bout de quelques
   secondes, un lien *Phone not found? Enter its address* permet de taper l'adresse affichée
   sous le code sur le téléphone. Le PC retient le dernier téléphone (`sync-phone.json` dans le
   dossier de données, hors sauvegarde).
3. L'écran montre tout ce qui va se passer avant de commencer :
   - morceaux seulement sur le PC → envoyés au téléphone ; seulement sur le téléphone → copiés
     sur le PC (reconnus par dossier et nom de fichier, sans tenir compte des majuscules) ;
   - morceaux supprimés dans l'app du téléphone → **corbeille** de Windows (jamais supprimés
     définitivement), puis le téléphone oublie ces suppressions ;
   - un morceau supprimé sur le PC (noté dans `deleted.txt`) n'est pas recopié depuis le téléphone ;
   - likes, morceaux masqués, playlists et statistiques fusionnés dans les deux sens : le PC
     fusionne ceux du téléphone puis lui renvoie le résultat ; les deux côtés finissent
     identiques et une deuxième synchro ne change rien. Le dernier changement gagne : un like
     retiré ou une playlist supprimée d'un côté l'est aussi de l'autre, et une playlist modifiée
     des deux côtés garde en entier la version modifiée en dernier (`core/src/lww.rs`, mêmes cas
     de test que le téléphone : `lww_vectors.txt`). Les likes et playlists d'avant ces dates
     restent tant qu'on ne les retire pas. Il faut la même version de l'app sur le téléphone ;
   - albums et pochettes corrigés sur le PC avec *Fix metadata* → mis à jour sur le téléphone
     (« Update album and cover on the phone: N songs », voir plus bas).
4. *Start sync*, puis un résumé (envoyés, reçus, mis à la corbeille, albums mis à jour, échecs).

### Albums et pochettes corrigés sur le PC

La vérification se fait une seule fois, sur le PC (*Fix metadata*). À la synchro suivante, les
morceaux corrigés présents des deux côtés reçoivent sur le téléphone le même album, la même année,
le même numéro de piste et la même pochette ; *Undo last fix* sur le PC les remet aussi comme avant
sur le téléphone. Un morceau téléchargé sur le téléphone suit le même chemin : il arrive sur le PC,
s'y corrige, et la correction revient à la synchro d'après. Une synchro lancée depuis le téléphone
le fait aussi, sans aperçu, et le dit dans son résumé.

- Seules les étiquettes et la pochette sont envoyées (`GET /tags`, `POST /tags`, même
  authentification que le reste), jamais le son. Le PC sait ce qui est corrigé grâce au dossier
  `fix-undo` ; le téléphone dit quelle correction chaque morceau a déjà.
- Le titre, l'artiste, le nom du fichier, la date et le son ne changent pas : le téléphone écrit
  une copie, compare le son octet pour octet et l'identité du morceau, garde l'original jusqu'à
  la fin, et garde les anciennes étiquettes pour l'annulation (`sync/TagFixer.kt`, `TagWriter.kt`).
- Android demande un accord pour modifier un morceau que l'app n'a pas enregistré elle-même (copié
  par câble) : une seule question pour tous. En attendant, ou si le morceau est dans le lecteur,
  la correction **attend** sur le téléphone, sans bloquer la synchro.
- Limites : MP3 seulement sur le téléphone, et pas sous Android 10. Avec une app de téléphone plus
  ancienne, tout le reste se synchronise et le PC dit de la mettre à jour.

### Lancer la synchro depuis le téléphone

Après une première synchro faite avec le code, le PC et le téléphone sont **appairés** : le PC
envoie au téléphone un secret aléatoire de 32 octets, son identifiant et son nom (`POST /pair`,
accepté seulement avec le code) ; chacun le garde (PC : `prefs.json` ; téléphone : ses réglages).
Settings sur le PC et sur le téléphone affichent « Paired with … » et un bouton *Forget*.

Ensuite, sur le téléphone : *Sync with PC now* (écran *Sync with PC over Wi-Fi*, ou raccourci dans
Settings). Il suffit que MediaDrop Music soit ouvert sur le PC (n'importe quelle page), sur le même
Wi-Fi : rien à taper. La synchro se fait sans aperçu (personne devant le PC) : morceaux dans les
deux sens, fusion des likes / playlists / statistiques, morceaux supprimés sur le téléphone vers la
corbeille — sauf s'il y en a **plus de 20** : ces suppressions-là attendent alors une synchro
lancée depuis le PC (où la liste est montrée avant), le reste se fait et les deux côtés le disent.
Le PC affiche la progression (page *Sync with phone*) et un message à la fin ; le journal du
téléphone affiche le résumé. Sans réponse du PC au bout de 30 s, le téléphone affiche « PC not
found — is MediaDrop Music open on the PC, same Wi-Fi? ».

Comment (détails dans `core/src/sync/pair.rs` et `android/.../sync/SyncAuth.kt`) :
- le PC appairé envoie toutes les 2 s un petit message UDP `MEDIADROP_PC <id du PC>` sur le port
  de découverte du téléphone (47681), depuis chaque carte réseau ; le PC **n'écoute sur aucun
  port** : sur un réseau que Windows classe « Public » (le cas ici), le pare-feu bloquerait ce que
  le téléphone lui enverrait et afficherait une alerte, alors que la réponse à un message envoyé par
  le PC passe, comme pour la découverte ;
- un téléphone dont on a pressé le bouton répond par une demande signée : son id, l'heure, un
  nonce aléatoire et le port, avec HMAC-SHA256 et le secret. Ni le secret ni le code ne passent sur
  le réseau ;
- le PC vérifie l'id, la signature, l'heure (± 2 min) et que le nonce est nouveau (pas de rejeu),
  puis se connecte avec l'en-tête `X-MediaDrop-Auth: <nonce>:<HMAC(secret, nonce)>` au lieu du code,
  valable seulement pour ce nonce ; ré-appairer exige toujours le code.

Comme le code aujourd'hui, ces échanges ne sont pas chiffrés (HTTP sur le réseau local) : quelqu'un
sur le même Wi-Fi pourrait lire les fichiers échangés pendant une synchro, mais ni le secret ni le
code.

### Envoyer au téléphone un morceau ajouté sur le PC

1. Ajouter le morceau sur le PC : le télécharger avec *Download music*, ou copier le fichier dans
   le dossier de musique (dans un sous-dossier pour qu'il soit dans cette playlist sur le
   téléphone) puis Settings → *Rescan*.
2. Si ce PC s'est déjà synchronisé, un encadré en bas à droite le rappelle : « 1 new song not on
   your phone yet » ; son bouton *Sync* ouvre la page de synchro (*Not now* le ferme).
3. Sur le téléphone : Settings → *Sync with PC over Wi-Fi* (laisser l'écran ouvert).
4. Sur le PC : taper le code affiché. L'aperçu liste le morceau sous *Send to the phone*.
5. *Start sync*. Le morceau arrive sur le téléphone dans le même dossier (donc la même
   playlist) ; le téléphone relit sa bibliothèque à la fin et le morceau s'y trouve aussitôt.

Limites : un transfert
coupé ne laisse aucun fichier partiel ; il suffit de relancer. Le téléphone écoute sur le port
TCP 47680 : le pare-feu du réseau doit laisser passer 47680 (TCP) et 47681 (UDP).

**VPN** (Tailscale, ZeroTier…) : un VPN peut faire passer l'adresse du réseau de la maison
(par exemple 192.168.1.0/24) dans son tunnel, avant la carte réseau ; le téléphone devient alors
injoignable bien qu'il soit sur le même réseau. Le PC ouvre donc la connexion depuis sa propre
adresse sur le réseau du téléphone quand il en a une, ce qui oblige Windows à passer par la bonne
carte. Rien n'est à régler dans le VPN.

Vérifier un vrai téléphone sans rien synchroniser (lecture seule, sauf la commande `roundtrip`
qui écrit uniquement dans `_synctest/` et `state-noop` qui renvoie au téléphone son propre état) :
`cargo run --manifest-path pc/Cargo.toml -p mediadrop-core --example phone_probe -- check <adresse> <code>`
(autres commandes : `backup`, `discover`, `roundtrip`, `state-noop`, `preview` ; voir l'en-tête de
`core/examples/phone_probe.rs`). Deux scénarios « live » utilisent le vrai téléphone (écran de
synchro ouvert, code dans `MEDIADROP_PHONE_CODE`, téléphone trouvé tout seul) :
- `sync-real-live` mène la page *Sync with phone* jusqu'à l'aperçu avec la vraie bibliothèque,
  puis annule : rien n'est synchronisé ;
- `sync-from-phone-real-live` : vérification à blanc (aucun morceau à déplacer ou supprimer, rien
  à ajouter au téléphone par la fusion, sinon arrêt), puis synchro avec le code (appairage), puis
  attend *Sync with PC now* sur le téléphone et vérifie que l'app synchronise seule et n'envoie que
  le morceau de test ; à lancer sur une copie complète du profil réel ;
- `sync-send-real-live` met un morceau de test (`MEDIADROP_SYNCTEST_MP3`) dans `_synctest` du
  vrai dossier de musique, calcule l'aperçu contre toute la bibliothèque, puis n'envoie **que**
  ce fichier (ni autre morceau, ni fusion des likes et statistiques, ni suppression), et retire
  la copie du PC. Le fichier reste sur le téléphone pour vérification ; l'enlever ensuite à la
  main (`adb shell rm -r /storage/emulated/0/Music/MediaDrop/_synctest`, puis *Rescan* dans
  l'app du téléphone).

## Tests

```powershell
cargo test --manifest-path pc/Cargo.toml --workspace
```

Les tests qui demandent une sortie son, Internet ou ffmpeg/yt-dlp sont ignorés par défaut :
`cargo test --manifest-path pc/Cargo.toml --workspace -- --ignored` (sortie son réelle, LRCLIB,
recherche YouTube Music, vrai téléchargement d'un fichier du domaine public de Wikimedia Commons
dans un dossier temporaire, mesure de volume comparée à ffmpeg). Les tests `live_` lisent de vrais
liens Spotify et YouTube et téléchargent une courte vidéo sous licence Creative Commons
(*Caminandes 3*, Blender Foundation) dans un dossier temporaire :
`cargo test --manifest-path pc/Cargo.toml -p mediadrop-core live_ -- --ignored --nocapture`.

Les tests de synchro (`core/src/sync/tests.rs`) parlent à un faux téléphone sur 127.0.0.1.

## Auto-test de l'interface

L'app se pilote elle-même : de vrais clics, touches et saisies sont injectés dans la fenêtre,
avec le vrai moteur audio (volume à 0). Après chaque étape, l'état est vérifié (morceau en cours,
lecture, position, file, page, favoris…) et des captures d'écran sont prises.

```powershell
cargo run --manifest-path pc/Cargo.toml -p mediadrop-music -- --selftest all
```

Même chose sur la version optimisée (les messages s'affichent dans le terminal qui l'a lancée) :

```powershell
cargo run --release --manifest-path pc/Cargo.toml -p mediadrop-music -- --selftest all
```

- Un scénario précis : `-- --selftest playback`. Liste : `tour`, `playback`, `likes-menu`,
  `queue-edit`, `playlists`, `search`, `media-keys`, `home-history`, `sleep`, `stats`, `lyrics`,
  `normalize`, `download`, `download-album`, `backup`, `sync`, `sync-tags`, `sync-send`, `sync-from-phone`,
  `sync-late-album`, `empty`, `persist-1`.
  - `tour` passe par chaque écran, puis refait les principaux en 1000 × 640 et en 1920 × 1080.
  - `empty` : dossier de musique absent puis vide, playlists vides, recherche sans résultat,
    file vide, paroles sans morceau.
  - `persist-1` relance l'app (`persist-2`) sur les mêmes données pour vérifier la reprise.
  - `download-album` (faux yt-dlp, faux MusicBrainz) : album et pochette écrits avant l'entrée dans
    la bibliothèque, ou plus tard si MusicBrainz est surchargé ; rien si c'est douteux ou désactivé.
- Scénarios « live » (hors `all`, à lancer par leur nom) :
  - `download-live` (Internet) : recherche « Roxanne The Police » sur YouTube Music et choisit
    un autre résultat, sans rien télécharger.
  - `download-real-live` (Internet, vrais yt-dlp et ffmpeg) : télécharge par la fenêtre
    *Download music* une courte vidéo sous licence Creative Commons (*Caminandes 3*) dans un
    dossier de musique temporaire, puis vérifie le fichier, ses tags, sa pochette carrée, sa
    présence dans la bibliothèque et sa lecture.
  - `download-album-live` (Internet) : le même avec un morceau Creative Commons connu de
    MusicBrainz ; vérifie que l'album, l'année et la pochette sont écrits dans le fichier.
  - `media-panel-live` : allume les contrôles multimédia de Windows et passe par le vrai
    gestionnaire de sessions de Windows (`GlobalSystemMediaTransportControlsSessionManager`,
    celui des touches multimédia et du panneau du volume) : la session de l'app montre le bon
    titre, artiste et état, et les commandes Pause, Play et Suivant de Windows agissent sur l'app.
  - `audio-live` : **joue du son** 2 × 2 s à environ 3 % et lit le niveau crête que Windows
    mesure pour l'app (`IAudioMeterInformation`) : le son arrive bien au périphérique, et avec
    « Same volume » il baisse exactement du gain calculé pour le morceau.
- `download` n'utilise pas Internet : il travaille dans un dossier de musique temporaire (copie de
  3 chansons) avec un faux `yt-dlp` (l'exe de l'app copié sous le nom `yt-dlp.exe`, qui imite
  ses réponses). Les paroles du scénario `lyrics` sont des données de test mises en cache.
- `sync` n'utilise pas le réseau : il parle à un faux téléphone sur 127.0.0.1
  (`core/src/sync/fake_phone.rs`, réécriture fidèle des requêtes de `SyncServer.kt` : mêmes
  chemins, en-tête, JSON, refus 403, fichier ignoré si même taille, journal des suppressions et
  accusé de réception, `/state`). Il travaille dans sa propre musique temporaire ; la
  « corbeille » est un dossier du répertoire de test. `sync-send` y ajoute le sens PC →
  téléphone : un morceau copié dans *Rock* et un autre téléchargé dans l'app (faux yt-dlp)
  apparaissent après la relecture, l'encadré « new songs not on your phone yet » le signale, son
  bouton mène à l'aperçu (*Send to the phone*), puis les deux arrivent au même endroit chez le
  faux téléphone, octet pour octet, et l'encadré disparaît. `sync-from-phone` : une synchro avec le
  code appaire le faux téléphone, puis son *Sync with PC now* lance une synchro que l'app fait
  seule depuis l'accueil ; après *Forget*, ses demandes ne déclenchent plus rien. `sync-late-album` :
  un morceau arrive du téléphone sans album, le PC le trouve seul (faux MusicBrainz), la synchro
  suivante le donne au téléphone et la troisième n'a plus rien à faire. `sync-tags` :
  dix morceaux d'essai corrigés sur le PC, un téléphone trop ancien, l'aperçu, deux morceaux qui
  attendent sur le téléphone, puis deux annulations (la seconde par une synchro du téléphone) qui
  rendent les fichiers d'origine octet pour octet.
- Chaque scénario tourne dans son propre processus, sur une copie jetable des données
  (`%TEMP%\mediadrop-selftest-<scénario>`, supprimée à la fin). Le dossier de musique est
  seulement lu (`download` et `sync` écrivent dans leur propre copie) ; `%APPDATA%\MediaDrop
  Music` n'est jamais modifié.
- Captures d'écran et journal : `pc/target/selftest/<scénario>/NN-nom.png` et `log.txt`.
- Code de sortie 0 si tout passe, 1 sinon. Une fenêtre s'ouvre pendant le test (sans prendre
  le focus) ; la souris et le clavier réels y sont ignorés.
- **Écran** : la fenêtre de test s'ouvre sur le premier écran qui n'est pas l'écran principal,
  en haut à gauche, réduite si l'écran est plus petit (la taille 1920 × 1080 du `tour` devient la
  plus grande qui tient sur cet écran). Avec un seul écran, elle s'ouvre où Windows la place.
  `--selftest-monitor <numéro|primary>` choisit un autre écran (la liste s'affiche si le numéro
  n'existe pas), par exemple `-- --selftest all --selftest-monitor primary`. Chaque `log.txt`
  note la position réelle de la fenêtre et l'écran où elle est (`window: outer … on
  \\.\DISPLAY2`) ; le test échoue si elle n'est pas sur l'écran choisi.
- L'horloge de l'app est avancée artificiellement pour les tests qui dépendent du temps
  (minuteur de sommeil, règle des 30 s des stats).

Mesure du démarrage : avec la variable `MEDIADROP_TIMING=<fichier>`, l'app note dans ce fichier
le moment de la première image et de la fin de la relecture du dossier (en ms depuis le
lancement). Sans elle, rien n'est écrit.

## Ce qui n'est pas testé automatiquement

- Synchro avec un vrai téléphone : la recherche par le code seul, l'aperçu
  contre la vraie bibliothèque et l'envoi d'un morceau de test (visible et lu dans l'app du
  téléphone) sont vérifiés par les tests ; une synchro complète de la vraie bibliothèque a été
  faite à la main, pas par les tests.
- Fenêtres « Ouvrir / Enregistrer » de Windows (remplacées par un chemin fixe dans les tests).
- L'écoute elle-même : `audio-live` prouve que le son arrive au périphérique, pas qu'on l'entend.
- L'appui physique sur une touche multimédia (`media-panel-live` envoie les mêmes commandes par
  Windows).
