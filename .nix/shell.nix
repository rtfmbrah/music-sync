{ pkgs ? import <nixpkgs> {} }:

pkgs.mkShell {
  packages = with pkgs; [ cargo rustc clippy rustfmt nodejs yt-dlp deno ffmpeg chromaprint pkg-config python3 chromium ];
}
