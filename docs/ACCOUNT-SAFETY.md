# Is my Battle.net account safe with OpenBattlenet?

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
  account could be suspended or closed for using it.** With them off, less of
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
others). If you have no keyring, they are in files only your user can read.
Signing out deletes them. More detail is in [PRIVACY.md](PRIVACY.md).

## How it talks to Battle.net

**With the services off**, OpenBattlenet talks to Blizzard's websites and
download servers only: the account site for your library, the shop, the pages
and pictures of games, and the servers that games are downloaded from.

**With the services on**, it also connects to Battle.net's login server and
speaks its protocol. Blizzard has not published that protocol for others to
use. That server has no entry for other clients, so OpenBattlenet signs in
there **through the official app's entry** (the program code `App`, on
Windows), while giving its own name and version, `openbattlenet`. It does not
hide what it is, and Blizzard can tell.

## What it never does

These are promises you can check in the source code:

- It **never reads or stores your password.**
- It **never connects to Battle.net's login server unless you turned the
  services on.**
- It **never sends your data to the developers** or to anyone but Blizzard and
  the services listed in [PRIVACY.md](PRIVACY.md). OpenBattlenet has no servers
  of its own.
- It **never hides its name.** Its own requests say `openbattlenet`. It
  contains none of Blizzard's keys or secrets. With the services on, it does
  use the official app's entry on the login server, as described above.
- It **never modifies a running game or automates play.** No cheats, no bots.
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
- **Blizzard can tell.** OpenBattlenet gives its own name, and there are other
  differences too.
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
