// The sole producer of svgText is the validated wallpaper-studio-svg renderer. XML parsing
// checks a frame is complete; it is not a sanitizer for arbitrary SVG.
window.updateWallpaper = (() => {
  let lastFrame;

  function sameShape(a, b) {
    if (!a || a.nodeName !== b.nodeName || a.namespaceURI !== b.namespaceURI ||
        a.childNodes.length !== b.childNodes.length) return false;
    for (let x = a.firstChild, y = b.firstChild; x; x = x.nextSibling, y = y.nextSibling) {
      if (!sameShape(x, y)) return false;
    }
    return true;
  }

  function patch(a, b) {
    if (a.nodeType !== Node.ELEMENT_NODE) {
      if (a.nodeValue !== b.nodeValue) a.nodeValue = b.nodeValue;
      return;
    }
    for (const attr of Array.from(a.attributes)) {
      if (!b.hasAttributeNS(attr.namespaceURI, attr.localName)) a.removeAttributeNode(attr);
    }
    for (const attr of b.attributes) {
      if (a.getAttributeNS(attr.namespaceURI, attr.localName) !== attr.value) {
        a.setAttributeNS(attr.namespaceURI, attr.name, attr.value);
      }
    }
    for (let x = a.firstChild, y = b.firstChild; x; x = x.nextSibling, y = y.nextSibling) patch(x, y);
  }

  function reversed(direction, iteration) {
    return direction === 'reverse' || (direction === 'alternate' && iteration % 2 === 1) ||
      (direction === 'alternate-reverse' && iteration % 2 === 0);
  }

  return function updateWallpaper(svgText) {
    if (svgText === lastFrame) return true;
    const doc = new DOMParser().parseFromString(svgText, 'image/svg+xml');
    const next = doc.documentElement;
    if (next.localName !== 'svg' || next.namespaceURI !== 'http://www.w3.org/2000/svg' ||
        doc.querySelector('parsererror')) return false;
    const stage = document.getElementById('stage'), root = stage.firstElementChild;
    if (!sameShape(root, next)) {
      stage.replaceChildren(document.importNode(next, true));
    } else {
      const clocks = new Map(root.getAnimations({subtree:true}).map(a =>
        [a, {time:a.currentTime, timing:a.effect.getTiming()}]));
      patch(root, next);
      // Query again to flush CSS timing changes. Retime only surviving clocks:
      // zero RPM and reduced motion remove animations, never recreate them here.
      for (const a of root.getAnimations({subtree:true})) {
        const was = clocks.get(a);
        if (!was || was.time === null) continue;
        const old = was.timing, now = a.effect.getTiming();
        if (old.duration === now.duration && old.direction === now.direction && old.delay === now.delay) continue;
        if (!(old.duration > 0 && now.duration > 0)) continue;
        const turns = (was.time - old.delay) / old.duration;
        if (turns < 0) continue; // still waiting out a positive start delay
        const iteration = Math.floor(turns);
        let fraction = turns - iteration;
        if (reversed(old.direction, iteration) !== reversed(now.direction, iteration)) fraction = 1 - fraction;
        a.currentTime = now.delay + (iteration + fraction) * now.duration;
      }
    }
    lastFrame = svgText;
    return true;
  };
})();
