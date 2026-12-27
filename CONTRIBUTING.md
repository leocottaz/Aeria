# Contribuer à Aeria

Merci de ton aide ! Ce guide dit comment compiler, où ranger ton code et comment tester sans mauvaise surprise.
Le projet est en français : commentaires, interface, messages de commit.

## 1. Installer

- **Windows** : Rust (`rustup target add x86_64-pc-windows-gnu`) et [MSYS2](https://www.msys2.org). Dans son
  terminal **MINGW64** : `pacman -S mingw-w64-x86_64-gcc mingw-w64-x86_64-cmake mingw-w64-x86_64-ninja mingw-w64-x86_64-binutils`,
  puis ajoute `C:\msys64\mingw64\bin` à ton `PATH` (la crate `windows` a besoin de `dlltool` et `as`, la voix de
  CMake, Ninja et g++). MSVC n'est pas testé.
- **Linux** : Rust, CMake, Ninja, g++, `pkg-config` et les paquets `libgtk-3-dev libcurl4-openssl-dev libx11-dev`
  (Arch : `gtk3 curl libx11`). Sous Windows, WSL avec WSLg convient pour compiler et lancer.

Le code de whisper.cpp (commande vocale) est un **sous-module git** : clone avec
`--recurse-submodules --shallow-submodules`, ou dans un clone existant `git submodule update --init --depth 1`.
Sans lui, `--no-default-features` compile sans la voix.

```powershell
cargo test --workspace
cargo build --release
```

**Ferme le dock avant de recompiler** : l'exécutable en cours est verrouillé. Un build de développement garde ses
données à part (`%APPDATA%\Aeria Native`) et peut tourner à côté d'une version installée.

Une modification doit **compiler et passer les tests sur les deux plateformes** (la CI le vérifie).

## 2. Où mettre mon code ?

Le tableau « Organisation » du [README](README.md) dit quel fichier fait quoi.

| Je veux… | Fichiers |
| --- | --- |
| Changer l'apparence d'un écran | `src/ui/<écran>.rs` (mesures et couleurs) ; formes communes dans `src/gfx/mod.rs` |
| Ajouter un réglage | `src/model.rs` (valeur par défaut, lecture), `src/ui/settings.rs` (ligne de la page) |
| Apprendre un nouvel outil à Claude | `src/chat/tools.rs`, `src/chat/prompts.rs`, `src/chat/pro.rs` |
| Demander quelque chose au système | le module concerné (`src/pc.rs`, `src/platform.rs`…), partie `#[cfg(windows)]`, et sa version dans `src/linux/` |
| Dessiner quelque chose de nouveau | `src/gfx/d2d.rs` **et** `src/gfx/cairo.rs` (même interface) |
| Toucher à la fenêtre, aux animations, au raccourci | `src/dock.rs` ; l'hôte : `src/window.rs` et `src/linux/window.rs` |

## 3. Conventions

- Un module propre à un système : `#[cfg_attr(not(windows), path = "linux/….rs")]`. Un fichier mixte sépare ses
  parties par `#[cfg(windows)]` ; rien de Windows hors de ces parties.
- Seul le fil de la fenêtre touche à l'interface. Un fil de fond envoie un `News` (`src/feed.rs`).
- Pas de nouvelle crate sans bonne raison : les liaisons Linux sont écrites à la main (`src/linux/ffi.rs`).
- 4 espaces. `.editorconfig` règle l'indentation et les fins de ligne (LF).

## 4. Tester

- `cargo test --workspace` sur les deux systèmes, et `cargo test` dans `server/` si `core/` ou le relais change.
- **Captures** : `cargo build --release --features shot`, puis `aeria <dossier>` et `python tools/shot.py <dossier>`
  pour comparer le rendu avant et après.
- **Instance d'essai** : `AERIA_DATA=<dossier>` lance une copie à part, avec ses propres données, qui ne touche ni au
  démarrage automatique ni à la vraie musique.

### Règles de test
- **Musique** : n'envoie aucune commande (pause, suivant, position) à ta vraie lecture ; utilise une instance d'essai
  (`AERIA_MUSIC=1` lance un morceau fictif).
- **Paroles** : teste avec des lignes fictives. Ne mets jamais de vraies paroles dans le dépôt, une capture ou une issue.
- **Mode Pro** : chaque message consomme le quota de l'abonnement.
- **Clés** : ne commite jamais de clé API, même de test.
- **Installateur** : le Setup a le même `AppId` que ta copie installée. Le lancer met à jour ta vraie installation :
  sauvegarde `%APPDATA%\Aeria` avant, et réinstalle ta version après.
- **Linux** : teste la recherche de fichiers avec un faux `HOME` (`HOME=$(mktemp -d)`).

## 5. Pièges connus

- **Direct2D logiciel** : une largeur de surface non multiple de 4 pixels fait recopier toute l'image à chaque image.
- **`PushLayer`** sur une grande zone : chaque calque occupe la taille du panneau. Utiliser `Canvas::group`.
- **GTK** : une fenêtre non redimensionnable garde 200 × 200 et peut sortir de l'écran ; le dock fixe sa taille par
  `gtk_window_set_default_size`.

## 6. Proposer une modification

1. Une modification = un sujet. Petites contributions bienvenues.
2. Vérifie : `cargo test` passe sur Windows et Linux sans nouvel avertissement, la fonctionnalité marche dans le vrai dock.
3. Mets à jour le `README.md` si l'utilisateur voit la différence ou si tu ajoutes un module.
4. Décris ce que tu as changé et comment tu l'as testé ; joins une capture pour un changement visuel.
