#!/usr/bin/env bash
# Converts the pictures of the untype interface in deck/screens/ into data URIs at
# deck/assets/<name>.datauri.txt (token {{NAME}}): JPEG for the windows, PNG for what has
# transparent surroundings (the overlay, the dropdown, Push-to-Act).
# The pictures come from the app's own example scenes, which hold made-up data (see README.md).
# A picture taken from the running app must never show transcript text, keys or personal content.
set -eu
cd "$(dirname "$0")"
mkdir -p ../assets
for png in *.png; do
  name="${png%.png}"
  case "$name" in
    ui-overlay-*|ui-menu-*|ui-push-to-act)
      printf 'data:image/png;base64,%s' "$(base64 -i "$png" | tr -d '\n')" > "../assets/$name.datauri.txt"
      echo "$name -> png"
      continue ;;
  esac
  jpg="$(mktemp -t "$name").jpeg"
  width=$(sips -g pixelWidth "$png" | awk '/pixelWidth/{print $2}')
  if [ "$width" -gt 1800 ]; then
    sips -s format jpeg -s formatOptions 86 --resampleWidth 1800 "$png" --out "$jpg" >/dev/null
  else
    sips -s format jpeg -s formatOptions 86 "$png" --out "$jpg" >/dev/null
  fi
  printf 'data:image/jpeg;base64,%s' "$(base64 -i "$jpg" | tr -d '\n')" > "../assets/$name.datauri.txt"
  rm -f "$jpg"
  echo "$name -> $(wc -c < "../assets/$name.datauri.txt") chars"
done
