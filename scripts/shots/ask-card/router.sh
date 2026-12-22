#!/bin/sh
# The dispatcher's stand-in, after 2.5 s: its own words to task 1 (held for Send).
cat >/dev/null
sleep 2.5
echo '{"do":"message","task":1,"text":"Keep the return path in redirect() and add a test for it before the release at five."}'
