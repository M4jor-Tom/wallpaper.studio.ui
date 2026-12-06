{ self }:
{ config, lib, pkgs, ... }:
let
  bind = self.packages.${pkgs.stdenv.hostPlatform.system}.bind;
in {
  _class = "homeManager";
  options.programs.wallpaper-studio-bind.enable = lib.mkEnableOption "reactive Noctalia wallpaper playback";
  config = lib.mkIf config.programs.wallpaper-studio-bind.enable {
    assertions = [{
      assertion = !(builtins.elem "theta/wl-svg-bg" config.programs.noctalia.settings.plugins.enabled);
      message = "Stop and disable theta/wl-svg-bg before enabling wallpaper-studio-bind.";
    }];
    programs.noctalia.settings.plugins = {
      enabled = [ "theta/wallpaper.studio.bind" ];
      source = [
        { kind = "git"; name = "official"; location = "https://github.com/noctalia-dev/official-plugins"; }
        { kind = "git"; name = "community"; location = "https://github.com/noctalia-dev/community-plugins"; }
        { kind = "path"; name = "wallpaper-studio-bind"; location = "${bind}/share/noctalia/plugins"; }
      ];
    };
    systemd.user.services.wallpaper-studio-bind = {
      Unit = { Description = "Reactive wallpaper playback"; PartOf = [ config.wayland.systemd.target ]; };
      Service = {
        ExecStart = "${bind}/bin/wallpaper-studio-bind";
        Type = "notify";
        TimeoutStartSec = 30;
        Slice = "app.slice";
      };
    };
  };
}
