#!/usr/bin/env bash
repo="$1"; list="$2"
while IFS= read -r d || [ -n "$d" ]; do
  printf '#DIR\t%s\n' "$d"
  p="$d"; [ -z "$p" ] && p="."
  git -C "$repo" log HEAD --format='%H%x09%ct' -- "$p" | while IFS=$'\t' read -r c t; do
    printf '#C\t%s\t%s\n' "$c" "$t"
    if [ -z "$d" ]; then git -C "$repo" -c core.quotepath=off ls-tree -r "$c"; else git -C "$repo" -c core.quotepath=off ls-tree -r "$c" -- "$d/"; fi
  done
done < "$list"
