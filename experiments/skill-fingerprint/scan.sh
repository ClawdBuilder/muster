#!/usr/bin/env bash
label="$1"; shift
tmp="$(mktemp -d)"
: > "$tmp/meta"
for root in "$@"; do
  [ -d "$root" ] || continue
  if command -v cygpath >/dev/null 2>&1; then root="$(cygpath -m "$root")"; fi
  for s in "$root"/*/; do
    [ -d "$s" ] || continue
    n="$(basename "$s")"
    [ "$n" = "synced" ] && continue
    kind=dir; [ -L "$root/$n" ] && kind=link
    (cd "$root/$n" && find -L . -type f -not -path './.git/*' | sed 's|^\./||' | LC_ALL=C sort) | while IFS= read -r f; do
      printf '%s\t%s\t%s\t%s\t%s\n' "$label" "$root" "$n" "$kind" "$f"
    done >> "$tmp/meta"
  done
done
awk -F'\t' '{print $2"/"$3"/"$5}' "$tmp/meta" > "$tmp/paths"
git hash-object --no-filters --stdin-paths < "$tmp/paths" > "$tmp/raw"
git -c core.autocrlf=input -c core.safecrlf=false hash-object --stdin-paths < "$tmp/paths" > "$tmp/lf" 2>/dev/null
paste "$tmp/meta" "$tmp/raw" "$tmp/lf"
rm -rf "$tmp"
