# Usage limits in the status bar

The shown conversation's account: how full its 5-hour and weekly windows are, and whether it is
ahead of its time. Mockup: `mockup.html` (style A, side by side: chosen by the owner, 2026-12-23).

## Decided (the owner, 2026-12-23)

- At the bar's left, after the mode and the folder.
- Side by side, always visible while a conversation is focused, read periodically.
- A remote worker's limits carry its machine's name.

## Whose

A reading belongs to the agent process that sent it, never to "Claude": `account_switch` may start
each task on another account, and a token's account has no name the CLI says. A new process starts
with none.

## Sources (probed 2026-12-23)

| Where | On demand, no turn | By its turns |
|---|---|---|
| Claude Code 2.1.356 | `get_usage` with `skip_behaviors`: `rate_limits.five_hour.utilization` 0 to 100, `resets_at` a UTC time | `rate_limit_event`: `unifiedWindows`, 0 to 1, `resetsAt` in seconds |
| The same, by a token | `rate_limits_available: false`: not asked again | as above |
| Codex 0.179 | `account/rateLimits/read` | `account/rateLimits/updated` |

A read that fails says nothing; the next asks again. One on show again is read again, unless read in
the last 15 seconds. How much is used is in the state in a test run only.

`get_usage` is in no public doc: if it goes, the turns' readings stay. Codex's windows go by
`windowDurationMins`: this account's week comes alone, as `primary`.

## Remote workers

- The machine's name before the bars; a narrow bar leaves it to the hover.
- `ReadLimits` goes to a worker of version 4 or later (`msg::LIMITS`), its link up. An older one ends
  the session at a message it does not know: it is not asked, and the hover says to update it.
- The worker says `Limits` only to a main that asked on that connection: it is not told a main's
  version, and an older one would end the session. Never in the job's ring, so never replayed.
  Each new link is asked once, even a token's account; the answer starts with what turns said before.
- Probed on a Janus VM signed in to Claude there (2.1.355): `get_usage` answers with both windows.

## Slices

1. Built, behind `usage_limits`: Claude Code and Codex conversations drawn natively.
2. Built: remote workers, below.
3. The account's name in the hover, where known; readings shared between tasks of one known account.
4. Terminals: Codex's from its session file; Claude Code's has no source ottospace reads.
