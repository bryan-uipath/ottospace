# A waiting agent's card in its city

The owner (2026-12-24): "yes, the app should let you answer from the city"; and for ⌘J: "command+j should
just work as normally, but _if_ there is a city pane _and_ the agent is in, we can show the card there too."

## One request, two places

The city's card holds a task, never a request (`CityCard { at, task, keys }`, `ottospace-core::model::city_card`).
What it draws and answers is the front card of that task's chat, by the paths the conversation's card
takes (`answer_act`, `ask_act`), so there is no copy to go stale and no second queue. It draws in a page of its
own (`ChatHost::City`, `chat_page/city_card.rs`): the conversation page's card, with no composer.

## Rules (the core's)

- Only `Origin::User` opens, answers or closes it. A click opens it, or ⌘J; nothing else does.
- One card, one place with the keys. A click gives them to the card; ⌘J leaves them in the conversation.
  Going to either takes them from the other, so a key never answers twice.
- What takes the keyboard from a conversation takes it from the card. A press on the card gives it back,
  as do the palette and ⌘/ closing.
- Esc closes it and answers nothing, on a question too (in the conversation it declines). In a Deny's
  words, Esc leaves the words first.
- It closes once its agent waits no more in that city: answered in either place, withdrawn, the agent
  ended, the city closed or off show. The agent's next request, already waiting, shows in its place.
- A press or key names the request it is for, its agent, run and ticket (`CardId`): another's, or its last run's
  of the same number, answers nothing.
- A key answers only a request the page painted, in full if it was cut (the shell's check). A held key
  answers once: never the next request too.
- The user's answer lights the building once (`Effect::CityGlow`).
- Not in the side rail's city (a window of its own), one drawn behind panes, or a pane too small for its city (`city_small`), nor
  while no page can draw it (no Chromium): a click there opens the task, as before. A session no task has: its read-only conversation, as before.

## Where it goes

`beside`: right of the icon, else left, below, above, inside the place. No side free, or the icon off the
picture: the camera eases once so the building and its card fit side by side (`Scene::beside_view`). After
that the camera is the user's. An agent at no file floats over the city: nothing moves.
