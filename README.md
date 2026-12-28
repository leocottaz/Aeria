# Aeria

Dock en verre qui descend du haut de l'écran : rappels, to-do, minuteur, notes, musique en cours avec paroles,
commande vocale et chat avec Claude. Une **appli Android** reprend tâches, rappels et notes, synchronisés et
chiffrés de bout en bout avec le PC.

Application native en **Rust**, sans navigateur embarqué :

- **Windows** : Win32, dessin Direct2D et DirectWrite, fond acrylique.
- **Linux** (X11, ou XWayland sous Wayland) : GTK 3, dessin Cairo et Pango.

La version 1.4.0 et les précédentes étaient écrites en C++ avec une interface WebView2. Leur code reste dans l'historique
Git (tag `v1.4.0`), et une copie installée se met à jour vers cette version (voir « Publier une version »).

## Télécharger

Chaque version est publiée dans les **Releases** GitHub :

| Plateforme | Fichier | Comment |
| --- | --- | --- |
| Windows (recommandé) | `Aeria-vX.Y.Z-windows-x64-setup.exe` | Installateur : double-clic, sans droits administrateur. Menu Démarrer, désinstallation dans « Applications installées », mises à jour automatiques. |
| Windows (portable) | `Aeria-vX.Y.Z-windows-x64.zip` | Décompresse et lance `Aeria.exe`. |
| Debian, Ubuntu (recommandé) | `aeria_X.Y.Z_amd64.deb` | `sudo apt install ./aeria_X.Y.Z_amd64.deb` ; la commande `aeria` et l'entrée de menu apparaissent. |
| Autres distributions | `Aeria-vX.Y.Z-linux-x86_64.tar.gz` | Décompresse et lance `aeria`. Paquets requis : GTK 3, libcurl, libX11. |
| Android 11 ou plus | `Aeria-vX.Y.Z-android.apk` | Ouvre le fichier sur le téléphone et autorise l'installation depuis le navigateur. Le plus simple : scanne le QR code de Réglages › Compte › « Appli Android » sur le PC. Mises à jour automatiques depuis l'appli. Pas de version iPhone. |

Tes rappels, notes et clés sont conservés quand tu désinstalles ou mets à jour (`%APPDATA%\Aeria` et
`%LOCALAPPDATA%\Aeria` sous Windows, `~/.local/share/Aeria` et `~/.config/Aeria` sous Linux).

## Utilisation

- **Ctrl+Alt+Espace** : ouvrir / fermer le panneau. **Échap** : replier.
- Icône dans la zone de notification : clic = ouvrir, clic droit = menu (garder affiché, réglages, quitter).
- Réglages → Comportement : mode **Masqué** (barre de progression au bord haut) ou **Languette**.
- Rappels : texte libre en français (« appeler Paul demain à 14h », « dans 20 min »), répétitions, notification.
- Claude, trois modes de connexion (Réglages → Aeria) :
  - **Abonnement Pro** : le dock lance le CLI officiel `claude -p` (Claude Code), sans outils, dans
    `%LOCALAPPDATA%\Aeria\claude-chat`. Les messages comptent dans les limites de l'abonnement.
  - **Clé API** : facturée à l'usage, chiffrée (DPAPI sous Windows, fichier lisible par toi seul sous Linux).
  - **Gratuit / autres services** : Gemini ou Groq (gratuits), ou OpenAI, avec ta propre clé.
- Musique : Deezer, Spotify ou toutes les sources. Mini-lecteur dans la barre, carte avec pochette, commandes et
  **paroles** synchronisées ([LRCLIB](https://lrclib.net), puis [lrcmux](https://lrcmux.dev)).
- « Dis-le, c'est écrit » (Windows, Linux X11 ; sous Wayland, applis XWayland seulement) : Ctrl droit (ou Alt Gr, ou Ctrl gauche) maintenu, une consigne à voix haute, et le texte s'écrit dans l'appli active
  ou remplace la sélection (voix transcrite par Groq, texte rédigé par Groq ou Claude Code avec Haiku ; Réglages → Voix, désactivé par défaut).
- Voix : dire « Aeria » ouvre la pilule d'écoute, la phrase suivante part à Claude. Transcription hors ligne par
  whisper.cpp (modèle téléchargé à la demande, Réglages → Voix).
- Claude peut créer des rappels, des notes et des tâches, chercher et ouvrir des fichiers, lancer des modes et
  piloter le minuteur.
- **Synchro et téléphone** (Réglages › Compte) : crée un compte (e-mail et mot de passe) pour relier tes PC,
  puis scanne le QR code avec l'appli Android. Tâches, rappels, notes, dossiers, modes et thème passent d'un appareil
  à l'autre. Sur le téléphone, Aeria s'ouvre par-dessus n'importe quelle appli avec le raccourci d'assistant, une fois
  choisie comme assistant par défaut ; les questions y sont répondues par Claude Code sur ton PC allumé, ou par un
  modèle installé sur le téléphone, hors ligne.
- **Notifications du téléphone et codes reçus** (avec un compte, désactivé par défaut) : sur le téléphone, Réglages ›
  « Notifications sur le PC ». Un code reçu par SMS ou WhatsApp s'affiche dans la pastille avec « Copier » ; les notifications des
  applis choisies s'y montrent quand tu n'utilises pas le téléphone. Fermée d'un côté, une notification disparaît de
  l'autre. Depuis Android 15, lire les codes des SMS demande qu'Aeria soit l'assistant du téléphone ; sinon la pastille dit seulement
  qu'un code est arrivé.
- **Toc toc** (Réglages › Compte, avec un compte) : choisis un pseudo, ajoute un ami par son pseudo ou son code, et toque
  chez lui depuis la carte Amis d'Aujourd'hui. Son dock lui propose de répondre « 👍 OK », « 5 min » ou « Pas dispo ». Les
  échanges sont chiffrés entre vous deux : le serveur voit seulement les pseudos, qui est ami avec qui, l'heure et la taille
  de ce qui passe.
- **Photo de profil** : dans Réglages › Compte. Elle est réduite, rangée chiffrée dans ton compte (tu la retrouves sur tes autres
  PC) et envoyée chiffrée à tes amis.
- **Fichiers à un ami** : glisse-les sur le dock et lâche-les sur la carte à son nom. S'il accepte, ils passent en direct,
  chiffrés, sans être gardés sur le serveur : les deux PC doivent être allumés, et l'envoi reprend après une coupure
  (20 fichiers à la fois, 1 Go chacun, 2 Go en tout). Ils arrivent dans Téléchargements/Aeria.
- Linux : pas de notifications des autres applis (aucun bureau ne permet de les relire), pas de mise à jour
  automatique (installe le nouveau paquet), capture d'écran impossible sous Wayland.

## Confidentialité

Pas de publicité, pas de statistiques d'usage. Sans compte, tout reste sur l'appareil. Avec la synchro, le serveur
ne voit que des données chiffrées qu'il ne peut pas lire. Détails, services tiers et autorisations du téléphone :
[PRIVACY.md](PRIVACY.md).

## Compiler

Clone avec le sous-module whisper.cpp (commande vocale) :
`git clone --recurse-submodules --shallow-submodules https://github.com/leocottaz/Aeria.git`, ou dans un clone
existant `git submodule update --init --depth 1`.

### Windows

Il faut Rust avec la cible `x86_64-pc-windows-gnu` et [MSYS2](https://www.msys2.org) MINGW64 (`gcc`, `cmake`,
`ninja`, `binutils`), tous deux dans le `PATH` : `%USERPROFILE%\.cargo\bin` et `C:\msys64\mingw64\bin`.

```powershell
cargo test --workspace
cargo build --release        # target\release\aeria.exe
```

### Linux

Rust, CMake, Ninja, g++, et les paquets de développement de GTK 3, libcurl et X11 (Debian, Ubuntu :
`libgtk-3-dev libcurl4-openssl-dev libx11-dev` ; Arch : `gtk3 curl libx11`). Aucune crate de plus : les liaisons C
sont écrites à la main dans `src/linux/ffi.rs`.

```bash
cargo test --workspace --no-default-features      # sans la voix : plus rapide
cargo build --release                 # target/release/aeria
```

Programmes appelés s'ils sont là : `xdg-open`, `wpctl` ou `pactl` (volume), `loginctl` (verrouillage), `parec` ou
`arecord` (micro), `canberra-gtk-play` ou `paplay` (son), `gtk-launch`.

### Android

JDK 17 et le SDK Android (`local.properties` : `sdk.dir=…`), plus Rust : Gradle compile les règles communes (`core/`).
Une fois pour toutes : `rustup target add aarch64-linux-android` et `sdkmanager "ndk;29.0.14206865"`. Dans `android/` :

```bash
./gradlew testDebugUnitTest assembleDebug                     # app/build/outputs/apk/debug/
./gradlew assembleRelease -PaeriaVersion=2.0.1                # version et versionCode tirés du numéro
```

Une version signée avec une autre clé que celle des releases ne peut pas remplacer l'appli installée depuis GitHub
(il faut d'abord la désinstaller). La clé de signature est lue dans `~/Android/aeria-release.properties` (ou le
fichier nommé par `AERIA_SIGNING`) ; sans elle, la clé de débogage est utilisée.

### Serveur de synchro

`server/` : le relais (Rust, une seule dépendance), son protocole et son déploiement. Voir
[server/README.md](server/README.md).

### Données d'un build de développement

Sans `AERIA_VERSION`, le build garde ses données dans `%APPDATA%\Aeria Native\data` (copiées depuis Aeria la première
fois, l'original n'est jamais modifié) : il tourne à côté d'une version installée. `AERIA_DATA=<dossier>` utilise un
autre dossier, pour les essais ; musique, paroles et notifications y sont inventées (`AERIA_MUSIC=1` lance un
morceau fictif).

## Publier une version

```bash
git tag v1.5.0 && git push origin v1.5.0
```

Avant de taguer, ajouter la section `## X.Y.Z` de [`CHANGELOG.md`](CHANGELOG.md) : elle devient le texte de la release
et l'écran « Nouveautés » de l'application (le workflow échoue si elle manque). Pour une grosse version, ajouter aussi une
animation dans `src/ui/film/` et son entrée dans `FILMS` : Aeria la joue à la place du texte, à la version finale seulement. On retire alors l'ancienne : seule la dernière est gardée. GitHub Actions
(`.github/workflows/release.yml`) construit l'installateur Windows, le ZIP, le `.deb`, l'archive
Linux et l'APK Android, écrit `SHA256SUMS` et les attache à la Release. L'APK n'est construit que si les secrets
`ANDROID_KEYSTORE` (clé en base64) et `ANDROID_KEYSTORE_PASSWORD` existent dans le dépôt
(`tools\android-secrets.ps1` aide à les poser) ; sinon la release sort sans lui. Un tag à suffixe (`v1.5.0-dev1`) reste une pre-release, que
l'updater ne propose qu'à ceux qui ont coché « Accepter les versions de développement » (Réglages › Système ; les
copies C++ 1.4.0 ne la voient jamais). `ci.yml` compile et teste les deux plateformes à chaque push.

À la main : `powershell -File tools\package.ps1 -Version 1.5.0` (Windows, Inno Setup 6 pour l'installateur) et
`tools/package-linux.sh 1.5.0` (Linux, `dpkg-deb` pour le `.deb`). Les fichiers vont dans `dist/`.

**Mise à jour automatique (Windows)** : l'application vérifie les Releases au démarrage puis toutes les 6 h. Un clic
télécharge `Aeria-vX.Y.Z-windows-x64-setup.exe`, vérifie son empreinte dans `SHA256SUMS` et le lance en silencieux
(`/VERYSILENT /RELAUNCH=1`) ; le Setup arrête le dock, remplace les fichiers et le relance. Ce nom de fichier et
l'`AppId` de `installer/windows/aeria.iss` ne doivent jamais changer : c'est par eux que les copies installées, y
compris l'ancienne version C++, trouvent la nouvelle. Le Setup retire aussi les fichiers de l'ancienne version
(`ui\`, DLL et cache de WebView2).

**Mise à jour automatique (Android)** : l'appli regarde les Releases à l'ouverture (toutes les 6 h au plus),
télécharge `Aeria-vX.Y.Z-android.apk`, vérifie son empreinte dans `SHA256SUMS` et l'installe (Android demande une
confirmation la première fois). Toutes les APK doivent être signées par la même clé.

## Organisation

| Fichier | Rôle |
|---|---|
| `core/` | règles communes au dock, au relais et au téléphone, sans système, réseau ni écran : `sync.rs` (registre, fusion, chiffrement), `account.rs` (clés du mot de passe), `note.rs` (blocs, styles, HTML), `reminder.rs`, `files.rs`, `code.rs` (code de connexion dans un message), `sha256.rs` |
| `android/bridge/` | `core/` pour l'appli Android, par JNI (`Core.kt` de l'autre côté) |
| `src/main.rs` | instance unique, lancement |
| `src/dock.rs` | logique du dock (états, animations, souris, raccourci), commune aux deux systèmes |
| `src/window.rs` | hôte Windows : fenêtre en couches, souris, clavier, menu, icône de notification |
| `src/ui/mod.rs` | transitions, survol, clics, éléments communs |
| `src/ui/{bar,today,reminders,timer,tasks,notes,music,settings}.rs` | barre, puis un fichier par écran |
| `src/ui/mini.rs` | mini-dock : pastille, paroles, carte de notification |
| `src/ui/{field,moment}.rs` | champ de texte, champ date et heure |
| `src/gfx/mod.rs` | couleurs, formes, courbes, ombres (sans dépendance à un système) |
| `src/gfx/d2d.rs`, `src/gfx/pixels.rs` | dessin Direct2D et DirectWrite ; image partagée avec Windows, fondus |
| `src/gfx/cairo.rs` | dessin Cairo et Pango, même interface que `d2d.rs` |
| `src/model.rs`, `src/store.rs`, `src/clock.rs` | réglages, tâches, rappels, minuteur ; fichiers ; dates |
| `src/media.rs`, `src/lyrics.rs`, `src/http.rs` | lecture en cours, pochette ; paroles ; requêtes HTTPS |
| `src/appnotifs.rs` | notifications des autres applis |
| `src/when.rs` | dates et durées en français (« demain à 14h », « 1h20 ») |
| `src/logo.rs` | logo (fenêtre, zone de notification) ; `tools/logo.py` en tire `assets/aeria.ico` |
| `src/platform.rs` | presse-papiers, son, icône, lancement au démarrage |
| `src/engine.rs`, `src/chat/`, `src/ui/chat.rs` | conversation : moteurs, outils, affichage |
| `src/modes.rs` | Modes |
| `src/offer.rs`, `src/calc.rs`, `src/address.rs`, `src/ui/offer.rs` | « Tu viens de copier » : reconnaissance, proposition dans la pastille (Windows) |
| `src/shelf.rs`, `src/ui/shelf.rs`, `src/drop.rs` | étagère à fichiers ; glisser-déposer vers le dock et hors du dock |
| `src/write.rs`, `src/ui/write.rs`, `src/linux/hands.rs` | « Dis-le, c'est écrit » : touche, sélection, rédaction, collage (X11 sous Linux) ; pastille |
| `src/voice.rs`, `src/ui/listen.rs`, `native/whisper_shim.cpp` | micro, mot de réveil, Whisper ; page Voix et pilule |
| `src/updater.rs`, `src/ui/update.rs` | Releases GitHub, téléchargement vérifié, bannière et nouveautés |
| `src/ui/film.rs`, `src/ui/film/` | animations des nouveautés : lecteur, briques communes, un module par film |
| `src/relay.rs` | synchro : client du serveur relais |
| `src/remote.rs` | questions posées sur le téléphone, répondues par Claude Code sur le PC |
| `src/pass.rs` | fichiers envoyés en direct à un ami |
| `src/photo.rs`, `src/sound.rs` | photo de profil, son du toc toc |
| `src/friends.rs`, `src/ui/friends.rs` | « Toc toc » : clés et messages entre amis ; profil, amis, pastille |
| `src/ui/phone_notes.rs` | notifications du téléphone et codes reçus, dans la pastille (`PhoneNotes.kt` sur Android) |
| `src/ui/devices.rs`, `src/ui/phone.rs` | Réglages › Compte (synchro, jumelage par QR code) ; annonce de l'appli Android |
| `src/windows/` | Windows : `http.rs` (WinHTTP), `platform.rs`, `pc.rs`, `appnotifs.rs` |
| `src/linux/` | Linux : `ffi.rs` (liaisons C), `window.rs` (hôte GTK), `http.rs` (libcurl), `platform.rs`, `mpris.rs`, `pc.rs`, `appnotifs.rs` |
| `build.rs`, `native/` | compilation de whisper.cpp et de l'icône Windows |
| `installer/` | `windows/aeria.iss` (Inno Setup), `linux/` (entrée de menu, icône SVG) |
| `android/` | appli Android (Kotlin, sans bibliothèque d'interface) : assistant, synchro, rappels, mises à jour |
| `server/` | serveur relais de la synchro |
| `tools/` | empaquetage, captures (`shot.py`), mesures (`measure.ps1`), notes de release, secrets Android |

Un module commun (`src/http.rs`…) garde types, règles et textes ; son sous-module `sys`, pris dans `src/windows/` ou
`src/linux/`, ne fait que les appels au système. Une règle qui sert aussi au téléphone ou au relais va dans `core/`.

L'interface est redessinée depuis le modèle à chaque image. `Ui::next` dit quand la prochaine est utile : rien ne
tourne quand rien ne bouge. L'orbe et le mini-lecteur, qui bougent toujours, sont redessinés seuls (`live_areas`).
Les fils de fond (musique, paroles, notifications) envoient un `News` à la fenêtre, jamais d'accès direct. Dock caché
ou réduit au mini-dock, le moteur de dessin est libéré.

Direct2D écrit directement dans l'image donnée à Windows. Ne pas utiliser ses calques (`PushLayer`) pour une grande
zone : chacun occupe la taille du panneau. `Canvas::group` et `fade_mask` mélangent eux-mêmes les pixels, entre
`EndDraw` et `BeginDraw`.

## Captures et mesures

    cargo build --release --features shot
    target\release\aeria.exe <dossier>      # captures hors écran de chaque état
    python tools\shot.py <dossier>          # → PNG

    powershell -File tools\measure.ps1 -Data <dossier de données d'essai>

Sous Linux, `target/release/aeria <dossier>` produit les mêmes captures. Écarts connus : quelques retours à la ligne
(Pango contre DirectWrite), émojis en couleur absents sans police d'émojis.

Largeur de surface arrondie à 4 pixels (`pixels.rs`) : sinon Direct2D logiciel recopie toute l'image à chaque
`BeginDraw`/`EndDraw`. Panneau ouvert : ~12 % d'un cœur ; barre seule : < 1 %, 13 Mo privés.

## Contribuer

Lis [CONTRIBUTING.md](CONTRIBUTING.md) avant de modifier quelque chose.
