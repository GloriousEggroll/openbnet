# What openbnet is based on

This document says where openbnet's knowledge of Battle.net comes from, what
openbnet contains and shows, and what was deliberately not done. It is a
record, not legal advice. State of 25 December 2026.

## In short

- openbnet is written from scratch in Rust. It contains **no Blizzard code,
  artwork, logos, fonts, keys or credentials**.
- Its knowledge comes from public documentation, public servers, public web
  pages, and from watching an ordinarily installed official client and its
  games.
- The official programs were **not** disassembled, decompiled, debugged or
  modified, their network traffic was not intercepted, and no encryption or
  copy protection was bypassed.
- **One thing goes beyond documentation and watching:** the readable text
  inside some official program files was searched. See
  [Searching the official files](#searching-the-official-files).

## What openbnet contains and shows

openbnet does not include any Blizzard or Battle.net artwork, logos or other
copyrighted assets. Settings → About says the same inside the program:

| What you see | Where it comes from |
|---|---|
| Game artwork, logos and news | Downloaded from Blizzard's servers while openbnet runs |
| Account avatars of friends and of the account | Downloaded from Blizzard's public avatar CDN while openbnet runs; without one, a figure drawn for openbnet |
| Home, Shop, events and patch notes | Blizzard's own web pages, shown inside openbnet |
| openbnet's logo and interface icons | Drawn for openbnet |
| Pictures of the two layouts at the first start | Drawn by openbnet itself, with made-up scenery |

Downloaded pictures are kept in a cache on the user's computer. They are not
in this repository or in a release. Games that openbnet installs are likewise
downloaded from Blizzard's servers, to the user's computer.

Battle.net and all game names, artwork and logos belong to Blizzard
Entertainment and their other respective owners. openbnet is not affiliated
with or endorsed by them.

## Where the knowledge comes from

| Part of openbnet | Source | Kind |
|---|---|---|
| Versions, download servers, product settings | Blizzard's public version service and download servers | Public servers |
| Download formats (TACT, BLTE) | wowdev.wiki and the cascette documentation, checked against real downloads | Public documentation |
| Installers of Diablo II and Lord of Destruction | Blizzard's public download page and the downloaders it gives out: the BitTorrent description and cookie attached to them are read as data, and their code is neither run nor taken apart. What goes where in the game's folder: the installer's own file list | Public servers, own files |
| Archives of those games (MPQ) | The public description "The MoPaQ File Format", checked against the games' own archives | Public documentation, own files |
| How those games keep their CD key | The open-source project D2Vita (GPL-3.0), <https://github.com/Franckrst/D2Vita>, which describes the scheme and gives an example made by the game; written anew here | Open-source project |
| Game storage (CASC) | The same, checked read-only against installed games | Public documentation, own files |
| Game catalog, artwork, news, What's New | Blizzard's public catalog and content service | Public servers |
| Notices about maintenance and outages | Blizzard's public breaking-news service; address from the official client's logs and the catalog | Public servers |
| Home and game pages, Shop, patch notes | Blizzard's web pages; addresses from the official client's logs | Web pages, own log files |
| Pages of games one does not own | Blizzard's shop; which page from the catalog, its address from the official client's logs | Web pages |
| Age ratings | The shop's public page of the game | Web pages |
| Xbox Game Pass's logo in "Included with Xbox Game Pass" | Battle.net's own icon, `https://baseui.akamaized.net/icons/xbox-gamepass-logo.svg`, fetched at run time and kept in the cache; until it is there, the words. Not in the repository | Public servers |
| Updates the official client has not finished | The `.product.db` record and the indexes it leaves in a game's folder, and its logs | Own files, own log files |
| The `.product.db` record openbnet leaves in a game's folder, so that the official client can take the game over | Records the official client wrote; that error 2800 comes from a missing one, from the notes of the open-source project Lightforge (facts only, no code), <https://github.com/LightforgeProject/lightforge>; installation names from the public catalog | Own files, open-source project, public servers |
| Sign-in | Blizzard's own sign-in page, shown in a window | Web pages |
| Recognising the device at checkpoints (the `BDP.global` id) | The script `device-proof` that Blizzard's public sign-in page loads, and what the login server did with openbnet's own sign-ins; see [Web pages](#web-pages) | Web pages, public servers |
| Library of owned games, prices | The requests the account and shop sites make themselves | Web pages |
| Signing a game in | What the official client leaves for a game when it starts one | Watching the client |
| One sign-in for the client and the games | Blizzard's login server. The messages as published by the open-source projects TrinityCore and Experimental-BGS-Emulator (names and numbers only, no code); its address and the order of steps from the official client's logs; the address that opens the account site from a text search | Public projects, own log files, text search |
| Signing in newer games (Warcraft II: Remastered) | The second login service of Blizzard's login server. Its name, its request and its fields are read from the message descriptions that the official client and the game carry; no program code is taken apart | Text search |
| Pages of the account menu (Redeem Code, My Gifts) | Blizzard's public redirection service (Nydus); the paths from a text search of the official client, where they lead from asking the service | Public servers, text search |
| Change BattleTag | The shop's page, which the account site's public list of its links (`/api/location/url`) names | Public servers |
| Modify Install and deleting a game | The public product configs: `install_packages` (optional parts and their texts) and `uninstall` (what to delete); the tags `HighRes`, `hires` and `lowres` of the public manifests | Public servers |
| Account Settings, signed in, in the browser | Blizzard's account site; the address that signs a browser in is the one openbnet already uses for its own pages | Web pages |
| Account avatars | Which avatar an account chose: a number in its status from Blizzard's login server (field 13 of the account's fields, seen on the live server; see `presence::key::AVATAR`). "Select an Avatar" sets the account's own the same way, in its own status, as a number of the same kind as the server was seen to hold: friends read it from there. Which avatars there are, by game and with their names, is the manifest's. Which picture each number is: Blizzard's public manifest `https://blzprofile.akamaized.net/static/avatar/account/manifest.json`, read at run time; the pictures from `https://blzprofile.akamaized.net/static/avatar/hashed/<hash>.jpg`, kept in the cache by hash. No picture is in the repository | Public servers |
| Look and behaviour | Screenshots and recordings of the official client | Watching the client |
| How to install and update | The formats above; OpenBlizz for which approach it takes | Public documentation, public project |
| Voice chat: who is in it, joining, calls to a friend | Protocol buffer descriptions and log files of the official client; the published definitions of TrinityCore for the whisper, club and notification services (names and numbers only); a recording of the official client | Text search, own log files, public project, watching the client |
| Voice chat: the sound | Vivox's own library for Linux, downloaded from Unity's public package server when the user switches voice chat on, and its public documentation and header files. Neither is in the repository | Public documentation, separate program |
| Sounds of voice chat | The official client's own files where it is installed on the user's computer, read at run time; else tones made by openbnet. None of Blizzard's are in the repository | Own files |
| Running games | umu-launcher and Proton | Open-source projects |

## Details

### Public projects

- **OpenBlizz** (Apache-2.0) was read for scope, approach and behaviour. No
  code was copied or translated.
- **umu-launcher** (GPL-3.0) is included unmodified, with its licence.
- **iced_winit** (MIT) is included with two small changes, described in
  `vendor/README.md`.
- Other libraries are ordinary Rust dependencies, listed in `Cargo.lock`.

### Game storage

The documentation leaves parts of the storage format open. They were settled
by comparing with files of installed games, which were only read:

- Index files that openbnet rebuilds are byte for byte the same as those of
  the installed games that were compared.
- Each stored object has two checksums. The method of the second was already
  known, most likely from public open-source projects such as CascLib. Its
  constants were worked out from the installed files, and then checked on
  6,000 objects without a mismatch.

### Watching the official client

- Its **log files** were read for the names and addresses of the services it
  uses.
- Its updater's log was read too. It records how the client asks for an
  update.
- While it started a game, the **launch arguments and the names and sizes of
  registry values** were recorded, with the values hidden.
- Its folders and the small record files in game folders were looked at.

### Web pages

Blizzard's pages and the scripts they load were read, to learn which requests
they make and how they decide what to show. These interfaces are public in
the sense that every browser receives them. Blizzard does not document them
for other programs and may change them at any time.

The sign-in pages' script `device-proof` makes a SHA-256 checksum of a random
id, which it keeps in the page's local storage as `BDP.global`, and of the
screen's size and pixel ratio, the time zone, the languages and the number of
touch points. A checkpoint page sends that checksum. What the login server does
with it was seen only from outside, with openbnet's own sign-ins: with the same
id, four checkpoints in a row after one sign-in passed without the password;
with another id, the next one asked for it, and the login was not accepted
afterwards. That the server remembers the checksum of the first checkpoint is
concluded from this. openbnet therefore keeps one random id of its own per
sign-in. It copies none from the official client.

The screen is part of the checksum. With the same id, a checkpoint on a
monitor of another resolution asked for the password too; another scaling
should do the same, but was not tried. openbnet leaves it at that: the page
is told the screen it is really on.

### Searching the official files

This is the least clear-cut part. The list was put together from the record of
the commands used during development:

| What was searched | What for | What became of it |
|---|---|---|
| Readable text in `battle.net.dll`, and the client's cached data | Where What's New comes from | openbnet uses the address. It is public and answers without an account |
| Readable text in the updater, `Agent.exe` | Names of its local requests | Not used. The code written for it was deleted |
| Protocol buffer descriptions inside `battle.net.dll`, read as data | Names, field numbers and method numbers of the friends (v2), presence (v1, v2), whisper (v2), connection and notification services | openbnet's own encoders and decoders in `crates/openbnet-social` use the numbers. Nothing was disassembled |
| Protocol buffer descriptions inside `battle.net.dll`, read as data, and the published definitions of the protocol | Where the texts of friends' rich presences are: the resources service, its number and fields | `crates/openbnet-social/src/resources.rs` asks it where those files are, in the language openbnet is shown in: the request's third field is the language as four letters, `enUS` by its default in the description |
| The files of rich presence texts on Blizzard's download server, which are public and the same for everyone | Their form: XML with one numbered text each, as it is or after sixteen bytes beginning `ZpmC` and compressed with zlib; and that a file's name is its SHA-256 | `crates/openbnet/src/rich_presence.rs` reads them, and uses only a file that matches its name. Nothing of them ships with openbnet |
| The client's log files | Its order of loading friends, the presence field keys, that its bell keeps notifications in a local table, and that game accounts have fields past those the first presence service sends by itself (one numbered 28) | openbnet loads in the same order and keeps the bell's marks locally. `OPENBNET_PRESENCE_FIELDS` showed the shape of those further fields; of them openbnet uses the one with a game account's status in words |
| The published protocol definitions of TrinityCore's `bnetserver` | Numbers of the version 1 presence service, the club service and listener, and error codes | Names and numbers only; no code |
| Unicode's `emoji-test.txt` (Emoji 18.0, Unicode License v3) | The emoji of the chat window's picker, their names and groups | `crates/openbnet/data/emoji.tsv`, made from it by a script; the notice is in the file |
| Twemoji v17.0.3 by Twitter, Inc and contributors (CC-BY 4.0), github.com/jdecked/twemoji | The pictures emoji are drawn with | Packed unchanged in `crates/openbnet/data/twemoji.pack.gz`; licence in `crates/openbnet/data/TWEMOJI-LICENSE.txt` |
| Recordings of the official client by the user | How the "Chats and Groups" window looks and behaves; what it shows when the account signs in somewhere else | openbnet's chat window follows its layout and colours; it too goes offline and asks whether to reconnect, in words of its own |
| The system's counters of the official client's connection to the login server, on the user's computer | That it sends something small after 21 seconds without sending, and a request that is answered every 300 seconds | Times and byte counts only; nothing was read or decrypted. openbnet says that it is still there at the same interval. What the other request is is not known. It is not the one that says that a session is in use: the server has that disabled (3025) and disconnects a client that sends it, so openbnet does not |
| The login server, through openbnet's own connection, read only | What the fields of friends and presence mean, how long the connection lasts unanswered; that the second presence service answers a client with a session, that it refuses the first one's query by key, and that its field 22 of a game account is what the account does in finished words (as long as the line the official client showed for that friend, and six letters with one space for a launcher); and that a launcher of the official client says "In App" of itself and has three fields of its own, which openbnet's did not | Only counts, field numbers, kinds of value and lengths of texts were looked at. openbnet now says "In App" too. It does not set the launcher's three own fields: what they hold is not known |
| Readable text in `battle.net.dll` | How a login opens Blizzard's web pages | openbnet uses the address found, `/login/sso`, and its two parameters |
| The client's logs and cache | The address of the patch notes page | openbnet uses the address. The page is public |
| The icon inside the client's programs | For a temporary app icon | Removed. openbnet has a logo of its own |

Text was listed the way the `strings` command does. No program code was
analysed.

## What openbnet does on its own behalf

- Its own requests (versions, the catalog's files, downloads) say
  `openbattlenet/<version>`, the name it is registered under with Blizzard's
  developer site. It does not pretend to be the official client.
- What it asks the account site and the shop about the account, the pages it
  shows, and public pictures, news and page data go through WebKit and have WebKit's own user agent, with nothing
  added. `openbnet-webview --requests` makes those requests from an empty page
  of the site; `crates/openbnet-account/src/http.rs` and
  `crates/openbnet/src/web_transport.rs`, which lists the hosts, use it. Without that
  program openbnet asks by itself, under its own name: a browser's name is only
  on what a browser engine sent. The shop leaves out its top bar for names with
  "Battle.net" in them; a style rule hides it now.
- It connects to the login server only when the user has switched that on
  (Settings › App, "Connect to Battle.net's social and login services"),
  after being shown that Blizzard's license agreement does not allow programs
  of others to. It is off at first. While it is off, nothing connects there:
  signing in is on the account site alone, and games ask for the login
  themselves. `Account::use_services` in `crates/openbnet-account` is the one
  place that decides, and the tests beside it hold it to that.
- To the login server it also gives its own name and version. It does sign in
  there as the program `App`, which is the official client's entry, and gives
  Windows as the platform: there is no entry for other clients.
- It calls none of Blizzard's documented developer APIs, so it neither needs
  nor contains the client ID or secret of that registration. The secret must
  never be in the program or in the repository.
- What it downloads from Blizzard to show (catalog, pages, pictures, avatars)
  is not used for longer than 30 days after its download, as the developer
  API terms ask. Home, the library and game pages name Blizzard as the
  source. `PRIVACY.md` is the privacy policy, also under Settings → Privacy.
- The user types the password into Blizzard's own page. openbnet neither
  reads nor stores it.
- What proves the sign-in (the session and the tokens for games) is kept in
  the desktop's keyring, which is required: it is never kept in a file.
- Games that need a purchase still need it: openbnet does not change or skip
  any check of Blizzard's servers or games.

## Not settled

- Blizzard's End User License Agreement (last revised March 21, 2024),
  section 1.C.ix, prohibits "any connection using third-party programs or
  tools not expressly authorized by Blizzard". openbnet is not authorized.
  That is why the login server is the user's choice, and why
  `ACCOUNT-SAFETY.md` tells users what they risk.
- Whether using these interfaces agrees with Blizzard's terms of use has not
  been examined by anybody qualified. The same goes for the text searches.
  Both should be, before openbnet is published widely.
- Unity's terms: nothing was found that clearly permits using the Vivox
  library outside projects made with Unity. That is why openbnet does not ship
  it, loads it only in a program of its own, and names the terms before the
  user downloads it.
- openbnet has no agreement with Blizzard, so any part that relies on
  undocumented services can stop working.

## Keeping this true

- Use public documentation, public servers, or what can be seen while using
  the software. Add the source here with the change.
- Do not copy code from other projects whose licence does not allow it, and
  never from Blizzard's programs.
- Do not add Blizzard's artwork, logos, game files, keys or tokens
  to the repository. Tests use made-up data.
