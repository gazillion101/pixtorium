// The editor's canvas is pinned to the page's viewport. When that viewport is
// larger than the browser window (a test browser that emulates a bigger
// screen, a window dragged smaller than the layout viewport), the part of the
// page outside the window is cut off and cannot be scrolled to: no scroll bars
// (the page is overflow: hidden). So the canvas takes the smaller of the
// viewport and the window. In a normal browser the window is never smaller
// than its viewport, and nothing changes.
(function (root) {
  function size(win) {
    var w = win.innerWidth, h = win.innerHeight;
    if (win.outerWidth > 0 && win.outerWidth < w) w = win.outerWidth;
    if (win.outerHeight > 0 && win.outerHeight < h) h = win.outerHeight;
    return { w: w, h: h, cut: w < win.innerWidth || h < win.innerHeight };
  }
  function fit(win, doc) {
    var c = doc.getElementById('pixtorium');
    if (!c) return;
    var s = size(win);
    c.style.width = s.w < win.innerWidth ? s.w + 'px' : '';
    c.style.height = s.h < win.innerHeight ? s.h + 'px' : '';
  }
  if (typeof module !== 'undefined') module.exports = { size: size, fit: fit };
  if (root && root.addEventListener && root.document) {
    var run = function () { fit(root, root.document); };
    root.addEventListener('resize', run);
    root.document.addEventListener('DOMContentLoaded', run);
    run();
  }
})(typeof window !== 'undefined' ? window : null);
