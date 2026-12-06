#!/usr/bin/env python3
import ctypes
import json
import os
from pathlib import Path
import signal
import socket
import sys


class Surfaces:
    def __init__(self, create):
        self.create = create
        self.views = {}
        self.loaded = set()
        self.serial = 0
        self.accepted = None
        self.pending = None

    def sync(self, live):
        for name in self.views.keys() - live.keys():
            view = self.views.pop(name)
            self.loaded.discard(view)
            view.destroy()
        for name in live.keys() - self.views.keys():
            self.views[name] = self.create(live[name])

    def ready(self, view):
        if view in self.views.values():
            self.loaded.add(view)
            if self.accepted:
                view.draw(self.accepted)
            if self.pending:
                view.draw(self.pending)

    def frame(self, svg):
        self.serial += 1
        self.pending = frame = (self.serial, svg)
        for view in self.loaded:
            view.draw(frame)

    def evaluated(self, frame, ok):
        if self.pending is frame:
            self.pending = None
        # Completions from different WebViews can arrive in either order.
        if ok and (not self.accepted or frame[0] > self.accepted[0]):
            self.accepted = frame
        if not ok:
            print('WebKit rejected generator frame; keeping last good wallpaper', file=sys.stderr)


def self_check():
    events = []

    class View:
        def __init__(self, connector):
            self.name = connector
            events.append(('add', connector))

        def destroy(self):
            events.append(('drop', self.name))

        def draw(self, frame):
            svg = frame[1]
            ok = svg != 'rejected'
            scene.evaluated(frame, ok)
            if ok:
                events.append((svg, self.name))

    scene = Surfaces(View)

    def sync(*names):
        scene.sync({name: name for name in names})

    sync('DP-1')
    scene.frame('frame1')
    scene.ready(scene.views['DP-1'])
    scene.frame('rejected')
    sync('DP-1', 'HDMI-A-1')
    scene.ready(scene.views['HDMI-A-1'])
    assert events == [('add', 'DP-1'), ('frame1', 'DP-1'), ('add', 'HDMI-A-1'), ('frame1', 'HDMI-A-1')]
    events.clear()
    scene.frame('next-good')
    assert set(events) == {('next-good', 'DP-1'), ('next-good', 'HDMI-A-1')}
    events.clear()
    sync()
    assert set(events) == {('drop', 'DP-1'), ('drop', 'HDMI-A-1')}
    events.clear()
    scene.frame('frame2')
    sync('DP-1')
    scene.ready(scene.views['DP-1'])
    assert events == [('add', 'DP-1'), ('next-good', 'DP-1'), ('frame2', 'DP-1')]
    print('monitor reconciliation and last frame replay passed')


def run():
    # Layer-shell interposes Wayland symbols: load before GTK, in global scope.
    ctypes.CDLL('libgtk4-layer-shell.so.0', mode=ctypes.RTLD_GLOBAL)
    import gi
    for ns, version in [('Gdk', '4.0'), ('Gtk', '4.0'), ('Gtk4LayerShell', '1.0'), ('WebKit', '6.0')]:
        gi.require_version(ns, version)
    import cairo
    from gi.repository import Gdk, Gio, GLib, GLibUnix, Gtk, Gtk4LayerShell as Layer, WebKit

    Gtk.init()
    if not Layer.is_supported():
        sys.exit('wallpaper-studio-bind requires a layer-shell Wayland compositor')
    loop = GLib.MainLoop()
    failed = False

    def fail(message):
        nonlocal failed
        print(message, file=sys.stderr)
        failed = True
        loop.quit()

    notify_socket = os.environ.pop('NOTIFY_SOCKET', None)

    def started():
        nonlocal notify_socket
        if notify_socket and (scene.accepted or scene.pending) and all(view.painted for view in scene.views.values()):
            with socket.socket(socket.AF_UNIX, socket.SOCK_DGRAM) as sock:
                sock.sendto(b'READY=1', '\0' + notify_socket[1:] if notify_socket.startswith('@') else notify_socket)
            notify_socket = None

    script = Path('@playback@').read_text()
    page = ('<!doctype html><meta charset=utf-8><style>body{margin:0;background:#000}'
            '#stage>svg{display:block;width:100vw;height:100vh;object-fit:cover}</style>'
            '<div id="stage"></div><script>' + script + '</script>')

    class Screen(Gtk.Window):
        def __init__(self, monitor):
            super().__init__()
            Layer.init_for_window(self)
            Layer.set_namespace(self, 'wallpaper-studio-bind')
            Layer.set_monitor(self, monitor)
            Layer.set_layer(self, Layer.Layer.BACKGROUND)
            for edge in (Layer.Edge.TOP, Layer.Edge.RIGHT, Layer.Edge.BOTTOM, Layer.Edge.LEFT):
                Layer.set_anchor(self, edge, True)
            Layer.set_exclusive_zone(self, -1)
            Layer.set_keyboard_mode(self, Layer.KeyboardMode.NONE)
            self.connect('realize', lambda win: win.get_surface().set_input_region(cairo.Region()))
            self.web = WebKit.WebView()
            self.web.connect('load-changed', lambda _, event: scene.ready(self) if event == WebKit.LoadEvent.FINISHED else None)
            self.web.connect('web-process-terminated', lambda _, reason: fail(reason.value_nick))
            self.set_child(self.web)
            self.web.load_html(page, None)
            self.painted = False

        def draw(self, frame):
            def complete(web, result):
                if self not in scene.loaded:
                    return
                try:
                    ok = web.evaluate_javascript_finish(result).to_boolean()
                except GLib.Error as exc:
                    print(exc, file=sys.stderr)
                    ok = False
                scene.evaluated(frame, ok)
                if ok and not self.painted:
                    self.painted = True
                    self.present()
                    try:
                        started()
                    except OSError as exc:
                        fail(exc)
            self.web.evaluate_javascript('updateWallpaper(' + json.dumps(frame[1]) + ')', -1,
                                         None, None, None, complete)

    scene = Surfaces(Screen)
    monitors = Gdk.Display.get_default().get_monitors()

    def sync(*_):
        scene.sync({m.get_connector(): m for m in monitors})
        started()

    monitors.connect('items-changed', sync)
    sync()
    child = Gio.Subprocess.new(['@frames@', '--frames'], Gio.SubprocessFlags.STDOUT_PIPE)
    stream = Gio.DataInputStream.new(child.get_stdout_pipe())
    cancel = Gio.Cancellable()

    def line_read(source, result):
        try:
            line, size = source.read_line_finish_utf8(result)
            if not size:
                raise ValueError('frame stream closed')
            scene.frame(json.loads(line)['svg'])
            started()
            read_next()
        except (ValueError, KeyError, GLib.Error, OSError) as exc:
            fail(exc)

    def read_next():
        stream.read_line_async(GLib.PRIORITY_DEFAULT, cancel, line_read)

    try:
        read_next()
        for sig in (signal.SIGINT, signal.SIGTERM):
            GLibUnix.signal_add(GLib.PRIORITY_DEFAULT, sig, loop.quit)
        loop.run()
    finally:
        cancel.cancel()
        child.force_exit()
        child.wait(None)
        scene.sync({})
    return int(failed)


if __name__ == '__main__':
    if sys.argv[1:] == ['--self-check']:
        self_check()
    else:
        sys.exit(run())
