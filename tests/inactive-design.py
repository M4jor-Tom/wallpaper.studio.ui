"""Run with `nix develop --command make browser` on Linux."""
import json
import re
import subprocess
import tempfile
import xml.etree.ElementTree as ET
from pathlib import Path

from playwright.sync_api import expect, sync_playwright


def add_output(page, label):
    page.get_by_role('button', name='Add output', exact=True).click()
    page.get_by_role('dialog').get_by_role('button', name=label, exact=True).click()


def inputs(page, label='CPU'):
    page.get_by_role('button', name=f'Add input to {label}', exact=True).click()
    return page.get_by_role('dialog')


def connect(page, path, label='CPU'):
    inputs(page, label).get_by_role('button', name=path, exact=True).click()


def chart_route(page, path):
    return page.locator('#routes').get_by_role('button', name=re.compile(re.escape(path)))


def readings(page):
    page.get_by_text('Readings', exact=True).click()


def check_failed_preview(page, url):
    page.goto(url)
    page.locator('label[for="patch-view"]').click()
    add_output(page, 'CPU')
    readings(page)
    page.locator('#sim-cpu').fill('50')
    path = 'background.trihex.motion'
    connect(page, path)
    chart_route(page, path).click()
    page.get_by_label('Stop 2 value').select_option('CLOSEOPEN')
    stage = page.locator('#stage')
    before = stage.inner_html()
    page.locator('#connect').click()
    expect(page.locator('#error')).to_contain_text('CLOSEOPEN')
    assert stage.inner_html() == before
    chart_route(page, path).click(timeout=4000)
    page.locator('#disconnect').click()
    expect(page.locator('#error')).to_be_hidden()
    expect(chart_route(page, path)).to_have_count(0)
    print('Failed simulation retains the last render and allows disconnection')


def check_import_retry(page, url, root):
    page.goto(url)
    upload = page.locator('#import-draft')
    project = root / 'retry.json'
    project.write_text('{')
    for _ in range(2):
        with page.expect_response(lambda r: r.url.endswith('/open'), timeout=4000):
            upload.set_input_files(project)
        expect(page.locator('#draft-status')).to_contain_text('Could not open')
        expect(upload).to_have_value('', timeout=1000)
    print('Rejected import permits selecting the same file again')


def check_patch_targets(page, url):
    page.goto(url)
    def choose(control):
        page.locator(f'label[for="{control}"]').click()

    angle = 'overlay.matrix.angle'
    choose('patch-view')
    add_output(page, 'CPU')
    inputs(page)
    assert page.locator('#socket button:visible').all_text_contents() == [
        'seed', 'background.trihex.motion', 'background.trihex.image', 'icon.hexatri.motion'
    ], 'only default Design elements should be targets'
    page.keyboard.press('Escape')
    choose('design-view')
    choose('f-overlay-matrix')
    choose('mood-zine')  # hides the Matrix controls, not the selected overlay
    choose('patch-view')
    readings(page)
    page.locator('#sim-cpu').fill('50')
    connect(page, angle)
    expect(page.locator('#routes')).to_contain_text('180')

    choose('design-view')
    choose('mood-blueprint')
    choose('f-overlay-matrix')
    choose('patch-view')
    expect(inputs(page).get_by_role('button', name=angle)).to_have_count(0)
    page.keyboard.press('Escape')
    inactive = page.locator('#routes').get_by_role('button', name=re.compile(re.escape(angle)))
    expect(inactive).to_contain_text('inactive branch')
    expect(inactive).to_be_disabled()
    page.locator('#res-custom').fill('1x65')
    expect(page.locator('#error')).to_contain_text('64:1')
    inactive.click()
    expect(page.locator('#disconnect')).to_be_visible()
    page.keyboard.press('Escape')
    page.locator('#res-custom').fill('')
    expect(inactive).to_be_disabled()
    choose('design-view')
    choose('f-overlay-matrix')
    choose('patch-view')
    inactive.click()
    expect(page.locator('#connect')).to_have_text('Update mapping')
    expect(page.locator('#routes')).to_contain_text('180')
    print('Targets follow Design across mood tabs; Matrix cable resumes after reselection')


def check_effective_targets(page, url):
    page.goto(url)
    def choose(control):
        page.locator(f'label[for="{control}"]').click()

    choose('mood-zine')
    choose('f-icon-punk')
    choose('patch-view')
    readings(page)
    add_output(page, 'CPU')
    bpm, motion = 'icon.punk.rider.bpm', 'icon.punk.rider.motion'
    expect(inputs(page).get_by_role('button', name=bpm)).to_have_count(0)
    page.keyboard.press('Escape')
    choose('design-view')
    page.locator('#f-icon-punk-rider-spin_rpm').fill('0')
    choose('patch-view')
    picker = inputs(page)
    direction = picker.get_by_role('button', name='icon.punk.rider.counter_clockwise')
    expect(direction).to_have_count(0)
    picker.get_by_role('button', name='icon.punk.rider.spin_rpm').click()
    inputs(page)
    expect(direction).to_be_visible()
    picker.get_by_role('button', name=motion, exact=True).click()  # CPU can switch Still to Bob.
    connect(page, bpm)  # No CPU reading required.
    chart_route(page, motion).click()
    page.locator('#disconnect').click()
    expect(inputs(page).get_by_role('button', name=bpm)).to_have_count(0)
    page.keyboard.press('Escape')
    route = page.locator('#routes').get_by_role('button', name=re.compile(re.escape(bpm)))
    expect(route).to_be_disabled()
    choose('design-view')
    choose('f-icon-punk-chatter')
    choose('patch-view')
    expect(route).to_be_enabled()
    route.click()
    expect(page.locator('#connect')).to_have_text('Update mapping')
    print('Beat and spin targets follow possible effects; inactive mappings resume intact')


def check_route_chart(page, url):
    page.goto(url)
    page.locator('label[for="patch-view"]').click()
    routes = page.locator('#routes')
    expect(page.get_by_role('heading', name='Patch Bay')).to_have_count(0)
    plus = page.get_by_role('button', name='Add input to CPU', exact=True)
    saved = page.locator('#cables')
    add_output(page, 'CPU')
    expect(plus).to_be_focused()
    assert json.loads(saved.input_value()) == {}
    readings(page)
    page.locator('#sim-cpu').fill('50')
    picker = inputs(page)
    expect(picker.get_by_role('button', name='RAM', exact=True)).to_have_count(0)
    picker.get_by_role('button', name='seed', exact=True).click()
    assert json.loads(saved.input_value())['seed']['source'] == 'cpu'
    chart_route(page, 'seed').click()
    start = page.get_by_label('Output start')
    start.fill('7')
    page.locator('#connect').click()
    page.locator('#sim-cpu').focus()
    page.mouse.move(0, 0)
    expect(plus).to_have_css('opacity', '0')
    chart_route(page, 'seed').hover()
    expect(plus).to_have_css('opacity', '1')
    motion = 'icon.hexatri.motion'
    connect(page, motion)
    cpu = routes.get_by_text('CPU · 50%', exact=True)
    expect(cpu).to_have_count(1)
    cpu.click()  # A shared label must not pick a route.
    expect(page.get_by_role('dialog')).to_have_count(0)
    chart_route(page, motion).locator('svg').click()
    page.locator('#disconnect').click()
    single_source = routes.get_by_role('button', name=re.compile('^CPU ·'))
    single_source.focus()
    with page.expect_response(lambda r: r.url.endswith('/preview')):
        page.locator('#stage').evaluate("el => htmx.trigger(el, 'patch-preview')")
    expect(single_source).to_be_focused()
    page.keyboard.press('Enter')
    expect(start).to_have_value('7')
    expect(start).to_be_focused()
    page.keyboard.press('Escape')
    add_output(page, 'RAM')
    for replace in [False, True]:
        inputs(page, 'RAM').get_by_role('button', name=re.compile('^seed')).click()
        assert json.loads(saved.input_value())['seed']['source'] == 'cpu'
        if replace:
            page.get_by_role('button', name='Replace', exact=True).click()
        else:
            page.keyboard.press('Escape')
    assert json.loads(saved.input_value())['seed']['source'] == 'ram'
    print('Chart addition, branching, hover, keyboard editing and explicit replacement verified')


def check_reactive(page, url, root):
    def export_pair():
        with page.expect_navigation():
            page.locator('#dl-reactive').click()
        svg, = (root / 'downloads').glob('*.reactive.svg')
        side = svg.with_suffix('.json')
        for path in [svg, side]:
            expect(page.locator('#saved')).to_contain_text(str(path))
        ns = '{urn:wallpaper-play:signals:3}'
        tree = ET.parse(svg)
        node, = tree.findall('./{http://www.w3.org/2000/svg}metadata/' + ns + 'signals/' + ns + 'schema')
        schema = json.loads(node.text)
        assert re.fullmatch(r'urn:wallpaper:studio_[a-z0-9]+:signals:1', schema['$id'])
        mapping = json.loads(side.read_text())
        assert mapping['version'] == 1 and schema['$defs'].keys() == mapping['mappings'].keys()
        assert 'source=' not in svg.read_text() and 'bindings:' not in svg.read_text()
        return svg, side, tree, mapping['mappings']

    page.goto(url)
    page.locator('#dl-reactive').click()
    expect(page.locator('#export-error')).to_contain_text('Connect')
    assert not list((root / 'downloads').iterdir())
    page.locator('label[for="mood-zine"]').click()
    page.locator('label[for="f-icon-park"]').click()
    page.locator('#f-icon-park-rider-spin_rpm').fill('0')
    page.locator('#res-custom').fill('640x480')
    page.locator('label[for="patch-view"]').click()
    readings(page)
    page.locator('#sim-cpu').fill('80')
    add_output(page, 'CPU')
    connect(page, 'icon.park.rider.spin_rpm')
    expect(page.locator('#routes')).to_contain_text('24 RPM')
    connect(page, 'icon.park.pompom')
    connect(page, 'icon.park.rider.bpm')
    add_output(page, 'RAM')
    connect(page, 'zine.spot', 'RAM')
    chart_route(page, 'zine.spot').click()
    for i in [1, 2]:
        page.get_by_label(f'Stop {i} value').fill('#00ff00')
    page.locator('#connect').click()
    expect(page.locator('#routes')).to_contain_text('zine.spot')
    svg, side, tree, maps = export_pair()
    assert len(maps) == 4
    switch, = [k for k in maps if maps[k]['map']['kind'] == 'threshold']
    assert [s['at'] for s in maps[switch]['map']['stops']] == [0, 0.5]
    assert maps['spot']['source'] == 'ram'
    assert [s['value'] for s in maps['spot']['map']['stops']] == ['#00ff00', '#00ff00']
    ids = [e.get('id') for e in tree.iter() if e.get('id')]
    assert len(ids) == len(set(ids)) and not tree.findall('.//{http://www.w3.org/2000/svg}script')
    page.goto(svg.as_uri())
    group = page.locator('svg > g')
    expect(group).to_have_count(2)
    expect(group.nth(0)).to_have_css('opacity', '1')
    expect(group.nth(1)).to_have_css('opacity', '0')
    spin = group.nth(0).locator('.zspin').first
    ink = group.nth(0).locator('[fill^="var(--spot"]').first
    expect(ink).to_have_css('fill', 'rgb(230, 57, 70)')
    expect(spin).to_have_css('animation-duration', '0s')
    page.evaluate('''name => {
      const style = document.documentElement.style;
      style.setProperty('--rpm', '12'); style.setProperty('--spot', '#00ff00');
      style.setProperty('--bpm', '120'); style.setProperty(name, '1');
    }''', '--' + switch)
    expect(ink).to_have_css('fill', 'rgb(0, 255, 0)')
    expect(spin).to_have_css('animation-duration', '5s')
    expect(group.nth(0)).to_have_css('opacity', '0')
    expect(group.nth(1)).to_have_css('opacity', '1')
    expect(group.nth(0).locator('.zpom').first).to_have_css('animation-name', 'none')
    expect(group.nth(1).locator('.zpom').first).to_have_css('animation-duration', '0.5s')
    page.evaluate('document.documentElement.removeAttribute("style")')
    expect(ink).to_have_css('fill', 'rgb(230, 57, 70)')
    expect(group.nth(0)).to_have_css('opacity', '1')
    svg.unlink()
    side.unlink()
    print('Standalone SVG: Design fallback, switches, animation speed and color respond to CSS')

    page.goto(url)
    page.locator('label[for="f-overlay-matrix"]').click()
    page.locator('label[for="patch-view"]').click()
    add_output(page, 'Temperature')
    connect(page, 'overlay.matrix.angle', 'Temperature')
    add_output(page, 'Battery')
    connect(page, 'overlay.matrix.color', 'Battery')
    chart_route(page, 'overlay.matrix.color').click()
    page.get_by_label('Override PLUGGED').check()
    page.get_by_label('PLUGGED value').fill('#ff000080')
    page.locator('#connect').click()
    svg, side, _, maps = export_pair()
    assert maps['angle']['bounds'] == [40, 85]
    assert maps['rain']['overrides']['PLUGGED'] == '#ff000080'
    page.goto(svg.as_uri())
    rain = page.locator('.live-rain')
    expect(rain).to_have_css('opacity', '0')
    page.evaluate('''() => {
      document.documentElement.style.setProperty('--angle', '90');
      document.documentElement.style.setProperty('--rain', '#ff000080');
    }''')
    expect(rain).to_have_css('opacity', '1')
    expect(rain).to_have_css('transform', 'matrix(0, 1, -1, 0, 0, 0)')
    expect(rain.locator('text').first).to_have_css('transform', 'matrix(0, -1, 1, 0, 0, 0)')
    expect(rain.locator('.matrix')).to_have_css('fill', 'rgba(255, 0, 0, 0.5)')
    svg.unlink()
    side.unlink()
    print('Matrix angle keeps glyphs upright; input bounds and RGBA overrides survive export')


def check_touch_chart(browser, url):
    page = browser.new_page(viewport={'width': 360, 'height': 740}, has_touch=True, is_mobile=True)
    page.goto(url)
    page.locator('label[for="patch-view"]').tap()
    add_output(page, 'Battery')
    connect(page, 'seed', 'Battery')
    expect(chart_route(page, 'seed')).to_be_visible()
    plus = page.get_by_role('button', name='Add input to Battery')
    page.locator('#add-output').focus()
    expect(plus).to_have_css('opacity', '1')
    plus.tap()
    expect(page.get_by_role('dialog')).to_be_visible()
    assert page.locator('#dock').evaluate('el => el.scrollWidth <= el.clientWidth')
    page.close()
    print('Touchscreen branch control remains visible at 360px')


def check(page, url, root):
    errors = []
    page.on('console', lambda msg: errors.append(msg.text) if msg.type == 'error' else None)
    page.goto(url)
    def choose(control):
        page.locator(f'label[for="{control}"]').click()

    rpm = page.locator('#f-icon-punk-rider-spin_rpm')
    choose('mood-zine')
    choose('f-icon-punk')
    rpm.fill('31')
    choose('mood-blueprint')
    choose('f-icon-ship')
    page.locator('#res-custom').fill('640x480')
    assert rpm.is_hidden()

    def submit(action, path):
        with page.expect_navigation(timeout=4000) as nav:
            action()
        assert nav.value.request.method == 'POST' and nav.value.ok and nav.value.url == url.rstrip('/') + path
        assert rpm.input_value() == '31', f'{path} discarded the RPM draft'
        print(f'POST {path}: RPM draft retained')

    choose('patch-view')
    add_output(page, 'CPU')
    connect(page, 'seed')
    submit(page.locator('#save-draft').click, '/draft')
    expect(page.locator('#draft-status')).to_have_text('Draft saved in this browser.')
    def saved():
        return json.loads(page.evaluate("localStorage.getItem('wallpaper.studio.draft.v1')"))
    project = saved()
    assert project['design']['icon'] == {'ship': {}} and project['size'] == [640, 480]
    assert project['cables']['seed']['source'] == 'cpu'
    assert set(project) == {'version', 'size', 'design', 'cables'}
    submit(page.locator('#dl-svg').click, '/download.svg')
    svg, = (root / 'downloads').glob('*.svg')
    assert '-ship-' in svg.name
    image = ET.parse(svg).getroot()
    assert image.tag == '{http://www.w3.org/2000/svg}svg'
    assert (image.get('width'), image.get('height')) == ('640', '480')
    submit(lambda: page.locator('#res-custom').press('Enter'), '/')
    submit(page.locator('[name=theme]:visible').click, '/theme')
    choose('design-view')
    choose('mood-zine')
    choose('f-icon-punk')
    assert rpm.is_visible() and rpm.input_value() == '31'
    for button in ['#save-draft', '#dl-svg', '#dl-reactive']:
        choose('mood-blueprint')  # The invalid field can be hidden behind both tabs.
        choose('f-overlay-matrix')  # Changing other controls must not deactivate Punk.
        choose('patch-view')
        assert rpm.is_hidden()
        page.locator(button).click()
        expect(rpm).to_be_focused()
        assert rpm.evaluate('el => el.validity.rangeOverflow && el.validationMessage')
    print('Save and Export reveal and focus invalid Punk RPM from Patch Bay')
    choose('patch-view')
    # Even a POST bypassing native validation must not overwrite Ship.
    submit(lambda: page.locator('#cfg').evaluate("f => { f.action = '/draft'; f.submit(); }"), '/draft')
    expect(page.locator('#export-error')).to_contain_text('Not saved: icon.punk.rider.spin_rpm: expected 0–30')
    assert saved() == project
    assert not rpm.evaluate('el => el.checkValidity()'), 'active on a fresh Patch Bay page'
    print('Server refused active 31; saved Ship intact')
    active = root / 'active.json'
    legacy = {**project, 'design': {'icon': {'punk': {}}}}
    active.write_text(json.dumps(legacy))
    page.goto(url)
    page.wait_for_url(url + 'open')
    expect(page.locator('#f-icon-ship')).to_be_checked()
    choose('patch-view')
    expect(chart_route(page, 'seed')).to_be_visible()
    assert json.loads(page.locator('#cables').input_value()) == project['cables']
    page.locator('#res-custom').fill('720x480')
    upload = page.locator('#import-draft')
    bad_target = '<img id=untrusted>'
    for bad in [b'{', json.dumps({**legacy, 'cables': {bad_target: project['cables']['seed']}}).encode()]:
        upload.set_input_files({'name': 'bad.json', 'mimeType': 'application/json', 'buffer': bad})
        expect(page.locator('#draft-status')).to_contain_text('Could not open')
        expect(page.locator('#res-custom')).to_have_value('720x480')
        expect(chart_route(page, 'seed')).to_be_visible()
        assert saved() == project
    expect(page.locator('#draft-status')).to_contain_text(bad_target)
    expect(page.locator('#untrusted')).to_have_count(0)
    print('Malformed and invalid imports preserve edits and display errors as text')
    with page.expect_navigation():
        upload.set_input_files(active)
    expect(page.locator('#f-icon-punk')).to_be_checked()
    assert saved() == project and json.loads(active.read_text()) == legacy
    print('Browser draft restored, explicit import leaves the legacy file intact')

    path = 'icon.punk.chatter'
    stops = [{'at': i / 25000, 'value': True} for i in range(25000)]
    cable = {'source': 'cpu', 'map': {'kind': 'threshold', 'stops': stops}}
    large = json.dumps({**legacy, 'cables': {path: cable}}, separators=(',', ':')).encode()
    assert len(large) < 1 << 20
    with page.expect_navigation():
        upload.set_input_files({'name': 'large.json', 'mimeType': 'application/json', 'buffer': large})
    with page.expect_response(lambda r: r.url.endswith('/preview')) as preview:
        choose('patch-view')
    assert preview.value.ok and len(preview.value.request.post_data) > 1 << 20
    expect(chart_route(page, path)).to_be_visible()
    with page.expect_navigation() as nav:
        page.locator('#save-draft').click()
    assert nav.value.ok and len(nav.value.request.post_data) > 1 << 20
    assert saved()['cables'][path]['map']['stops'] == stops
    assert not errors, errors
    print('25,000-stop import previews and saves with encoded forms over 1 MiB')


with tempfile.TemporaryDirectory() as tmp:
    root = Path(tmp)
    (root / 'downloads').mkdir()
    build = subprocess.check_output(['cargo', 'build', '--bin', 'wallpaper-studio-ui',
                                     '--message-format=json-render-diagnostics'], text=True)
    editor_path, = (m['executable'] for m in map(json.loads, build.splitlines()) if m.get('executable'))
    with subprocess.Popen([editor_path, '--port', '0'],
                          env={'HOME': tmp, 'XDG_DOWNLOAD_DIR': str(root / 'downloads')},
                          stderr=subprocess.PIPE, text=True) as editor:
        try:
            line = editor.stderr.readline().strip()
            print(line, flush=True)
            url = re.fullmatch(r'wallpaper-studio-ui: (http://127\.0\.0\.1:\d+/)', line)[1]
            with sync_playwright() as pw:
                browser = pw.chromium.launch()
                page = browser.new_page()
                page.goto(url)
                page.locator('label[for="patch-view"]').click()
                readings(page)
                page.locator('#sim-daylight').fill('50')
                add_output(page, 'Daylight')
                connect(page, 'seed', 'Daylight')
                expect(page.locator('#routes')).to_contain_text('Daylight · 50%')
                for motion in ['reduce', 'no-preference']:
                    page.emulate_media(reduced_motion=motion)
                    page.goto(url)
                    print('Playback:', page.evaluate(Path('tests/playback.js').read_text()))
                check_import_retry(page, url.replace('127.0.0.1', 'localhost'), root)
                check_failed_preview(page, url)
                check_route_chart(page, url)
                check_touch_chart(browser, url)
                check_effective_targets(page, url)
                check_patch_targets(page, url)
                check_reactive(page, url, root)
                check(page, url, root)
                browser.close()
        finally:
            editor.terminate()
