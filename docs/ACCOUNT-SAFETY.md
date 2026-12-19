# Is my Battle.net account safe with OpenBattlenet?

Last updated: December 18, 2026.

This explains, in plain terms, what OpenBattlenet does with your Battle.net
account, what it never does, and how safe your account really is. It is an
honest account, not a promise — please read the [Honest part](#the-honest-part)
below.

OpenBattlenet is an independent, open-source program. It is **not made,
approved or endorsed by Blizzard Entertainment**.

## In short

- **Your password is never seen by OpenBattlenet.** You type it on Blizzard's
  own sign-in page, shown in a window. OpenBattlenet cannot read what you type
  there.
- **Your sign-in is kept safely on your own computer**, in your desktop's
  keyring. It is never sent to the developers or to anyone but Blizzard.
- **It behaves like an ordinary, honest client.** It does the same things you
  would do in the official app — sign in, chat, see friends, launch games you
  own — and nothing more.
- **It never cheats, never automates play, and never changes your games.** It
  is these things that actually get accounts banned, and OpenBattlenet does
  none of them.
- **But it is an unofficial client, and that is not risk-free.** Blizzard
  supports only its own app. Using any third-party client is your choice, and
  we cannot promise Blizzard will never object. See
  [The honest part](#the-honest-part).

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

For chat, friends, your library and launching games, OpenBattlenet speaks
Blizzard's real Battle.net protocol — the same language the official app
speaks. It aims to send only **well-formed, ordinary requests, at human
speed**: the same actions you would take yourself in the official client.

It does **not** flood the servers, send malformed or impossible requests, or do
anything automatically that a person wouldn't. Behaving like a normal client is
the best protection there is, and it is what OpenBattlenet is built to do.

## What it never does

These are promises you can check in the source code:

- It **never reads or stores your password.**
- It **never sends your data to the developers** or to anyone but Blizzard and
  the services listed in [PRIVACY.md](PRIVACY.md). OpenBattlenet has no servers
  of its own.
- It **never pretends to be the official client.** It does not use Blizzard's
  secret keys or the official app's built-in identity to disguise itself. (This
  is why some account-tailored content shows its general version instead — see
  [OFFICIAL-TOKEN-ONLY.md](OFFICIAL-TOKEN-ONLY.md).)
- It **never modifies, injects into, or automates your games.** No cheats, no
  bots, no boosting.
- It **never bypasses Blizzard's security**, and Blizzard's software was never
  disassembled to build it (see [SOURCES.md](SOURCES.md)).

## The honest part

We will not tell you your account is 100% safe, because that would not be true
of any unofficial client, and a false promise would be its own risk to you.
Here is the real picture:

- **OpenBattlenet is not the official app, and Blizzard can tell.** It is a
  different program, running on Linux through Proton. Blizzard's servers can
  distinguish it in ways no third-party client fully controls (how the
  connection looks, the platform, and more). OpenBattlenet does **not** try to
  forge the official app's identity to hide this, because doing so would mean
  impersonating Blizzard's own software — a line we will not cross, for your
  safety and on principle.
- **Blizzard's terms cover the official client.** Using a third-party client is
  at your own discretion. We cannot speak for Blizzard, and we cannot guarantee
  they will never act against unofficial clients.
- **We are not aware of OpenBattlenet causing any account action**, and it is
  built carefully to avoid anything that would put your account at extra risk.
  That is a careful design, not a guarantee.

A simple way to think about your safety:

| Part | Risk | Why |
| --- | --- | --- |
| Your password and credentials | **Low** | Never seen by OpenBattlenet; kept only on your computer, in your keyring |
| Being banned for cheating or botting | **None from OpenBattlenet** | It never cheats, automates, or touches your games that way |
| Blizzard objecting to an unofficial client | **Unknown, and not zero** | Blizzard supports only its own app; this is outside our control |

**If keeping your account perfectly safe matters above everything else, the
official Battle.net client is the only one Blizzard supports.** OpenBattlenet is
for people who want to use Battle.net on Linux and accept that an independent
client carries some risk that cannot be measured or removed.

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
