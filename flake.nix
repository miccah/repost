{
  description = "repost";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-26.05";
  };

  outputs = { self, nixpkgs }:
    let
      system = "x86_64-linux";
      pkgs = import nixpkgs {
        inherit system;
      };
    in {
      devShells.${system}.default = pkgs.mkShell {
        nativeBuildInputs = [ pkgs.pkg-config ];
        buildInputs = [ pkgs.openssl ];
        packages = with pkgs; [
          cargo
          cargo-insta
          cargo-mutants
          clippy
          rustc
          rustfmt
          rust-analyzer
        ];
        shellHook = ''
          git config core.hooksPath .githooks
        '';
      };
    };
}
