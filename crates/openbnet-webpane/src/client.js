// SPDX-License-Identifier: GPL-3.0-or-later
// What the publisher's home page expects of the program around it: an object
// that takes its wishes and answers its questions.
(() => {
  if (window.top !== window || window.phoenix) return;
  const HOME = "PhoenixHome";
  const tell = wish => window.webkit.messageHandlers.client.postMessage(JSON.stringify(wish));

  const emitter = () => {
    const listeners = new Map();
    return {
      on: (name, listener) => {
        if (!listeners.has(name)) listeners.set(name, new Set());
        listeners.get(name).add(listener);
      },
      off: (name, listener) => listeners.get(name)?.delete(listener),
      emit: (name, value) => listeners.get(name)?.forEach(listener => listener(value)),
    };
  };
  const messages = emitter();
  const features = emitter();
  const answer = (type, target, data) => setTimeout(() =>
    messages.emit("CrossBrowserMessageReceived", {
      message: { type, source_hint: HOME, target_hint: target, data },
    }));

  const game = ({ product, sub_title_id: edition }) => {
    const number = Number.parseInt(edition, 10);
    if (product) tell({ game: { code: product, edition: number >= 0 ? number : null } });
  };

  const wishes = {
    // openbnet has no token for this page, which then shows what everyone
    // gets, and without waiting for one.
    "PHX:authToken": (data, source) => answer("PHX:authTokenResult", source, {}),
    "PHX:ageGate": (data, source) => askAge(passed => answer("PHX:ageGateResult", source, {
      messageId: data.messageId,
      result: passed ? "AGE_GATE_PASSED" : "AGE_GATE_FAILED",
    })),
    "PHX:gameLaunch": data => game(data),
    "PHX:openLibrary": () => tell("library"),
    "PHX:modalClosed": () => history.back(),
    "PHX:openContentViewer": data => { if (data.consumeUrl) location.href = data.consumeUrl; },
    "CXP:open": ({ payload }) => {
      if (payload?.url) tell({ open: new URL(payload.url, location.href).href });
    },
    "CXP:goHome": () => { location.href = "/en-us/phoenix/homepage"; },
  };

  // The official client asks the account for the age; openbnet asks the user,
  // remembers a yes, and says so in the address it opens.
  const OF_AGE = "openbnet-of-age";
  if (location.hash === "#of-age") sessionStorage.setItem(OF_AGE, "1");
  const askAge = then => {
    if (sessionStorage.getItem(OF_AGE)) return then(true);
    const host = document.createElement("div");
    const root = host.attachShadow({ mode: "closed" });
    root.innerHTML = `<style>
      .back { position: fixed; inset: 0; z-index: 2147483647; display: grid; place-items: center;
        background: rgba(0, 0, 0, .65); font: 15px "Noto Sans", sans-serif; color: #f2f4f8; }
      .box { width: 380px; padding: 28px; border-radius: 6px; background: #23262f; }
      h2 { margin: 0 0 10px; font-size: 19px; }
      p { margin: 0 0 22px; line-height: 1.5; color: #b7becc; }
      button { height: 36px; padding: 0 18px; margin-right: 8px; border: 0; border-radius: 3px;
        background: #3b3e4a; color: #fff; font: 600 14px "Noto Sans", sans-serif; cursor: pointer; }
      button.yes { background: #0074e0; }
    </style><div class="back"><div class="box" role="dialog"><h2>Mature content</h2>
      <p>This may not be suitable for all ages. Are you 17 or older?</p>
      <button class="yes">Yes</button><button class="no">No</button></div></div>`;
    const close = passed => {
      host.remove();
      if (passed) {
        sessionStorage.setItem(OF_AGE, "1");
        tell("of_age");
      }
      then(passed);
    };
    root.querySelector(".yes").onclick = () => close(true);
    root.querySelector(".no").onclick = () => close(false);
    document.body.append(host);
  };

  // Links that the page leaves alone: the shop has a tab of its own, and the
  // rest of the web is for the browser.
  window.addEventListener("click", event => {
    const link = event.composedPath().find(element => element.localName === "a" && element.href);
    if (!link || event.defaultPrevented || event.button !== 0) return;
    const url = new URL(link.href);
    if (url.protocol === "https:" && url.host !== location.host) {
      event.preventDefault();
      tell({ open: url.href });
    }
  });

  window.phoenix = {
    connect: ready => setTimeout(ready),
    application: { data: {}, features: {}, on: features.on, off: features.off },
    applicationService: { focusGameTab: game },
    crossBrowser: {
      on: messages.on,
      off: messages.off,
      postCrossBrowserMessage: (type, data, source) => wishes[type]?.(data || {}, source),
    },
  };
})();
