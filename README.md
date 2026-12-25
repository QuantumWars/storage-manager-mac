# Storage Manager

Shows what uses the storage and the memory of this Mac, and helps to clean up
safely. Written in Rust, for one Mac with Apple silicon.

## Install

```sh
tools/bundle.sh
```

This builds the app, signs it with your certificate and puts it in
`~/Applications`. Then turn on Full Disk Access for Storage Manager in System
Settings, under Privacy & Security. Without it the app can't measure the data of
Mail, Messages and many other apps, and shows that part as "Not readable".

## What it does

| Page | Purpose |
|---|---|
| Overview | Splits the whole disk into named parts that add up to its size |
| Storage map | Shows folders as areas. Click to open one, right-click for Finder and Trash |
| Clean up | Lists caches and build folders, with the space that each would really free |
| Redundant files | Finds exact duplicates, large old files and leftovers of removed apps |
| Memory | Shows memory pressure, swap, and each app with all of its helpers |
| History | Shows what grew since an earlier scan, and every cleanup |

The menu bar item shows the free space, the memory pressure and the largest apps.
It warns when space or memory runs out, or when an app keeps growing.

There are two commands as well. Neither changes anything.

```sh
storage-manager scan [FOLDER] [--json]
storage-manager clean --dry-run
```

## What it never does

- It deletes nothing before you confirm it.
- It touches only places on its list. Photos, Mail, Messages, keychains, SSH keys,
  iCloud Drive and system folders are refused, whatever you tick.
- It deletes only caches and build folders for good. All else goes to the Trash.
- It leaves a cache alone while its app runs.
- It keeps one copy of each duplicate.
- It never asks for the admin password and never "frees RAM".

## Code

| Crate | Purpose |
|---|---|
| `rules` | Decides if something may be deleted, moved to the Trash or neither |
| `scan` | Reads the disk and measures sizes, with clones and hard links in mind |
| `clean` | Lists what can go, checks each item again and removes it |
| `memory` | Reads pressure, swap and the memory of each app |
| `store` | Keeps scans, cleanups and memory samples in SQLite |
| `shared` | Paths and number formats |
| `app` | The window and the commands |
| `menu` | The menu bar item |

`rules` has no dependencies and no `unsafe` code, so that
[Rattle](https://github.com/anthropics/rattle) can check it. Rattle runs only on
x86-64 Linux, so that check does not run on this Mac.

The history is in `~/Library/Application Support/Storage Manager`, and build files
are in `~/Library/Caches/storage-manager-build`.

```sh
cargo test --workspace
storage-manager --shoot FOLDER   # pictures of every page
```

The research behind the design is in [docs/research.md](docs/research.md).
