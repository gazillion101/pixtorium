// W-36: offers the page in the visitor's language, once and quietly: a bar
// with the language's own name (so no text to translate), shown when the
// browser prefers a language this page is also available in and the visitor
// has not dismissed it. Nothing is redirected and nothing is stored but the
// dismissal, in this browser only (no cookie).
(function () {
  'use strict';
  var KEY = 'pixtorium-language-offer';

  // The language to offer: the first of the browser's languages (best
  // first) that the page has an alternate for, if it is not this page's own.
  // `alternates` maps hreflang values (en, es, zh-Hans …) to addresses.
  function pick(languages, alternates, current) {
    var traditional = false;
    for (var i = 0; i < languages.length; i++) {
      var tag = String(languages[i] || '').toLowerCase();
      // Traditional Chinese is not Simplified: nothing is offered for it,
      // and the bare "zh" browsers list after it (zh-TW, zh, en) is the
      // same preference, not Simplified; only an explicit zh-CN, zh-SG or
      // zh-Hans after it asks for Simplified.
      if (/^zh-(hant|tw|hk|mo)/.test(tag)) { traditional = true; continue; }
      if (traditional && tag === 'zh') continue;
      var found = null;
      Object.keys(alternates).forEach(function (h) {
        var l = h.toLowerCase();
        if (l === 'x-default') return;
        if (l === tag || l.split('-')[0] === tag.split('-')[0]) found = found || h;
      });
      if (found) {
        return found.toLowerCase().split('-')[0] === String(current).toLowerCase().split('-')[0] ? null : found;
      }
    }
    return null;
  }

  if (typeof module !== 'undefined') module.exports = { pick: pick };
  if (typeof document === 'undefined') return;

  // The language menu (a <details>, which works without script) also closes
  // on Escape (focus returns to its summary), on a click outside it, and
  // when focus leaves it.
  Array.prototype.forEach.call(document.querySelectorAll('details.lang'), function (menu) {
    menu.addEventListener('keydown', function (e) {
      if (e.key !== 'Escape' || !menu.open) return;
      menu.open = false;
      var s = menu.querySelector('summary');
      if (s) s.focus();
    });
    menu.addEventListener('focusout', function (e) {
      if (menu.open && e.relatedTarget && !menu.contains(e.relatedTarget)) menu.open = false;
    });
    document.addEventListener('click', function (e) {
      if (menu.open && !menu.contains(e.target)) menu.open = false;
    });
  });

  var dismissed = false;
  try { dismissed = !!localStorage.getItem(KEY); } catch (e) { /* private mode */ }
  if (dismissed) return;
  var alternates = {};
  var names = {};
  Array.prototype.forEach.call(document.querySelectorAll('link[rel="alternate"][hreflang]'), function (l) {
    alternates[l.getAttribute('hreflang')] = l.getAttribute('href');
  });
  Array.prototype.forEach.call(document.querySelectorAll('.lang li a[hreflang]'), function (a) {
    names[a.getAttribute('hreflang')] = a.textContent;
  });
  var want = pick(navigator.languages && navigator.languages.length ? navigator.languages : [navigator.language],
                  alternates, document.documentElement.lang);
  if (!want || !names[want]) return;

  var bar = document.createElement('div');
  bar.className = 'offer';
  bar.setAttribute('role', 'note');
  var a = document.createElement('a');
  a.href = alternates[want];
  a.lang = want;
  a.hreflang = want;
  a.textContent = names[want];
  var close = document.createElement('button');
  close.type = 'button';
  close.textContent = '×';
  close.setAttribute('aria-label', '×');
  close.addEventListener('click', function () {
    try { localStorage.setItem(KEY, '1'); } catch (e) { /* ignore */ }
    bar.remove();
  });
  a.addEventListener('click', function () {
    try { localStorage.setItem(KEY, '1'); } catch (e) { /* ignore */ }
  });
  bar.appendChild(a);
  bar.appendChild(close);
  document.body.insertBefore(bar, document.body.firstChild);
})();
