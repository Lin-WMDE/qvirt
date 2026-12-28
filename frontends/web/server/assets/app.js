// SPDX-License-Identifier: GPL-3.0-only

// The page draws nothing itself: the session sends the regions that changed as HTML, and what is
// clicked goes back by its data-act and data-arg.
"use strict";

let socket;
let delay = 0;
// How many commands this connection has carried.
let sent = 0;
// How many files are on their way, and those that did not get there while nobody was told.
let uploads = 0;
const lost = [];
// What shows the screen of a machine, `screen.js`, once there was one.
let screens;

// A window with the screen of a machine and nothing else.
document.body.classList.toggle("window", location.pathname.endsWith("/window"));
document.body.classList.toggle("unfilling", !document.fullscreenEnabled);

function send(act, arg = "", value = "") {
    if (socket?.readyState === WebSocket.OPEN) {
        sent += 1;
        socket.send(JSON.stringify({ act, arg, value }));
    }
}

// What is in a field, as it goes to the session, and the other way.
function held(field) {
    return field.type === "checkbox" ? (field.checked ? "on" : "off") : field.value;
}

function hold(field, value) {
    if (field.type === "checkbox") {
        field.checked = value === "on";
    } else {
        field.value = value;
    }
}

// Whether `field` is one for a password and the browser does not know the word that says of what
// kind: the property is empty then. Firefox does not know "one-time-code". It fills a saved sign-in
// into such a field, and lists what it has under it when it gets the focus, but does neither to one
// that is read-only. So it is that until somebody turns to it.
function unknown(field) {
    return field.type === "password" && field.hasAttribute("autocomplete") && !field.autocomplete;
}

// Makes the children of `live` those of `wanted` and keeps every element that is still there, so
// that the focus, a selection and a scrolled place survive. `heard` commands were carried out before
// `wanted` was drawn.
function morph(live, wanted, heard) {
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
            // An open dialog and the place of a menu are the browser's own.
            if (name !== "open" && name !== "style" && !next.hasAttribute(name)) {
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
            morph(match, next, heard);
        }
        // A field somebody has touched no longer follows its attributes. What was typed after
        // the session drew this is newer than it.
        if ("edit" in match.dataset && !(match.sent > heard) && held(match) !== held(next)) {
            hold(match, held(next));
        }
    }
    while (old) {
        const gone = old;
        old = old.nextSibling;
        if (gone.nodeName === "DIALOG") {
            // The focus goes back to where it was.
            gone.close();
        }
        gone.remove();
    }
}

function show({ heard, language, theme, regions, title, path }) {
    // The page outlives a change of the language: the session comes back in the other one.
    document.documentElement.lang = language;
    document.documentElement.dataset.theme = theme;
    const focused = document.activeElement;
    const line = focused?.closest("[data-line]")?.dataset.line;
    for (const [id, html] of regions) {
        const region = document.getElementById(id);
        if (region) {
            const template = document.createElement("template");
            template.innerHTML = html;
            for (const field of template.content.querySelectorAll("input[type=password]")) {
                // One that is there stays as it is.
                field.readOnly = document.getElementById(field.id)?.readOnly ?? unknown(field);
            }
            morph(region, template.content, heard);
        }
    }
    // An element that moved among the others lost it.
    if (focused?.isConnected && focused !== document.activeElement) {
        focused.focus({ preventScroll: true });
    } else if (line && !focused.isConnected) {
        // Its line is in another list now. The focus is on the line and not on its button, which
        // does the opposite there.
        document.querySelector(`[data-line="${CSS.escape(line)}"]`)?.focus({ preventScroll: true });
    }
    if (title !== null) {
        document.title = title;
    }
    if (path !== null && path !== location.pathname) {
        history.replaceState(null, "", path);
    }
    for (const dialog of document.querySelectorAll("dialog:not([open])")) {
        dialog.showModal();
        // The focus on the first field, or, with Enter, on the chosen action; before a
        // destructive one, on the button that closes.
        (dialog.querySelector("input") ?? dialog.querySelector("button.suggested") ?? dialog.querySelector("button"))?.focus();
    }
    // A log opens at its end.
    for (const end of document.querySelectorAll("[data-end]")) {
        const text = end.textContent;
        if (end.shown !== text) {
            end.shown = text;
            end.scrollTop = end.scrollHeight;
        }
    }
    showScreen();
}

// noVNC comes with the first screen.
async function showScreen() {
    if (screens || document.querySelector("[data-screen], [data-view]")) {
        screens ??= import("/static/screen.js").catch(() => null);
        const there = await screens;
        if (there) {
            there.follow(document.querySelector("[data-screen]"));
        } else {
            // It did not come: once more with the next picture of the page.
            screens = undefined;
        }
    }
}

// Shows the machine and the section of the address `path`.
function go(path) {
    if (path !== location.pathname) {
        history.pushState(null, "", path);
    }
    send("go", path);
}

function connect() {
    const scheme = location.protocol === "https:" ? "wss:" : "ws:";
    socket = new WebSocket(`${scheme}//${location.host}/ws?at=${encodeURIComponent(location.pathname)}`);
    socket.onopen = () => {
        delay = 0;
        sent = 0;
        // The session starts over, from what the machine has.
        for (const field of document.querySelectorAll("[data-edit]")) {
            field.sent = 0;
        }
        document.body.classList.remove("offline");
        if (document.hidden) {
            send("visible", "off");
        }
        tell();
        screens?.then((there) => there?.measure());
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
        let path = link.getAttribute("href");
        if (link.closest("#tabs")) {
            // The tabs may still be those of the machine before a click on another.
            path = location.pathname.split("/", 3).concat(path.split("/").pop()).join("/");
        }
        go(path);
        return;
    }
    const view = event.target.closest("[data-view]");
    if (view) {
        screens?.then((there) => there?.view(view.dataset.view));
        return;
    }
    const copy = event.target.closest("[data-copy]");
    if (copy) {
        copyText(document.getElementById(copy.dataset.copy), copy);
        return;
    }
    const upload = event.target.closest("[data-upload]");
    if (upload) {
        const file = document.getElementById("file");
        file.into = upload.dataset.upload;
        // Of a machine with files of its own beside it one would not do.
        file.accept = kind(file.into) === "import" ? ".ova" : "";
        file.click();
        return;
    }
    const button = event.target.closest("[data-act]");
    if (button) {
        const secret = button.dataset.secret && document.getElementById(button.dataset.secret);
        send(button.dataset.act, button.dataset.arg, secret ? secret.value : button.dataset.value);
        if (secret) {
            // It is not kept, and if it was wrong the next one is typed in its place.
            secret.value = "";
            secret.readOnly = unknown(secret);
            secret.focus();
        }
        if (button.dataset.act === "keys") {
            screens?.then((there) => there?.use());
        }
    }
});

// Copies the words of `from`, and `button` says so for a moment. By a selection: a page without
// TLS is given no other way to the clipboard.
function copyText(from, button) {
    getSelection().selectAllChildren(from);
    if (document.execCommand("copy")) {
        const name = button.textContent;
        button.textContent = button.dataset.done;
        button.disabled = true;
        setTimeout(() => {
            button.textContent = name;
            button.disabled = false;
        }, 1500);
    }
}

// Where a file for the field `into` goes: among the machines to import, the disks or the images.
function kind(into) {
    return ["import", "disk"].find((store) => into.startsWith(`${store}/`)) ?? "image";
}

// Sends a file; the session tells every page how far it is.
document.addEventListener("change", async ({ target }) => {
    if (target.id !== "file" || !target.files.length) {
        return;
    }
    const [file] = target.files;
    const into = target.into;
    // The same file may be chosen again.
    target.value = "";
    uploads += 1;
    const answer = await fetch(`/${kind(into)}/${encodeURIComponent(file.name)}`, { method: "PUT", body: file }).catch(() => null);
    uploads -= 1;
    if (answer?.ok) {
        send("uploaded", into, file.name);
    } else {
        lost.push([file.name, kind(into)]);
        tell();
    }
});

// Tells the session, once there is one, of the files that did not get there: it knows why, or
// that it never heard of them.
function tell() {
    while (lost.length && socket.readyState === WebSocket.OPEN) {
        send("upload-failed", ...lost.shift());
    }
}

// Leaving ends what is on its way.
window.addEventListener("beforeunload", (event) => {
    if (uploads) {
        event.preventDefault();
    }
});

// Enter in a field of a dialog is its chosen action.
document.addEventListener("keydown", (event) => {
    if (event.key === "Enter" && event.target.matches("dialog input:is([type='text'], [type='password'])")) {
        event.target.closest("dialog").querySelector("button.suggested:enabled")?.click();
    }
});

// A key, or a click to paste with; a press of the button would be too early, the list opens on it.
for (const turned of ["keydown", "pointerup", "contextmenu"]) {
    document.addEventListener(turned, ({ target }) => {
        if (unknown(target)) {
            target.readOnly = false;
        }
    }, true);
}
document.addEventListener("focusout", ({ target }) => {
    if (unknown(target)) {
        target.readOnly = true;
    }
});

document.addEventListener("input", ({ target }) => {
    if ("edit" in target.dataset) {
        send("edit", target.dataset.edit, held(target));
        target.sent = sent;
    }
});

// A menu opens at its button: under it, or over it in the lower half of the window.
document.addEventListener("beforetoggle", ({ target, newState }) => {
    const button = target.matches(".popup") && newState === "open"
        && [...document.querySelectorAll(`[popovertarget="${target.id}"]`)].find((button) => button.checkVisibility() && !target.contains(button));
    if (button) {
        const { top, bottom, left } = button.getBoundingClientRect();
        const under = top < innerHeight / 2;
        target.style.left = `max(8px, min(${left}px, 100vw - 328px))`;
        target.style.top = under ? `${bottom + 4}px` : "auto";
        target.style.bottom = under ? "auto" : `${innerHeight - top + 4}px`;
        target.style.maxHeight = `${(under ? innerHeight - bottom : top) - 12}px`;
    }
}, true);

// Escape in a dialog: the session takes it away.
document.addEventListener("cancel", (event) => {
    // A choice of a file that is given up is one too.
    if (event.target.matches("dialog")) {
        event.preventDefault();
        send(event.target.dataset.close);
    }
}, true);

window.addEventListener("popstate", () => send("go", location.pathname));
document.addEventListener("visibilitychange", () => send("visible", document.hidden ? "off" : "on"));

// A picture of a screen that did not come leaves the words under it.
for (const [event, there] of [["load", true], ["error", false]]) {
    document.addEventListener(event, ({ target }) => {
        if (target.matches?.("#screen img")) {
            target.closest("#screen").classList.toggle("shown", there);
        }
    }, true);
}

connect();
