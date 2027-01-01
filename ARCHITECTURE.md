# Architecture

Xorez Files is one GTK application. The code that changes files knows nothing
about windows, and the window never touches a file itself.

```mermaid
flowchart TD
    A[App grid, command line, other apps] --> B[main.rs: one process]
    B --> C[ui/window.rs: tabs, commands, running jobs]
    C --> D[ui/pane.rs: one folder on screen]
    C -- an Action --> E[ops.rs: works on its own thread]
    E -- progress and name clashes --> C
    E -- the Action that reverses it --> F[(undo list)]
    F --> C
    D --> G[search.rs, thumbs.rs, git.rs]
    C --> H[drives.rs: UDisks]
```

## Modules

| File | Job |
|---|---|
| `src/main.rs` | Command line, and starting the app |
| `src/migrate.rs` | Keeps settings and tags from before the rename |
| `src/ops.rs` | Copy, move, rename, trash, delete and undo |
| `src/archive.rs` | Making and unpacking archives |
| `src/search.rs` | Search, duplicates and disk usage |
| `src/order.rs` | Sorting by one or several things |
| `src/filter.rs` | What the filters match: stars, tags, types, dates and sizes |
| `src/rename.rs` | The new names when many files are renamed |
| `src/drives.rs` | Drive details, disk images, and the rules for what may be erased |
| `src/filemanager1.rs` | Show in folder, asked for by other apps over D-Bus |
| `src/defaults.rs` | The file types that Make default covers |
| `src/config.rs` | Settings, stars, tags and bookmarks |
| `src/kinds.rs`, `thumbs.rs`, `git.rs` | File types, thumbnails, Git status |
| `src/ui/window.rs` | A window: its tabs, menus, commands and jobs |
| `src/ui/commands.rs` | Every command and its shortcut, in one table |
| `src/ui/pane.rs`, `item.rs` | One folder: loading, sorting, filtering, selecting |
| `src/ui/sidebar.rs`, `pathbar.rs`, `palette.rs` | The sidebar, the path and the command palette |
| `src/ui/filters.rs` | The Sort, Select and search filter panels, and the zoom row |
| `src/ui/notify.rs` | Messages in the window and desktop notifications |
| `src/ui/preview.rs`, `props.rs`, `tags.rs`, `prefs.rs` | Preview, Properties, tags, Preferences |
| `src/ui/drives.rs`, `tools.rs`, `dialogs.rs`, `terminal.rs` | Drive dialogs, bulk tools, small dialogs, the terminal panel |
| `src/ui/style.css`, `icons.rs`, `wrap.rs` | The one look |
| `src/icons_data.rs` | Icon outlines, written by `tools/icons.py` |
| `src/tests/` | Tests of the window and of the documentation |
| `data/` | The desktop file, app details, icon and licences |

## Changing files

Everything that changes files is an `Action`, such as `Copy`, `Relocate` or
`Trash`. `ops::run` does it on a thread of its own and hands back an `Outcome`
with a list of what failed and, where there is one, the `Action` that reverses
it. Undo runs that one, and gets back the `Action` for redo in the same way.

Replacing, deleting for good and emptying the trash have no way back, so the
window asks first.

A copy is written under a hidden name beside its target and renamed when it is
complete. Stopping it, or running out of space, leaves nothing behind. Links are
copied as links, and deleting never follows one.

Archives are unpacked the same way. An entry that tries to leave the folder,
with `../` or a full path, is refused.

A finished job shows a message in the window and, if it is worth one, a single
desktop notification. The Undo button on it carries a stamp of the undo list, so
an old notification cannot undo a newer change.

## A folder on screen

`Pane` reads the folder in the background and puts it in one list. The grid, the
list and the compact view all show that list through the same filter, sorter and
selection, so switching view keeps what you selected. A file monitor adds and
removes single files as they change.

Starred, Recent, Trash and each tag are folders too, with an address such as
`tag:///Work`.

Changes show at once. A folder is watched while it is open, and so are the trash
and the folders that hold starred or tagged files. A finished job also reads the
open folders again, and `Window::live` brings the sidebar numbers and drive bars
up to date. A single change is taken straight away; a stream of them is taken in
short steps.

## Commands

`commands.rs` holds one table. The shortcuts, the palette, the shortcut list and
most menu entries come from it, and a test compares it with the README. A command
that is on or off is listed in `TOGGLES`, which gives it a tick in the menu and a
label in the palette. `Window::sync` sets them all after every command.

## Stars and tags

`marks.json` maps the address of a file to its tags. Moving or renaming a file in
the app moves its entry as well. A program that moves the file outside the app
does not, and the entry is left without a file.

## Erasing a drive

`drives::may_erase` decides, and it works on a plain description of the system's
drives. It says no to anything built in, to a drive that holds the system, swap,
LVM, RAID or an open encrypted volume, and to anything it does not recognise.

It runs when the button is drawn and again right before formatting. The second
time, the model, serial number and size have to be the same as before, so a drive
that was swapped in between is left alone. The work itself is done by UDisks,
which asks for your password if your system wants it.

## Rust and GTK

- State lives in `Cell` and `RefCell`. A `RefCell` is not held while calling GTK,
  because GTK may call straight back and borrow it again.
- Callbacks hold weak references, so closing a tab or window frees it.
- Slow work runs on another thread and sends its results through a channel.

Newer GTK measures text that wraps differently, which can leave large gaps in a
dialog. `dialogs::scrolled` and `preview::facts_grid` are there for that.
