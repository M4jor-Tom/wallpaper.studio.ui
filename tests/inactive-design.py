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

from playwright.sync_api import sync_playwright


def check(page, url, root):
    page.on("console", lambda msg: print(msg.text) if msg.type == "error" else None)
    page.goto(url)
    def choose(control):
        page.locator(f'label[for="{control}"]').click()

    rpm = page.locator('#f-icon-punk-rider-spin_rpm')
    choose('f-icon-punk')
    rpm.fill('31')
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
                check(browser.new_page(), url, root)
                browser.close()
        finally:
            editor.terminate()
