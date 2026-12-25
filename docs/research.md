# Research: storage and memory on a Mac

Written 25 December 2026, before the first line of code. Figures marked
"measured" come from the Mac that this app is for (M1 Max, 32 GB, 494 GB disk,
macOS 27.3.1).

## How storage works

- **One pool, several volumes.** macOS, your data, swap and recovery share one
  APFS container. Free space belongs to the container and not to a volume.
- **Clones.** Copying a file on APFS can share its blocks. Finder shows the full
  size for each copy, so sizes add up to more than the disk uses
  ([source](https://eclecticlight.co/2026/09/05/when-the-finders-size-on-disk-is-misleading/)).
  `ATTR_CMNEXT_PRIVATESIZE` gives the bytes that a deletion frees at once.
- **Snapshots.** Time Machine keeps local snapshots, normally for 24 hours. A
  deleted file frees nothing while a snapshot still holds it
  ([source](https://eclecticlight.co/2026/08/24/arent-snapshots-purgeable/)).
- **Purgeable space.** The `deleted` service removes registered caches when space
  runs short. It can report zero for half an hour after files were deleted, and
  then a copy fails though Finder promises room
  ([source](https://eclecticlight.co/2026/08/27/why-can-purging-snapshots-fail/),
  [source](https://eclecticlight.co/2026/09/02/caches-and-purging-in-macos-tahoe/)).
- **Sparse files.** Virtual disks such as Docker's look far larger than they are.

## How memory works

- **Used memory is not a problem.** macOS fills free memory with file caches and
  drops them when an app needs room. Pressure is what counts.
- **Order of defence:** drop caches, compress, then swap to the disk.
- **Footprint is the honest figure.** It is what Activity Monitor calls Memory.
  The resident size that `ps` prints counts shared pages for every process.
- **Memory cleaners do not help.** Forcing a purge throws away caches that have to
  be read again. Closing the document, tab or app that grew does help
  ([source](https://eclecticlight.co/2026/06/19/what-can-you-do-when-an-app-uses-too-much-memory/),
  [source](https://eclecticlight.co/2024/07/06/do-we-still-need-to-manage-memory-in-macos/)).

## What people complain about

| Complaint | Where |
|---|---|
| "System Data" of 150 to 800 GB with no explanation | Apple Community threads, for example [700 GB after an upgrade](https://discussions.apple.com/thread/256239409) |
| A cleaner ran and System Data stayed at 220 GB, because developer and AI tool caches were missed | [Hacker News](https://news.ycombinator.com/item?id=46989335) |
| 250 GB in the Podcasts app's cache while the app showed no downloads | [Hacker News](https://news.ycombinator.com/item?id=47237939) |
| Deleted files, but no space came back | [Apple Community](https://discussions.apple.com/thread/8555587) |
| WindowServer grows to several GB over long uptimes | [MacRumors](https://forums.macrumors.com/threads/macos-tahoe-windowserver-memory-pressure-over-long-uptimes-anyone-else-seeing-this.2476977/) |
| Cleaners cost a subscription, or may delete the wrong thing | [comparison of cleaners](https://macfolio.com/blog/free-cleanmymac-alternatives-for-mac) |

Limits: Reddit blocks the search tool that was used, so no Reddit thread was read.
The Apple Community and MacRumors threads were read only as search summaries.

## Rattle

[Rattle](https://github.com/anthropics/rattle) was published on 17 December 2026 as
a research preview. Its README says it "only supports x86-64 Linux", so it cannot
build a Mac app or call macOS. It does read ordinary `.rs` files. `crates/rules`
therefore stays plain Rust with no dependencies, so that Rattle can check the same
files on a Linux machine.
