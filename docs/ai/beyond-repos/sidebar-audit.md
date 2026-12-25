# Sidebar sections: what differs

An audit of the left rail's eleven sections, from the code at `57fcd8053` (2026-12-24). The rules it led to are
in [ui.md](../ui.md#sidebar-sections). Paths are in `crates/ottospace/src/`.

Shared already: the header (`bar_header`) and, but for Marks and Calendar, the row (`sidebar_row`).

| Section | Heading | Hover actions | Menu: ⋯ / right click | Click | Empty |
|---|---|---|---|---|---|
| Tasks | `heading_row`, folds | words | no / yes | conversation | text, button |
| Repos | `section_heading`, folds | icons | no / yes | terminal or task | action rows |
| Marks | none | ✎ × always | no / no | goes there | text |
| Calendar | none | Join | no / no | nothing; ↵ joins | day grid |
| Projects | `section_heading`, folds (new) | none yet | no / no | opens the note | text |
| Agents | `sub_heading`, no fold | words, ⋯ | yes / no | folds its tasks | none |
| Routines | `section_heading`, folds | glyphs, some always | yes / no | folds its runs | action row |
| Skills | `section_heading`, folds | none | no / no | opens the file | text |
| History | none | none | no / no | transcript | text |
| Changes | its own, no fold | a tick, always | no / no | opens the file | text |
| Machines | its own, no fold | ⋯ always | yes / yes | folds; hosts: nothing | card |

## To fix, the most felt first

1. **Menus**: one gesture works in Tasks and Repos, the other in Routines and Agents. Both, everywhere.
2. **Dead rows**: Machines' hosts look clickable and are not (`machines.rs:599`); a meeting's click does nothing
   where ↵ joins (`calendar.rs:1118`).
3. **Machines has no list keys**: `list_rows` gives it none.
4. **Headings**: five looks. Tasks' (`main.rs:9608`, `progress.rs:287`), Changes' (`changes.rs:378`) and Machines'
   (`machines.rs:122`) move to `section_heading`, or `sub_heading` once it is in `ui/`.
5. **Hover actions**: words, icons and raw glyphs, some always drawn. Routines' and Marks' move to `words.rs`.
6. **+**: Machines' Pair another… is in the body, not the header.
7. **Empty states**: one `empty_state(line, action)`.
8. **⇧-click**: Skills and unreadable routine files ignore it (`skills.rs:142`, `routines.rs:218`); ⇧↵ works.
9. **Gaps**: 0, 2 or 4 points between rows. Marks' rows are buttons of their own.
10. **Tooltips**: Agents' and Machines' rows cut their titles and say nothing on hover.

Shared pieces to make: `group_heading` (heading, control mark, tooltip, click), `empty_state`, `row_menu_on` (both
gestures), `section_list` (the scrolling container, ten copies).
