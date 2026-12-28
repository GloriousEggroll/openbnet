# OpenBattlenet privacy policy

Last updated: December 25, 2026.

OpenBattlenet is an independent, open-source program. It is not made,
approved or endorsed by Blizzard Entertainment. It has no servers of its own:
it runs on your computer and talks directly to the services listed here. Its
developers receive no data from it. It has no advertising, analytics or
tracking.

## What it uses and why

- Your sign-in: you type your password on Blizzard's own sign-in page. OpenBattlenet does not read or store it. It keeps the session that results, to keep you signed in. If you turn on Battle.net's social and login services, it also keeps a login token, to connect to them and to sign you in to games.
- A random device id, made anew at each sign-in and kept with the login: Blizzard's sign-in pages would otherwise make up another one each time, and Blizzard would ask for your password again and again. OpenBattlenet hands it only to those pages. Their script works out a checksum from it and from your screen size and scaling, time zone, languages and number of touch points, and sends Blizzard that checksum when it checks your login again. As the screen is part of it, Blizzard may ask for your password again when the sign-in window opens on a monitor of another size or scaling.
- Your account: your BattleTag, region, games, licenses and prices, to show your library and start the right game.
- Your friends and chats, only if you turn on Battle.net's social and login services: names, notes, status, messages, groups and block list, to show the friends list and chats. Messages you send, and reports you make about players, go to Blizzard. Your friends then see when you are online and the status you chose.
- Your microphone: for the microphone test in the Voice Chat settings, where the sound is not saved or sent anywhere; and, only if you turn on voice chat and join one, to send your voice to the people in it. OpenBattlenet does not record it.
- The keys you set for push to talk and muting: while you are in voice, OpenBattlenet asks your desktop to say when these are pressed, also in games. It cannot see any other key you press in other programs.

## What is kept on your computer

- The session, and the login token and device id if there are any, are kept in your desktop's keyring. A keyring is required: without one, OpenBattlenet does not sign you in, and these are never kept in a file.
- Your BattleTag and library are in ~/.local/share/openbnet/account.
- Your settings are in ~/.config/openbnet/settings.json. They include your notifications, with the names of the people and groups they are about.
- Game and sign-in logs are in ~/.local/share/openbnet/logs. Games write what they like to their log.
- Icons that start a game, if you leave that on under Settings, Downloads, are on your desktop and in ~/.local/share/applications. They hold the game's name and OpenBattlenet's path.
- OpenBattlenet looks for installed Blizzard games in your home folder and on other drives when it starts, unless you turn that off under Settings, Downloads. It remembers where those games are and nothing else, and sends that to no one.
- Pictures, news and catalog files from Blizzard are in ~/.cache/openbnet. Nothing there is used for longer than 30 days after it was downloaded: it is then deleted, or downloaded again.
- Chat messages are not written to disk. They stay on Blizzard's servers.

These are the usual places; your system may use others.

## Who it talks to

Every service you connect to sees your IP address.

- Blizzard: for sign-in, games, the shop, news and pictures. Your library, prices and what you own are asked for as your account, through the WebKit browser engine, which gives its own name rather than OpenBattlenet's. Blizzard's privacy policy applies: https://www.blizzard.com/privacy
- Battle.net's login server, the one Blizzard's own app connects to: only if you turn on Battle.net's social and login services, for friends, chats, groups, notifications, your status and signing in to games. While they are off, OpenBattlenet does not connect to it. With them on, the short texts that say what friends do in a game ("Main Menu") are downloaded from Blizzard's download server. Those files are the same for everyone; asking for one tells which game's texts you want, in which language.
- Blizzard's version and download servers: for installing and updating games. They get the program's name and version, your region and which game's files you want, but not your account, your sign-in or your BattleTag.
- Companies that deliver Blizzard's files and pictures for it, such as Akamai.
- The classic Diablo II games come from the same servers, partly over a connection that is not encrypted, as Blizzard offers no other. OpenBattlenet reads their CD key from your account page when it installs them, or asks you for it, and writes it, encrypted as the game expects it, into the game's own files. It is not kept anywhere else, not logged and not sent to anyone. The game itself sends it to Battle.net when you sign in there.
- GIPHY: when you open the GIF list, search for a GIF or use /giphy, GIPHY gets your search words and language. When a chat shows a GIF, it is loaded from GIPHY. You can turn that off under Settings, Friends & Chat. GIPHY's privacy policy applies: https://giphy.com/privacy
- Unity, whose service Vivox carries Battle.net's voice chat: only if you turn on voice chat under Settings, Voice Chat. The Vivox library is then downloaded from Unity's server. When you join a voice chat, Vivox gets your voice, the name of the voice account that Blizzard gives you, and what the library tells it about your computer, which may include that it runs Linux. The others in the chat hear you, and they and your groups see that you are in it and whether you muted yourself. Unity's privacy policy applies: https://unity.com/legal/privacy-policy
- umu-launcher and Proton: umu may download Proton and its other parts from their own servers when you start a game.

Games you start, web pages you open in your browser, and links in chats have their own privacy policies.

## Your choices

- Battle.net's social and login services are off until you turn them on under Settings, App. OpenBattlenet first shows what that means: Blizzard's license agreement does not allow other programs to connect to them. You can turn them off again at any time; the login token stays in the keyring, unused, until you sign out.
- Voice chat is off until you turn it on under Settings, Voice Chat. Turning it off again deletes the Vivox library.
- Signing out deletes the session, login token, device id, BattleTag and library from your computer. Settings, notifications, logs and the cache stay.
- To remove everything, sign out, then delete the openbnet folders in ~/.local/share, ~/.config and ~/.cache.
- To see or delete what Blizzard has about you, ask Blizzard.

OpenBattlenet is not meant for children under 13.

## Blizzard's data

Data from Blizzard is provided "as is", without any warranty that it is correct, complete or available. OpenBattlenet does not sell it, use it for advertising, or pass it on to anyone else.

## Changes

Changes to this policy come with a new version of OpenBattlenet and a new date above.
