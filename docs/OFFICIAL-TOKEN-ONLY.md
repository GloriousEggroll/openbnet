# What only the official client's token can fetch

Some of what the official Battle.net client shows comes from Blizzard's
content service (`https://api.blizzard.com/content-api/v4`), which picks it
for the signed-in account. The service gives those picks only to a request
carrying a sign-in token issued to the official client's own built-in
identity. openbnet does not use that identity (see `SOURCES.md`), so it
shows the general version of these instead.

## How this was established

- **No token:** the service answers, with the general version that someone
  who is not signed in sees.
- **An invalid token:** HTTP 401.
- **A developer API key (develop.battle.net), alone:** HTTP 403. Tested
  2026-12-16.
- **A token for the user's own account from such a key** (scope `openid`):
  HTTP 403. Tested 2026-12-16.
- **An app-only token:** would at best get the general version, since
  there is no account for the service to choose for.
- **The general pages:** they carry no per-account variants that openbnet
  could choose between itself. Items are tagged only with their game.

## The list

| What | Where in the official client | Request | What openbnet shows instead |
| --- | --- | --- | --- |
| Home banner slides picked for the account (for example a Premium Battle Pass slide, or game slides for owned games) | Home, the big rotating banner | `layoutTemplates/…/layout` (sections `billboard`, `banner`) | The general slides |
| "Recommended" picked for the account | Home, the row below the banner | `shop/recommendations?cxpProductId=battle-net` | The general offers (the same address without a token) |
| "Recommended on Sale" | Home, above "Recommended", while the catalog's `cui_sales_section` is on | `shop/sales?cxpProductId=battle-net` (empty without the token) | The discounted items of the current sale, read from its public page in the shop (`crates/openbnet-content/src/sale.rs`) |
| "New and Trending Videos" picked for the account | Home | Home layout, section `video-links` | The general videos |
| Game page banners, Featured cards and news picked for the account | Each game's page | The game's `layoutTemplates/…` layout | The general version. The game's Recommended row does show the account's own prices and "In Library"/"Upgrade", which the shop gives through openbnet's own sign-in. |

## Not on this list

Some gaps have other causes, and a token would not fill them:

- **Personal Home news:** the Home request asks for the news of the
  account's games (`feedProductScope=USER`), but that is untested on its
  own. It may belong in the list above.

If Blizzard ever opens this access to other clients, the rows above are the
places to change. Until then, do not retry developer keys.
