# ponticello

[![ci](https://github.com/unxmaal/ponticello/actions/workflows/ci.yml/badge.svg)](https://github.com/unxmaal/ponticello/actions/workflows/ci.yml)

Syncs Apple Music playlists from a Mac to an Innioasis Y2 music player over Wi-Fi, smart playlists included.

You start a sync on the player. It fetches the playlists you chose, downloads what is new and removes what has left them. The Mac's Music app decides what is in a smart playlist, so nested rules, "not played in the last week" and the rest work as they do on the Mac.

*Ponticello* is Italian for the bridge of a violin.

## What works

| | |
|---|---|
| Playlists and songs, Mac to player | works |
| What you played and skipped, player to Mac | is collected; writing it into Music is off by default and not yet tested on a real library |
| Star ratings, both ways | works on the Mac and in the player's emulator; writing into Music is off by default |
| Photo albums from the Photos app, Mac to player | works on the Mac and in the player's emulator |

This is young software. So far it has run with one Mac and one player. It reads your music files and never changes them. It changes nothing in Music unless you turn that on, and never anything in Photos.

## How it works

- **`ponticello-bridge`** runs on the Mac. It asks Music for the playlists you allow and serves them, with their files, over HTTPS. It speaks a small part of the [OpenSubsonic](https://opensubsonic.netlify.app) API and some methods of its own.
- **`ponticello-pull`** runs on the player and does the sync. If the connection or the power fails in the middle, the next sync repairs it. It removes only files that it put there and that nobody changed since.

The bridge makes its own certificate and key. Only a player with the pairing file gets in, and only to the playlists you named.

## What you need

- A Mac with the Music app and your songs as files. Songs that exist only in iCloud and copy-protected files are left out.
- [Rust](https://rustup.rs).
- A Y2 with [Y2Linux](https://github.com/unxmaal/Y2Linux) and a build of [Y2Reborn](https://github.com/unxmaal/Y2Reborn) that includes ponticello. The sync program can also run by itself.

## Set up the Mac

    cargo build --release -p ponticello-bridge
    mkdir -p ~/.local/bin && cp target/release/ponticello-bridge ~/.local/bin/

    ~/.local/bin/ponticello-bridge setup --playlist "My Playlist" --root "/Volumes/MUSIC/Music" \
        --listen 10.0.0.5:4747 --name 10.0.0.5 --name my-mac.local
    ~/.local/bin/ponticello-bridge doctor
    ~/.local/bin/ponticello-bridge serve

- `--root` is the folder that holds your music files. Nothing outside it is served, except pictures of the photo albums you name.
- `--listen` is the Mac's address in your network, and each `--name` is a name or address the player may use for it.
- `--playlist`, `--root` and `--name` can be given more than once.
- macOS asks once whether the bridge may control Music. Allow it.

To start it at every login:

    ~/.local/bin/ponticello-bridge agent > ~/Library/LaunchAgents/local.ponticello.bridge.plist
    launchctl bootstrap gui/$(id -u) ~/Library/LaunchAgents/local.ponticello.bridge.plist

Settings are in `~/Library/Application Support/ponticello/config.toml`. Restart the bridge after a change.

| Setting | Meaning |
|---|---|
| `playlists` | the persistent IDs of the allowed playlists |
| `launch_music` | open Music when a sync needs it (default: no) |
| `write_history` | write plays and skips into Music (default: no) |
| `write_stars` | write ratings into Music (default: no) |
| `photo_albums` | albums of Photos to sync; `ponticello-bridge albums` lists their IDs |

## Set up the player

`setup` also writes `pairing.json` in that folder. It holds the key: treat it like a password. Copy it to the player as `/data/ponticello/pairing.json`. In Y2Reborn, Sync Music is then under Settings, Library.

To build and run the player's side yourself (the build needs Docker):

    tools/build-y2.sh --bin ponticello-pull
    ponticello-pull --pairing pairing.json --root /path/to/card/Ponticello --state state.db

The first sync of a large library takes hours over Wi-Fi. `ponticello-pull` also runs on a Mac, so you can fill the card there and then move the card and `state.db` to the player.

## Development

    cargo test --workspace
    uv run --with pytest pytest -q tests

The songs, playlists and servers in the tests are made up. No test touches your Music library.

- `RUNBOOK.md`, part 2, is the contract between the two sides: methods, fields, file names.
- `PLAN.md` is the first design. Where they differ, `RUNBOOK.md` wins.
- The rest of `RUNBOOK.md`, with `tools/runbook.py`, is how the work was split into small tasks for coding agents, tests first. You do not need it to send a change: a pull request with a test is welcome.

## Licence

MIT, see `LICENSE`.
