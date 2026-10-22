// When the page's drawing stops (the graphics card or browser dropped the
// WebGL context, or the app hit a fatal error), start again instead of
// leaving a dead page: the open images are kept in the browser every
// couple of seconds and offered back (docs/requirements/usability.md, UX-23).
(function () {
  var KEY = "pixtorium:reloads";

  function banner(text) {
    if (document.getElementById("pixtorium-stopped")) return;
    var bar = document.createElement("div");
    bar.id = "pixtorium-stopped";
    bar.setAttribute("role", "alert");
    bar.style.cssText =
      "position:fixed;left:0;right:0;top:0;z-index:10;padding:12px 16px;" +
      "background:#7a2a1a;color:#fff;font:15px system-ui,sans-serif;" +
      "display:flex;gap:12px;align-items:center;justify-content:center;flex-wrap:wrap";
    var msg = document.createElement("span");
    msg.textContent = text;
    var btn = document.createElement("button");
    btn.textContent = "Reload";
    btn.style.cssText = "font:inherit;padding:4px 14px;cursor:pointer";
    btn.onclick = function () { location.reload(); };
    bar.appendChild(msg);
    bar.appendChild(btn);
    document.body.appendChild(bar);
  }

  // A lost drawing context: reload (at most three times a minute).
  function reloadSoon() {
    try {
      var n = Number(sessionStorage.getItem(KEY) || 0);
      if (n >= 3) {
        banner("Pixtorium lost its drawing surface. Your images are kept.");
        return;
      }
      sessionStorage.setItem(KEY, String(n + 1));
    } catch (e) {}
    setTimeout(function () { location.reload(); }, 400);
  }

  window.addEventListener("load", function () {
    var canvas = document.getElementById("pixtorium-canvas");
    if (canvas) {
      canvas.addEventListener("webglcontextlost", function (e) {
        e.preventDefault();
        reloadSoon();
      });
    }
    // Healthy for a minute: forget earlier reloads.
    setTimeout(function () {
      try { sessionStorage.removeItem(KEY); } catch (e) {}
    }, 60000);
  });

  // ST-7: leaving while an edit is not yet kept asks first, so its
  // save can finish (the app sets the flag; browsers show their own text).
  window.addEventListener("beforeunload", function (e) {
    if (window.__pixtoriumUnkept === true) {
      e.preventDefault();
      e.returnValue = "";
    }
  });

  // A fatal error in the app (a WebAssembly trap): say so, with a way back.
  window.addEventListener("error", function (ev) {
    var m = String((ev && ev.message) || "");
    if (/unreachable|RuntimeError|memory access out of bounds/.test(m)) {
      // W-22: the GUI driver says so at once to whatever calls it.
      window.__pixtoriumStopped = true;
      // W-23: no promise that images are kept: they are only if a session
      // was stored before the error.
      banner("Pixtorium stopped working. Reload to continue; images kept in this browser will be offered back.");
    }
  });
})();
