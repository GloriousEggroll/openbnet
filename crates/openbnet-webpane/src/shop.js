// SPDX-License-Identifier: GPL-3.0-or-later
// The shop tells a client from a browser by whether the page has the
// client's object. With it, it leaves out the site's own header and footer,
// as it does in the official client, and asks the client to show a game
// rather than linking to its page. That is all it asks of it.
(() => {
  if (window.top !== window || window.phoenix) return;
  const tell = wish => window.webkit.messageHandlers.client.postMessage(JSON.stringify(wish));
  const none = () => {};
  window.phoenix = {
    // The shop starts once the client says it is ready.
    connect: ready => setTimeout(ready),
    application: { data: {}, features: {}, on: none, off: none },
    applicationService: {
      focusGameTab: ({ product }) => { if (product) tell({ game: { code: product, edition: null } }); },
    },
    crossBrowser: { on: none, off: none, postCrossBrowserMessage: none },
  };

  // Links the shop marks as leading out of the client, with the small
  // arrow after them, open in the browser signed in, as in the official
  // client. Those it opens in a window of the client's own stay here.
  addEventListener("click", event => {
    if (event.defaultPrevented || event.button !== 0) return;
    const link = event.composedPath().find(node => node instanceof HTMLAnchorElement);
    if (!link || !link.href.startsWith("https://")) return;
    const rel = (link.getAttribute("rel") || "").split(/\s+/);
    const out = rel.includes("external") && !rel.includes("web_window");
    if (!out && link.target !== "_blank") return;
    event.preventDefault();
    event.stopPropagation();
    tell({ open_signed_in: link.href });
  }, true);

  // On a friend's wish list, the official client shows that friend in the
  // list on the left, however far down it is.
  let shown = "";
  const showFriend = () => {
    const path = location.pathname;
    if (path === shown || !/\/wishlist\/[^/]+$/.test(path)) return;
    const list = document.querySelector(".friends__container");
    const link = list && [...list.querySelectorAll("a[href]")].find(a => a.pathname === path);
    if (!link) return;
    shown = path;
    // Only the list moves, not the page.
    const at = link.getBoundingClientRect().top - list.getBoundingClientRect().top;
    list.scrollTop += at - (list.clientHeight - link.offsetHeight) / 2;
  };
  new MutationObserver(showFriend).observe(document, { childList: true, subtree: true });
})();
