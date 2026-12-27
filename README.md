# Ripple Island

An island at the top of the screen for [rustyfiles](https://github.com/gelenmedya/rustyfiles), as an add-on. It rests as a small pill (or a
thin line over maximised windows) and opens when you hover it. Up to 0.1.0 it was called Wyspa, Polish for island; its program, its id in the
add-on list and its folders keep that name.

![The Music tab](assets/music.png)

![The Files tab while a download runs](assets/files.png)

![Files dragged onto the island](assets/drop.png)

- **Looks like rustyfiles.** Its colours, accent, font, text size, language and HyperGlass, followed while it runs.
- **Music**: cover, controls, volume and synced lyrics, for any player that tells Windows what it plays. While a music player
  (Spotify, Apple Music, Rustify and the like; not a browser or a game) plays, the closed island comes out a little: how far the song is, its
  cover and title, the lyrics flowing along as they are sung, and bars that move to that player's sound (nothing of it is kept).
- **Out of the way**: take the open island by a free spot or its grip and push it up; a thin line stays, which you click or pull to get it back.
- **Files**: the drives, your pinned folders (they open in rustyfiles) the files opened last, and how far a running copy or a
  HyperDownload download is, also on the closed island. A short message says when one is done.
- **Drop files on it**: into a folder or onto a drive, copied or moved by Windows itself, or kept on the shelf.
- **Shelf, clipboard history, calendar, notes, weather and timer, screenshots and conversions, notifications, quick controls.**
- Off until you turn them on in its Settings: search, AI, to-dos, wallpapers, task manager, screen time.

It speaks English, Polish and eleven more languages.

## Using it

Hover the top edge of the screen. Right-click the island for Settings and Quit; starting it again opens Settings too. It starts with
Windows only if you turn that on.

`wyspa.exe --settings` opens Settings, `--quit` ends it, `--uninstall` ends it and takes its start entry back.

## What it keeps and what it sends

Settings and data are in `%APPDATA%\Wyspa`. The clipboard history is kept there, on this PC; copies a password manager marks as private
are encrypted for your Windows account.

It goes online only for: lyrics (title and artist, to [LRCLIB](https://lrclib.net)), the weather in the Widgets tab (the place you type,
to [Open-Meteo](https://open-meteo.com)), calendars you add by link, and, if you turn that tab on, wallpapers (Bing, Wallhaven, Lorem
Picsum). Search and AI only open pages in your browser.

It reads, and never writes, rustyfiles' `look.json`, its pinned folders and the journals of running copies, and Windows' list of the files
opened last. If HyperDownload runs, it asks it on this PC how far its downloads are; it never starts it.

## Building

Windows 11 and Rust (MSVC): `cargo build --release`, `cargo test`.

## Thanks

To [PixelPerch](https://github.com/Rover1218/PixelPerch) by Rover1218, whose island this began as, and to rustyfiles for the glass. See
[UPSTREAM.md](UPSTREAM.md). MIT licence.
