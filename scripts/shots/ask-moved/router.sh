#!/bin/sh
# The dispatcher's stand-in: "fix the login" filed at once; anything else, after 2 s, a message
# in its own words to the first task (a proposal).
in=$(cat)
case "$in" in
  *'<words>fix the login</words>'*) echo '{"do":"new_task","title":"Fix the login","text":"fix the login"}' ;;
  *) sleep 2; t=$(printf '%s\n' "$in" | sed -n 's/.*"id":\([0-9]*\).*/\1/p' | head -n 1); echo "{\"do\":\"message\",\"task\":$t,\"text\":\"Please hurry: the release is at five.\"}" ;;
esac
