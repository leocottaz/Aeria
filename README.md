# Aeria

Dock en verre qui descend du haut de l'écran : rappels, to-do, minuteur, notes, musique en cours avec paroles,
commande vocale et chat avec Claude.

Application native en **Rust**, sans navigateur embarqué :

- **Windows** : Win32, dessin Direct2D et DirectWrite, fond acrylique.
- **Linux** (X11, ou XWayland sous Wayland) : GTK 3, dessin Cairo et Pango.

La version 1.4.0 et les précédentes étaient écrites en C++ avec une interface WebView2. Leur code est sur la branche
`cpp`, et une copie installée se met à jour vers cette version (voir « Publier une version »).

## Télécharger

Chaque version est publiée dans les **Releases** GitHub :

| Plateforme | Fichier | Comment |
| --- | --- | --- |
| Windows (recommandé) | `Aeria-vX.Y.Z-windows-x64-setup.exe` | Installateur : double-clic, sans droits administrateur. Menu Démarrer, désinstallation dans « Applications installées », mises à jour automatiques. |
| Windows (portable) | `Aeria-vX.Y.Z-windows-x64.zip` | Décompresse et lance `Aeria.exe`. |
| Debian, Ubuntu (recommandé) | `aeria_X.Y.Z_amd64.deb` | `sudo apt install ./aeria_X.Y.Z_amd64.deb` ; la commande `aeria` et l'entrée de menu apparaissent. |
| Autres distributions | `Aeria-vX.Y.Z-linux-x86_64.tar.gz` | Décompresse et lance `aeria`. Paquets requis : GTK 3, libcurl, libX11. |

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
- Voix : dire « Aeria » ouvre la pilule d'écoute, la phrase suivante part à Claude. Transcription hors ligne par
  whisper.cpp (modèle téléchargé à la demande, Réglages → Voix).
- Claude peut créer des rappels, des notes et des tâches, chercher et ouvrir des fichiers, lancer des modes et
  piloter le minuteur.
- Linux : pas de notifications des autres applis (aucun bureau ne permet de les relire), pas de mise à jour
  automatique (installe le nouveau paquet), capture d'écran impossible sous Wayland.

## Compiler

Clone avec le sous-module whisper.cpp (commande vocale) :
`git clone --recurse-submodules --shallow-submodules https://github.com/leocottaz/Aeria.git`, ou dans un clone
existant `git submodule update --init --depth 1`.

### Windows

Il faut Rust avec la cible `x86_64-pc-windows-gnu` et [MSYS2](https://www.msys2.org) MINGW64 (`gcc`, `cmake`,
`ninja`, `binutils`), tous deux dans le `PATH` : `%USERPROFILE%\.cargo\bin` et `C:\msys64\mingw64\bin`.

```powershell
cargo test
cargo build --release        # target\release\aeria.exe
```

### Linux

Rust, CMake, Ninja, g++, et les paquets de développement de GTK 3, libcurl et X11 (Debian, Ubuntu :
`libgtk-3-dev libcurl4-openssl-dev libx11-dev` ; Arch : `gtk3 curl libx11`). Aucune crate de plus : les liaisons C
sont écrites à la main dans `src/linux/ffi.rs`.

```bash
cargo test --no-default-features      # sans la voix : plus rapide
cargo build --release                 # target/release/aeria
```

Programmes appelés s'ils sont là : `xdg-open`, `wpctl` ou `pactl` (volume), `loginctl` (verrouillage), `parec` ou
`arecord` (micro), `canberra-gtk-play` ou `paplay` (son), `gtk-launch`.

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
et l'écran « Nouveautés » de l'application (le workflow échoue si elle manque). GitHub Actions
(`.github/workflows/release.yml`) construit l'installateur Windows, le ZIP, le `.deb` et l'archive
Linux, écrit `SHA256SUMS` et les attache à la Release. Un tag à suffixe (`v1.5.0-dev1`) reste une pre-release, que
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

## Organisation

| Fichier | Rôle |
|---|---|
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
| `src/note.rs` | contenu d'une note : blocs, styles, sélection, annulation, HTML |
| `src/model.rs`, `src/store.rs`, `src/clock.rs` | réglages, tâches, rappels, minuteur ; fichiers ; dates |
| `src/media.rs`, `src/lyrics.rs`, `src/http.rs` | lecture en cours, pochette ; paroles ; requêtes HTTPS |
| `src/appnotifs.rs` | notifications des autres applis |
| `src/when.rs` | dates et durées en français (« demain à 14h », « 1h20 ») |
| `src/platform.rs` | presse-papiers, son, icône, lancement au démarrage |
| `src/engine.rs`, `src/chat/`, `src/ui/chat.rs` | conversation : moteurs, outils, affichage |
| `src/modes.rs`, `src/drop.rs` | Modes ; fichiers glissés-déposés |
| `src/voice.rs`, `src/ui/listen.rs`, `native/whisper_shim.cpp` | micro, mot de réveil, Whisper ; page Voix et pilule |
| `src/updater.rs`, `src/ui/update.rs` | Releases GitHub, téléchargement vérifié, bannière et nouveautés |
| `src/linux/` | Linux : `ffi.rs` (liaisons C), `window.rs` (hôte GTK), `http.rs` (libcurl), `platform.rs`, `mpris.rs`, `pc.rs`, `appnotifs.rs` |
| `build.rs`, `native/` | compilation de whisper.cpp et de l'icône Windows |
| `installer/` | `windows/aeria.iss` (Inno Setup), `linux/` (entrée de menu, icône SVG) |
| `tools/` | empaquetage, captures (`shot.py`), mesures (`measure.ps1`), notes de release |

Un module propre à un système est choisi par `#[cfg_attr(not(windows), path = "linux/….rs")]` ; un fichier mixte
sépare ses parties par `#[cfg(windows)]`.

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
