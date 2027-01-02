---
name: telemetry-watch
description: Made-up. New errors in the telemetry.
trigger:
  cron: "0 7 * * *"
---

Look for new errors since the last run; open a draft PR for a small fix.
