<p align="center">
  <img src=".github/icon.png" width="128" alt="Xorez Files icon">
</p>

<h1 align="center">Xorez Files</h1>

<p align="center"><i>One look. All your files. Nothing in the way.</i></p>

<p align="center">
  <a href="https://github.com/khavishauckaloo/xorez-files/actions/workflows/tests.yml"><img src="https://github.com/khavishauckaloo/xorez-files/actions/workflows/tests.yml/badge.svg" alt="Tests"></a>
  <a href="https://github.com/khavishauckaloo/xorez-files/releases/latest"><img src="https://img.shields.io/github/v/release/khavishauckaloo/xorez-files?color=4682b4" alt="Latest release"></a>
  <a href="https://github.com/khavishauckaloo/xorez-files/blob/main/LICENSE"><img src="https://img.shields.io/badge/license-Apache%202.0-blue" alt="Apache License 2.0"></a>
  <img src="https://img.shields.io/badge/platform-Linux-lightgrey" alt="Linux">
</p>

<p align="center">
  <a href="#installing"><b>Install</b></a>
  &nbsp;&middot;&nbsp;
  <a href="#getting-started"><b>Walk through it</b></a>
  &nbsp;&middot;&nbsp;
  <a href="#features"><b>Features</b></a>
  &nbsp;&middot;&nbsp;
  <a href="https://github.com/khavishauckaloo/xorez-files/releases"><b>Releases</b></a>
  &nbsp;&middot;&nbsp;
  <a href="TESTING.md"><b>Testing</b></a>
  &nbsp;&middot;&nbsp;
  <a href="ARCHITECTURE.md"><b>Architecture</b></a>
</p>

<p align="center">
  <img src="docs/screenshots/preview.png" width="720" alt="A folder of pictures with the preview panel and the terminal open">
</p>

## Contents

- [What it does](#what-it-does)
- [Systems tested](#systems-tested)
- [Installing](#installing)
- [Getting started](#getting-started)
- [Features](#features)
- [Keyboard shortcuts](#keyboard-shortcuts)
- [Command line](#command-line)
- [Default file manager](#default-file-manager)
- [Updating](#updating)
- [Troubleshooting](#troubleshooting)
- [Your data](#your-data)
- [Uninstalling](#uninstalling)
- [For developers](#for-developers)

## What it does

Xorez Files is a file manager for the Linux desktop. It has tabs, a split view,
search, tags, a preview panel and a terminal, and it can undo almost everything
it does to your files.

It has one dark look, the same as [my website](https://khavishauckaloo.github.io)
and [Xorez Terminal](https://github.com/khavishauckaloo/xorez-terminal). Your
desktop theme does not change it, and it does not change your desktop.

## Systems tested

| System | Status |
|---|:---:|
| Ubuntu 26.04 | ✅ Tested |
| Ubuntu 24.04 | ✅ Tested |
| Other distributions and desktops | ⚠️ Not tried |

It needs GTK 4.14, libadwaita 1.5, VTE 0.76 and GtkSourceView 5 or newer. There
is no Windows or macOS version.

## Installing

### Package (Ubuntu)

Download [xorez-files_amd64.deb](https://github.com/khavishauckaloo/xorez-files/releases/latest/download/xorez-files_amd64.deb),
then, in the folder it is in:

```bash
sudo apt install ./xorez-files_amd64.deb
```

`apt` also installs what the features need: tools for drives, archives,
thumbnails, media, phones and servers. The `universe` part of Ubuntu has to be
on, which it is by default.

Open **Xorez Files** from the app grid, or run `xorez-files`. The package is for
64-bit Intel and AMD computers. On ARM, install from source.

### From source

```bash
git clone https://github.com/khavishauckaloo/xorez-files.git
cd xorez-files
bash scripts/install.sh
```

This builds the app, which takes a few minutes, and installs it for your user
only. If a build tool, a library or one of the tools its features use is missing,
it asks before installing it with `apt`, which is the only step that needs your
password. Add `--yes` to skip the question. On systems without `apt`, it tells
you what to install. Use one method or the other, not both.

Ubuntu 24.04 comes with an older Rust than this needs. Get a newer one from
[rustup.rs](https://rustup.rs) first.

## Getting started

### 1. Open the command palette

Press `Ctrl+K` and type part of what you want, such as `split` or `zoom`. Every
command is in there, with its shortcut next to it. Options show whether they are
on or off.

<p align="center">
  <img src="docs/screenshots/palette.png" alt="The command palette">
</p>

### 2. Find a file

`Ctrl+F` opens the search. It looks in the open folder, in its subfolders or
inside the files. Click an empty part of the folder, or press `Escape`, to close
it. If you have typed something it stays open, and `Escape` or the button next to
it closes it.

<p align="center">
  <img src="docs/screenshots/search.png" alt="Files found in subfolders">
</p>

### 3. Tag it

Right-click a file and open **Tag**. A tick means the file has that tag. Click it
again to take the tag off.

<p align="center">
  <img src="docs/screenshots/tags.png" alt="The Tag menu, with two tags ticked">
</p>

### 4. Work in two folders

`F3` splits the view and `F6` switches sides. `Shift+F5` copies what is selected
to the other side and `Shift+F6` moves it.

<p align="center">
  <img src="docs/screenshots/split.png" alt="Two folders side by side">
</p>

## Features

### Getting around

- Tabs, and grid, list and compact views. Each folder remembers its view and
  how it is sorted.
- Icons from 50% to 300% in every view, with `Ctrl +`, `Ctrl -` and `Ctrl 0`,
  or `Ctrl` and the mouse wheel. The size is shown as you change it.
- Counts, folders, free space and Git marks follow changes as they happen,
  including ones made by other programs.
- Click a folder in the path bar, or press `Ctrl+L` to type a path.
- Bookmarks are shared with GNOME Files.
- Right-click Recent, Starred or any other place to hide it. Right-click another
  place, or open Preferences, to bring it back.

### Search and selection

- Filter by star, tag, type, date and size, with regular expressions if you want.
  Type your own extensions, choose a day or a range of days on a calendar, and
  give a size or a range of sizes.
- **Sort** by name, size, type, date changed and date created, several at once.
  The first one you tick sorts first. Newest first is the default.
- Dates go by when a file was changed or created. Linux does not reliably record
  when one was opened. Where there is no creation date, the date changed is used.
- **Select** by stars, tags and types. A file needs to match one tick in every
  group you use.
- See what takes up space, folder by folder.
- Find duplicates. It compares the contents and always keeps one copy.

### Stars and tags

- Make your own tags, each with a colour. No two can have the same name.
- Rename a tag and every file follows. Delete one, several or all of them.
- The sidebar shows how many files each tag is on. Drop a file on a tag to add it.

### Working with files

- Copies show their speed and the time left. Pause or stop them. A stopped copy
  leaves no half-finished file behind.
- **Copy to** and **Move to** ask for a folder.
- When a name is taken: replace, merge, skip or keep both, once or for all.
- Rename many files at once and see the result first.
- Make zip, 7z, tar.gz, tar.xz, tar.zst and tar archives. Zip and 7z can have a
  password.
- Extract all of those, and rar, deb and iso. A RAR with a password also needs
  `7zip-rar`.
- Change permissions and work out checksums in Properties.
- Add your own commands to the right-click menu.
- Replacing a file, deleting for good, emptying the trash and formatting a drive
  cannot be undone. The app asks first each time, except when you have told it to
  delete old trash by itself.

| Rename many | Properties |
|---|---|
| ![Six new names before they are used](docs/screenshots/rename.png) | ![The properties of a folder](docs/screenshots/properties.png) |

### Trash

**Restore** puts the picked items back where they were, and **Restore all** puts
back everything. Empty all of it, or only what has been there for some number of
days. In Preferences, old items can be deleted by themselves after a day, a week,
a month or three months. That is off until you turn it on.

### Looking inside

- `Space` shows a file quickly and `F7` opens the preview panel: pictures, PDFs,
  code, text, archives, music and video.
- Changed files in a Git folder are marked, and the branch is in the status bar.
- `F4` opens a terminal under the files, with your own shell.

### Disk images

Double-click an `.iso`, or right-click it and choose **Open disk image**. It
opens as a read-only drive in the sidebar. Eject it there when you are done.

### Show in folder

When Xorez Files is your [default file manager](#default-file-manager), **Show
in folder** in a browser or another app opens the folder here with the file
selected.

### Drives and servers

- Right-click a drive for its model, size, file system, partitions and free
  space.
- Rename or format USB drives and memory cards as exFAT, FAT32, NTFS or ext4.
- Open phones, and SSH, Windows share, FTP, WebDAV and NFS servers.

Built-in drives cannot be formatted, and neither can a drive the system runs
from. You type the drive's name before anything is erased, and it is checked
again right before it starts.

### Menus and messages

- Menus stay open while you tick options. They close when you click outside,
  switch to another app or press `Esc`.
- In the Sort and Select panels, `Enter` saves and `Esc` cancels.
- A message at the bottom of the window says what happened, with its own mark
  for success, information and failure.
- Trashing, deleting, restoring, emptying the trash, copying, moving,
  compressing, extracting, formatting, renaming a drive and anything that fails
  also send a desktop notification, once per task. A move or a trash can be
  undone from it.
- Preferences turns desktop notifications off. Do Not Disturb hides the pop-ups
  as it does for other apps.

### Starting over

| Reset | Where | What it does |
|---|---|---|
| Search | The search bar | Clears the text, scope, Regex and every filter |
| Sort | The Sort panel | Newest first, in this folder or in every folder |
| View and icon size | The View menu | A grid at 100%, in this folder or in every folder |
| Sidebar | The sidebar menu and Preferences | Shows hidden places again |
| All settings | Preferences | Puts every preference back |

Each is also under **Reset** in the main menu and in the command palette. Files,
tags, stars, bookmarks and your own commands are never touched. Resetting every
folder or all settings asks first.

## Keyboard shortcuts

The same list is in the app: `F1`

<details>
<summary>Every shortcut</summary>

**Go**

| Keys | What it does |
|---|---|
| `Alt+Left` | Back |
| `Alt+Right` | Forward |
| `Alt+Up`, `Backspace` | Up one folder |
| `Alt+Home` | Go home |
| `Ctrl+L` | Type a path |
| `Ctrl+K`, `Ctrl+Shift+P` | Command palette |
| `Ctrl+F` | Search and filter |
| `F5`, `Ctrl+R` | Refresh |

**Tabs and panes**

| Keys | What it does |
|---|---|
| `Ctrl+T` | New tab |
| `Ctrl+W` | Close tab |
| `Ctrl+Shift+T` | Reopen closed tab |
| `Ctrl+N` | New window |
| `F3` | Split view |
| `F6` | Switch pane |
| `Shift+F5` | Copy to the other pane |
| `Shift+F6` | Move to the other pane |

**Files**

| Keys | What it does |
|---|---|
| `Ctrl+Enter` | Open in new tab |
| `Space` | Quick look |
| `Ctrl+Shift+N` | New folder |
| `Ctrl+Alt+N` | New file |
| `F2` | Rename |
| `Ctrl+F2` | Rename many |
| `Ctrl+D` | Duplicate |
| `Ctrl+M` | Make a link |
| `Delete` | Move to trash |
| `Shift+Delete` | Delete for good |
| `Ctrl+Shift+G` | Edit tags… |
| `Ctrl+B` | Star or unstar |
| `Ctrl+Shift+D` | Add to sidebar |
| `Alt+Enter`, `Ctrl+I` | Properties |

**Edit**

| Keys | What it does |
|---|---|
| `Ctrl+Z` | Undo |
| `Ctrl+Shift+Z` | Redo |
| `Ctrl+X` | Cut |
| `Ctrl+C` | Copy |
| `Ctrl+V` | Paste |
| `Ctrl+Shift+C` | Copy path |
| `Ctrl+A` | Select all |
| `Ctrl+Shift+A` | Select nothing |
| `Ctrl+Shift+I` | Invert selection |
| `Ctrl+S` | Select by pattern |

**View**

| Keys | What it does |
|---|---|
| `Ctrl+1` | Grid |
| `Ctrl+2` | List |
| `Ctrl+3` | Compact |
| `Ctrl++`, `Ctrl+=`, `Ctrl+keypad +` | Bigger icons |
| `Ctrl+-`, `Ctrl+keypad -` | Smaller icons |
| `Ctrl+0` | Reset icon size |
| `Ctrl+H` | Show hidden files |
| `F9` | Sidebar |
| `F7` | Preview panel |
| `F4` | Terminal panel |
| `F11` | Full screen |

**App**

| Keys | What it does |
|---|---|
| `Ctrl+,` | Preferences |
| `Ctrl+?`, `F1` | Keyboard shortcuts |
| `Ctrl+Q` | Quit |

</details>

Everything else is in the palette.

## Command line

```
xorez-files [options] [folder or file...]
```

Each folder opens in a tab. A file is shown selected in its folder, and an
archive or ISO image is opened.

| Option | What it does |
|---|---|
| `-n`, `--new-window` | Open another window |
| `-s`, `--select` | Show the items in their folder instead of opening them |
| `-v`, `--version` | Print the version |
| `-h`, `--help` | Print the options |

## Default file manager

Choose **Make default** in Preferences to open folders, archives (zip, 7z, tar,
rar and compressed files) and ISO images with it. Opening an archive asks
whether to extract it. Photos, documents and other files keep their own apps.
This also makes **Show in folder** come here. If it still opens another file
manager, log out and back in once.

To give folders and zip files back to GNOME Files, run the command below. Other
types can be changed in your system's settings.

```bash
xdg-mime default org.gnome.Nautilus.desktop inode/directory application/zip
```

## Updating

**Coming from Slash Files?** Install the Xorez Files package. It removes the old one and
keeps your settings, tags, stars and bookmarks.

Install the newer `.deb` the same way. The app does not check for updates.

## Troubleshooting

| Problem | Fix |
|---|---|
| **Show in folder** opens another file manager | Make Xorez Files the default, then log out and back in |
| Thumbnails, drives, archives, phones or servers do not work after installing from source without `apt` | Install `udisks2`, `gvfs`, `7zip`, `bsdtar`, `poppler-utils` and `ffmpegthumbnailer` |
| A disk image does not open | The image may be damaged |
| A RAR with a password does not open | `sudo apt install 7zip-rar` |
| A file on a tag has gone | Stars and tags follow files moved in this app, not ones moved by other programs |

## Your data

| What | Where |
|---|---|
| Settings and open tabs | `~/.config/xorez-files/settings.json` |
| Stars and tags | `~/.local/share/xorez-files/marks.json` |
| Bookmarks | `~/.config/gtk-3.0/bookmarks`, shared with GNOME Files |

Nothing is sent anywhere. The app only uses the network when you connect to a
server.

## Uninstalling

```bash
sudo apt remove xorez-files          # keeps your settings, stars and tags
bash scripts/uninstall.sh            # if you installed from source
bash scripts/uninstall.sh --all      # the same, and removes the settings, stars and tags
```

## For developers

Rust with GTK 4, libadwaita, VTE and GtkSourceView through [gtk-rs](https://gtk-rs.org).

- [ARCHITECTURE.md](ARCHITECTURE.md): how the code fits together
- [TESTING.md](TESTING.md): what is tested and how to run it
- [CONTRIBUTING.md](CONTRIBUTING.md): what to run before committing
- [CHANGELOG.md](CHANGELOG.md): what changed in each version

```bash
bash scripts/dev.sh              # build and run without installing
bash tools/test.sh               # run the tests away from your desktop
bash scripts/build-deb.sh        # build dist/*.deb
```

Part of Xorez. Built by [Khavish Auckaloo](https://khavishauckaloo.github.io).

## License

[Apache License 2.0](LICENSE) © 2026 Khavish Auckaloo. Icons are from
[Lucide](https://lucide.dev). See [NOTICE](NOTICE).
