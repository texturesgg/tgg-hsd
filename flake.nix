{
  description = "tgg-hsd: HAL HSD (.dat) archive engine";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    fenix = {
      url = "github:nix-community/fenix";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs =
    {
      nixpkgs,
      fenix,
      ...
    }:
    let
      systems = [
        "x86_64-linux"
        "aarch64-darwin"
      ];
      forEachSystem = nixpkgs.lib.genAttrs systems;
      devShellFor =
        system:
        let
          pkgs = import nixpkgs { inherit system; };
          fenixPackages = fenix.packages.${system};
          rustToolchain = fenixPackages.combine [
            (fenixPackages.stable.withComponents [
              "cargo"
              "clippy"
              "rust-src"
              "rustc"
              "rustfmt"
            ])
            fenixPackages.targets.wasm32-unknown-unknown.stable.rust-std
          ];
          python = pkgs.python3.withPackages (ps: [ ps.pytest ]);
        in
        pkgs.mkShell {
          packages = [
            rustToolchain
            pkgs.cmake
            pkgs.git
            pkgs.maturin
            pkgs.nodejs
            pkgs.pkg-config
            pkgs.rust-analyzer
            pkgs.wasm-bindgen-cli
            python
          ];
          RUST_BACKTRACE = "1";
        };
    in
    {
      devShells = forEachSystem (system: {
        default = devShellFor system;
      });
    };
}
