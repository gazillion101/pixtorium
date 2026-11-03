// A picture compared with another: the slider over them (an <input
// type="range"> inside .compare, so the keyboard and screen readers work as
// they do for any slider) sets how much of the top picture shows, through
// the CSS variable --pos. Without this script the pictures stay split at the
// middle. Nothing is stored or sent.
(function () {
  'use strict';
  function wire(box) {
    var input = box.querySelector('input[type="range"]');
    if (!input) return;
    function show() {
      box.style.setProperty('--pos', input.value + '%');
    }
    input.addEventListener('input', show);
    show();
  }
  function start() {
    var boxes = document.querySelectorAll('.compare');
    for (var i = 0; i < boxes.length; i++) wire(boxes[i]);
  }
  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', start);
  } else {
    start();
  }
})();
