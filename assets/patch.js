// Only validated, editable designs are saved; never a token or a reading.
document.addEventListener('DOMContentLoaded', () => {
  const $ = id => document.getElementById(id);
  const status = $('draft-status'), key = 'wallpaper.studio.draft.v1';
  const token = $('cfg').elements.token.value;
  function notice(text) {
    status.textContent = text;
    status.hidden = false;
    status.scrollIntoView({block: 'nearest'});
  }
  function openDraft(text) {
    const form = document.createElement('form');
    form.method = 'post'; form.action = '/open';
    for (const [name, value] of [['token', token], ['draft', text]]) {
      const input = document.createElement('input');
      Object.assign(input, {type: 'hidden', name, value});
      form.append(input);
    }
    document.body.append(form);
    form.submit();
  }
  try {
    if (status.dataset.draft) {
      localStorage.setItem(key, status.dataset.draft);
      notice('Draft saved in this browser.');
    } else if (document.body.hasAttribute('data-reopen')) {
      const draft = localStorage.getItem(key);
      if (draft) openDraft(draft);
    }
  } catch {
    notice('Browser storage unavailable. Export an SVG to keep the artwork.');
  }
  $('import-draft').onchange = async event => {
    const file = event.target.files[0];
    if (!file) return;
    event.target.value = ''; // Allow retrying the same file after any rejection.
    if (file.size > 1048576) return notice('Project exceeds 1 MiB.');
    try {
      const text = await file.text();
      const body = new URLSearchParams({token, draft: text, validate: '1'});
      const response = await fetch('/open', {method: 'POST', body});
      if (!response.ok) return notice('Could not open project.');
      const error = await response.text();
      if (error) return notice(`Could not open project: ${error}`);
      // Native form submission expands LF to CRLF. Keep validated JSON within its byte limit.
      openDraft(text.replace(/[\r\n]/g, ' '));
    } catch { notice('Cannot read project.'); }
  };
  const mapping = $('mapping'), dialog = $('patch-dialog');
  const sources = [...$('source').children], allSockets = [...$('socket').children];
  const row = id => $(`output-${id}`).closest('.route-group');
  let source, socket, draft;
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
  // Use scene gates, not workspace or mood visibility. Read-only numbers
  // skip native validation but keep inactive edits on full-page POSTs.
  const controls = $('controls');
  function activeSocket({dataset: {inactiveWhen}}) {
    return !inactiveWhen || !controls.matches(inactiveWhen);
  }
  function syncDesignValidity() {
    for (const opt of allSockets) {
      if (opt.dataset.kind !== 'range') continue;
      $('cfg').elements.namedItem(opt.value).readOnly = !activeSocket(opt);
    }
  }
  controls.addEventListener('invalid', event => {
    // Reveal the first error before the browser focuses it and shows its message.
    if (event.target !== controls.querySelector('input:invalid')) return event.preventDefault();
    if ($('patch-view').checked) $('design-view').click();
    for (const mood of $('moods').querySelectorAll('input')) {
      if (event.target.getClientRects().length) break;
      mood.checked = true;
    }
  }, true);
  controls.addEventListener('change', syncDesignValidity);
  syncDesignValidity();
  const consumers = new Map(allSockets.map(opt => [opt.value, JSON.parse(opt.dataset.consumers)]));
  function possible([path, when], active) {
    if (consumers.has(path) && !active.has(path)) return false;
    const fields = $('cfg').elements, control = fields.namedItem(path);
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
  function eligibleSockets() {
    const active = new Map(allSockets.filter(activeSocket).map(opt => [opt.value, opt]));
    return [...active.values()].filter(opt => {
      const inputs = consumers.get(opt.value);
      return !inputs.length || inputs.some(input => possible(input, active));
    });
  }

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
    const spec = socket.dataset;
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
    // A seed selects a whole drawing, not a continuous CSS property.
    if (socket.value === 'seed') map.out = [0, 3];
    const cable = {source: source.value, map};
    if (source.value === 'temperature') cable.bounds = [40, 85];
    if (['upload', 'download'].includes(source.value)) cable.bounds = [0, 100];
    return cable;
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
    $('cables').value = JSON.stringify(cables);
    dialog.close();
    row(source.value).querySelector('.add-input').focus();
    refresh();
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
  function show(panel, title) {
    for (const id of ['source', 'inputs', 'route-editor', 'replacement']) $(id).hidden = id !== panel;
    $('patch-title').textContent = title;
    if (!dialog.open) dialog.showModal();
    $(panel).querySelector('button:not([hidden]), input, select')?.focus();
  }
  $('patch-close').onclick = () => dialog.close();
  function syncOutputPicker() {
    for (const opt of sources) opt.hidden = !row(opt.value).hidden;
    $('add-output').disabled = sources.every(opt => opt.hidden);
  }
  $('add-output').onclick = () => show('source', 'Add output');
  $('source').onclick = event => {
    const opt = event.target.closest('button');
    if (!opt) return;
    const group = row(opt.value);
    $('add-output').parentNode.before(group);
    group.hidden = false;
    syncOutputPicker();
    dialog.close();
    group.querySelector('.add-input').focus();
  };
  $('remove-output').onclick = () => {
    row(source.value).hidden = true;
    syncOutputPicker(); dialog.close(); $('add-output').focus();
  };
  $('routes').onclick = event => {
    const group = event.target.closest('[data-source]');
    if (!group) return;
    source = sources.find(opt => opt.value === group.dataset.source);
    if (event.target.closest('.add-input')) {
      const eligible = eligibleSockets();
      for (const opt of allSockets) {
        const owner = cables[opt.value]?.source;
        opt.hidden = !eligible.includes(opt) || owner === source.value;
        opt.textContent = opt.value + (owner ? ` ← ${owner}` : '');
      }
      $('no-input').hidden = allSockets.some(opt => !opt.hidden);
      $('remove-output').hidden = Object.values(cables).some(c => c.source === source.value);
      show('inputs', `${source.textContent} → Add input`);
      return;
    }
    // A failed preview leaves existing routes editable, even outside the picker.
    const path = event.target.closest('button[data-route]:enabled')?.dataset.route;
    socket = allSockets.find(opt => opt.value === path);
    if (!socket || cables[path]?.source !== source.value) return;
    draft = structuredClone(cables[path]);
    $('socket-label').textContent = socket.dataset.label;
    edit(); show('route-editor', `${source.textContent} → ${path}`);
  };
  $('socket').onclick = event => {
    socket = event.target.closest('button');
    if (!socket) return;
    const existing = cables[socket.value];
    if (existing) {
      $('replace-message').textContent = `Move ${socket.value} from ${existing.source} to ${source.textContent} with a new default mapping?`;
      show('replacement', 'Replace connection');
    } else connectDefault();
  };
  function connectDefault() { cables[socket.value] = newCable(socket.dataset); save(); }
  $('replace').onclick = connectDefault;
  for (const c of Object.values(cables)) row(c.source).hidden = false;
  syncOutputPicker();

  function simControls() {
    $('sim-battery').disabled = $('sim-state').value === 'NO_BATTERY';
  }
  simulation.oninput = () => { simControls(); refresh(); };
  function refresh() { htmx.trigger(stage, 'patch-preview'); }
  $('views').onchange = refresh;
  simControls();
  if ($('patch-view').checked) refresh();
});
