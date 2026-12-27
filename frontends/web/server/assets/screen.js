// SPDX-License-Identifier: GPL-3.0-only

// The screen of a machine to see and to use: noVNC in the element with data-screen, for as long as
// the session draws one. `send` and `go` are app.js's.

import RFB from "./novnc/core/rfb.js";

let place;
let machine;
// The connection of now; one that was let go of is nobody's.
let rfb;
let waiting;
let delay = 0;

// Shows the screen in `wanted`, or none.
export function follow(wanted) {
    const uuid = wanted?.dataset.screen;
    if ((wanted ?? undefined) === place && uuid === machine) {
        return;
    }
    const left = rfb;
    rfb = undefined;
    clearTimeout(waiting);
    left?.disconnect();
    room.disconnect();
    [place, machine, delay] = [wanted ?? undefined, uuid, 0];
    if (place) {
        room.observe(place);
        connect();
    }
}

function connect() {
    const scheme = location.protocol === "https:" ? "wss:" : "ws:";
    const mine = new RFB(place, `${scheme}//${location.host}/screen/${machine}`);
    rfb = mine;
    rfb.scaleViewport = true;
    rfb.background = "";
    rfb.addEventListener("connect", () => {
        delay = 0;
        // A window for the screen alone is there to type in.
        if (document.body.classList.contains("window")) {
            rfb.focus();
        }
    });
    rfb.addEventListener("disconnect", () => {
        if (mine === rfb) {
            delay = Math.min(delay * 2 || 250, 5000);
            waiting = setTimeout(connect, delay);
        }
    });
}

// Tells the session how large the screen may be here: when that changes, when somebody begins to
// use it, and a session that does not know yet.
export function measure() {
    if (place?.clientWidth) {
        send("room", machine, `${place.clientWidth}x${place.clientHeight}`);
    }
}

const room = new ResizeObserver(measure);

document.addEventListener("focusin", ({ target }) => {
    if (place?.contains(target)) {
        measure();
    }
});

// The right Ctrl takes the keyboard back; the machine does not hear of it.
document.addEventListener("keydown", (event) => {
    if (event.code === "ControlRight" && place?.contains(event.target)) {
        event.preventDefault();
        event.stopImmediatePropagation();
        rfb?.blur();
    }
}, true);

// What was chosen beside the screen is done: the keyboard is the machine's again.
export function use() {
    rfb?.focus();
}

const views = {
    async fullscreen() {
        if (document.fullscreenElement) {
            await document.exitFullscreen();
            return;
        }
        await document.querySelector(".screen").requestFullscreen();
        use();
        // Over HTTPS some browsers let a page that fills the display have every key, Escape too.
        await navigator.keyboard?.lock?.().catch(() => {});
    },

    // Into a window of its own, as large as the machine's screen, with a line of menus and one under it.
    detach() {
        const canvas = place?.querySelector("canvas");
        const [width, height] = [Math.max(canvas?.width ?? 0, 640), Math.max(canvas?.height ?? 0, 480) + 64];
        if (window.open(`/m/${machine}/window`, `qvirt-${machine}`, `popup,width=${width},height=${height}`)) {
            go(`/m/${machine}/overview`);
        }
    },

    // Back into the page the window came from, or, without one, in its place.
    attach() {
        const path = `/m/${location.pathname.split("/")[2]}/screen`;
        if (window.opener?.go) {
            window.opener.go(path);
            window.opener.focus();
            window.close();
        } else {
            location.assign(path);
        }
    },
};

export function view(name) {
    views[name]?.();
}
