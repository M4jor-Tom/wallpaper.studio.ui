// The only saved patch state is the hidden cables field. Mapping math and
// whole-scene validation stay on the preview route; inputs here edit a draft.
document.addEventListener('DOMContentLoaded', () => {
  const $ = id => document.getElementById(id);
  const source = $('source'), socket = $('socket'), mapping = $('mapping');
  const stage = $('stage'), simulation = $('simulation');
  const states = ['ON_BATTERY', 'PLUGGED', 'NO_BATTERY'];
  const cables = JSON.parse($('cables').value);
  // Keep the generator XML intact; htmx swaps only the status fragments.
  stage.addEventListener('htmx:beforeSwap', ({detail}) => {
    const marker = '<!--preview-status-->';
    const boundary = detail.serverResponse.indexOf(marker);
    if (boundary < 0) return;
    const svg = detail.serverResponse.slice(0, boundary).trim();
    if (svg) updateWallpaper(svg);
    detail.serverResponse = detail.serverResponse.slice(boundary + marker.length);
  });
  // Read the generated gate on the row, not visibility of its workspace:
  // Patch Bay still submits Design. Read-only numbers skip native validation
  // but, unlike disabled inputs, keep their draft on full-page POSTs.
  const controls = $('controls');
  function syncDesignValidity() {
    for (const input of controls.querySelectorAll('input[type=number]')) {
      input.readOnly = getComputedStyle(input.closest('[data-field]')).display === 'none';
    }
  }
  controls.addEventListener('change', syncDesignValidity);
  syncDesignValidity();
  let draft;
  const allSockets = [...socket.options];
  const consumers = new Map(allSockets.map(opt => [opt.value, JSON.parse(opt.dataset.consumers)]));
  function possible([path, when], active) {
    if (consumers.has(path) && !active.has(path)) return false;
    const fields = socket.form.elements, control = fields.namedItem(path);
    let design = control.value || active.get(path)?.dataset.default;
    if (when === 'On') design = control.checked;
    if (when === 'VisibleInk') design += fields.namedItem(path + '.alpha')?.value || '';
    const cable = cables[path], map = cable?.map;
    const values = [design, ...Object.values(cable?.overrides || {}),
      ...(map?.out || map?.stops?.map(s => s.value) || [])];
    return values.some(v => {
      if (when === 'On') return v === true;
      if (when === 'PositiveInteger') return Math.round(Number(v)) > 0;
      if (when === 'VisibleInk') return typeof v === 'string' && v.trim().slice(7) !== '00';
      return v !== when.Not;
    });
  }
  function syncSockets() {
    const selected = socket.selectedOptions[0];
    const active = new Map(allSockets.filter(({dataset: {inactiveWhen}}) =>
      !inactiveWhen || !controls.matches(inactiveWhen)).map(opt => [opt.value, opt]));
    socket.replaceChildren(...[...active.values()].filter(opt => {
      const inputs = consumers.get(opt.value);
      return !inputs.length || inputs.some(input => possible(input, active));
    }));
    if (socket.contains(selected)) selected.selected = true;
    else socket.selectedIndex = 0;
    if (!draft || socket.selectedOptions[0] !== selected) selectCable();
  }
  controls.addEventListener('change', syncSockets);

  function button(parent, text, click) {
    const el = document.createElement('button');
    el.type = 'button'; el.textContent = text; el.onclick = click;
    parent.append(el);
    return el;
  }
  function field(parent, title, el) {
    const label = document.createElement('label');
    label.append(title, el); parent.append(label);
    // An unfinished mapping is not part of a theme or Design export submit.
    el.setAttribute('form', 'unsaved-mapping');
    return el;
  }
  function number(parent, title, value, change, attrs = {}) {
    const el = document.createElement('input');
    Object.assign(el, {type: 'number', required: true, step: 'any', value}, attrs);
    el.oninput = () => { el.setCustomValidity(''); change(el.valueAsNumber); };
    return field(parent, title, el);
  }
  function choice(parent, title, options, value, change) {
    const el = document.createElement('select');
    for (const option of options) el.add(new Option(option, option));
    el.value = value; el.onchange = () => change(el.value);
    return field(parent, title, el);
  }
  function output(parent, title, value, change) {
    const spec = socket.selectedOptions[0].dataset;
    if (spec.kind === 'range') {
      return number(parent, title, value, change, {min: spec.min, max: spec.max, step: spec.step});
    }
    if (spec.kind === 'threshold') {
      return choice(parent, title, spec.choices.split(' '), value, v =>
        change(v === 'true' ? true : v === 'false' ? false : v));
    }
    const el = document.createElement('input');
    const alpha = spec.default.length === 9;
    Object.assign(el, alpha ? {type: 'text', pattern: '#[0-9A-Fa-f]{8}', required: true} : {type: 'color'});
    el.value = value; el.oninput = () => change(el.value);
    return field(parent, title + (alpha ? ' (#RRGGBBAA)' : ''), el);
  }
  function newCable(spec) {
    const kind = spec.kind;
    const values = spec.choices.split(' ').map(v => v === 'false' ? false : v === 'true' ? true : v);
    const map = kind === 'range' ? {kind, out: [+spec.min, +spec.max]} : {
      kind, stops: kind === 'threshold' ? [{at: 0, value: values[0]}, {at: 0.5, value: values[1]}] :
        [{at: 0, value: spec.default}, {at: 1, value: spec.default.length === 9 ? '#ffffffff' : '#ffffff'}]
    };
    const cable = {source: source.value, map};
    if (source.value === 'temperature') cable.bounds = [40, 85];
    if (['upload', 'download'].includes(source.value)) cable.bounds = [0, 100];
    return cable;
  }
  function selectCable() {
    const existing = cables[socket.value];
    draft = existing?.source === source.value ? JSON.parse(JSON.stringify(existing)) : newCable(socket.selectedOptions[0].dataset);
    $('incoming').textContent = existing ? `Connected to ${existing.source}.` : 'Unplugged · uses Design.';
    $('socket-label').textContent = socket.selectedOptions[0].dataset.label;
    $('disconnect').hidden = !existing;
    $('connect').textContent = !existing ? 'Connect' : existing.source === source.value ? 'Update mapping' : 'Replace';
    for (const opt of allSockets) opt.textContent = opt.value + (cables[opt.value] ? ` ← ${cables[opt.value].source}` : '');
    edit();
  }
  function edit() {
    mapping.replaceChildren();
    if (draft.bounds) {
      const temp = source.value === 'temperature';
      const unit = temp ? '°C' : 'Mbit/s';
      const presets = temp ? [[40,85],[30,100]] : [[0,10],[0,100],[0,1000]];
      const names = presets.map(([a,b]) => `${a}–${b} ${unit}`);
      choice(mapping, 'Input preset', ['Custom', ...names], names[presets.findIndex(p => p.every((v,i) => draft.bounds[i] === v))] || 'Custom', name => {
        if (names.includes(name)) { draft.bounds = presets[names.indexOf(name)]; edit(); }
      });
      draft.bounds.forEach((v,i) => number(mapping, `Input ${i ? 'max' : 'min'} (${unit})`, v, n => {
        draft.bounds[i] = n; mapping.querySelector('select').value = 'Custom';
      }));
    }
    const map = draft.map;
    if (map.kind === 'range') {
      map.out.forEach((v,i) => output(mapping, `Output ${i ? 'end' : 'start'}`, v, n => map.out[i] = n));
    } else {
      const ramp = map.kind === 'color_ramp';
      map.stops.forEach((stop,i) => {
        number(mapping, `Stop ${i+1} position (0–1)`, stop.at, n => stop.at = n,
          {min: 0, max: 1, readOnly: !ramp && i === 0});
        output(mapping, `Stop ${i+1} value`, stop.value, v => stop.value = v);
        if (map.stops.length > (ramp ? 2 : 1) && (ramp || i > 0)) {
          button(mapping, `Remove stop ${i+1}`, () => { map.stops.splice(i,1); edit(); });
        }
      });
      button(mapping, 'Add stop', () => {
        const last = map.stops.at(-1), at = last.at < 1 ? 1 : (map.stops.at(-2).at + 1) / 2;
        map.stops.splice(last.at < 1 ? map.stops.length : -1, 0, {at, value: last.value}); edit();
      });
    }
    if (source.value === 'battery') {
      const overrides = draft.overrides ||= {};
      for (const state of states) {
        const check = document.createElement('input'); check.type = 'checkbox'; check.checked = state in overrides;
        field(mapping, `Override ${state}`, check);
        check.onchange = () => {
          if (check.checked) overrides[state] = map.out?.[0] ?? map.stops[0].value;
          else delete overrides[state];
          edit(); mapping.querySelectorAll('input[type=checkbox]')[states.indexOf(state)].focus();
        };
        if (check.checked) output(mapping, `${state} value`, overrides[state], v => overrides[state] = v);
      }
    }
  }
  function save() {
    $('cables').value = JSON.stringify(cables); syncSockets(); selectCable(); refresh();
  }
  $('connect').onclick = () => {
    for (const el of mapping.querySelectorAll('input')) {
      el.setCustomValidity(''); if (!el.reportValidity()) return;
    }
    const bounds = draft.bounds, stops = draft.map.stops;
    const badStop = stops?.findIndex((s,i) => i && s.at <= stops[i-1].at);
    if (bounds && bounds[0] >= bounds[1] || badStop >= 0) {
      const el = badStop >= 0 ? Array.from(mapping.querySelectorAll('input[type=number]')).find(e => e.parentNode.textContent.startsWith(`Stop ${badStop+1} position`)) : mapping.querySelector('input');
      el.setCustomValidity('Input bounds and stop positions must be strictly increasing.'); el.reportValidity(); return;
    }
    cables[socket.value] = draft; save();
  };
  $('disconnect').onclick = () => { delete cables[socket.value]; save(); };
  source.onchange = socket.onchange = selectCable;
  // Preview responses replace #routes, so listen on the stable workspace.
  $('patch').addEventListener('click', event => {
    const path = event.target.closest('button[data-route]')?.dataset.route;
    if (!cables[path] || ![...socket.options].some(opt => opt.value === path)) return;
    source.value = cables[path].source;
    socket.value = path;
    selectCable();
    mapping.querySelector('input, select').focus();
  });

  function simControls() {
    simulation.disabled = simulation.hidden = $('mode').value !== 'simulate';
    $('sim-battery').disabled = $('sim-state').value === 'NO_BATTERY';
  }
  $('mode').onchange = () => {
    if ($('mode').value === 'live') {
      for (const el of simulation.querySelectorAll('input')) el.value = '';
      $('sim-state').value = 'ON_BATTERY';
    }
    simControls(); refresh();
  };
  simulation.oninput = () => { simControls(); refresh(); };
  function refresh() { htmx.trigger(stage, 'patch-preview'); }
  $('views').onchange = refresh;
  syncSockets(); simControls();
  if ($('patch-view').checked) refresh();
  // #stage is also the htmx request owner for user edits. Don't queue polls
  // behind slow renders. Simulated readings refresh only in response to edits.
  setInterval(() => {
    if ($('patch-view').checked && $('mode').value === 'live' &&
        !document.hidden && !stage.classList.contains('htmx-request')) refresh();
  }, 1000);
});
