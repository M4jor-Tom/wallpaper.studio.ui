"""Usage: nix develop -c cargo build && python3 tests/playback-inputs.py target/playback
Then python3 -m http.server --bind 127.0.0.1 --directory target/playback
and open /tests/playback.html (or ?control, which must fail). No desktop or saved project needed.
"""
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
from urllib.parse import urlencode
from urllib.request import Request, urlopen

root = Path(sys.argv[1])
(root / 'tests').mkdir(parents=True, exist_ok=True)
shutil.copy('tests/playback.html', root / 'tests')
with tempfile.TemporaryDirectory() as config, subprocess.Popen(
    ['target/debug/wallpaper-studio-ui', '--port', '0'], stderr=subprocess.PIPE,
    text=True, env={**os.environ, 'XDG_CONFIG_HOME': config},
) as editor:
    try:
        url = editor.stderr.readline().strip().removeprefix('wallpaper-studio-ui: ')
        (root / 'assets').mkdir(parents=True, exist_ok=True)
        with urlopen(url + 'playback.js') as response:
            (root / 'assets/playback.js').write_bytes(response.read())
        token = re.search(rb'name="token" value="([^"]+)"', urlopen(url).read())[1].decode()
        for name, rpm in [('6', 6), ('12', 12), ('spot', 6), ('reverse', 12), ('still', 0), ('structure', 0)]:
            form = {'icon': 'punk', 'icon.punk.rider.spin_rpm': rpm, 'res-custom': '640x360', 'token': token}
            if name == 'spot':
                form['zine.spot'] = '#00aabb'
            if name == 'reverse':
                form['icon.punk.rider.counter_clockwise'] = 'on'
            if name == 'structure':
                form['icon'] = 'hexatri'
            request = Request(url + 'preview', urlencode(form).encode(), {'Origin': url.rstrip('/')})
            svg, marker, _ = urlopen(request).read().partition(b'<!--preview-status-->')
            assert marker and b'</svg>' in svg, f'no preview for {name}'
            (root / 'tests' / (name + '.svg')).write_bytes(svg)
    finally:
        editor.terminate()
