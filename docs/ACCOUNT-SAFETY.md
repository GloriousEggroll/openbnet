# Is my Battle.net account safe with OpenBattlenet?

## TLDR (Too Long, Didn't Read) important bits:

The way the official client uses Battle.net services is it sends an official
client ID and application name with its request to the login server along with
the associated account. The login server then grants a game launch token which
is used to launch the game. The social services work the same way to grant
access to social features. **The risk involved** is that our requests don't
include the official client's ID or version, so the login server can tell that
a different application is making the request for the account. Since it can see
us, it knows we are a 3rd party application. That being said, currently it has
no problem giving game launch tokens to 3rd party applications, given a valid
account with a valid game license is being used.

Last updated: December 19, 2026.

This explains, in plain terms, what OpenBattlenet does with your Battle.net
account, what it never does, and how safe your account really is. It is an
honest account, not a promise — please read [The honest part](#the-honest-part)
below.

OpenBattlenet is an independent, open-source program. It is **not made,
approved or endorsed by Blizzard Entertainment**.

## In short

- **Your password is never seen by OpenBattlenet.** You type it on Blizzard's
  own sign-in page, shown in a window. OpenBattlenet does not read what you type
  there.
- **Your sign-in is kept on your own computer**, in your desktop's keyring. It
  is never sent to the developers or to anyone but Blizzard.
- **The riskiest part is off until you turn it on.** Friends, chat, groups and
  automatic sign-in to games need a connection that Blizzard's license
  agreement does not allow. OpenBattlenet does not make that connection unless
  you choose it, after a warning.
- **It never cheats, never automates play, and never changes a running game.**
- **No part of it is approved by Blizzard.** With the services on, **your
  account could be suspended or banned for using it.** With them off, less of
  it reaches Blizzard, but it is still an unofficial program. See
  [The honest part](#the-honest-part).

## Two ways to use it

### Services off

OpenBattlenet asks you when it starts for the first time, before you sign in.
This is how it stays if you say no.

- OpenBattlenet signs you in on **Blizzard's website**, the way a web browser
  does, and reads your library from your account page.
- It shows the shop, game pages and news, and it downloads, updates and starts
  your games.
- It **never connects to Battle.net's login server** — the server the official
  app stays connected to.
- Games ask you to sign in **in the game**. The game's page tells you so.
- There are no friends, chat, groups or notifications. The friends panel says
  they are off and where to turn them on.

### Services on — your choice

You turn this on when OpenBattlenet asks at its first start, or later under
**Settings › App**, with "Connect to Battle.net's social and login services".
Either way it first shows you what it means and asks you to confirm. You may be asked to sign in again.

- OpenBattlenet connects to **Battle.net's login server**, the way the official
  app does.
- That turns on friends, chat, groups, notifications, your online status, and
  automatic sign-in to the games you start.
- This is the connection Blizzard's license agreement does not allow. This is
  where the risk to your account is highest.

You can turn it off again at any time. The connection ends at once.

| | Services off | Services on |
| --- | --- | --- |
| Library, shop, game pages, news | Yes | Yes |
| Install, update and start games | Yes | Yes |
| Signing in to a game | You sign in in the game | Automatic |
| Friends, chat, groups, notifications, your status | No | Yes |
| Connects to Battle.net's login server | **Never** | Yes |

## How signing in works

When you sign in, OpenBattlenet opens **Blizzard's real sign-in page** in a
window. You type your password there, into Blizzard's page — not into
OpenBattlenet. OpenBattlenet does not read, store or send your password.

Once Blizzard signs you in, OpenBattlenet keeps a **session** (the same kind of
"you are signed in" that a web browser keeps), so you don't have to sign in
every time.

With the services on, it also keeps a **login token**. That token is what the
login server accepts, and it is used to sign you in to the games you start.

Both are stored in your desktop's keyring (GNOME Keyring, KDE Wallet and
others). A keyring is required: without one, OpenBattlenet does not sign you
in, and never keeps these in a file. Signing out deletes them. More detail is in [PRIVACY.md](PRIVACY.md).

## How games are started, and what auto-login adds

**The short version:** with or without auto-login, the same unmodified game
program is started the same way, through umu and Proton. Auto-login leaves a
sign-in token where the game looks for one and adds one or two launch
arguments. Nothing is injected into the game, and no game file is changed to
sign you in.

This is about the games that have auto-login. The classic Diablo II and Lord of
Destruction do not; what setting them up does is [further
down](#your-cd-key-for-the-classic-diablo-ii-games).

### What is the same either way

- **Every game runs through [umu](https://github.com/Open-Wine-Components/umu-launcher)
  and Proton.** Proton is what lets Windows programs run on Linux, the same as
  in Steam. OpenBattlenet has no other way of starting a game.
- **The program is the game's own.** OpenBattlenet asks Blizzard's public
  configuration for the game which program to start, such as `WoW.exe`, and
  starts that file from the game's folder. It does not patch, wrap or replace
  it. (For StarCraft II and Heroes of the Storm, Blizzard names its own small
  starter program, which then starts the game.)
- **Your own launch options** are passed on, if you entered any in the game's
  settings.

### Launch arguments

- **With Battle.net's services off, the game gets only your own**, as if you
  had started its program yourself. The exceptions are games whose program is a
  starter for any game: Warcraft: Orcs & Humans, which runs in DOSBox, and some
  Call of Duty games. Theirs say which game to start, so they stay. Diablo III
  keeps its `-launch`.
- **With the services on, it also gets Blizzard's.** The same configuration
  lists them, and OpenBattlenet passes them on as they are, also where a game
  is not signed in automatically. Your own come after them.

### What auto-login adds

| | Services off | With auto-login |
| --- | --- | --- |
| Started through umu and Proton | Yes | Yes |
| Program that runs as the game | The game's own | The same one |
| Blizzard's arguments for the game | No | Yes |
| Added for World of Warcraft | Nothing | `-launcherlogin -uid <version>` |
| Added for other games | Nothing | `-uid <version>` |
| Program that umu starts first | The game | `openbnet-gamelogin.exe`, which starts the game |
| Sign-in token in the Proton prefix | No | Yes, until the game ends |
| You sign in | In the game | Not needed |

`<version>` is Blizzard's code for the version of the game, such as `wow`,
`wow_classic` or `fenris` (Diablo IV). It only says which version this is. The
official app adds these arguments too.

Some examples, with Blizzard's configuration as it was on December 19, 2026:

| Game | Services off | With auto-login |
| --- | --- | --- |
| World of Warcraft | `WoW.exe` | `WoW.exe -launcherlogin -uid wow` |
| Diablo IV | `Diablo IV.exe` | `Diablo IV.exe -nostreamline -sso -launch -uid fenris` |
| Hearthstone | `Hearthstone.exe` | `Hearthstone.exe -launch -uid hs_beta` |
| Overwatch | `Overwatch.exe` | `Overwatch.exe -uid prometheus` |

The token is **never** in the launch arguments, where other programs could see
it.

### Auto-login step by step

1. You press Play. OpenBattlenet asks Battle.net's login server for a token
   for this one start of this game.
2. It writes the token and the launch arguments to a file only your user can
   read, and has umu start `openbnet-gamelogin.exe`, a small program of ours
   whose source is in `crates/openbnet-gamelogin`.
3. That program reads the file and deletes it at once. It puts the token,
   encrypted, into the **Windows registry of the game's Proton prefix**, under
   `HKEY_CURRENT_USER\Software\Blizzard Entertainment\Battle.net\Launch
   Options`, with a few plain settings beside it: the region, the game account,
   the language and the time. This is where Blizzard's games look for the
   official app's sign-in. Under `BNA`, the official app's own entry there, it
   writes the public address of the login server of each region
   (`us.actual.battle.net` and so on), which games such as Hearthstone read
   and cannot start without. These stay.
4. It starts the game's own program as any program starts another, and waits.
   It does not touch the game while that runs.
5. When the game ends, it deletes the token.

If OpenBattlenet cannot get a token, it says so and does not start the game. If
the game does not accept the token, it shows its own sign-in screen. "Play
without signing in", in the menu beside Play, skips all of it and starts the
game directly.

### What is not done

- **No injection.** OpenBattlenet loads no library into the game and does not
  read or write its memory. To know whether a game still runs, it looks at
  Linux's list of processes and the program files they have open.
- **No changed programs.** It never edits a game's program. It downloads games
  from Blizzard's own servers and checks them against Blizzard's checksums.
- **No changed files for signing in.** The token goes into the Proton prefix,
  not into the game's folder.

### What does get written

- Installing, updating or removing a game writes the game's files, of course,
  and Blizzard's own record of what is installed (`.build.info`).
- Proton and umu bring their own versions of Windows' system files, and may
  apply fixes of their own for a game to the prefix. Those are theirs, not
  OpenBattlenet's.

This describes what OpenBattlenet does. It is not a promise about how Blizzard
sees it: the token comes over the connection that the license agreement does
not allow, see [The honest part](#the-honest-part).

## Your CD key for the classic Diablo II games

This has nothing to do with auto-login, which Diablo II (2000) and Lord of
Destruction do not have. It is about installing them, which needs a CD key.

Blizzard's own retail installer asks for your CD key and writes it, encrypted,
into the game's data files, where the game reads it. OpenBattlenet does the
same thing during setup. The one difference is that you do not have to look the
key up: OpenBattlenet reads it from your Battle.net account and fills it in for
you, so that you need not visit the account page and type it in yourself. If it
cannot be read from there, you are asked for it.

- The key goes **only into the game's own files**. OpenBattlenet does not keep
  it anywhere else, log it, show it or send it to anyone. The game itself sends
  it to Battle.net when you sign in there.
- As the installer does, setup also writes a player name ("Player") beside the
  key, and the game's folder and video settings into the Windows registry of its
  Proton prefix.
- The game's program, `Diablo II.exe`, is Blizzard's and is not changed. It
  starts through umu and Proton like every other game.

## Downloads

**Downloading and updating games is not tied to your account.** OpenBattlenet
asks Blizzard's public version service what the current build of a game is, and
then gets the files from Blizzard's public download servers, partly through
companies that deliver them for Blizzard, such as Akamai. Both answer anyone,
without signing in, and everyone gets the same files.

| What the download servers see | Sent? |
| --- | --- |
| Your BattleTag, account id, sign-in or any token | Never |
| Your internet address | Yes, as with every website |
| The name and version of the program (`openbattlenet`) | Yes |
| Which game, region and files are asked for | Yes |

- It works **the same with the services on or off**, and never uses Battle.net's
  login server.
- **Your internet address is the one you also sign in from.** Blizzard could
  connect the two in theory. We do not know whether it does.
- What is in your library is read from your account page. That is separate from
  downloading.
- The classic Diablo II games come from a server that asks for a cookie. It is
  the one in Blizzard's own public downloader, not yours. Your CD key is not
  sent with the download.
- **Automatic updates** and content that is downloaded before its release work
  the same way. Settings › Downloads says which games update by themselves and
  when, how fast, and whether OpenBattlenet looks for games on your computer
  when it starts. What it finds there is not sent to anyone.

Blizzard has not authorized downloading its games with another program either;
see [the honest part](#the-honest-part).

## How it talks to Battle.net

**With the services off**, OpenBattlenet talks to Blizzard's websites and
download servers only: the account site for your library, the shop, the pages
and pictures of games, and the servers that games are downloaded from.

**Your library, prices and what you own** can only be read while signed in, so
these requests are tied to your account, with the services on or off. They are
made by WebKit, the same browser engine that shows you the sign-in page. Blizzard
sees an ordinary WebKit browser that is signed in as you, and OpenBattlenet does
not add its name. It only reads. It asks for the data without the rest of the
page, when it starts, while you use it, and every few minutes to keep you signed
in, so Blizzard could still notice that it is not a person with a browser.
Without the sign-in window's program installed, OpenBattlenet asks by itself and
gives its own name.

**Pictures, news and pages about games** are the same for everyone and are asked
for through WebKit too, without your sign-in. Version checks, the list of games
and the games themselves are not what a browser loads: those OpenBattlenet asks
for itself, as `openbattlenet` and without your account.

**With the services on**, it also connects to Battle.net's login server and
speaks its protocol. Blizzard has not published that protocol for others to
use. That server has no entry for other clients, so OpenBattlenet signs in
there **through the official app's entry** (the program code `App`, on
Windows), while giving its own name and version, `openbattlenet`. On this
connection Blizzard can tell what it is.

## What it never does

These are promises you can check in the source code:

- It **never reads or stores your password.**
- It **never connects to Battle.net's login server unless you turned the
  services on.**
- It **never sends your data to the developers** or to anyone but Blizzard and
  the services listed in [PRIVACY.md](PRIVACY.md). OpenBattlenet has no servers
  of its own.
- It **never claims to be a browser it is not.** What it asks with WebKit says
  WebKit. What it asks by itself, such as downloads, says `openbattlenet`, and so
  does its connection to the login server, though it uses the official app's
  entry there, as described above.
- It **contains none of Blizzard's keys or secrets.**
- It **never modifies a running game or automates play.** No cheats, no bots,
  nothing injected. See [how games are
  started](#how-games-are-started-and-what-auto-login-adds).
- It **never bypasses Blizzard's security**, and Blizzard's software was never
  disassembled to build it (see [SOURCES.md](SOURCES.md)).

## The honest part

We will not tell you your account is safe, because we cannot know that.

- **The license agreement prohibits it.** [Blizzard's End User License
  Agreement](https://www.blizzard.com/en-us/legal/fba4d00f-c7e4-4883-b8b9-1b4500a402ea/blizzard-end-user-license-agreement)
  (last revised March 21, 2024), section 1.C.ix, prohibits "any connection
  using third-party programs or tools not expressly authorized by Blizzard".
  Section 1.C says Blizzard may suspend or revoke your license for breaking
  these rules. That could cost you access to your games.
- **With the services on, OpenBattlenet makes exactly that kind of
  connection**, to the server that runs friends, chat and game sign-in.
- **With the services off, it does not make that connection — but it is still
  an unofficial program.** It still signs in on Blizzard's website, reads your
  account pages, and downloads and starts games with its own installer.
  Blizzard has not authorized that either. Less of it reaches Blizzard, but we
  cannot promise there is no risk.
- **Blizzard can tell.** With the services on, OpenBattlenet gives its own name
  to the login server. Downloads give it too, from the same internet address. On
  the website it looks like an ordinary WebKit browser, but there are other
  differences, such as what it asks for and when.
- **We do not know how Blizzard treats this in practice.** We have no agreement
  with Blizzard and no data on whether accounts have been acted against. Not
  having heard of a case would not mean there is none.
- This is our reading, not legal advice.

A simple way to think about your safety:

| Part | Services off | Services on | Why |
| --- | --- | --- | --- |
| Your password | **Low** | **Low** | You type it on Blizzard's page; OpenBattlenet does not read or keep it |
| Your saved sign-in | **Low, if your computer is secure** | **Low, if your computer is secure** | Kept in your keyring. Anyone who can read it can use your account |
| Action for cheating or botting | **Low** | **Low** | It has no cheats or automation, but we cannot speak for Blizzard's detection |
| Action for using an unauthorized program | **Lower, not zero** | **Real, size unknown** | Off, nothing connects to the login server. On, it makes the connection the license agreement prohibits. Blizzard decides |

**If you cannot afford to lose your account, use the official Battle.net
client.**

## Voice chat and Vivox

Voice chat is off until you turn it on. This is what to know before you do.

- **Voice goes through another company.** The official app's voice chat runs on
  [Vivox](https://unity.com/products/vivox), a service owned by Unity. To talk
  with people on the official app, OpenBattlenet has to use Vivox too. Your
  voice, your internet address and the voice account that Blizzard gives you
  reach Vivox's servers.
- **You could be recognized as using a Linux client.** OpenBattlenet uses
  Vivox's own library for Linux. The official app runs on Windows and macOS and
  uses a different version of that library. The library may tell Vivox its
  version and the system it runs on, and Vivox may share that with Blizzard. We
  do not know what is sent, looked at or shared.
- **Blizzard has a second way to notice.** Blizzard's login server hands out the
  pass for each voice chat, on the same connection where OpenBattlenet already
  gives its own name.
- **We do not disguise it.** OpenBattlenet does not pretend to be the Windows
  app to Vivox.
- **It has its own switch.** Voice chat is turned on at the first start or under
  Settings, Voice Chat, and also needs the services to be on. Only then is the Vivox library
  downloaded, from Unity's server. It is not open source and is not part of
  OpenBattlenet. It is meant for games made with Unity, and we found nothing in
  Unity's terms that clearly allows other uses. Turning voice chat off deletes
  it.

Being recognized does not by itself mean that anything happens to your account.
But voice adds one more place where an unofficial client can be noticed. If that
worries you, leave voice off.

## Your controls

- **The services switch** (Settings › App) decides whether OpenBattlenet
  connects to Battle.net's login server at all. It is off until you turn it on,
  and "Reset to Defaults" turns it off again.
- **"Keep me logged in"** on the sign-in page decides whether OpenBattlenet
  keeps you signed in after you close it. Leave it off and it forgets you when
  it closes.
- **Signing out** deletes your session, login token, BattleTag and library from
  your computer at once.
- Everything OpenBattlenet keeps, and how to remove all of it, is listed in
  [PRIVACY.md](PRIVACY.md).

## Questions this leaves open

If you are unsure whether using a third-party client is right for you, the
safest choice is always Blizzard's official client. OpenBattlenet is openly
developed: its code, and documents like [SOURCES.md](SOURCES.md) and
[OFFICIAL-TOKEN-ONLY.md](OFFICIAL-TOKEN-ONLY.md), are there for you — or anyone
you trust — to read and judge for yourself.

## Tested games

How each game signs in with OpenBattlenet, as tested. A game's page shows the
same above Play.

**Auto-login: Required** (no offline mode allowed):

- Call of Duty: Modern Warfare 2 Campaign Remastered
- Call of Duty: Black Ops 4
- Call of Duty: Black Ops Cold War
- Crash Bandicoot N. Sane Trilogy
- Blizzard Arcade Collection
- Warcraft II: Remastered
- Warcraft: Remastered
- Warcraft Rumble
- Diablo IV
- Diablo II: Resurrected
- Diablo Immortal
- Hearthstone
- The Outer Worlds 2 (Xbox Game Pass)
- Doom: The Dark Ages (Xbox Game Pass)
- Sea of Thieves (Xbox Game Pass)
- Avowed (Xbox Game Pass)
- Tony Hawk's Pro Skater 3 + 4 (Xbox Game Pass)

Every game played through Xbox Game Pass needs auto-login, also when the
account owns it as well.

**Auto-login: Optional** (Battle.net's modern in-game login for multiplayer):

- World of Warcraft
- WoW: Forever
- World of Warcraft Classic (all versions)
- Warcraft III: Reforged
- StarCraft II
- StarCraft
- Overwatch
- Heroes of the Storm
- Diablo III

**Auto-login: Not used** (classic Battle.net's in-game login for
multiplayer):

- Diablo II
- Diablo II: Lord of Destruction
- Diablo
- Warcraft II: Battle.net Edition

**Auto-login: Not used** (single player):

- Warcraft: Orcs & Humans
- Diablo: Hellfire
- Cyberpunk 2077
- The Witcher 3: Wild Hunt

**Not compatible: Ricochet Anti-Cheat.** These cannot be installed:
Ricochet, Activision's anti-cheat, does not run on Linux.

- Call of Duty
- Call of Duty: Black Ops 6
- Call of Duty: Vanguard
- Call of Duty: Modern Warfare
- Call of Duty: Modern Warfare II
- Call of Duty: Modern Warfare III
