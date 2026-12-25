# Storage Manager

Shows what uses the storage, the memory, the processor, the network and the battery
of this Mac, and helps to clean up safely. Written in Rust, for one Mac with Apple
silicon.

## Install

It needs macOS 14 or newer on Apple silicon, [Rust](https://rustup.rs) 1.97 or newer,
and the command line tools of Xcode (`xcode-select --install`).

```sh
tools/bundle.sh                 # build, sign and install in ~/Applications
tools/bundle.sh --dmg FOLDER    # make a disk image instead, and install nothing
```

The first build takes some minutes, since it makes the programs as small as it can. The
script signs the installed app with the first certificate it finds, or with the one in
`SIGN_IDENTITY`. It puts the app together in a temporary folder, so only the installed
copy is left.

A disk image is signed without a certificate, and is attached to each
[release](https://github.com/QuantumWars/storage-manager-mac/releases). The app in it is
not notarized, so macOS blocks it the first time. To allow it, choose Open Anyway in
System Settings, under Privacy & Security.

Then turn on Full Disk Access for Storage Manager in System Settings, under Privacy &
Security. Without it the app can't measure the data of Mail, Messages and many other
apps, and shows that part as "Not readable".

To remove the app, disconnect AI assistants in its settings, quit it in the menu bar, and
delete it from `~/Applications`. Its history is in the folder
`~/Library/Application Support/Storage Manager`.

## What it does

| Page | Purpose |
|---|---|
| Overview | Splits the whole disk into named parts that add up to its size, as rings |
| Storage map | Shows folders inside folders as areas, in the color of what they hold. Click to open one, right-click for Finder and Trash |
| Clean up | Lists caches and build folders, with the space that each would really free |
| Redundant files | Finds exact duplicates, large old files and leftovers of removed apps |
| History | Shows what grew since an earlier scan, and every cleanup |
| Live | Shows everything below at a glance |
| Processor | Shows the load of each core, the graphics and the busiest apps |
| Memory | Shows memory pressure, swap, and each app with all of its helpers |
| Disk activity | Shows reads and writes, what each app wrote, and how worn the SSD is |
| Network | Shows the speed, the connection, and what each app sent and received |
| Battery | Shows health, power, what keeps the Mac awake, and Bluetooth devices |
| Sensors | Shows temperatures, fans and power. It reads them and controls nothing |
| Settings | Chooses the menu bar items, the alerts, AI assistants, and the start at login |

Charts show the last minutes, 24 hours, 7 days or 30 days. The longer ones fill up
while the menu bar program runs. It keeps figures for 30 days, and the use of each
app for 90 days.

### Menu bar

There can be up to eight items: disk space, processor, graphics, memory, network,
disk activity, battery and temperature. Disk space, processor, memory and network are
on at the start. On a Mac with a notch, too many items hide each other.

Alerts tell when space or memory runs out, an app keeps growing or drains the
battery, the Mac is so hot that it slows down, or the SSD wears out. Two more, for a
battery at 20% and at 80%, are off at the start.

### AI assistants

Claude Desktop, Claude Code and Codex can ask the app what uses this Mac, for example
"What grew on my disk this week?" or "What can I clean up?". It is off at the start. Turn
it on in Settings, under AI assistants, choose what they may see, and press Connect.

- **Nothing happens without your yes in the app, every time.** They can suggest a cleanup, a
  new scan, or apps to quit or restart. Each shows up on its page, and you confirm it there.
  Suggesting to quit apps has a switch of its own, which is off at the start.
- **Sizes only, at the start:** sizes by category, load, and the names of apps. If you
  choose so, they also see names of files and folders, but never what is in Mail,
  Messages, photo libraries, the data of other apps and other private places.
- **What an assistant reads goes to the company that runs it.**
- **Settings shows what they asked.** Switching them off works at once.

They talk to `storage-manager-mcp`, a small program without the app's Full Disk Access. It
locks itself in, and macOS then refuses it the network, other programs and all files
outside the app's own folder. [docs/mcp.md](docs/mcp.md) tells how that works, and what it
can't prevent.

### Commands

None of them changes anything. They see what the terminal may see.

```sh
cd ~/Applications/"Storage Manager.app"/Contents/Helpers
./storage-manager-cli scan [FOLDER] [--json]
./storage-manager-cli clean --dry-run
./storage-manager-cli live [--json]
```

## What it never does

- It deletes nothing before you confirm it.
- It touches only places on its list. Photos, Mail, Messages, keychains, SSH keys,
  iCloud Drive and system folders are refused, whatever you tick.
- It deletes only caches and build folders for good. All else goes to the Trash.
- It leaves a cache alone while its app runs.
- It keeps one copy of each duplicate.
- It never asks for the admin password and never "frees RAM".
- It sends nothing over the network. An AI assistant that you connect passes on what it
  reads here.

## What it costs

Measured on an M1 Max that was busy with other work, in percent of one of its ten cores:

| Program | Processor | Memory |
|---|---|---|
| Menu bar, with four items and new figures every 5 seconds | 0.4 to 1.8%, mostly about 0.6% | 19 MB at the start, 26 MB after some use |
| Window on Overview | 0 to 0.7%, once 2.5% | 92 MB at the start, 117 MB after some pages |
| Window on Live | about 1.5% | the same |

The window is a program of its own, so closing it gives all of its memory back.

## Code

| Crate | Purpose |
|---|---|
| `rules` | Decides if something may be deleted, moved to the Trash or neither |
| `scan` | Reads the disk and measures sizes, with clones and hard links in mind |
| `clean` | Lists what can go, checks each item again and removes it |
| `memory` | Reads pressure, swap and the memory of each app |
| `live` | Reads the processor, graphics, disk, network, battery and sensors |
| `store` | Keeps scans, cleanups, memory samples and live figures in SQLite |
| `shared` | Paths, settings, number formats, and what the window and `mcp` tell each other |
| `apart` | Starts other programs without this app's access to files |
| `app` | The window |
| `cli` | The commands |
| `mcp` | Answers AI assistants |
| `menu` | The menu bar items and the alerts |

`rules` has no dependencies and no `unsafe` code, so that
[Rattle](https://github.com/anthropics/rattle) can check it. Rattle runs only on
x86-64 Linux, so that check does not run on this Mac.

The history is in `~/Library/Application Support/Storage Manager`. The scripts put build
files in `~/Library/Caches/storage-manager-build`, which is safe to delete. For `cargo`
itself, set `CARGO_TARGET_DIR` to the same folder if the project is on an ExFAT drive.

```sh
cargo test --workspace
tools/icon.sh                         # draws assets/icon.icns again
cargo run -p storage-manager --features shoot -- --shoot FOLDER   # pictures of every page
storage-manager-menu --show FOLDER    # text and pictures of every menu bar item
cargo run --release -p live --example compare   # figures next to those of macOS
cargo run --release -p live --example cost      # processor time of each reading
```

The names of pages after `FOLDER` limit the pictures to those. The window that takes them
ignores the mouse and the keyboard, and never cleans or quits anything.

The research behind the design is in [docs/research.md](docs/research.md), and the plan
of the live monitor in [docs/monitor.md](docs/monitor.md). The monitor is inspired by
[Stats](https://github.com/exelban/stats).
