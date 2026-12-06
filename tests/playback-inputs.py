"""Usage: nix develop -c cargo build && python3 tests/playback-inputs.py target/playback
Then python3 -m http.server --bind 127.0.0.1 --directory target/playback
and open /tests/playback.html (or ?control, which must fail). No desktop IPC.
"""
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

root = Path(sys.argv[1])
for src in ('tests/playback.html', 'assets/playback.js'):
    (root / src).parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(src, root / src)
with tempfile.TemporaryDirectory() as config:
    project = Path(config, 'wallpaper.studio.bind/active.json')
    project.parent.mkdir()
    for name, rpm in [('6', 6), ('12', 12), ('spot', 6), ('reverse', 12), ('still', 0), ('structure', 0)]:
        rider = {'spin_rpm': rpm}
        design = {'icon': {'punk': {'rider': rider}}}
        if name == 'spot':
            design['zine'] = {'spot': '#00aabb'}
        if name == 'reverse':
            rider['counter_clockwise'] = True
        if name == 'structure':
            design['icon'] = {'hexatri': {}}
        project.write_text(json.dumps(dict(version=1, design=design, cables={}, size=[640, 360])))
        with subprocess.Popen(['target/debug/wallpaper-studio-ui', '--frames'], stdout=subprocess.PIPE,
                              env={**os.environ, 'XDG_CONFIG_HOME': config}) as frames:
            (root / 'tests' / (name + '.svg')).write_text(json.loads(frames.stdout.readline())['svg'])
            frames.stdout.close()
            assert frames.wait(timeout=5) == 0
