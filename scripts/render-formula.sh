#!/bin/sh
# Render the Homebrew formula for a release from its SHA256SUMS file.
#   scripts/render-formula.sh v0.1.0 path/to/SHA256SUMS > Formula/winks.rb
set -eu
tag="$1"
sums="$2"
version="${tag#v}"
sha() {
  s="$(awk -v f="winks-$1.tar.gz" '$2 == f || $2 == "*"f { print $1 }' "$sums")"
  [ -n "$s" ] || { echo "missing winks-$1.tar.gz in $sums" >&2; exit 1; }
  printf '%s' "$s"
}
base="https://github.com/WillCraig/winks-cli/releases/download/${tag}"
cat <<RUBY
class Winks < Formula
  desc "Command-line client for the Winks link shortener"
  homepage "https://github.com/WillCraig/winks-cli"
  version "${version}"
  license "MIT"

  on_macos do
    on_arm do
      url "${base}/winks-aarch64-apple-darwin.tar.gz"
      sha256 "$(sha aarch64-apple-darwin)"
    end
    on_intel do
      url "${base}/winks-x86_64-apple-darwin.tar.gz"
      sha256 "$(sha x86_64-apple-darwin)"
    end
  end

  on_linux do
    on_arm do
      url "${base}/winks-aarch64-unknown-linux-gnu.tar.gz"
      sha256 "$(sha aarch64-unknown-linux-gnu)"
    end
    on_intel do
      url "${base}/winks-x86_64-unknown-linux-gnu.tar.gz"
      sha256 "$(sha x86_64-unknown-linux-gnu)"
    end
  end

  def install
    bin.install "winks"
    generate_completions_from_executable(bin/"winks", "completions")
  end

  test do
    assert_match version.to_s, shell_output("#{bin}/winks --version")
  end
end
RUBY
