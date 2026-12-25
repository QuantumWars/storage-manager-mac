# AI assistants (MCP)

Lets Claude Desktop, Claude Code and Codex ask Storage Manager what uses this Mac, switched on
in Settings. Planned and built on 25 December 2026.

How sure each fact is: **tested** on this Mac (macOS 27.3.1), **read** in the code or in the
linked source, or **not tested**.

## The design in short

1. **The assistant never gets Full Disk Access.** It talks to a small separate program,
   `storage-manager-mcp`, that only reads what the app has already saved.
2. **That program locks itself in** before it answers anything: no network, no starting of other
   programs, no files outside the app's own folder.
3. **Nothing happens without a yes in the app, every time.** An assistant can suggest a cleanup,
   a scan, or apps to quit. The person confirms each in the window. There is no automatic mode, not
   even for safe caches. `rules` and `clean` check each item again, as today.
4. **No port, no password, no background service.** The client starts the program and talks to it
   over stdin and stdout.
5. **Off at the start.** The person chooses how much an assistant may see.

```mermaid
flowchart LR
  subgraph clients[AI clients]
    CD[Claude Desktop]
    CC[Claude Code]
    CX[Codex CLI and desktop]
  end
  subgraph locked[Locked in, no Full Disk Access]
    MCP[storage-manager-mcp]
  end
  subgraph folder[App folder]
    DATA[(history, last scan, last plan, settings)]
    AI[(ai: requests and log)]
  end
  subgraph app[Storage Manager, has Full Disk Access]
    WIN[Window]
    CLEAN[clean + rules, scan, quit]
  end
  CD & CC & CX -- stdio --> MCP
  DATA -- read only --> MCP
  MCP -- request --> AI
  AI -- untrusted hint --> WIN
  WIN -- scans, saves --> DATA
  WIN -- the person confirms --> CLEAN
```

## Why not simply add an `mcp` command to the app

macOS gives file access to the *responsible* program, which is not always the one that runs:

| Started from | Whose access the server gets | Source |
|---|---|---|
| Claude Desktop | Its own. A helper cuts the tie to Claude, so Claude's access does not pass on | [report](https://github.com/anthropics/claude-code/issues/64685), [report](https://github.com/hald/things-mcp/issues/62) |
| Claude Code or Codex in a terminal | That of the terminal, often with Full Disk Access | [Homebrew](https://github.com/Homebrew/brew/pull/24272) |

An `mcp` command inside the app's own program would therefore run with the app's Full Disk
Access under Claude Desktop, steered by whatever text the assistant has read. A separate program
with its own identity avoids that. The lock covers the terminal case, where access is inherited.

These are user reports and a pull request. Apple does not document the mechanism. *Tested* here:
a program that the usual way can list an external drive can't when it is started with the tie
cut. *Not tested:* the start by Claude Desktop, which is not installed on this Mac.

## What the lock allows

| | |
|---|---|
| Read | The app's folder in Application Support, and the time zones |
| Write | Only `ai/` in that folder |
| Network, other programs, the rest of the home, other disks | Refused |

The program sets the lock itself, with everything refused that is not on the list. Then it tries
the home, another file, a write, the network, a port and another program. If macOS does not refuse
each of them, it stops. *Tested*, also with links and renames, and under Claude Code and Codex.

Apple calls this interface deprecated, but Homebrew relies on it. The supported App Sandbox would
move the program into a folder of its own, away from the history.

## Tools

| Tool | Answers |
|---|---|
| `storage_overview` | Parts of the disk, free and purgeable space, age of the scan |
| `list_folder` | What is in a folder, by size, from the last scan. Only if names are shared |
| `what_grew` | Folders that changed between two scans |
| `mac_load` | Processor, memory, heat, battery and busiest apps, over 5 minutes to 30 days |
| `cleanup_candidates` | The list of the Clean up page, with what each frees and how it comes back |
| `cleanup_history` | What was cleaned, and when |
| `suggest_cleanup` | Hands chosen items from that list to the window |
| `suggest_quit` | Asks to quit or restart up to 10 apps. Has a switch of its own, off at the start |
| `suggest_scan` | Asks for a new scan, if the last one is older than 10 minutes |
| `suggestion_status` | For each of the three: waiting, declined, or done and what came of it |

**Never offered:** delete, Trash, read a file, scan any path, run a command, force an app to quit,
change a setting.

## The rule of confirmation

| Request | Where the person confirms it | What then happens |
|---|---|---|
| Cleanup | Clean up: "Clean these…", then the same question as for any cleanup | The app cleans, with all checks |
| Quit or restart | Memory: "Review…", then a list with a tick for each app | The app asks each one to quit, as its own Quit command does. It can still ask to save |
| Scan | Overview: "Scan now" | The scan runs, and changes nothing |

- **Requests never open a window by themselves.** They are a card on their page. Otherwise a
  question could appear under the pointer just before a click.
- **A yes in the chat does not count.** Clients ask before they call a tool, as the specification
  [advises](https://modelcontextprotocol.io/specification/2026-07-28/server/tools), but a person can
  switch that off there, and a client could answer by itself. The app can't tell the difference.
- **A notification only opens the page.** It has no button that says yes.
- **Only apps that the window could quit anyway.** Parts of macOS and Storage Manager itself are
  left out, whatever the request names. Before it asks an app, it checks that the process is still
  the same program.
- A request for apps lapses after an hour, one for a scan after a day, a cleanup after a week.

Each answer has at most 50 rows. Claude Code moves results above 50,000 characters to a file
([source](https://code.claude.com/docs/en/mcp)).

## What an assistant may see

What a tool answers goes to the company behind the assistant. Settings has to say so.

| Level | Shares |
|---|---|
| Off (at the start) | Nothing. Every tool says it is switched off |
| Sizes only | Sizes by category, load, names of apps |
| Also file names | Also paths and names of folders and large files |

- "Let them suggest a cleanup or a scan" and "Let them suggest to quit apps" are switches of their
  own. The second one is off at the start.
- Mail, Messages, Photos, keychains, password managers and all else on the `PROTECTED` list show
  up only as a total, at every level. So do the data of each sandboxed app, the Trash, and the
  homes of other people.
- What is private is decided by the names on the disk, and not by the spelling of the question:
  the disk takes `library/mail` for `Library/Mail`.
- With sizes only, a build folder is "node_modules of a project". The ids of items hold a secret
  key, so nobody can find a path by trying out names.
- The level is read again at each call, so switching off works at once.

## Threats, and what stops them

| Threat | Answer |
|---|---|
| Text in a web page or file tells the assistant to delete things or quit apps | No tool can. The most it can do is ask, and the person sees what for |
| A file name carries an instruction ("ignore all previous…") | Names are sent as data fields, without control or hidden Unicode characters, and cut to length. Those characters are a [known trick](https://arxiv.org/pdf/2607.05744) |
| A forged suggestion from another program | It is treated as untrusted. The window takes only ids from its own fresh list and names of apps that are open, and shows who asked. The notification has only the app's own words, at most once in 2 minutes for each kind |
| Another tool of the assistant sends the folder names away | Can't be prevented here. The level limits what there is to send |
| A web page reaches the server through the browser | There is no port. The specification [recommends stdio](https://modelcontextprotocol.io/docs/2026-07-28/tutorials/security/security_best_practices) for this reason |
| A flaw in the server or in a library | The lock: no network, no other files, no programs |
| Flooding | 60 calls a minute, and one request of each kind. The specification [requires](https://modelcontextprotocol.io/specification/2026-07-28/server/tools) a limit |
| Nobody knows what was asked | A log of time, client, tool, level and folder, shown in Settings. If it can't be written, there is no answer |

**What this can't do.** Claude Code and Codex can run commands as the person. They can read the
app's files or change its settings without this server, as any program of the person can. The
levels prevent sharing too much by accident. They don't hold back a hostile program.

## Three gaps that this closed in the app

*Read* in the code, not tried out. They mattered before, and more so with assistants next to the
app.

1. **The commands shared the program that has Full Disk Access.** `scan FOLDER` takes any path. A
   program that started the app in the right way could list names and sizes in protected folders,
   though not contents. `--shoot` wrote pictures of the pages to any folder.
   *Now* the commands are a program of their own, `storage-manager-cli`, and `--shoot` is only in
   builds for development.
2. **Cleaning ran `npm`, `pnpm`, `uv` and `brew` with the app's access.** `run_tool` finds them in
   folders that any program can write to, such as `~/.local/bin`. A swapped `uv` would have got
   Full Disk Access. *Now* the crate `apart` cuts the tie when it starts them, as Homebrew does.
   The call is private to macOS. If it is missing, the folder is deleted directly.
3. **Saved scans had no protection of their own** (mode 644, *tested*), and hold names from
   protected folders. Other users of the Mac could still not read them, since macOS closes the
   Library folder around them. *Now* files have 600 and the folder 700, so that no longer matters.
   Programs of the same person can still read them.

## Settings

The card "AI assistants" has a switch, the level, two switches for what they may suggest, a row for each
client with Connect or Disconnect and when it last asked, and the last questions.

Connect first shows what it will do, then does it:

| Client | How | Covers |
|---|---|---|
| Claude Code | `claude mcp add --transport stdio --scope user storage-manager -- PROGRAM --client claude-code` | All projects |
| Codex | `codex mcp add storage-manager -- PROGRAM --client codex` | CLI, ChatGPT desktop app and IDE, which [share one file](https://developers.openai.com/codex/mcp) |
| Claude Desktop | Adds an entry to `claude_desktop_config.json`, and keeps a copy of the old file | Claude Desktop, after a restart |

- `claude` and `codex` also lie in folders that any program can write to, so Connect starts them
  without the app's access, as in gap 2. If that fails, it offers the command to copy.
- Afterwards it reads the settings of the client again, and says "connected" only if the entry is
  there.
- The name after `--client` is a label for the log and proves nothing.
- A settings file of Claude Desktop that is not proper JSON is left alone.
- *Tested* with the real `claude` and `codex` and settings of their own, and with made-up files for
  Claude Desktop. *Not tested* with Claude Desktop itself.

The plan had a `.mcpb` file for Claude Desktop. The documentation shows only programs inside such a
file, and it could not be tried here. The settings file is documented, and works like the others.

## Built with

- A new crate, `mcp`, on [`rmcp`](https://crates.io/crates/rmcp) 3.17, the official library. It
  knows the protocol of 28 July 2026, which dropped the opening handshake, and the older ones
  that clients may still use.
- Without its default features, since one brings in `chrono`, which is
  [no longer maintained](https://github.com/rustsec/advisory-db/blob/main/crates/chrono/RUSTSEC-2026-0543.md).
- The window saves its cleanup list as `last-plan.json`, so the server measures nothing itself.
- `store` opens the history read only, also when no other program has it open.

## Try it without your own files

```sh
SM_HOME=FOLDER cargo test -p storage-manager-mcp try_by_hand -- --ignored --nocapture
```

This leaves a made-up home in FOLDER and prints its path. Start `storage-manager-mcp` with that path
as its `HOME`, for example through `claude --mcp-config`.

## Left out, and why

- **Anything without a click,** even for safe caches: the assistant acts on text that others wrote.
- **Running commands:** the app has Full Disk Access, so a command from outside would have it too.
- **Forcing an app to quit:** it could lose work that is not saved.
- **A web address (HTTP):** needs a port and a password, and Claude on the web or phone would need
  this Mac to be reachable from outside.
- **A background service with Full Disk Access** that takes requests: it is the target that this
  design avoids. If assistants ever need fresh scans by themselves, it would be XPC with a check of
  the caller's signature, which [Apple prefers](https://developer.apple.com/forums/thread/850777)
  over sockets.
- **Duplicates:** finding them reads the contents of files.
