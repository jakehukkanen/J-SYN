{
  description = "JISHYN — Polyphonic wavetable synthesizer & standalone FX ecosystem";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    flake-utils.url = "github:numtide/flake-utils";
  };

  outputs = { self, nixpkgs, flake-utils }:
    flake-utils.lib.eachDefaultSystem (system:
      let
        pkgs = import nixpkgs { inherit system; };
      in
      {
        devShells.default = pkgs.mkShell {
          nativeBuildInputs = with pkgs; [
            rustc
            cargo
            rustfmt
            clippy
            pkg-config
            python3
          ];

          buildInputs = with pkgs; lib.optionals stdenv.hostPlatform.isLinux [
            alsa-lib
            libjack2
            gtk3
            glib
            dbus
            wayland
            libxkbcommon
            libGL
            libglvnd
            mesa
            fontconfig
            freetype
            expat
            libx11
            libxcursor
            libxext
            libxi
            libxinerama
            libxrandr
            libxrender
            libxtst
            libxcb
            libxcb-wm
          ];
        };
      });
}
