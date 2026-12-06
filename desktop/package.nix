{ stdenvNoCC, python3, glib, gtk4, gtk4-layer-shell, webkitgtk_6_0, wrapGAppsHook4,
  gobject-introspection, lua, bash, util-linux, server }:
let
  py = python3.withPackages (p: [ p.pygobject3 p.pycairo ]);
in stdenvNoCC.mkDerivation {
  pname = "wallpaper-studio-bind";
  version = "0.1.0";
  dontUnpack = true;
  nativeBuildInputs = [ wrapGAppsHook4 gobject-introspection ];
  buildInputs = [ py glib gtk4 gtk4-layer-shell webkitgtk_6_0 ];
  installPhase = ''
    runHook preInstall
    bin=$out/bin/wallpaper-studio-bind
    js=$out/share/wallpaper-studio-bind/playback.js
    plugin=$out/share/noctalia/plugins/wallpaper.studio.bind
    install -Dm755 ${./surface.py} "$bin"
    install -Dm644 ${../assets/playback.js} "$js"
    install -Dm644 -t "$plugin" ${./plugin}/{plugin.toml,service.luau}
    install -m755 ${./plugin/unit-command} "$plugin/unit-command"
    substituteInPlace "$plugin/unit-command" \
      --replace-fail '/usr/bin/env bash' '${bash}/bin/bash' \
      --replace-fail 'flock 9' '${util-linux}/bin/flock 9'
    substituteInPlace "$bin" \
      --replace-fail '/usr/bin/env python3' '${py}/bin/python3' \
      --replace-fail 'libgtk4-layer-shell.so.0' '${gtk4-layer-shell}/lib/libgtk4-layer-shell.so.0' \
      --replace-fail '@frames@' '${server}/bin/wallpaper-studio-ui' \
      --replace-fail '@playback@' "$js"
    runHook postInstall
  '';
  doInstallCheck = true;
  installCheckPhase = ''
    $out/bin/wallpaper-studio-bind --self-check
    test -x ${server}/bin/wallpaper-studio-ui
    cmp ${../assets/playback.js} $out/share/wallpaper-studio-bind/playback.js
    cd $out/share/noctalia/plugins/wallpaper.studio.bind
    ${py}/bin/python3 -c 'import tomllib; m=tomllib.load(open("plugin.toml","rb")); assert m["id"]=="theta/wallpaper.studio.bind" and m["service"]==[{"id":"takeover","entry":"service.luau"}]'
    ${lua}/bin/lua ${../tests/takeover.lua}
    PATH=${util-linux}/bin:$PATH ${bash}/bin/bash ${../tests/unit-command.sh} "$PWD/unit-command"
  '';
  meta.mainProgram = "wallpaper-studio-bind";
}
