// Run on a fresh editor page with and without reduced motion.
async () => {
  const stage = document.querySelector('#stage');
  const assert = (ok, why) => { if (!ok) throw Error(why); };
  const paint = () => new Promise(resolve => requestAnimationFrame(resolve));
  const update = window.updateWallpaper;
  const frames = {};
  for (const [name, rpm] of [['6',6], ['12',12], ['spot',6], ['reverse',12], ['still',0], ['structure',0]]) {
    const body = new URLSearchParams({
      token: document.querySelector('[name=token]').value,
      icon: name === 'structure' ? 'hexatri' : 'punk',
      'icon.punk.rider.spin_rpm': rpm, 'res-custom': '640x360'
    });
    if (name === 'spot') body.set('zine.spot', '#00aabb');
    if (name === 'reverse') body.set('icon.punk.rider.counter_clockwise', 'on');
    const response = await fetch('/preview', {method: 'POST', body});
    const [frame, status] = (await response.text()).split('<!--preview-status-->');
    assert(response.ok && status && frame.includes('</svg>'), 'missing preview ' + name);
    frames[name] = frame.trim();
  }
  update(frames[6]); await paint(); await paint();
  const node = stage.querySelector('.zspin'), spin = () => node.getAnimations()[0];
  if (matchMedia('(prefers-reduced-motion: reduce)').matches) {
    assert(node && !spin(), 'reduced motion on load'); update(frames[12]);
    assert(stage.querySelector('.zspin') === node && !spin(), 'reduced motion after update');
    return 'reduced motion';
  }
  const animation = spin(), progress = () => animation.effect.getComputedTiming().progress;
  assert(animation.effect.getTiming().duration === 10000, 'expected 6 RPM');
  const start = getComputedStyle(node).transform;
  const deadline = performance.now() + 5000;
  while (progress() < 0.1 && performance.now() < deadline) await paint();
  assert(getComputedStyle(node).transform !== start, 'transform did not advance');
  const log = [];
  for (const [name, duration] of [['12',5000], ['6',10000], ['reverse',5000], ['6',10000], ['spot',10000]]) {
    const before = progress(); update(frames[name]);
    assert(stage.querySelector('.zspin') === node, 'spin node replaced');
    assert(spin() === animation, 'CSS animation replaced');
    const timing = animation.effect.getTiming();
    assert(timing.duration === duration, 'wrong duration ' + timing.duration);
    assert((timing.direction === 'reverse') === (name === 'reverse'), 'wrong direction');
    const after = progress();
    log.push(`${name}: ${before.toFixed(4)} -> ${after.toFixed(4)}`);
    assert(Math.abs(after - before) < 0.012, 'phase jumped: ' + log.at(-1));
    await paint(); await paint();
    assert(name === 'reverse' ? progress() < after : progress() > after, 'no continued movement');
  }
  assert(stage.querySelector('[fill="#00aabb"]'), 'spot did not change');
  const changes = new MutationObserver(() => {});
  changes.observe(stage, {subtree:true, childList:true, attributes:true, characterData:true});
  update(frames.spot); update(frames.spot); update(frames.spot.slice(0, -10)); update('<not-svg/>');
  assert(!changes.takeRecords().length && spin() === animation, 'redundant/invalid frame mutated DOM');
  update(frames.still); assert(!stage.querySelector('.zspin') && !node.getAnimations().length, 'zero RPM still spinning');
  changes.takeRecords(); const root = stage.firstElementChild;
  update(frames.structure);
  const edits = changes.takeRecords();
  assert(stage.firstElementChild !== root && edits.length === 1 && edits[0].target === stage, 'structural change not one replacement');
  changes.disconnect(); return log.join('; ');
}
