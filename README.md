# OpenBattlenet (openbnet)

An open-source game launcher for Battle.net titles on Linux, written in Rust.
It talks to the public content-delivery protocols directly and runs the
Windows builds through [umu-launcher](https://github.com/Open-Wine-Components/umu-launcher)
and Proton, without the official desktop app.

openbnet is an independent project. It is not affiliated with or endorsed by
Blizzard Entertainment; see [NOTICE](NOTICE).

## Status

Early. What works today:

- Live build information for every title in the catalog, from the public
  version service (no account needed).
- Adopting an existing installation: point openbnet at a game folder made by
  the official client (or any compatible installer) and it reads the
  installed product and version from `.build.info`.
- Launching through umu with the executable and arguments the build's own
  product config specifies. With Battle.net's services off, a game gets only the
  arguments you entered yourself. Each version of a game has its own umu id, such as
  `umu-fenris`, and its own Wine prefix,
  `~/Games/openbattlenet/<product>-<name>`, such as
  `~/Games/openbattlenet/fenris-diablo-iv`. Diablo II and Lord of Destruction
  share one, as they share a folder. A prefix that umu made for a game before,
  `~/Games/umu/<id>`, is moved there the first time the game starts.
  `WINEPREFIX=/some/folder %command%` in a game's launch options gives it
  another one.
  While something already runs in the prefix, such as the official client, the
  game is started with `PROTON_VERB=run`, as Proton would otherwise wait for
  that to end. Both must use the same Proton version then.
  A game counts as ended once none of its own programs run, even if others in
  the prefix still do.
- Resolving a build's content metadata (build config, encoding table, install
  manifest) with every object hash-verified.
- Showing which installed games have an update (checked every half hour).
- Installing and updating games without the official client and without umu,
  one at a time, with a queue that can be paused and survives a restart. This
  is new and has had little testing.
- Choosing the Proton version in the settings, under openbnet's icon. The
  region is the one of the account, except that Diablo II: Resurrected and its
  test realm can be played in another, from the menu next to Play.
- Signing in with a Battle.net account, in openbnet's own sign-in window.
- The library of owned games, read from the account: which catalog titles
  the account has, and which are free to play.
- Signing in to World of Warcraft when it starts, on the license you choose.
- Blizzard's home page, a library with search and collections, and a favorites bar.
- Game pages with the current artwork, banners and news, World of Warcraft's
  version tabs, and a choice between several World of Warcraft licenses.
- The shop and the anniversary page inside the window.
- Blizzard's notices about maintenance and outages, on the page of the game
  concerned, and its announcements under "What's New".

Sign-in and the library are new and have had little testing against real
accounts; see [Signing in](#signing-in) for how to report a problem.

Everything that uses Blizzard's login server is off until you switch it on:
friends, their status, chat, groups, the bell, the status friends see, and
signing games in. See [Battle.net's services](#battlenets-services).

The friends panel looks and folds like the official one, and its account
menu works: the status, copying the BattleTag, the account's pages and
logging out. Redeem Code and My Gifts open in the client, signed in as the
account, at the pages Blizzard's redirection service names for its region;
Change BattleTag opens the shop's BattleTag Change page, as in the official
client, and a new BattleTag shows once the page is left. Account Settings
opens in the browser, signed in with a token the login server makes for
that one use.

Pressing the account's picture opens "Select an Avatar", as in the
official client: Blizzard's avatars, filtered by game if you like, from its
public avatar list. The one you press goes into the status friends see, so
their clients show it. How the server takes it is still to be confirmed
on a real account; if friends do not see it, the lines starting with
`openbnet: the avatar` in the terminal say how it was sent.

Friends, their status and the bell come over the connection to Blizzard's
login server that the official client also keeps open while it runs
(`crates/openbnet-social`): the friends list with favorites, whether each
friend is online, away, busy or offline and what they play, and friend
requests under the bell with its red number of unread ones. A friend in a
game has the game's icon at the end of their row and, under their name,
what they do in it ("Character Select"), as in the official client. That
line comes finished from the second version of the server's presence
service, which the official client uses and which openbnet follows for
this alone. Where the server tells none, the older way stands in: the
friend's status names a text in the game's own list, which comes from
Blizzard's download server in the language openbnet is shown in; a text of
that list which the game fills with values is left out, and the game's name
shows. What was seen
or dismissed there is kept on this computer, as the official client keeps
it. openbnet opens a session with the client's own game account, as the
official client does, so friends see it online on the desktop, with the
status chosen in it, and says of that game account that it is "In App", as
the official client's says of itself. What the account does in a game, the
game tells friends by itself, through its own game account. When the account
signs in somewhere else, openbnet disconnects and asks whether to reconnect,
as the official client does: until the user goes online again, nothing signs
in to the login server by itself.

"Chats and Groups", and Start Chat on a friend's card, open the chat window
as in the official client: conversations with friends and the account's
groups with their channels, their messages by day, and a box to write in.

Voice chat works in group channels, in chats of several friends and with one
friend, through Vivox, the service the official client uses. It is off until
switched on in Settings › Voice Chat, which downloads Unity's own Vivox
library for Linux (about 13 MB). That library is not free software and is not
part of openbnet; see `docs/ACCOUNT-SAFETY.md` for what using it means. It has
been tried with the official client in all three.

The keys for muting and push to talk work while one of openbnet's windows has
the keyboard, and in games where the desktop offers the `GlobalShortcuts`
portal (KDE Plasma, GNOME from 48, Hyprland, Tessel). While in voice openbnet asks the desktop
for them; the desktop decides which keys they are, and Settings › Voice Chat
says which. Desktops know a program by its installed desktop file, see
"Desktop integration", with `openbattlenet` on `PATH`. Hyprland gives no keys by itself: bind one to the `global`
dispatcher with `openbattlenet:push-to-talk` or `openbattlenet:toggle-mute`.
This has been tested with the portal of the Tessel desktop, not yet on the
others.

Not there yet: GIFs and emoji, creating and joining groups, adding
friends, and answering friend requests. The first
version of the install manifest is the only one supported, so products
with a newer one (`scor`) cannot be installed. Games with encrypted plain files are untested.

## Known limitations

- **A game can be played only once it is fully downloaded.** The official
  client lets a game start once its most important files are there, the red
  part of its progress bar, and fetches the rest while it runs. A game started
  that early gets what is still missing through the official client's own
  background service, which is tied to its sign-in to Battle.net's login
  service. openbnet does not imitate that service, so it does not start a game
  before all of it is downloaded. A download the official client began, and
  marked playable, can still be played from openbnet
  ([#10](https://github.com/GloriousEggroll/openbnet/issues/10)).
- **Hearthstone can get stuck at its walkthrough of the game formats.** Start
  the game once without its shop: put this in "Additional command line
  arguments" in Hearthstone's Game Settings,

  ```
  WINEDLLOVERRIDES="commerce_http_client=" %command%
  ```

  click the arrow, finish the format walkthrough, and then remove the setting
  again. The shop does not work while it is there.
- **Battle.net can ask for the password again on another monitor.** Its
  sign-in page recognises a device by its screen too. When the window opens on
  a monitor of another resolution, and most likely after a change of scaling,
  you have to sign in once more. Start openbnet on the same monitor to avoid
  it.

## Packages

Each release on GitHub has packages for x86_64, built by
`.github/workflows/release.yml` when a tag `v<version>` is pushed:

| Distribution | Package |
|---|---|
| Fedora 44, 45 | `openbattlenet-<version>-1.fc<release>.x86_64.rpm` |
| Ubuntu 26.04, 26.10 | `openbattlenet_<version>-1~ubuntu<release>_amd64.deb` |
| Arch Linux | `openbattlenet-<version>-1-x86_64.pkg.tar.zst` |
| Other Linux (AppImage) | `openbattlenet-<version>-x86_64.AppImage` |

The AppImage does not bring WPE WebKit: the shop's pages open in the browser.
It uses the computer's python3, keyring, and GTK 4 and WebKitGTK 6.0 for the
sign-in window, or the browser fallback. Run it with
`--appimage-extract-and-run` where FUSE is not installed.

The shop's pages need WPE WebKit 2.54, which Fedora and Ubuntu do not ship:
every package brings its own, built for that release, in
`/usr/lib/openbattlenet/wpewebkit`, for `openbnet-webpane` alone.

The programs go to `/usr/bin` and `/usr/libexec/openbnet`. The packaging is
in `packaging/`; `packaging/wpewebkit/` builds the WPE WebKit release it names,
checked against its published checksum, with only what the shop's pages use.

On NixOS, and anywhere else with Nix, the flake in the repository is the
package: `nix run github:GloriousEggroll/openbnet` (or `…/openbnet/v<version>`
for a release). See "Building" for what it builds.

## Building

```sh
cargo build --release --workspace
./target/release/openbattlenet
```

This builds four programs: `openbattlenet`, the launcher, `openbnet-webview`, its
sign-in window, `openbnet-webpane`, which renders the shop's pages for the
launcher, and `openbnet-voice`, which runs the voice library. Keep them in the same directory.

A fifth, `openbnet-gamelogin.exe`, signs games in. It is a small Windows
program, because only one can write to the Windows registry of a game's prefix, and
has to be built separately:

```sh
cargo build --release -p openbnet-gamelogin --target x86_64-pc-windows-gnu
cp target/x86_64-pc-windows-gnu/release/openbnet-gamelogin.exe target/release/
```

On Fedora this needs `rust-std-static-x86_64-pc-windows-gnu`, `mingw64-gcc`
and `mingw64-winpthreads-static`. It belongs beside `openbattlenet`, or in
`../libexec/openbnet` relative to it. Without it games still start, and show
their own login screen.

Requirements:

- A Rust toolchain, 1.95 or newer, and a C compiler.
- For the sign-in window, the GTK 4 and WebKitGTK 6.0 development files:

  | Distribution | Packages |
  |---|---|
  | Fedora | `webkitgtk6.0-devel gtk4-devel` |
  | Debian, Ubuntu | `libwebkitgtk-6.0-dev libgtk-4-dev` |
  | Arch | `webkitgtk-6.0 gtk4` |

- For the shop's pages, WPE WebKit 2.54 or newer with its platform API,
  libsoup 3 and libxkbcommon. On Fedora:
  `wpewebkit-devel libsoup3-devel libxkbcommon-devel`.

The launcher itself is pure Rust and needs none of them. A plain
`cargo build --release` builds only the launcher; without the other two it
offers to sign in through your web browser and opens the shop there.

With Nix, `nix build` builds everything but the shop's pages, with
`openbnet-gamelogin.exe` and the desktop file, and `nix run` starts it.
Games are started with umu-launcher from nixpkgs. nixpkgs has no WPE WebKit,
so `nix build .#openbnet-full`, which also has the shop's pages, builds it
first, which takes hours. `nix develop` gives a shell with everything needed
to build by hand.

Useful while developing:

```sh
cargo test --workspace
cargo run -p openbnet-core --example versions      # live version of every product
cargo run -p openbnet-tact --example plan -- w3    # what an install of w3 would contain
cargo run -p openbnet-account --example account -- status   # also: sign-in, library, sign-out
```

## Signing in

openbnet starts the way the official client does, and the client only shows
while you are signed in. With a saved session, a small window says "Logging
in" while openbnet asks the site whether the session still works. If it does,
the client opens; if not, the sign-in window comes. Closing that without
signing in quits, and logging out brings it back. When the site cannot be
reached, openbnet offers to try again.

The site ends a session about half an hour after its last use, so openbnet
uses it every ten minutes while the client is open. If it ends all the same,
the client closes and the sign-in window comes back, though not before a
running game has ended.

The sign-in window shows the official Battle.net sign-in page in an embedded
WebKitGTK view. While the page is not one of
Battle.net's own, such as that of a company one can sign in with, the window
names its site at the top, since there is no address bar. openbnet does not
read or store what you type there. All it adds to the page is a style that
hides the scroll bars, and a small script that tells openbnet whether "Keep me
logged in" is ticked: it binds to the page's own "Keep me logged in" when the
page shows one, and only adds its own below the password when the page has
none. Once you are signed in, it reads the view's cookies. The view keeps
nothing on disk.

The same program, without a window, then asks the account site and the shop
what the account has: each time openbnet needs to know, it starts for a moment
and sends WebKit's own requests. Only where it is not installed does openbnet
ask by itself, as `openbattlenet/<version>`.

Without "Keep me logged in", openbnet asks you to sign in again the next time
it starts.

With Battle.net's services off, the account site's session lasts only as long
as the site keeps it, about half a day as seen so far, because nothing can
renew it. When it ends, the client stays open, also at the next start: the
library as it was last read, your games, downloads and the pages all work.
Only the library's refresh and the shop's prices for you wait until you choose
"Log In" in the Battle.net menu. With the services on, openbnet renews the
session from its stored login, and asks you to sign in only when the login
server no longer takes that either.

The credentials are the session's cookies, which are as good as a password
for the account site, and the tokens described under
[Signing in to games](#signing-in-to-games). The shop's own session is kept
with them, so that openbnet signs in to the shop again only when that one has
run out. They are kept in the desktop's keyring through the Secret Service, which GNOME Keyring, KDE's wallet,
Tessel's keyring and others provide. If the keyring is locked, openbnet asks
to unlock it when you do something that needs it, never in the background,
and never falls back to a file. A keyring is required: on a system without
one, signing in fails with a message saying so, and credentials that an older
openbnet kept in `session.json` or `game-tokens.json` are deleted, not used.
`~/.local/share/openbnet/account/`, readable only by you, holds your
BattleTag and account id, and
`library.json`, the games found on the account at the last refresh.

Logging out deletes all of them; an expired session does not. Logging out does not
end the session on Blizzard's side; that session expires by itself.

If the sign-in window is not installed or cannot start, openbnet offers to
sign in with your web browser instead: a Firefox- or Chromium-based browser
is started with a throw-away profile on the same page. This is a fallback
with known gaps: Flatpak and Snap browsers are not supported, Firefox is
driven through a port on localhost while its window is open, and Helium has
been seen to stall on the sign-in page.

Environment variables:

| Variable | Effect |
|---|---|
| `OPENBNET_WEBVIEW` | path of the `openbnet-webview` program to use |
| `OPENBNET_VOICE` | path of the `openbnet-voice` program to use |
| `OPENBNET_WEBPANE` | path of the `openbnet-webpane` program to use |
| `OPENBNET_GAMELOGIN` | path of the `openbnet-gamelogin.exe` program to use |
| `OPENBNET_BROWSER` | browser for the fallback, as a path or a name on `PATH` |
| `OPENBNET_ACCOUNT_DUMP` | a directory to write diagnostics to, see below |

When sign-in does not finish or the library looks wrong, run openbnet once
with `OPENBNET_ACCOUNT_DUMP=/some/empty/dir`. It then writes there:
`sign-in.txt` (which pages the window was on, without their query strings,
and what each session check said, with cookie names but never values),
`failures.txt` (parts of the account that could not be read) and the raw
answers of the account site. The raw answers hold personal data (BattleTag,
game accounts, purchase history): look through them and remove what you do
not want to share before attaching them to a report.

## Battle.net's services

Friends, chat, groups, the bell, the status friends see and signing games in
all go through Blizzard's login server (`us.actual.battle.net`, port 1119),
the one the official client keeps a connection to. Blizzard's license
agreement does not allow programs of others to connect to it (section 1.C.ix:
"any connection using third-party programs or tools not expressly authorized
by Blizzard"), and Blizzard has not authorized openbnet. So openbnet does not
use that server until you say so: Settings › App, "Connect to Battle.net's
social and login services", which first shows what that means and asks.

While it is off, which it is at first:

- nothing connects to the login server. Signing in is on Blizzard's account
  site alone, as in a web browser;
- the library, the shop, game pages, installing, updating and starting games
  work as before;
- games ask for the login themselves, and the game's page says so;
- the friends panel says that friends and chat are off, with a button to the
  setting;
- pages that openbnet opens in your browser are not signed in for you;
- a session the site has ended can only come back through the site's own
  long-lived cookie. Without that, the sign-in window comes back.

Switching it on may ask you to sign in again, because the login that server
takes comes from the client's sign-in page: the friends panel then has a
"Sign in again" button. When openbnet starts and that server no longer takes
the login, the sign-in page comes up before the client. Switching it off ends the connection at once; a login
kept from before stays in the keyring, unused, until you log out. "Reset to
Defaults" on that page switches it off too.

[docs/ACCOUNT-SAFETY.md](docs/ACCOUNT-SAFETY.md) says in plain words what an
account risks either way.

## Signing in to games

With [Battle.net's services](#battlenets-services) on, World of Warcraft
starts signed in, on the license chosen on its page, and so
do Diablo IV and Blizzard's other games, except the classic ones. Signing in to openbnet is enough. Blizzard's sign-in page
ends with a token for the client, and openbnet keeps it. For every launch
Blizzard's login server hands out another one for the game that works once,
over the connection that friends and chat use. Only without that connection
does openbnet sign in again for it, with the client's token. Pages opened
signed in and a new session of the account site get theirs the same way. The same token renews openbnet's own session when
the site has ended it.

The client's token is as good as a password. openbnet keeps it in the
desktop's keyring, never in a file. Logging out deletes it.
A game's token is passed to `openbnet-gamelogin.exe` in a file only you can
read, which that program deletes. It puts the token, encrypted, into the
Windows registry of the game's prefix, where the game looks for it, starts the game,
and removes the token again when the game ends.

Where the login server (`us.actual.battle.net`, port 1119) cannot be reached,
openbnet signs in to the account site alone, and Play asks for a sign-in
later. With Battle.net's services off it is not asked at all, and the game
shows its own login screen. `~/.local/share/openbnet/logs/sign-in.log` has the steps of the last
sign-in, without anything secret. `session.log` next to it has a line for each time
the site refused the session: what was asked and the HTTP status.

"Play without signing in", in the menu beside Play, leaves it to the game's
own login screen. What exactly signing in adds to a game's start, with the
launch arguments, is in [docs/ACCOUNT-SAFETY.md](docs/ACCOUNT-SAFETY.md); the
client shows it under Settings → Safety.

## The first start

Before anybody signs in, openbnet asks three things, in a window of its own:
whether to use Battle.net's services, whether to use voice chat, and which
layout to show. The first two come with what they may mean for the account,
and need a tick that this was understood; neither is chosen beforehand.
Closing the window ends openbnet, and it asks again at the next start. Who used
openbnet before it asked is asked once too, with what is on already chosen.
Everything can be changed in the settings.

The pictures of the layouts (`crates/openbnet/assets/layout-*.webp`) are drawn
by openbnet with scenery of its own, see `previews` in
`src/view/snapshot_tests.rs`.

## Two looks

Settings → App → LAYOUT chooses how the client looks, at once:

- **Use OpenBattlenet layout**, which it has unless you choose otherwise: the
  pages and the favorites in a bar down the left side, a game's art in a band
  across its page with Play in a bar under it, in deep blue with the bright
  blue of its icon.
- **Use official layout**, after the official client: tabs and favorites
  across the top, a game's controls at the bottom left, in grey navy and a
  darker blue.

The button at the bottom of the left bar folds it to its icons, as the one under
the friends does with them.

Settings → App → INTERFACE SIZE makes everything larger than the desktop's
scale gives it, from 100 % to 250 %, in both looks and in all of openbnet's
windows, the shop's pages included. Use it where the desktop is at 100 % on a
large screen. The windows keep their size in the client's own units, so they
grow with it.

The friends list is at the right in both, and the chats window is arranged
alike. `src/look.rs` has the choice and the
colours: those of the second are written down, and the first has the same ones
tinted like the icon, with some of its own.

## Languages

Settings → App → APP LANGUAGE offers the official client's 15 languages, for
the client itself and for the publisher's news, shop and pages. The client's
own words are in English in the code (`t!`, `tn!`, `mark!` in `src/tr.rs`) and
in the other languages in `crates/openbnet/lang/<code>.json`, under the English
text. They are OpenBattlenet's own translations, made by machine and not yet
read by native speakers: corrections are welcome. A text with a number has one
entry for each of the language's plural forms. `cargo test` fails if a language
lacks a text, has one that is no longer used, or lost a `{name}`.

`OPENBNET_SNAPSHOT_LANGUAGE=deDE` with `OPENBNET_SNAPSHOT_DIR` draws the
snapshots in another language, to see whether everything fits.

## Proton and launch options

"PROTON VERSION (GLOBAL)" under Settings → Game Settings is what games run
with. Each installed game has a section there (also "Game Settings" under the
gear next to Play), with its text and spoken language, its folder, and:

- **PROTON OVERRIDE** picks another version for this game. If that version is
  uninstalled, the global one is used.
- **Additional command line arguments** work as Steam's launch options. `%command%` (or `%COMMAND%`) stands for
  the game. Before it, `NAME=value` is an environment variable and anything
  else a program to start the game with; what comes after are arguments for
  the game. Without `%command%`, everything is an argument.

```
PROTON_LOG=1 mangohud %command% -option
```

Quotation marks keep words with spaces together. Unlike in Steam, no shell
reads the line, so `~` and `$HOME` are not replaced.

## Diablo II and Lord of Destruction

Diablo II is a game of its own here, beside Diablo II: Resurrected, which the
official client does not offer. Its page is made from the shop's public page of
the game, with its art and features, and from that of Lord of Destruction once
the expansion is installed. They can only be installed if your
account has a CD key for them: Resurrected alone is not enough. Install
downloads the game in one of its nine languages (German, English US and EU,
Spanish, French, Italian, Korean, Polish, Traditional Chinese) and then does
what Blizzard's installer would do, without starting it. The CD key is read
from your account at that moment; if that fails, you are asked for it. It is
written only
into the game's own files, encrypted as the game expects it. Whether it is
valid only shows when you sign in to Battle.net in the game.

Lord of Destruction is a part of Diablo II, like the DLC of other games: if
the account has a key for it, it is ticked in the install dialog, and Modify
Install adds it later. Both installers are then one download of Diablo II,
with the room that both need, after which Diablo II is installed and then Lord
of Destruction, into the same folder and in the same language. The download is
deleted once the games are installed.

They have no updates here and no sign-in: `Diablo II.exe` starts as it is.
Before the first start, the game's folder is written to the Windows registry of its
Wine prefix, as Blizzard's installer does. A copy that you already have can be added with "Locate the game".

The Battle.net releases of Diablo and Warcraft II find their login server in the
Windows registry. openbnet writes there what Blizzard's product configuration says,
before the first start and whenever it is missing. Warcraft II: Battle.net Edition
has accounts of its own, so you log in inside the game.

## Finding your way

- **Home** shows the publisher's current offers and news. The copy from last
  time shows at once and is refreshed behind it.
- **Games** lists what you own or have located, what is installed, your
  favorites, and everything in the catalog. "Last Played" counts launches
  from openbnet only. Your own games are sorted by it at first, all others in
  Blizzard's order ("Featured"). From "All Games" on there is also "Not Owned",
  which puts the games you do not have first.
- **Install** on a game's page asks for the folder and the language. The
  folder is `~/Games/Battle.net/<game>` unless you change it, there or for all
  games in Settings → Downloads. A folder
  picked with "Change…" gets one for the game inside it. The **Download
  Manager** at the top right shows what is installed, updated and waiting.
  The arrow on a waiting game moves it up in the queue. At the top it starts at
  once, and the game that was loading waits and goes on after it.
  Closing the client pauses everything. Updates that openbnet started by itself
  go on the next time, the others when you say so, or when you close a game if
  downloads pause while you play. What you paused yourself stays paused. An update
  that the official client has paused shows as paused here too, and either
  client can go on with what the other has begun. Close the one before you
  open the other. Games installed here can be added there too, with
  "Locate this game". A game
  cannot be played while its files change, and is not updated while it runs.
  Cancelling an install (the gear beside the button) leaves its files for you
  to delete.
  Games you do not have show their page in the shop instead of the news.
  A click on a game asks the shop whether you have it now.
  After a visit to the shop, openbnet looks at your account again, and once
  more a minute or two later, so that what you bought shows.
- **Settings → Downloads** has the choices of the official client's page:
  - The default install folder, and **Scan for Games**, which looks for games in
    your home folder, in Wine, Lutris, Bottles and Steam prefixes and on other
    drives. It does so at each start too, unless you turn that off.
  - Icons on the desktop and in the application menu for games you install. They
    run `openbattlenet --play <product>`. The official client can make them for
    all users, which needs an administrator here and is left out.
  - Automatic updates: never, for games played in the last 30 days (from
    openbnet), those with the content that Blizzard offers ahead of a release,
    or a choice for each game. **This is on at first**, as in the official
    client. Content ahead of its release is only downloaded. The game stays
    playable, and the update on release day finds its files there.
  - Whether downloads pause while you play, speed limits, and the hours in which
    automatic updates may run.
- **Modify Install** in the gear beside Play, and in Settings → Game Settings,
  changes an installed game's languages and optional parts, as the official
  client does. Which parts there are is the publisher's list: today the
  high-resolution assets of Diablo IV and the high-resolution textures of World
  of Warcraft Classic. The dialog says how much is downloaded or freed. What is
  no longer wanted is deleted, and its space goes back to the disk, unless
  other versions of the game are in the same folder. Install offers the same
  parts.
- **Remove Game…** in the same places takes a game off the list of installed
  games. Its files stay unless you tick "Also delete the game's files". Then
  openbnet deletes what the publisher's own list for uninstalling names, inside
  the game's folder only. What else is there, such as replays, stays. Its own
  Wine prefix is deleted too, unless something runs in it or another game on
  the list has it; one set with `WINEPREFIX` stays. For World of Warcraft the list
  has its settings (`WTF`). Versions that share a folder leave each other alone;
  Diablo II and Lord of Destruction are deleted together.
- **Favorites** are in the bar at the left, or in the official layout the icons
  below the tabs. The bar starts out with your
  games and is yours from then on: "+" adds one, a right click removes one,
  and they can be dragged into another order.
- **Home**, **Shop** and **Battle.net Anniversary** are web pages. They show inside the
  window, signed in if openbnet is, and stay on Blizzard's sites: other links
  open in your browser. The view stores nothing on disk and is closed at
  log-out and after five minutes out of sight, because it takes several
  hundred megabytes. On a scaled display they are drawn at two thirds of the
  size, as in the official client. Without `openbnet-webpane`, or without a GPU,
  the home page is a simpler one of openbnet's own, and the others open in your
  browser.
- The home page is the version for everyone: the official client gives it a
  token of the account, which openbnet does not have, and shows other slides
  and recommendations. For mature content openbnet asks for your age once.
- The arrows beside the tabs go back and forward in a web page, and
  otherwise step through the installed games.

Tabs of events, like the anniversary's, are there for a time. The publisher's
catalog says from when until when, and openbnet follows it. It does not say
what such a tab is called or leads to: for a game, openbnet takes the game's
name and its page in the shop; other events have to be added to
`crates/openbnet/src/events.rs`, and openbnet says so on standard error when it
meets one it does not know.

## Game pages

A game's page has, as far as the publisher offers them, a banner, featured
cards, rows of videos, recommendations of the shop and the latest news, with
"Load More" for older articles. The recommendations have the account's own
prices and show what it has in its library already, which openbnet asks the
shop for with the saved session. In the same way it learns whether the account
has Diablo IV's "Lord of Hatred", which comes with a logo and art of its own.
It also learns there whether an upgrade is to be had, for the green
button above the page. "Patch Notes" shows Blizzard's page with them in a small
window. Everything else is the version of these pages
that is the same for everyone, so the official client, which picks some cards
for the account, can show a slightly different choice.

Icons, logos, backgrounds, banners and news on the game pages are not part of
openbnet. They are fetched from Blizzard's public servers while the launcher
runs, without any account data, and cached in `~/.cache/openbnet/content/`.
Links into the shop open on its tab, all others in your web browser.

World of Warcraft's versions share one list across three tabs; picking a
version goes to the tab it belongs to. If your account has several World of
Warcraft licenses, the one you pick is remembered for each version and passed
to the game.

Games that only the publisher's catalog knows, such as Call of Duty, have a
page as well and can be located and started like the others. Whether a game
runs under Proton, with its anti-cheat for example, is another matter.

## Desktop integration

openbnet draws its own title bar. Errors and other messages arrive as desktop
notifications, or inside the window when there is no notification service.

openbnet gives the desktop its window icon, on Wayland through
`xdg-toplevel-icon`. Desktops without that protocol take the icon from the
entry in the application menu. For that entry, install the files in
[`crates/openbnet/assets`](crates/openbnet/assets), with `openbattlenet` on `PATH`:

```sh
install -Dm644 crates/openbnet/assets/openbattlenet.desktop -t ~/.local/share/applications
install -Dm644 crates/openbnet/assets/openbattlenet.svg -t ~/.local/share/icons/hicolor/scalable/apps
```

The entries openbnet writes itself, to start with the desktop and for the
icons of games, name the program by its own path. Where that path changes with
every update, as in Nix's store, a package can give another, such as
`openbattlenet`, with `OPENBNET_PROGRAM` at build time.

## umu-launcher

Games are started with `umu-run`:

1. If `/usr/bin/umu-run` exists, it is used. A package can name another path
   with `OPENBNET_UMU_RUN` at build time.
2. Otherwise openbnet uses the umu-launcher zipapp that is embedded in its own
   binary, unpacking it to `~/.local/share/openbnet/umu/<version>/umu-run` on
   first use. The zipapp needs only `python3`.

The bundled zipapp is pinned by version and SHA-256 under
[`crates/openbnet-runner/vendor/umu`](crates/openbnet-runner/vendor/umu) and
is updated with `scripts/update-umu.sh <version>`.

By default games run with the latest release of GE-Proton. At each start,
unless a Proton is chosen for all games, openbnet looks the release up on
GitHub. If it isn't installed, openbnet downloads the build for this
computer's processor, such as `GE-Proton11-19-x86_64`, checks it against the
release's SHA-512 checksum and unpacks it with `tar` among Steam's Protons
(`~/.local/share/Steam/compatibilitytools.d`), or umu's where there is no
Steam. Until the release is known, or when it can't be downloaded, the
newest installed GE-Proton is used. A game started with no Proton at all
downloads it first, and says so if that fails. The settings offer every
installed Proton.

## Layout

| Crate | Contents |
|---|---|
| `crates/openbnet-core` | version service client, product configs, catalog, detection of existing installations |
| `crates/openbnet-tact` | content layer: build/CDN configs, BLTE, encoding table, install and download manifests, game storage |
| `crates/openbnet-install` | installing and updating games |
| `crates/openbnet-runner` | umu resolution (system or bundled) and launching |
| `crates/openbnet-weblogin` | starting the sign-in window (or a browser) and reading back its pages and cookies |
| `crates/openbnet-webview` | the sign-in window itself: one page in a GTK 4 / WebKitGTK view |
| `crates/openbnet-pane` | the launcher's side of web pages inside its window |
| `crates/openbnet-webpane` | the program that renders them off screen, with WPE WebKit |
| `crates/openbnet-voice` | the program that runs the Vivox voice library, and its download |
| `crates/openbnet-gamelogin` | the Windows program that signs a game in and starts it |
| `crates/openbnet-account` | the session, signing in and out, and the owned-games library |
| `crates/openbnet-content` | the publisher's catalog, home page, artwork and news, and their cache |
| `crates/openbnet` | the GUI |

## How this code is written

openbnet is implemented from public format documentation
([wowdev.wiki](https://wowdev.wiki/TACT)) and from observing the public
endpoints and, for the library, the account site's own pages. Other clients may be consulted for *what* they do,
but their source is not copied or translated. No Blizzard software, game
data, artwork, logos or fonts are checked into this repository, and tests use
synthetic fixtures only.

[docs/SOURCES.md](docs/SOURCES.md) lists where the knowledge of Battle.net comes from.

## License

GPL-3.0-or-later; see [COPYING](COPYING). The bundled umu-launcher zipapp is
GPL-3.0 and is listed with its own notices in [NOTICE](NOTICE). The sign-in
window links to the system's GTK 4 and WebKitGTK (LGPL), which are not
bundled. Several Rust
dependencies are Apache-2.0-only, which is compatible with GPL version 3 but
not with version 2, so the project cannot be relicensed as GPL-2.0-only.

Emoji are drawn with [Twemoji](https://github.com/jdecked/twemoji), © Twitter,
Inc and other contributors, under CC-BY 4.0; the list of emoji comes from
Unicode's `emoji-test.txt`, under the Unicode License v3.
