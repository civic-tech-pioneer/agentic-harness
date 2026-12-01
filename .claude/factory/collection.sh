#!/bin/sh
# scripts/collection.sh [dir]: prints the root of the factory collection, the folder whose
# projects.toml lists the projects, whatever way this plugin was installed. FACTORY_COLLECTION wins;
# else the nearest of dir (default: the current directory) and its ancestors that holds projects.toml
# or has a child folder that does (the collection beside its projects: watane-mods beside watane);
# else the last collection found, remembered in ${XDG_CONFIG_HOME:-~/.config}/factory/collection, so a
# session started in a scratch folder still finds it. Exit 1 when there is none: ask the human.
# ponytail: first match wins; a second collection on the same path needs FACTORY_COLLECTION.
set -u
MEMO=${XDG_CONFIG_HOME:-$HOME/.config}/factory/collection
found() { mkdir -p "$(dirname "$MEMO")" && echo "$1" > "$MEMO"; echo "$1"; exit 0; }
if [ -n "${FACTORY_COLLECTION:-}" ]; then
  [ -f "$FACTORY_COLLECTION/projects.toml" ] && { cd "$FACTORY_COLLECTION" && pwd; exit 0; }
  echo "collection.sh: FACTORY_COLLECTION=$FACTORY_COLLECTION holds no projects.toml" >&2; exit 1
fi
d=$(cd "${1:-.}" 2>/dev/null && pwd) || { echo "collection.sh: no folder ${1:-.}" >&2; exit 1; }
while :; do
  for c in "$d" "$d"/*/; do
    [ -f "$c/projects.toml" ] && found "$(cd "$c" && pwd)"
  done
  [ "$d" = / ] && break
  d=$(dirname "$d")
done
m=$(cat "$MEMO" 2>/dev/null) && [ -f "$m/projects.toml" ] && { echo "$m"; exit 0; }
echo "collection.sh: no projects.toml at or beside ${1:-.} or its ancestors; set FACTORY_COLLECTION" >&2
exit 1
