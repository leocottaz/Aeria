#!/usr/bin/env bash
# Notes d'une release, tirées de CHANGELOG.md (racine du dépôt).
# Usage : tools/release-notes.sh vX.Y.Z [fichier-de-sortie]   (stdout par défaut)
#
# - Prend la section « ## X.Y.Z » (« ## [X.Y.Z] », « ## vX.Y.Z » et une date après « - », « — » ou « ( » sont acceptés),
#   jusqu'à la section suivante.
# - Tag de test (vX.Y.Z-dev1) : sa propre section si elle existe, sinon celle de X.Y.Z.
# - Aucune section, ou une section sans ligne « - … » : échec, pour ne pas publier sans notes.
# L'application lit les lignes « - … » (src/updater.rs, `releases`) : une ligne = une nouveauté.
set -euo pipefail

tag="${1:?usage: release-notes.sh <tag> [sortie]}"
out="${2:-}"
root="$(cd "$(dirname "$0")/.." && pwd)"
log="$root/CHANGELOG.md"
[[ -f "$log" ]] || { echo "CHANGELOG.md introuvable." >&2; exit 1; }

version="${tag#v}"
section() {
  awk -v want="$1" '
    { sub(/\r$/, "") }
    /^## / {
      if (on) exit
      h = substr($0, 4); gsub(/[\[\]]/, "", h); sub(/^v/, "", h)
      split(h, w, /[ \t(]/)
      on = (w[1] == want)
      next
    }
    on { print }
  ' "$log" | sed -e '/./,$!d' | tac | sed -e '/./,$!d' | tac
}

notes=$(section "$version")
if [[ -z "$notes" && "$version" == *-* ]]; then
  notes=$(section "${version%%-*}")
fi
if ! grep -qE '^[-*] ' <<<"$notes"; then
  echo "Aucune note pour $version dans CHANGELOG.md : ajoute une section « ## $version » avec des lignes « - … »." >&2
  exit 1
fi

# Tag précédent (pour le lien de comparaison) : plus haute version déjà atteinte par l'historique.
pattern='v[0-9]*'
[[ "$tag" != *-* ]] && pattern='v[0-9]*.[0-9]*.[0-9]*'
prev=$(git -C "$root" -c versionsort.suffix=- tag --merged "$tag^" --list "$pattern" --sort=-v:refname 2>/dev/null \
  | { [[ "$tag" == *-* ]] && cat || grep -E '^v[0-9]+\.[0-9]+\.[0-9]+$'; } \
  | { grep -v -x -F "$tag" || true; } | head -n 1 || true)

[[ -n "$out" ]] && exec > "$out"
echo "$notes"
if [[ -n "$prev" && -n "${GITHUB_REPOSITORY:-}" ]]; then
  printf '\n**Full Changelog**: https://github.com/%s/compare/%s...%s\n' "$GITHUB_REPOSITORY" "$prev" "$tag"
fi
