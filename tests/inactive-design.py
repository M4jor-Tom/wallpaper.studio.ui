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


def check_patch_targets(page, url):
    page.goto(url)
    def choose(control):
        page.locator(f'label[for="{control}"]').click()

    socket = page.locator('#socket')
    angle = 'overlay.matrix.angle'
    choose('patch-view')
    assert socket.locator('option').evaluate_all('opts => opts.map(o => o.value)') == [
        'seed', 'background.trihex.motion', 'background.trihex.image', 'icon.hexatri.motion'
    ], 'only default Design elements should be targets'
    choose('design-view')
    choose('f-overlay-matrix')
    choose('mood-zine')  # hides the Matrix controls, not the selected overlay
    choose('patch-view')
    socket.select_option(angle)
    page.locator('#mode').select_option('simulate')
    page.locator('#sim-cpu').fill('50')
    page.locator('#connect').click()
    expect(page.locator('#routes')).to_contain_text('180')

    choose('design-view')
    choose('mood-blueprint')
    choose('f-overlay-matrix')
    choose('patch-view')
    assert socket.locator(f'option[value="{angle}"]').count() == 0
    assert socket.input_value() == 'seed'
    inactive = page.locator('#routes').get_by_role('button', name=re.compile(re.escape(angle)))
    expect(inactive).to_contain_text('inactive branch')
    expect(inactive).to_be_disabled()
    choose('design-view')
    choose('f-overlay-matrix')
    choose('patch-view')
    socket.select_option(angle)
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
    page.locator('#mode').select_option('simulate')
    socket = page.locator('#socket')
    bpm, motion = 'icon.punk.rider.bpm', 'icon.punk.rider.motion'
    option = socket.locator(f'option[value="{bpm}"]')
    expect(option).to_have_count(0)  # Still, no beat-driven effect.
    choose('design-view')
    page.locator('#f-icon-punk-rider-spin_rpm').fill('0')
    choose('patch-view')
    direction = socket.locator('option[value="icon.punk.rider.counter_clockwise"]')
    expect(direction).to_have_count(0)
    socket.select_option('icon.punk.rider.spin_rpm')
    page.locator('#connect').click()
    expect(direction).to_have_count(1)
    socket.select_option(motion)
    page.locator('#connect').click()  # CPU can now switch Still to Bob.
    expect(option).to_have_count(1)  # No CPU reading required.
    socket.select_option(bpm)
    page.locator('#connect').click()
    socket.select_option(motion)
    page.locator('#disconnect').click()
    expect(option).to_have_count(0)
    route = page.locator('#routes').get_by_role('button', name=re.compile(re.escape(bpm)))
    expect(route).to_be_disabled()
    choose('design-view')
    choose('f-icon-punk-chatter')
    choose('patch-view')
    expect(option).to_have_count(1)
    expect(route).to_be_enabled()
    route.click()
    expect(page.locator('#connect')).to_have_text('Update mapping')
    print('Beat and spin targets follow possible effects; inactive mappings resume intact')


def check_route_chart(page, url):
    page.goto(url)
    page.locator('label[for="patch-view"]').click()
    page.locator('#mode').select_option('simulate')
    page.locator('#sim-cpu').fill('50')
    source, target = page.locator('#source'), page.locator('#socket')
    routes = page.locator('#routes')
    start = page.get_by_label('Output start')
    target.select_option('seed')
    start.fill('7')
    page.locator('#connect').click()
    motion = 'icon.hexatri.motion'
    target.select_option(motion)
    page.locator('#connect').click()
    expect(routes).to_contain_text(motion)
    cpu = routes.get_by_text('CPU · 50%', exact=True)
    expect(cpu).to_have_count(1)
    saved = page.locator('#cables').input_value()
    source.select_option('ram')
    cpu.click()  # A shared label must not pick a route.
    expect(source).to_have_value('ram')
    routes.get_by_role('button', name=re.compile('seed')).click()
    expect(source).to_have_value('cpu')
    expect(target).to_have_value('seed')
    expect(start).to_have_value('7')
    expect(start).to_be_focused()
    routes.get_by_role('button', name=re.compile(motion)).locator('svg').click()
    expect(target).to_have_value(motion)
    expect(page.locator('#connect')).to_have_text('Update mapping')
    assert page.locator('#cables').input_value() == saved
    page.locator('#disconnect').click()
    source.select_option('ram')
    page.locator('#mode').select_option('live')
    single_source = routes.get_by_role('button', name=re.compile('CPU'))
    single_source.focus()
    # Wait for a live poll to replace the focused button.
    page.wait_for_function('el => !el.isConnected', arg=single_source.element_handle())
    expect(single_source).to_be_focused()
    page.keyboard.press('Enter')
    expect(source).to_have_value('cpu')
    expect(target).to_have_value('seed')
    print('Shared CPU branches, target/wire selection, and single-route keyboard selection verified')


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

    submit(page.locator('#apply').click, '/apply')
    active = root / 'config/wallpaper.studio.bind/active.json'
    project = json.loads(active.read_text())
    assert project['design']['icon'] == {'ship': {}} and project['size'] == [640, 480]
    assert (root / 'ipc').read_text() == 'msg plugin theta/wallpaper.studio.bind:takeover all apply\n'
    choose('patch-view')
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
    for button in ['#apply', '#dl-svg']:
        page.evaluate('window.rejected = null')
        page.locator(button).click()
        assert page.evaluate('window.rejected') == 'icon.punk.rider.spin_rpm'
    print('Active Punk 31 rejected natively from Patch Bay for Apply and Export')
    # Even a POST bypassing native validation must not overwrite Ship.
    submit(lambda: page.locator('#cfg').evaluate("f => { f.action = '/apply'; f.submit(); }"), '/apply')
    assert 'Not saved: icon.punk.rider.spin_rpm: expected 0–30' in page.locator('#desktop-status').inner_text()
    assert json.loads(active.read_text()) == project
    assert not rpm.evaluate('el => el.checkValidity()'), 'active on a fresh Patch Bay page'
    print('Server refused active 31; saved Ship intact')
    if len(sys.argv) > 1:
        for file in [active, svg, root / 'ipc']:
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
    stub = root / 'noctalia'
    stub.write_text('#!/bin/sh\nprintf "%s\\n" "$*" >> "$HOME/../ipc"\n')
    stub.chmod(0o700)
    with subprocess.Popen(['target/debug/wallpaper-studio-ui', '--port', '0'],
                          env={**os.environ, 'PATH': tmp}, stderr=subprocess.PIPE, text=True) as editor:
        try:
            line = editor.stderr.readline().strip()
            print(line, flush=True)
            url = re.fullmatch(r'wallpaper-studio-ui: (http://127\.0\.0\.1:\d+/)', line)[1]
            with sync_playwright() as pw:
                browser = pw.chromium.launch()
                page = browser.new_page()
                check_effective_targets(page, url)
                check_route_chart(page, url)
                check_patch_targets(page, url)
                check(page, url, root)
                browser.close()
        finally:
            editor.terminate()
