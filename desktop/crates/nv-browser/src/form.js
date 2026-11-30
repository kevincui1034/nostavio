// nv-browser page script. Evaluated as `(<this>)(op, a, b)` in an isolated world made for the
// document the tab shows (round 8): its globals, prototypes and DOM wrappers are its own, so the
// page's scripts can neither replace what it calls nor see what it holds. What it reads from
// the page (attributes, text, styles, geometry) is the page's own DOM, as the user sees it.
// It never stores anything on the page: refs are computed from each field's identity, so the
// same unchanged page gives the same refs on every read.
//
// Round 8 (B5): a field's label is the one the user sees (a visible label, or visible text it
// is labelled by) over an `aria-label` that differs from it (the difference is flagged,
// `labelDiffers`); a field is hidden (never listed, so never filled or offered to the agent)
// when it is transparent, clipped to nothing, covered at its centre by another element, or far
// off-screen, besides display:none, visibility:hidden and zero size.
//
// ops: outline() | plan(ref, value) | point(ref, index) | optionPoint(ref, text)
//      | file(ref) | elem(ref) | step() | isControl(ref)
//
// Round 3: the collection also holds disabled buttons and links (`<a href>`), so a control keeps
// its ref whether it is enabled or not; `outline` leaves both out, as before. `step` reads the
// whole step (fields with kinds, groups and repeater rows, controls, repeaters, errors, banners,
// busy, password and CAPTCHA flags, progress) from the page and its same-origin frames. Field
// values are read, never logged; nothing is written to the page.
(function (op, a, b) {
  'use strict';

  function clean(s) { return String(s == null ? '' : s).replace(/\s+/g, ' ').trim(); }
  function norm(s) { return clean(s).toLowerCase(); }
  function win(el) { return el.ownerDocument.defaultView; }
  // A text field asking for a date by its placeholder (`MM/DD/YYYY`, `YYYY-MM-DD`).
  var DATE_HINT = /^(mm|dd)\s*[\/.\-]\s*(dd|mm)\s*[\/.\-]\s*(yyyy|yy)$|^yyyy\s*[\/.\-]\s*mm\s*[\/.\-]\s*dd$/i;
  // Text with a letter or a digit (a label, not a lone symbol).
  var WORDY = /[\p{L}\p{N}]/u;

  function hiddenStyle(el) {
    var cs = win(el).getComputedStyle(el);
    return cs.display === 'none' || cs.visibility === 'hidden';
  }
  // Rendered (not display:none, not visibility:hidden, inside a rendered ancestor chain).
  function vis(el) {
    if (!el || !el.isConnected) return false;
    if (typeof el.checkVisibility === 'function') {
      return el.checkVisibility({ visibilityProperty: true });
    }
    for (var n = el; n && n.nodeType === 1; n = n.parentElement) if (hiddenStyle(n)) return false;
    return true;
  }
  // Round 8: what else a honeypot hides behind.
  function parentOf(n) {
    if (n.parentElement) return n.parentElement;
    var r = n.getRootNode ? n.getRootNode() : null;
    return r && r.host ? r.host : null;
  }
  // Transparent: opacity 0 on it or an ancestor, or a product of opacities near zero.
  function transparent(el) {
    if (typeof el.checkVisibility === 'function' && !el.checkVisibility({ opacityProperty: true, visibilityProperty: true })) return true;
    var o = 1;
    for (var n = el; n && n.nodeType === 1; n = parentOf(n)) {
      o *= parseFloat(win(n).getComputedStyle(n).opacity);
      if (!(o >= 0.05)) return true;
    }
    return false;
  }
  // Clipped to nothing by `clip: rect(...)` or `clip-path`.
  function clippedAway(el) {
    var cs = win(el).getComputedStyle(el);
    var c = String(cs.clip || '');
    if (/^rect\(/.test(c)) {
      var m = c.match(/-?[\d.]+px/g);
      if (m && m.length === 4) {
        var v = m.map(parseFloat);
        if (v[1] - v[3] <= 1 || v[2] - v[0] <= 1) return true;
      }
    }
    var cp = String(cs.clipPath || '');
    if (/inset\(\s*(5\d|[6-9]\d|\d{3})(\.\d+)?%/.test(cp)) return true;
    if (/(circle|ellipse)\(\s*0(px|%)?(\s|\))/.test(cp)) return true;
    return false;
  }
  // Far off-screen: beyond the page's left or top edge, or far to the right or down.
  function farAway(el) {
    var r = el.getBoundingClientRect(), w = win(el);
    var x = r.left + w.scrollX, y = r.top + w.scrollY;
    if (r.right + w.scrollX <= 0 || r.bottom + w.scrollY <= 0) return true;
    return x >= Math.max(2 * w.innerWidth, 3000) || y >= 50000;
  }
  // Every scroll position from `el` up (its containers, its window and the frames above it),
  // to put back after a look.
  function scrollState(el) {
    var saved = [];
    for (var n = parentOf(el); n; n = parentOf(n)) {
      if (n.scrollTop || n.scrollLeft) saved.push([n, n.scrollLeft, n.scrollTop]);
    }
    var wins = [];
    for (var w = win(el); w; w = w.frameElement ? w.parent : null) {
      wins.push([w, w.scrollX, w.scrollY]);
      if (w.frameElement) for (var f = parentOf(w.frameElement); f; f = parentOf(f)) {
        if (f.scrollTop || f.scrollLeft) saved.push([f, f.scrollLeft, f.scrollTop]);
      }
    }
    return function () {
      saved.forEach(function (s) { s[0].scrollLeft = s[1]; s[0].scrollTop = s[2]; });
      wins.forEach(function (s) { s[0].scrollTo(s[1], s[2]); });
    };
  }
  // A pointer at `el`'s centre would reach it (or its own label, or a part of the widget it
  // belongs to). It is scrolled into view for the look, and every scroll put back after.
  function reachable(el, widget) {
    var w = win(el), r = el.getBoundingClientRect();
    var cx = r.left + r.width / 2, cy = r.top + r.height / 2;
    var restore = null;
    if (cx < 0 || cy < 0 || cx >= w.innerWidth || cy >= w.innerHeight) {
      restore = scrollState(el);
      el.scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' });
      r = el.getBoundingClientRect();
      cx = r.left + r.width / 2; cy = r.top + r.height / 2;
    }
    var root = el.getRootNode();
    var hit = root && root.elementFromPoint ? root.elementFromPoint(cx, cy) : el.ownerDocument.elementFromPoint(cx, cy);
    var ok = true;
    if (hit) {
      var lab = hit.closest ? hit.closest('label') : null;
      var own = el.labels ? Array.prototype.some.call(el.labels, function (l) { return l === hit || l.contains(hit); }) : false;
      ok = hit === el || el.contains(hit) || own || (lab !== null && lab.control === el)
        || (widget === 'combobox' && el.parentElement !== null && el.parentElement.contains(hit));
    }
    if (restore) restore();
    return ok;
  }
  // Hidden in any of those ways.
  function concealed(el, widget) {
    return transparent(el) || clippedAway(el) || farAway(el) || !reachable(el, widget);
  }

  // Honeypots: zero-size, pushed off-screen, or hidden from assistive tech and from tabbing.
  function trap(el) {
    if (el.closest('[aria-hidden="true"]') && el.tabIndex < 0) return true;
    var r = el.getBoundingClientRect();
    if (r.width < 2 || r.height < 2) return true;
    var w = win(el);
    if (r.right + w.scrollX <= 0 || r.bottom + w.scrollY <= 0) return true;
    return false;
  }

  function textOf(node) {
    var out = '';
    function walk(n, root) {
      if (n.nodeType === 3) { out += n.data; return; }
      if (n.nodeType !== 1) return;
      if (!root) {
        if (/^(SCRIPT|STYLE|SELECT|TEXTAREA|OPTION|INPUT|TEMPLATE|NOSCRIPT|IFRAME|BUTTON)$/.test(n.tagName)) return;
        if (n.getAttribute('role') === 'listbox') return;
        if (hiddenStyle(n)) return;
      }
      for (var c = n.firstChild; c; c = c.nextSibling) walk(c, false);
      if (/^(BR|P|DIV|LI|LABEL|LEGEND|H[1-6]|SPAN)$/.test(n.tagName)) out += ' ';
    }
    walk(node, true);
    return clean(out);
  }

  function stripReq(s) {
    s = clean(s);
    var req = false;
    var m = s.match(/^(.*?)\s*[*✱]+$/);
    if (m) { req = true; s = m[1]; }
    if (/[*✱]+(\s|$)/.test(s)) { req = true; s = s.replace(/\s*[*✱]+(?=\s|$)/g, ''); }
    if (/^\*+\s*/.test(s)) { req = true; s = s.replace(/^\*+\s*/, ''); }
    if (/\s*\(required\)$/i.test(s)) { req = true; s = s.replace(/\s*\(required\)$/i, ''); }
    return { text: clean(s), req: req };
  }

  function byId(el, id) {
    var r = el.getRootNode();
    return (r && r.getElementById ? r.getElementById(id) : null) || el.ownerDocument.getElementById(id);
  }
  // `aria-labelledby` text: from the elements the user can see (`shownOnly`), or from the
  // hidden ones.
  function labelledByOf(el, shownOnly) {
    var ids = clean(el.getAttribute('aria-labelledby')).split(' ').filter(Boolean);
    return clean(ids.map(function (id) {
      var x = byId(el, id);
      if (!x || vis(x) !== shownOnly) return '';
      return textOf(x);
    }).join(' '));
  }
  function labelledBy(el) { return labelledByOf(el, true) || labelledByOf(el, false); }
  // Round 8 (B5): the label the user sees: visible text it is labelled by, or a visible
  // `<label>` for it or around it.
  function seenLabel(el) {
    var t = labelledByOf(el, true);
    if (t) return t;
    if (el.labels && el.labels.length) {
      t = clean(Array.prototype.filter.call(el.labels, vis).map(textOf).join(' '));
      if (t) return t;
    }
    if (el.id && !(el.labels && el.labels.length)) {
      var r = el.getRootNode();
      var l = r && r.querySelector ? r.querySelector('label[for="' + CSS.escape(el.id) + '"]') : null;
      if (l && vis(l)) { t = textOf(l); if (t) return t; }
    }
    var w = el.closest('label');
    if (w && vis(w)) { t = textOf(w); if (t) return t; }
    return '';
  }
  // What only assistive tech hears: `aria-label`, or text it is labelled by that is hidden.
  function spokenLabel(el) {
    return clean(el.getAttribute('aria-label')) || labelledByOf(el, false);
  }
  // Fields whose seen label differs from what only a screen reader hears (round 8).
  var differs = typeof Set === 'function' ? new Set() : null;
  function pickLabel(el, seen) {
    var spoken = spokenLabel(el);
    if (seen && spoken && norm(seen) !== norm(spoken) && differs) differs.add(el);
    return seen || spoken;
  }
  // The control's own label (no positional guessing): the seen one first.
  function ownLabel(el) {
    return pickLabel(el, seenLabel(el));
  }
  var CONTROL = 'input:not([type=hidden]),select,textarea,[role=combobox],[role=checkbox],[role=radio]';
  // The nearest text before `el` that does not belong to another control.
  function precedingText(el) {
    var node = el;
    for (var depth = 0; depth < 4 && node; depth++) {
      for (var s = node.previousSibling; s; s = s.previousSibling) {
        if (s.nodeType === 3) { var tt = clean(s.data); if (tt) return tt.slice(-200); continue; }
        if (s.nodeType !== 1 || hiddenStyle(s)) continue;
        if (s.tagName === 'BUTTON' || s.getAttribute('role') === 'button' || /^(SCRIPT|STYLE|TEMPLATE)$/.test(s.tagName)) continue;
        if (s.matches(CONTROL) || s.querySelector(CONTROL)) return '';
        if (s.tagName === 'LABEL' && s.htmlFor && s.htmlFor !== el.id) return '';
        var t = textOf(s);
        if (t) return t.slice(-200);
      }
      node = node.parentNode;
      if (!node || node.nodeType !== 1 || /^(FORM|BODY|FIELDSET|HTML)$/.test(node.tagName)) break;
    }
    return '';
  }
  function fieldLabel(el) {
    return ownLabel(el) || clean(el.getAttribute('placeholder')) || clean(el.getAttribute('title')) || precedingText(el);
  }
  function common(els) {
    var anc = els[0].parentElement;
    while (anc && !els.every(function (e) { return anc.contains(e); })) anc = anc.parentElement;
    return anc;
  }
  function groupLabel(els) {
    var t;
    var g = els[0].closest('fieldset,[role=radiogroup],[role=group]');
    if (g && els.every(function (e) { return g.contains(e); })) {
      if (g.tagName === 'FIELDSET') {
        var lg = g.querySelector('legend');
        if (lg) { t = textOf(lg); if (t) return t; }
      }
      t = labelledBy(g) || clean(g.getAttribute('aria-label'));
      if (t) return t;
    }
    var anc = common(els);
    if (!anc) return '';
    var start = els[0];
    while (start.parentElement && start.parentElement !== anc) start = start.parentElement;
    return precedingText(start);
  }
  function optionLabel(el) {
    if (el.getAttribute('role')) return pickLabel(el, labelledByOf(el, true) || textOf(el));
    return ownLabel(el) || clean(el.value);
  }

  // Round 8: a proxy the user sees for a box or a file input (its label, a wrapping label, the
  // file input's container): rendered, not transparent, not clipped away, not far off-screen.
  function proxySeen(n) {
    return !!n && vis(n) && !transparent(n) && !clippedAway(n) && !farAway(n);
  }
  function shown(el, kind, widget) {
    if (vis(el)) {
      if (kind === 'text' || kind === 'textarea' || kind === 'select') return !trap(el) && !concealed(el, widget);
      if (!concealed(el, widget)) return true;
    }
    if (kind === 'checkbox' || kind === 'radio' || kind === 'file') {
      var ls = el.labels || [];
      for (var i = 0; i < ls.length; i++) if (proxySeen(ls[i]) && reachable(ls[i])) return true;
      var w = el.closest('label');
      if (w && proxySeen(w) && reachable(w)) return true;
      if (kind === 'file' && proxySeen(el.parentElement)) return true;
    }
    return false;
  }

  function fnv(s) {
    var h = 0x811c9dc5;
    for (var i = 0; i < s.length; i++) { h ^= s.charCodeAt(i); h = Math.imul(h, 0x01000193) >>> 0; }
    return h >>> 0;
  }

  function listboxOf(el) {
    var id = el.getAttribute('aria-controls') || el.getAttribute('aria-owns');
    var lb = id ? byId(el, id) : null;
    if (!lb && el.parentElement) lb = el.parentElement.querySelector('[role=listbox]');
    return lb;
  }

  function keysFor(name, id, el) {
    var keys = [];
    function add(k) { if (k && keys.indexOf(k) < 0) keys.push(k); }
    add(name); add(id);
    var n = name.replace(/\[\]$/, '');
    add(n);
    var m = n.match(/^job_application\[([a-z_]+)\]$/);
    if (m) add(m[1]);
    m = n.match(/^job_application\[answers_attributes\]\[(\d+)\]/);
    if (m) {
      var scope = el.form || el.ownerDocument;
      var q = scope.querySelector('input[name="job_application[answers_attributes][' + m[1] + '][question_id]"]');
      if (q && q.value) add('question_' + q.value);
    }
    return keys;
  }

  function collect() {
    var raw = [];
    function consider(el, path) {
      var tag = el.tagName, kind = null, widget = 'native', role = el.getAttribute('role'), sub = '';
      if (tag === 'INPUT') {
        // The control the browser renders (`type` as the element reports it): an unknown type
        // attribute is a text field, whatever its text.
        var type = String(el.type || 'text').toLowerCase();
        if (type === 'hidden') return;
        if (type === 'submit' || type === 'button' || type === 'reset' || type === 'image') kind = 'button';
        else if (type === 'checkbox') kind = 'checkbox';
        else if (type === 'radio') kind = 'radio';
        else if (type === 'file') kind = 'file';
        else {
          kind = 'text';
          if (type === 'password') sub = 'password';
          else if (type === 'date' || type === 'datetime-local' || type === 'month') sub = 'date';
          else if (DATE_HINT.test(clean(el.getAttribute('placeholder')))) sub = 'date';
        }
      } else if (tag === 'TEXTAREA') kind = 'textarea';
      else if (tag === 'SELECT') kind = 'select';
      else if (tag === 'BUTTON') {
        // A button that opens a listbox is a custom select.
        if (role === 'combobox' || el.getAttribute('aria-haspopup') === 'listbox') { kind = 'select'; widget = 'combobox'; }
        else kind = 'button';
      }
      else if (role === 'combobox') { kind = 'select'; widget = 'combobox'; }
      else if (role === 'checkbox') { kind = 'checkbox'; widget = 'aria'; }
      else if (role === 'radio') { kind = 'radio'; widget = 'aria'; }
      else if (role === 'button') kind = 'button';
      else if (tag === 'A' && el.hasAttribute('href') && !role) kind = 'link';
      if (!kind) return;
      var off = !!el.disabled || el.getAttribute('aria-disabled') === 'true';
      // Fields that cannot be used are not listed; buttons and links are, with their state.
      if (off && kind !== 'button' && kind !== 'link') return;
      if (kind === 'button' && !off && el.matches(':disabled')) off = true;
      if (kind === 'link') { if (!vis(el) || trap(el) || !clean(el.textContent || el.getAttribute('aria-label'))) return; }
      else if (kind === 'button') { if (!vis(el) || transparent(el) || farAway(el)) return; }
      else if (!shown(el, kind, widget)) return;
      raw.push({ el: el, kind: kind, widget: widget, path: path, sub: sub, off: off });
    }
    function walk(root, path) {
      var all = root.querySelectorAll('*');
      var fi = 0;
      for (var i = 0; i < all.length; i++) {
        var el = all[i];
        consider(el, path);
        if (el.shadowRoot) walk(el.shadowRoot, path + '>' + (el.id || el.tagName.toLowerCase()));
        if (el.tagName === 'IFRAME' || el.tagName === 'FRAME') {
          var idx = fi++, d = null;
          try { d = el.contentDocument; } catch (e) { d = null; }
          if (d && d.documentElement && vis(el)) walk(d, path + '/' + (el.getAttribute('name') || el.id || idx));
        }
      }
    }
    walk(document, '');

    // Group radios (and same-named checkboxes) into one field each.
    function groupKey(r) {
      var el = r.el;
      if (r.widget === 'aria') {
        var g = el.closest('[role=radiogroup],[role=group]');
        return g ? g : null;
      }
      if (!el.name) return null;
      var forms = el.ownerDocument.forms, fidx = -1;
      for (var i = 0; i < forms.length; i++) if (forms[i] === el.form) fidx = i;
      return r.path + '|' + fidx + '|' + el.name;
    }
    var counts = new Map();
    raw.forEach(function (r) {
      if (r.kind !== 'radio' && r.kind !== 'checkbox') return;
      var k = groupKey(r);
      if (k !== null) counts.set(k, (counts.get(k) || 0) + 1);
    });
    var entries = [], groups = new Map();
    raw.forEach(function (r) {
      var k = (r.kind === 'radio' || r.kind === 'checkbox') ? groupKey(r) : null;
      var grouped = k !== null && (r.kind === 'radio' || counts.get(k) > 1);
      if (grouped) {
        var g = groups.get(k);
        if (g) { g.els.push(r.el); return; }
        g = { kind: r.kind, widget: r.widget, path: r.path, els: [r.el], group: true, sub: '', off: false };
        groups.set(k, g);
        entries.push(g);
        return;
      }
      entries.push({ kind: r.kind, widget: r.widget, path: r.path, els: [r.el], group: false, sub: r.sub, off: r.off });
    });

    var seen = {};
    entries.forEach(function (e) {
      var el = e.els[0];
      var label = '', required = false, options = [], optionEls = [], value = '', rawv = [];
      var name = clean(el.getAttribute('name')), id = el.id || '';
      if (e.kind === 'button' || e.kind === 'link') {
        // The visible text, unless it is only a symbol (`×`): then the accessible name.
        var txt = textOf(el);
        label = (WORDY.test(txt) ? txt : '') || clean(el.getAttribute('aria-label')) || clean(el.value) || clean(el.getAttribute('title')) || txt;
      } else if (e.group) {
        label = groupLabel(e.els);
        optionEls = e.els.slice();
        options = optionEls.map(optionLabel);
        e.els.forEach(function (x, i) {
          var on = e.widget === 'aria' ? x.getAttribute('aria-checked') === 'true' : x.checked;
          if (on) { rawv.push(clean(x.value || x.getAttribute('data-value') || options[i])); value += (value ? ' | ' : '') + options[i]; }
          if (x.required || x.getAttribute('aria-required') === 'true') required = true;
        });
        var gEl = el.closest('fieldset,[role=radiogroup],[role=group]');
        if (gEl && gEl.getAttribute('aria-required') === 'true') required = true;
        if (e.widget === 'aria' && !name) {
          var gg = el.closest('[role=radiogroup],[role=group]');
          if (gg) { name = clean(gg.getAttribute('data-name')); id = gg.id || ''; }
        }
      } else if (e.kind === 'checkbox') {
        label = e.widget === 'aria'
          ? (pickLabel(el, labelledByOf(el, true) || textOf(el)) || precedingText(el))
          : (ownLabel(el) || precedingText(el));
        var on = e.widget === 'aria' ? el.getAttribute('aria-checked') === 'true' : el.checked;
        value = on ? 'true' : '';
        if (on) rawv.push(clean(el.value));
        required = el.required || el.getAttribute('aria-required') === 'true';
      } else if (e.kind === 'select' && e.widget === 'combobox') {
        label = ownLabel(el) || precedingText(el);
        var lb = listboxOf(el);
        optionEls = lb ? Array.prototype.slice.call(lb.querySelectorAll('[role=option]')) : [];
        options = optionEls.map(textOf);
        var hidden = el.parentElement ? el.parentElement.querySelector('input[type=hidden]') : null;
        if (!name && hidden) name = clean(hidden.getAttribute('name'));
        optionEls.forEach(function (o, i) {
          if (o.getAttribute('aria-selected') === 'true') { value = options[i]; rawv.push(clean(o.getAttribute('data-value') || options[i])); }
        });
        if (!value && hidden && hidden.value) {
          rawv.push(hidden.value);
          optionEls.forEach(function (o, i) { if (clean(o.getAttribute('data-value')) === hidden.value) value = options[i]; });
          if (!value) value = hidden.value;
        }
        required = el.getAttribute('aria-required') === 'true';
      } else {
        label = fieldLabel(el);
        required = !!el.required || el.getAttribute('aria-required') === 'true';
        if (e.kind === 'select') {
          for (var i = 0; i < el.options.length; i++) {
            var o = el.options[i];
            if (o.value === '') continue;
            options.push(clean(o.text));
            optionEls.push(o);
            if (o.selected) { value += (value ? ' | ' : '') + clean(o.text); rawv.push(o.value); }
          }
        } else if (e.kind === 'file') {
          value = Array.prototype.map.call(el.files || [], function (f) { return f.name; }).join(' | ');
        } else {
          value = el.value;
        }
      }
      var s = stripReq(label);
      label = s.text;
      var control = e.kind === 'button' || e.kind === 'link';
      if (s.req && !control) required = true;
      var key = e.path + '|' + e.kind + '|' + (name || id || label);
      var n = (seen[key] = (seen[key] || 0) + 1);
      var ref = (control ? 'b' : 'f') + fnv(key + '#' + n).toString(36);
      e.ref = ref;
      e.out = {
        fieldRef: ref, label: label, name: name,
        kind: control ? 'other' : e.kind,
        required: required, options: options, value: value,
        id: id, keys: keysFor(name, id, el), raw: rawv,
        labelDiffers: !!(differs && differs.has(el))
      };
      e.optionEls = optionEls;
    });
    return entries;
  }

  // ---- acting ----
  function truthy(v) { return /^(true|yes|y|1|on|checked|x)$/i.test(clean(v)); }
  function pick(e, v) {
    var n = norm(v);
    for (var i = 0; i < e.out.options.length; i++) if (norm(e.out.options[i]) === n) return i;
    for (var j = 0; j < e.optionEls.length; j++) {
      var o = e.optionEls[j];
      var ov = o.value !== undefined && o.tagName !== 'LI' && o.tagName !== 'DIV' ? o.value : o.getAttribute('data-value');
      if (norm(ov) === n) return j;
    }
    return -1;
  }
  function fire(el, type, init) {
    var w = win(el);
    var ev = type === 'input' && typeof w.InputEvent === 'function'
      ? new w.InputEvent('input', Object.assign({ bubbles: true, composed: true }, init || {}))
      : new w.Event(type, { bubbles: true, composed: true });
    el.dispatchEvent(ev);
  }
  function setNative(el, v) {
    var w = win(el);
    var proto = el.tagName === 'TEXTAREA' ? w.HTMLTextAreaElement.prototype : w.HTMLInputElement.prototype;
    var d = Object.getOwnPropertyDescriptor(proto, 'value');
    el.focus();
    d.set.call(el, v);
    fire(el, 'input', { inputType: 'insertReplacementText', data: v });
    fire(el, 'change');
    el.blur();
  }
  function setSelect(el, e, v) {
    var w = win(el);
    if (el.multiple) {
      var parts = String(v).split('|').map(norm).filter(Boolean);
      var want = e.optionEls.map(function (o) { return parts.indexOf(norm(o.text)) >= 0 || parts.indexOf(norm(o.value)) >= 0; });
      if (want.filter(Boolean).length !== parts.length) return { error: 'nooption' };
      el.focus();
      e.optionEls.forEach(function (o, i) { o.selected = want[i]; });
    } else {
      var i = pick(e, v);
      if (i < 0) return { error: 'nooption' };
      var d = Object.getOwnPropertyDescriptor(w.HTMLSelectElement.prototype, 'selectedIndex');
      el.focus();
      d.set.call(el, e.optionEls[i].index);
    }
    fire(el, 'input');
    fire(el, 'change');
    el.blur();
    return { done: true };
  }
  function plan(e, v) {
    var el = e.els[0];
    // Passwords are typed by the user, never by the host.
    if (e.sub === 'password') return { error: 'password' };
    if (e.kind === 'button' || e.kind === 'link') return { error: 'notsettable' };
    if (e.kind === 'file') return { file: true };
    if (e.kind === 'select' && e.widget === 'combobox') {
      // `Category > Option` for a nested picker: the first level must be offered.
      var whole = pick(e, v) >= 0;
      var first = String(v).split(' > ')[0];
      if (!whole && pick(e, first) < 0 && e.optionEls.length) return { error: 'nooption' };
      return { combobox: true, whole: whole };
    }
    if (e.kind === 'select') return setSelect(el, e, v);
    if (e.kind === 'text' || e.kind === 'textarea') { setNative(el, String(v)); return { done: true }; }
    if (e.kind === 'radio') {
      var i = pick(e, v);
      if (i < 0) return { error: 'nooption' };
      var x = e.els[i];
      var on = e.widget === 'aria' ? x.getAttribute('aria-checked') === 'true' : x.checked;
      return { clicks: on ? [] : [i] };
    }
    if (e.kind === 'checkbox' && e.group) {
      var parts = String(v).split('|').map(clean).filter(Boolean);
      var idx = parts.map(function (p) { return pick(e, p); });
      if (idx.indexOf(-1) >= 0) return { error: 'nooption' };
      var clicks = [];
      e.els.forEach(function (x, j) {
        var on = e.widget === 'aria' ? x.getAttribute('aria-checked') === 'true' : x.checked;
        if (on !== (idx.indexOf(j) >= 0)) clicks.push(j);
      });
      return { clicks: clicks };
    }
    if (e.kind === 'checkbox') {
      var want = truthy(v) || (norm(v) !== '' && norm(v) === norm(e.out.label));
      var cur = e.out.value === 'true';
      return { clicks: want === cur ? [] : [-1] };
    }
    return { error: 'notsettable' };
  }

  function box(el) { var r = el.getBoundingClientRect(); return r.width >= 1 && r.height >= 1; }
  function clickTarget(el) {
    if (vis(el) && box(el)) return el;
    var ls = el.labels || [];
    for (var i = 0; i < ls.length; i++) if (vis(ls[i]) && box(ls[i])) return ls[i];
    var w = el.closest('label');
    if (w && vis(w) && box(w)) return w;
    return null;
  }
  function pointOf(t, el) {
    var chain = [], w = win(t);
    while (w.frameElement) { chain.unshift(w.frameElement); w = w.parent; }
    chain.forEach(function (fe) { fe.scrollIntoView({ block: 'center', inline: 'nearest', behavior: 'instant' }); });
    t.scrollIntoView({ block: 'center', inline: 'nearest', behavior: 'instant' });
    var r = t.getBoundingClientRect();
    var cx = r.left + r.width / 2, cy = r.top + r.height / 2;
    var root = t.getRootNode();
    var hit = root && root.elementFromPoint ? root.elementFromPoint(cx, cy) : t.ownerDocument.elementFromPoint(cx, cy);
    var hitLabel = hit && hit.closest ? hit.closest('label') : null;
    var ok = !!hit && (hit === t || t.contains(hit) || hit === el || (hitLabel !== null && hitLabel.control === el));
    var x = cx, y = cy;
    w = win(t);
    while (w.frameElement) {
      var fe = w.frameElement, fr = fe.getBoundingClientRect(), cs = w.parent.getComputedStyle(fe);
      x += fr.left + fe.clientLeft + (parseFloat(cs.paddingLeft) || 0);
      y += fr.top + fe.clientTop + (parseFloat(cs.paddingTop) || 0);
      w = w.parent;
    }
    return { x: x, y: y, ok: ok, hidden: document.visibilityState !== 'visible' };
  }
  function point(e, i) {
    var el = i >= 0 ? e.optionEls[i] || e.els[i] : e.els[0];
    if (!el) return { error: 'nosuch' };
    var t = clickTarget(el);
    if (!t) return { error: 'hidden' };
    return pointOf(t, el);
  }
  function optionPoint(e, v) {
    var lb = listboxOf(e.els[0]);
    var opts = lb ? Array.prototype.slice.call(lb.querySelectorAll('[role=option]')) : [];
    if (!opts.length) {
      opts = Array.prototype.slice.call(e.els[0].ownerDocument.querySelectorAll('[role=option]'));
    }
    var allOpts = opts;
    opts = opts.filter(function (o) { return vis(o) && box(o); });
    if (!opts.length) return { error: 'closed' };
    var n = norm(v);
    function same(o) { return norm(textOf(o)) === n || norm(o.getAttribute('data-value')) === n; }
    var hit = opts.filter(function (o) { return norm(textOf(o)) === n; })[0]
      || opts.filter(function (o) { return norm(o.getAttribute('data-value')) === n; })[0];
    if (!hit) {
      // A nested option not shown yet: point at the option that opens its group.
      var hidden = allOpts.filter(function (o) { return !(vis(o) && box(o)) && same(o); })[0];
      var g = hidden ? hidden.closest('[role=group]') : null;
      var opener = null;
      if (g) {
        var r = g.getRootNode();
        if (g.id && r.querySelector) opener = r.querySelector('[role=option][aria-controls="' + CSS.escape(g.id) + '"],[role=option][aria-owns="' + CSS.escape(g.id) + '"]');
        if (!opener && g.previousElementSibling && g.previousElementSibling.getAttribute('role') === 'option') opener = g.previousElementSibling;
        if (!opener && g.parentElement) opener = g.parentElement.closest('[role=option]');
      }
      if (opener && vis(opener) && box(opener)) {
        var p = pointOf(opener, opener);
        p.expand = true;
        return p;
      }
      return { error: 'nooption' };
    }
    return pointOf(hit, hit);
  }
  function fileState(e) {
    var el = e.els[0];
    var names = Array.prototype.map.call(el.files || [], function (f) { return f.name; });
    var shownName = false;
    if (names.length) {
      var n = el.parentElement;
      for (var d = 0; d < 4 && n; d++, n = n.parentElement) {
        if (textOf(n).indexOf(names[0]) >= 0) { shownName = true; break; }
      }
    }
    return { names: names, shown: shownName };
  }

  // ---- the step outline (round 3) ----
  function cut(s, n) { return clean(s).slice(0, n || 200); }
  var HEADS = 'h2,h3,h4,h5,h6,legend,[role=heading]';
  // The page and every same-origin frame it shows.
  function docsOf() {
    var out = [];
    function add(d, path) {
      out.push({ doc: d, path: path });
      var fs = d.querySelectorAll('iframe,frame');
      for (var i = 0; i < fs.length; i++) {
        var cd = null;
        try { cd = fs[i].contentDocument; } catch (x) { cd = null; }
        if (cd && cd.documentElement && vis(fs[i])) add(cd, path + '/' + (fs[i].getAttribute('name') || fs[i].id || i));
      }
    }
    add(document, '');
    return out;
  }
  function eachIn(ds, sel, fn) {
    ds.forEach(function (d) { Array.prototype.forEach.call(d.doc.querySelectorAll(sel), fn); });
  }
  function progressOf(t) {
    var m = String(t || '').match(/\bstep\s+(\d{1,2})\s*(?:of|\/)\s*(\d{1,2})\b/i);
    if (!m) return null;
    var x = +m[1], y = +m[2];
    return x >= 1 && y >= x && y <= 50 ? [x, y] : null;
  }
  // The section heading a field sits under (a legend, a labelled group or region, or a
  // heading that opens its container), skipping one that only repeats the field's label.
  function groupOf(el, label) {
    for (var n = el.parentElement; n && n.nodeType === 1; n = n.parentElement) {
      if (/^(FORM|BODY|HTML)$/.test(n.tagName)) break;
      var t = '';
      if (n.tagName === 'FIELDSET') { var lg = n.querySelector(':scope > legend'); if (lg) t = textOf(lg); }
      var role = n.getAttribute('role');
      if (!t && (role === 'group' || role === 'region' || n.tagName === 'SECTION')) t = labelledBy(n) || clean(n.getAttribute('aria-label'));
      if (!t) {
        var f = n.firstElementChild;
        if (f && !f.contains(el) && f.matches('h1,h2,h3,h4,h5,h6,[role=heading]') && vis(f)) t = textOf(f);
      }
      t = stripReq(t).text;
      if (t && norm(t) !== norm(label)) return t;
    }
    // No container says: the nearest heading before it, inside its form.
    for (var m = el, d = 0; m && d < 6; m = m.parentElement, d++) {
      if (/^(FORM|BODY|HTML)$/.test(m.tagName)) break;
      for (var s = m.previousElementSibling; s; s = s.previousElementSibling) {
        var h = s.matches('h2,h3,h4,h5,h6,[role=heading]') ? s : null;
        if (!h) { var hs = s.querySelectorAll('h2,h3,h4,h5,h6,[role=heading]'); h = hs.length ? hs[hs.length - 1] : null; }
        if (h && vis(h)) {
          var ht = stripReq(textOf(h)).text;
          if (ht && norm(ht) !== norm(label)) return ht;
        }
      }
    }
    return '';
  }
  // Text with a space at every element boundary (a header's links do not run together).
  function looseText(node) {
    var out = '';
    function walk(n) {
      if (n.nodeType === 3) { out += n.data; return; }
      if (n.nodeType !== 1 || /^(SCRIPT|STYLE|TEMPLATE|NOSCRIPT|SELECT|TEXTAREA|INPUT|BUTTON)$/.test(n.tagName) || hiddenStyle(n)) return;
      out += ' ';
      for (var c = n.firstChild; c; c = c.nextSibling) walk(c);
      out += ' ';
    }
    walk(node);
    return clean(out);
  }
  function repeaterKind(t) {
    t = norm(t);
    if (/experience|employment|work history|employer/.test(t)) return 'experience';
    if (/education|school|degree/.test(t)) return 'education';
    if (/language/.test(t)) return 'language';
    if (/website|links?\b|social|url|portfolio/.test(t)) return 'website';
    return 'other';
  }
  // Repeaters: a section holding an `Add` control; its rows are the blocks that each hold one
  // `Delete`/`Remove` control (hidden template rows are not rendered, so they do not count).
  function repeatersOf(entries) {
    var ctrls = entries.filter(function (x) { return x.kind === 'button' || x.kind === 'link'; });
    var fields = entries.filter(function (x) { return x.kind !== 'button' && x.kind !== 'link'; });
    var out = [], secs = [];
    ctrls.forEach(function (c) {
      if (!/^\+?\s*add\b/i.test(c.out.label)) return;
      var sec = null;
      for (var n = c.els[0].parentElement, d = 0; n && d < 6; n = n.parentElement, d++) {
        if (/^(FORM|BODY|HTML)$/.test(n.tagName)) break;
        var f = n.firstElementChild;
        if (n.matches('fieldset,section,[role=group],[role=region]') || (f && f.matches(HEADS))) { sec = n; break; }
      }
      if (!sec || secs.indexOf(sec) >= 0) return;
      secs.push(sec);
      var hEl = null, hs = sec.querySelectorAll(HEADS);
      for (var i = 0; i < hs.length; i++) if (vis(hs[i])) { hEl = hs[i]; break; }
      var heading = stripReq(hEl ? textOf(hEl) : '').text || c.out.label.replace(/^\+?\s*add\s*(another\s*)?/i, '');
      var dels = ctrls.filter(function (x) { return /^(delete|remove)\b/i.test(x.out.label) && sec.contains(x.els[0]); });
      var rows = dels.map(function (x) {
        var r = x.els[0];
        while (r.parentElement && r.parentElement !== sec) {
          var p = r.parentElement, k = 0;
          dels.forEach(function (y) { if (p.contains(y.els[0])) k++; });
          if (k > 1) break;
          r = p;
        }
        return r;
      });
      if (!rows.length && fields.some(function (x) { return sec.contains(x.els[0]); })) rows = [sec];
      var rid = 'rp' + fnv(c.path + '|' + heading + '#' + out.length).toString(36);
      fields.forEach(function (x) {
        if (x.rep) return;
        for (var j = 0; j < rows.length; j++) if (rows[j].contains(x.els[0])) { x.rep = rid; x.row = j; break; }
      });
      out.push({
        id: rid, heading: cut(heading), kind: repeaterKind(heading + ' ' + c.out.label),
        rows: rows.length, addRef: c.ref,
        deleteRefs: dels.map(function (x) { return x.ref; })
      });
    });
    return out;
  }
  function stepKind(x) {
    if (x.kind === 'text') return x.sub || 'text';
    if (x.kind === 'select') return x.widget === 'combobox' ? 'combobox' : 'select';
    return x.kind;
  }
  function step(entries) {
    var ds = docsOf();
    var headings = [];
    eachIn(ds, 'h1,h2,h3,[role=heading],[data-step-title]', function (h) {
      if (!vis(h)) return;
      var t = cut(textOf(h));
      if (t && headings.indexOf(t) < 0 && headings.length < 12) headings.push(t);
    });
    var progress = null;
    eachIn(ds, '[data-progress],[role=progressbar],[aria-valuetext],[aria-label]', function (el) {
      if (progress || !vis(el)) return;
      progress = progressOf(el.getAttribute('aria-valuetext')) || progressOf(el.getAttribute('aria-label'));
      if (!progress && (el.hasAttribute('data-progress') || el.getAttribute('role') === 'progressbar')) progress = progressOf(textOf(el));
    });
    ds.forEach(function (d) { if (!progress && d.doc.body) progress = progressOf(d.doc.body.innerText); });

    var reps = repeatersOf(entries);
    var fields = [], controls = [];
    entries.forEach(function (x) {
      if (x.kind === 'button' || x.kind === 'link') return;
      var o = x.out;
      fields.push({
        fieldRef: o.fieldRef, label: o.label, name: o.name, kind: stepKind(x), required: o.required,
        options: o.options, value: o.value, group: cut(groupOf(x.els[0], o.label)),
        repeater: x.rep || null, row: x.rep ? x.row : null, labelDiffers: o.labelDiffers
      });
    });
    ['button', 'link'].forEach(function (k) {
      entries.forEach(function (x) {
        if (x.kind !== k) return;
        var el = x.els[0];
        controls.push({ fieldRef: x.ref, label: cut(x.out.label), enabled: !x.off, inForm: !!(el.form || el.closest('form,[role=form]')) });
      });
    });

    var errors = [], banners = [], taken = [];
    function takenBy(el) { return taken.some(function (t) { return t !== el && t.contains(el); }); }
    function put(list, el, max) {
      if (!vis(el) || takenBy(el)) return;
      var t = cut(list === banners ? looseText(el) : textOf(el));
      if (!t) return;
      taken.push(el);
      if (list.indexOf(t) < 0 && list.length < max) list.push(t);
    }
    eachIn(ds, '[role=alert],.error,.errors,.field-error,.error-message,.invalid-feedback,[data-error]', function (el) {
      var inForm = !!el.closest('form,[role=form]');
      if (el.getAttribute('role') === 'alert' && !inForm && !/error/i.test(el.className || '')) put(banners, el, 20);
      else put(errors, el, 20);
    });
    eachIn(ds, '[role=status],[role=banner],header,[aria-live],.banner,[data-banner]', function (el) { put(banners, el, 20); });
    // Table rows (an applications list): `cell · cell · cell`.
    var rows = 0;
    eachIn(ds, 'tr,[role=row]', function (tr) {
      if (rows >= 40 || !vis(tr)) return;
      var cells = Array.prototype.filter.call(tr.children, function (c) { return /^(TD)$/.test(c.tagName) || /^(cell|gridcell)$/.test(c.getAttribute('role') || ''); });
      if (!cells.length) return;
      var t = cells.map(textOf).filter(Boolean).join(' · ');
      if (t) { banners.push(cut(t)); rows++; }
    });

    var busy = false;
    eachIn(ds, '[aria-busy=true],[role=progressbar],.spinner,.loading,[data-loading]', function (el) {
      if (busy || !vis(el)) return;
      // A progress bar with a value is the step indicator, not a spinner.
      if (el.getAttribute('role') === 'progressbar' && el.hasAttribute('aria-valuenow') && el.getAttribute('aria-busy') !== 'true') return;
      busy = true;
    });
    var hasPassword = false;
    eachIn(ds, 'input[type=password]', function (el) { if (vis(el) && !el.disabled) hasPassword = true; });
    var captcha = false;
    eachIn(ds, 'iframe', function (f) {
      var s = ((f.getAttribute('src') || '') + ' ' + (f.getAttribute('title') || '')).toLowerCase();
      if (/recaptcha|hcaptcha|turnstile|captcha|challenge/.test(s) && !/size=invisible/.test(s) && vis(f) && box(f)) captcha = true;
    });
    eachIn(ds, '.g-recaptcha,.h-captcha,.cf-turnstile,[data-sitekey],[data-captcha]', function (el) {
      if (vis(el) && box(el) && el.getAttribute('data-size') !== 'invisible') captcha = true;
    });
    return {
      url: location.href, title: document.title, headings: headings, progress: progress,
      fields: fields.slice(0, 200), controls: controls.slice(0, 80), repeaters: reps,
      errors: errors, busy: busy, hasPassword: hasPassword, captcha: captcha, banners: banners
    };
  }

  var entries = collect();
  if (op === 'outline') {
    // As before round 3: no links, no disabled controls.
    return {
      url: location.href, title: document.title,
      fields: entries.filter(function (x) { return x.kind !== 'link' && !x.off; }).map(function (x) { return x.out; })
    };
  }
  if (op === 'step') return step(entries);
  var e = null;
  for (var i = 0; i < entries.length; i++) if (entries[i].ref === a) { e = entries[i]; break; }
  if (!e) return { error: 'nosuch' };
  if (op === 'isControl') return (e.kind === 'button' || e.kind === 'link') ? { ok: true } : { error: 'field' };
  if (op === 'elem') return e.els[0];
  if (op === 'plan') return plan(e, b);
  if (op === 'point') return point(e, b);
  if (op === 'optionPoint') return optionPoint(e, b);
  if (op === 'file') return fileState(e);
  return { error: 'op' };
})
