"""After cargo build --locked: python3 tests/inactive-design.py [evidence-directory]
Requires Python Playwright and its headless Chromium. No desktop or real IPC.
"""
import json
import os
import re
import shutil
import subprocess
import sys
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
    page.locator('#mode').select_option('simulate')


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
    page.locator('#mode').focus()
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
    page.locator('#mode').select_option('live')
    single_source = routes.get_by_role('button', name=re.compile('^CPU ·'))
    single_source.focus()
    with page.expect_response(lambda r: r.url.endswith('/preview')):
        pass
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
    page.on("console", lambda msg: print(msg.text) if msg.type == "error" else None)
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
    submit(page.get_by_role('button', name='Save project').click, '/save')
    expect(page.locator('#project-status')).to_have_text('Project saved.')
    active = root / 'config/wallpaper.studio.ui/active.json'
    project = json.loads(active.read_text())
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
    choose('patch-view')
    assert rpm.is_hidden()
    page.evaluate("document.addEventListener('invalid', e => window.rejected = e.target.name, true)")
    for button in ['#save-project', '#dl-svg']:
        page.evaluate('window.rejected = null')
        page.locator(button).click()
        assert page.evaluate('window.rejected') == 'icon.punk.rider.spin_rpm'
    print('Active Punk 31 rejected natively from Patch Bay for Save and Export')
    # Even a POST bypassing native validation must not overwrite Ship.
    submit(lambda: page.locator('#cfg').evaluate("f => { f.action = '/save'; f.submit(); }"), '/save')
    assert 'Not saved: icon.punk.rider.spin_rpm: expected 0–30' in page.locator('#project-status').inner_text()
    assert json.loads(active.read_text()) == project
    assert not rpm.evaluate('el => el.checkValidity()'), 'active on a fresh Patch Bay page'
    print('Server refused active 31; saved Ship intact')
    page.goto(url)
    expect(page.locator('#f-icon-ship')).to_be_checked()
    choose('patch-view')
    expect(chart_route(page, 'seed')).to_be_visible()
    assert json.loads(page.locator('#cables').input_value()) == project['cables']
    if len(sys.argv) > 1:
        for file in [active, svg]:
            shutil.copy(file, sys.argv[1])


with tempfile.TemporaryDirectory() as tmp:
    root = Path(tmp)
    for key, name in [('HOME', 'home'), ('XDG_CONFIG_HOME', 'config'), ('XDG_DATA_HOME', 'data'),
                      ('XDG_CACHE_HOME', 'cache'), ('XDG_STATE_HOME', 'state'),
                      ('XDG_RUNTIME_DIR', 'run'), ('XDG_DOWNLOAD_DIR', 'downloads')]:
        (root / name).mkdir(mode=0o700)
        os.environ[key] = str(root / name)
    for key in ['DISPLAY', 'WAYLAND_DISPLAY', 'XAUTHORITY', 'DBUS_SESSION_BUS_ADDRESS']:
        os.environ.pop(key, None)
    with subprocess.Popen(['target/debug/wallpaper-studio-ui', '--port', '0'],
                          env={**os.environ, 'PATH': tmp}, stderr=subprocess.PIPE, text=True) as editor:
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
                page.goto(url)  # discard the temporary draft without saving
                check_route_chart(page, url)
                check_touch_chart(browser, url)
                check_effective_targets(page, url)
                check_patch_targets(page, url)
                check(page, url, root)
                browser.close()
        finally:
            editor.terminate()
