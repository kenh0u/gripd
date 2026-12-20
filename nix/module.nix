flakeSelf:
{ config, lib, pkgs, ... }:

let
  cfg = config.services.gripd;
  tomlFormat = pkgs.formats.toml { };
  configFile = tomlFormat.generate "gripd.toml" (
    lib.recursiveUpdate { backend = cfg.backend; } cfg.settings
  );
in
{
  options.services.gripd = {
    enable = lib.mkEnableOption "gripd handheld desktop input & telemetry LED daemon";

    package = lib.mkOption {
      type = lib.types.package;
      default = flakeSelf.packages.${pkgs.stdenv.hostPlatform.system}.gripd;
      description = "The gripd package to use.";
    };

    backend = lib.mkOption {
      type = lib.types.str;
      default = "auto";
      description = "Hardware backend (auto, rog_ally_x, legion_go).";
    };

    settings = lib.mkOption {
      type = tomlFormat.type;
      default = { };
      description = "Configuration written to gripd.toml.";
    };
  };

  config = lib.mkIf cfg.enable {
    hardware.uinput.enable = true;

    services.udev.extraRules = ''
      # ASUS ROG Ally X (0b05:1b4c) evdev + hidraw access without hhd
      SUBSYSTEM=="input", ATTRS{idVendor}=="0b05", ATTRS{idProduct}=="1b4c", MODE="0660", GROUP="input", TAG+="uaccess"
      KERNEL=="hidraw*", ATTRS{idVendor}=="0b05", ATTRS{idProduct}=="1b4c", MODE="0660", GROUP="input", TAG+="uaccess"
      # Lenovo Legion Go (17ef:6182-6185, 17ef:61eb-61ee) evdev + hidraw access without hhd
      SUBSYSTEM=="input", ATTRS{idVendor}=="17ef", ATTRS{idProduct}=="618[2-5]|61e[b-e]", MODE="0660", GROUP="input", TAG+="uaccess"
      KERNEL=="hidraw*", ATTRS{idVendor}=="17ef", ATTRS{idProduct}=="618[2-5]|61e[b-e]", MODE="0660", GROUP="input", TAG+="uaccess"
      # Allow input group to create virtual uinput devices
      KERNEL=="uinput", MODE="0660", GROUP="input", TAG+="uaccess"
    '';

    environment.systemPackages = [ cfg.package ];

    systemd.user.services.gripd = {
      description = "gripd handheld desktop input & telemetry LED daemon";
      wantedBy = [ "graphical-session.target" ];
      after = [ "graphical-session.target" ];
      path = [ "/run/current-system/sw" pkgs.coreutils ];
      serviceConfig = {
        ExecStart = "${lib.getExe cfg.package} --config ${configFile}";
        ExecReload = "${pkgs.coreutils}/bin/kill -HUP $MAINPID";
        Restart = "always";
        RestartSec = 2;
      };
    };
  };
}
