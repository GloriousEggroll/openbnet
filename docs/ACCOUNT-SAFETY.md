# Is my Battle.net account safe with OpenBattlenet?

Last updated: December 19, 2026.

This explains, in plain terms, what OpenBattlenet does with your Battle.net
account, what it never does, and how safe your account really is. It is an
honest account, not a promise — please read the [Honest part](#the-honest-part)
below.

OpenBattlenet is an independent, open-source program. It is **not made,
approved or endorsed by Blizzard Entertainment**.

## In short

- **Your password is never seen by OpenBattlenet.** You type it on Blizzard's
  own sign-in page, shown in a window. OpenBattlenet does not read what you type
  there.
- **Your sign-in is kept safely on your own computer**, in your desktop's
  keyring. It is never sent to the developers or to anyone but Blizzard.
- **It does what you would do in the official app**: sign in, chat, see
  friends, install and launch games.
- **It never cheats, never automates play, and never changes a running game.**
- **But Blizzard's license agreement does not allow it.** It prohibits
  connecting with third-party programs Blizzard has not authorized, and
  Blizzard has not authorized this one. **Your account could be suspended or
  closed for using it.** See [The honest part](#the-honest-part).

## How signing in works

When you sign in, OpenBattlenet opens **Blizzard's real sign-in page** in a
window. You type your password there, into Blizzard's page — not into
OpenBattlenet. OpenBattlenet does not read, store or send your password.

Once Blizzard signs you in, OpenBattlenet keeps two things so you don't have to
sign in every time:

- a **session** (the same kind of "you are signed in" that a web browser
  keeps), and
- a **login token** used to sign you in to the games you launch.

Both are stored in your desktop's keyring (GNOME Keyring, KDE Wallet and
others). If you have no keyring, they are in files only your user can read.
Signing out deletes them. More detail is in [PRIVACY.md](PRIVACY.md).

## How it talks to Battle.net

For chat, friends and signing in to games, OpenBattlenet connects to the same
Battle.net servers as the official app and speaks their protocol. Blizzard has
not published that protocol for others to use.

Blizzard's login server has no entry for other clients. So OpenBattlenet signs
in there **through the official app's entry** (the program code `App`, on
Windows), while giving its own name and version, `openbattlenet`. It does not
hide what it is, and Blizzard can tell.

## What it never does

These are promises you can check in the source code:

- It **never reads or stores your password.**
- It **never sends your data to the developers** or to anyone but Blizzard and
  the services listed in [PRIVACY.md](PRIVACY.md). OpenBattlenet has no servers
  of its own.
- It **never hides its name.** Its own requests say `openbattlenet`. It
  contains none of Blizzard's keys or secrets. It does use the official app's
  entry on the login server, as described above.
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
- **Blizzard can tell.** OpenBattlenet gives its own name, and there are other
  differences too.
- **We do not know how Blizzard treats this in practice.** We have no agreement
  with Blizzard and no data on whether accounts have been acted against. Not
  having heard of a case would not mean there is none.
- This is our reading, not legal advice.

A simple way to think about your safety:

| Part | Risk | Why |
| --- | --- | --- |
| Your password | **Low** | You type it on Blizzard's page; OpenBattlenet does not read or keep it |
| Your saved sign-in | **Low, if your computer is secure** | Kept in your keyring. Anyone who can read it can use your account |
| Action for cheating or botting | **Low** | It has no cheats or automation, but we cannot speak for Blizzard's detection |
| Action for using an unauthorized client | **Real, size unknown** | The license agreement prohibits it, and Blizzard decides |

**If you cannot afford to lose your account, use the official Battle.net
client.**

## Your controls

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
