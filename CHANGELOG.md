# Changelog

All notable changes to OpenBattlenet. Each release's section is also its
release notes on GitHub.

## 0.1.1 — 2026-12-28

### Fixes

- Web pages, the shop among them, load on Fedora and Arch systems where
  `/usr/sbin` is still a folder of its own. WebKit looked for its sandbox
  helpers there; it now uses `/usr/bin`, where their packages put them.
- Battle.net's checkpoints no longer ask for the password every time
  OpenBattlenet has been closed for a while. It keeps one device id for each
  sign-in, in the keyring, and deletes it at sign-out. Sign out and in once
  for it to take effect. A checkpoint can still ask once when the sign-in
  window opens on a monitor of another resolution or scaling. Thanks to
  @VikingOwl91 (#57).
- Shop pages no longer hang until "no answer within 30 s" when WebKit does
  not report the end of a page. Thanks to @VikingOwl91 (#58).

### Packaging

- The release checks the installed packages with their documentation, and
  that WebKit runs its sandbox helpers from `/usr/bin`.

## 0.1.0 — 2026-12-25

The first release. OpenBattlenet is early software: much of it has had little
testing against real accounts. Please report what doesn't work.

### Games

- Live build information for every game in the catalog, from Blizzard's
  public version service.
- Installing, updating, modifying and removing games without the official
  client, one at a time. The queue can be paused and survives a restart.
- Adopting installations made by the official client, and finding them with
  "Locate the game".
- Launching through umu and Proton, with the program and arguments of each
  build's product config. Each game has its own Wine prefix under
  `~/Games/openbattlenet`, plus its own launch options and Proton version.
- The latest release of GE-Proton by default, downloaded for the computer's
  processor and checked against its checksum when it isn't installed.
- World of Warcraft signed in on the game account you choose. Several game
  accounts can play at once, one per account across the non-test versions.
- Map editors for StarCraft II, Warcraft III: Reforged and both Warcraft II,
  as versions in the game's version menu.
- Each start of a game has its own Play and Stop. Another account's game
  and an editor go on when one is stopped.
- Diablo II and Lord of Destruction from their classic installers, with
  their CD keys.
- Games of Xbox Game Pass, with a line saying whether they come with it.

### Account and services

- Signing in with a Battle.net account in OpenBattlenet's own window. The
  session is kept in the system keyring.
- The library of owned games, Blizzard's home page, game pages with their
  artwork and news, the shop, and Blizzard's notices about outages.
- Battle.net's social and login services, off until switched on:
  - friends and their status, sorted by the game they play;
  - chat and groups;
  - the bell with friend requests;
  - avatars;
  - voice chat through Vivox;
  - signing games in.
- The login server's security checkpoints completed in OpenBattlenet's own
  window, held back while a game runs. The sign-in cookies are kept for them.

### Desktop

- OpenBattlenet's own layout, and one like the official client's.
- Translations into 13 other locales.
- The system tray, starting with the computer, desktop icons for games, and
  keys for muting and push to talk through the desktop's shortcuts portal.

### Packages

- Packages for Fedora 44 and 45, Ubuntu 26.04 and 26.10, and Arch Linux
  (x86_64). Each brings its own WPE WebKit for the shop's pages.
- A Nix flake: `nix run github:GloriousEggroll/openbnet/v0.1.0`.

### Known limitations

- A game can be played only once it is fully downloaded.
- Hearthstone can get stuck at its walkthrough of the game formats. See the
  README for the workaround.
- Products with a newer install manifest (`scor`) can't be installed yet.

### Thanks

- VikingOwl91: checkpoint handling, keeping the sign-in cookies, and sorting
  friends by game.
- Cory Frenette (cfrenette): the Nix flake.
- shiwng: trying every login-server address, IPv4 first.
- Shane Fagan (shanefagan): the CI, package checks and Debian copyright
  file that the release workflow follows.
