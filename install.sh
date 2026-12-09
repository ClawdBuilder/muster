#!/bin/sh
# Installs muster for the current user on Linux (WSL too). No sudo.
#
#   curl -fsSL https://raw.githubusercontent.com/ClawdBuilder/muster/main/install.sh | sh
#
# It downloads the newest release, checks the file against SHA256SUMS and puts
# it in ~/.local/bin. Run it again to update.
#
# Settings (environment variables):
#   MUSTER_INSTALL_DIR  the folder to install into
#   MUSTER_VERSION      a release tag such as v0.1.1; the newest when unset
#   MUSTER_BASE_URL     where the files are fetched from (mirrors, tests)

set -eu

repo="ClawdBuilder/muster"

fail() {
    echo "$1" >&2
    exit 1
}

case "$(uname -s) $(uname -m)" in
    "Linux x86_64" | "Linux amd64") asset="muster-linux-x86_64" ;;
    *) fail "muster has no build for $(uname -s) on $(uname -m). Build it from source: https://github.com/$repo#build" ;;
esac

if [ -n "${MUSTER_BASE_URL:-}" ]; then
    base="${MUSTER_BASE_URL%/}"
elif [ -n "${MUSTER_VERSION:-}" ]; then
    base="https://github.com/$repo/releases/download/$MUSTER_VERSION"
else
    base="https://github.com/$repo/releases/latest/download"
fi
dir="${MUSTER_INSTALL_DIR:-$HOME/.local/bin}"

# A progress bar when a person is watching, nothing extra in a log or a pipe.
bar=""
if [ -t 2 ]; then bar=1; fi

# fetch URL FILE BAR: BAR is 1 to show a progress bar.
fetch() {
    if command -v curl >/dev/null 2>&1; then
        # The timeout moves curl on to the host's next address when one does
        # not answer.
        if [ -n "$3" ]; then
            curl -fL --progress-bar --connect-timeout 10 --retry 2 "$1" -o "$2"
        else
            curl -fsSL --connect-timeout 10 --retry 2 "$1" -o "$2"
        fi
    elif command -v wget >/dev/null 2>&1; then
        if [ -n "$3" ] && wget --help 2>&1 | grep -q -e --show-progress; then
            wget -q --show-progress "$1" -O "$2"
        else
            wget -q "$1" -O "$2"
        fi
    else
        fail "curl or wget is needed to download muster."
    fi
}

tmp="$(mktemp -d)"
new=""
trap 'rm -rf "$tmp"; [ -z "$new" ] || rm -f "$new"' EXIT

echo "Downloading $base/$asset"
fetch "$base/$asset" "$tmp/$asset" "$bar" || fail "Could not download $base/$asset. Nothing was installed."
fetch "$base/SHA256SUMS" "$tmp/SHA256SUMS" "" || fail "Could not download $base/SHA256SUMS. Nothing was installed."

want="$(awk -v name="$asset" '$2 == name || $2 == "*" name { print $1 }' "$tmp/SHA256SUMS")"
[ -n "$want" ] || fail "SHA256SUMS has no line for $asset. Nothing was installed."
if command -v sha256sum >/dev/null 2>&1; then
    got="$(sha256sum "$tmp/$asset" | awk '{ print $1 }')"
else
    got="$(shasum -a 256 "$tmp/$asset" | awk '{ print $1 }')"
fi
[ "$got" = "$want" ] || fail "The checksum of $asset does not match SHA256SUMS (got $got, expected $want). Nothing was installed."
echo "Checked against SHA256SUMS."

# Copy beside the target, then rename: the swap is one step, and a muster that
# is running keeps its old file.
mkdir -p "$dir"
new="$dir/.muster.new.$$"
cp "$tmp/$asset" "$new"
chmod 755 "$new"
mv -f "$new" "$dir/muster"
new=""

echo "$("$dir/muster" --version | head -n 1) is installed at $dir/muster"
case ":$PATH:" in
    *":$dir:"*) ;;
    *)
        echo "$dir is not on your PATH. Add this line to ~/.profile, then open a new terminal:"
        echo "    export PATH=\"$dir:\$PATH\""
        ;;
esac
echo "Run: muster"
