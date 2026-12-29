# Devices (proposed)

A phone, a board, a headset attached to a machine, given to one task at a time. First: an Android phone
on this Mac. The owner's ask, 2026-12-23; the machine side is `remote-workers/plan.md`, "What a machine has".

## What the user sees

```
Machines
  ▸ ● atlas                       online  ⋯
  Devices · 2
    ● Pixel 8        Android · free       ⋯
    ● Galaxy S24     Android · 641 Fix the login screen   ⋯
    + Add device…
```

- **+ Add device…** lists what each kind's command finds now, and why one cannot be used: *Unlock it and allow
  USB debugging*. Choosing one adds it by a name of its own (`pixel-8`), kept in Taloplex's home.
- Its row: connected or not, and the task that has it (a click goes there). Its menu: New task…, Rename…, Remove….
- No device kind in the settings: no Devices heading.

## Tagging one

`%pixel-8 >app Check the login screen`. No new mark: `%` says where a task runs, and a device says it too, the
machine it is attached to. Only this Mac at first; a worker's device later names that worker by the same tag.

- Not connected: the box refuses before the start, and says why.
- Another task has it: this one waits in line for it, as for a machine at its limit.
- A task has it from its start until it is Done, or the user takes it back from the device's menu.

## What its agent gets

The device's variables in its environment (`ANDROID_SERIAL`, so a plain `adb` reaches that phone alone by
default), and a line in "Taloplex context": which device, its name, and that it is this task's only one.

**This is no fence.** An agent here has a shell: with `adb` installed, any task can reach any phone plugged in, by
its serial. Adding a device decides what Taloplex offers and says, not what a shell can do. The add screen says so.

## A kind is a block of settings

```json
"devices": {
  "android": {
    "name": "Android",
    "list": ["adb", "devices", "-l"],
    "after": "List of devices attached",
    "fields": { "id": 1, "status": 2, "name": "model:" },
    "ready": "device",
    "not_ready": { "unauthorized": "Unlock it and allow USB debugging" },
    "env": { "ANDROID_SERIAL": "{id}" },
    "tell": "Use adb; it reaches this phone."
  }
}
```

`list` is an argv, run by no shell, on the user's word (opening the pane, Add device…, a tagged start). A field is
a word's place in the line, or the word it starts with. What it prints is untrusted: names cut, ids checked, as a
provider's machines are.

## Slices

1. The settings, the list, Add device…, the rows. Tests: a stand-in command.
2. The tag, the refusal, the environment and the context line.
3. One task at a time: the line, taking it back.
4. Later: a worker's devices (`Hello` carries names), a routine's `machine: [has:android]`, a live picture of the screen.

## To decide

1. `%` for devices too, or a mark of their own. Recommended: `%`.
2. A second task waits, or is refused. Recommended: waits.
3. A task keeps its device until Done, or only while its agent works. Recommended: until Done; a phone mid-test
   is not handed over at a pause.
