// SPDX-License-Identifier: GPL-3.0-only

// The page draws nothing itself: the session sends the regions that changed as HTML, and what is
// clicked goes back by its data-act and data-arg.
"use strict";

let socket;
let delay = 0;

function send(act, arg = "") {
    if (socket?.readyState === WebSocket.OPEN) {
        socket.send(JSON.stringify({ act, arg }));
    }
}

// Makes the children of `live` those of `wanted` and keeps every element that is still there, so
// that the focus, a selection and a scrolled place survive.
function morph(live, wanted) {
    let old = live.firstChild;
    for (const next of [...wanted.childNodes]) {
        let match = old;
        if (next.id) {
            for (match = old; match && match.id !== next.id; ) {
                match = match.nextSibling;
            }
            if (match && match !== old) {
                live.insertBefore(match, old);
            }
        }
        if (!match || match.nodeName !== next.nodeName || (match.id ?? "") !== (next.id ?? "")) {
            live.insertBefore(next, old);
            continue;
        }
        if (match === old) {
            old = old.nextSibling;
        }
        if (match.nodeType !== Node.ELEMENT_NODE) {
            if (match.data !== next.data) {
                match.data = next.data;
            }
            continue;
        }
        for (const { name } of [...match.attributes]) {
            // An open dialog is the browser's own state.
            if (name !== "open" && !next.hasAttribute(name)) {
                match.removeAttribute(name);
            }
        }
        for (const { name, value } of next.attributes) {
            if (match.getAttribute(name) !== value) {
                match.setAttribute(name, value);
            }
        }
        // A region inside a region comes by itself.
        if (!("own" in match.dataset)) {
            morph(match, next);
        }
    }
    while (old) {
        const gone = old;
        old = old.nextSibling;
        gone.remove();
    }
}

function show({ language, theme, regions, title, path }) {
    // The page outlives a change of the language: the session comes back in the other one.
    document.documentElement.lang = language;
    document.documentElement.dataset.theme = theme;
    for (const [id, html] of regions) {
        const region = document.getElementById(id);
        if (region) {
            const template = document.createElement("template");
            template.innerHTML = html;
            morph(region, template.content);
        }
    }
    if (title !== null) {
        document.title = title;
    }
    if (path !== null && path !== location.pathname) {
        history.replaceState(null, "", path);
    }
    const dialog = document.querySelector("#dialog dialog");
    if (dialog && !dialog.open) {
        dialog.showModal();
        // The focus, and Enter, on the chosen action; before a destructive one, on the button
        // that closes.
        (dialog.querySelector("button.suggested") ?? dialog.querySelector("button"))?.focus();
    }
    // A log opens at its end.
    for (const end of document.querySelectorAll("[data-end]")) {
        const text = end.textContent;
        if (end.shown !== text) {
            end.shown = text;
            end.scrollTop = end.scrollHeight;
        }
    }
}

function connect() {
    const scheme = location.protocol === "https:" ? "wss:" : "ws:";
    socket = new WebSocket(`${scheme}//${location.host}/ws?at=${encodeURIComponent(location.pathname)}`);
    socket.onopen = () => {
        delay = 0;
        document.body.classList.remove("offline");
        if (document.hidden) {
            send("visible", "off");
        }
    };
    socket.onmessage = ({ data }) => show(JSON.parse(data));
    socket.onclose = async () => {
        delay = Math.min(delay * 2 || 250, 10000);
        if (delay > 500) {
            document.body.classList.add("offline");
        }
        // Signed out meanwhile: the server sends every page to the sign-in.
        const page = await fetch(location.pathname, { headers: { Accept: "text/html" }, redirect: "manual" }).catch(() => null);
        if (page?.type === "opaqueredirect") {
            location.reload();
            return;
        }
        setTimeout(connect, delay);
    };
}

document.addEventListener("click", (event) => {
    const link = event.target.closest("a[href^='/m/']");
    if (link && event.button === 0 && !event.ctrlKey && !event.metaKey && !event.shiftKey && !event.altKey) {
        event.preventDefault();
        const path = link.getAttribute("href");
        if (path !== location.pathname) {
            history.pushState(null, "", path);
        }
        send("go", path);
        return;
    }
    const button = event.target.closest("[data-act]");
    if (button) {
        send(button.dataset.act, button.dataset.arg);
    }
});

// Escape in a dialog: the session takes it away.
document.addEventListener("cancel", (event) => {
    event.preventDefault();
    send("close");
}, true);

window.addEventListener("popstate", () => send("go", location.pathname));
document.addEventListener("visibilitychange", () => send("visible", document.hidden ? "off" : "on"));

// A picture of a screen that did not come leaves the words under it.
for (const [event, there] of [["load", true], ["error", false]]) {
    document.addEventListener(event, ({ target }) => {
        if (target.matches?.("#screen img")) {
            target.parentElement.classList.toggle("shown", there);
        }
    }, true);
}

connect();
