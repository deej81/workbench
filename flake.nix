{
  description = "Code quality metrics and refactoring insights for git repos";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    flake-utils.url = "github:numtide/flake-utils";
  };

  outputs = { self, nixpkgs, flake-utils }:
    flake-utils.lib.eachDefaultSystem (system:
      let
        pkgs = nixpkgs.legacyPackages.${system};
      in
      {
        packages.default = pkgs.rustPlatform.buildRustPackage {
          pname = "workbench";
          version = "0.1.0";
          src = ./.;
          cargoLock.lockFile = ./Cargo.lock;
          env.WORKBENCH_REV = self.shortRev or self.dirtyShortRev or "unknown";
          nativeCheckInputs = [ pkgs.git ];
          # Fixture tests need the cloned repos in fixtures/, which aren't tracked
          # so the build can't see them. They run through `just test` instead.
          cargoTestFlags = [ "--bins" ];
          meta.license = pkgs.lib.licenses.mit;
        };

        devShells.default = pkgs.mkShell {
          packages = with pkgs; [
            cargo
            rustc
            rustfmt
            clippy
            rust-analyzer
            just
            cargo-insta
          ];
        };
      });
}
