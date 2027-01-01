# How Xorez Files is tested

- [Running the tests yourself](#running-the-tests-yourself)
- [How much of the code the tests reach](#how-much-of-the-code-the-tests-reach)
- [What is covered](#what-is-covered)
- [What is not covered](#what-is-not-covered)
- [Drives](#drives)
- [How this page stays true](#how-this-page-stays-true)

## Running the tests yourself

```bash
sudo apt install xvfb xauth dbus-daemon openbox xdotool
bash tools/test.sh
```

The window tests open the real app on a virtual screen, with a temporary home
folder, and click and type in it. Your own files, windows and settings are not
touched. It takes a few minutes.

`cargo test` on its own runs everything except the window.

CI runs all of it on Ubuntu 26.04 for every push to `main`.

## How much of the code the tests reach

```bash
sudo bash tools/coverage.sh
```

It needs [cargo-llvm-cov](https://github.com/taiki-e/cargo-llvm-cov). CI runs it
without the drive tests and fails below 74% of lines.

## What is covered

<!-- generated: test-inventory -->

| Area | What it covers | Checks |
|---|---|---:|
| **Files and archives** | Copy, move, rename, trash and undo on real files, and every archive format | 21 |
| **Search, thumbnails and Git** | Finding files, duplicates, disk usage, damaged pictures | 6 |
| **Settings, stars and tags** | Old settings files, tag names, what happens to files when a tag changes | 8 |
| **Drives** | Which drives may be erased, and reading disk images | 9 |
| **Interface and documentation** | Shortcuts, typed paths, checksums, the clipboard, default apps, links, the version and this list | 17 |
| **The window** | The real app, used with a mouse and a keyboard | 209 |
| | **Total** | **270** |

<details>
<summary>Every check, by name</summary>

#### Files and archives

`src/ops.rs`

- Copy keeps links modes and times
- Copy into same folder makes a numbered copy
- Folder never goes inside itself
- Clashes
- Merging a move can be undone
- Move across drives
- Swapping two names
- Renaming never overwrites
- Delete does not follow links
- Cancel leaves no partial file
- Big and sparse files
- Trash undo and redo
- Unreadable items are reported and the rest is copied
- Names split

`src/archive.rs`

- Round trips
- Refuses to write outside
- Several roots go in a folder

`src/rename.rs`

- Templates
- Replace
- Cases
- Problems

#### Search, thumbnails and Git

`src/search.rs`

- Searches
- Searches between dates
- Finds duplicates but not hard links
- Counts usage

`src/thumbs.rs`

- Renders and survives bad files

`src/git.rs`

- Parses

#### Settings, stars and tags

`src/config.rs`

- Old or partial settings still load
- Marks from an older version get the first tags
- No two tags share a name
- A tag goes on and comes off
- Renaming and deleting reach every file
- Stars follow the same rule
- Tag addresses
- Trash age

#### Drives

`src/drives.rs`

- The part of an image with the files is picked
- A usb stick is fine
- Built in drives are refused
- A system running from usb is refused
- Another partition on the same stick counts
- Swap encryption lvm and raid are refused
- Unknown empty protected and optical are refused
- A swapped drive is noticed
- Labels and mount lines

#### Interface and documentation

`src/ui`

- Reads what nautilus writes
- No shortcut is used twice and every icon exists
- Globs
- Natural order
- Typed paths
- Known checksums
- Recursive modes do not make files runnable

`src/tests/project.rs`

- Every picture and file link exists
- Every link inside a page has its heading
- The changelog starts with this version
- The app details name this version
- The website details point at real files
- Every shortcut in the app is in the readme
- The test list is current

`src/defaults.rs`

- The desktop file lists every type
- Packages keep their own apps

`src/filemanager1.rs`

- The activation file is ours to write and remove

#### The window

`src/tests/window.rs`

- The folder is listed
- One button selects everything
- Then it selects nothing
- A click on empty space unselects
- Selecting only one type of file
- Escape unselects
- Ctrl+f opens the search
- A click on empty space closes it
- It finds a file
- A search with text stays open
- The close button closes it
- Filtering by star
- Escape closes it from a filter too
- Folders start latest first
- The sort panel opens
- Latest first is ticked
- Options of an unticked key are hidden
- Ticking a key shows its options
- Two keys are numbered
- Nothing changes before saving
- The panel stays open after a tick
- Cancel closes it
- And changes nothing
- A click elsewhere closes it
- And discards the ticks
- Saving nothing is refused
- Save applies the choice
- And says so
- Folders first, then Z to A
- Reset goes back to latest first
- Reset keeps the panel open
- And shows the default
- Bigger icons
- It says from and to
- Steps in a row count from the first
- Reset
- And says it was reset
- It stops at the smallest
- Each option: normal icons
- Each option: icons grow
- The menu has the icon size
- Its button works and the number follows
- And resets
- Selecting nothing is refused
- Nothing is selected before saving
- Either of two types
- It closes and says how many
- It remembers the ticks
- Different groups must both hold
- Reset clears ticks and selection
- By a typed ending
- A bad ending is refused
- Filter by a typed ending
- The button shows it
- And says so
- Clear filters shows everything
- Size “Each option” is refused
- Files of exactly 5 bytes
- It says what is shown
- A range the wrong way round is refused
- Nothing between 6 and 9 bytes
- One filter can be cleared
- One day finds the file changed then
- The button shows the date
- An end before the start is refused
- A range of dates
- Today
- Two marks of one group mean either
- Marks of two groups mean both
- Closing the search forgets the filters
- A header click sorts by that column alone
- There is a column for the created date
- A folder keeps its own sort order
- The filter follows a renamed tag
- And lets go of a deleted one
- Each option is offered for a file
- Each option opens “Each option”
- The new folder exists
- A name with a slash is refused
- The new file exists
- The rename box opens beside the file
- The file is renamed
- Duplicate
- Make a link
- The archive is made
- It extracts into a folder
- Many files are renamed
- And put back by undo
- A checksum is worked out
- The preview shows Each option
- And a count for two
- And the folder for none
- Quick look opens
- By pattern
- Invert
- Each option opens
- Preferences has its switches
- Every switch goes both ways
- An action is added
- Your own action runs
- Copy and paste
- Cut and paste moves it
- Up one folder
- Back and forward
- A typed path opens
- Copy to the other pane
- Move to the other pane
- A folder goes to the sidebar
- And comes off again
- The terminal opens
- The trash lists it
- Emptying asks first
- Restore brings it back
- Starred lists a place
- Deleting for good asks first
- And saying no keeps the file
- Hidden files are switched on from the menu
- And the menu stays open
- And off again, still open
- Each option is chosen and the menu stays
- Each option switches and the menu stays
- Escape closes the menu
- A click elsewhere closes it
- Starring from the menu keeps it open and offers Unstar
- And back again
- The status bar says how it is sorted
- Escape leaves the sorting alone
- Enter saves it
- Moving to trash is told to the desktop
- Its Undo brings the file back
- An old Undo does nothing more
- A copy is told once
- A failure is told too
- And shown in the window as a failure
- Notifications can be turned off
- Reset search empties it
- Reset view gives a grid at 100%
- Reset sorting
- Reset sidebar shows every place
- Each option asks first
- Each option does it
- Copy to a folder
- A folder can't go inside itself
- Moving to where it is says so
- Undo takes the copy away
- A starred file offers unstar
- Then it offers star
- The menu has a row for each tag
- A tag it does not have is not ticked
- Ticking adds the tag
- Unticking takes it off
- The sidebar counts it
- Select all ticks every tag
- Delete says how many
- A name already taken is refused
- Each option: the tick follows
- Each option: and back
- The menu marks the view in use
- A place can be hidden
- And shown again
- Properties has no gap under the facts
- The palette shows what is off
- It says when nothing matches
- A file goes to the trash
- Undo brings it back
- A file made by another program shows at once
- And goes at once when it is removed
- The trash count follows a move to trash
- And the files leave the folder
- It follows what another program trashes
- The starred count follows a star
- And drops when the file goes by other means
- And comes back with it
- Starred lists it
- Starred drops a file removed elsewhere
- Restore waits for something to be picked
- Then it can be pressed
- The Restore button puts the file back
- And the count and the view follow
- Restore all empties the trash back into place
- With nothing left to restore
- The icon size row says which keys zoom
- Show in folder goes to the folder
- And selects the file
- The right one
- Several files are selected together
- Show folders opens the folder
- Properties can be asked for
- A disk image can be opened as a drive
- A broken image leaves the view where it was
- A folder is not a disk image
- An archive from another app is offered for extracting
- And is extracted beside itself
- Every filter fits in a small window
- The toolkit has nothing to complain about
- The format dialog opens for a drive that can be erased
- Nothing can be erased before its name is typed
- A wrong name keeps the button off
- A label that is too long is refused with a reason
- The right name and label turn it on
- The image is formatted with that label
- And the desktop is told
- Drive details name its file system
- The rename dialog opens
- A long label cannot be saved
- The drive has its new name
- And the desktop is told of the rename
- Closing the dialog erases nothing
- The toolkit stays quiet with drives

</details>

<!-- end generated -->

## What is not covered

- Real phones, servers and USB drives.
- Other desktops than a plain window manager. How it sits in GNOME is checked by
  hand.
- Opening files in other apps.

## Drives

Formatting has its own tests, because it needs administrator rights and UDisks:

```bash
sudo bash tools/test-drives.sh
```

It makes a disk image, formats that with every file system, then formats and
renames it again through the app's own dialogs, and deletes it. It never touches
a real drive. With `xorriso` installed it also opens two disk images as drives.
An ISO is only mounted if the system can read ISOs.

CI does not run it. The dialog part also needs `xvfb`, `openbox` and `xdotool`,
and is skipped without them.

The rules for which drives may be erased are part of the normal tests. They work
on descriptions of drives, so no drive is needed.

The `loop-devices` feature that lets the app format a disk image is for this
script only. A build with it calls itself a test build, and `build-deb.sh`
refuses to package it.

## How this page stays true

The list above is made from the tests themselves. If a test is added, removed or
renamed and this page is not updated, a test fails. To write it again:

```bash
UPDATE_TEST_LIST=1 cargo test the_test_list
```

Other tests compare the README with the app: every shortcut, every link and
picture, and the version.
