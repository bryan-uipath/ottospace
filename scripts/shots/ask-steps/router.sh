#!/bin/sh
# The dispatcher's one-shot stand-in, slow: a reply after 3 s.
cat >/dev/null
sleep 3
echo '{"do":"reply","task":null,"text":"Nothing waits on you: both tasks are running."}'
