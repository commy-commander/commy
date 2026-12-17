#!/bin/sh
set -eu

out="${1:?usage: flagless-emoji.sh <folder>}"
mkdir -p "$out/fonts" "$out/cache"
out="$(cd "$out" && pwd)"

emoji="$(fc-match -f '%{file}' 'Noto Color Emoji')"
case "$emoji" in
  *NotoColorEmoji*) ;;
  *) echo "Noto Color Emoji is not installed" >&2; exit 1 ;;
esac

if ! python3 -m venv "$out/venv" >/dev/null 2>&1; then
  sudo apt-get install -y --no-install-recommends python3-venv >/dev/null
  python3 -m venv "$out/venv"
fi
"$out/venv/bin/pip" install --quiet --disable-pip-version-check fonttools==4.69.1
"$out/venv/bin/pyftsubset" "$emoji" --unicodes='U+0000-1F1E5,U+1F200-10FFFF' --layout-features='*' --output-file="$out/fonts/NotoColorEmoji.ttf"

cat >"$out/fonts.conf" <<CONF
<?xml version="1.0"?>
<!DOCTYPE fontconfig SYSTEM "fonts.dtd">
<fontconfig>
  <include ignore_missing="yes">/etc/fonts/fonts.conf</include>
  <dir>$out/fonts</dir>
  <cachedir>$out/cache</cachedir>
  <selectfont><rejectfont><glob>$emoji</glob></rejectfont></selectfont>
</fontconfig>
CONF

[ "$(FONTCONFIG_FILE="$out/fonts.conf" fc-match -f '%{file}' 'Noto Color Emoji')" = "$out/fonts/NotoColorEmoji.ttf" ] || { echo "the flag-less emoji font did not take over" >&2; exit 1; }
echo "$out/fonts.conf"
